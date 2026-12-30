"""Scheduling, integrity and offline evidence checks for sustained C4 replay."""
import io
import json
from pathlib import Path
import sys
import tempfile
from threading import Barrier, Event
import time
import unittest
from unittest.mock import patch

from c4_sustained import compare, distribution, evaluate, main, run_block, summarize
from checkout import digest
from daemon import serve


class SustainedTests(unittest.TestCase):
    def test_strict_cli_checks_labels_before_replay_and_preserves_privacy(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        out = root / "report.json"
        args = ["c4_sustained.py", "--before", sys.executable, "--after", sys.executable,
                "--repo", str(root), "--queries", "-", "--out", str(out), "--require-confirmed-negatives"]
        row = dict(query="private sample", expected=None)
        with patch("sys.argv", args), patch("c4_sustained.subprocess.run"), patch(
                "c4_sustained.subprocess.check_output", return_value=b""), patch(
                "c4_sustained.evaluate", return_value={}) as run:
            for invalid in (row, dict(query="unjudged")):
                with patch("sys.stdin", io.StringIO(json.dumps(invalid))), self.assertRaisesRegex(ValueError, "confirmed"):
                    main()
            run.assert_not_called()
            self.assertFalse(out.exists())
            with patch("sys.stdin", io.StringIO(json.dumps(dict(row, confirmed_negative=True)))):
                main()
        self.assertEqual(run.call_args.args[2], [dict(row, kind="absent")])
        self.assertEqual(json.loads(out.read_bytes()), {"require_confirmed_negatives": True})

    def test_strict_cli_rejects_tokio_without_reading_archive(self):
        with patch("sys.argv", ["c4_sustained.py", "--before", "a", "--after", "b", "--tokio-crate",
                                "unused", "--out", "unused", "--require-confirmed-negatives"]), patch(
                "sys.stderr", new_callable=io.StringIO) as error, self.assertRaises(SystemExit) as exit_status:
            main()
        self.assertEqual(exit_status.exception.code, 2)
        self.assertIn("requires --repo and --queries", error.getvalue())

    def test_cold_rejects_explicit_duration_before_resolving_binaries(self):
        args = ["c4_sustained.py", "--before", "a", "--after", "b", "--tokio-crate",
                "unused", "--out", "unused"]
        for options in (["--seconds", "60", "--cold"], ["--cold", "--seconds", "60"],
                        ["--seconds=1", "--cold"]):
            with self.subTest(options=options), patch("sys.argv", args + options):
                with patch("sys.stderr", new_callable=io.StringIO) as error, self.assertRaises(SystemExit) as status:
                    main()
                self.assertEqual(status.exception.code, 2)
                self.assertIn("--seconds", error.getvalue())
                self.assertIn("--cold", error.getvalue())

    def test_duration_passed_to_replay(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        args = ["c4_sustained.py", "--before", sys.executable, "--after", sys.executable,
                "--repo", str(root), "--queries", "-"]
        cases = (([], 60), (["--seconds", "60"], 60), (["--seconds", "5"], 5), (["--cold"], None))
        with patch("c4_sustained.subprocess.run"), patch("c4_sustained.subprocess.check_output", return_value=b""), \
                patch("c4_sustained.load_requests", return_value=[]):
            for i, (options, expected) in enumerate(cases):
                argv = args + ["--out", str(root / f"report-{i}.json")] + options
                with self.subTest(options=options), patch("sys.argv", argv), \
                        patch("c4_sustained.evaluate", return_value={}) as run:
                    main()
                    self.assertEqual(run.call_args.args[3], expected)

    def test_rejects_invalid_duration_and_cold_options(self):
        args = ["c4_sustained.py", "--before", "a", "--after", "b", "--tokio-crate",
                "unused", "--out", "unused"]
        for options in (["--seconds", "0"], ["--seconds", "-1"], ["--settle-ms", "1"],
                        ["--cold", "--settle-ms", "-1"], ["--cold", "--same-index"]):
            with self.subTest(options=options), patch("sys.argv", args + options):
                with patch("sys.stderr", new_callable=io.StringIO), self.assertRaises(SystemExit) as status:
                    main()
                self.assertEqual(status.exception.code, 2)

    def test_shared_warm_index_restores_before_snapshot_into_separate_state(self):
        binaries = dict(before="old", after="new")
        with patch("c4_sustained.binary_digest", side_effect=str), patch(
                "c4_sustained.serve") as server, patch("c4_sustained.indexed_paths", return_value=[]), patch(
                "c4_sustained.connect_workers"), patch("c4_sustained.tokio_samples", return_value=[]), patch(
                "c4_sustained.compare", return_value={}) as replay, patch("builtins.print"):
            result = evaluate(binaries, Path("."), None, 3, same_index=True)
        first, second = server.call_args_list
        self.assertEqual((first.args[0], second.args[0]), ("old", "new"))
        self.assertNotEqual(first.kwargs["state_root"], second.kwargs["state_root"])
        self.assertEqual(first.kwargs["save_index"], second.kwargs["restore_index"])
        self.assertTrue(result["same_index_per_pair"])
        self.assertIsNone(replay.call_args.kwargs["restart"])

    def test_selected_level_balances_pairs_and_counts_changed_pages(self):
        samples = [{"query": "example", "kind": "description", "expected": "file"}]
        clients = {"before": ["old"], "after": ["new"]}
        with patch("c4_sustained.search", side_effect=lambda c, s: ((1, 1, c), 0, 1)), patch(
                "c4_sustained.run_block", return_value=([(0, 0, 10**9)], 0)) as run, patch("builtins.print"):
            result = compare(clients, {"test": samples}, 1, levels=(1,), rounds=4)
        self.assertEqual(list(result["levels"]), ["1"])
        self.assertEqual(result["quality"]["test"]["changed_pages"], 1)
        self.assertEqual(result["quality"]["test"]["lost_rank"], 0)
        self.assertEqual([call.args[0][0] for call in run.call_args_list],
                         ["old", "new", "new", "old"] * 2)
        self.assertEqual([call.args[-1] for call in run.call_args_list],
                         [60, 60, 61, 61, 62, 62, 63, 63])
        with self.assertRaisesRegex(ValueError, "even"):
            compare(clients, {"test": samples}, 1, rounds=3)

    def test_snapshot_precedes_reference_writes_and_isolates_each_dag(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        snapshot = root / "snapshot"

        def index(args, **kwargs):
            state = Path(args[args.index("--state-dir") + 1])
            state.mkdir()
            (state / "dag.db").write_bytes(b"seed")

        def start(args, **kwargs):
            state = Path(args[args.index("--state-dir") + 1])
            self.assertEqual((state / "dag.db").read_bytes(), b"seed")
            self.assertFalse((state / "dag.db-wal").exists())
            (state / "dag.db").write_bytes(b"private")
            (state / "dag.db-wal").touch()
            raise RuntimeError("stop before launch")

        with patch("daemon.subprocess.run", side_effect=index) as build, patch(
                "daemon.subprocess.Popen", side_effect=start):
            for name in ("reference", "first", "second"):
                state_root = root / name
                state_root.mkdir()
                options = {"save_index": snapshot} if name == "reference" else {"restore_index": snapshot}
                with self.assertRaisesRegex(RuntimeError, "stop before launch"):
                    with serve("unused", root, state_root=state_root, **options):
                        self.fail("unexpected launch")
                self.assertEqual((snapshot / "dag.db").read_bytes(), b"seed")
            build.assert_called_once()

    def test_cold_blocks_use_fresh_clients_and_match_refill_cases(self):
        samples = [dict(query=q, kind="description", expected="file") for q in ("one", "two")]
        clients = {"before": ["old"], "after": ["new"]}
        calls = []

        def restart(build, width, repeat):
            self.assertEqual(repeat, len(calls) // 2)
            calls.append([])
            return [len(calls) - 1]

        def search(client, sample, *, timings=None):
            if timings is not None:
                calls[client].append(sample["query"])
                timings["lexical"] = 2000
                if sample["query"] == refill_queries[client % 2]:
                    timings["lexical_refill"] = 1250
            now = time.perf_counter_ns()
            return (1, 1, "same"), now, now + (3 if sample["query"] == "one" else 4) * 10**6

        def replay():
            calls.clear()
            return compare(clients, {"test": samples}, None, levels=(1,), restart=restart)

        with patch("c4_sustained.search", search), patch("builtins.print"):
            refill_queries = ["one", "one"]
            result = replay()
            self.assertEqual(len(calls), 4)
            for block in calls:
                self.assertCountEqual(block, ["one", "two"])
            for stats in result["levels"]["1"].values():
                self.assertEqual(stats["refill"], distribution([1.25, 1.25]))
                self.assertEqual(stats["refill_lexical"], distribution([2, 2]))
                self.assertEqual(stats["refill_mcp"], distribution([3, 3]))
                self.assertEqual(stats["pooled"]["test"]["n"], 4)

            self.assertEqual(result["group_digests"], {"test": digest(samples)})
            self.assertEqual(result["refill_digests"], {"test": digest(samples[:1])})
            refill_queries[:] = ["two", "two"]
            swapped = replay()
            self.assertEqual(swapped["levels"]["1"]["after"]["refill_mcp"], distribution([4, 4]))
            self.assertEqual(swapped["group_digests"], result["group_digests"])
            self.assertNotEqual(swapped["refill_digests"], result["refill_digests"])
            samples[0]["expected"] = "different"
            self.assertNotEqual(replay()["group_digests"], result["group_digests"])
            refill_queries[0] = "one"
            with self.assertRaisesRegex(ValueError, "refill cases"):
                replay()
            samples[1]["query"] = " one "
            with self.assertRaisesRegex(ValueError, "overlapping"):
                replay()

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

            self.check_blocks(run, sizes, {"1", "4", "8"}, 2)

    def test_eight_client_replay_preserves_reference_pages(self):
        self.check_replay("c4-sustained.json", "c4-tokio-load.json")

    def test_lexical_replay_preserves_reference_pages(self):
        self.check_replay("c4-tokio-load.json", "c4-lexical-load.json")

    def test_cold_replay_preserves_reference_pages(self):
        self.check_replay("c4-lexical-load.json", "c4-cold-load.json", cold=True)
        self.check_replay("c4-lexical-load.json", "c4-cold-ready.json", cold=True, settle_ms=1000)

    def test_cold_confirmations_use_the_same_builds_and_queries(self):
        evidence = Path(__file__).resolve().parents[2] / "docs/roadmap/evidence"
        initial = json.loads((evidence / "c4-cold-load.json").read_bytes())
        ready = json.loads((evidence / "c4-cold-ready.json").read_bytes())
        extended = json.loads((evidence / "c4-cold-confirmation.json").read_bytes())
        self.assertEqual(set(extended), {"tokio", "docdex"})
        for corpus, run in extended.items():
            ref = (ready if corpus == "docdex" else initial)[corpus]
            self.assertEqual(run["binary_sha256"]["before"],
                             "52c5377cabc09ee078d437723588f2ad0699ca57ece41fbbf105eb261227e800")
            for name in ("corpus", "paths_digest", "workload_digest", "mode", "cutoff",
                         "quality", "settle_ms"):
                self.assertEqual(run.get(name), ref.get(name))
            sizes = {"tokio": 44} if corpus == "tokio" else {"history": 310, "docdex": 194}
            self.check_blocks(run, sizes, {"8"}, 32 if corpus == "tokio" else 24, cold=True)
            for other in (run, ready[corpus]):
                self.assertEqual(other["binary_sha256"]["after"], initial[corpus]["binary_sha256"]["after"])
                for field in ("group_digests", "refill_digests"):
                    self.assertEqual(other[field], initial[corpus][field])
                self.assertEqual(other["levels"]["8"]["before"]["blocks"][0]["refill"]["n"],
                                 initial[corpus]["levels"]["8"]["before"]["blocks"][0]["refill"]["n"])

    def test_tail_replays_use_identical_inputs_and_one_candidate(self):
        evidence = Path(__file__).resolve().parents[2] / "docs/roadmap/evidence"
        previous = json.loads((evidence / "c4-cold-confirmation.json").read_bytes())
        runs = json.loads((evidence / "c4-tail.json").read_bytes())
        expected = {"immediate": {"tokio": 64, "docdex": 24},
                    "ready": {"tokio": 32, "docdex": 24}, "review": {"tokio": 64},
                    "confirmation": {"tokio": 96}}
        self.assertEqual(runs.keys(), expected.keys())
        candidate = runs["immediate"]["tokio"]["binary_sha256"]["after"]
        self.assertRegex(candidate, r"^[0-9a-f]{64}$")
        for series, corpora in expected.items():
            self.assertEqual(runs[series].keys(), corpora.keys())
            for corpus, rounds in corpora.items():
                run = runs[series][corpus]
                ref = previous[corpus]
                baseline = ref["binary_sha256"]["before" if series == "review" else "after"]
                self.assertNotEqual(candidate, baseline)
                self.assertEqual(run["binary_sha256"], {"before": baseline, "after": candidate})
                delay = 1000 if series in ("ready", "confirmation") else 0
                self.assertEqual(run.get("settle_ms", 0), delay)
                for key in ("corpus", "paths_digest", "workload_digest", "mode", "cutoff",
                            "quality", "group_digests", "refill_digests"):
                    self.assertEqual(run.get(key), ref.get(key))
                sizes = {"tokio": 44} if corpus == "tokio" else {"history": 310, "docdex": 194}
                self.check_blocks(run, sizes, {"8"}, rounds, cold=True)
                count = ref["levels"]["8"]["before"]["blocks"][0]["refill"]["n"]
                self.assertEqual(run["levels"]["8"]["before"]["refill"]["n"], count * rounds)

    def test_final_tokio_replays_and_private_history_audit(self):
        evidence = Path(__file__).resolve().parents[2] / "docs/roadmap/evidence"
        ref = json.loads((evidence / "c4-tail.json").read_bytes())["ready"]
        report = json.loads((evidence / "c4-final.json").read_bytes())
        for series, seconds, rounds in (("pilot", 12, 4), ("sustained", 60, 2),
                                        ("ready", None, 12), ("confirmation", None, 32)):
            run = report[series]
            for key in ("binary_sha256", "corpus", "paths_digest", "mode", "cutoff", "quality"):
                self.assertEqual(run[key], ref["tokio"][key])
            self.assertEqual(run["minimum_block_seconds"], seconds)
            if seconds is None:
                for key in ("group_digests", "refill_digests", "settle_ms"):
                    self.assertEqual(run[key], ref["tokio"][key])
            widths = {"8"} if series == "confirmation" else {"1", "4", "8"}
            self.check_blocks(run, {"tokio": 44}, widths, rounds,
                              cold=seconds is None, pilot=series == "pilot")

        audit = report["history"]
        baseline = json.loads((evidence / "c4-negative-audit.json").read_bytes())
        self.assertEqual({k: audit[k] for k in baseline}, baseline)
        replay = audit["unjudged_replay"]
        self.assertEqual(replay["binary_sha256"], ref["docdex"]["binary_sha256"]["after"])
        self.assertEqual(replay["paths_digest"], ref["docdex"]["paths_digest"])
        self.assertEqual(replay["cutoff"], 10)
        fields = {"both_empty", "both_nonempty", "only_off_nonempty", "only_focused_nonempty"}
        self.assertEqual(replay.keys(), fields | {"binary_sha256", "paths_digest", "cutoff"})
        self.assertTrue(all(type(replay[k]) is int and replay[k] >= 0 for k in fields))
        self.assertEqual(sum(replay[k] for k in fields), baseline["counts"]["unjudged"])

    def test_empty_page_recovery_preserves_control_pages(self):
        evidence = Path(__file__).resolve().parents[2] / "docs/roadmap/evidence"
        baseline = json.loads((evidence / "c4-tail.json").read_bytes())["ready"]
        report = json.loads((evidence / "c4-recovery.json").read_bytes())
        self.check_recovery(report["pilot"], baseline, pilot=True)
        self.check_recovery(report, baseline, pilot=False)
        self.assertNotEqual(report["docdex"]["binary_sha256"]["after"],
                            report["pilot"]["docdex"]["binary_sha256"]["after"])

    def check_recovery(self, report, baseline, *, pilot):
        docdex = report["docdex"]
        binaries = docdex["binary_sha256"]
        self.assertEqual(binaries["before"], baseline["docdex"]["binary_sha256"]["after"])
        self.assertNotEqual(binaries["before"], binaries["after"])
        self.assertRegex(binaries["after"], r"^[0-9a-f]{64}$")
        for key in ("corpus", "paths_digest", "workload_digest", "mode", "cutoff", "group_digests"):
            self.assertEqual(docdex[key], baseline["docdex"][key])
        self.assertEqual(docdex["reviewed"], dict(n=6, before_top10=0, after_top10=6,
                                                   after_top1=6, other_changed_pages=0,
                                                   verified_excerpts=6))
        for label in ("history", "docdex"):
            expected = dict(baseline["docdex"]["quality"][label])
            if label == "history":
                expected["changed_pages"] = 6
            self.assertEqual(docdex["quality"][label], expected)

        runs = [("sustained", 2, 60), ("ready", 12, None), ("sustained_reverse", 2, 60),
                ("paired", 16, 3)]
        if pilot:
            runs.extend([("confirmation", 24, None), ("reverse", 16, 3)])
        else:
            runs.append(("paired_reverse", 32, 3))
        for series, rounds, duration in runs:
            run = report[series]
            self.assertEqual(run["minimum_block_seconds"], duration)
            if duration == 3:
                self.assertIs(run["same_index_per_pair"], True)
            if series in ("reverse", "sustained_reverse", "paired_reverse"):
                self.assertEqual(run["binary_sha256"], dict(before=binaries["after"], after=binaries["before"]))
            else:
                self.assertEqual(run["binary_sha256"], binaries)
            if series in ("reverse", "sustained_reverse") or (not pilot and duration is not None):
                for builds in run["levels"].values():
                    for stats in builds.values():
                        for block in stats["blocks"]:
                            self.assertGreater(block["server_cpu_ms"], 0)
            for key in ("corpus", "paths_digest", "mode", "cutoff", "quality"):
                self.assertEqual(run[key], baseline["tokio"][key])
            if duration is None:
                for key in ("group_digests", "refill_digests", "settle_ms"):
                    self.assertEqual(run[key], baseline["tokio"][key])
            widths = {"4"} if series in ("confirmation", "paired_reverse") else {"1", "4", "8"}
            self.check_blocks(run, {"tokio": 44}, widths, rounds, cold=duration is None,
                              minimum_seconds=duration)

    def check_replay(self, reference, candidate, *, cold=False, settle_ms=0):
        evidence = Path(__file__).resolve().parents[2] / "docs/roadmap/evidence"
        prior = json.loads((evidence / reference).read_text(encoding="utf8"))
        runs = json.loads((evidence / candidate).read_text(encoding="utf8"))
        self.assertEqual(set(runs), set(prior))
        self.assertEqual(runs["docdex"]["binary_sha256"], runs["tokio"]["binary_sha256"])
        for corpus, run in runs.items():
            ref = prior[corpus]
            self.assertEqual(run["binary_sha256"]["before"], ref["binary_sha256"]["after"])
            self.assertNotEqual(run["binary_sha256"]["after"], run["binary_sha256"]["before"])
            for key in ("corpus", "paths_digest", "workload_digest", "mode", "cutoff"):
                self.assertEqual(run.get(key), ref.get(key))
            self.assertEqual(set(run["quality"]), set(ref["quality"]))
            sizes = {}
            for label, quality in run["quality"].items():
                expected = ref["quality"][label]["after"]
                self.assertEqual(quality["before"], expected)
                self.assertEqual(quality["after"], expected)
                for key in ("lost_rank", "lost_top10", "gained_top10", "changed_pages"):
                    self.assertEqual(quality[key], 0)
                sizes[label] = sum(v["n"] for v in expected.values())
            self.assertEqual(run.get("settle_ms", 0), settle_ms)
            rounds = {"tokio": 4, "docdex": 2}
            if cold:
                rounds = {"tokio": 32 if settle_ms else 64, "docdex": 24}
            self.check_blocks(run, sizes, {"8"}, rounds[corpus], cold=cold)

    def check_blocks(self, run, sizes, widths, rounds, *, cold=False, pilot=False, minimum_seconds=60):
        labels = sizes.keys()
        if cold:
            self.assertIsNone(run["minimum_block_seconds"])
            self.assertIs(run["fresh_process_per_block"], True)
            self.assertIs(run["same_index_per_pair"], True)
            self.assertIs(run["isolated_state_per_block"], True)
            for field in ("group_digests", "refill_digests"):
                self.assertEqual(run[field].keys(), labels)
                for value in run[field].values():
                    self.assertRegex(value, r"^[0-9a-f]{64}$")
            if "history" in sizes:
                self.assertEqual(run["group_digests"]["history"], run["workload_digest"])
        else:
            self.assertGreaterEqual(run["minimum_block_seconds"], 12 if pilot else minimum_seconds)
        self.assertEqual(set(run["levels"]), widths)
        for width, builds in run["levels"].items():
            self.assertEqual(set(builds), {"before", "after"})
            if cold:
                counts = {b["refill"]["n"] for s in builds.values() for b in s["blocks"]}
                self.assertEqual(len(counts), 1)
                self.assertTrue(0 < next(iter(counts)) <= sum(sizes.values()))
            for stats in builds.values():
                blocks = stats["blocks"]
                self.assertEqual([b["seed"] for b in blocks], list(range(60, 60 + rounds)))
                if cold:
                    self.assertEqual(stats["refill"]["n"], sum(b["refill"]["n"] for b in blocks))
                    for item in [stats, *blocks]:
                        for k in ("refill", "refill_lexical", "refill_mcp"):
                            p = item[k]
                            self.assertEqual(p["n"], item["refill"]["n"])
                            self.assertTrue(0 < p["p50_ms"] <= p["p95_ms"] <= p["p99_ms"])
                for block in blocks:
                    self.assertGreater(block["passes"], 0)
                    calls = block["passes"] * sum(sizes.values())
                    if cold:
                        self.assertEqual(block["passes"], 1)
                        self.assertGreater(block["seconds"], 0)
                        self.assertGreater(block["mean_in_flight"], 0 if width == "1" else 1)
                    else:
                        self.assertGreaterEqual(block["seconds"], run["minimum_block_seconds"])
                        self.assertGreater(block["mean_in_flight"], int(width) * .8)
                    # Rate and elapsed time are rounded independently, to .01/s and .001s.
                    delta = .005 + .0005 * calls / (block["seconds"] - .0005) / block["seconds"]
                    self.assertAlmostEqual(block["requests_s"], calls / block["seconds"], delta=delta)
                    self.assertLessEqual(block["mean_in_flight"], int(width))
                    self.assertEqual(len(block["p95_by_third_ms"]), 3)
                    # Thirds group request starts. A long in-flight request
                    # can span the whole middle third of a short block.
                    thirds = block["p95_by_third_ms"]
                    self.assertGreater(thirds[0], 0)
                    for part, value in enumerate(thirds[1:], 1):
                        if value is None and minimum_seconds == 3 and part == 1:
                            span = block["seconds"] * 1000 / 3
                            self.assertGreaterEqual(thirds[0], span)
                            self.assertGreaterEqual(block["latency"]["tokio"]["p95_ms"], span)
                        elif value is None and pilot:
                            self.assertEqual(width, "1")
                            self.assertEqual(calls, 44)
                            self.assertGreaterEqual(block["latency"]["tokio"]["p99_ms"],
                                                    block["seconds"] * 1000 / 3)
                        elif not (cold and value is None):
                            self.assertGreater(value, 0)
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
