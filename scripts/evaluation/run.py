"""Offline pilot. No model or network service is required beyond a local binary."""
import argparse
from contextlib import nullcontext
import hashlib
import json
import math
import multiprocessing
import os
from pathlib import Path
import platform
import random
import subprocess
import tempfile
import time

from corpus import BASE, CASES, case_spec, digest, oracle, restore, snapshot
from daemon import GENERATED_RANKING_MODES, Client, resident_bytes, serve
from report import RANK_LIMIT, RETRIEVAL_CONTEXT, check_baseline, protocol_hash, quality, ranking, write_report

ROOT = Path(__file__).resolve().parents[2]
ARMS = ("A0", "A1", "A2", "A3", "A4")
CACHES = ("cold", "warm")


def manifest(binary, args):
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    status = subprocess.check_output(["git", "status", "--porcelain=v1", "-z", "--untracked-files=all"], cwd=ROOT)
    tracked = subprocess.check_output(["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z"], cwd=ROOT)
    worktree_hash = hashlib.sha256()
    for raw_path in sorted(set(filter(None, tracked.split(b"\0")))):
        path = ROOT / os.fsdecode(raw_path)
        worktree_hash.update(len(raw_path).to_bytes(8, "big"))
        worktree_hash.update(raw_path)
        if path.is_symlink():
            data = os.fsencode(os.readlink(path))
            kind = b"link"
        elif path.is_file():
            data = path.read_bytes()
            kind = b"file"
        else:
            data, kind = b"", b"missing"
        worktree_hash.update(kind)
        worktree_hash.update(len(data).to_bytes(8, "big"))
        worktree_hash.update(hashlib.sha256(data).digest())
    harness = {p.name: p.read_text(encoding="utf-8") for p in Path(__file__).parent.glob("*.py")
               if not p.name.startswith("test_")}
    cases = {case[0]: case_spec(case) for case in CASES}
    if not cases or len(cases) != len(CASES):
        raise ValueError("expected unique case identifiers")
    result = dict(schema=2, source=source, worktree_dirty=bool(status),
                worktree_sha256=worktree_hash.hexdigest(), harness=digest(harness), base=digest(BASE),
                cases=cases, arms=list(ARMS), caches=list(CACHES), query_mode=args.query_mode,
                generated_ranking=args.generated_ranking,
                corpus=digest(CASES), binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                os=platform.system(), os_release=platform.release(), arch=platform.machine(),
                cpu=platform.processor(), cores=os.cpu_count(), python=platform.python_version(),
                model="literal-edit-simulator-v1", client="docdex-eval/1", seed=args.seed,
                permissions="synthetic checkout only, loopback, memory/web disabled",
                timeout_s=args.timeout, budget=args.budget, repeats=args.repeats)
    if args.context_aware:
        result["retrieval_policy"] = RETRIEVAL_CONTEXT
    return result


def search(repo, query, deadline):
    hits = []
    for path in sorted(repo.rglob("*")):
        if time.perf_counter() >= deadline:
            raise TimeoutError
        if path.is_file() and query.casefold() in path.read_text(encoding="utf-8").casefold():
            hits.append(path.relative_to(repo).as_posix())
    return hits[:RANK_LIMIT]


def retrieve(arm, repo, client, query, budget, timeout, context_aware=False):
    if arm == "A0":
        return []
    if arm == "A1":
        return search(repo, query, time.perf_counter() + timeout)
    if arm == "A2":
        return client.native_search(query, timeout)
    if arm == "A3":
        args = {"query": query, "limit": RANK_LIMIT, "force_web": False}
        if context_aware:
            args["compact"] = True
        result = client.tool("docdex_search", args, timeout)
        return result if context_aware else [hit["path"] for hit in result["hits"]]
    args = {"task": query, "token_budget": min(budget * 4, 16384) if context_aware else budget}
    result = client.tool("docdex_task_context", args, timeout)
    return result if context_aware else [hit["path"] for hit in result["evidence"]]


