"""Re-anchor compact navigation hits at locally verified declarations."""
import ast
from pathlib import PurePosixPath
import re

from agent_driver import compact_navigation_hits, navigation_terms
from structural_navigation import (
    Definition, PYTHON_FUNCTIONS, RUST_EXPORT, indexed_definitions, python_definitions, python_export,
    resolve_export, rust_code, rust_export,
)


RUST_GROUP = re.compile(r"^pub(?:\([^\n()]*\))?[ \t]+use[ \t]+(?:self::)?(\w+)::\{([^{};]+)\};", re.MULTILINE)
CALLABLES = {"function", "method"}
MAX_HITS = 8
MAX_ANCHOR_LINES = 32


def relevant_name(name, terms):
    words = navigation_terms(name)
    return bool(words) and (len(words & terms) >= 2 or words <= terms)


def export_candidates(source, path, start, end, terms):
    if path.endswith(".py"):
        if PurePosixPath(path).name != "__init__.py":
            return []
        tree = ast.parse(source)
        names = {alias.asname for node in tree.body if isinstance(node, ast.ImportFrom)
                 and node.level == 1 and node.module and start <= node.lineno <= end
                 for alias in node.names if alias.asname and relevant_name(alias.asname, terms)}
        return [(name, tree, None) for name in sorted(names)]

    source = rust_code(source)
    exports = []
    for match in RUST_EXPORT.finditer(source):
        _, name, alias = match.groups()
        line = source.count("\n", 0, match.start()) + 1
        if start <= line <= end and relevant_name(alias or name, terms):
            exports.append((alias or name, None, None))
    for match in RUST_GROUP.finditer(source):
        module, entries = match.groups()
        first = source.count("\n", 0, match.start()) + 1
        last = first + match.group().count("\n")
        if max(start, first) > min(end, last):
            continue
        for value in entries.split(","):
            part = re.fullmatch(r"\s*(\w+)(?:\s+as\s+(\w+))?\s*", value)
            if part:
                name, alias = part.groups()
                if relevant_name(alias or name, terms):
                    exports.append((alias or name, None, (module, name)))
    return exports


def verified_export(path, source, start, end, terms, read_file, lookup, imports):
    choices = export_candidates(source, path, start, end, terms)
    if choices:
        relevance = [len(navigation_terms(name) & terms) for name, _, _ in choices]
        best = max(relevance)
        choices = [choice for choice, score in zip(choices, relevance) if score == best]
    if len(choices) != 1:
        return None
    name, tree, group = choices[0]
    if tree is not None:
        return python_export(path, name, tree, lookup, imports, read_file)
    if group is None:
        return rust_export(path, name, source, lookup, imports, read_file)
    if any(item["name"] == name for _, _, item in indexed_definitions(lookup(path), path)):
        return None
    module, imported_name = group
    origin = PurePosixPath(path)
    base = origin.parent if origin.name in {"lib.rs", "main.rs", "mod.rs"} else origin.with_suffix("")
    possible = {(base / f"{module}.rs").as_posix(), (base / module / "mod.rs").as_posix()}
    return resolve_export(path, possible, imported_name, lookup, imports, read_file)


def python_bodies(source):
    bodies = {}
    for _, node in python_definitions(ast.parse(source)):
        if not isinstance(node, PYTHON_FUNCTIONS):
            continue
        body = node.body[1:] if ast.get_docstring(node) is not None else node.body
        if not body:
            continue
        if len(body) == 1 and isinstance(body[0], ast.Return):
            value = body[0].value
            if isinstance(value, ast.Await):
                value = value.value
            if isinstance(value, ast.Call):
                continue
        bodies[node.name, node.lineno] = body[0].lineno
    return bodies


