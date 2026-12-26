"""Run the C4 comparisons on the pinned Docdex checkout, with independent timed requests."""
import argparse
from collections import Counter
import csv
import json
import math
from pathlib import Path
import random
import subprocess
import tempfile
import time

from checkout import (batch_hits, binary_digest, cases, digest, identifier_trial, indexed_paths,
                      rank, result_limit, validate_pairs)
from daemon import serve


REVISION = "4d00743df22cea4461c76e51b3266c90397e1d6c"
EVIDENCE = Path(__file__).resolve().parents[2] / "docs/roadmap/evidence"
VARIANTS = ("on", "symbols", "fusion", "combined", "bounded")


def load_samples(repo, indexed):
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()
    if revision != REVISION:
        raise ValueError("the C4 corpus requires the pinned Docdex revision")
    generated = list(cases(repo, indexed, 30))
    with (EVIDENCE / "c4.csv").open(encoding="utf8", newline="") as stream:
        validate_pairs(generated, csv.DictReader(stream))
    manual = json.loads((EVIDENCE / "c4-queries.json").read_text(encoding="utf8"))
    samples = []
    for kind, query, target in manual:
        if not query.strip() or kind not in {"natural", "partial_trace", "absent"}:
            raise ValueError("invalid C4 query")
        if (target is None) != (kind == "absent") or (target is not None and target not in indexed):
            raise ValueError("missing or unindexed C4 target")
        samples.append(dict(id=digest([kind, query, target]), kind=kind, query=query, expected=target))
    if Counter(s["kind"] for s in samples) != {"natural": 16, "partial_trace": 4, "absent": 4}:
        raise ValueError("incomplete C4 query set")
    if len({s["query"] for s in samples}) != len(samples):
        raise ValueError("duplicate C4 queries")
    return samples + generated


def retrieve(client, query, variant):
    if variant not in VARIANTS:
        raise ValueError("unknown variant")
    paths = [hit["path"] for hit in batch_hits(client, [query], 10)[0]]
    if variant == "on":
        return paths, 1, 0
    fused, promoted, combined, extra, calls = identifier_trial(
        client, query, paths, 10, fusion=variant != "symbols",
        symbols=variant != "fusion", bounded=variant == "bounded")
    result = {"fusion": fused, "symbols": promoted}.get(variant, combined)
    return result, 1 + extra, calls


def compare(client, samples, repeats, native_ranking=None):
    rng = random.Random(42)
    rows = []
    for run in range(repeats):
        order = list(samples)
        rng.shuffle(order)
        for sample in order:
            variants = [native_ranking] if native_ranking else list(VARIANTS)
            rng.shuffle(variants)
            for variant in variants:
                start = time.perf_counter()
                if native_ranking:
                    hits = batch_hits(client, [sample["query"]], 10)[0]
                    paths = [hit["path"] for hit in hits]
                    searches, calls = 1, 0
                else:
                    paths, searches, calls = retrieve(client, sample["query"], variant)
                ms = round((time.perf_counter() - start) * 1000, 3)
                rows.append(dict(id=sample["id"], kind=sample["kind"], run=run, variant=variant,
                                 rank=rank(paths, sample["expected"]), hits=len(paths),
                                 searches=searches, symbol_calls=calls, ms=ms))
                if native_ranking:
                    # Check the whole page, including ties and rows within the same file.
                    # Hash outside the timed request and never export the actual hits.
                    rows[-1]["page_digest"] = digest([
                        (h["doc_id"], h["path"], h["score"]) for h in hits
                    ])
    return rows


def check_pages(reference, candidate):
    """Reject any result drift between builds of the same native ranking."""
    for key in ("corpus", "cases", "cutoff", "repeats"):
        if reference[key] != candidate[key]:
            raise ValueError(f"incompatible native reports: {key}")

    def pages(report):
        result = {}
        for row in report["rows"]:
            key = row["id"], row["run"], row["variant"]
            if key in result or not row.get("page_digest"):
                raise ValueError("duplicate or unrecorded result page")
            result[key] = row["kind"], row["rank"], row["hits"], row["page_digest"]
        if not result:
            raise ValueError("empty native report")
        return result

    before, after = pages(reference), pages(candidate)
    if before.keys() != after.keys():
        raise ValueError("native cases, repetitions or ranking changed")
    for key, page in before.items():
        if page != after[key]:
            raise ValueError(f"native result page changed for {key}")


def summary(rows):
    timings = sorted(r["ms"] for r in rows)
    positive = [r for r in rows if r["kind"] != "absent"]
    return dict(n=len(positive), top1=sum(r["rank"] == 1 for r in positive),
                top10=sum(bool(r["rank"]) for r in positive),
                absent=sum(r["kind"] == "absent" for r in rows),
                false_positives=sum(r["kind"] == "absent" and r["hits"] > 0 for r in rows),
                searches=sum(r["searches"] for r in rows), symbol_calls=sum(r["symbol_calls"] for r in rows),
                p50_ms=timings[math.ceil(len(rows)*.5)-1], p95_ms=timings[math.ceil(len(rows)*.95)-1])


def summaries(rows):
    groups = {"manual": {"natural", "partial_trace", "absent"},
              "generated": {"symbol", "description", "path", "trace"},
              "natural": {"natural"}}
    variants = sorted({row["variant"] for row in rows})
    return {group: {v: summary([r for r in rows if r["variant"] == v and r["kind"] in kinds])
                    for v in variants}
            for group, kinds in groups.items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--native-ranking", choices=("on", "focused"),
                        help="Measure only this daemon ranking without client-side experiments")
    parser.add_argument("--check-pages", type=Path,
                        help="Require the same ranked document IDs, paths and scores as a native report")
    args = parser.parse_args()
    if args.check_pages and not args.native_ranking:
        parser.error("--check-pages requires --native-ranking")
    reference = json.loads(args.check_pages.read_text(encoding="utf8")) if args.check_pages else None
    if args.repeats < 1 or args.out.exists():
        parser.error("use positive repeats and a new output file")
    repo = args.repo.resolve(strict=True)
    binary = args.binary.resolve(strict=True)
    with tempfile.TemporaryDirectory() as root:
        with serve(binary, repo, args.native_ranking or "on", state_root=Path(root), mcp_max_results=10) as client:
            if result_limit(client) != 10:
                raise ValueError("expected ten hits")
            samples = load_samples(repo, set(indexed_paths(client)))
            rows = compare(client, samples, args.repeats, args.native_ranking)
            report = dict(corpus=REVISION, cases=digest(samples), build=client.build,
                          binary_sha256=binary_digest(binary), repeats=args.repeats, cutoff=10)
    report["summary"] = summaries(rows)
    if reference is not None:
        check_pages(reference, dict(report, rows=rows))
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("x", encoding="utf8") as stream:
        json.dump(dict(report, rows=rows), stream)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
