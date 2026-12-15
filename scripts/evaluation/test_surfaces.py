"""Wire-level retrieval contract. Set DOCDEX_TEST_BINARY to a local docdexd."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from urllib.error import HTTPError
from urllib.parse import urlencode

from daemon import serve


PDF_BACKEND = importlib.util.find_spec("pymupdf") is not None
TESSERACT = shutil.which("tesseract")


def write_pdf_fixture(repo):
    import pymupdf

    repo.mkdir()
    pdf = repo / "Register 1895.pdf"
    with pymupdf.open() as document, pymupdf.open() as raster_source:
        document.new_page().insert_text((64, 100), "REGISTER FIRST PAGE")
        scan = document.new_page()
        image_page = raster_source.new_page()
        image_page.insert_text((64, 100), "ARCHIVE SCAN 1842", fontsize=30)
        image = image_page.get_pixmap(matrix=pymupdf.Matrix(2, 2), alpha=False)
        scan.insert_image(scan.rect, pixmap=image)
        document.new_page().insert_text((64, 100), "REGISTER THIRD PAGE")
        document.save(pdf)
    return pdf


@unittest.skipUnless(os.environ.get("DOCDEX_TEST_BINARY"), "requires a compiled daemon")
class RetrievalContract(unittest.TestCase):
    @unittest.skipUnless(PDF_BACKEND, "requires PyMuPDF in the test Python installation")
    def test_pdf_native_text_and_page_provenance_match_http_and_mcp(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            pdf = write_pdf_fixture(repo)
            (repo / ".docdexignore").write_text("excluded.pdf\n", encoding="utf-8")
            shutil.copyfile(pdf, repo / "excluded.pdf")
            (repo / "pointer.pdf").write_text(
                "version https://git-lfs.github.com/spec/v1\n"
                f"oid sha256:{'ab' * 32}\nsize 1250\n",
                encoding="utf-8",
            )
            # Native pages must still work when OCR is requested with no usable engine.
            with serve(
                Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo,
                pdf_python=sys.executable, tesseract=Path(root) / "missing-tesseract",
            ) as client:
                body = {"path": pdf.name, "pages": [3, 1, 2]}
                http = client.request("/v1/documents/pdf-text", 30, json.dumps(body).encode())
                mcp = client.tool("docdex_pdf_text", body, 30)
                self.assertEqual(http, mcp)
                self.assertEqual(http["path"], pdf.name)
                self.assertEqual(http["source_sha256"], hashlib.sha256(pdf.read_bytes()).hexdigest())
                self.assertEqual(http["page_count"], 3)
                self.assertEqual([page["page"] for page in http["pages"]], [3, 1, 2])
                self.assertEqual([page["text"] for page in http["pages"]], [
                    "REGISTER THIRD PAGE", "REGISTER FIRST PAGE", "",
                ])
                for page in http["pages"][:2]:
                    self.assertEqual(page["status"], "extracted")
                    self.assertEqual(page["method"], "native_text")
                    self.assertEqual(page["stage"], "extracted_text")
                self.assertEqual(http["pages"][2]["status"], "no_text")
                self.assertNotIn("stage", http["pages"][2])

                implicit_first = client.tool("docdex_pdf_text", {"path": pdf.name, "ocr": True}, 30)
                self.assertEqual(implicit_first["pages"], [http["pages"][1]])
                for invalid in (
                    {"path": pdf.name, "pages": [0]},
                    {"path": pdf.name, "pages": [1, 1]},
                    {"path": pdf.name, "pages": [4]},
                    {"path": "../" + pdf.name},
                    {"path": "excluded.pdf"},
                    {"path": "pointer.pdf"},
                ):
                    with self.subTest(invalid=invalid):
                        with self.assertRaises(HTTPError) as error:
                            client.request("/v1/documents/pdf-text", 30, json.dumps(invalid).encode())
                        self.assertEqual(error.exception.code, 400)

    @unittest.skipUnless(PDF_BACKEND and TESSERACT, "requires PyMuPDF and local Tesseract")
    def test_pdf_ocr_is_opt_in_and_keeps_scan_page_provenance(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            pdf = write_pdf_fixture(repo)
            with serve(
                Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo,
                pdf_python=sys.executable, tesseract=TESSERACT,
            ) as client:
                request = {"path": pdf.name, "pages": [2, 3], "ocr": True, "language": "eng"}
                extracted = client.tool("docdex_pdf_text", request, 60)
                scan, native = extracted["pages"]
                self.assertEqual(extracted["path"], pdf.name)
                self.assertEqual(extracted["source_sha256"], hashlib.sha256(pdf.read_bytes()).hexdigest())
                self.assertEqual(scan["page"], 2)
                self.assertEqual(scan["method"], "ocr")
                self.assertEqual(scan["stage"], "extracted_text")
                self.assertEqual(scan["status"], "extracted")
                self.assertIn("ARCHIVE SCAN 1842", " ".join(scan["text"].split()))
                self.assertEqual(native["page"], 3)
                self.assertEqual(native["method"], "native_text")
                self.assertEqual(native["text"], "REGISTER THIRD PAGE")

    def test_archive_metadata_links_years_pages_and_local_lfs_assets(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            for directory in (".docdex", "1895", "1912"):
                (repo / directory).mkdir(parents=True, exist_ok=True)
            reference = "VL-FD-00021-149-018"
            oid = "ab" * 32
            pointer = (
                "version https://git-lfs.github.com/spec/v1\n"
                f"oid sha256:{oid}\nsize 1250\n"
            )
            (repo / "catalog.tsv").write_text(
                "cota\tan\tpagina\tnote\n"
                f"{reference}\t1895\t7\tcatalogneedle {'detail ' * 100}\n"
                f"{reference}\t1912\t2\tcatalogneedle second\n",
                encoding="utf-8",
            )
            (repo / "1895" / "scan.pdf").write_text(pointer, encoding="utf-8")
            (repo / "1895" / "transcript.txt").write_text(pointer, encoding="utf-8")
            legacy_pointer = pointer.replace("git-lfs.github.com", "hawser.github.com")
            (repo / "1895" / "legacy.txt").write_text(legacy_pointer, encoding="utf-8")
            invalid_pointer = legacy_pointer.replace(
                "\noid ", "\next-0-example corruptlfsmarker\noid "
            )
            (repo / "1895" / "invalid.txt").write_text(invalid_pointer, encoding="utf-8")
            (repo / "1895" / "record.yaml").write_text("value: archiveyamlneedle\n", encoding="utf-8")
            (repo / "1895" / "record_IDX.txt").write_text("archiveidxneedle\n", encoding="utf-8")
            (repo / "1895" / "research.md").write_text("research evidence\n", encoding="utf-8")
            (repo / "1895" / "private.pdf").write_bytes(b"private original")
            (repo / "1912" / "scan.pdf").write_bytes(b"%PDF-1.7\nsynthetic original")
            (repo / ".docdexignore").write_text("1895/private.pdf\n", encoding="utf-8")
            manifest = repo / ".docdex" / "documents.toml"
            configuration = f'''
version = 1

[[tables]]
path = "catalog.tsv"
reference_column = "cota"
year_column = "an"
role = "catalog"
stage = "raw_index"
page = {{ column = "pagina", target_role = "scan" }}

[[documents]]
reference = "{reference}"
year = 1895
assets = [
  {{ path = "1895/record_IDX.txt", role = "index_text", stage = "raw_index", pages = [{{ path = "1895/scan.pdf", number = 7, label = "7r" }}] }},
  {{ path = "1895/scan.pdf", role = "scan" }},
  {{ path = "1895/transcript.txt", role = "transcription", stage = "extracted_text" }},
  {{ path = "1895/legacy.txt", role = "legacy_transcription" }},
  {{ path = "1895/invalid.txt", role = "invalid_transcription" }},
  {{ path = "1895/record.yaml", role = "metadata", pages = [{{ path = "1895/scan.pdf", number = 7 }}] }},
  {{ path = "1895/page-007.jpg", role = "page_image" }},
  {{ path = "1895/research.md", role = "research_note", stage = "evaluated_evidence" }},
  {{ path = "1895/private.pdf", role = "scan_private" }},
]

[[documents]]
reference = "{reference}"
year = 1912
assets = [{{ path = "1912/scan.pdf", role = "scan" }}]
'''
            manifest.write_text(configuration, encoding="utf-8")

            def attachment(hit):
                result, = hit["provenance"]["document_links"]["matches"]
                return result

            with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo, "on") as client:
                body = dict(queries=["catalogneedle"], limit=10)
                for hits in (
                    client.request("/search?q=catalogneedle", 10)["hits"],
                    client.tool("docdex_search", {"query": "catalogneedle", "compact": True}, 10)["hits"],
                    client.request("/v1/search/batch", 10, json.dumps(body).encode())["results"][0]["response"]["hits"],
                    client.tool("docdex_batch_search", body, 10)["results"][0]["response"]["hits"],
                ):
                    self.assertEqual(len(hits), 2)
                    by_year = {attachment(hit)["year"]: attachment(hit) for hit in hits}
                    self.assertEqual(set(by_year), {1895, 1912})
                    for year, number in [(1895, 7), (1912, 2)]:
                        matched = by_year[year]
                        self.assertEqual(matched["reference"], reference)
                        self.assertEqual(matched["source_role"], "catalog")
                        self.assertEqual(matched["source_stage"], "raw_index")
                        self.assertEqual(matched["source_pages"], [{"path": f"{year}/scan.pdf", "number": number}])
                        self.assertTrue(all(asset["path"].startswith(f"{year}/") for asset in matched["assets"]))
                    assets = {asset["path"]: asset for asset in by_year[1895]["assets"]}
                    self.assertNotIn("1895/private.pdf", assets)
                    self.assertEqual(assets["1895/scan.pdf"]["availability"],
                                     {"status": "lfs_pointer", "oid": f"sha256:{oid}", "size_bytes": 1250})
                    self.assertEqual(assets["1895/legacy.txt"]["availability"],
                                     assets["1895/scan.pdf"]["availability"])
                    self.assertEqual(assets["1895/invalid.txt"]["availability"],
                                     {"status": "invalid_lfs_pointer"})
                    self.assertEqual(assets["1895/page-007.jpg"]["availability"], {"status": "missing"})
                    self.assertEqual(assets["1895/research.md"]["stage"], "evaluated_evidence")
                    self.assertEqual(by_year[1912]["assets"][0]["availability"], {"status": "available"})
                    first, = (hit for hit in hits if attachment(hit)["year"] == 1895)
                    self.assertTrue(first["snippet_truncated"])

                route = "/search?q=archiveidxneedle"
                summary = attachment(client.request(route, 10)["hits"][0])
                self.assertEqual(summary["source_role"], "index_text")
                self.assertEqual(summary["source_pages"], [{"path": "1895/scan.pdf", "number": 7, "label": "7r"}])
                safe = client.request(route + "&snippets=false", 10)["hits"][0]
                self.assertNotIn("document_links", safe["provenance"])
                for hits in (
                    client.request("/search?q=sha256", 10)["hits"],
                    client.tool("docdex_search", {"query": "sha256"}, 10)["hits"],
                ):
                    self.assertEqual([hit["rel_path"] for hit in hits], ["1895/invalid.txt"])

                relative_path = "1895/record.yaml"
                route_by_path = "/search?" + urlencode({"q": relative_path})
                path_hit, = client.request(route_by_path, 10)["hits"]
                word_hit, = client.request("/search?q=archiveyamlneedle", 10)["hits"]
                self.assertEqual(path_hit["retrieval_explanation"]["reason"], "exact_path")
                self.assertEqual(attachment(path_hit)["source_role"], "metadata")
                self.assertEqual(attachment(path_hit), attachment(word_hit))
                path_batch = {"queries": [relative_path], "limit": 10}
                for hits in (
                    client.tool("docdex_search", {"query": relative_path}, 10)["hits"],
                    client.request("/v1/search/batch", 10, json.dumps(path_batch).encode())["results"][0]["response"]["hits"],
                    client.tool("docdex_batch_search", path_batch, 10)["results"][0]["response"]["hits"],
                ):
                    matched, = (hit for hit in hits if hit["rel_path"] == relative_path)
                    self.assertEqual(attachment(path_hit), attachment(matched))
                hidden_path_hit, = client.request(route_by_path + "&snippets=false", 10)["hits"]
                self.assertNotIn("document_links", hidden_path_hit["provenance"])

                (repo / "1895" / "scan.pdf").write_bytes(b"%PDF-1.7\nhydrated local file")
                assets = attachment(client.request(route, 10)["hits"][0])["assets"]
                scan, = (asset for asset in assets if asset["role"] == "scan")
                self.assertEqual(scan["availability"], {"status": "available"})
                (repo / "1895" / "transcript.txt").write_text("hydratedarchivecontent", encoding="utf-8")
                client.tool("docdex_index", {"paths": ["1895/transcript.txt"]}, 30)
                hit, = client.request("/search?q=hydratedarchivecontent", 10)["hits"]
                self.assertEqual(attachment(hit)["source_stage"], "extracted_text")
                (repo / "1895" / "transcript.txt").write_text(pointer, encoding="utf-8")
                client.tool("docdex_index", {"paths": ["1895/transcript.txt"]}, 30)
                self.assertEqual(client.request("/search?q=hydratedarchivecontent", 10)["hits"], [])

                # Invalid document metadata must not break lexical search.
                manifest.write_text(configuration.replace('"1895/scan.pdf"', '"../outside.pdf"'), encoding="utf-8")
                hit, = client.request(route, 10)["hits"]
                self.assertNotIn("document_links", hit["provenance"])

    def test_archive_exact_text_paths_and_damaged_lfs_header_with_default_ranking(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            (repo / ".docdex").mkdir(parents=True)
            (repo / "1895").mkdir()
            sources = (
                ("1895/Scanned register_IDX.txt", "index_text", "archivetextneedle"),
                ("1895/Research note.md", "research_note", "archivemdneedle"),
                ("1895/Research details.markdown", "research_details", "archivemarkdownneedle"),
            )
            for path, _, token in sources:
                (repo / path).write_text(token + "\n", encoding="utf-8")
            (repo / "1895/scan.pdf").write_text(
                "version https://git-lfs.github.com/spec/v1 \n"
                f"oid sha256:{'ab' * 32}\nsize 1250\n",
                encoding="utf-8",
            )
            (repo / "1895/scan-bom.pdf").write_text(
                "version https://git-lfs.github.com/spec/v1\n"
                f"oid sha256:{'ab' * 32}\nsize 1250\n",
                encoding="utf-8-sig",
            )
            (repo / "1895/reference.pdf").write_bytes(b"%PDF-1.7\nsynthetic reference")
            (repo / ".docdex/documents.toml").write_text(
                """version = 1
