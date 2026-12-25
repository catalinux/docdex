"""Local synthetic A/B probe of repeated verified graph endpoints."""
from contextlib import ExitStack
from copy import deepcopy
import hashlib
import json
from pathlib import Path
import statistics
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts" / "evaluation"))
from daemon import serve


def visible(packet):
    # Snapshot and the prefix of each symbol ID identify the isolated repository.
    result = deepcopy(packet)
    result.pop("snapshot", None)
    for item in result["evidence"]:
        for symbol in item["symbols"]:
            if symbol.get("symbol_id"):
                symbol["symbol_id"] = symbol["symbol_id"].partition(":")[2]
    return result


def main(before, after):
    binaries = [Path(before).resolve(strict=True), Path(after).resolve(strict=True)]
    hashes = [hashlib.sha256(path.read_bytes()).hexdigest() for path in binaries]
    paths = [f"m{i}.js" for i in range(8)]
    padding = "// " + "p" * 120 + "\n"
    with tempfile.TemporaryDirectory(prefix="docdex-cache-bench-") as temp, ExitStack() as stack:
        clients = []
        for n, binary in enumerate(binaries):
            root = Path(temp).resolve() / str(n)
            repo = root / "repo"
            repo.mkdir(parents=True)
            (repo / "hub.js").write_text("export function hub() { return 1; }\n" + padding * 3000, encoding="utf-8")
            for i, path in enumerate(paths):
                (repo / path).write_text(
                    f"import {{ hub }} from './hub.js';\nexport function f{i}() {{ return hub(); }}\n" + padding * 3000,
                    encoding="utf-8")
            clients.append(stack.enter_context(serve(binary, repo)))
        graph_sizes = []
        for client in clients:
            verified = 0
            for path in paths:
                graph = client.tool("docdex_impact_graph", {"file": path, "max_depth": 1}, 60)
                if not any(edge["source"] == path and edge["target"] == "hub.js" for edge in graph["edges"]):
                    raise RuntimeError("fixture graph does not contain its shared import")
                verified += 1
            graph_sizes.append(verified)
        arguments = {"task": "nonexistentmarker", "changed_files": paths,
                     "token_budget": 16384, "counter": "utf8_bytes", "strict": True}
        initial = [client.tool("docdex_task_context", arguments, 60) for client in clients]
        reference = visible(initial[0])
        if not reference["evidence"] or reference != visible(initial[1]):
            raise RuntimeError("candidate output differs or contains no evidence")
        timings = [[], []]
        for i in range(20):
            for n in ((0, 1) if i % 2 == 0 else (1, 0)):
                start = time.perf_counter()
                packet = clients[n].tool("docdex_task_context", arguments, 60)
                timings[n].append((time.perf_counter() - start) * 1000)
                if visible(packet) != reference:
                    raise RuntimeError("response changed during benchmark")
        report = {"binary_sha256": hashes, "requests_per_binary": 20,
                  "fixture": "8 JS importers with a shared approximately 375 kB target; synthetic loopback",
                  "verified_shared_imports": graph_sizes,
                  "median_ms": [statistics.median(values) for values in timings],
                  "p95_ms": [sorted(values)[18] for values in timings],
                  "samples_ms": timings}
        print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main(*sys.argv[1:])