def scoped_declaration(path, source, lines, start, end, snippet, terms, lookup):
    if any(part in {"test", "tests", "__tests__"} for part in PurePosixPath(path).parts[:-1]):
        return None
    required = max(2, (len(terms) + 1) // 2)
    evidence = {}
    for number, (text, visible) in enumerate(zip(lines[start - 1:end], snippet[:480].splitlines()), start):
        if text.strip() != visible.strip() or text.lstrip().startswith(("#", "//", "/*", "*")):
            continue
        matched = terms & navigation_terms(text)
        if matched:
            evidence[number] = matched
    if len(evidence) < 2 or len(set().union(*evidence.values())) < required:
        return None
    python = path.endswith(".py")
    bodies = python_bodies(source) if python else {}
    regions = []
    for line, last, item in indexed_definitions(lookup(path), path):
        if item["kind"] not in CALLABLES or last < start or line > end:
            continue
        name = item["name"]
        if python:
            body_start = bodies.get((name, line))
        else:
            header = lines[line - 1:min(line + 11, last)]
            body_start = next((number + 1 for number, text in enumerate(header, line)
                               if "{" in text and not text.lstrip().startswith("//")), None)
        regions.append((line, last, name, body_start))

    owned = {}
    for number, matched in evidence.items():
        containing = [region for region in regions if region[0] <= number <= region[1]]
        if not containing:
            continue
        width = min(last - line for line, last, _, _ in containing)
        smallest = [region for region in containing if region[1] - region[0] == width]
        if len(smallest) == 1 and smallest[0][3] is not None and number >= smallest[0][3]:
            line, _, name, _ = smallest[0]
            owned.setdefault((name, line), {})[number] = matched

    supported = [(name, line, max(matched_lines)) for (name, line), matched_lines in owned.items()
                 if len(matched_lines) >= 2 and len(set().union(*matched_lines.values())) >= required]
    if len(supported) != 1:
        return None
    name, line, last_evidence = supported[0]
    return Definition(path, name, line), last_evidence


def declaration_window(hit, declaration, read_file, last_evidence=None):
    lines = read_file(declaration.path).splitlines()
    end = declaration.line + 10 if last_evidence is None else max(last_evidence, declaration.line + 3)
    if last_evidence is not None and end - declaration.line > MAX_ANCHOR_LINES:
        return hit
    source = "\n".join(lines[declaration.line - 1:end])
    if last_evidence is not None and len(source) > 480:
        return hit
    source = source[:480]
    if not source:
        return hit
    return {**hit, "path": declaration.path, "line_start": declaration.line,
            "line_end": declaration.line + source.count("\n"), "snippet": source}


def declaration_first_hits(hits, query, *, read_file, lookup, import_targets):
    """Keep the original compact schema and its hit, snippet and byte caps."""
    terms = navigation_terms(query)
    ranked = []
    declaration_names = {}
    for position, hit in enumerate(hits[:MAX_HITS]):
        path, start, end = hit["path"], hit.get("line_start"), hit.get("line_end")
        candidate, kind, proved = hit, None, False
        if (terms and path.endswith((".rs", ".py")) and hit.get("kind") == "code"
                and hit.get("content_verification", {}).get("status") == "verified"
                and type(start) is int and type(end) is int and 0 < start <= end <= start + MAX_ANCHOR_LINES):
            try:
                source = read_file(path)
                lines = source.splitlines()
                declaration = verified_export(path, source, start, end, terms, read_file, lookup, import_targets)
                if declaration:
                    candidate = declaration_window(hit, declaration, read_file)
                    kind = "reexport"
                else:
                    support = scoped_declaration(path, source, lines, start, end, hit.get("snippet") or "", terms, lookup)
                    if support:
                        declaration, last_evidence = support
                        candidate = declaration_window(hit, declaration, read_file, last_evidence)
                        kind = "declaration"
                        proved = True
                        declaration_names[position] = declaration.name
            except (SyntaxError, ValueError, KeyError, TypeError, OSError, RuntimeError):
                pass
        ranked.append((not proved, position, candidate, kind))

    def order(row):
        unknown, position, _, _ = row
        snippet = hits[position].get("snippet") or ""
        names = {name for name in declaration_names.values() if name != declaration_names.get(position)}
        calling_another = any(re.search(rf"\b{re.escape(name)}\s*\(", snippet) for name in names)
        return unknown or calling_another, position

    ranked.sort(key=order)
    unique = []
    keys = set()
    for entry in ranked:
        hit = entry[2]
        key = hit["path"], hit.get("line_start")
        if key not in keys:
            keys.add(key)
            unique.append(entry)
    packet = compact_navigation_hits([entry[2] for entry in unique])
    delivered = unique[:len(packet["hits"])]
    packet["omitted_hits"] += len(hits) - len(unique)
    stats = {"declarations": sum(kind == "declaration" for _, _, _, kind in delivered),
             "reexports": sum(kind == "reexport" for _, _, _, kind in delivered),
             "promoted": sum(position > i and not unknown for i, (unknown, position, _, _) in enumerate(delivered))}
    return packet, stats
