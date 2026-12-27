"""Scheduling, integrity and offline evidence checks for sustained C4 replay."""
import json
from pathlib import Path
from threading import Barrier, Event
import unittest
from unittest.mock import patch

from c4_sustained import distribution, run_block, summarize


class SustainedTests(unittest.TestCase):
    def test_fast_client_continues_before_slow_response(self):
        started = Barrier(2, timeout=5)
        continued = Event()
        counts = [0, 0]

        def search(client, sample):
            counts[client] += 1
            if counts[client] == 1:
                started.wait()
                if client == 0:
                    self.assertTrue(continued.wait(5))
            elif client == 1:
                continued.set()
            return sample, 0, 1

        samples = list(range(8))
        with patch("c4_sustained.search", search), patch(
                "c4_sustained.time.perf_counter_ns", side_effect=[0, 10**9, 2 * 10**9, 2 * 10**9]):
            rows, start = run_block([0, 1], samples, samples, 2, 60)
        self.assertEqual(start, 0)
        self.assertCountEqual([row[0] for row in rows], samples * 2)

    def test_same_rank_different_page_aborts(self):
        with patch("c4_sustained.search", return_value=((1, 1, "new"), 0, 1)):
            with self.assertRaisesRegex(ValueError, "unstable page at case 1"):
                run_block([0], ["private"], [(1, 1, "original")], 1, 60)

    def test_measurement_includes_drain_and_checks_coverage(self):
        ms = 10**6
        rows = [(0, 0, 4 * ms), (1, ms, 9 * ms), (2, 4 * ms, 10 * ms),
                (3, 10 * ms, 12 * ms)]
        block = summarize(rows, 0, 4, 2)
        self.assertEqual(block["p95_by_third_ms"], [8, 6, 2])
        self.assertEqual(block["mean_in_flight"], 1.667)
        self.assertEqual(block["requests_s"], 333.33)
        self.assertEqual(distribution(range(1, 101))["p95_ms"], 95)
        with self.assertRaisesRegex(ValueError, "uneven"):
            summarize(rows[:-1], 0, 4, 2)
        with self.assertRaisesRegex(ValueError, "overlap"):
            summarize(rows[:1], 0, 1, 2)


class EvidenceTests(unittest.TestCase):
    def test_pinned_sustained_replay(self):
        evidence = Path(__file__).resolve().parents[2] / "docs/roadmap/evidence"
        prior = json.loads((evidence / "c4-history.json").read_text(encoding="utf8"))
        runs = json.loads((evidence / "c4-sustained.json").read_text(encoding="utf8"))
        self.assertEqual(set(runs), {"docdex", "tokio"})
        for corpus, labels in (("docdex", ["history", "docdex"]), ("tokio", ["tokio"])):
            run = runs[corpus]
            for key in ("binary_sha256", "mode", "cutoff"):
                self.assertEqual(run[key], prior[key])
            if corpus == "docdex":
                self.assertEqual(run["workload_digest"], prior["workload_digest"])
            self.assertEqual(set(run["quality"]), set(labels))
            sizes = {}
            for label in labels:
                old = prior["results"][label]
                for key in ("corpus", "paths_digest"):
                    self.assertEqual(run[key], old[key])
                quality = run["quality"][label]
                for build in ("before", "after"):
                    self.assertEqual(quality[build], old["direct"][build])
                self.assertEqual(quality["gained_top10"], old["direct"]["top10_gains"])
                self.assertEqual(quality["lost_top10"], 0)
                self.assertEqual(quality["lost_rank"], 0)
                if "absent" in quality["after"]:
                    self.assertEqual(quality["new_false_positives"], 0)
                    self.assertEqual(quality["cleared_false_positives"], 0)
                sizes[label] = sum(v["n"] for v in quality["after"].values())

            self.assertGreaterEqual(run["minimum_block_seconds"], 60)
            self.assertEqual(set(run["levels"]), {"1", "4", "8"})
            for width, builds in run["levels"].items():
                self.assertEqual(set(builds), {"before", "after"})
                for stats in builds.values():
                    blocks = stats["blocks"]
                    self.assertEqual([b["seed"] for b in blocks], [60, 61])
                    for block in blocks:
                        self.assertGreaterEqual(block["seconds"], run["minimum_block_seconds"])
                        self.assertGreater(block["passes"], 0)
                        calls = block["passes"] * sum(sizes.values())
                        self.assertAlmostEqual(block["requests_s"], calls / block["seconds"], delta=.01)
                        self.assertGreater(block["mean_in_flight"], int(width) * .8)
                        self.assertLessEqual(block["mean_in_flight"], int(width))
                        self.assertEqual(len(block["p95_by_third_ms"]), 3)
                        self.assertTrue(all(x > 0 for x in block["p95_by_third_ms"]))
                        self.assertEqual(set(block["latency"]), set(labels))
                        for label in labels:
                            self.assertEqual(block["latency"][label]["n"], sizes[label] * block["passes"])
                    self.assertEqual(set(stats["pooled"]), set(labels))
                    for label, pooled in stats["pooled"].items():
                        parts = [b["latency"][label] for b in blocks]
                        self.assertEqual(pooled["n"], sum(p["n"] for p in parts))
                        for key in ("p50_ms", "p95_ms", "p99_ms"):
                            self.assertLessEqual(min(p[key] for p in parts), pooled[key])
                            self.assertLessEqual(pooled[key], max(p[key] for p in parts))
                        for p in parts + [pooled]:
                            self.assertTrue(0 < p["p50_ms"] <= p["p95_ms"] <= p["p99_ms"])
