"""Move a file ahead only when its shown implementation has stronger support."""
from dataclasses import dataclass
from collections import deque
from functools import lru_cache
from pathlib import PurePosixPath

from agent_driver import compact_navigation_hits, navigation_terms
from declaration_search import (
    CALLABLES, MAX_HITS, declaration_window, python_bodies, verified_export,
)
from structural_navigation import indexed_definitions


@dataclass(frozen=True)
class FileEvidence:
    position: int
    result: dict
    terms: frozenset[str]
    operations: frozenset[str]


def lexical_concepts(text):
    words = navigation_terms(text) - {"and", "the"}
    return frozenset(word[:-3] + "y" if len(word) > 5 and word.endswith("ies")
                     else word[:-1] if len(word) > 4 and word.endswith("s") and not word.endswith("ss")
                     else word for word in words)


short_concepts = lru_cache(maxsize=4096)(lexical_concepts)


@lru_cache(maxsize=24)
def source_evidence(source):
    return tuple(source.splitlines()), lexical_concepts(source)


def concepts(text):
    if len(text) <= 480:
        return short_concepts(text)
    if len(text) <= 1024 * 1024:
        return source_evidence(text)[1]
    return lexical_concepts(text)


cached_python_bodies = lru_cache(maxsize=16)(python_bodies)


def body_start(lines, line, end):
    return next((number + 1 for number, text in enumerate(lines[line - 1:min(line + 11, end)], line)
                 if "{" in text and not text.lstrip().startswith("//")), None)


