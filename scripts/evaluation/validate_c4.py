"""Paired native C4 evaluation on a pinned Docdex checkout and the Tokio source crate."""
import argparse
from collections import defaultdict
import hashlib
import io
import json
import math
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile

from checkout import binary_digest, cases, digest, indexed_paths, rank, result_limit
from compare_identifiers import EVIDENCE, REVISION, compare, load_samples, summary
from daemon import serve


MODES = ("on", "focused")
TOKIO = "tokio-1.50.0"
CRATE_SHA256 = "27ad5e34374e03cfffefc301becb44e9dc3c17584f414349ebe29ed26661822d"
QUESTIONS = "9866056c40849e4f5638f8c73b19d00d7b8fd43e785aee3c647c4d03a6cceee8"
FOLLOWUP = "886b39e8f0f0d38bfdc5bc95261774c8bc3d698b221b1469571867c9c7d745da"
DOCDEX_FOLLOWUP = "d0397274604c6a97573a19cada40a3d851b288d078360a09a80608d65b161f7f"


def docdex_followup(repo, indexed, original):
    """Reserve the next 30 descriptions in the same deterministic file order."""
    generated = list(cases(repo, indexed, 60))[120:]
    extra = [s for s in generated if s["kind"] == "description"]
    manual = json.loads((EVIDENCE / "c4-unseen.json").read_text(encoding="utf8"))
    extra.extend(dict(id=digest(row), kind=row[0], query=row[1], expected=row[2]) for row in manual)
    if digest(extra) != DOCDEX_FOLLOWUP:
        raise ValueError("Docdex follow-up questions or targets changed")
    if any(s["expected"] and s["expected"] not in indexed for s in extra):
        raise ValueError("unindexed Docdex follow-up target")
    queries = {s["query"] for s in extra}
    if len(queries) != len(extra) or queries.intersection(s["query"] for s in original):
        raise ValueError("duplicate Docdex follow-up query")
    return extra


def tokio_samples(indexed, *, followup=False):
    if followup:
        evidence = json.loads((EVIDENCE / "c4-followup.json").read_text(encoding="utf8"))
        cases = [row[:3] for row in evidence["cases"]]
    else:
        cases = json.loads((EVIDENCE / "c4-tokio.json").read_text(encoding="utf8"))
    if digest(cases) != (FOLLOWUP if followup else QUESTIONS):
        raise ValueError("Tokio reference queries or targets changed")
    if any(path and path not in indexed for _, _, path in cases):
        raise ValueError("unindexed Tokio target")
    return [dict(id=digest([kind, query, path]), kind=kind, query=query, expected=path)
            for kind, query, path in cases]


