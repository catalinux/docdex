import json
import os
from copy import deepcopy
from pathlib import Path
import sys
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from unittest.mock import Mock, patch

from c4_concurrency import (check_probe_limits, compare_pages, connect_workers, diagnose_misses,
                            evaluate, load_requests, main, measure, percentile, quality, replay, search)
from daemon import serve
from c4_negative_audit import audit, replay_unjudged
from checkout import digest
from compare_identifiers import REVISION
from validate_c4 import EVIDENCE, TOKIO, check_history_report, history_latency


class ConcurrentSearchTests(unittest.TestCase):
    def test_unjudged_replay_counts_presence_without_publishing_queries(self):
        samples = load_requests(['{"query":"ab","expected":"a.rs"}', '{"query":"cd","expected":null}',
                                 '{"query":"private one"}', '{"query":"private two"}',
                                 '{"query":"private three"}', '{"query":"private four"}',
                                 '{"query":"private five"}'])
        paths = digest(["a.rs"])
        with (patch("c4_negative_audit.subprocess") as git,
              patch("c4_negative_audit.serve") as server,
              patch("c4_negative_audit.indexed_paths", return_value=["a.rs"]),
              patch("c4_negative_audit.binary_digest", return_value="release"),
              patch("c4_negative_audit.search") as query):
            git.check_output.side_effect = [REVISION, b""]
            query.side_effect = [((0, n, "page"), 0, 1) for n in (0, 1, 0, 2, 0, 0, 0, 4, 1, 3)]
            report = replay_unjudged(Path("release"), Path("."), samples, paths)
        self.assertEqual([call.args[2] for call in server.call_args_list], ["off", "focused"])
        self.assertEqual(server.call_args_list[0].kwargs["save_index"],
                         server.call_args_list[1].kwargs["restore_index"])
        self.assertEqual([call.args[1] for call in query.call_args_list], samples[2:] * 2)
        self.assertEqual(report, dict(binary_sha256="release", paths_digest=paths, cutoff=10,
                                      both_empty=1, both_nonempty=1, only_off_nonempty=1,
                                      only_focused_nonempty=2))

    def test_candidate_audit_keeps_unjudged_rows_and_checks_aliases(self):
        samples = load_requests(map(json.dumps, [
            {"query": "known_target", "expected": "code.rs"},
            {"query": "not_in_corpus", "expected": None, "confirmed_negative": True},
            {"query": "private_identifier"},
            {"query": "somePath"},
            {"query": "file_name"},
            {"query": "plain text"},
            {"query": "cross_file"},
        ]))
        original = deepcopy(samples)
        summary, lines = audit(samples, [(b"file_name.rs", b"some_path cross"),
                                        (b"file.rs", b"other text")])
        self.assertEqual(lines, [3, 7])
        self.assertEqual(summary, {"files": 2, "queries": 7, "unjudged": 5, "single_identifiers": 4,
                                   "no_literal_match": 3, "no_normalized_match": 2})
        self.assertEqual(samples, original)
        self.assertTrue(all(type(v) is int for v in summary.values()))
        with self.assertRaisesRegex(ValueError, "empty corpus"):
            audit(samples, [])

    def test_public_history_report_is_bound_to_the_baseline_and_both_control_routes(self):
        baseline = json.loads((EVIDENCE / "c4-concurrency.json").read_text(encoding="utf8"))
        # Older checkouts may only have the baseline. Exercise the same aggregate
        # contract with synthetic counters in memory, without private replay data.
        report = dict(mode="focused", cutoff=10, workload_digest=baseline["workload_digest"],
                      binary_sha256=dict(before=baseline["binary_sha256"], after="a" * 64),
                      results={}, protocol=dict(calls_timed=27980))
        for name, size in (("history", 310), ("docdex", 194), ("tokio", 44)):
            ref = baseline[TOKIO] if name == "tokio" else baseline
            mode = ref["modes"]["focused"]
            if name != "tokio":
                mode = mode["history" if name == "history" else "controls"]
            pair = dict(before=mode["quality"], after=deepcopy(mode["quality"]),
                        top10_gains=12 if name == "history" else 0, lost_rank=0)
            for group in pair["after"].values():
                if "top10" in group:
                    group["top10"] = group["n"]
            data = report["results"][name] = dict(corpus=ref["corpus"], paths_digest=ref["paths_digest"],
                                                  direct=pair, measurements={}, paired_waves={})
            builds = ("before", "after")
            if name == "history":
                data["first_pass_8"] = {b: dict(n=size) for b in builds}
            else:
                data["batch"] = deepcopy(pair)
            for width in (1, 4, 8):
                full = 4 * (size // width)
                rounds = 8 if name == "tokio" else 4
                for build in builds:
                    data["measurements"].setdefault(build, {})[str(width)] = dict(
                        n=4 * size, p95=1, p95_per_round=[1] * 4, full_waves=full, overlap=full)
                    data["paired_waves"].setdefault(str(width), {})[build] = dict(
                        n=rounds * size, p95=1, p95_by_round=[1] * rounds)
        expected = dict(recovered_top10=dict(description=9, terms=3), calls_timed=27980)
        self.assertEqual(check_history_report(report, baseline), expected)
        recorded = EVIDENCE / "c4-history.json"
        if recorded.exists():
            self.assertEqual(check_history_report(json.loads(recorded.read_bytes()), baseline), expected)
        for path, value in [
                ("binary_sha256.after", baseline["binary_sha256"]),
                ("workload_digest", "changed"), ("results.history.paths_digest", "changed"),
                ("results.history.direct.after.description.top10", 20),
                ("results.history.direct.after.unjudged.n", 195),
                ("results.history.direct.top10_gains", 11), ("results.docdex.direct.lost_rank", 1),
                ("results.tokio.batch.after.absent.false_positives", 1),
                ("results.history.measurements.before.8.overlap", 0),
                ("results.history.measurements.before.8.p95", True),
                ("results.history.measurements.after.4.p95_per_round", "1234"),
                ("results.history.measurements.after.4.p95_per_round", [1, -1, 1, 1]),
                ("results.docdex.paired_waves.1.before.p95_by_round", [1, 1, float("nan"), 1]),
                ("results.tokio.paired_waves.8.after.p95", float("inf")),
                ("results.tokio.paired_waves.4.after.n", 176), ("protocol.calls_timed", 27979)]:
            with self.subTest(path=path), self.assertRaises(ValueError):
                changed = deepcopy(report)
                *keys, field = path.split(".")
                node = changed
                for key in keys:
                    node = node[key]
                node[field] = value
                check_history_report(changed, baseline)

    def test_latency_flags_only_opposite_directions(self):
        history = {"measurements": {"before": {}, "after": {}}, "paired_waves": {}}
        for width, after in (("1", 2), ("4", 3), ("8", 1)):
            history["measurements"]["before"][width] = {"p95": 2}
            history["measurements"]["after"][width] = {"p95": after}
            history["paired_waves"][width] = {"before": {"p95": 3}, "after": {"p95": 2}}
        result = history_latency(history)
        self.assertEqual([k for k, row in result.items() if row["opposite_directions"]], ["4"])
        self.assertEqual(result["4"]["measurements"], {"before": 2, "after": 3})
        self.assertEqual(result["4"]["paired_waves"], {"before": 3, "after": 2})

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

    def test_confirmed_negative_opt_in_preserves_historical_shape_and_is_strict(self):
        samples = load_requests(['{"query":"missing endpoint","expected":null}'])
        self.assertEqual(samples, [dict(query="missing endpoint", expected=None, kind="absent")])
        for line in (
                '{"query":"u","confirmed_negative":true}',
                '{"query":"p","expected":"x.rs","confirmed_negative":true}',
                '{"query":"n","expected":null,"confirmed_negative":"yes"}',
        ):
            with self.subTest(line=line), self.assertRaises(ValueError):
                load_requests([line])
        for marker in ({}, {"confirmed_negative": False}, {"confirmed_negative": 1}):
            with self.subTest(marker=marker), self.assertRaisesRegex(ValueError, "confirmed_negative=true"):
                load_requests(['{"query":"confirmed","expected":null,"confirmed_negative":true}',
                               json.dumps({"query": "missing endpoint", "expected": None, **marker})],
                              require_confirmed_negatives=True)
        strict = load_requests([
            '{"query":"missing endpoint","expected":null,"confirmed_negative":true}',
        ], require_confirmed_negatives=True)
        self.assertEqual(strict, samples)

    def test_strict_history_needs_a_negative_even_when_other_queries_are_present(self):
        with self.assertRaisesRegex(ValueError, "at least one confirmed negative"):
            load_requests(['{"query":"unjudged"}', '{"query":"lookup","expected":"api.rs"}'],
                          require_confirmed_negatives=True)

    def test_cli_opt_in_passes_strict_history_without_changing_digest_shape(self):
        with tempfile.TemporaryDirectory() as root:
            queries = Path(root) / "queries.jsonl"
            out = Path(root) / "report.json"
            queries.write_text(
                '{"query":"missing endpoint","expected":null,"confirmed_negative":true}\n',
                encoding="utf8",
            )
            with patch("sys.argv", [
                    "c4_concurrency.py", "--binary", sys.executable, "--repo", ".",
                    "--queries", str(queries), "--out", str(out),
                    "--require-confirmed-negatives",
            ]), patch("c4_concurrency.evaluate", return_value={"ok": True}) as run:
                main()
            history = run.call_args.args[2]
            self.assertEqual(history, [dict(query="missing endpoint", expected=None, kind="absent")])
            self.assertEqual(json.loads(out.read_text(encoding="utf8")),
                             {"ok": True, "require_confirmed_negatives": True})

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

    def test_only_confirmed_negatives_count_as_false_positive_transitions(self):
        samples = load_requests(['{"query":"a","expected":null}', '{"query":"b","expected":null}',
                                 '{"query":"c"}', '{"query":"d","expected":"x.rs"}'])
        empty, hit = (0, 0, "x"), (0, 1, "y")
        result = compare_pages(samples, [empty, hit, empty, (5, 6, "z")], [hit, empty, hit, hit])
        self.assertEqual(result, dict(new_false_positives=1, cleared_false_positives=1,
                                      gained_top10=0, lost_top10=1))

    def test_probe_rejects_small_server_cap_and_oversized_page(self):
        client = Mock()
        client.rpc.return_value = dict(tools=[
            dict(name=name, inputSchema=dict(properties=dict(limit=dict(maximum=limit))))
            for name, limit in [("docdex_search", 40), ("docdex_batch_search", 10)]])
        with self.assertRaisesRegex(ValueError, "batch_search"):
            check_probe_limits(client)
        client.tool.return_value = dict(hits=[{}] * 41)
        with self.assertRaisesRegex(ValueError, "exceeded") as error:
            search(client, dict(query="private text", expected="target.rs"), limit=40)
        self.assertNotIn("private text", str(error.exception))

    def test_diagnostics_prioritize_loss_and_preserve_joint_ranks_without_private_data(self):
        # Synthetic observations exercise the recorded split, including the loss at five.
        ranks = [(12, 0, 12), (18, 0, 18), (33, 0, 33)]
        ranks += [(0, i, i) for i in range(2, 6)] + [(0, 0, 0)] * 5
        samples = [dict(query=f"secret{i}", expected="private.rs",
                        kind="terms" if i < 3 else "description") for i in range(12)]
        samples += load_requests(['{"query":"absent","expected":null}', '{"query":"unjudged"}',
                                  '{"query":"found","expected":"other.rs"}'])
        calls = []

        def respond(name, args, timeout):
            direct = name == "docdex_search"
            query = args["query"] if direct else args["queries"][0]
            i = int(query.removeprefix("secret"))
            limit = args["limit"]
            calls.append((query, name, limit))
            if direct:
                self.assertIs(args["repo_only"], True)
                pos = ranks[i][0] if limit == 40 else 0
            else:
                self.assertIs(args["include_libs"], False)
                pos = ranks[i][1 if limit == 10 else 2]
            hits = [dict(doc_id="hidden", score=1, path="private.rs" if j == pos else "noise.rs",
                         snippet="sensitive") for j in range(1, pos + 1)]
            if direct:
                return dict(hits=hits)
            return dict(results=[dict(query=query, response=dict(hits=hits))], truncated=False)

        client = Mock()
        client.tool.side_effect = respond
        empty = search(client, samples[0])[0]
        calls.clear()
        off = [empty] * len(samples)
        off[11] = (5, 10, "old")
        focused = [empty] * (len(samples) - 1) + [(1, 1, "found")]
        report = diagnose_misses(client, samples, off, focused)
        self.assertEqual(calls[0], ("secret11", "docdex_search", 10))
        self.assertEqual(len(calls), 12 * 4)
        self.assertEqual((report["n"], report["lost_top10"], report["in_direct40"],
                          report["in_batch10"]), (12, 1, 3, 4))
        groups = report["groups"]
        self.assertEqual(groups[0], dict(n=1, kind="description", off10=5, direct40=0,
                                        batch10=0, batch40=0, signal="not_observed"))
        self.assertEqual(sum(r["n"] for r in groups if r["signal"] == "not_observed"), 5)
        self.assertEqual(sorted(r["direct40"] for r in groups if r["signal"] == "below_top10"),
                         [12, 18, 33])
        self.assertEqual(sum(r["n"] for r in groups if r["signal"] == "route_difference"), 4)
        for private in ("secret", "private.rs", "sensitive", "hidden", "noise.rs"):
            self.assertNotIn(private, json.dumps(report))

    def test_diagnosis_rejects_changed_direct_page(self):
        client = Mock()
        client.tool.return_value = dict(hits=[])
        page = (0, 1, "changed")
        with self.assertRaisesRegex(ValueError, "unstable"):
            diagnose_misses(client, [dict(query="secret", expected="file.rs")], [page], [page])
        self.assertEqual(client.tool.call_count, 1)

    def test_wider_windows_and_route_differences_can_overlap(self):
        client = Mock()
        sample = dict(query=" padded ", expected="target.rs", kind="terms")
        hit = dict(path="target.rs", doc_id="target.rs", score=1)
        empty = dict(hits=[])
        found = dict(hits=[hit])

        def batch(response):
            return dict(results=[dict(query="padded", response=response)], truncated=False)

        client.tool.return_value = empty
        page = search(client, sample)[0]
        for wide, narrow_batch, expected in [(found, found, "route_difference"),
                                              (found, empty, "limit_sensitive"),
                                              (empty, empty, "wide_batch_only")]:
            with self.subTest(signal=expected):
                client.tool.side_effect = [empty, wide, batch(narrow_batch), batch(found)]
                report = diagnose_misses(client, [sample], [page], [page])
                self.assertEqual(report["n"], 1)
                self.assertEqual(report["groups"][0]["signal"], expected)
                self.assertEqual(report["groups"][0]["batch40"], 1)
                self.assertEqual(report["in_direct40"], int(wide is found))
                self.assertEqual(report["in_batch10"], int(narrow_batch is found))

    def test_diagnostics_follow_both_timed_workloads(self):
        history = load_requests(['{"query":"private","expected":"secret.rs"}'])
        controls = load_requests(['{"query":"negative","expected":null}'])
        hit, empty = (5, 5, "old"), (0, 0, "empty")
        with (patch("c4_concurrency.subprocess.check_output", return_value=b""),
              patch("c4_concurrency.subprocess.run"),
              patch("c4_concurrency.binary_digest", return_value="sha"),
              patch("c4_concurrency.serve") as server,
              patch("c4_concurrency.indexed_paths", return_value=["secret.rs"]),
              patch("c4_concurrency.load_samples", return_value=controls),
              patch("c4_concurrency.docdex_followup", return_value=[]),
              patch("c4_concurrency.connect_workers"),
              patch("c4_concurrency.replay") as timed):
            client = server.return_value.__enter__.return_value
            client.rpc.return_value = dict(tools=[
                dict(name=name, inputSchema=dict(properties=dict(limit=dict(maximum=40))))
                for name in ("docdex_search", "docdex_batch_search")])
            client.tool.return_value = dict(hits=[])
            miss = search(client, history[0])[0]
            timed.side_effect = [({}, [hit]), ({}, [empty]), ({}, [miss]), ({}, [empty])]

            def probe(name, args, timeout):
                self.assertEqual(timed.call_count, 4)
                if name == "docdex_search":
                    return dict(hits=[])
                return dict(truncated=False, results=[dict(query="private", response=dict(hits=[]))])

            client.tool.side_effect = probe
            report = evaluate("binary", "repo", history, 1, diagnose=True)
            self.assertEqual([call.kwargs["mcp_max_results"] for call in server.call_args_list], [40, 40])
            self.assertEqual(report["modes"]["focused"]["history"]["misses"]["lost_top10"], 1)
            self.assertNotIn("private", json.dumps(report))
            self.assertNotIn("secret.rs", json.dumps(report))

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
            self.assertEqual(len(stats["p95_by_round_ms"]), 2)
            self.assertEqual(stats["full_waves"], 2 * (9 // int(width)))
            self.assertGreater(stats["overlapping_waves"], 0)
        self.assertNotIn("assembleJob", json.dumps(report))
