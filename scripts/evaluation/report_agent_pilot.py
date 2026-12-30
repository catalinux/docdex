"""Validate and summarize a local agent pilot without reading source or transcripts."""
import json
from collections import Counter
import math
from pathlib import Path
import sys

KNOWN_FAILURES = {
    "budget", "oracle", "timeout", "turn_limit", "worker_crash",
    "ValueError", "KeyError", "TypeError", "OSError", "RuntimeError",
}
KNOWN_CLASSES = {"symbol", "trace", "bug", "api", "test", "resume"}

def summarize(manifest, rows, *, aggregate_only=False):
    if manifest.get("kind") != "local-agent-pilot" or manifest.get("schema") != 1:
        raise ValueError("unsupported agent pilot manifest")
    cases, arms, repeats = manifest.get("cases"), manifest.get("arms"), manifest.get("repeats")
    if not isinstance(cases, dict) or not cases or arms != ["A3", "A4"] or type(repeats) is not int or repeats < 1:
        raise ValueError("invalid pilot dimensions")
    if any(not isinstance(spec, dict) or not isinstance(spec.get("category"), str) or not spec["category"]
           for spec in cases.values()):
        raise ValueError("missing case category")
    expected = {(case, arm, n) for case in cases for arm in arms for n in range(1, repeats + 1)}
    routing = manifest.get("context_routing", False)
    measured_cache = manifest.get("input_token_semantics") == "evaluated_plus_cached"
    warm = manifest.get("model_warmup", True)
    if type(warm) is not bool:
        raise ValueError("invalid warmup policy")
    observed = {}
    builds = set()
    for row in rows:
        key = (row.get("case"), row.get("arm"), row.get("run"))
        if (key not in expected or key in observed or type(row.get("success")) is not bool
                or type(row.get("run")) is not int):
            raise ValueError("unexpected, duplicate or invalid pilot row")
        if (row["success"] and row.get("failure") is not None) or (not row["success"] and not row.get("failure")):
            raise ValueError("inconsistent outcome")
        for field in ("input_tokens", "output_tokens", "model_calls", "tool_calls", "mcp_calls"):
            if type(row.get(field)) is not int or row[field] < 0:
                raise ValueError("missing or invalid measurement")
        if (aggregate_only or "wall_ms" in row) and (
                type(row.get("wall_ms")) not in (int, float) or row["wall_ms"] < 0
                or not math.isfinite(row["wall_ms"])):
            raise ValueError("missing or invalid wall measurement")
        counts = row.get("tool_counts")
        if (not isinstance(counts, dict) or type(counts.get("task_context")) is not int
                or counts["task_context"] < 0 or counts["task_context"] > row["mcp_calls"]):
            raise ValueError("missing tool counts")
        cached = row.get("cached_tokens")
        if measured_cache:
            if type(cached) is not int or cached < 0:
                raise ValueError("missing or invalid cache measurement")
        elif cached is not None:
            raise ValueError("undeclared cache measurement")
        if row.get("model_warmup", True) is not warm or not isinstance(row.get("build"), dict):
            raise ValueError("inconsistent warmup policy or build identity")
        if routing:
            allowed = ("baseline",) if key[1] == "A3" else ("open", "task_context", "fallback")
            if row.get("initial_route") not in allowed:
                raise ValueError("missing initial route")
            for field in ("first_file_correct", "first_symbol_correct"):
                value = row[field] if field in row else "missing"
                if (type(value) is not bool if cases[key[0]].get("graded") else value is not None):
                    raise ValueError("missing navigation measurement")
        builds.add(json.dumps(row.get("build"), sort_keys=True))
        observed[key] = row
    if set(observed) != expected or len(builds) != 1:
        raise ValueError("incomplete pilot or inconsistent build")
    summary = {}
    for arm in arms:
        selected = [row for row in rows if row["arm"] == arm]
        summary[arm] = {
            "runs": len(selected), "successes": sum(row["success"] for row in selected),
            "input_evaluated": sum(row["input_tokens"] for row in selected),
            "output_tokens": sum(row["output_tokens"] for row in selected),
            "context_calls": sum(row["tool_counts"].get("task_context", 0) for row in selected),
        }
        if measured_cache:
            cached = sum(row["cached_tokens"] for row in selected)
            summary[arm].update(cached_tokens=cached, total_input_tokens=summary[arm]["input_evaluated"] + cached)
        failed = [row for row in selected if not row["success"]]
        if aggregate_only:
            summary[arm].update(
                wall_ms=round(sum(row["wall_ms"] for row in selected), 3),
                tool_calls=sum(row["tool_calls"] for row in selected),
                mcp_calls=sum(row["mcp_calls"] for row in selected),
                failures=dict(Counter(row["failure"] if row["failure"] in KNOWN_FAILURES else "other"
                                      for row in failed)),
            )
        else:
            failures = Counter((row["case"], row["failure"]) for row in failed)
            summary[arm]["failures"] = [
                {"case": case, "reason": reason, "count": count}
                for (case, reason), count in sorted(failures.items())
            ]
        if routing:
            graded = [row for row in selected if row["first_file_correct"] is not None]
            summary[arm]["navigation"] = {
                "graded_runs": len(graded),
                "first_file_correct": sum(row["first_file_correct"] for row in graded),
                "first_symbol_correct": sum(row["first_symbol_correct"] for row in graded),
                "initial_routes": dict(Counter(row["initial_route"] for row in selected)),
            }
    by_case = []
    by_class = {}
    for case, spec in sorted(cases.items()):
        pairs = [(observed[(case, "A3", n)], observed[(case, "A4", n)])
                 for n in range(1, repeats + 1)]
        item = {"case": case, "category": spec["category"],
                "A3_successes": sum(a["success"] for a, _ in pairs),
                "A4_successes": sum(b["success"] for _, b in pairs),
                "both_succeed": sum(a["success"] and b["success"] for a, b in pairs),
                "A3_only": sum(a["success"] and not b["success"] for a, b in pairs),
                "A4_only": sum(b["success"] and not a["success"] for a, b in pairs),
                "both_fail": sum(not a["success"] and not b["success"] for a, b in pairs)}
        by_case.append(item)
        if routing:
            for index, arm in enumerate(arms):
                case_rows = [pair[index] for pair in pairs]
                item[arm] = {"input_evaluated": sum(row["input_tokens"] for row in case_rows),
                             "output_tokens": sum(row["output_tokens"] for row in case_rows),
                             "first_file_correct": sum(row["first_file_correct"] for row in case_rows) if spec.get("graded") else None,
                             "first_symbol_correct": sum(row["first_symbol_correct"] for row in case_rows) if spec.get("graded") else None}
        category = spec["category"]
        if aggregate_only and category not in KNOWN_CLASSES:
            category = "other"
        group = by_class.setdefault(category, {"cases": 0, "A3_successes": 0, "A4_successes": 0, "runs_per_arm": 0})
        group["cases"] += 1
        group["runs_per_arm"] += repeats
        for arm in arms:
            group[arm + "_successes"] += item[arm + "_successes"]
            if aggregate_only and routing and spec.get("graded"):
                nav = group.setdefault("navigation", {}).setdefault(arm, Counter())
                nav["graded_runs"] += repeats
                for field in ("first_file_correct", "first_symbol_correct"):
                    nav[field] += item[arm][field]
    result = {"arms": summary, "cases": len(cases), "repeats": repeats, "by_class": by_class,
              "cached_tokens": None, "total_input_tokens": None, "release_gate": "not_assessed",
              "limitations": ["synthetic fixtures", "regression tests not run",
                              "model prewarmed" if warm else "cold model per arm; OS cache uncontrolled",
                              "repetitions are not independent cases"]}
    if measured_cache:
        for field in ("cached_tokens", "total_input_tokens"):
            result[field] = sum(summary[arm][field] for arm in arms)
    else:
        result["limitations"].append("cached input unknown")
    if aggregate_only:
        a3_input = summary["A3"]["input_evaluated"]
        a4_input = summary["A4"]["input_evaluated"]
        result["aggregate_only"] = {
            "paired_runs": len(cases) * repeats,
            "success_gains_A4": sum(item["A4_only"] for item in by_case),
            "success_regressions_A4": sum(item["A3_only"] for item in by_case),
            "prompt_token_delta_A4_minus_A3": a4_input - a3_input,
            "prompt_token_savings_percent": round((a3_input - a4_input) * 100 / a3_input, 3) if a3_input else None,
            "interpretation": "evaluated prompt tokens only, cached input is unknown",
            "rollout_gate": "not_assessed",
        }
        if measured_cache:
            baseline, candidate = (summary[arm]["total_input_tokens"] for arm in arms)
            result["aggregate_only"].update(
                interpretation="prompt savings use evaluated tokens; total input includes cached tokens once",
                total_input_savings_percent=round((baseline - candidate) * 100 / baseline, 3) if baseline else None,
            )
    else:
        result["by_case"] = by_case
    return result


def main(directory, *, aggregate_only=False):
    directory = Path(directory)
    manifest = json.loads((directory / "manifest.json").read_text(encoding="utf-8"))
    rows = [json.loads(line) for line in (directory / "runs.jsonl").read_text(encoding="utf-8").splitlines()]
    print(json.dumps(summarize(manifest, rows, aggregate_only=aggregate_only), indent=2, sort_keys=True))


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3) or (len(sys.argv) == 3 and sys.argv[2] != "--aggregate-only"):
        raise SystemExit("usage: report_agent_pilot.py PILOT_DIRECTORY [--aggregate-only]")
    main(sys.argv[1], aggregate_only=len(sys.argv) == 3)
