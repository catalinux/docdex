"""MCP coverage contract. Set DOCDEX_TEST_BINARY to a local docdexd."""
import os
from pathlib import Path
import tempfile
import unittest

from daemon import serve


@unittest.skipUnless(os.environ.get("DOCDEX_TEST_BINARY"), "requires DOCDEX_TEST_BINARY")
class IndexStatsContract(unittest.TestCase):
    def test_lfs_pointer_has_explicit_skipped_outcomes_and_needs_no_rebuild(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            repo.mkdir()
            (repo / "pointer.md").write_text(
                "version https://git-lfs.github.com/spec/v1\noid sha256:" + "ab" * 32 + "\nsize 1250\n",
                encoding="utf-8")
            with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo) as client:
                for _ in range(2):
                    stats = client.tool("docdex_stats", {"check_worktree": True}, 30)
                    self.assertEqual(stats["structural_status"], "available")
                    self.assertFalse(stats["generation"]["partial"])
                    self.assertEqual(stats["freshness"]["source_matching_files"], 1)
                    self.assertEqual(stats["freshness"]["requires_reindex_files"], 0)
                    for lane in ("ast", "symbols"):
                        self.assertEqual(stats["by_extension"][".md"][lane]["skipped_reasons"], {"lfs_pointer": 1})
                        self.assertEqual(stats["by_extension"][".md"][lane]["missing"], 0)
                    client.tool("docdex_index", {"paths": ["pointer.md"]}, 30)

    def test_extensions_outcomes_and_partial_publication(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            repo.mkdir()
            for name, source in {
                "theme.css": ".button { color: red; }",
                "theme.scss": "$color: red; .button { color: $color; }",
                "empty.ts": "",
                "missing.tsx": "export class Missing { constructor() {}",
                "README.md": "# Heading\n",
                "notes.txt": "plain text",
                "rows.csv": "name,value\na,1\nb,2\n",
                "broken.vue": '<script lang="coffee">value = 1</script>',
            }.items():
                (repo / name).write_text(source, encoding="utf-8")
            with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo) as client:
                stats = client.tool("docdex_stats", {}, 30)
                self.assertEqual(stats["num_docs"], 8)
                self.assertEqual(stats["structural_status"], "available")
                for key in ("state_dir", "index_size_bytes", "symbols_size_bytes",
                            "memory_size_bytes", "repo_state_size_bytes", "segments",
                            "avg_bytes_per_doc", "generated_at_epoch_ms",
                            "last_updated_epoch_ms", "repo_root", "project_root", "generation"):
                    self.assertIn(key, stats)
                groups = stats["by_extension"]
                self.assertEqual(sum(g["indexed_files"] for g in groups.values()), 8)
                for group in groups.values():
                    for lane in (group["ast"], group["symbols"]):
                        self.assertEqual(sum(lane[s] for s in ("ok", "failed", "skipped", "missing")),
                                         group["indexed_files"])
                for extension in (".css", ".scss"):
                    self.assertEqual(groups[extension]["ast"]["with_data"], 1)
                    self.assertEqual(groups[extension]["symbols"]["with_data"], 1)
                self.assertEqual(groups[".ts"]["symbols"]["ok"], 1)
                self.assertEqual(groups[".ts"]["symbols"]["with_data"], 0)
                self.assertEqual(groups[".md"]["ast"]["skipped"], 1)
                self.assertEqual(groups[".csv"]["indexed_files"], 1)
                self.assertEqual(groups[".txt"]["files_with_skipped_extraction"], 1)
                self.assertEqual(groups[".vue"]["files_with_errors"], 1)
                self.assertEqual(groups[".tsx"]["ast_error_files"], 0)
                self.assertEqual(groups[".tsx"]["ast_missing_files"], 1)
                self.assertEqual(groups[".tsx"]["files_with_errors"], 1)
                self.assertEqual(groups[".txt"]["ast"]["skipped_reasons"], {"unsupported_language": 1})
                self.assertEqual(stats["freshness"]["verification"], "not_checked")
                self.assertEqual(stats["freshness"]["source_unknown_files"], 8)
                self.assertEqual(stats["last_indexing"]["status"], "completed")
                self.assertEqual(stats["last_indexing"]["processed_files"], 8)
                self.assertGreaterEqual(stats["last_indexing"]["duration_ms"], 0)
                self.assertIsNone(stats["last_indexing"]["error"])
                details = client.tool("docdex_stats", {"diagnostics_limit": 1, "diagnostics_offset": 1,
                                                       "check_worktree": True}, 30)
                self.assertEqual(details["diagnostics"]["total_files"], 2)
                self.assertEqual(len(details["diagnostics"]["files"]), 1)
                diagnostic = details["diagnostics"]["files"][0]
                self.assertEqual(diagnostic["path"], "missing.tsx")
                self.assertEqual(diagnostic["source_status"], "matching")
                self.assertEqual(diagnostic["ast_diagnostics"][0]["expected_token"], "}")
                self.assertEqual(details["freshness"]["source_matching_files"], 8)
                self.assertEqual(details["freshness"]["current_ast_files"], 4)
                self.assertEqual(details["freshness"]["current_symbol_files"], 5)
                self.assertEqual(details["freshness"]["requires_reindex_files"], 0)
                self.assertEqual(client.tool("docdex_stats", {"diagnostics_limit": 1000}, 30)
                                 ["diagnostics"]["limit"], 100)
                with self.assertRaises(RuntimeError):
                    client.tool("docdex_stats", {"diagnostics_limit": -1}, 30)
                ast = client.tool("docdex_ast", {"path": "missing.tsx", "max_nodes": 1000}, 30)
                missing = [node for node in ast["nodes"] if node["kind"] == "MISSING"]
                self.assertEqual(len(missing), 1)
                self.assertEqual(missing[0]["name"], "}")
                self.assertEqual(missing[0]["range"]["start_line"], missing[0]["range"]["end_line"])
                self.assertEqual(missing[0]["range"]["start_col"], missing[0]["range"]["end_col"])
                pending = Path(stats["state_dir"]) / "index.pending"
                pending.touch(exist_ok=False)
                try:
                    partial = client.tool("docdex_stats", {}, 30)
                    self.assertTrue(partial["generation"]["partial"])
                    self.assertEqual(partial["structural_status"], "partial")
                    self.assertEqual(partial["num_docs"], 8)
                    self.assertEqual(partial["by_extension"][".css"]["ast"]["missing"], 1)
                    self.assertEqual(partial["by_extension"][".css"]["ast"]["with_data"], 0)
                    self.assertEqual(partial["by_extension"][".tsx"]["ast_missing_files"], 0)
                    self.assertEqual(partial["by_extension"][".tsx"]["files_with_errors"], 0)
                    self.assertFalse(partial["diagnostics"]["available"])
                    self.assertIsNone(partial["diagnostics"]["total_files"])
                    self.assertEqual(partial["diagnostics"]["files"], [])
                    self.assertEqual(partial["freshness"]["current_ast_files"], 0)
                finally:
                    pending.unlink()
                self.assertEqual(stats["generation"],
                                 client.tool("docdex_stats", {}, 30)["generation"])


if __name__ == "__main__":
    unittest.main()
