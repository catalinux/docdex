"""Replay private search requests and pinned C4 controls on isolated local daemons."""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext
import json
import math
from pathlib import Path
import random
import subprocess
import sys
import tempfile
from threading import Barrier
import time

from checkout import batch_hits, binary_digest, digest, indexed_paths, rank
from compare_identifiers import REVISION, load_samples
from daemon import Client, serve
from validate_c4 import docdex_followup


LEVELS = (1, 4, 8)
SEED = 42
PROBE_LIMIT = 40


def load_requests(lines):
    """Missing expected means unjudged. Explicit null denotes a negative control."""
    samples = []
    seen = set()
    for number, line in enumerate(lines, 1):
        row = json.loads(line)
        query = row.get("query") if isinstance(row, dict) else None
        if not isinstance(query, str) or not query.strip() or query in seen:
            raise ValueError(f"invalid or duplicate query on line {number}")
        seen.add(query)
        confirmed_negative = row.get("confirmed_negative", False)
        if not isinstance(confirmed_negative, bool):
            raise ValueError(f"invalid confirmed_negative on line {number}")
        if "expected" not in row:
            kind = "unjudged"
            if confirmed_negative:
                raise ValueError(f"unjudged query cannot be a confirmed negative on line {number}")
        elif row["expected"] is None:
            kind = "absent"
            confirmed_negative = True
        else:
            kind = row.get("kind", "description")
            if (not isinstance(row["expected"], str) or not row["expected"]
                    or kind not in ("identifier", "terms", "description")):
                raise ValueError(f"invalid target on line {number}")
            if confirmed_negative:
                raise ValueError(f"positive target cannot be a confirmed negative on line {number}")
        samples.append(dict(query=query, expected=row.get("expected"), kind=kind,
                            confirmed_negative=confirmed_negative))
    if not samples:
        raise ValueError("empty replay")
    return samples


def confirmed_negative_summary(samples, pages=None):
    """Summarize explicitly confirmed negative controls without exposing queries."""
    controls = [sample for sample in samples if sample["kind"] == "absent"]
    if any(not sample.get("confirmed_negative", False) for sample in controls):
        raise ValueError("negative controls must be explicitly confirmed")
    result = dict(confirmed=len(controls))
    if pages is not None:
        selected = [page for sample, page in zip(samples, pages, strict=True)
                    if sample["kind"] == "absent"]
        result["false_positives"] = sum(size > 0 for _, size, _ in selected)
    return result


def percentile(samples, fraction):
    return sorted(samples)[math.ceil(len(samples) * fraction) - 1]


def connect_workers(first, count):
    # Each client owns mutable RPC IDs, headers and an opener. Never share them
    # between simultaneous requests, even when they use the same local index.
    clients = [first]
    while len(clients) < count:
        client = Client(first.base, first.repo)
        client.rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                                  "clientInfo": {"name": "c4-load", "version": "1"},
                                  "rootUri": first.repo.as_uri()})
        clients.append(client)
    return clients


def search(client, sample, barrier=None, *, limit=10):
    args = dict(query=sample["query"], limit=limit, repo_only=True)
    if barrier is not None:
        barrier.wait(timeout=30)
    start = time.perf_counter_ns()
    response = client.tool("docdex_search", args, 120)
    end = time.perf_counter_ns()
    hits = response["hits"]
    if len(hits) > limit:
        raise ValueError("direct search exceeded the requested limit")
    page = digest([(h["doc_id"], h["path"], h["score"], h.get("line_start"),
                    h.get("line_end"), h.get("snippet")) for h in hits])
    return (rank([h["path"] for h in hits], sample["expected"]), len(hits), page), start, end


def check_probe_limits(client):
    tools = client.rpc("tools/list", {}, 30)["tools"]
    for name in ("docdex_search", "docdex_batch_search"):
        tool = next((t for t in tools if t["name"] == name), None)
        if not tool or tool["inputSchema"]["properties"]["limit"].get("maximum", 0) < PROBE_LIMIT:
            raise ValueError(f"{name} must allow {PROBE_LIMIT} hits for diagnostics")


