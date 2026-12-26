"""Local retrieval checks over tracked, indexed files. No edits or web search."""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess

import tempfile
import time
from daemon import Client, serve


KINDS = ("symbol", "path", "trace", "description")
DEFINITION = re.compile(
    r"^\s*(?:(?:pub(?:\(crate\))?|export|default|async|declare|abstract)\s+)*"
    r"(?:fn|def|struct|class|enum|trait|function|interface|const|type)\s+([A-Za-z]\w{6,})\b"
)


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def binary_digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            sha.update(chunk)
    return sha.hexdigest()


def words(symbol):
    return " ".join(re.sub(r"(?<=[a-z0-9])(?=[A-Z])", " ", symbol).replace("_", " ").lower().split())


def rank(paths, expected):
    return paths.index(expected) + 1 if expected in paths else 0


def connect(repo):
    c = Client("http://127.0.0.1:28491", repo)
    c.request("/healthz", 10)
    init = c.request("/v1/initialize", 120, json.dumps({"rootUri": repo.as_uri()}).encode())
    c.headers["x-docdex-repo-id"] = init["repo_id"]
    c.rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                         "clientInfo": {"name": "docdex-checkout", "version": "1"},
                         "rootUri": repo.as_uri()}, 60)
    tools = {t["name"] for t in c.rpc("tools/list", {}, 30)["tools"]}
    if not {"docdex_batch_search", "docdex_stats", "docdex_files"} <= tools:
        raise ValueError("required local tools missing")
    stats = c.tool("docdex_stats", {}, 60)
    if not os.path.samefile(stats["repo_root"], repo):
        raise ValueError("wrong repository binding")
    return c


def indexed_paths(client):
    offset = 0
    while True:
        page = client.tool("docdex_files", {"offset": offset, "limit": 500}, 60)
        if not page["results"] and offset < page["total"]:
            raise ValueError("incomplete index listing")
        for item in page["results"]:
            yield item["rel_path"]
        offset += len(page["results"])
        if offset >= page["total"]:
            break


def cases(repo, indexed, per_kind):
    tracked = subprocess.check_output(["git", "ls-files", "-z"], cwd=repo).decode().split("\0")
    definitions = []
    for path in sorted(set(tracked).intersection(indexed), key=digest):
        file = repo / path
        if file.suffix not in {".rs", ".js", ".jsx", ".ts", ".tsx", ".py"}:
            continue
        if not file.resolve().is_relative_to(repo) or not file.is_file() or file.stat().st_size > 2**20:
            continue
        if any(part in {"vendor", "node_modules", "dist", "artifacts", "keys"} for part in file.parts):
            continue
        data = file.read_bytes()
        for line, text in enumerate(data.decode("utf8", errors="replace").splitlines(), 1):
            match = DEFINITION.match(text)
            if match and len(words(match[1]).split()) >= 2:
                definitions.append((path, line, match[1], hashlib.sha256(data).hexdigest()))
    counts = Counter(name for _, _, name, _ in definitions)
    selected = {}
    for path, line, name, sha in definitions:
        if counts[name] == 1 and path not in selected:
            selected[path] = (line, name, sha)
    if len(selected) < len(KINDS) * per_kind:
        raise ValueError(f"only {len(selected)} distinct source files with suitable definitions")
    for i, (path, (line, name, sha)) in enumerate(selected.items()):
        if i >= len(KINDS) * per_kind:
            break
        kind = KINDS[i % len(KINDS)]
        query = {"symbol": name, "path": path, "trace": f"at {name} ({path}:{line}:1)",
                 "description": words(name)}[kind]
        yield dict(id=digest([kind, query, path, sha]), kind=kind, query=query, expected=path)


def result_limit(client):
    tools = client.rpc("tools/list", {}, 30)["tools"]
    batch = next(item for item in tools if item["name"] == "docdex_batch_search")
    limit = batch["inputSchema"]["properties"]["limit"].get("maximum")
    if type(limit) is not int or limit < 1:
        raise ValueError("the batch result limit is unknown")
    return min(limit, 10)


