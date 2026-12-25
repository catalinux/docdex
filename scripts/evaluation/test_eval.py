import json
import os
import subprocess
from copy import deepcopy
from pathlib import Path
from types import SimpleNamespace
import tempfile
import time
import unittest
from unittest.mock import Mock, patch

from corpus import CASES, case_spec, digest, oracle, restore, snapshot
from daemon import Client, serve
from report import RETRIEVAL_CONTEXT, check_baseline, paired, quality, rank_summary, ranking, validate, write_report
from run import ARMS, DeadlineWorker, estimate, initial_result, manifest, measure, retrieve, unavailable, worker_loop


def blocked_scan(pipe):
    with patch("run.search", side_effect=lambda *args: time.sleep(60)):
        worker_loop(pipe)


def crash_during_request(pipe):
    pipe.send("ready")
    pipe.recv()
    os._exit(7)


def pilot_rows():
    cases = {case[0]: case_spec(case) for case in CASES[:2]}
    meta = dict(schema=2, cases=cases, arms=["A1", "A3"], caches=["cold"], repeats=1,
                unavailable={"A1": None, "A3": None}, model="test", query_mode="hint",
                seed=1, build=dict(build_id="fixture", git_commit="abc"), os="test", arch="test",
                corpus="fixture", base="base", budget=2000, timeout_s=10)
    return [dict(schema=2, manifest=meta, case=key, arm=arm, run=1, cache="cold",
                 **spec, unavailable=None, success=True, failure=None, rr=1, recall=1,
                 ndcg=1, calls=1, mcp_calls=0, input_estimate=5, wall_ms=2)
            for key, spec in cases.items() for arm in meta["arms"]]