def estimate(value):
    # Portable proxy for simulator-visible input, not provider billing.
    return math.ceil(len(json.dumps(value, ensure_ascii=False).encode()) / 4)


def initial_result(case, query_mode):
    _, _, prompt, hint, before, after, *_ = case
    inputs = [prompt, hint, before, after] if query_mode == "hint" else [prompt, before, after]
    return dict(success=False, failure=None, calls=0, mcp_calls=0, input_tokens=None,
               output_tokens=None, cached_tokens=None, cost=None, intervention=False,
               input_estimate=estimate(inputs), output_estimate=0,
               ranks=[], rr=None, ndcg=None, recall=None, patch="none")


def measure(case, arm, repo, client, budget, timeout, query_mode="hint", context_aware=False):
    key, _, prompt, hint, before, after, *_ = case
    query = prompt if query_mode == "natural" else hint
    grades, expected = oracle(case)
    files = snapshot(key)
    start = time.perf_counter()
    cpu = time.process_time()
    row = initial_result(case, query_mode)
    paths = []
    try:
        if arm != "A0":
            row["calls"] += 1
            row["mcp_calls"] += int(arm in ("A3", "A4"))
        found = (retrieve(arm, repo, client, query, budget, timeout, True) if context_aware
                 else retrieve(arm, repo, client, query, budget, timeout))
        context = []
        if context_aware and arm in ("A3", "A4"):
            row["input_estimate"] += estimate(found)
            context = found["evidence"] if arm == "A4" else []
            found = [hit["path"] for hit in (context if arm == "A4" else found["hits"])]
        if any(path not in files for path in found):
            raise ValueError("unexpected path")
        paths = list(dict.fromkeys(found))[:RANK_LIMIT]
        row.update(ranking(paths, grades))
        row["ranks"] = [grades.get(p, 0) for p in paths]
        if paths and not (context_aware and arm in ("A3", "A4")):
            row["input_estimate"] += estimate(paths)
        position = 0
        searched_fallback = False
        while True:
            if time.perf_counter() - start >= timeout:
                raise TimeoutError
            if row["input_estimate"] > budget:
                break
            if position >= len(paths):
                if not (context_aware and arm == "A4" and not searched_fallback
                        and row["patch"] == "none" and (before or not paths)):
                    break
                searched_fallback = True
                row["calls"] += 1
                row["mcp_calls"] += 1
                remaining = timeout - (time.perf_counter() - start)
                if remaining <= 0:
                    raise TimeoutError
                fallback = retrieve("A3", repo, client, query, budget, remaining, True)
                row["input_estimate"] += estimate(fallback)
                extra = [hit["path"] for hit in fallback["hits"]]
                if any(path not in files for path in extra):
                    raise ValueError("unexpected path")
                paths = list(dict.fromkeys(paths + extra))[:RANK_LIMIT]
                row.update(ranking(paths, grades))
                row["ranks"] = [grades.get(p, 0) for p in paths]
                continue
            path = paths[position]
            position += 1
            if context_aware and arm == "A4" and row["input_estimate"] <= budget:
                for item in context:
                    if item["path"] != path or not before or before not in item.get("text", ""):
                        continue
                    first, last = item["lines"]
                    parts = files[path].splitlines(keepends=True)
                    if not (1 <= first <= last <= len(parts)):
                        raise ValueError("invalid evidence range")
                    segment = "".join(parts[first - 1:last])
                    if "\n".join(segment.splitlines()) != item["text"] or before not in segment:
                        raise ValueError("evidence does not match fixture")
                    parts[first - 1:last] = [segment.replace(before, after, 1)]
                    files[path] = "".join(parts)
                    row["output_estimate"] = estimate([path, before, after])
                    row["patch"] = "correct" if digest(files) == expected else "wrong"
                    break
                if row["patch"] != "none":
                    break
            row["calls"] += 1
            body = (repo / path).read_text(encoding="utf-8")
            row["input_estimate"] += estimate(body)
            if row["input_estimate"] > budget:
                break
            if before and before in body:
                # A virtual patch leaves the cold and warm checkout byte-identical.
                files[path] = body.replace(before, after, 1)
                row["output_estimate"] = estimate([path, before, after])
                row["patch"] = "correct" if digest(files) == expected else "wrong"
                break
        if time.perf_counter() - start >= timeout:
            raise TimeoutError
        if row["input_estimate"] > budget:
            row["failure"] = "budget"
        elif not before:
            row["success"] = not paths
            row["failure"] = "false_positive" if paths else None
        else:
            row["success"] = row["patch"] == "correct"
            row["failure"] = None if row["success"] else "oracle"
    except (TimeoutError, subprocess.TimeoutExpired):
        row.update(failure="timeout", rr=None, ndcg=None, recall=None)
    except (OSError, ValueError, RuntimeError, KeyError, TypeError) as error:
        row["failure"] = type(error).__name__
    row["wall_ms"] = round((time.perf_counter() - start) * 1000, 4)
    row["runner_cpu_ms"] = round((time.process_time() - cpu) * 1000, 4)
    return row