[[documents]]
reference = "archive-default"
year = 1895
assets = [
  { path = "1895/Scanned register_IDX.txt", role = "index_text" },
  { path = "1895/Research note.md", role = "research_note" },
  { path = "1895/Research details.markdown", role = "research_details" },
  { path = "1895/scan.pdf", role = "scan" },
  { path = "1895/scan-bom.pdf", role = "scan_bom" },
  { path = "1895/reference.pdf", role = "reference" },
]
""",
                encoding="utf-8",
            )
            with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo) as client:
                for path, role, token in sources:
                    with self.subTest(path=path):
                        route = "/search?" + urlencode({"q": path})
                        path_hit, = client.request(route, 10)["hits"]
                        self.assertEqual(path_hit["rel_path"], path)
                        self.assertEqual(path_hit["retrieval_explanation"]["reason"], "exact_path")
                        match, = path_hit["provenance"]["document_links"]["matches"]
                        self.assertEqual(match["source_role"], role)
                        self.assertEqual(match["year"], 1895)
                        assets = {asset["role"]: asset["availability"] for asset in match["assets"]}
                        self.assertEqual(assets["scan"], {"status": "invalid_lfs_pointer"})
                        self.assertEqual(assets["scan_bom"], {"status": "invalid_lfs_pointer"})
                        self.assertEqual(assets["reference"], {"status": "available"})
                        empty = client.request(route + "&limit=0", 10)
                        self.assertEqual(empty["hits"], [])
                        word_hit, = client.request("/search?q=" + token, 10)["hits"]
                        self.assertEqual(
                            path_hit["provenance"]["document_links"],
                            word_hit["provenance"]["document_links"],
                        )
                route = "/search?" + urlencode({"q": sources[0][0], "diff_mode": "range"})
                with self.assertRaises(HTTPError) as error:
                    client.request(route, 10)
                self.assertEqual(error.exception.code, 400)

    def test_table_and_search_keeps_full_row_matches_on_all_surfaces(self):
        terms = ("needlealpha", "needlebravo", "needlecharlie")
        query = " AND ".join(terms)
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            repo.mkdir()
            row = "001\t" + "pad " * 98 + terms[0] + " " * 20 + terms[1] + " " * 500 + terms[2]
            (repo / "catalog.tsv").write_text(
                f"id\tnote\n{row}\n002\t{terms[0]} {terms[1]}\n003\t{terms[2]}\n",
                encoding="utf-8",
            )
            with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo, "on") as client:
                previous_score = None
                for expression in (query, f"({query})^0.5", f"(({query})^0.5)^0.5"):
                    with self.subTest(expression=expression):
                        body = dict(queries=[expression], limit=10)
                        batch = client.request("/v1/search/batch", 10, json.dumps(body).encode())
                        batch_response = batch["results"][0]["response"]
                        expected, = batch_response["hits"]
                        # Exercise the overlap filter, not its high-score shortcut.
                        self.assertLess(batch_response["top_score_normalized"], 0.7)
                        self.assertEqual(sum(term in expected["snippet"] for term in terms), 1)
                        self.assertFalse(any(term in expected["summary"] for term in terms))
                        if previous_score is not None:
                            self.assertLess(expected["score"], previous_score)
                        previous_score = expected["score"]
                        http = client.request("/search?" + urlencode({"q": expression}), 10)
                        mcp = client.tool("docdex_search", {"query": expression}, 10)
                        mcp_batch = client.tool("docdex_batch_search", body, 10)["results"][0]["response"]
                        for surface, hits in (
                            ("http batch", batch_response["hits"]),
                            ("http", http["hits"]),
                            ("mcp", mcp["hits"]),
                            ("mcp batch", mcp_batch["hits"]),
                        ):
                            with self.subTest(surface=surface):
                                hit, = hits
                                self.assertEqual(hit["doc_id"], expected["doc_id"])
                                self.assertEqual(hit["path"], "catalog.tsv")
                                self.assertEqual((hit["line_start"], hit["line_end"]), (2, 2))
                                self.assertEqual(hit["provenance"]["record_number"], 1)

                # Disjunctions still use the existing overlap filter for single search.
                any_term = " OR ".join(terms)
                for expression in (any_term, f"({any_term})^0.5"):
                    with self.subTest(expression=expression):
                        response = client.tool("docdex_search", {"query": expression}, 10)
                        self.assertEqual([hit["provenance"]["record_number"] for hit in response["hits"]], [2])

    def test_long_table_snippets_include_late_matches_and_keep_record_coordinates(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            repo.mkdir()
            (repo / "catalog.tsv").write_text(
                'id\tnote\n001\t"prefixtailneedle following text '
                + "café initial " * 60 + " " * 500 + '\ntailneedle following text"\n',
                encoding="utf-8",
            )
            with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo, "on") as client:
                body = dict(queries=["tailneedle"], limit=5)
                for hits in (
                    client.request("/v1/search/batch", 10, json.dumps(body).encode())["results"][0]["response"]["hits"],
                    client.request("/search?q=tailneedle", 10)["hits"],
                    client.tool("docdex_search", {"query": "tailneedle"}, 10)["hits"],
                    client.tool("docdex_batch_search", body, 10)["results"][0]["response"]["hits"],
                ):
                    hit, = hits
                    self.assertRegex(hit["snippet"], r"\btailneedle\b")
                    self.assertLessEqual(len(hit["snippet"]), 420)
                    self.assertTrue(hit["snippet_truncated"])
                    self.assertEqual(hit["snippet_origin"], "query")
                    self.assertEqual((hit["line_start"], hit["line_end"]), (2, 3))
                    self.assertNotIn("fields", hit["provenance"])
                route = "/snippet/" + hit["doc_id"]
                preview = client.request(route, 10)["snippet"]
                self.assertIn("prefixtailneedle", preview["text"])
                self.assertNotRegex(preview["text"], r"\btailneedle\b")
                focused = client.request(route + "?q=tailneedle", 10)["snippet"]
                self.assertEqual(focused["text"], hit["snippet"])
                self.assertEqual((focused["line_start"], focused["line_end"]), (2, 3))

    def test_table_coordinates_match_open_with_leading_blanks_and_legacy_newlines(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            repo.mkdir()
            (repo / "catalog.csv").write_bytes(b'\r\ridentifier,year\r001,1895\r')
            with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo, "on") as client:
                for term, line, expected in [("identifier", 3, "identifier,year"), ("1895", 4, "001,1895")]:
                    with self.subTest(term=term):
                        hit, = client.tool("docdex_search", {"query": term}, 10)["hits"]
                        self.assertEqual((hit["line_start"], hit["line_end"]), (line, line))
                        opened = client.tool("docdex_open", {
                            "path": hit["path"], "start_line": line, "end_line": line,
                        }, 10)
                        direct = client.request("/v1/open?" + urlencode({
                            "path": hit["path"], "start_line": line, "end_line": line,
                        }), 10)
                        for response in (opened, direct):
                            self.assertEqual(response["content"], expected)
                            self.assertEqual(response["total_lines"], 4)
                            self.assertEqual((response["start_line"], response["end_line"]), (line, line))

    def test_ingest_reports_exclusions_in_a_mixed_batch(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            repo.mkdir()
            (repo / "manual.md").write_text("fixture")
            token = os.urandom(24).hex()
            with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo, admin_token=token) as client:
                repo_id = client.tool("docdex_stats", {}, 10)["generation"]["repository"]
                client.headers["Authorization"] = "Bearer " + token
                data = {"documents": [
                    {"path": "catalog.csv", "content": "id,year\nuploadedneedle,1895\n"},
                    {"path": "scan.pdf", "content": "excludedneedle"},
                ]}
                response = client.request(f"/v1/admin/repos/{repo_id}/documents/ingest", 30,
                                          json.dumps(data).encode())
                self.assertEqual(response["count"], 2)
                included, excluded = response["ingested"]
                self.assertIs(included["indexed"], True)
                self.assertEqual(included["decision"], "include")
                self.assertIs(excluded["indexed"], False)
                self.assertEqual(excluded["decision"], "exclude")
                self.assertEqual(excluded["reason"]["code"], "unsupported_extension")
                self.assertEqual(client.request("/search?q=excludedneedle", 10)["hits"], [])
                hit, = client.request("/search?q=uploadedneedle", 10)["hits"]
                self.assertEqual(hit["provenance"]["fields"]["year"], "1895")

    def test_table_records_preserve_identity_across_search_surfaces(self):
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root).resolve() / "repo"
            repo.mkdir()
            catalog = repo / "catalog.tsv"
            key = "VL-FD-00021-149-018"
            catalog.write_bytes(f"cota\tan\r\n{key}\t1895\r\n{key}\t1912\r\n".encode())
            (repo / "notes.csv").write_bytes(
                '\ufeffkey,note\r\n001,"first, line\r\nnext ""quoted"" line"\r\n002,tailneedle'.encode()
            )
            (repo / ".docdexignore").write_text("private.csv\n")
            (repo / ".gitignore").write_text("ignored.tsv\n")
            (repo / "private.csv").write_text(f"key\n{key}\n")
            (repo / "ignored.tsv").write_text(f"key\n{key}\n")
            with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo, "on") as client:
                def search(q, **params):
                    return client.request("/search?" + urlencode(dict(q=q, **params)), 10)["hits"]

                batch = dict(queries=[key], limit=10)
                for hits in (
                    search(key),
                    client.tool("docdex_search", {"query": key, "compact": True}, 10)["hits"],
                    client.tool("docdex_batch_search", batch, 10)["results"][0]["response"]["hits"],
                    client.request("/v1/search/batch", 10, json.dumps(batch).encode())["results"][0]["response"]["hits"],
                ):
                    self.assertEqual(len(hits), 2)
                    self.assertEqual(len({h["doc_id"] for h in hits}), 2)
                    self.assertEqual({h["provenance"]["record_number"] for h in hits}, {1, 2})
                    for hit in hits:
                        self.assertEqual(hit["path"], "catalog.tsv")
                        p = hit["provenance"]
                        self.assertEqual(p["anchor_kind"], "table_row")
                        self.assertEqual(p["headers"], ["cota", "an"])
                        year = {1: "1895", 2: "1912"}[p["record_number"]]
                        self.assertEqual(p["fields"], {"cota": key, "an": year})
                        self.assertEqual(p["line_start"], p["record_number"] + 1)
                        self.assertEqual(p["line_end"], p["line_start"])
                        self.assertEqual(hit["snippet"], f"{key}\t{year}")
                        self.assertEqual(hit["content_verification"]["status"], "verified")

                self.assertEqual([h["provenance"]["record_number"] for h in search(key + " AND 1895")], [1])
                self.assertEqual(search("1895 AND 1912"), [])
                header, = search("cota")
                self.assertEqual(header["doc_id"], "catalog.tsv")
                self.assertEqual(header["line_start"], 1)
                for hit in search(key, snippets="false"):
                    self.assertNotIn("fields", hit["provenance"])
                    self.assertNotIn("headers", hit["provenance"])
                csv_hit, = search("quoted")
                p = csv_hit["provenance"]
                self.assertEqual(p["fields"], {"key": "001", "note": 'first, line\r\nnext "quoted" line'})
                self.assertEqual((p["line_start"], p["line_end"]), (2, 3))
                snippet = client.request("/snippet/" + csv_hit["doc_id"], 10)["snippet"]
                self.assertEqual((snippet["line_start"], snippet["line_end"]), (2, 3))
                self.assertEqual(snippet["text"], csv_hit["snippet"])
                opened = client.tool("docdex_open", {
                    "path": csv_hit["path"], "start_line": p["line_start"], "end_line": p["line_end"],
                }, 10)
                self.assertEqual(opened["content"].splitlines(), csv_hit["snippet"].splitlines())
                self.assertEqual(search("tailneedle")[0]["line_start"], 4)
                files = client.tool("docdex_files", {}, 10)["results"]
                self.assertEqual(sorted(f["rel_path"] for f in files), ["catalog.tsv", "notes.csv"])
                catalog.write_bytes(f"cota\tan\n{key}\t1912\n".encode())
                client.tool("docdex_index", {"paths": ["catalog.tsv"]}, 30)
                remaining, = search(key)
                self.assertEqual(remaining["provenance"]["fields"]["an"], "1912")
                self.assertEqual(remaining["line_start"], 2)
                self.assertEqual(search("1895"), [])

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
