import unittest

from file_evidence_search import concepts, declaration_first_hits, has_omitted_window


def hit(path, line, snippet):
    return {"path": path, "kind": "code", "content_verification": {"status": "verified"},
            "line_start": line, "line_end": line + snippet.count("\n"), "snippet": snippet}


def symbol_index(path, name, first, last):
    return {"file": path, "symbols": [{"name": name, "kind": "function",
                                     "range": {"start_line": first, "end_line": last}}]}


class FileEvidenceSearchTests(unittest.TestCase):
    def test_lexical_cache_is_keyed_by_contents(self):
        omitted = frozenset({"order", "limit"})
        first = "order_rows();\nlimit_rows();"
        edited = "order_rows();\nread_rows();"
        self.assertTrue(has_omitted_window(first, omitted))
        self.assertFalse(has_omitted_window(edited, omitted))
        self.assertTrue(has_omitted_window(first, omitted))
        self.assertEqual(concepts(edited) & omitted, {"order"})

    def test_orders_storage_implementation_above_similarly_named_parser(self):
        lexer, store = "src/parser.rs", "src/store.rs"
        files = {
            lexer: """fn selector_name(tokens: Tokens) {
    let name = parse_name(tokens);
    tag_selector(name);
}""",
            store: """use storage::Connection;

fn select_names(limit: usize) {
    let rows = conn.query("SELECT name FROM selectors
        ORDER BY file_path LIMIT ?", limit);
    load_names(rows);
}""",
        }
        packets = {
            lexer: symbol_index(lexer, "selector_name", 1, 4),
            store: symbol_index(store, "select_names", 3, 7),
        }
        hits = [hit(lexer, 1, files[lexer]), hit(store, 1, "use storage::Connection;")]
        evidence = {"read_file": files.__getitem__, "lookup": packets.__getitem__, "import_targets": lambda _: ()}
        compact, _ = declaration_first_hits(hits, "selector names", **evidence)
        self.assertEqual(compact["hits"][0]["path"], lexer)
        result, stats = declaration_first_hits(hits, "selector names",
                                              task="Query stored selector names in file path order under a row limit.",
                                              **evidence)
        self.assertEqual([row["path"] for row in result["hits"]], [store, lexer])
        self.assertIn("ORDER BY file_path", result["hits"][0]["snippet"])
        self.assertEqual(result["hits"][0]["line_start"], 3)
        self.assertEqual(result["hits"][1]["snippet"], files[lexer])
        self.assertEqual(stats["promoted"], 1)

    def test_keeps_the_first_file_and_its_original_snippet(self):
        path = "src/core.py"
        source = """def format_help(formatter):
    formatter.write_usage()
    formatter.write_options()
    formatter.write_epilog()
"""
        initial = "    formatter.write_usage()"
        result, stats = declaration_first_hits([hit(path, 2, initial)], "formatter usage options epilog",
                                              read_file=lambda _: source,
                                              lookup=lambda _: self.fail("the first hit has no challenger to verify"),
                                              import_targets=lambda _: ())
        self.assertEqual(result["hits"][0]["snippet"], initial)
        self.assertEqual(stats["promoted"], 0)

    def test_keeps_lexical_order_when_two_files_cover_the_same_terms(self):
        files = {path: "fn rows() {\n    let rows = query_sorted_rows();\n    limit_rows(rows);\n}"
                 for path in ("src/first.rs", "src/second.rs")}
        hits = [hit(path, 1, source) for path, source in files.items()]
        result, stats = declaration_first_hits(hits, "query rows limit", read_file=files.__getitem__,
                                              lookup=lambda path: symbol_index(path, "rows", 1, 4),
                                              import_targets=lambda _: ())
        self.assertEqual([row["path"] for row in result["hits"]], list(files))
        self.assertEqual(stats["promoted"], 0)

    def test_query_rephrasing_keeps_symbol_admission_for_the_same_task(self):
        implementation = """fn open_stream() {
    read_deferred_stream();
    write_atomically();
    preserve_stdout_context_manager();
}"""
        first, second, noise = "src/first.rs", "src/second.rs", "src/noise.rs"
        files = {first: implementation, second: implementation,
                 noise: "fn enqueue() {\n    queue_deferred_stream();\n    save_context();\n}"}
        hits = [hit(path, 1, source) for path, source in files.items()]
        task = "Find the helper that reads deferred streams, writes atomically, and preserves stdout in a context manager."

        for query in ("deferred stream stdout context manager", "public helper deferred stream stdout context manager"):
            with self.subTest(query=query):
                looked_up = []

                def lookup(path):
                    looked_up.append(path)
                    return {"file": path, "symbols": []}

                declaration_first_hits(hits, query, task=task, read_file=files.__getitem__,
                                       lookup=lookup, import_targets=lambda _: ())
                self.assertEqual(looked_up, [first, second])

    def test_distant_omitted_terms_do_not_trigger_symbol_lookups(self):
        first, second = "src/parser.rs", "src/store.rs"
        files = {
            first: "fn select_names() {\n    collect_names();\n    select_names();\n}",
            second: "\n".join(["fn select_names() {", "    order_rows();", *["    names();"] * 25,
                                "    limit_rows();", "    select_names();", "}"]),
        }
        hits = [hit(first, 1, files[first]), hit(second, 1, files[second].splitlines()[0])]
        result, stats = declaration_first_hits(hits, "select names", task="Select names in order with a limit",
                                              read_file=files.__getitem__,
                                              lookup=lambda _: self.fail("no compact window can show both terms"),
                                              import_targets=lambda _: ())
        self.assertEqual([row["path"] for row in result["hits"]], [first, second])
        self.assertEqual(stats["promoted"], 0)


if __name__ == "__main__":
    unittest.main()
