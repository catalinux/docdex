import copy
import json
import unittest

from report_agent_pilot import summarize


def fixture():
    manifest = {"kind": "local-agent-pilot", "schema": 1, "cases": {"one": {"category": "symbol"}},
                "arms": ["A3", "A4"], "repeats": 1}
    base = {"case": "one", "run": 1, "success": True, "failure": None,
            "input_tokens": 30, "output_tokens": 4, "model_calls": 1, "tool_calls": 1,
            "mcp_calls": 1, "wall_ms": 10, "cached_tokens": None, "build": {"build_id": "same"}}
    rows = [dict(base, arm="A3", tool_counts={"task_context": 0}),
            dict(base, arm="A4", tool_counts={"task_context": 1})]
    return manifest, rows


class AgentReportTests(unittest.TestCase):
    def test_explicit_cache_counts_are_added_once_including_failed_trials(self):
        manifest, rows = fixture()
        manifest["input_token_semantics"] = "evaluated_plus_cached"
        rows[0]["cached_tokens"] = 20
        rows[1].update(cached_tokens=0, success=False, failure="timeout")
        report = summarize(manifest, rows, aggregate_only=True)
        self.assertEqual(report["arms"]["A3"]["total_input_tokens"], 50)
        self.assertEqual(report["arms"]["A4"]["total_input_tokens"], 30)
        self.assertEqual(report["total_input_tokens"], 80)
        self.assertEqual(report["aggregate_only"]["total_input_savings_percent"], 40)
        self.assertEqual(report["aggregate_only"]["prompt_token_savings_percent"], 0)
        self.assertEqual(report["aggregate_only"]["rollout_gate"], "not_assessed")
        rows[0].update(input_tokens=0, cached_tokens=0)
        self.assertIsNone(summarize(manifest, rows, aggregate_only=True)["aggregate_only"]["total_input_savings_percent"])

    def test_rejects_mixed_cache_and_warmup_measurements(self):
        manifest, rows = fixture()
        rows[0]["cached_tokens"] = 5
        with self.assertRaises(ValueError):
            summarize(manifest, rows)
        manifest["input_token_semantics"] = "evaluated_plus_cached"
        for invalid in [None, -1, True, 2.5]:
            rows[1]["cached_tokens"] = invalid
            with self.assertRaises(ValueError):
                summarize(manifest, rows)
        rows[1]["cached_tokens"] = 0
        manifest["model_warmup"] = False
        rows[0]["model_warmup"] = False
        with self.assertRaises(ValueError):
            summarize(manifest, rows)
        rows[1]["model_warmup"] = False
        self.assertNotIn("model prewarmed", summarize(manifest, rows)["limitations"])

    def test_includes_failures_and_preserves_unknown_input(self):
        manifest, rows = fixture()
        rows[1].update(success=False, failure="timeout")
        result = summarize(manifest, rows)
        self.assertEqual(result["arms"]["A4"]["runs"], 1)
        self.assertEqual(result["arms"]["A4"]["successes"], 0)
        self.assertEqual(result["arms"]["A4"]["failures"][0]["reason"], "timeout")
        self.assertEqual(result["by_case"][0]["A3_only"], 1)
        self.assertEqual(result["by_class"]["symbol"]["A4_successes"], 0)
        self.assertIsNone(result["total_input_tokens"])
        self.assertEqual(result["release_gate"], "not_assessed")

    def test_aggregate_only_reports_paired_gains_without_claiming_total_tokens(self):
        manifest, rows = fixture()
        rows[1]["success"] = False
        rows[1]["failure"] = "timeout"
        result = summarize(manifest, rows, aggregate_only=True)
        aggregate = result["aggregate_only"]
        self.assertEqual(aggregate["paired_runs"], 1)
        self.assertEqual(aggregate["success_regressions_A4"], 1)
        self.assertEqual(aggregate["prompt_token_delta_A4_minus_A3"], 0)
        self.assertIsNone(result["total_input_tokens"])
        self.assertEqual(aggregate["rollout_gate"], "not_assessed")
        self.assertEqual(result["arms"]["A3"]["wall_ms"], 10)
        self.assertEqual(result["arms"]["A4"]["tool_calls"], 1)
        self.assertEqual(result["arms"]["A4"]["mcp_calls"], 1)
        del rows[0]["wall_ms"]
        summarize(manifest, rows)
        with self.assertRaises(ValueError):
            summarize(manifest, rows, aggregate_only=True)

    def test_regular_report_preserves_unknown_failure_label(self):
        manifest, rows = fixture()
        rows[1].update(success=False, failure="private/path/source.rs")
        result = summarize(manifest, rows)
        self.assertEqual(result["arms"]["A4"]["failures"][0]["reason"], "private/path/source.rs")

    def test_aggregate_only_excludes_private_case_category_failure_and_key_names(self):
        manifest, rows = fixture()
        manifest["cases"] = {"private_case_name": {"category": "private-category"}}
        for row in rows:
            row["case"] = "private_case_name"
            row["failure"] = "private/file.rs" if row["arm"] == "A4" else None
            row["success"] = row["arm"] == "A3"
        result = summarize(manifest, rows, aggregate_only=True)
        encoded = json.dumps(result, sort_keys=True)
        for sentinel in ("private_case_name", "private-category", "private/file.rs"):
            self.assertNotIn(sentinel, encoded)
        self.assertEqual(set(result["by_class"]), {"other"})
        self.assertEqual(result["arms"]["A4"]["failures"], {"other": 1})

    def test_rejects_non_integer_run_and_non_finite_wall_time(self):
        manifest, rows = fixture()
        rows[0]["run"] = True
        with self.assertRaises(ValueError):
            summarize(manifest, rows)
        manifest, rows = fixture()
        rows[0]["wall_ms"] = float("nan")
        with self.assertRaises(ValueError):
            summarize(manifest, rows)

    def test_rejects_missing_duplicate_or_mixed_runs(self):
        manifest, rows = fixture()
        for bad in (rows[:1], rows + [copy.deepcopy(rows[0])]):
            with self.assertRaises(ValueError):
                summarize(manifest, bad)
        rows[1]["build"] = {"build_id": "other"}
        with self.assertRaises(ValueError):
            summarize(manifest, rows)

    def test_rejects_inconsistent_or_unmeasured_rows(self):
        manifest, rows = fixture()
        rows[1]["success"] = False
        with self.assertRaises(ValueError):
            summarize(manifest, rows)
        rows[1]["failure"] = "budget"
        rows[1]["input_tokens"] = None
        with self.assertRaises(ValueError):
            summarize(manifest, rows)

    def test_requires_case_category(self):
        manifest, rows = fixture()
        manifest["cases"]["one"] = {}
        with self.assertRaises(ValueError):
            summarize(manifest, rows)

    def test_routing_report_counts_first_choices_and_requires_measurements(self):
        manifest, rows = fixture()
        manifest["context_routing"] = True
        manifest["cases"]["one"]["graded"] = True
        rows[0].update(initial_route="baseline", first_file_correct=False, first_symbol_correct=False)
        rows[1].update(initial_route="open", first_file_correct=True, first_symbol_correct=False)
        report = summarize(manifest, rows)
        self.assertEqual(report["arms"]["A4"]["navigation"],
                         {"graded_runs": 1, "first_file_correct": 1, "first_symbol_correct": 0,
                          "initial_routes": {"open": 1}})
        self.assertEqual(report["by_case"][0]["A4"]["input_evaluated"], 30)
        aggregate = summarize(manifest, rows, aggregate_only=True)
        self.assertEqual(aggregate["by_class"]["symbol"]["navigation"]["A4"]["first_file_correct"], 1)
        self.assertEqual(aggregate["by_class"]["symbol"]["navigation"]["A3"]["first_symbol_correct"], 0)
        del rows[1]["first_symbol_correct"]
        with self.assertRaises(ValueError):
            summarize(manifest, rows)


if __name__ == "__main__":
    unittest.main()