def batch_hits(client, queries, cutoff):
    result = client.tool("docdex_batch_search", dict(queries=queries, limit=cutoff, include_libs=False), 120)
    if result["truncated"] or [r["query"] for r in result["results"]] != queries:
        raise ValueError("incomplete or reordered batch")
    return [r["response"]["hits"][:cutoff] for r in result["results"]]


def measure(client, samples, cutoff=10, *, observations=None):
    cap = client.tool("docdex_capabilities", {}, 30)
    size = min(8, cap["limits"]["batch_search_max_queries"])
    rows = []
    for offset in range(0, len(samples), size):
        batch = samples[offset:offset + size]
        queries = [item["query"] for item in batch]
        for sample, hits in zip(batch, batch_hits(client, queries, cutoff)):
            paths = [h["path"] for h in hits]
            signals = [s for hit in hits for s in (hit.get("retrieval_explanation") or {}).get("signals", [])]
            rows.append(dict(id=sample["id"], kind=sample["kind"], rank=rank(paths, sample["expected"]),
                             ranking=any(s.startswith("lexical_rank:") for s in signals)))
            if observations is not None:
                observations.append((paths, signals))
    return rows


def summarize(rows, cutoff=10):
    return {"count": len(rows), "top1": sum(r["rank"] == 1 for r in rows),
            f"top{cutoff}": sum(bool(r["rank"]) for r in rows),
            "mrr": round(sum(1/r["rank"] for r in rows if r["rank"]) / len(rows), 4)}


def validate_pairs(samples, rows):
    keys = [(s["id"], s["kind"]) for s in samples]
    if not keys or len({key for key, _ in keys}) != len(keys) or keys != [(r["id"], r["kind"]) for r in rows]:
        raise ValueError("missing, duplicate or reordered cases")


def identifier_trial(client, query, paths, cutoff, *, fusion=True, symbols=True, bounded=False):
    """Offline only. The expected file and the generator's intent label are never inputs."""
    if not re.fullmatch(r"[A-Za-z0-9_]+(?: [A-Za-z0-9_]+){0,7}", query):
        return paths, paths, paths, 0, 0
    compact = query.replace(" ", "").lower()
    extra = []
    search = fusion and " " in query
    if search:
        extra = [h["path"] for h in batch_hits(client, [compact], cutoff)[0]]
    # Reciprocal rank fusion, with original order breaking ties.
    scores = Counter()
    for ranking in (paths, extra):
        for i, path in enumerate(dict.fromkeys(ranking), 1):
            scores[path] += 1 / (60 + i)
    fused = sorted(scores, key=scores.get, reverse=True)
    definitions = set()
    calls = 0
    for path in fused:
        if not symbols or (bounded and (calls >= 4 or definitions)):
            break
        if Path(path).suffix not in {".rs", ".js", ".jsx", ".ts", ".tsx", ".py"}:
            continue
        response = client.tool("docdex_symbols", {"path": path}, 30)
        calls += 1
        if response["file"] != path:
            raise ValueError("unexpected symbol source")
        if any(words(item["name"]) == words(query) for item in response["symbols"]):
            definitions.add(path)

    def promote(ranking):
        return sorted(ranking, key=lambda path: path not in definitions)[:cutoff]

    # For the bounded trial, never displace a lexical result on fusion alone.
    combined = promote(fused)
    if bounded:
        combined = list(dict.fromkeys([*definitions, *paths]))[:cutoff]
    return fused[:cutoff], promote(paths), combined, int(search), calls