def paired(samples, rows, repeats):
    """Count each target once, using every timed request for latency."""
    by_id = {s["id"]: s["kind"] for s in samples}
    expected = {(key, mode, run) for key in by_id for mode in MODES for run in range(repeats)}
    actual = {(r["id"], r["variant"], r["run"]) for r in rows}
    if repeats < 1 or not samples or len(by_id) != len(samples) or actual != expected or len(rows) != len(expected):
        raise ValueError("incomplete or duplicate case, mode or run")
    pages = {}
    timings = defaultdict(list)
    for r in rows:
        key, mode = r["id"], r["variant"]
        page = r["rank"], r["hits"], r["page_digest"]
        if not page[2] or by_id[key] != r["kind"] or pages.setdefault((key, mode), page) != page:
            raise ValueError(f"unstable result for {key} in {mode}")
        timings[r["kind"], mode].append(r)
        timings["all", mode].append(r)

    groups = {}
    for kind in [*dict.fromkeys(by_id.values()), "all"]:
        group = groups[kind] = dict(lost_top10=0, gained_top10=0)
        for mode in MODES:
            stats = summary(timings[kind, mode])
            group[mode] = {k: stats[k] // repeats for k in ("n", "top1", "top10", "absent", "false_positives")}
            group[mode].update(p50_ms=stats["p50_ms"], p95_ms=stats["p95_ms"])
    changes = []
    for i, (key, kind) in enumerate(by_id.items(), 1):
        a, b = (pages[key, mode] for mode in MODES)
        metric = "hits" if kind == "absent" else "rank"
        before, after = (a[1], b[1]) if kind == "absent" else (a[0], b[0])
        if before != after:
            changes.append(dict(case=i, kind=kind, metric=metric, on=before, focused=after))
        if kind != "absent" and bool(before) != bool(after):
            field = "lost_top10" if before else "gained_top10"
            groups[kind][field] += 1
            groups["all"][field] += 1
    return dict(groups=groups, changes=changes)


def check_csv(samples, rows):
    """Guard the description separately from the table.rs trace control."""
    key, = (s["id"] for s in samples
            if s["kind"] == "natural" and s["expected"] == "src/index/table.rs")
    rank = rows[key]["rank"]
    if not 1 <= rank <= 4:
        raise ValueError(f"CSV reader rank regressed: {rank}")
    return rank


def check_descriptions(samples, rows):
    ranks = {s["id"]: rows[s["id"]]["rank"] for s in samples if s["kind"] == "description"}
    if len(ranks) != 30 or not all(1 <= rank <= 10 for rank in ranks.values()):
        raise ValueError("expected every original Docdex description in the top ten")


def check_tokio(samples, extra, rows):
    """Keep the exact listener lookup distinct from the question about accepting connections."""
    ranks = {}
    for label, kind, path, cutoff in [
        ("host", "natural", "src/net/lookup_host.rs", 6),
        ("join_error", "natural", "src/runtime/task/error.rs", 1),
        ("tcp_listener", "exact", "src/net/tcp/listener.rs", 1),
    ]:
        key, = (s["id"] for s in samples if s["kind"] == kind and s["expected"] == path)
        rank = rows[key]["rank"]
        if not 1 <= rank <= cutoff:
            raise ValueError(f"Tokio {label} rank regressed: {rank}")
        ranks[f"focused_{label}_rank"] = rank
    check_coverage(extra, rows)
    return ranks


def check_coverage(samples, rows):
    """Every positive needs its own top-ten hit, every negative an empty page."""
    for sample in samples:
        result = rows[sample["id"]]
        if sample["kind"] == "absent":
            if result["hits"]:
                raise ValueError(f'unexpected hits for {sample["id"]}')
        elif not 1 <= result["rank"] <= 10:
            raise ValueError(f'target rank regressed for {sample["id"]}')


def check_direct(client, samples):
    """Replay the individual MCP route, which also filters excerpts for relevance."""
    rows = {}
    for sample in samples:
        response = client.tool("docdex_search", dict(query=sample["query"], limit=10, repo_only=True), 120)
        hits = response["hits"]
        if len(hits) > 10:
            raise ValueError("unexpected direct page size")
        rows[sample["id"]] = dict(rank=rank([h["path"] for h in hits], sample["expected"]),
                                  hits=len(hits),
                                  page_digest=digest([(h["doc_id"], h["path"], h["score"]) for h in hits]))
    check_coverage(samples, rows)
    return dict(top1=sum(row["rank"] == 1 for row in rows.values()),
                top10=sum(bool(row["rank"]) for row in rows.values()),
                absent=sum(s["kind"] == "absent" for s in samples), pages=digest(rows))


def evaluate(binary, repo, corpus, out, repeats, *, check_followup=False):
    rows = []
    extra_rows = []
    samples = build = paths = None
    name = "docdex" if corpus == REVISION else TOKIO
    binary_hash = binary_digest(binary)
    pages = {}
    for mode in MODES:
        print(name, mode, flush=True)
        with tempfile.TemporaryDirectory() as root:
            with serve(binary, repo, mode, state_root=Path(root), mcp_max_results=10) as client:
                indexed = set(indexed_paths(client))
                if result_limit(client) != 10:
                    raise ValueError("expected ten hits")
                current = tokio_samples(indexed) if corpus == CRATE_SHA256 else load_samples(repo, indexed)
                if corpus == REVISION:
                    baseline = json.loads((EVIDENCE / "c4-performance.json").read_text(encoding="utf8"))
                    if digest(current) != baseline["cases"]:
                        raise ValueError("Docdex case set changed since the dev run")
                if samples is not None and (current != samples or indexed != paths or client.build != build):
                    raise ValueError("cases, indexed paths or build changed between modes")
                samples, build, paths = current, client.build, indexed
                run = compare(client, samples, repeats, native_ranking=mode)
                rows.extend(run)
                if check_followup:
                    extra = (docdex_followup(repo, indexed, samples) if corpus == REVISION
                             else tokio_samples(indexed, followup=True))
                    extra_rows.extend(compare(client, extra, repeats, native_ranking=mode))
                    if corpus == REVISION and mode == "focused":
                        direct = check_direct(client, samples + extra)
        if binary_digest(binary) != binary_hash:
            raise ValueError("binary changed during evaluation")
        pages[mode] = digest(sorted((r["id"], r["run"], r["page_digest"]) for r in run))
        report = dict(corpus=corpus, cases=digest(samples), build=build, binary_sha256=binary_hash,
                      repeats=repeats, cutoff=10, indexed_paths=len(paths), paths_digest=digest(sorted(paths)))
        with (out / f"{name}-{mode}.json").open("x", encoding="utf8") as file:
            json.dump(dict(report, rows=run), file)
    result = dict(report, page_digest=pages, **paired(samples, rows, repeats))
    if check_followup:
        focused = {r["id"]: r for r in rows + extra_rows if r["variant"] == "focused"}
        check_coverage(samples, focused)
        is_docdex = corpus == REVISION
        result["followup"] = dict(questions=DOCDEX_FOLLOWUP if is_docdex else FOLLOWUP,
                                  **paired(extra, extra_rows, repeats))
        filename = "docdex-followup.json" if is_docdex else "followup.json"
        with (out / filename).open("x", encoding="utf8") as file:
            json.dump(extra_rows, file)
        if is_docdex:
            result["focused_direct"] = direct
            result["focused_csv_rank"] = check_csv(samples, focused)
            check_descriptions(samples, focused)
            check_coverage(extra, focused)
        else:
            result.update(check_tokio(samples, extra, focused))
    return result


def check_p95(series, key, rounds):
    samples = series.get(key)
    if not isinstance(samples, list) or len(samples) != rounds:
        raise ValueError(f"expected {rounds} values for {key}")
    for value in [series.get("p95"), *samples]:
        if (type(value) not in (int, float) or value < 0
                or (isinstance(value, float) and not math.isfinite(value))):
            raise ValueError(f"invalid p95 in {key}")


def history_latency(history):
    """Keep block and paired observations separate, even when they disagree."""
    summary = {}
    for width in ("1", "4", "8"):
        builds = ("before", "after")
        block = {b: history["measurements"][b][width]["p95"] for b in builds}
        paired = {b: history["paired_waves"][width][b]["p95"] for b in builds}
        row = dict(measurements=block, paired_waves=paired)
        row["opposite_directions"] = (
            block["after"] > block["before"] and paired["after"] < paired["before"]
            or block["after"] < block["before"] and paired["after"] > paired["before"]
        )
        summary[width] = row
    return summary


def check_history_report(report, reference):
    """Check public focused-build aggregates against the original concurrent replay."""
    candidate = report["binary_sha256"]["after"]
    if not re.fullmatch(r"[0-9a-f]{64}", candidate) or candidate == reference["binary_sha256"]:
        raise ValueError("expected a distinct candidate binary digest")
    if (report["mode"] != "focused" or report["cutoff"] != reference["cutoff"]
            or report["workload_digest"] != reference["workload_digest"]
            or report["binary_sha256"]["before"] != reference["binary_sha256"]):
        raise ValueError("history baseline mismatch")
    timed = 0
    recovered = {}
    for name in ("history", "docdex", "tokio"):
        data = report["results"][name]
        source = reference[TOKIO] if name == "tokio" else reference
        if any(data[key] != source[key] for key in ("corpus", "paths_digest")):
            raise ValueError(f"{name}: corpus or indexed paths changed")
        focused = source["modes"]["focused"]
        if name != "tokio":
            focused = focused["history" if name == "history" else "controls"]
        baseline = focused["quality"]
        size = sum(group["n"] for group in baseline.values())
        routes = ("direct",) if name == "history" else ("direct", "batch")
        for route in routes:
            pair = data[route]
            if pair["before"] != baseline or pair["after"].keys() != baseline.keys():
                raise ValueError(f"{name}/{route}: different reference or groups")
            gains = 0
            for kind, old in baseline.items():
                current = pair["after"][kind]
                if kind in ("absent", "unjudged"):
                    if current != old:
                        raise ValueError(f"{name}/{route}: {kind} controls or labels changed")
                    continue
                if (current["n"] != old["n"] or current["top10"] != old["n"]
                        or not old["top1"] <= current["top1"] <= old["n"]):
                    raise ValueError(f"{name}/{route}: incomplete coverage or regression for {kind}")
                delta = old["n"] - old["top10"]
                gains += delta
                if name == "history" and delta:
                    recovered[kind] = delta
            if pair["top10_gains"] != gains or pair["lost_rank"] != 0:
                raise ValueError(f"{name}/{route}: inconsistent gains or rank loss")

        for build in ("before", "after"):
            if name == "history":
                if data["first_pass_8"][build]["n"] != size:
                    raise ValueError("incomplete first pass")
                timed += size
            for width in ("1", "4", "8"):
                block = data["measurements"][build][width]
                wave = data["paired_waves"][width][build]
                rounds = 8 if name == "tokio" else 4
                check_p95(block, "p95_per_round", 4)
                check_p95(wave, "p95_by_round", rounds)
                if (block["n"] != 4 * size
                        or block["full_waves"] != 4 * (size // int(width))
                        or block["overlap"] != block["full_waves"]
                        or wave["n"] != rounds * size):
                    raise ValueError(f"{name}/{build}/{width}: incomplete timing series")
                timed += block["n"] + wave["n"]
    if timed != report["protocol"]["calls_timed"]:
        raise ValueError("timed call count mismatch")
    return dict(recovered_top10=recovered, calls_timed=timed)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--history-report", help="Check public c4-history.json offline (or - for stdin)")
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--repo", type=Path)
    parser.add_argument("--tokio-crate", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--check-followup", action="store_true",
                        help="Check known regressions and replay 50 extra Docdex and 16 extra Tokio cases")
    args = parser.parse_args()
    replay = (args.binary, args.repo, args.tokio_crate, args.out)
    if args.history_report is not None:
        if any(replay) or args.check_followup:
            parser.error("--history-report cannot be combined with replay options")
        try:
            reference = json.loads((EVIDENCE / "c4-concurrency.json").read_text(encoding="utf8"))
            raw = sys.stdin.buffer.read() if args.history_report == "-" else Path(args.history_report).read_bytes()
            report = json.loads(raw)
            result = check_history_report(report, reference)
            result["history_p95_ms"] = history_latency(report["results"]["history"])
            print(json.dumps(result))
        except (OSError, KeyError, TypeError, AttributeError, ValueError) as error:
            parser.error(f"invalid C4 history report: {error}")
        return
    if not all(replay):
        parser.error("replay requires --binary, --repo, --tokio-crate and --out")
    binary, repo = args.binary.resolve(strict=True), args.repo.resolve(strict=True)
    subprocess.run(["git", "diff", "--quiet", "HEAD"], cwd=repo, check=True)
    if subprocess.check_output(["git", "ls-files", "--others", "--exclude-standard"], cwd=repo):
        parser.error("use a clean checkout")
    data = args.tokio_crate.read_bytes()
    if hashlib.sha256(data).hexdigest() != CRATE_SHA256:
        parser.error("wrong Tokio crate checksum")
    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory() as root:
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
            archive.extractall(root, filter="data")
        docdex = evaluate(binary, repo, REVISION, args.out, 3, check_followup=args.check_followup)
        tokio = evaluate(binary, Path(root) / TOKIO, CRATE_SHA256, args.out, 3,
                         check_followup=args.check_followup)
    if docdex["binary_sha256"] != tokio["binary_sha256"] or docdex["build"] != tokio["build"]:
        raise ValueError("expected the same build for both projects")
    with (args.out / "c4-release.json").open("x", encoding="utf8") as file:
        json.dump({"docdex": docdex, TOKIO: tokio}, file, indent=2)
        file.write("\n")


if __name__ == "__main__":
    main()
