import json
import os
from pathlib import Path
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from unittest.mock import Mock

from c4_concurrency import connect_workers, load_requests, measure, percentile, quality, replay, search
from daemon import serve


class ConcurrentSearchTests(unittest.TestCase):
    def test_nearest_rank_p95(self):
        self.assertEqual(percentile([1000, *range(19, 0, -1)], .95), 19)
        self.assertEqual(percentile([4], .95), 4)

    def test_unjudged_requests_do_not_become_negative_controls(self):
        samples = load_requests(['{"query":"one"}', '{"query":"two","expected":null}',
                                 '{"query":"three","expected":"file.rs","kind":"terms"}'])
        result = quality(samples, [(0, 3, "a"), (0, 1, "b"), (2, 4, "c")])
        self.assertEqual(result["unjudged"], {"n": 1})
        self.assertEqual(result["absent"]["false_positives"], 1)
        self.assertEqual(result["terms"], dict(n=1, top1=0, top10=1))
        for invalid in [[], ['{"query":" "}'], ['{"query":"a"}'] * 2,
                        ['{"query":"x","expected":""}'], ['{"query":"x","expected":"a","kind":"absent"}']]:
            with self.assertRaises(ValueError):
                load_requests(invalid)

    def test_same_rank_with_a_different_excerpt_is_unstable(self):
        sample = dict(query="private query", expected="job.rs")
        hit = dict(path="job.rs", doc_id="job.rs", score=3)
        client = Mock()
        client.tool.side_effect = [dict(hits=[dict(hit, snippet=snippet)]) for snippet in ("one", "two")]
        reference = search(client, sample)[0]
        with ThreadPoolExecutor(max_workers=1) as pool:
            with self.assertRaisesRegex(ValueError, "unstable page") as failure:
                measure(pool, [client], [sample], [reference], 1, 0)
        self.assertNotIn(sample["query"], str(failure.exception))

    @unittest.skipUnless(os.environ.get("DOCDEX_TEST_BINARY"), "requires a local daemon")
    def test_independent_sessions_replay_each_request_including_partial_waves(self):
        binary = Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(strict=True)
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "shop"
            repo.mkdir()
            samples = []
            for i in range(9):
                name = f"assembleJob{i}"
                path = f"worker{i}.rs"
                (repo / path).write_text(f"fn {name}() {{}}")
                samples.append(dict(query=name, expected=path, kind="identifier"))
            with serve(binary, repo, "focused", mcp_max_results=10) as first:
                clients = connect_workers(first, 8)
                self.assertEqual(len({id(c.headers) for c in clients}), 8)
                report, _ = replay(clients, samples, 2)
        self.assertEqual(report["quality"]["identifier"], dict(n=9, top1=9, top10=9))
        for width, stats in report["levels"].items():
            self.assertEqual(stats["requests"], 18)
            self.assertEqual(stats["full_waves"], 2 * (9 // int(width)))
            self.assertGreater(stats["overlapping_waves"], 0)
        self.assertNotIn("assembleJob", json.dumps(report))
