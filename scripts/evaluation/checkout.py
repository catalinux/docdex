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
from daemon import Client, serve


KINDS = ("symbol", "path", "trace", "description")
DEFINITION = re.compile(
    r"^\s*(?:(?:pub(?:\(crate\))?|export|default|async|declare|abstract)\s+)*"
    r"(?:fn|def|struct|class|enum|trait|function|interface|const|type)\s+([A-Za-z]\w{6,})\b"
)


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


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


def measure(client, samples, cutoff=10):
    cap = client.tool("docdex_capabilities", {}, 30)
    size = min(8, cap["limits"]["batch_search_max_queries"])
    rows = []
    for offset in range(0, len(samples), size):
        batch = samples[offset:offset + size]
        queries = [item["query"] for item in batch]
        result = client.tool("docdex_batch_search", dict(queries=queries, limit=cutoff, include_libs=False), 120)
        if result["truncated"] or [r["query"] for r in result["results"]] != queries:
            raise ValueError("incomplete or reordered batch")
        for sample, response in zip(batch, result["results"]):
            hits = response["response"]["hits"][:cutoff]
            paths = [h["path"] for h in hits]
            signals = [s for hit in hits for s in (hit.get("retrieval_explanation") or {}).get("signals", [])]
            rows.append(dict(id=sample["id"], kind=sample["kind"], rank=rank(paths, sample["expected"]),
                             ranking=any(s.startswith("lexical_rank:") for s in signals)))
    return rows


def summarize(rows, cutoff=10):
    return {"count": len(rows), "top1": sum(r["rank"] == 1 for r in rows),
            f"top{cutoff}": sum(bool(r["rank"]) for r in rows),
            "mrr": round(sum(1/r["rank"] for r in rows if r["rank"]) / len(rows), 4)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--per-kind", type=int, default=15)
    parser.add_argument("--binary", type=Path, help="Index in temporary state with this local daemon")
    parser.add_argument("--mode", choices=("off", "on", "shadow"), default="on")
    args = parser.parse_args()
    if args.per_kind < 1:
        parser.error("per-kind must be positive")
    repo = args.repo.resolve(strict=True)
    if args.binary:
        with tempfile.TemporaryDirectory() as root:
            with serve(args.binary.resolve(strict=True), repo, args.mode, state_root=Path(root),
                       mcp_max_results=10) as client:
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
    rows = measure(client, samples, cutoff)
    info = client.request("/v1/build-info", 10)
    report = dict(fingerprint=fingerprint, build=info["build_id"], revision=info["git_commit"],
                  cutoff=cutoff, summary=summarize(rows, cutoff), ranking_observed=sum(r["ranking"] for r in rows),
                  by_kind={k: summarize([r for r in rows if r["kind"] == k], cutoff) for k in KINDS})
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
