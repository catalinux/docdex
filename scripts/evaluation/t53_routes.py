"""Paired MCP navigation check. The two focused daemons share a frozen index snapshot."""
import argparse
from contextlib import ExitStack
import json
from pathlib import Path
import random
import re
import tempfile
import time

from c4_concurrency import percentile
from checkout import binary_digest, digest, indexed_paths
from daemon import serve

# Freeze public names independently of the parser and the C4 history.
ORIGINAL = {
    "docdex_" + name: (group, "handle_" + name)
    for group, names in {
        "task_context": ["task_context"],
        "search_tools": ["search", "capabilities", "rerank", "batch_search", "web_research"],
        "file_tools": ["index", "files", "open", "pdf_text", "tree", "stats", "repo_inspect"],
        "code_tools": ["symbols", "vue_class_definition", "ast", "impact_diagnostics",
                       "impact_graph", "dag_export"],
    }.items() for name in names
}
INDEPENDENT = {
    "docdex_get_profile": ("profile", "handle_profile_get_profile"),
    "docdex_save_preference": ("profile", "handle_profile_save_preference"),
    "docdex_memory_recall": ("repo_memory", "handle_memory_recall"),
    "docdex_conversation_search": ("conversation", "handle_conversation_search"),
    "docdex_kg_query": ("conversation", "handle_kg_query"),
    "docdex.diary_read": ("conversation", "handle_diary_read"),
}


def lookup(client, query):
    start = time.perf_counter_ns()
    rows = client.tool("docdex_search", dict(query=query, limit=5, compact=True, repo_only=True), 30)
    return rows["hits"], (time.perf_counter_ns() - start) / 1e6


def linked(hit):
    return "mcp_handler_definition" in (hit.get("retrieval_explanation") or {}).get("signals", [])


def targets(src, names):
    result = {}
    for name, (group, method) in names.items():
        path = src / "mcp_server" / (group + ".rs")
        lines = path.read_text(encoding="utf-8").splitlines()
        line, = [i for i, text in enumerate(lines, 1) if re.search(r"\bfn " + method + r"\(", text)]
        result[name] = (path.relative_to(src.parent).as_posix(), line)
    return result


def score(hits, target):
    path, line = target
    rank = next((i for i, h in enumerate(hits, 1) if h["path"] == path), None)
    definition = bool(rank == 1 and hits[0].get("line_start") == line)
    if any(linked(hit) and (i != 0 or not definition) for i, hit in enumerate(hits)):
        raise ValueError("asserted link to the wrong definition")
    return dict(first_file=int(rank == 1), top5=int(rank is not None),
                first_definition=int(definition), verified=int(bool(hits and linked(hits[0]))))


def measure(clients, cases, repeats):
    times = {key: [] for key in clients}
    scores = {key: {} for key in clients}
    for r in range(repeats + 1):
        order = list(cases)
        random.Random(53 + (r + 1) // 2).shuffle(order)
        for i, name in enumerate(order):
            for mode in (reversed(clients) if (i + r) % 2 else clients):
                hits, ms = lookup(clients[mode], f"where is {name} implemented")
                result = score(hits, cases[name])
                if mode == "without" and result["verified"]:
                    raise ValueError("baseline still links handlers")
                if scores[mode].setdefault(name, result) != result:
                    raise ValueError(f"unstable ranking for {name}")
                if r:
                    times[mode].append(ms)
    report = {}
    for mode, ms in times.items():
        values = scores[mode]
        report[mode] = dict(cases=len(values), calls=len(ms),
                            p50_ms=round(percentile(ms, .5), 3), p95_ms=round(percentile(ms, .95), 3),
                            **{k: sum(row[k] for row in values.values()) for k in next(iter(values.values()))})
    return report


def evaluate(binary, repo, repeats):
    if repeats < 2 or repeats % 2:
        raise ValueError("need a positive even repeat count")
    sha = binary_digest(binary)
    with tempfile.TemporaryDirectory() as tmp, ExitStack() as stack:
        snapshot = Path(tmp) / "snapshot"
        clients = {}
        for mode in ("without", "with"):
            state = Path(tmp) / mode
            state.mkdir()
            disable = mode == "without"
            client = stack.enter_context(serve(
                binary, repo, "focused", state_root=state, disable_mcp_routes=disable,
                **({"save_index": snapshot} if disable else {"restore_index": snapshot})))
            current = digest(sorted(indexed_paths(client)))
            if clients and paths != current:
                raise ValueError("indexed files changed")
            paths = current
            clients[mode] = client
        report = dict(binary_sha256=sha, paths_digest=paths, repeats=repeats, limit=5, mode="focused")
        for group, names in (("original", ORIGINAL), ("independent", INDEPENDENT)):
            report[group] = measure(clients, targets(repo / "src", names), repeats)
    if binary_digest(binary) != sha:
        raise ValueError("binary changed")
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--repo", type=Path, required=True)
    parser.add_argument("--repeats", type=int, default=4)
    args = parser.parse_args()
    print(json.dumps(evaluate(args.binary.resolve(strict=True), args.repo.resolve(strict=True),
                              args.repeats), indent=2))
