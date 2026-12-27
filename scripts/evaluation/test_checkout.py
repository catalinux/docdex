import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch
from urllib.error import HTTPError

from checkout import (KINDS, batch_hits, cases, digest, identifier_trial, measure, rank, result_limit,
                      study_identifiers, summarize, validate_pairs, words)
from compare_identifiers import EVIDENCE, REVISION, VARIANTS, check_pages, compare, load_samples, retrieve, summary
from daemon import build_info, serve
from validate_c4 import (check_coverage, check_csv, check_descriptions, check_direct, check_tokio, docdex_followup,
                         paired, tokio_samples)


class CheckoutTests(unittest.TestCase):
    def test_direct_coverage_uses_individual_repo_search_and_checks_negatives(self):
        samples = [dict(id="a", query="runJob", expected="job.ts", kind="symbol"),
                   dict(id="b", query="not present", expected=None, kind="absent")]
        client = Mock()
        page = dict(hits=[dict(doc_id="job.ts", path="job.ts", score=3)])
        client.tool.side_effect = [page, dict(hits=[])]
        result = check_direct(client, samples)
        self.assertEqual((result["top1"], result["top10"], result["absent"]), (1, 1, 1))
        client.tool.assert_any_call("docdex_search", dict(query="runJob", limit=10, repo_only=True), 120)
        client.tool.side_effect = [dict(hits=[]), dict(hits=[])]
        with self.assertRaisesRegex(ValueError, "rank regressed for a"):
            check_direct(client, samples)
        client.tool.side_effect = [page, page]
        with self.assertRaisesRegex(ValueError, "unexpected hits for b"):
            check_direct(client, samples)

    def test_coverage_requires_each_target_and_empty_negative_controls(self):
        samples = [dict(id=i, kind=kind) for i, kind in enumerate(
            ("description", "phrase", "natural", "absent"))]
        rows = {i: dict(rank=10, hits=10) for i in range(3)}
        rows[3] = dict(rank=0, hits=0)
        check_coverage(samples, rows)
        for i in range(3):
            for miss in (0, 11):
                with self.assertRaisesRegex(ValueError, f"rank regressed for {i}"):
                    check_coverage(samples, {**rows, i: dict(rank=miss, hits=10)})
        with self.assertRaisesRegex(ValueError, "unexpected hits for 3"):
            check_coverage(samples, {**rows, 3: dict(rank=0, hits=1)})

    def test_description_guard_checks_each_original_target(self):
        samples = [dict(id=i, kind="description") for i in range(30)]
        rows = {s["id"]: dict(rank=10) for s in samples}
        check_descriptions(samples, rows)
        for miss in (0, 11):
            with self.assertRaisesRegex(ValueError, "every original"):
                check_descriptions(samples, {**rows, 7: dict(rank=miss)})
        with self.assertRaisesRegex(ValueError, "every original"):
            check_descriptions(samples[:-1], rows)

    def test_docdex_followup_excludes_original_queries_and_requires_indexed_targets(self):
        manual = json.loads((EVIDENCE / "c4-unseen.json").read_text(encoding="utf8"))
        indexed = {path for _, _, path in manual if path} | {"extra.rs"}
        sample = dict(kind="description", expected="extra.rs", query="held out", id="extra")
        generated = [dict(kind="description", query="prior")] * 120 + [sample]
        expected = [sample] + [dict(id=digest(row), kind=row[0], query=row[1], expected=row[2])
                               for row in manual]
        with patch("validate_c4.cases", return_value=generated):
            with self.assertRaisesRegex(ValueError, "changed"):
                docdex_followup(None, indexed, [])
            with patch("validate_c4.DOCDEX_FOLLOWUP", digest(expected)):
                self.assertEqual(docdex_followup(None, indexed, [dict(query="prior")]), expected)
                with self.assertRaisesRegex(ValueError, "duplicate"):
                    docdex_followup(None, indexed, [sample])
                with self.assertRaisesRegex(ValueError, "unindexed"):
                    docdex_followup(None, indexed - {"extra.rs"}, [])

    def test_csv_guard_uses_description_and_rejects_misses_and_rank_five(self):
        samples = [dict(id=kind, kind=kind, expected="src/index/table.rs")
                   for kind in ("partial_trace", "natural")]
        rows = {"partial_trace": dict(rank=1), "natural": dict(rank=4)}
        self.assertEqual(check_csv(samples, rows), 4)
        for rank in (0, 5):
            rows["natural"]["rank"] = rank
            with self.assertRaisesRegex(ValueError, "CSV reader rank regressed"):
                check_csv(samples, rows)

    def test_tokio_cases_are_frozen_and_require_indexed_targets(self):
        manual = json.loads((EVIDENCE / "c4-tokio.json").read_text(encoding="utf8"))
        indexed = {path for _, _, path in manual if path}
        samples = tokio_samples(indexed)
        self.assertEqual(len({s["query"] for s in samples}), 28)
        with self.assertRaisesRegex(ValueError, "unindexed"):
            tokio_samples(indexed - {"src/sync/barrier.rs"})
        with patch("validate_c4.json.loads", return_value=manual[::-1]):
            with self.assertRaisesRegex(ValueError, "changed"):
                tokio_samples(indexed)

    def test_tokio_followup_requires_a_hit_for_each_target_and_no_spurious_results(self):
        manual = json.loads((EVIDENCE / "c4-tokio.json").read_text(encoding="utf8"))
        samples = tokio_samples({path for _, _, path in manual if path})
        evidence = json.loads((EVIDENCE / "c4-followup.json").read_text(encoding="utf8"))
        extra = tokio_samples({row[2] for row in evidence["cases"] if row[2]}, followup=True)
        self.assertEqual(len(extra), 16)
        rows = {s["id"]: dict(rank=10, hits=10) if s["expected"] else dict(rank=0, hits=0)
                for s in extra}
        rows.update({s["id"]: dict(rank=1, hits=10) for s in samples})
        for kind, path, label, cutoff in [
            ("natural", "src/net/lookup_host.rs", "host", 6),
            ("natural", "src/runtime/task/error.rs", "join_error", 1),
            ("exact", "src/net/tcp/listener.rs", "tcp_listener", 1),
        ]:
            key = next(s["id"] for s in samples if s["kind"] == kind and s["expected"] == path)
            rows[key]["rank"] = cutoff
            self.assertEqual(check_tokio(samples, extra, rows)[f"focused_{label}_rank"], cutoff)
            for miss in (0, cutoff + 1):
                with self.assertRaisesRegex(ValueError, f"{label} rank regressed"):
                    check_tokio(samples, extra, {**rows, key: dict(rank=miss, hits=10)})
        target = next(s["id"] for s in extra if s["expected"])
        with self.assertRaisesRegex(ValueError, "rank regressed"):
            check_tokio(samples, extra, {**rows, target: dict(rank=0, hits=10)})
        negative = next(s["id"] for s in extra if not s["expected"])
        rows[negative]["hits"] = 1
        with self.assertRaisesRegex(ValueError, "unexpected hits"):
            check_tokio(samples, extra, rows)

    def test_paired_counts_churn_and_false_positives_once_per_case(self):
        samples = [dict(id=i, kind="natural" if i < 2 else "absent") for i in range(3)]
        rows = [dict(**sample, variant=mode, run=run, rank=ranks[sample["id"]],
                     hits=int(bool(ranks[sample["id"]])) if sample["id"] < 2 else int(mode == "on"),
                     page_digest="stable", ms=run + 1, searches=1, symbol_calls=0)
                for mode, ranks in [("on", [1, 0, 0]), ("focused", [0, 2, 0])]
                for run in range(2) for sample in samples]
        result = paired(samples, rows, 2)
        totals = result["groups"]["all"]
        self.assertEqual((totals["lost_top10"], totals["gained_top10"]), (1, 1))
        self.assertEqual((totals["on"]["false_positives"], totals["focused"]["false_positives"]), (1, 0))
        self.assertEqual((totals["on"]["n"], totals["on"]["p95_ms"]), (2, 2))
        self.assertEqual(result["changes"][-1], dict(case=3, kind="absent", metric="hits", on=1, focused=0))
        for invalid in [rows[:-1], rows + rows[:1], [dict(rows[0], page_digest="changed"), *rows[1:]]]:
            with self.assertRaises(ValueError):
                paired(samples, invalid, 2)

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
        for query in ("lib/worker.ts", "at worker (lib/worker.ts:1:1)", "which worker?",
                      "one two three four five six seven eight nine"):
            self.assertEqual(identifier_trial(client, query, paths, 10), (paths, paths, paths, 0, 0))
        client.tool.assert_not_called()

    def test_bounded_trial_stops_at_first_match_or_four_source_files(self):
        paths = ["guide.md", "a.rs", "b.rs", "c.rs", "d.rs", "e.rs"]
        client = Mock()
        client.tool.side_effect = [{"file": "a.rs", "symbols": []},
                                   {"file": "b.rs", "symbols": [{"name": "LoadWidget"}]}]
        result = identifier_trial(client, "load_widget", paths, 10, bounded=True)
        self.assertEqual(result[2:], (["b.rs", "guide.md", "a.rs", *paths[3:]], 0, 2))
        client.tool.side_effect = [{"file": p, "symbols": []} for p in paths[1:5]]
        result = identifier_trial(client, "load_widget", paths, 10, bounded=True)
        self.assertEqual(result[2:], (paths, 0, 4))

    def test_bounded_trial_requires_confirmation_before_adding_a_fused_hit(self):
        for matches in (False, True):
            client = Mock()
            client.tool.side_effect = [
                {"truncated": False, "results": [{"query": "loadwidget", "response": {
                    "hits": [{"path": "b.rs"}]}}]},
                {"file": "b.rs", "symbols": [{"name": "load_widget"}] if matches else []}]
            result = identifier_trial(client, "load widget", ["guide.md"], 1, bounded=True)
            self.assertEqual(result[2:], (["b.rs"] if matches else ["guide.md"], 1, 1))

    def test_timed_variants_issue_independent_calls(self):
        paths = ["a.rs", "b.rs"]
        for variant, counts in [("on", (1, 0)), ("fusion", (2, 0)), ("symbols", (1, 2)),
                                ("combined", (2, 2)), ("bounded", (2, 1))]:
            client = Mock()
            client.tool.side_effect = [{"file": p, "symbols": [{"name": "load_widget"}]} for p in paths]
            with patch("checkout.batch_hits", return_value=[[{"path": "a.rs"}]]) as extra, \
                    patch("compare_identifiers.batch_hits", return_value=[[{"path": p} for p in paths]]) as base:
                self.assertEqual(retrieve(client, "load widget", variant), (paths, *counts))
                base.assert_called_once_with(client, ["load widget"], 10)
                self.assertEqual((1 + extra.call_count, client.tool.call_count), counts)

    def test_paired_runs_separate_negative_controls_and_omit_private_inputs(self):
        samples = [dict(id="pos", kind="natural", query="private query", expected="target.rs"),
                   dict(id="neg", kind="absent", query="unknown", expected=None)]
        with patch("compare_identifiers.retrieve", return_value=(["target.rs"], 1, 0)) as run:
            rows = compare(Mock(), samples, 2)
        self.assertEqual(run.call_count, len(samples) * 2 * len(VARIANTS))
        self.assertEqual({(r["run"], r["id"], r["variant"]) for r in rows},
                         {(i, s["id"], v) for i in range(2) for s in samples for v in VARIANTS})
        self.assertNotIn("private query", json.dumps(rows))
        self.assertNotIn("target.rs", json.dumps(rows))
        stats = summary([r for r in rows if r["variant"] == "on"])
        self.assertEqual((stats["n"], stats["top1"], stats["absent"], stats["false_positives"]),
                         (2, 2, 2, 2))

    def test_wrong_corpus_rejected_before_case_selection(self):
        with patch("compare_identifiers.subprocess.check_output", return_value="other"):
            with self.assertRaisesRegex(ValueError, "revision"):
                load_samples(Path("."), set())

    def test_native_ranking_keeps_abstentions_separate_from_misses(self):
        samples = [dict(id="pos", kind="natural", query="fetch service requests", expected="target.rs"),
                   dict(id="neg", kind="absent", query="service flight schedule", expected=None)]
        with patch("compare_identifiers.batch_hits", return_value=[[]]) as batch, \
                patch("compare_identifiers.identifier_trial") as trial:
            rows = compare(Mock(), samples, 1, native_ranking="focused")
        self.assertEqual(batch.call_count, 2)
        trial.assert_not_called()
        self.assertEqual({row["variant"] for row in rows}, {"focused"})
        stats = summary(rows)
        self.assertEqual((stats["n"], stats["top10"], stats["absent"], stats["false_positives"]),
                         (1, 0, 1, 0))

    def test_native_page_check_detects_changes_below_the_target_and_ties(self):
        samples = [dict(id="case", kind="natural", query="private query", expected="target.rs")]
        first = dict(doc_id="target.rs", path="target.rs", score=3)
        a = dict(doc_id="table.csv/1", path="table.csv", score=2)
        b = dict(a, doc_id="table.csv/2")

        def report(*others):
            with patch("compare_identifiers.batch_hits", return_value=[[first, *others]]):
                rows = compare(Mock(), samples, 2, native_ranking="focused")
            return dict(corpus="rev", cases="set", repeats=2, cutoff=10, rows=rows)

        base = report(a, b)
        self.assertNotIn("table.csv", json.dumps(base))
        self.assertNotIn("private query", json.dumps(base))
        check_pages(base, dict(base, rows=list(reversed(base["rows"]))))
        for changed in (report(b, a), report(a, dict(b, score=1)), report(a, dict(b, path="new.csv")),
                        dict(base, cutoff=8), dict(base, rows=base["rows"][:1]),
                        dict(base, rows=base["rows"] * 2), dict(base, rows=[])):
            with self.assertRaises(ValueError):
                check_pages(base, changed)

    def test_manual_queries_require_indexed_targets_and_complete_groups(self):
        manual = json.loads((EVIDENCE / "c4-queries.json").read_text(encoding="utf8"))
        indexed = {target for _, _, target in manual if target}
        with patch("compare_identifiers.subprocess.check_output", return_value=REVISION), \
                patch("compare_identifiers.cases", return_value=[]), \
                patch("compare_identifiers.validate_pairs"):
            self.assertEqual(len(load_samples(Path("."), indexed)), 24)
            with self.assertRaisesRegex(ValueError, "unindexed"):
                load_samples(Path("."), set())
            with patch("compare_identifiers.json.loads", return_value=manual[:-1]):
                with self.assertRaisesRegex(ValueError, "incomplete"):
                    load_samples(Path("."), indexed)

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
    def test_focused_batch_recovers_forms_and_rejects_an_unrelated_task(self):
        binary = Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(strict=True)
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "shop"
            repo.mkdir()
            (repo / "labels.rs").write_text("pub fn print(label: Label) {}")
            (repo / "notes.md").write_text("Shipping shipping shipping")
            (repo / "messages.ts").write_text('export const welcome = "Hello"')
            queries = ["Where are shipping labels printed?", "convert label into braille audio",
                       "Change the English welcome", "labels.rs"]
            with serve(binary, repo, "focused", mcp_max_results=10) as client:
                positive, negative, named, direct = batch_hits(client, queries, 10)
            self.assertEqual(positive[0]["path"], "labels.rs")
            self.assertIn("focused_query_match", positive[0]["retrieval_explanation"]["signals"])
            self.assertEqual(negative, [])
            self.assertEqual(named[0]["path"], "messages.ts")
            self.assertEqual(direct[0]["path"], "labels.rs")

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
