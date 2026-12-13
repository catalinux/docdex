import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

from checkout import KINDS, cases, measure, rank, result_limit, summarize, words


class CheckoutTests(unittest.TestCase):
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
