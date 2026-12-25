"""Regenerate the pilot report from redacted JSONL without a daemon."""
from collections import defaultdict
from itertools import product
import json
import math
from pathlib import Path
import random
from statistics import mean
import sys

from corpus import CASES, case_spec, digest


# Version the evaluation semantics separately from the executable under test.
RANK_LIMIT = 10
SCORING = "literal-tree-or-abstain-v1;rr-first-positive;recall;dcg-exp2;missing-zero"
RETRIEVAL = "same-query-v1;literal-or-mcp;ordered-unique-paths;first-literal-edit"
RETRIEVAL_CONTEXT = "same-query-v4;compact-search;full-mcp-payload;context-first-literal-edit;fallback-file-read-and-search"


def protocol_hash(meta):
    return digest(dict(cases=meta["cases"], arms=meta["arms"], caches=meta["caches"],
                       simulator=meta["model"], query_mode=meta["query_mode"],
                       scoring=SCORING, retrieval=meta.get("retrieval_policy", RETRIEVAL), rank_limit=RANK_LIMIT))


def ranking(paths, grades):
    if not grades:
        return dict(rr=None, recall=None, ndcg=None)
    values = [grades.get(p, 0) for p in list(dict.fromkeys(paths))[:RANK_LIMIT]]

    def dcg(scores):
        return sum((2 ** grade - 1) / math.log2(rank + 2) for rank, grade in enumerate(scores))

    return dict(rr=next((1 / i for i, g in enumerate(values, 1) if g), 0),
                recall=sum(g > 0 for g in values) / len(grades),
                ndcg=dcg(values) / dcg(sorted(grades.values(), reverse=True)[:RANK_LIMIT]))


def percentile(values, p):
    return sorted(values)[math.ceil(len(values) * p) - 1]


def paired(rows, left, right, field):
    grouped = defaultdict(list)
    by_key = {(r["case"], r["run"], r["arm"]): r for r in rows if not r["unavailable"]}
    for (case, rep, arm), a in by_key.items():
        b = by_key.get((case, rep, right))
        if arm == left and b:
            grouped[case].append(b[field] - a[field])
    if not grouped:
        return "n/a"
    diffs = [mean(grouped[key]) for key in sorted(grouped)]
    rng = random.Random(42)
    boot = [mean(rng.choices(diffs, k=len(diffs))) for _ in range(2000)]
    return f"{mean(diffs):.3f} [{percentile(boot, .025):.3f}, {percentile(boot, .975):.3f}]"


def avg(rows, name):
    values = [r[name] for r in rows if r.get(name) is not None]
    return f"{mean(values):.3f}" if values else "n/a"


METRICS = ("rr", "recall", "ndcg")


def rank_summary(rows, key):
    graded = [row for row in rows if row["graded"]]
    answered = [row[key] for row in graded if row[key] is not None]
    return (mean(answered) if answered else None,
            sum(answered) / len(graded) if graded else None,
            len(answered), len(graded))


def validate(rows):
    if not rows:
        raise ValueError("empty pilot")
    meta = rows[0]["manifest"]
    if any(r["schema"] != meta.get("schema") or r["manifest"] != meta for r in rows):
        raise ValueError("mixed schemas or manifests")
    if meta["schema"] == 1:
        # v1 logged only the corpus digest. Never infer expected cases from observations.
        if digest(CASES) != meta["corpus"]:
            raise ValueError("use the matching corpus to replay a v1 pilot")
        cases = {case[0]: case_spec(case) for case in CASES}
        meta = dict(meta, cases=cases, arms=["A0", "A1", "A2", "A3", "A4"],
                    caches=["cold", "warm"], query_mode="hint (legacy)",
                    unavailable={r["arm"]: r["unavailable"] for r in rows})
    elif meta["schema"] != 2:
        raise ValueError("expected schema 2 with declared cases, arms and caches")
    cases, arms, caches = meta["cases"], meta["arms"], meta["caches"]
    fingerprint = protocol_hash(meta)
    if meta.get("evaluation_protocol_hash", fingerprint) != fingerprint:
        raise ValueError("evaluation protocol hash mismatch")
    meta = dict(meta, evaluation_protocol_hash=fingerprint)
    if (not cases or not arms or not caches or len(set(arms)) != len(arms)
            or len(set(caches)) != len(caches) or set(meta["unavailable"]) != set(arms)
            or type(meta["repeats"]) is not int or meta["repeats"] < 1):
        raise ValueError("invalid pilot dimensions")
    expected = set(product(cases, range(1, meta["repeats"] + 1), arms, caches))
    for row in rows:
        key = (row["case"], row["run"], row["arm"], row["cache"])
        if type(row["run"]) is not int or key not in expected:
            raise ValueError(f"duplicate or unexpected observation {key}")
        expected.remove(key)
        spec = cases[row["case"]]
        if meta["schema"] == 1:
            row["graded"] = spec["graded"]
        if any(row[k] != spec[k] for k in ("category", "graded", "initial_tree", "patch_hash", "oracle_hash")):
            raise ValueError(f"mismatched fixture {key}")
        reason = meta["unavailable"][row["arm"]]
        if row["unavailable"] != reason or (row["success"] is None) != bool(reason):
            raise ValueError(f"inconsistent availability {key}")
        if reason:
            continue
        if type(row["success"]) is not bool or row["success"] != (row["failure"] is None):
            raise ValueError(f"invalid outcome {key}")
        scores = [row[k] for k in METRICS]
        if all(v is None for v in scores):
            if row["graded"] and row["failure"] in (None, "oracle", "budget"):
                raise ValueError(f"missing scores {key}")
        elif not row["graded"] or any(type(v) not in (int, float) or not 0 <= v <= 1 for v in scores):
            raise ValueError(f"invalid scores {key}")
    if expected:
        raise ValueError("incomplete pilot")
    for row in rows:
        row["manifest"] = meta
    return meta


