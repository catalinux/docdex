"""MCP coverage contract. Set DOCDEX_TEST_BINARY to a local docdexd."""
import os
from pathlib import Path
import tempfile
import unittest

from daemon import serve


@unittest.skipUnless(os.environ.get("DOCDEX_TEST_BINARY"), "requires DOCDEX_TEST_BINARY")
class IndexStatsContract(unittest.TestCase):
    def test_extensions_outcomes_and_partial_publication(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            repo.mkdir()
            for name, source in {
                "theme.css": ".button { color: red; }",
                "theme.scss": "$color: red; .button { color: $color; }",
                "empty.ts": "",
                "README.md": "# Heading\n",
                "notes.txt": "plain text",
                "rows.csv": "name,value\na,1\nb,2\n",
                "broken.vue": '<script lang="coffee">value = 1</script>',
            }.items():
                (repo / name).write_text(source, encoding="utf-8")
            with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo) as client:
                stats = client.tool("docdex_stats", {}, 30)
                self.assertEqual(stats["num_docs"], 7)
                self.assertEqual(stats["structural_status"], "available")
                for key in ("state_dir", "index_size_bytes", "symbols_size_bytes",
                            "memory_size_bytes", "repo_state_size_bytes", "segments",
                            "avg_bytes_per_doc", "generated_at_epoch_ms",
                            "last_updated_epoch_ms", "repo_root", "project_root", "generation"):
                    self.assertIn(key, stats)
                groups = stats["by_extension"]
                self.assertEqual(sum(g["indexed_files"] for g in groups.values()), 7)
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
                pending = Path(stats["state_dir"]) / "index.pending"
                pending.touch(exist_ok=False)
                try:
                    partial = client.tool("docdex_stats", {}, 30)
                    self.assertTrue(partial["generation"]["partial"])
                    self.assertEqual(partial["structural_status"], "partial")
                    self.assertEqual(partial["num_docs"], 7)
                    self.assertEqual(partial["by_extension"][".css"]["ast"]["missing"], 1)
                    self.assertEqual(partial["by_extension"][".css"]["ast"]["with_data"], 0)
                finally:
                    pending.unlink()
                self.assertEqual(stats["generation"],
                                 client.tool("docdex_stats", {}, 30)["generation"])


if __name__ == "__main__":
    unittest.main()