def batch_rank(client, sample, limit):
    # The batch handler trims its echoed queries before batch_hits checks order.
    hits, = batch_hits(client, [sample["query"].strip()], limit)
    return rank([hit["path"] for hit in hits], sample["expected"])


def diagnose_misses(client, samples, off, focused):
    """Probe only judged direct misses. Keep joint ranks, never private case identifiers."""
    misses = [(old[0], sample, new) for sample, old, new in zip(samples, off, focused, strict=True)
              if sample["expected"] is not None and not new[0]]
    groups = Counter()
    # Investigate regressions first. A wider limit can also change the candidate pool.
    for previous, sample, page in sorted(misses, key=lambda row: not row[0]):
        if search(client, sample)[0] != page:
            raise ValueError("unstable direct page during diagnosis")
        wide = search(client, sample, limit=PROBE_LIMIT)[0][0]
        batch10 = batch_rank(client, sample, 10)
        batch40 = batch_rank(client, sample, PROBE_LIMIT)
        groups[previous, sample["kind"], wide, batch10, batch40] += 1

    rows = []
    for (previous, kind, wide, batch10, batch40), count in sorted(groups.items(), reverse=True):
        if batch10:
            signal = "route_difference"
        elif wide:
            signal = "below_top10" if wide > 10 else "limit_sensitive"
        elif batch40:
            signal = "wide_batch_only"
        else:
            signal = "not_observed"
        rows.append(dict(n=count, kind=kind, off10=previous, direct40=wide,
                         batch10=batch10, batch40=batch40, signal=signal))
    return dict(n=len(misses), lost_top10=sum(bool(old) for old, _, _ in misses),
                empty_page=sum(not page[1] for _, _, page in misses),
                in_direct40=sum(row["n"] for row in rows if row["direct40"]),
                in_batch10=sum(row["n"] for row in rows if row["batch10"]), groups=rows)


def quality(samples, pages):
    groups = {}
    for kind in sorted({s["kind"] for s in samples}):
        selected = [page for s, page in zip(samples, pages, strict=True) if s["kind"] == kind]
        stats = groups[kind] = dict(n=len(selected))
        if kind == "absent":
            stats["false_positives"] = sum(size > 0 for _, size, _ in selected)
        elif kind != "unjudged":
            stats.update(top1=sum(pos == 1 for pos, _, _ in selected),
                         top10=sum(pos > 0 for pos, _, _ in selected))
    return groups


def measure(pool, clients, samples, reference, width, run):
    order = list(range(len(samples)))
    random.Random(SEED + run).shuffle(order)
    timings = []
    overlap = 0
    started = time.perf_counter()
    for offset in range(0, len(order), width):
        indices = order[offset:offset + width]
        gate = Barrier(len(indices))
        jobs = [pool.submit(search, client, samples[i], gate)
                for client, i in zip(clients[:len(indices)], indices, strict=True)]
        results = [job.result() for job in jobs]
        for i, (page, start, end) in zip(indices, results, strict=True):
            if page != reference[i]:
                raise ValueError(f"unstable page at case {i + 1}, width {width}, round {run + 1}")
            timings.append((end - start) / 1e6)
        if len(indices) == width and max(r[1] for r in results) < min(r[2] for r in results):
            overlap += 1
    elapsed = time.perf_counter() - started
    if not overlap:
        raise ValueError(f"no observed overlap at width {width}")
    return timings, elapsed, overlap