def unavailable(arm, client):
    if arm == "A2" and not hasattr(client, "native_search"):
        return "no_controlled_native_client"
    if arm == "A4" and "docdex_task_context" not in client.tools:
        return "task_context_not_advertised"
    return None


def worker_loop(pipe):
    """Keep process startup outside request timings. The parent owns the daemon."""
    pipe.send("ready")
    while True:
        request = pipe.recv()
        if request is None:
            return
        case, arm, repo, session, budget, timeout, mode, context_aware = request
        client = None
        if session:
            base, headers, seq = session
            client = Client(base, repo)
            client.headers, client.seq = headers, seq
        row = measure(case, arm, repo, client, budget, timeout, mode, context_aware)
        pipe.send((row, client.headers if client else None))


class DeadlineWorker:
    """Bound even a blocked filesystem read without leaving a background scan."""
    def __init__(self, target=worker_loop):
        self.target = target
        self.process = None

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.stop()

    def stop(self):
        if self.process is not None:
            if self.process.is_alive():
                self.process.kill()
            self.process.join()
            self.process.close()
            self.pipe.close()
            self.process = None

    def request(self, case, arm, repo, client, budget, timeout, mode, context_aware=False):
        start = time.perf_counter()
        try:
            if self.process is None:
                self.start()
            session = None
            if client:
                session = (client.base, client.headers, client.seq)
                client.seq += 1
            start = time.perf_counter()
            self.pipe.send((case, arm, repo, session, budget, timeout, mode, context_aware))
            if self.pipe.poll(max(0, timeout - (time.perf_counter() - start))):
                row, headers = self.pipe.recv()
                if client:
                    client.headers = headers
                return row
            failure = "timeout" if self.process.is_alive() else "worker_crash"
        except (EOFError, OSError):
            # Never replay a request whose execution state is unknown.
            failure = "worker_crash"
        elapsed = time.perf_counter() - start
        self.stop()
        row = initial_result(case, mode)
        row.update(failure=failure, wall_ms=round(elapsed * 1000, 4), runner_cpu_ms=None,
                   calls=int(arm != "A0"), mcp_calls=int(client is not None))
        return row

    def start(self):
        ctx = multiprocessing.get_context("spawn")
        self.pipe, child = ctx.Pipe()
        process = ctx.Process(target=self.target, args=(child,))
        try:
            process.start()
        except OSError:
            self.pipe.close()
            raise
        finally:
            child.close()
        self.process = process
        if not self.pipe.poll(30) or self.pipe.recv() != "ready":
            raise RuntimeError("evaluation worker startup failed")