class EvaluationTests(unittest.TestCase):
    def test_isolated_daemon_uses_selected_ranking_not_parent_env(self):
        with tempfile.TemporaryDirectory() as root, patch.dict(os.environ, {"DOCDEX_GENERATED_RANKING": "on"}):
            repo = Path(root) / "repo"
            repo.mkdir()
            for args, expected in [((), "off"), (("shadow",), "shadow"), (("on",), "on")]:
                with self.subTest(expected=expected), patch("daemon.socket.socket") as sock, \
                        patch("daemon.subprocess.run") as index, \
                        patch("daemon.subprocess.Popen", side_effect=OSError("stop before serve")) as start:
                    sock.return_value.__enter__.return_value.getsockname.return_value = ("127.0.0.1", 1234)
                    with self.assertRaisesRegex(OSError, "stop before serve"):
                        with serve("docdexd", repo, *args):
                            self.fail("unexpected daemon")
                    for call in (index, start):
                        self.assertEqual(call.call_args.kwargs["env"]["DOCDEX_GENERATED_RANKING"], expected)

    def test_ranking_mode_is_reported_but_does_not_change_the_protocol(self):
        rows = pilot_rows()
        self.assertEqual(quality(rows)["generated_ranking"], "unknown")
        rows[0]["manifest"]["generated_ranking"] = "off"
        baseline = quality(rows)
        for mode in ("shadow", "on"):
            rows[0]["manifest"]["generated_ranking"] = mode
            candidate = quality(rows)
            self.assertEqual(candidate["generated_ranking"], mode)
            check_baseline(candidate, baseline)

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.repo = self.root / "repo"
        restore(self.repo, "vue")

    def test_isolated_replay_and_hidden_oracle(self):
        self.assertEqual(len({case[0] for case in CASES}), len(CASES))
        for case in CASES:
            key = case[0]
            paths = [self.root / (key + suffix) for suffix in ("1", "2")]
            hashes = [restore(path, key) for path in paths]
            self.assertEqual(hashes[0], hashes[1])
            actual = {p.relative_to(paths[0]).as_posix(): p.read_bytes().decode()
                      for p in paths[0].rglob("*") if p.is_file()}
            self.assertEqual(digest(actual), hashes[0])
            self.assertEqual(actual, snapshot(key))
            if case[6]:
                self.assertNotEqual(oracle(case)[1], hashes[0])
        self.assertNotIn("legacy/tax.py", snapshot("rename"))
        self.assertIn("review", snapshot("edited")["ui/badge.ts"])

    def test_ranking(self):
        result = ranking(["a", "b", "b"], {"b": 3})
        self.assertEqual(result["rr"], .5)
        self.assertEqual(result["recall"], 1)
        self.assertAlmostEqual(result["ndcg"], .63092975)
        self.assertIsNone(ranking([], {})["rr"])
        self.assertEqual(ranking([], {"b": 3})["recall"], 0)

    def test_no_client_or_capability(self):
        self.assertIsNotNone(unavailable("A2", None))
        self.assertIsNotNone(unavailable("A4", Mock(tools={"docdex_search"})))

    def test_five_routes(self):
        client = Mock(tools={"docdex_task_context"})
        client.native_search.return_value = ["ui/Cart.vue"]
        client.tool.side_effect = [{"hits": [{"path": "ui/Cart.vue"}]},
                                   {"evidence": [{"path": "ui/Cart.vue"}]}]
        results = [retrieve(a, self.repo, client, "cartLimit", 2000, 5) for a in ARMS]
        self.assertEqual(results[0], [])
        self.assertIn("ui/Cart.vue", results[1])
        self.assertEqual(results[2:], [["ui/Cart.vue"]] * 3)
        self.assertEqual([call.args[0] for call in client.tool.call_args_list],
                         ["docdex_search", "docdex_task_context"])

    def test_virtual_patch_and_budget(self):
        first = measure(CASES[0], "A1", self.repo, None, 2000, 5)
        self.assertTrue(first["success"])
        self.assertEqual(first["patch"], "correct")
        self.assertIsNone(first["input_tokens"])
        self.assertIsNone(first["cost"])
        self.assertIn("12", (self.repo / "ui/Cart.vue").read_text(encoding="utf-8"))
        self.assertEqual(measure(CASES[0], "A1", self.repo, None, 1, 5)["failure"], "budget")

    def test_context_aware_simulator_counts_payload_and_uses_verified_snippet(self):
        packet = {"evidence": [{"path": "ui/Cart.vue", "lines": [3, 3], "text": "const cartLimit = 12"}],
                  "metadata": "x" * 100}
        client = Mock(tools={"docdex_task_context"})
        client.tool.return_value = packet
        result = measure(CASES[0], "A4", self.repo, client, 2000, 5, context_aware=True)
        self.assertTrue(result["success"])
        self.assertEqual(result["calls"], 1)
        self.assertEqual(result["input_estimate"], initial_result(CASES[0], "hint")["input_estimate"] + estimate(packet))
        self.assertEqual(client.tool.call_args.args[1]["token_budget"], 8000)
        packet["metadata"] = "x" * 10000
        result = measure(CASES[0], "A4", self.repo, client, 100, 5, context_aware=True)
        self.assertEqual(result["failure"], "budget")
        self.assertEqual(result["calls"], 1)

    def test_context_aware_rejects_mismatched_snippet(self):
        packet = {"evidence": [{"path": "ui/Cart.vue", "lines": [3, 3], "text": "fake cartLimit = 12"}]}
        client = Mock(tools={"docdex_task_context"})
        client.tool.return_value = packet
        result = measure(CASES[0], "A4", self.repo, client, 2000, 5, context_aware=True)
        self.assertEqual(result["failure"], "ValueError")

    def test_context_aware_falls_back_to_search_when_no_literal_is_found(self):
        packet = {"evidence": [{"path": "ui/labels.ts", "lines": [1, 1],
                                "text": 'export const greeting = "Bună ziua";'}]}
        search = {"hits": [{"path": "ui/labels.ts"}, {"path": "ui/Cart.vue"}]}
        client = Mock(tools={"docdex_task_context", "docdex_search"})
        client.tool.side_effect = [packet, search]
        result = measure(CASES[0], "A4", self.repo, client, 2000, 5, context_aware=True)
        self.assertTrue(result["success"])
        self.assertEqual((result["calls"], result["mcp_calls"]), (4, 2))
        self.assertEqual([call.args[0] for call in client.tool.call_args_list],
                         ["docdex_task_context", "docdex_search"])
        expected = (initial_result(CASES[0], "hint")["input_estimate"] + estimate(packet)
                    + estimate((self.repo / "ui/labels.ts").read_text(encoding="utf-8"))
                    + estimate(search) + estimate((self.repo / "ui/Cart.vue").read_text(encoding="utf-8")))
        self.assertEqual(result["input_estimate"], expected)
        self.assertEqual(result["ranks"], [0, 3])

    def test_context_aware_does_not_consult_oracle_before_searching_again(self):
        case = next(case for case in CASES if case[0] == "job")
        text = (self.repo / "artifacts/report.json").read_text(encoding="utf-8").strip()
        client = Mock(tools={"docdex_task_context", "docdex_search"})
        client.tool.return_value = {"evidence": [{"path": "artifacts/report.json",
                                                  "lines": [1, 1], "text": text}]}
        result = measure(case, "A4", self.repo, client, 2000, 5, context_aware=True)
        self.assertEqual((result["patch"], result["failure"]), ("wrong", "oracle"))
        self.assertEqual(client.tool.call_count, 1)

    def test_context_aware_empty_no_answer_checks_search(self):
        case = next(case for case in CASES if case[0] == "absent")
        client = Mock(tools={"docdex_task_context", "docdex_search"})
        client.tool.side_effect = [{"evidence": []}, {"hits": []}]
        result = measure(case, "A4", self.repo, client, 2000, 5, context_aware=True)
        self.assertTrue(result["success"])
        self.assertEqual((result["calls"], result["mcp_calls"]), (2, 2))

    def test_context_aware_search_requests_compact_payload(self):
        client = Mock()
        client.tool.return_value = {"hits": [{"path": "ui/Cart.vue"}]}
        result = measure(CASES[0], "A3", self.repo, client, 2000, 5, context_aware=True)
        self.assertTrue(result["success"])
        self.assertTrue(client.tool.call_args.args[1]["compact"])

    def test_context_aware_protocol_cannot_reuse_legacy_baseline(self):
        reference = quality(pilot_rows())
        rows = pilot_rows()
        rows[0]["manifest"]["retrieval_policy"] = RETRIEVAL_CONTEXT
        with self.assertRaisesRegex(ValueError, "incompatible"):
            check_baseline(quality(rows), reference)

    def test_search_fallback_protocol_cannot_reuse_prior_context_baseline(self):
        rows = pilot_rows()
        rows[0]["manifest"]["retrieval_policy"] = (
            "same-query-v3;compact-search;full-mcp-payload;context-first-literal-edit;fallback-file-read")
        reference = quality(rows)
        rows = pilot_rows()
        rows[0]["manifest"]["retrieval_policy"] = RETRIEVAL_CONTEXT
        with self.assertRaisesRegex(ValueError, "incompatible"):
            check_baseline(quality(rows), reference)

    def test_manifest_distinguishes_dirty_tracked_and_untracked_sources(self):
        git_repo = self.root / "manifest-repo"
        git_repo.mkdir()
        git_env = dict(os.environ, GIT_CONFIG_COUNT="0")
        subprocess.run(["git", "init", "-q", str(git_repo)], check=True, env=git_env)
        tracked = git_repo / "tracked.txt"
        tracked.write_text("first", encoding="utf-8")
        subprocess.run(["git", "-C", str(git_repo), "add", "tracked.txt"], check=True, env=git_env)
        subprocess.run(["git", "-C", str(git_repo), "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                        "commit", "-qm", "fixture"], check=True, env=git_env)
        binary = self.root / "binary"
        binary.write_bytes(b"fixture binary")
        args = SimpleNamespace(query_mode="hint", generated_ranking="off", seed=1,
                               timeout=10, budget=2000, repeats=1, context_aware=True)
        with patch.dict(os.environ, {"GIT_CONFIG_COUNT": "0"}), patch("run.ROOT", git_repo):
            clean = manifest(binary, args)
            tracked.write_text("second", encoding="utf-8")
            dirty = manifest(binary, args)
            (git_repo / "new-source.txt").write_text("new", encoding="utf-8")
            untracked = manifest(binary, args)
        self.assertFalse(clean["worktree_dirty"])
        self.assertTrue(dirty["worktree_dirty"])
        self.assertNotEqual(clean["worktree_sha256"], dirty["worktree_sha256"])
        self.assertNotEqual(dirty["worktree_sha256"], untracked["worktree_sha256"])
        self.assertEqual(clean["source"], untracked["source"])

    def test_no_answer_and_untrusted_path(self):
        empty = next(case for case in CASES if case[0] == "absent")
        self.assertTrue(measure(empty, "A1", self.repo, None, 2000, 5)["success"])
        with patch("run.retrieve", return_value=["../unexpected"]):
            result = measure(CASES[0], "A3", self.repo, None, 2000, 5)
        self.assertFalse(result["success"])
        self.assertEqual(result["failure"], "ValueError")

    def test_timeout_remains_in_pair(self):
        with patch("run.retrieve", side_effect=TimeoutError):
            failure = measure(CASES[0], "A3", self.repo, None, 2000, 5)
        self.assertEqual(failure["failure"], "timeout")
        self.assertFalse(failure["success"])
        common = dict(case="vue", run=1, unavailable=None)
        rows = [dict(common, arm="A1", success=True), dict(common, arm="A3", **failure)]
        self.assertEqual(paired(rows, "A1", "A3", "success"), "-1.000 [-1.000, -1.000]")

    def test_reject_incomplete_log(self):
        raw = self.root / "runs.jsonl"
        raw.write_text("\n".join(map(json.dumps, pilot_rows()[:-1])), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "incomplete"):
            write_report(raw, self.root / "report.md")

    def test_deadline_interrupts_blocked_scan_and_worker_recovers(self):
        with DeadlineWorker(blocked_scan) as worker:
            row = worker.request(CASES[0], "A1", self.repo, None, 2000, .1, "hint")
            self.assertEqual(row["failure"], "timeout")
            self.assertLess(row["wall_ms"], 5000)
            self.assertIsNone(worker.process)
            worker.target = worker_loop
            self.assertTrue(worker.request(CASES[0], "A1", self.repo, None, 2000, 5, "hint")["success"])

    def test_worker_crash_is_counted_and_next_request_recovers(self):
        with DeadlineWorker(crash_during_request) as worker:
            failed = worker.request(CASES[0], "A1", self.repo, None, 2000, 5, "hint")
            self.assertEqual(failed["failure"], "worker_crash")
            self.assertFalse(failed["success"])
            self.assertIsNone(worker.process)
            rows = pilot_rows()
            rows[1].update(failed)
            self.assertEqual(quality(rows)["scores"]["A3/cold"]["rr"], .5)
            worker.target = worker_loop
            self.assertTrue(worker.request(CASES[0], "A1", self.repo, None, 2000, 5, "hint")["success"])

    def test_empty_mcp_content_is_a_failed_request(self):
        client = Client("http://127.0.0.1:9", self.repo)
        with patch.object(client, "rpc", return_value={"content": []}):
            row = measure(CASES[0], "A3", self.repo, client, 2000, 5)
        self.assertFalse(row["success"])
        self.assertEqual(row["failure"], "ValueError")

    def test_mismatched_observations_even_with_right_count(self):
        for field, value in (("arm", "A9"), ("case", "unknown"), ("run", 2),
                             ("cache", "hot"), ("initial_tree", "wrong"),
                             ("oracle_hash", "wrong"), ("patch_hash", "wrong"),
                             ("unavailable", "unexpected")):
            with self.subTest(field=field):
                rows = pilot_rows()
                rows[0][field] = value
                with self.assertRaises(ValueError):
                    validate(rows)
        rows = pilot_rows()
        rows[0] = rows[1]
        with self.assertRaisesRegex(ValueError, "duplicate"):
            validate(rows)

    def test_manifest_controls_report_size(self):
        raw = self.root / "runs.jsonl"
        raw.write_text("\n".join(map(json.dumps, pilot_rows())), encoding="utf-8")
        out = self.root / "report.md"
        write_report(raw, out)
        self.assertIn("2 synthetic cases", out.read_text(encoding="utf-8"))
        with self.assertRaisesRegex(ValueError, "overwrite"):
            write_report(raw, raw)

    def test_rank_summary(self):
        rows = [dict(graded=True, rr=1.0), dict(graded=True, rr=None, failure="timeout"),
                dict(graded=False, rr=None)]
        self.assertEqual(rank_summary(rows, "rr"), (1, .5, 1, 2))
        self.assertEqual(rank_summary(rows[1:], "rr"), (None, 0, 0, 1))
        self.assertEqual(rank_summary(rows[2:], "rr"), (None, None, 0, 0))

    def test_gate_rejects_regressions_and_incompatible_references(self):
        rows = pilot_rows()
        ref = quality(rows)
        check_baseline(quality(rows), ref)
        changed = deepcopy(ref)
        changed["config"]["query_mode"] = "natural"
        with self.assertRaisesRegex(ValueError, "incompatible"):
            check_baseline(quality(rows), changed)
        missing = deepcopy(ref)
        missing["scores"].clear()
        with self.assertRaisesRegex(ValueError, "missing"):
            check_baseline(missing, ref)
        for row in rows:
            row.update(success=False, failure="oracle")
        with self.assertRaisesRegex(ValueError, "success"):
            check_baseline(quality(rows), ref)
        rows[1].update(success=False, failure="timeout", rr=None, ndcg=None, recall=None)
        with self.assertRaisesRegex(ValueError, "ndcg"):
            check_baseline(quality(rows), ref)

    def test_protocol_distinguishes_fixtures_and_rules_but_allows_new_binary(self):
        ref = quality(pilot_rows())
        for field in ("initial_tree", "oracle_hash"):
            rows = pilot_rows()
            rows[0]["manifest"]["cases"]["vue"][field] = "changed"
            for row in rows:
                if row["case"] == "vue":
                    row[field] = "changed"
            with self.assertRaisesRegex(ValueError, "incompatible"):
                check_baseline(quality(rows), ref)
        for rule in ("SCORING", "RETRIEVAL"):
            with patch("report." + rule, "changed"):
                with self.assertRaisesRegex(ValueError, "incompatible"):
                    check_baseline(quality(pilot_rows()), ref)
        rows = pilot_rows()
        rows[0]["manifest"].update(binary_sha256="new", build={"build_id": "new"})
        check_baseline(quality(rows), ref)
        rows[0]["manifest"]["evaluation_protocol_hash"] = "stale"
        with self.assertRaisesRegex(ValueError, "protocol hash"):
            validate(rows)

    def test_legacy_replay_normalizes_for_quality(self):
        meta = dict(schema=1, repeats=1, seed=42, model="legacy", corpus=digest(CASES),
                    base="base", timeout_s=10, budget=2000, os="test", arch="test",
                    build=dict(build_id="fixture", git_commit="abc"))
        raw = self.root / "legacy.jsonl"
        with raw.open("w", encoding="utf-8") as stream:
            for case in CASES:
                spec = case_spec(case)
                score = 1 if spec.pop("graded") else None
                for arm in ARMS:
                    for cache in ("cold", "warm"):
                        row = dict(schema=1, manifest=meta, case=case[0], **spec, arm=arm, run=1,
                                   cache=cache, unavailable=None, success=True, failure=None,
                                   rr=score, recall=score, ndcg=score, calls=1, input_estimate=1, wall_ms=2)
                        stream.write(json.dumps(row) + "\n")
        rows = write_report(raw, self.root / "legacy.md")
        self.assertEqual(quality(rows)["scores"]["A3/cold"]["success"], 1)
        self.assertEqual(rows[-1]["manifest"]["query_mode"], "hint (legacy)")
        self.assertNotIn("query_mode", json.loads(raw.read_text().splitlines()[0])["manifest"])

    def test_timeout_denominators_in_regenerated_report(self):
        rows = pilot_rows()
        rows[1].update(success=False, failure="timeout", rr=None, ndcg=None, recall=None)
        raw = self.root / "timeout.jsonl"
        raw.write_text("\n".join(map(json.dumps, rows)), encoding="utf-8")
        out = self.root / "timeout.md"
        write_report(raw, out)
        self.assertIn("| A3 | 1/2 | 1 | 1/2 | 1.000 / 0.500 |", out.read_text(encoding="utf-8"))

    def test_same_retrieval_input_with_and_without_hint(self):
        case = next(c for c in CASES if c[0] == "spacing")
        for mode, expected in (("natural", case[2]), ("hint", case[3])):
            client = Mock()
            client.tool.side_effect = [{"hits": []}, {"evidence": []}]
            for arm in ("A3", "A4"):
                measure(case, arm, self.repo, client, 2000, 5, mode)
            first, second = client.tool.call_args_list
            self.assertEqual(first.args[1]["query"], expected)
            self.assertEqual(second.args[1]["task"], expected)


if __name__ == "__main__":
    unittest.main()