def replay(clients, samples, repeats):
    if len(samples) < max(LEVELS) or repeats < 1:
        raise ValueError("need a full wave of requests and at least one repeat")
    # The untimed serial pass defines page identity, never the expected target.
    pages = [search(clients[0], s)[0] for s in samples]
    measurements = {width: [] for width in LEVELS}
    with ThreadPoolExecutor(max_workers=max(LEVELS)) as pool:
        for run in range(repeats):
            shift = run % len(LEVELS)
            for width in LEVELS[shift:] + LEVELS[:shift]:
                measurements[width].append(measure(pool, clients, samples, pages, width, run))
    levels = {}
    for width, rounds in measurements.items():
        ms = [t for times, _, _ in rounds for t in times]
        levels[str(width)] = dict(requests=len(ms), p50_ms=round(percentile(ms, .5), 3),
                                  p95_ms=round(percentile(ms, .95), 3),
                                  p95_by_round_ms=[round(percentile(r[0], .95), 3) for r in rounds],
                                  requests_per_second=round(len(ms) / sum(r[1] for r in rounds), 2),
                                  overlapping_waves=sum(r[2] for r in rounds),
                                  full_waves=repeats * (len(samples) // width))
    return dict(quality=quality(samples, pages), levels=levels), pages


def compare_pages(samples, baseline, pages):
    pairs = [(old[0], new[0]) for old, new in zip(baseline, pages, strict=True)]
    result = dict(gained_top10=sum(not a and bool(b) for a, b in pairs),
                  lost_top10=sum(bool(a) and not b for a, b in pairs))
    negatives = [(bool(old[1]), bool(new[1]))
                 for s, old, new in zip(samples, baseline, pages, strict=True)
                 if s["kind"] == "absent"]
    if negatives:
        result.update(new_false_positives=negatives.count((False, True)),
                      cleared_false_positives=negatives.count((True, False)))
    return result


def evaluate(binary, repo, history, repeats, *, diagnose=False):
    subprocess.run(["git", "diff", "--quiet", "HEAD"], cwd=repo, check=True)
    if subprocess.check_output(["git", "ls-files", "--others", "--exclude-standard"], cwd=repo):
        raise ValueError("use a clean checkout")
    sha = binary_digest(binary)
    report = dict(corpus=REVISION, binary_sha256=sha, workload_digest=digest(history),
                  repeats=repeats, seed=SEED, cutoff=10, modes={})
    baseline = {}
    for mode in ("off", "focused"):
        with tempfile.TemporaryDirectory() as state:
            with serve(binary, repo, mode, state_root=Path(state),
                       mcp_max_results=PROBE_LIMIT if diagnose else 10) as first:
                if diagnose:
                    check_probe_limits(first)
                paths = set(indexed_paths(first))
                if report.setdefault("paths_digest", digest(sorted(paths))) != digest(sorted(paths)):
                    raise ValueError("indexed files changed between modes")
                if any(s["expected"] and s["expected"] not in paths for s in history):
                    raise ValueError("unindexed replay target")
                original = load_samples(repo, paths)
                controls = original + docdex_followup(repo, paths, original)
                clients = connect_workers(first, max(LEVELS))
                results = report["modes"][mode] = {}
                mode_pages = {}
                for label, samples in (("history", history), ("controls", controls)):
                    print(mode, label, len(samples), flush=True)
                    result, pages = replay(clients, samples, repeats)
                    result["negative_controls"] = confirmed_negative_summary(samples, pages)
                    mode_pages[label] = pages
                    if mode == "focused":
                        result.update(compare_pages(samples, baseline[label], pages))
                    results[label] = result
                if mode == "off":
                    baseline = mode_pages
                elif diagnose:
                    # Keep extra RPCs outside both timed workloads, including controls.
                    results["history"]["misses"] = diagnose_misses(
                        first, history, baseline["history"], mode_pages["history"])
        if binary_digest(binary) != sha:
            raise ValueError("binary changed during replay")
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--repo", type=Path, required=True)
    parser.add_argument("--queries", required=True, help="Local JSONL file or - for stdin")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--diagnose-misses", action="store_true",
                        help="Probe focused history misses after timing, with direct and batch limits 10/40")
    args = parser.parse_args()
    if args.out.exists():
        parser.error("use a new report path")
    with (nullcontext(sys.stdin) if args.queries == "-" else open(args.queries, encoding="utf8")) as lines:
        history = load_requests(lines)
    report = evaluate(args.binary.resolve(strict=True), args.repo.resolve(strict=True), history, args.repeats,
                      diagnose=args.diagnose_misses)
    with args.out.open("x", encoding="utf8") as file:
        json.dump(report, file, indent=2)
        file.write("\n")


if __name__ == "__main__":
    main()
