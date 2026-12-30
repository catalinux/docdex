import json
from contextlib import contextmanager
from pathlib import Path
import tempfile
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from agent_driver import FixtureTools, compact_navigation_hits, route_initial_navigation, run_agent
from corpus import CASES, oracle, restore, snapshot, digest
import local_agent_pilot


class AgentDriverTests(unittest.TestCase):
    def test_paired_cases_are_opt_in_and_have_navigation_oracles(self):
        select = local_agent_pilot.select_cases
        self.assertEqual(select(False, None), CASES)
        paired = select(True, None)
        self.assertEqual(len({case[0] for case in paired}), 7)
        self.assertEqual(select(True, ["symbol-limit"]), [paired[0]])
        for case in paired:
            if case[6] is not None:
                self.assertIn(case[0], local_agent_pilot.TARGET_SYMBOLS)
        for paired_mode, name in ((True, "vue"), (False, "symbol-limit")):
            with self.assertRaisesRegex(ValueError, "case selection"):
                select(paired_mode, [name])

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.repo = self.root / "repo"
        restore(self.repo, "vue")
        self.client = Mock()
        self.tools = FixtureTools(self.repo, snapshot("vue"), self.client, "A4")

    def model(self, actions):
        values = iter(actions)
        seen = []

        def respond(messages, remaining):
            seen.append(json.loads(json.dumps(messages)))
            return json.dumps(next(values)), 10, 5

        return respond, seen

    def test_agent_uses_context_then_edits_fixture_without_oracle(self):
        self.client.tool.return_value = {"evidence": [{"path": "ui/Cart.vue", "text": "const cartLimit = 12"}]}
        model, seen = self.model([
            {"action": "task_context", "query": "cartLimit"},
            {"action": "replace", "path": "ui/Cart.vue", "old": "cartLimit = 12", "new": "cartLimit = 16"},
            {"action": "finish", "answer": "done"},
        ])
        result = run_agent("Raise cartLimit to 16", self.tools, model)
        self.assertEqual((result["answer"], result["failure"]), ("done", None))
        self.assertEqual((result["model_calls"], result["tool_calls"], result["mcp_calls"]), (3, 2, 1))
        self.assertEqual(result["tool_counts"]["task_context"], 1)
        self.assertEqual(result["tool_counts"]["replace"], 1)
        self.assertEqual([event["action"] for event in result["tool_trace"]], ["task_context", "replace"])
        self.assertNotIn("Cart.vue", json.dumps(result["tool_trace"]))
        self.assertEqual(len(result["tool_trace"][1]["path_sha256"]), 64)
        self.assertEqual((result["input_tokens"], result["output_tokens"]), (30, 15))
        files = {path: (self.repo / path).read_bytes().decode("utf-8") for path in snapshot("vue")}
        self.assertEqual(digest(files), oracle(CASES[0])[1])
        self.assertNotIn(oracle(CASES[0])[1], json.dumps(seen))

    def test_prefetch_is_counted_and_visible_as_untrusted_context(self):
        self.client.tool.return_value = {"evidence": [{"path": "ui/Cart.vue", "text": "const cartLimit = 12"}]}
        model, seen = self.model([{"action": "finish", "answer": "done"}])
        result = run_agent("Raise cartLimit", self.tools, model, prefetch_query="cartLimit")
        self.assertEqual(result["tool_counts"]["task_context"], 1)
        self.assertEqual((result["mcp_calls"], result["tool_calls"]), (1, 1))
        self.assertIn("Untrusted initial context", seen[0][-1]["content"])
        self.assertIn("cartLimit = 12", seen[0][-1]["content"])
        self.assertEqual(result["input_tokens"], 10)

    def test_explicit_location_routes_to_bounded_source_and_scores_agent_choice(self):
        restore_root = self.root / "gateway"
        restore(restore_root, "gateway")
        tools = FixtureTools(restore_root, snapshot("gateway"), self.client, "A4")
        case = next(case for case in CASES if case[0] == "gateway")
        route = tools.initial_action(case[2], case[3])
        self.assertEqual((route["action"], route["path"], route["line"]), ("open", case[6], 1))
        model, seen = self.model([
            {"action": "replace", "path": case[6], "symbol": "TIMEOUT_MESSAGE", "old": case[4], "new": case[5]},
            {"action": "finish", "answer": "done"},
        ])
        result = run_agent(case[2], tools, model, route_action=route, measure_navigation=True)
        self.client.tool.assert_not_called()
        self.assertIn('"start_line": 1', seen[0][-1]["content"])
        self.assertEqual(local_agent_pilot.grade_navigation(case, result["tool_trace"]),
                         {"first_file_correct": True, "first_symbol_correct": True})
        self.assertNotIn("TIMEOUT_MESSAGE", json.dumps(result))

    def test_uncertain_locations_use_context_and_stale_location_falls_back(self):
        for task in ("Change cartLimit", "Read Cart.vue", "Review ../ui/Cart.vue:2", "Change Cart.vue:1 and Cart.vue:3"):
            self.assertEqual(self.tools.initial_action(task, "cartLimit")["action"], "task_context")
        ambiguous = FixtureTools(self.repo, ["ui/Cart.vue", "other/Cart.vue"], self.client, "A4")
        self.assertEqual(ambiguous.initial_action("Read Cart.vue:3", "cartLimit")["action"], "task_context")
        route = self.tools.initial_action("Read ui\\Cart.vue:999", "cartLimit")
        self.client.tool.return_value = {"evidence": []}
        model, seen = self.model([{"action": "finish", "answer": "not_found"}])
        result = run_agent("Find the change", self.tools, model, route_action=route)
        self.assertEqual([event["status"] for event in result["tool_trace"]], ["error", "ok"])
        self.assertEqual((result["mcp_calls"], result["tool_calls"]), (1, 2))
        self.assertIn('"evidence": []', seen[0][-1]["content"])

    def test_navigation_counts_first_model_choice_even_if_agent_recovers(self):
        model, _ = self.model([
            {"action": "open", "path": "artifacts/report.json"},
            {"action": "replace", "path": "ui/Cart.vue", "symbol": "cartLimit", "old": "12", "new": "16"},
            {"action": "finish", "answer": "done"},
        ])
        result = run_agent("Raise cartLimit", self.tools, model, measure_navigation=True)
        self.assertEqual(local_agent_pilot.grade_navigation(CASES[0], result["tool_trace"]),
                         {"first_file_correct": False, "first_symbol_correct": True})

    def test_adaptive_navigation_escalates_close_results_without_sending_both_packets(self):
        hits = [{"path": "first.rs", "score": 20}, {"path": "second.rs", "score": 19}]
        context = {"evidence": [{"path": "second.rs", "text": "fn handle() {}"}]}
        self.client.tool.side_effect = [{"hits": hits}, context]
        packet, route = route_initial_navigation(self.tools, "Locate the handler", time.monotonic() + 10, adaptive=True)
        self.assertEqual((packet, route), (context, "task_context"))
        calls = self.client.tool.call_args_list
        self.assertEqual([call.args[0] for call in calls], ["docdex_search", "docdex_task_context"])
        self.assertEqual(calls[1].args[1], {"task": "Locate the handler", "token_budget": 4000,
                                           "counter": "utf8_bytes", "strict": True})

    def test_adaptive_navigation_requires_two_distinct_close_results(self):
        cases = [([], True), ([{"path": "first.rs", "score": 20}], True),
                 ([{"path": "first.rs", "score": 20}, {"path": "second.rs", "score": 18.99}], True),
                 ([{"path": "first.rs", "score": 20}, {"path": "first.rs", "score": 19},
                   {"path": "second.rs", "score": 10}], True),
                 ([{"path": "first.rs", "score": 20}, {"path": "second.rs", "score": 20}], False)]
        for hits, adaptive in cases:
            with self.subTest(hits=hits, adaptive=adaptive):
                self.client.reset_mock()
                self.client.tool.return_value = {"hits": hits}
                packet, route = route_initial_navigation(self.tools, "Locate the handler", time.monotonic() + 10,
                                                         adaptive=adaptive)
                self.assertEqual(route, "search")
                self.assertEqual(len(packet["hits"]), len(hits))
                self.assertEqual(self.client.tool.call_count, 1)

    def test_adaptive_navigation_keeps_search_if_context_unavailable(self):
        hits = [{"path": "first.rs", "score": 20}, {"path": "second.rs", "score": 19}]
        for context, reason in (({"evidence": []}, "context_empty"), (RuntimeError(), "context_error"),
                                ({"evidence": [{"text": "x" * 5000}]}, "context_oversize")):
            with self.subTest(reason=reason):
                self.client.tool.side_effect = [{"hits": hits}, context]
                packet, route = route_initial_navigation(self.tools, "Locate the handler", time.monotonic() + 10,
                                                         adaptive=True)
                self.assertEqual(route, reason)
                self.assertEqual([hit["path"] for hit in packet["hits"]], ["first.rs", "second.rs"])

    def test_compact_search_adds_a_definition_supported_by_its_body(self):
        hit = {"path": "src/billing.py", "kind": "code", "line_start": 32, "line_end": 34,
               "snippet": "    subtotal = invoice.total()\n    return subtotal - discount\n",
               "content_verification": {"status": "verified"}}
        symbols = Mock(return_value=[
            {"name": "Checkout", "kind": "class", "range": {"start_line": 10, "end_line": 70}},
            {"name": "charge", "kind": "method", "range": {"start_line": 30, "end_line": 34}},
        ])
        base = compact_navigation_hits([hit])["hits"][0]
        enriched = compact_navigation_hits([hit], query="Find how the invoice subtotal uses the discount",
                                           symbols_for=symbols)["hits"][0]
        self.assertEqual(enriched, {**base, "definition": {"name": "charge", "line": 30}})
        symbols.assert_called_once_with("src/billing.py")

    def test_compact_search_omits_ambiguous_or_unverified_definitions(self):
        hit = {"path": "src/billing.py", "kind": "code", "line_start": 30, "line_end": 31,
               "snippet": "    discount = invoice.discount\n    total = invoice.total - discount",
               "content_verification": {"status": "verified"}}
        symbols = Mock(return_value=[{"name": name, "kind": "function", "range": {"start_line": line, "end_line": line}}
                                     for name, line in (("add", 30), ("charge", 31))])
        self.assertNotIn("definition", compact_navigation_hits([hit], query="Apply the invoice discount",
                                                              symbols_for=symbols)["hits"][0])
        symbols.reset_mock()
        hit["content_verification"] = {"status": "unverified"}
        self.assertNotIn("definition", compact_navigation_hits([hit], query="Apply the invoice discount",
                                                              symbols_for=symbols)["hits"][0])
        symbols.assert_not_called()

    def test_compact_search_requires_specific_terms_inside_the_definition(self):
        hit = {"path": "src/billing.py", "kind": "code", "line_start": 5, "line_end": 7,
               "snippet": "# invoice discount\ndef calculate():\n    return invoice.amount",
               "content_verification": {"status": "verified"}}
        symbols = [{"name": "calculate", "kind": "function", "range": {"start_line": 6, "end_line": 7}}]
        result = compact_navigation_hits([hit], query="Find the invoice discount", symbols_for=Mock(return_value=symbols))
        self.assertNotIn("definition", result["hits"][0])

    def test_compact_search_adds_the_line_for_a_single_symbol_summary(self):
        hit = {"path": "lib.rs", "kind": "code", "snippet": "Symbols: fn charge()", "snippet_origin": "summary",
               "content_verification": {"status": "verified"}}
        symbols = [{"name": "charge", "kind": "function", "signature": "fn charge()",
                    "range": {"start_line": 18, "end_line": 27}}]
        packet = compact_navigation_hits([hit], query="charge", symbols_for=Mock(return_value=symbols))
        self.assertEqual(packet["hits"][0]["definition"], {"name": "charge", "line": 18})

    def test_compact_search_drops_the_annotation_before_a_retained_hit(self):
        hit = {"path": "src/billing.py", "kind": "code", "line_start": 1, "line_end": 1,
               "snippet": "charge()", "content_verification": {"status": "verified"}}
        symbols = [{"name": "charge", "kind": "function", "range": {"start_line": 1, "end_line": 1}}]
        base = compact_navigation_hits([hit])
        with patch("agent_driver.NAVIGATION_BYTES", len(json.dumps(base["hits"]).encode("utf-8"))):
            self.assertEqual(compact_navigation_hits([hit], query="charge", symbols_for=Mock(return_value=symbols)), base)

    def test_invalid_path_and_unavailable_tool_are_reported_without_access(self):
        outside = self.root / "outside.txt"
        outside.write_text("unchanged", encoding="utf-8")
        tools = FixtureTools(self.repo, snapshot("vue"), self.client, "A3")
        model, seen = self.model([
            {"action": "replace", "path": "../outside.txt", "old": "unchanged", "new": "changed"},
            {"action": "task_context", "query": "cartLimit"},
            {"action": "finish", "answer": "not_found"},
        ])
        result = run_agent("Find the change", tools, model)
        self.assertEqual(outside.read_text(encoding="utf-8"), "unchanged")
        self.assertEqual(result["tool_errors"], 2)
        self.assertTrue(all(event["status"] == "error" for event in result["tool_trace"]))
        self.assertNotIn("path_sha256", result["tool_trace"][0])
        self.assertEqual(result["answer"], "not_found")
        self.assertIn("allowed fixture file", seen[1][-1]["content"])
        self.assertIn("unavailable", seen[2][-1]["content"])
        self.client.tool.assert_not_called()

    def test_budget_and_unreported_usage_fail_before_edit(self):
        action = {"action": "replace", "path": "ui/Cart.vue", "old": "12", "new": "16"}
        model, _ = self.model([action])
        result = run_agent("Edit", self.tools, model, token_budget=14)
        self.assertEqual(result["failure"], "budget")
        self.assertIn("cartLimit = 12", (self.repo / "ui/Cart.vue").read_text(encoding="utf-8"))
        result = run_agent("Edit", self.tools, lambda *_: (json.dumps(action), None, 1))
        self.assertEqual(result["failure"], "ValueError")
        self.assertIn("cartLimit = 12", (self.repo / "ui/Cart.vue").read_text(encoding="utf-8"))

    def test_local_text_search_and_duplicate_replacement(self):
        model, seen = self.model([
            {"action": "text_search", "query": "cartLimit"},
            {"action": "replace", "path": "ui/Cart.vue", "old": "cartLimit", "new": "other"},
            {"action": "finish", "answer": "done"},
        ])
        result = run_agent("Locate the symbol", self.tools, model)
        self.assertIn("ui/Cart.vue", seen[1][-1]["content"])
        self.assertEqual(result["tool_errors"], 1)
        self.assertIn("exactly once", seen[2][-1]["content"])
        self.assertEqual(result["mcp_calls"], 0)

    def test_pilot_records_paired_runs_without_prompts_or_source(self):
        binary = self.root / "docdexd"
        binary.write_bytes(b"fixture binary")
        output = self.root / "target/evaluation/pilot"
        args = SimpleNamespace(binary=binary, ollama="ollama", model="local:fixture", out=output,
                               case=["vue"], repeats=1, seed=7, timeout=30, token_budget=1000, max_turns=8,
                               generated_ranking="on")

        services = []
        warmups = []

        @contextmanager
        def fake_ollama(_):
            services.append(True)
            yield lambda *_args, **_kwargs: {"version": "test"}, {"models": [{"name": "local:fixture", "digest": "fixture"}]}

        @contextmanager
        def fake_serve(_binary, _repo, ranking):
            self.assertEqual(ranking, "on")
            client = Mock(build={"build_id": "test", "git_commit": "test", "version": "test"})
            client.tool.return_value = {"hits": [{"path": "ui/Cart.vue"}],
                                        "evidence": [{"path": "ui/Cart.vue"}]}
            yield client

        def fake_adapter(*_):
            def generate(messages, _remaining):
                if len(messages) == 1:
                    warmups.append(True)
                    return '{"ok":true}', 1, 1
                if len(messages) == 2:
                    action = {"action": "search", "query": "cartLimit"}
                elif len(messages) == 4:
                    action = {"action": "replace", "path": "ui/Cart.vue", "old": "cartLimit = 12", "new": "cartLimit = 16"}
                else:
                    action = {"action": "finish", "answer": "done"}
                return json.dumps(action), 10, 5
            return generate

        with patch.object(local_agent_pilot, "ROOT", self.root), \
             patch.object(local_agent_pilot, "local_ollama", fake_ollama), \
             patch.object(local_agent_pilot, "serve", fake_serve), \
             patch.object(local_agent_pilot, "model_adapter", fake_adapter), \
             patch.object(local_agent_pilot, "simulator_manifest", return_value={
                 "binary_sha256": "fixture", "source": "abc", "worktree_dirty": True,
                 "worktree_sha256": "tree", "harness": "harness"}), \
             patch.object(local_agent_pilot.shutil, "which", return_value="ollama"), \
             patch.object(local_agent_pilot.platform, "platform", return_value="test"), \
             patch.object(local_agent_pilot.platform, "processor", return_value="test"):
            local_agent_pilot.run(args)
            self.assertEqual((len(services), len(warmups)), (1, 1))
            args.cold_model = True
            args.out = output.with_name("cold")
            local_agent_pilot.run(args)
            # One inventory probe and two fresh services; no extra warmup call.
            self.assertEqual((len(services), len(warmups)), (4, 1))
            cold_rows = [json.loads(line) for line in (args.out / "runs.jsonl").read_text().splitlines()]
            self.assertEqual([row["model_warmup"] for row in cold_rows], [False, False])
            self.assertFalse(json.loads((args.out / "manifest.json").read_text())["model_warmup"])
        rows = [json.loads(line) for line in (output / "runs.jsonl").read_text(encoding="utf-8").splitlines()]
        self.assertEqual({row["arm"] for row in rows}, {"A3", "A4"})
        self.assertTrue(all(row["success"] for row in rows))
        self.assertEqual(json.loads((output / "manifest.json").read_text(encoding="utf-8"))["regression_tests"], "not_run")
        self.assertEqual(json.loads((output / "manifest.json").read_text(encoding="utf-8"))["generated_ranking"], "on")
        self.assertNotIn("cartLimit", (output / "runs.jsonl").read_text(encoding="utf-8"))
        self.assertNotIn("cartLimit", (output / "manifest.json").read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