def study_identifiers(client, samples, observations, rows, cutoff):
    started = time.perf_counter()
    for sample, (paths, _), row in zip(samples, observations, rows, strict=True):
        fused, symbols, combined, searches, calls = identifier_trial(client, sample["query"], paths, cutoff)
        row.update(fusion_rank=rank(fused, sample["expected"]), symbols_rank=rank(symbols, sample["expected"]),
                   combined_rank=rank(combined, sample["expected"]), extra_searches=searches, symbol_calls=calls)
    return dict(elapsed_ms=round((time.perf_counter() - started) * 1000, 3),
                extra_searches=sum(r["extra_searches"] for r in rows),
                symbol_calls=sum(r["symbol_calls"] for r in rows))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--per-kind", type=int, default=15)
    parser.add_argument("--binary", type=Path, help="Index in temporary state with this local daemon")
    parser.add_argument("--mode", choices=("off", "on", "shadow", "original"), default="on")
    parser.add_argument("--replay", type=Path, help="Require this historical report's ordered cases as a prefix")
    parser.add_argument("--identifier-study", action="store_true", help="Compare query fusion and symbol evidence offline")
    args = parser.parse_args()
    if args.per_kind < 1:
        parser.error("per-kind must be positive")
    if args.mode == "original" and not args.binary:
        parser.error("original requires an isolated binary")
    if args.identifier_study and (not args.binary or args.mode != "on"):
        parser.error("identifier study requires an isolated binary with ranking on")
    repo = args.repo.resolve(strict=True)
    if args.binary:
        with tempfile.TemporaryDirectory() as root:
            original = args.mode == "original"
            with serve(args.binary.resolve(strict=True), repo, None if original else args.mode,
                       state_root=Path(root), mcp_max_results=10,
                       allow_missing_build_info=original) as client:
                evaluate(args, repo, client)
    else:
        evaluate(args, repo, connect(repo))


def evaluate(args, repo, client):
    samples = list(cases(repo, indexed_paths(client), args.per_kind))
    fingerprint = digest([str(repo), [s["id"] for s in samples]])
    previous = json.loads(args.baseline.read_text(encoding="utf8")) if args.baseline else None
    if previous and previous["fingerprint"] != fingerprint:
        raise ValueError("repository or samples changed; re-establish baseline")
    cutoff = result_limit(client)
    if args.binary and cutoff != 10:
        raise ValueError("temporary daemon does not support ten hits")
    if previous and previous.get("cutoff") != cutoff:
        raise ValueError("result limit changed or not recorded; re-establish baseline")
    if previous:
        validate_pairs(samples, previous["rows"])
    if args.replay:
        reference = json.loads(args.replay.read_text(encoding="utf8"))
        if not reference["rows"] or reference.get("cutoff") != cutoff:
            raise ValueError("empty replay or incompatible result limit")
        validate_pairs(samples[:len(reference["rows"])], reference["rows"])
    observations = []
    started = time.perf_counter()
    rows = measure(client, samples, cutoff, observations=observations)
    elapsed_ms = round((time.perf_counter() - started) * 1000, 3)
    info = client.build if args.binary else client.request("/v1/build-info", 10)
    report = dict(fingerprint=fingerprint, build=info["build_id"], revision=info["git_commit"],
                  cutoff=cutoff, summary=summarize(rows, cutoff), ranking_observed=sum(r["ranking"] for r in rows),
                  by_kind={k: summarize([r for r in rows if r["kind"] == k], cutoff) for k in KINDS})
    if args.binary:
        report.update(mode=args.mode, binary_sha256=binary_digest(args.binary),
                      index_ms=client.index_ms, search_ms=elapsed_ms)
    if args.replay:
        for row, (paths, signals) in zip(rows, observations):
            row.update(hits=len(paths), alias="manifest_alias" in signals,
                       trace="trace_location" in signals)
    if args.identifier_study:
        report["identifier_study"] = study_identifiers(client, samples, observations, rows, cutoff)
    if previous:
        old = {r["id"]: r["rank"] or cutoff + 1 for r in previous["rows"]}
        changes = [(r["rank"] or cutoff + 1) - old[r["id"]] for r in rows]
        report.update(improved=sum(c < 0 for c in changes), regressed=sum(c > 0 for c in changes))
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("x", encoding="utf8") as stream:
        json.dump(dict(report, rows=rows), stream, indent=2)
    print(json.dumps(report), flush=True)


if __name__ == "__main__":
    main()
