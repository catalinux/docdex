"""Wire-level retrieval contract. Set DOCDEX_TEST_BINARY to a local docdexd."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from urllib.parse import urlencode

from daemon import serve


@unittest.skipUnless(os.environ.get("DOCDEX_TEST_BINARY"), "requires a compiled daemon")
class RetrievalContract(unittest.TestCase):
    def test_git_state_and_generation_publication(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            repo.mkdir()
            path = repo / "manual.md"
            path.write_text("beforepublication")

            def git(*args):
                return subprocess.check_output(
                    ["git", "-c", "core.hooksPath=" + str(repo.parent / "no-hooks"),
                     "-c", "user.name=Docdex test", "-c", "user.email=test@example.invalid",
                     "-c", "commit.gpgSign=false", *args], cwd=repo, text=True,
                    env={k: v for k, v in os.environ.items() if not k.startswith("GIT_")}).strip()

            git("init", "--quiet")
            git("add", "manual.md")
            git("commit", "--quiet", "-m", "Temp fixture")
            revision = git("rev-parse", "HEAD")
            with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo, "on") as client:
                first = client.request("/v1/index/status", 10)["generation"]
                self.assertEqual(first["revision"], revision)
                self.assertIs(first["dirty"], False)
                self.assertFalse(first["partial"])
                path.write_text("afterpublication")
                client.tool("docdex_index", {"paths": ["manual.md"]}, 30)
                second = client.tool("docdex_stats", {}, 10)["generation"]
                self.assertNotEqual(first["id"], second["id"])
                self.assertEqual(first["worktree"], second["worktree"])
                self.assertEqual(second["revision"], revision)
                self.assertIs(second["dirty"], True)
                self.assertFalse(second["partial"])
                self.assertEqual(second, client.request("/v1/index/status", 10)["generation"])
                result = client.tool("docdex_search", {"query": "afterpublication"}, 10)
                self.assertEqual(result["hits"][0]["path"], "manual.md")

    def test_mcp_reader_during_pending_publication(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            repo.mkdir()
            (repo / "manual.md").write_text("snapshotneedle")
            with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo, "on") as client:
                stats = client.tool("docdex_stats", {}, 10)
                state = Path(stats["state_dir"]).resolve()
                self.assertTrue(state.is_relative_to(repo.parent))
                pending = state / "index.pending"
                pending.touch(exist_ok=False)
                try:
                    result = client.tool("docdex_search", {"query": "snapshotneedle"}, 10)
                    self.assertTrue(result["meta"]["query"]["generation"]["partial"])
                    self.assertEqual(result["hits"][0]["path"], "manual.md")
                    self.assertTrue(pending.exists())
                finally:
                    pending.unlink(missing_ok=True)
                self.assertEqual(stats["generation"], client.tool("docdex_stats", {}, 10)["generation"])

    def test_http_and_mcp_share_selection_metadata(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            (repo / "artifacts").mkdir(parents=True)
            (repo / "manual.md").write_text("uniquelexical text")
            (repo / "package.json").write_text(json.dumps({"name": "local-pkg"}))
            (repo / "tsconfig.json").write_text(json.dumps({
                "compilerOptions": {"paths": {"@code/*": ["./*"]}}
            }))
            (repo / "worker.py").write_text("def example_worker():\n    return 1\n")
            (repo / "artifacts/report.json").write_text('{"status":"ok"}')
            library = repo / "library.md"
            library.write_text("uniquelibrary")
            sources = repo.parent / "sources.json"
            sources.write_text(json.dumps({"sources": [
                {"library": "sample", "source": "local_file", "path": str(library)}
            ]}))
            with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo, "on",
                       library_sources=sources) as client:
                for cap in (client.request("/v1/capabilities", 10), client.tool("docdex_capabilities", {}, 10)):
                    self.assertTrue(cap["retrieval"]["selection_reasons"])
                generation = client.tool("docdex_stats", {}, 10)["generation"]
                self.assertFalse(generation["partial"])
                self.assertIsNone(generation["revision"])

                def pair(query, include_libs=False):
                    body = dict(queries=[query], limit=10, include_libs=include_libs)
                    http = client.request("/v1/search/batch", 10, json.dumps(body).encode())
                    mcp = client.tool("docdex_batch_search", body, 10)
                    responses = [result["results"][0]["response"] for result in (http, mcp)]
                    for response in responses:
                        self.assertEqual(response["meta"]["query"]["generation"]["id"], generation["id"])
                    return [response["hits"] for response in responses]

                for query, path, reason in [
                    ("uniquelexical", "manual.md", "lexical"),
                    ("example_worker", "worker.py", "symbol"),
                    ("function", "worker.py", "ast"),
                    ("at example_worker (worker.py:1:2)", "worker.py", "trace"),
                    ("local-pkg/worker.py", "worker.py", "alias"),
                    ("artifacts/report.json", "artifacts/report.json", "exact_path"),
                ]:
                    for hits in pair(query):
                        hit = next(h for h in hits if h["path"] == path)
                        self.assertEqual(hit["retrieval_explanation"]["reason"], reason)
                        self.assertEqual(hit["provenance"]["rank"], hits.index(hit) + 1)
                        self.assertGreater(hit["provenance"]["initial_rank"], 0)
                # Neither the function body nor the summary contains the alias.
                alias = "@code/worker.py"
                for hits in pair(alias) + [
                    client.request("/search?" + urlencode({"q": alias}), 10)["hits"],
                    client.tool("docdex_search", {"query": alias}, 10)["hits"]
                ]:
                    self.assertEqual(hits[0]["path"], "worker.py")
                    self.assertEqual(hits[0]["retrieval_explanation"]["reason"], "alias")
                for hits in pair("uniquelibrary", include_libs=True):
                    library_hit = next(hit for hit in hits if hit["doc_id"].startswith("libs:"))
                    self.assertEqual(library_hit["retrieval_explanation"]["reason"], "library")
                    self.assertEqual(library_hit["provenance"]["rank"], hits.index(library_hit) + 1)
                query = "artifacts/report.json"
                for response in (client.request("/search?" + urlencode({"q": query}), 10),
                                 client.tool("docdex_search", {"query": query}, 10)):
                    self.assertEqual(response["hits"][0]["retrieval_explanation"]["reason"], "exact_path")
                pruned = client.request("/search?q=uniquelexical&max_tokens=1", 10)
                self.assertEqual(pruned["meta"]["query"]["omissions"]["token_budget"], 1)
                candidate = pair("uniquelexical")[0][0]
                candidate.pop("provenance")
                candidate.pop("retrieval_explanation")
                body = dict(query="uniquelexical", candidates=[candidate])
                for response in (client.request("/v1/search/rerank", 10, json.dumps(body).encode()),
                                 client.tool("docdex_rerank", body, 10)):
                    self.assertEqual(response["hits"][0]["retrieval_explanation"]["reason"], "rerank")
                    self.assertEqual(response["hits"][0]["provenance"]["rank"], 1)