def display_candidate(path, lines, start, end, body, name, terms, query_terms, position, hit):
    # Score the same complete lines that the caller can see.
    shown = []
    length = 0
    for text in lines[start - 1:min(end, start + 18)]:
        added = len(text) + bool(shown)
        if length + added > 480:
            break
        shown.append(text)
        length += added
    matched_lines = [concepts(line) & terms for number, line in enumerate(shown, start)
                     if number >= body and not line.lstrip().startswith(("#", "//", "/*", "*"))]
    evidence = [matches for matches in matched_lines if matches]
    if len(evidence) < 2:
        return None
    operations = frozenset().union(*evidence)
    matched = operations | (concepts(name) & terms)
    if len(operations) < 2 or len(matched & query_terms) < max(2, (len(query_terms) + 1) // 2):
        return None
    result = {**hit, "path": path, "line_start": start, "line_end": start + len(shown) - 1,
              "snippet": "\n".join(shown)}
    return FileEvidence(position, result, matched, operations)


def strongest_in_file(hit, source, terms, query_terms, position, lookup):
    path = hit["path"]
    lines = source_evidence(source)[0]
    python = path.endswith(".py")
    bodies = cached_python_bodies(source) if python else {}
    candidates = []
    for start, end, item in indexed_definitions(lookup(path), path):
        if item["kind"] not in CALLABLES:
            continue
        name = item["name"]
        first = bodies.get((name, start)) if python else body_start(lines, start, end)
        if first is None:
            continue
        entry = display_candidate(path, lines, start, end, first, name, terms, query_terms, position, hit)
        if entry:
            candidates.append(entry)
    candidates.sort(key=lambda item: len(item.terms), reverse=True)
    if len(candidates) == 1 or (candidates and len(candidates[0].terms) > len(candidates[1].terms)):
        return candidates[0]
    return None


@lru_cache(maxsize=32)
def has_omitted_window(source, omitted):
    """Bound possible evidence by the largest compact declaration window."""
    nearby = deque()
    offset = 0
    for number, line in enumerate(source_evidence(source)[0]):
        end = offset + len(line)
        while nearby and (number - nearby[0][0] >= 19 or end - nearby[0][1] > 480):
            nearby.popleft()
        if len(line) <= 480:
            matches = concepts(line) & omitted
            if len(matches) >= 2 or (matches and any(previous - matches for _, _, previous in nearby)):
                return True
            if matches:
                nearby.append((number, offset, matches))
        offset = end + 1
    return False


def declaration_first_hits(hits, query, *, read_file, lookup, import_targets, task=""):
    """Keep lexical order unless a file's declaration has uniquely stronger evidence."""
    query_terms = concepts(query)
    task_terms = concepts(task)
    # Base the lookup threshold on the original request when it has usable terms.
    # The search wording still helps verify the declaration's visible lines.
    lookup_terms = task_terms if len(task_terms) >= 2 else query_terms
    minimum_matches = max(2, (len(lookup_terms) + 1) // 2)
    omitted_terms = task_terms - query_terms
    terms = query_terms | task_terms
    projected, possible = [], []
    visited = set()
    for position, hit in enumerate(hits[:MAX_HITS]):
        path, start, end = hit["path"], hit.get("line_start"), hit.get("line_end")
        displayed, resolved = hit, False
        if (query_terms and path.endswith((".rs", ".py")) and hit.get("kind") == "code"
                and hit.get("content_verification", {}).get("status") == "verified"):
            try:
                source = read_file(path)
                declaration = None
                if type(start) is int and type(end) is int and 0 < start <= end <= start + 32:
                    declaration = verified_export(path, source, start, end, navigation_terms(query),
                                                  read_file, lookup, import_targets)
                if declaration:
                    displayed = declaration_window(hit, declaration, read_file)
                    resolved = displayed is not hit
                destination = displayed["path"]
                if destination not in visited:
                    visited.add(destination)
                    if not any(part in {"test", "tests", "__tests__"} for part in PurePosixPath(destination).parts[:-1]):
                        candidate_source = read_file(destination)
                        vocabulary = concepts(candidate_source)
                        if len(vocabulary & lookup_terms) >= minimum_matches:
                            possible.append((len(vocabulary & terms), position, displayed, candidate_source, vocabulary))
            except (SyntaxError, ValueError, KeyError, TypeError, OSError, RuntimeError):
                pass
        projected.append((displayed, resolved))

    # A caller or the first hit can still block a weaker challenger. Evaluate
    # them when a challenger has a possible witness, but never when no move
    # could pass the existing omitted-intent check.
    candidates = []
    if any(position > 0 and (not omitted_terms or
           (len(vocabulary & omitted_terms) >= 2 and has_omitted_window(source, omitted_terms)))
           for _, position, _, source, vocabulary in possible):
        best_score = 0
        for bound, position, hit, source, vocabulary in sorted(possible, key=lambda row: -row[0]):
            if bound < best_score:
                break
            try:
                candidate = strongest_in_file(hit, source, terms, query_terms, position, lookup)
            except (SyntaxError, ValueError, KeyError, TypeError, OSError, RuntimeError):
                continue
            if candidate:
                candidates.append(candidate)
                best_score = max(best_score, len(candidate.terms))

    promoted = 0
    candidates.sort(key=lambda item: len(item.terms), reverse=True)
    if candidates:
        best = candidates[0]
        runner_up = candidates[1] if len(candidates) > 1 else None
        prior_hit, resolved = projected[best.position]
        current = concepts((prior_hit.get("snippet") or "")[:480])
        clear_lead = runner_up is None or (
            len(best.terms) >= len(runner_up.terms) + 1 and bool(best.operations - runner_up.operations))
        stronger_fragment = len(best.operations - current) >= 2
        covers_missing_intent = not omitted_terms or len(best.operations & omitted_terms) >= 2
        if clear_lead and covers_missing_intent and best.position > 0:
            projected.pop(best.position)
            projected.insert(0, (best.result if stronger_fragment else prior_hit, resolved))
            promoted = 1

    seen = set()
    unique = []
    for hit, resolved in projected:
        key = hit["path"], hit.get("line_start")
        if key not in seen:
            seen.add(key)
            unique.append((hit, resolved))
    result = compact_navigation_hits([hit for hit, _ in unique])
    result["omitted_hits"] += len(hits) - len(unique)
    delivered = unique[:len(result["hits"])]
    return result, {"declarations": promoted, "reexports": sum(resolved for _, resolved in delivered),
                    "promoted": promoted}