def run(args):
    binary = args.binary.resolve(strict=True)
    reference = None
    if args.check_baseline:
        if args.check_baseline.resolve() == (args.out / "quality.json").resolve():
            raise ValueError("use a separate baseline directory")
        reference = json.loads(args.check_baseline.read_text(encoding="utf-8"))
    metadata = manifest(binary, args)
    args.out.mkdir(parents=True, exist_ok=True)
    raw = args.out / "runs.jsonl"
    rng = random.Random(args.seed)
    with tempfile.TemporaryDirectory(prefix="docdex-probe-") as directory:
        repo = Path(directory).resolve() / "repo"
        restore(repo, CASES[0][0])
        with serve(binary, repo, args.generated_ranking) as probe:
            build, tools = probe.build, probe.tools
            reasons = {arm: unavailable(arm, probe) for arm in ARMS}
            if "docdex_search" not in tools:
                raise RuntimeError("required search tool missing")
    metadata.update(build=build, tools=digest(sorted(tools)), unavailable=reasons)
    metadata["evaluation_protocol_hash"] = protocol_hash(metadata)
    print("Build", build, "generated ranking", args.generated_ranking, flush=True)
    errors = 0
    with raw.open("x", encoding="utf-8") as stream, DeadlineWorker() as worker:
        for rep in range(1, args.repeats + 1):
            for case in CASES:
                arms = list(ARMS)
                rng.shuffle(arms)
                for arm in arms:
                    with tempfile.TemporaryDirectory(prefix="docdex-eval-") as directory:
                        repo = Path(directory).resolve() / "repo"
                        tree = restore(repo, case[0])
                        reason = reasons[arm]
                        use_daemon = arm in ("A3", "A4") and not reason
                        with serve(binary, repo, args.generated_ranking) if use_daemon else nullcontext() as client:
                            if client and (client.build != build or client.tools != tools):
                                raise RuntimeError("build or capabilities changed during benchmark")
                            spec = metadata["cases"][case[0]]
                            if tree != spec["initial_tree"]:
                                raise RuntimeError("fixture changed during benchmark")
                            for cache in CACHES:
                                row = dict(schema=2, manifest=metadata, case=case[0], **spec, arm=arm,
                                           run=rep, cache=cache, unavailable=reason, success=None)
                                if not reason:
                                    row.update(worker.request(case, arm, repo, client, args.budget,
                                                              args.timeout, args.query_mode, args.context_aware))
                                    if row["failure"] not in (None, "oracle", "false_positive", "budget"):
                                        errors += 1
                                    if client:
                                        row.update(index_ms=client.index_ms, state_bytes=client.state_bytes,
                                                   rss_bytes=resident_bytes(client.process))
                                stream.write(json.dumps(row, sort_keys=True) + "\n")
                                stream.flush()
                print(rep, case[0], flush=True)
    rows = write_report(raw, args.out / "baseline.md")
    summary = quality(rows)
    (args.out / "quality.json").write_text(json.dumps(summary, indent=2, sort_keys=True) + "\n",
                                           encoding="utf-8")
    if errors:
        raise SystemExit(f"{errors} failed requests retained in report")
    if reference is not None:
        print("Comparing candidate", summary["build"], summary["generated_ranking"],
              "against", reference.get("build"), reference.get("generated_ranking", "unknown"))
        check_baseline(summary, reference)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--budget", type=int, default=2000)
    parser.add_argument("--timeout", type=float, default=10)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--query-mode", choices=("hint", "natural"), default="hint")
    parser.add_argument("--context-aware", action="store_true", help="Count MCP payloads and use verified context snippets before reading files")
    parser.add_argument("--generated-ranking", choices=GENERATED_RANKING_MODES, default="off",
                        help="Set DOCDEX_GENERATED_RANKING explicitly for isolated daemons")
    parser.add_argument("--check-baseline", type=Path, help="Reference quality.json for the optional CI gate")
    options = parser.parse_args()
    if min(options.budget, options.timeout, options.repeats) <= 0 or not math.isfinite(options.timeout):
        parser.error("budget, timeout and repeats must be positive and finite")
    run(options)
