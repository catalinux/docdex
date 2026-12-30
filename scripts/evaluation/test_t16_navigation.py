import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock

from report_t16_navigation import compare, summarize
from t16_navigation import PROJECTS, project_packet, schedule, trial, unpack


class NavigationPilot(unittest.TestCase):
    def test_projection_is_bounded_and_removes_only_selected_component(self):
        item = dict(path="src/main.rs", text="x" * 800, lines=[1, 3], symbols=[{"name": "a"}],
                    impact=[dict(source="src/main.rs", target="src/b.rs")])
        items = [item, dict(item, path="README.md")]
        def project(arm):
            return project_packet(items, "implementation", arm)

        full, = project("A4")
        self.assertEqual(full["symbols"], ["a"])
        self.assertEqual(full["edges"], [["src/main.rs", "src/b.rs"]])
        self.assertEqual([x["path"] for x in project("no_filter")], ["src/main.rs", "README.md"])
        self.assertEqual(project("no_symbols"), [{k: v for k, v in full.items() if k != "symbols"}])
        self.assertEqual(project("no_graph"), [{k: v for k, v in full.items() if k != "edges"}])
        many = [dict(item, path=f"{i}.rs") for i in range(10)]
        large = project_packet(many, "implementation", "no_budget")
        normal = project_packet(many, "implementation", "A4")
        self.assertGreater(len(large), len(normal))
        self.assertLessEqual(len(json.dumps(normal).encode()), 2000)
        self.assertLessEqual(len(json.dumps(large).encode()), 6000)

    def test_checksum_is_required_before_extraction(self):
        with tempfile.TemporaryDirectory() as root:
            project = next(iter(PROJECTS))
            (Path(root) / (project + ".crate")).write_bytes(b"not an approved archive")
            with self.assertRaisesRegex(ValueError, "checksum"):
                unpack(Path(root), project, Path(root))

    def test_bounded_read_and_exact_file_and_symbol(self):
        client = Mock()
        project = next(iter(PROJECTS))
        _, symbol, path = PROJECTS[project]
        hits = {"hits": [{"path": path}]}
        client.tool.side_effect = [hits, {"content": "source"}]
        model = Mock(side_effect=[(json.dumps({"open": path}), 17, 3),
                                  (json.dumps(dict(path=path, symbol=symbol)), 24, 4)])
        result = trial(client, model, project, "implementation", "A3")
        self.assertTrue(result["success"])
        self.assertEqual(result["reads"], 1)
        self.assertEqual(result["evaluated_tokens"], 41)
        client.tool.side_effect = [hits]
        wrong = Mock(return_value=(json.dumps(dict(path="wrong.rs", symbol=symbol)), 20, 4))
        result = trial(client, wrong, project, "implementation", "A3")
        self.assertFalse(result["symbol_ok"])
        self.assertEqual(result["failure"], "oracle")

    def test_markdown_path_and_unrequested_symbol_are_scored_separately(self):
        client = Mock()
        client.tool.return_value = {"evidence": [dict(path="README.md", text="usage", lines=[1, 2])]}
        for symbol in ("unexpected", None):
            response = json.dumps(dict(path="README.md", symbol=symbol))
            row = trial(client, Mock(return_value=(response, 15, 3)),
                        next(iter(PROJECTS)), "documentation", "A4")
            self.assertTrue(row["file_ok"])
            self.assertIsNone(row["symbol_ok"])
            self.assertEqual(row["success"], symbol is None)

    def test_unlisted_path_and_timeout_fail_without_selection_or_extra_reads(self):
        for model in [Mock(return_value=('{"open":"../other.rs"}', 1, 2)), Mock(side_effect=TimeoutError)]:
            client = Mock()
            client.tool.return_value = {"evidence": []}
            row = trial(client, model, next(iter(PROJECTS)), "documentation", "A4")
            self.assertFalse(row["success"])
            self.assertIsNone(row["evaluated_tokens"])
            self.assertEqual(row["reads"], 0)
            client.tool.assert_called_once()

    def test_every_pair_is_required_and_regressions_include_timeouts(self):
        rows = [dict(rep=r, project=p, intent=i, arm=a, success=True, failure=None, file_ok=True,
                     symbol_ok=True if i == "implementation" else None, input_bytes=7, wall_ms=2,
                     reads=0, evaluated_tokens=1, output_tokens=1)
                for p in PROJECTS for r, i, a in schedule(3)]
        bad = next(r for r in rows if r["intent"] == "implementation" and r["arm"] == "A4")
        bad.update(success=False, failure="TimeoutError", evaluated_tokens=None)
        result = summarize(rows, 3)
        self.assertEqual(result["regressions"], 1)
        group = result["arms"]["A4"]["by_intent"]["implementation"]
        self.assertEqual(group["passed"], 5)
        self.assertIsNone(group["evaluated"])
        for invalid in [rows[:-1], rows + rows[:1], rows[:-1] + rows[:1]]:
            with self.assertRaisesRegex(ValueError, "matrix"):
                summarize(invalid, 3)
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for cold in (False, True):
                folder = root / str(cold)
                folder.mkdir()
                manifest = dict(cold=cold, projects={k: v[0] for k, v in PROJECTS.items()},
                                repeats=3, binary_sha256=str(cold))
                (folder / "manifest.json").write_text(json.dumps(manifest))
                (folder / "trials.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
            with self.assertRaisesRegex(ValueError, "different builds"):
                compare(root / "False", root / "True")