def quality(rows):
    meta = validate(rows)
    config = {k: meta[k] for k in ("schema", "corpus", "base", "model", "query_mode", "budget", "timeout_s")}
    scores = {}
    for arm, cache in product(meta["arms"], meta["caches"]):
        if arm not in ("A3", "A4") or meta["unavailable"][arm]:
            continue
        group = [r for r in rows if r["arm"] == arm and r["cache"] == cache]
        scores[f"{arm}/{cache}"] = dict(success=mean(r["success"] for r in group),
                                       **{k: rank_summary(group, k)[1] for k in METRICS})
    config["evaluation_protocol_hash"] = meta["evaluation_protocol_hash"]
    # Ranking is a property of the candidate. Keep it outside the shared
    # protocol so off, shadow and on can be compared on the same fixtures.
    return dict(config=config, scores=scores, build=meta["build"],
                generated_ranking=meta.get("generated_ranking", "unknown"),
                binary_sha256=meta.get("binary_sha256"))


def check_baseline(current, reference):
    if not reference["config"].get("evaluation_protocol_hash"):
        raise ValueError("baseline has no evaluation protocol hash")
    if current["config"] != reference["config"]:
        raise ValueError("incompatible baseline configuration")
    if not reference["scores"] or not set(reference["scores"]) <= set(current["scores"]):
        raise ValueError("missing baseline arm or cache")
    regressions = []
    for group, baseline in reference["scores"].items():
        for key in ("success", *METRICS):
            value = current["scores"][group][key]
            floor = baseline[key]
            if not (0 <= floor <= 1) or value is None or value + 1e-12 < floor:
                regressions.append(f"{group} {key}: {value} below {floor}")
    if regressions:
        raise ValueError("quality regression: " + ", ".join(regressions))


def write_report(raw, output):
    if output.exists() and output.samefile(raw):
        raise ValueError("refusing to overwrite raw data")
    rows = [json.loads(line) for line in raw.read_text(encoding="utf-8").splitlines()]
    meta = validate(rows)
    build = meta["build"]
    lines = ["# Docdex evaluation pilot", "",
             f"Build {build['build_id']} · {build['git_commit']} · {meta['os']} {meta['arch']}",
             f"Generated ranking: {meta.get('generated_ranking', 'unknown')}",
             f"Protocol {meta['evaluation_protocol_hash']} · binary SHA-256 {meta.get('binary_sha256', 'unknown')}",
             f"Simulator {meta['model']} · seed {meta['seed']} · {meta['repeats']} repetitions · "
             f"{len(meta['cases'])} synthetic cases · query mode {meta['query_mode']}.",
             "", "Virtual literal edits and exact tree checks. Input is estimated, not billed tokens. "
             "Cold means first query after setup. Warm repeats the read-only request. "
             "MCP initialization and indexing are outside request timing.", ""]
    for cache in meta["caches"]:
        subset = [r for r in rows if r["cache"] == cache]
        lines += [f"## {cache.title()}", "",
                  "Ranking cells show answered-only / failure-adjusted means.", "",
                  "| Arm | Success | Timeouts | Answered/graded | MRR | Recall@10 | nDCG@10 | Calls | MCP | Input est. | p50 ms | p95 ms | Runner CPU ms | State bytes | Index ms | RSS bytes |",
                  "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"]
        notes = []
        for arm in sorted({r["arm"] for r in subset}):
            group = [r for r in subset if r["arm"] == arm]
            runs = [r for r in group if not r["unavailable"]]
            if not runs:
                notes.append(f"- {arm} unavailable ({group[0]['unavailable']})")
                continue
            times = [r["wall_ms"] for r in runs]
            cells = [arm, f"{sum(r['success'] for r in runs)}/{len(runs)}",
                     str(sum(r["failure"] == "timeout" for r in runs))]
            scores = [rank_summary(runs, k) for k in METRICS]
            cells.append(f"{scores[0][2]}/{scores[0][3]}")
            cells += [" / ".join("n/a" if v is None else f"{v:.3f}" for v in pair[:2]) for pair in scores]
            cells += [avg(runs, k) for k in ("calls", "mcp_calls", "input_estimate")]
            cells += [f"{percentile(times, p):.3f}" for p in (.5, .95)]
            cells += [avg(runs, k) for k in ("runner_cpu_ms", "state_bytes", "index_ms", "rss_bytes")]
            lines.append("| " + " | ".join(cells) + " |")
        lines += ["", *notes, "", "Paired deltas with descriptive 95% case bootstrap intervals", ""]
        for left, right in [("A1", "A3"), ("A3", "A4")]:
            for field in ("success", "calls", "input_estimate", "wall_ms"):
                lines.append(f"- {right} minus {left}, {field} = {paired(subset, left, right, field)}")
        lines += ["", "| Case | Arm | Success | Answered MRR | Failures |", "|---|---|---|---|---|"]
        for key in sorted({(r["case"], r["arm"]) for r in subset if not r["unavailable"]}):
            group = [r for r in subset if (r["case"], r["arm"]) == key]
            failures = sorted({r["failure"] for r in group if r["failure"]})
            lines.append(f"| {key[0]} | {key[1]} | {avg(group, 'success')} | {avg(group, 'rr')} | {', '.join(failures)} |")
        lines.append("")
    lines += ["One synthetic checkout family. No inference about real coding agents or cost savings.",
              "Ranking excludes ungraded queries. Timeouts count as failures. Raw token usage and cost are unknown.", ""]
    output.write_text("\n".join(lines), encoding="utf-8")
    return rows


if __name__ == "__main__":
    write_report(Path(sys.argv[1]), Path(sys.argv[2]))
