import copy
import unittest

from report_agent_pilot import summarize


def fixture():
    manifest = {"kind": "local-agent-pilot", "schema": 1, "cases": {"one": {"category": "symbol"}},
                "arms": ["A3", "A4"], "repeats": 1}
    base = {"case": "one", "run": 1, "success": True, "failure": None,
            "input_tokens": 30, "output_tokens": 4, "model_calls": 1, "tool_calls": 1,
            "mcp_calls": 1, "cached_tokens": None, "build": {"build_id": "same"}}
    rows = [dict(base, arm="A3", tool_counts={"task_context": 0}),
            dict(base, arm="A4", tool_counts={"task_context": 1})]
    return manifest, rows


class AgentReportTests(unittest.TestCase):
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
        del rows[1]["first_symbol_correct"]
        with self.assertRaises(ValueError):
            summarize(manifest, rows)


if __name__ == "__main__":
    unittest.main()
