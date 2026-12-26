import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch
from urllib.error import HTTPError

from checkout import (KINDS, batch_hits, cases, identifier_trial, measure, rank, result_limit,
                      study_identifiers, summarize, validate_pairs, words)
from daemon import build_info, serve


class CheckoutTests(unittest.TestCase):
    def test_only_explicit_legacy_runs_allow_missing_build_endpoint(self):
        client = Mock()
        client.request.side_effect = HTTPError("local", 404, "missing", {}, None)
        with self.assertRaises(HTTPError):
            build_info(client)
        self.assertEqual(build_info(client, True), dict(version=None, build_id=None, git_commit=None))
        client.request.side_effect = HTTPError("local", 500, "failed", {}, None)
        with self.assertRaises(HTTPError):
            build_info(client, True)

    def test_replay_rejects_case_drift_before_scoring(self):
        a = dict(id="a", kind="symbol")
        b = dict(id="b", kind="description")
        validate_pairs([a, b], [dict(a, rank=0), dict(b, rank=1)])
        for rows in ([a], [b, a], [a, a], [a, dict(b, kind="trace")]):
            with self.assertRaises(ValueError):
                validate_pairs([a, b], rows)
        with self.assertRaises(ValueError):
            validate_pairs([a, a], [a, a])

    def test_study_preserves_direct_paths_and_traces_without_extra_calls(self):
        client = Mock()
        paths = ["lib/worker.ts"]
        for query in ("lib/worker.ts", "at worker (lib/worker.ts:1:1)"):
            self.assertEqual(identifier_trial(client, query, paths, 10), (paths, paths, paths, 0, 0))
        client.tool.assert_not_called()

    def test_fusion_and_definition_selection_are_separate_and_bounded(self):
        client = Mock()
        client.tool.side_effect = [
            {"truncated": False, "results": [{"query": "loadwidget", "response": {
                "hits": [{"path": "call.rs"}, {"path": "definition.rs"}]}}]},
            {"file": "call.rs", "symbols": [{"name": "load_widget_version"}]},
            {"file": "definition.rs", "symbols": [{"name": "LoadWidget"}]},
        ]
        paths = ["notes.md", "call.rs"]
        rows = [dict(id="abc", rank=0)]
        costs = study_identifiers(client, [dict(query="load widget", expected="definition.rs")],
                                  [(paths, [])], rows, 2)
        self.assertEqual(rows, [dict(id="abc", rank=0, fusion_rank=0, symbols_rank=0,
                                     combined_rank=1, extra_searches=1, symbol_calls=2)])
        self.assertEqual(costs["symbol_calls"], 2)
        self.assertEqual(paths, ["notes.md", "call.rs"])

    def test_symbol_study_reorders_only_matching_definitions_and_checks_origin(self):
        client = Mock()
        paths = ["usage.rs", "library.rs"]
        client.tool.side_effect = [{"file": "usage.rs", "symbols": []},
                                   {"file": "library.rs", "symbols": [{"name": "load_widget"}]}]
        self.assertEqual(identifier_trial(client, "LoadWidget", paths, 2),
                         (paths, paths[::-1], paths[::-1], 0, 2))
        client.tool.side_effect = [{"file": "another.rs", "symbols": [{"name": "LoadWidget"}]}]
        with self.assertRaises(ValueError):
            identifier_trial(client, "LoadWidget", paths, 2)

    @unittest.skipUnless(os.environ.get("DOCDEX_TEST_BINARY"), "requires a local daemon")
    def test_opposite_aliases_choose_between_identical_candidates(self):
        binary = Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(strict=True)
        for target in ("one", "two"):
            for mode in ("off", "on"):
                with self.subTest(target=target, mode=mode), tempfile.TemporaryDirectory() as root:
                    repo = Path(root).resolve() / "repo"
                    for name in ("one", "two"):
                        (repo / name).mkdir(parents=True)
                        (repo / name / "worker.ts").write_text("export function task() {}")
                    paths = {"@lib/*": [f"./{target}/*"]}
                    (repo / "tsconfig.json").write_text(json.dumps({"compilerOptions": {"paths": paths}}))
                    with serve(binary, repo, mode, mcp_max_results=10) as client:
                        hits = batch_hits(client, ["@lib/worker"], 10)[0]
                    if mode == "on":
                        self.assertEqual(hits[0]["path"], f"{target}/worker.ts")
                    signals = [s for hit in hits for s in (hit.get("retrieval_explanation") or {}).get("signals", [])]
                    self.assertEqual("manifest_alias" in signals, mode == "on")

    def test_scoring(self):
        self.assertEqual(words("parseHttp_request"), "parse http request")
        self.assertEqual(rank(["a", "b", "a"], "a"), 1)
        self.assertEqual(rank([], "missing"), 0)
        self.assertEqual(summarize([{"rank": i} for i in [1, 2, 0]]),
                         dict(count=3, top1=1, top10=2, mrr=.5))

    def test_cases_are_stable_scoped_and_content_bound(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve()
            paths = [f"file{i}.rs" for i in range(6)]
            for i, path in enumerate(paths):
                (repo / path).write_text(f"fn useful_name_{i}() {{}}")
            with patch("checkout.subprocess.check_output", return_value="\0".join(paths[:5]).encode()):
                samples = list(cases(repo, paths[1:], 1))
                self.assertEqual([s["kind"] for s in samples], list(KINDS))
                self.assertEqual({s["expected"] for s in samples}, set(paths[1:5]))
                self.assertEqual(samples, list(cases(repo, reversed(paths[1:]), 1)))
                (repo / paths[1]).write_text("fn useful_name_1() { return; }")
                self.assertNotEqual(samples, list(cases(repo, paths[1:], 1)))

    def test_server_clamp_is_recorded_and_used(self):
        client = Mock()
        client.rpc.return_value = {"tools": [{"name": "docdex_batch_search", "inputSchema": {
            "properties": {"limit": {"maximum": 8}}}}]}
        cutoff = result_limit(client)
        self.assertEqual(cutoff, 8)
        client.tool.side_effect = [{"limits": {"batch_search_max_queries": 16}},
            {"truncated": False, "results": [{"query": "q", "response": {
                "hits": [{"path": str(i)} for i in range(10)]}}]}]
        rows = measure(client, [dict(id="sample", kind="symbol", query="q", expected="8")], cutoff)
        self.assertEqual(client.tool.call_args.args[1]["limit"], 8)
        self.assertEqual(summarize(rows, cutoff), dict(count=1, top1=0, top8=0, mrr=0.0))

    def test_batch_does_not_export_queries_or_paths(self):
        client = Mock()
        samples = [dict(id="fingerprint", kind="symbol", query="localname", expected="local.py")]
        cap = {"limits": {"batch_search_max_queries": 16}}
        client.tool.side_effect = [cap, {"truncated": False, "results": [
            {"query": "localname", "response": {"hits": [{"path": "local.py"}]}}]}]
        self.assertEqual(measure(client, samples),
                         [dict(id="fingerprint", kind="symbol", rank=1, ranking=False)])
        client.tool.side_effect = [cap, {"truncated": True, "results": []}]
        with self.assertRaises(ValueError):
            measure(client, samples)
