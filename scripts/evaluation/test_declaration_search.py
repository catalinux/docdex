import unittest

from declaration_search import declaration_first_hits
from structural_navigation import verify_definition


def hit(path, line, snippet):
    return {"path": path, "kind": "code", "content_verification": {"status": "verified"},
            "line_start": line, "line_end": line + snippet.count("\n"), "snippet": snippet}


def symbols(path, name, first, last):
    return {"file": path, "symbols": [{"name": name, "kind": "function",
                                     "range": {"start_line": first, "end_line": last}}]}


class DeclarationSearchTests(unittest.TestCase):
    def test_declaration_moves_above_an_actual_call(self):
        caller, owner = "src/api.rs", "src/store.rs"
        files = {
            caller: "fn run() {\n    store::select_rows(limit);\n}",
            owner: "pub fn select_rows(limit: usize) {\n    let rows = query_ordered_rows(limit);\n    select_rows_before_limit(rows, limit);\n}",
        }
        packets = {
            caller: symbols(caller, "run", 1, 3),
            owner: symbols(owner, "select_rows", 1, 4),
        }
        hits = [hit(caller, 2, "    store::select_rows(limit);"), hit(owner, 1, files[owner])]
        result, stats = declaration_first_hits(
            hits, "select rows limit", read_file=files.__getitem__, lookup=packets.__getitem__,
            import_targets=lambda _: (),
        )
        self.assertEqual([row["path"] for row in result["hits"]], [owner, caller])
        self.assertEqual(stats["promoted"], 1)

    def test_partial_help_section_does_not_replace_the_original_evidence(self):
        source = """class Command:
    def format_epilog(self, formatter):
        \"\"\"Writes the epilog into the formatter.\"\"\"
        epilog = self.epilog
        formatter.write_paragraph()
        formatter.write(epilog)

    def make_context(self):
        return Context()
"""
        path = "src/click/core.py"
        snippet = "\n".join(source.splitlines()[1:8])
        hits = [hit("docs/help.md", 1, "Help sections"), hit(path, 2, snippet)]
        result, stats = declaration_first_hits(
            hits, "write usage help text options epilog formatter", read_file=lambda _: source,
            lookup=lambda _: symbols(path, "format_epilog", 2, 6), import_targets=lambda _: (),
        )
        self.assertEqual([row["path"] for row in result["hits"]], ["docs/help.md", path])
        self.assertEqual(result["hits"][1]["snippet"], snippet)
        self.assertEqual(stats["declarations"], 0)

    def test_promoted_body_keeps_evidence_that_would_be_lost_by_reanchoring(self):
        path = "src/click/core.py"
        source = "\n".join([
            "class Command:",
            "    def format_help(self, formatter):",
            '        """' + 'Long documentation. ' * 35 + '"""',
            "        self.format_usage(formatter)",
            "        self.format_help_text(formatter)",
            "        self.format_options(formatter)",
            "        self.format_epilog(formatter)",
        ])
        snippet = "\n".join(source.splitlines()[3:])
        hits = [hit("docs/help.md", 1, "Help sections"), hit(path, 4, snippet)]
        result, stats = declaration_first_hits(
            hits, "write usage help text options epilog formatter", read_file=lambda _: source,
            lookup=lambda _: symbols(path, "format_help", 2, 7), import_targets=lambda _: (),
        )
        self.assertEqual(result["hits"][0]["path"], path)
        self.assertEqual(result["hits"][0]["line_start"], 4)
        self.assertEqual(result["hits"][0]["snippet"], snippet)
        self.assertEqual(stats["promoted"], 1)

    def test_grouped_rust_reexport_replaces_facade_with_verified_destination(self):
        origin, target = "src/conversations/mod.rs", "src/conversations/render.rs"
        files = {origin: "pub use render::{assemble_bundle, render_bundle};",
                 target: "pub fn render_bundle() {\n    output();\n}"}
        packets = {origin: {"file": origin, "symbols": []}, target: symbols(target, "render_bundle", 1, 3)}
        hits = [hit(origin, 1, files[origin]), hit(target, 1, files[target])]
        result, stats = declaration_first_hits(
            hits, "render bundle", read_file=files.__getitem__, lookup=packets.__getitem__,
            import_targets=lambda _: {target},
        )
        self.assertEqual([row["path"] for row in result["hits"]], [target])
        self.assertEqual(result["hits"][0]["line_start"], 1)
        self.assertEqual(stats["reexports"], 1)

    def test_module_edge_does_not_turn_comments_or_strings_into_exports(self):
        origin, target = "src/lib.rs", "src/render.rs"
        files = {target: "pub fn render_bundle() {}"}
        packets = {origin: {"file": origin, "symbols": []}, target: symbols(target, "render_bundle", 1, 1)}
        args = dict(read_file=files.__getitem__, lookup=packets.__getitem__, import_targets=lambda _: {target})
        for opening, closing in [("/* /* nested */", "*/"), ('const EXAMPLE: &str = r#"', '"#;'),
                                 ('const EXAMPLE: &str = "', '";')]:
            with self.subTest(opening=opening):
                source = f"mod render;\n{opening}\npub use render::render_bundle;\npub use render::{{render_bundle}};\n{closing}"
                files[origin] = source
                result, stats = declaration_first_hits([hit(origin, 1, source)], "render bundle", **args)
                self.assertEqual(result["hits"][0]["path"], origin)
                self.assertEqual(stats["reexports"], 0)
                self.assertIsNone(verify_definition(origin, "render_bundle", (3, 3), "render bundle", **args).definition)
                files[origin] += "\npub use render::render_bundle;"
                verified = verify_definition(origin, "render_bundle", (6, 6), "render bundle", **args)
                self.assertEqual(verified.definition.path, target)

    def test_missing_import_edge_leaves_original_hit(self):
        origin = "src/click/__init__.py"
        source = "from .utils import format_filename as format_filename"
        hits = [hit(origin, 1, source)]
        result, stats = declaration_first_hits(
            hits, "format filename", read_file=lambda _: source,
            lookup=lambda path: {"file": path, "symbols": []}, import_targets=lambda _: set(),
        )
        self.assertEqual(result["hits"][0]["path"], origin)
        self.assertEqual(stats["reexports"], 0)


if __name__ == "__main__":
    unittest.main()
