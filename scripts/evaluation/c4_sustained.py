"""Replay C4 on independent MCP clients with no pause between requests."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack, nullcontext
import hashlib
import io
import json
from pathlib import Path
import random
import subprocess
import sys
import tarfile
import tempfile
from threading import Barrier, Event, Lock
import time

from c4_concurrency import (LEVELS, compare_pages, connect_workers, load_requests,
                            percentile, quality, search)
from checkout import binary_digest, digest, indexed_paths
from compare_identifiers import REVISION, load_samples
from daemon import serve
from validate_c4 import CRATE_SHA256, TOKIO, docdex_followup, tokio_samples


def run_block(clients, samples, reference, seconds, seed, *, phases=None):
    """Use one startup barrier and finish the last shuffled pass before draining."""
    if len(samples) < len(clients) or not clients or (seconds is not None and seconds <= 0):
        raise ValueError("need a positive duration and at least one request per client")
    rng = random.Random(seed)
    order = list(range(len(samples)))
    rng.shuffle(order)
    start = cursor = 0
    lock = Lock()
    stop = Event()

    def begin():
        nonlocal start
        start = time.perf_counter_ns()

    gate = Barrier(len(clients), action=begin, timeout=30)

    def worker(client):
        nonlocal cursor
        rows = []
        gate.wait()
        try:
            while not stop.is_set():
                # Lock only the shared input cursor, never an RPC or page check.
                with lock:
                    if cursor == len(order):
                        if seconds is None or time.perf_counter_ns() - start >= seconds * 1_000_000_000:
                            break
                        rng.shuffle(order)
                        cursor = 0
                    index = order[cursor]
                    cursor += 1
                if phases is None:
                    page, sent, received = search(client, samples[index])
                else:
                    page, sent, received = search(client, samples[index], timings=phases[index])
                if page != reference[index]:
                    raise ValueError(f"unstable page at case {index + 1}")
                rows.append((index, sent, received))
        except BaseException:
            stop.set()
            raise
        return rows

    with ThreadPoolExecutor(max_workers=len(clients)) as pool:
        jobs = [pool.submit(worker, client) for client in clients]
        rows = [row for job in jobs for row in job.result()]
    if any(not job.result() for job in jobs):
        raise ValueError("inactive client")
    return rows, start


def distribution(ms):
    return dict(n=len(ms), p50_ms=round(percentile(ms, .5), 3),
                p95_ms=round(percentile(ms, .95), 3), p99_ms=round(percentile(ms, .99), 3))


def summarize(rows, start, size, width):
    elapsed = max(end for _, _, end in rows) - start
    counts = [0] * size
    thirds = [[], [], []]
    busy = 0
    for i, sent, end in rows:
        counts[i] += 1
        busy += end - sent
        thirds[min(2, 3 * (sent - start) // elapsed)].append((end - sent) / 1e6)
    if min(counts) == 0 or min(counts) != max(counts):
        raise ValueError("incomplete or uneven replay")
    if width > 1 and busy <= elapsed:
        raise ValueError("no sustained overlap")
    return dict(passes=counts[0], seconds=round(elapsed / 1e9, 3),
                requests_s=round(len(rows) * 1e9 / elapsed, 2),
                mean_in_flight=round(busy / elapsed, 3),
                p95_by_third_ms=[round(percentile(ms, .95), 3) if ms else None for ms in thirds])


def compare(clients, groups, seconds, *, levels=LEVELS, rounds=2, restart=None):
    if rounds < 2 or rounds % 2:
        raise ValueError("use an even number of rounds to balance build order")
    samples = [s for group in groups.values() for s in group]
    if len({s["query"].strip() for s in samples}) != len(samples):
        raise ValueError("overlapping query sets")
    if (seconds is None) != (restart is not None):
        raise ValueError("single-pass measurement requires a fresh process for every block")
    pages = {k: [search(group[0], s)[0] for s in samples] for k, group in clients.items()}
    result = dict(quality={}, levels={})
    if restart is not None:
        result["group_digests"] = {label: digest(group) for label, group in groups.items()}
    labels = []
    for label, group in groups.items():
        offset = len(labels)
        labels.extend([label] * len(group))
        before, after = (pages[k][offset:len(labels)] for k in ("before", "after"))
        result["quality"][label] = dict(
            before=quality(group, before), after=quality(group, after),
            changed_pages=sum(a != b for a, b in zip(before, after, strict=True)),
            lost_rank=sum(a > 0 and (b == 0 or b > a)
                          for (a, _, _), (b, _, _) in zip(before, after, strict=True)),
            **compare_pages(group, before, after))

    for width in levels:
        result["levels"][str(width)] = {k: dict(blocks=[]) for k in clients}
    refill_cases = None
    for repeat in range(rounds):
        widths = levels[::-1] if repeat % 2 else levels
        order = ("after", "before") if repeat % 2 else ("before", "after")
        for width in widths:
            seed = 60 + repeat
            for build in order:
                if restart is None:
                    rows, start = run_block(clients[build][:width], samples, pages[build], seconds, seed)
                else:
                    workers = restart(build, width, repeat)
                    phases = [{} for _ in samples]
                    rows, start = run_block(workers, samples, pages[build], None, seed, phases=phases)
                    cases = [i for i, t in enumerate(phases) if "lexical_refill" in t]
                    if refill_cases is not None and cases != refill_cases:
                        raise ValueError("refill cases changed between blocks")
                    refill_cases = cases
                block = summarize(rows, start, len(samples), width)
                block["seed"] = seed
                timings = {label: [] for label in groups}
                for i, sent, end in rows:
                    timings[labels[i]].append((end - sent) / 1e6)
                level = result["levels"][str(width)][build]
                if restart is not None:
                    if block["passes"] != 1 or any("lexical" not in t for t in phases):
                        raise ValueError("expected one instrumented pass per process")
                    # The timing boundary can move when work on the initial
                    # page is deferred. Measure the same requests end to end.
                    subset = {
                        "refill": [phases[i]["lexical_refill"] / 1000 for i in refill_cases],
                        "refill_lexical": [phases[i]["lexical"] / 1000 for i in refill_cases],
                        "refill_mcp": [(end - sent) / 1e6 for i, sent, end in rows
                                       if "lexical_refill" in phases[i]],
                    }
                    for key, ms in subset.items():
                        block[key] = distribution(ms) if ms else {"n": 0}
                        level.setdefault("refill_samples", {}).setdefault(key, []).extend(ms)
                block["latency"] = {label: distribution(ms) for label, ms in timings.items()}
                level["blocks"].append(block)
                for label, ms in timings.items():
                    level.setdefault("samples", {}).setdefault(label, []).extend(ms)
                print(width, build, seed, len(rows), block["mean_in_flight"],
                      {k: v["p95_ms"] for k, v in block["latency"].items()}, flush=True)
    for level in result["levels"].values():
        for stats in level.values():
            stats["pooled"] = {k: distribution(v) for k, v in stats.pop("samples").items()}
            if restart is not None:
                for key, ms in stats.pop("refill_samples").items():
                    stats[key] = distribution(ms) if ms else {"n": 0}
    if refill_cases is not None:
        result["refill_digests"] = {
            label: digest([samples[i] for i in refill_cases if labels[i] == label])
            for label in groups
        }
    return result


def evaluate(binaries, repo, history, seconds, *, levels=LEVELS, rounds=2, settle_ms=0,
             same_index=False):
    hashes = {k: binary_digest(b) for k, b in binaries.items()}
    if len(set(hashes.values())) != 2:
        raise ValueError("expected two distinct builds")
    report = dict(binary_sha256=hashes, corpus=REVISION if history else CRATE_SHA256,
                  minimum_block_seconds=seconds, mode="focused", cutoff=10)
    with ExitStack() as stack:
        cold = seconds is None
        if cold or same_index:
            templates = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        servers = stack.enter_context(ExitStack())

        def start(build, width, **snapshot):
            state = Path(servers.enter_context(tempfile.TemporaryDirectory()))
            first = servers.enter_context(serve(
                binaries[build], repo, "focused", state_root=state, mcp_max_results=10,
                search_timings=cold, **snapshot))
            paths = set(indexed_paths(first))
            fingerprint = digest(sorted(paths))
            if report.setdefault("paths_digest", fingerprint) != fingerprint:
                raise ValueError("indexed files changed between builds")
            return connect_workers(first, width), paths

        clients = {}
        for k in ("before", "after"):
            if same_index and k == "after":
                # The snapshot predates the first server opening its copy.
                clients[k], paths = start(k, max(levels), restore_index=templates / "before")
                report["same_index_per_pair"] = True
            else:
                clients[k], paths = start(k, max(levels),
                                          save_index=templates / k if cold or same_index else None)
            print(k, "ready", flush=True)
        if history:
            if any(s["expected"] and s["expected"] not in paths for s in history):
                raise ValueError("unindexed history target")
            original = load_samples(repo, paths)
            groups = dict(history=history, docdex=original + docdex_followup(repo, paths, original))
            report["workload_digest"] = digest(history)
        else:
            groups = dict(tokio=tokio_samples(paths) + tokio_samples(paths, followup=True))

        def restart(build, width, repeat):
            # Close both reference servers or the previous measured server.
            # Each block starts from a private copy, including the DAG database.
            servers.close()
            source = "after" if repeat % 2 else "before"
            workers, _ = start(build, width, restore_index=templates / source)
            if settle_ms:
                time.sleep(settle_ms / 1000)
            return workers

        if cold:
            report["fresh_process_per_block"] = True
            report["same_index_per_pair"] = True
            report["isolated_state_per_block"] = True
            if settle_ms:
                report["settle_ms"] = settle_ms
        report.update(compare(clients, groups, seconds, levels=levels, rounds=rounds,
                              restart=restart if cold else None))
    if any(binary_digest(b) != hashes[k] for k, b in binaries.items()):
        raise ValueError("binary changed during comparison")
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", type=Path, required=True)
    parser.add_argument("--after", type=Path, required=True)
    corpus = parser.add_mutually_exclusive_group(required=True)
    corpus.add_argument("--repo", type=Path)
    corpus.add_argument("--tokio-crate", type=Path)
    parser.add_argument("--queries", help="Private JSONL file or - for stdin")
    parser.add_argument("--require-confirmed-negatives", action="store_true",
                        help="Require a reviewed history with at least one confirmed negative control")
    duration = parser.add_mutually_exclusive_group()
    # Older argparse versions can miss a conflict when an explicit value
    # is identical to the default. Apply the warm duration after parsing.
    duration.add_argument("--seconds", type=int, help="Minimum seconds per warm block (default: 60)")
    duration.add_argument("--cold", action="store_true", help="Restart before each single shuffled pass")
    parser.add_argument("--same-index", action="store_true",
                        help="Run both warm servers on private copies of the before index")
    parser.add_argument("--settle-ms", type=int, default=0,
                        help="Idle time after connecting clients and before each cold block")
    parser.add_argument("--clients", type=int, choices=LEVELS, help="Run only this concurrency level")
    parser.add_argument("--rounds", type=int, default=2, help="Even number of rounds per level")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    if args.cold and args.same_index:
        parser.error("--cold already uses a shared snapshot for each pair")
    if args.settle_ms < 0 or (args.settle_ms and not args.cold):
        parser.error("--settle-ms requires --cold and a nonnegative delay")
    if args.require_confirmed_negatives and not args.repo:
        parser.error("--require-confirmed-negatives requires --repo and --queries")
    if args.rounds < 2 or args.rounds % 2:
        parser.error("--rounds must be positive and even")
    levels = (args.clients,) if args.clients else LEVELS
    if args.seconds is None and not args.cold:
        args.seconds = 60
    if args.out.exists() or (args.seconds is not None and args.seconds < 1) or bool(args.repo) != bool(args.queries):
        parser.error("use a new report path, positive seconds and --queries only with --repo")
    binaries = dict(before=args.before.resolve(strict=True), after=args.after.resolve(strict=True))
    if args.repo:
        repo = args.repo.resolve(strict=True)
        subprocess.run(["git", "diff", "--quiet", "HEAD"], cwd=repo, check=True)
        if subprocess.check_output(["git", "ls-files", "--others", "--exclude-standard"], cwd=repo):
            raise ValueError("use a clean checkout")
        with (nullcontext(sys.stdin) if args.queries == "-" else open(args.queries, encoding="utf8")) as lines:
            history = load_requests(lines, require_confirmed_negatives=args.require_confirmed_negatives)
        result = evaluate(binaries, repo, history, args.seconds, levels=levels, rounds=args.rounds,
                          settle_ms=args.settle_ms, same_index=args.same_index)
        if args.require_confirmed_negatives:
            result["require_confirmed_negatives"] = True
    else:
        data = args.tokio_crate.read_bytes()
        if hashlib.sha256(data).hexdigest() != CRATE_SHA256:
            parser.error("wrong Tokio crate checksum")
        with tempfile.TemporaryDirectory() as root:
            with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
                archive.extractall(root, filter="data")
            result = evaluate(binaries, Path(root) / TOKIO, None, args.seconds,
                              levels=levels, rounds=args.rounds, settle_ms=args.settle_ms,
                              same_index=args.same_index)
    with args.out.open("x", encoding="utf8") as file:
        json.dump(result, file, indent=2)
        file.write("\n")


if __name__ == "__main__":
    main()
