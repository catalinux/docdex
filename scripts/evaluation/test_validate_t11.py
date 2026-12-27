import contextlib
from hashlib import sha256
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from uuid import uuid4

from validate_t11 import main, validate, validate_revision_manifest


def fixture(platform):
    """Synthetic unit-test input only. Never use as platform evidence."""
    generations = [str(uuid4()) for _ in range(4)]
    steps = []
    for i, (phase, term) in enumerate([("initial", "alpha"), ("reconciled", "bravo"),
                                       ("verified_batch", "gamma"), ("deleted", None),
                                       ("reopened", None)]):
        results = dict(alpha=[], bravo=[], gamma=[])
        digest = None
        if term:
            results[term].append("one.rs")
            digest = sha256(("pub fn " + term + "() {}").encode()).hexdigest()
        steps.append(dict(phase=phase, generation=generations[min(i, 3)], sha256=digest,
                          documents=1 if term else 0, results=results))
    return dict(platform=platform, watcher=False, path="one.rs", bytes=17,
                mtime_preserved=True, steps=steps)


class ReconciliationReportTests(unittest.TestCase):
    def test_wsl_and_native_reports_match_run_52151949676_manifest(self):
        evidence = Path(__file__).resolve().parents[2] / "docs/roadmap/evidence/t11-f2fb0cf"
        paths = {name: evidence / f"{name}.json" for name in ("linux", "windows", "wsl")}
        revision, raw = validate_revision_manifest(evidence / "manifest.json", paths)
        self.assertEqual(revision, "f2fb0cf1aa43c671938986e782fba4fd3ee2e77b")
        generations = set()
        for platform, data in raw.items():
            generations.update(validate(json.loads(data), platform))
        self.assertEqual(len(generations), 12)

    def test_native_reports_match_run_52134978769_manifest(self):
        evidence = Path(__file__).resolve().parents[2] / "docs/roadmap/evidence/t11-bc7352e"
        paths = {os: evidence / f"{os}.json" for os in ("linux", "windows")}
        revision, raw = validate_revision_manifest(evidence / "manifest.json", paths)
        self.assertEqual(revision, "bc7352ec596b6a8cdd2fd4be4cb069739a11260e")
        linux = validate(json.loads(raw["linux"]), "linux")
        windows = validate(json.loads(raw["windows"]), "windows")
        self.assertEqual(len(linux | windows), 8)

    def test_native_reports_from_the_same_ci_run_are_independent(self):
        evidence = Path(__file__).resolve().parents[2] / "docs/roadmap/evidence/t11-a8abf4c"
        # SHA-256 of each JSON as extracted from run 52129515545. Git may
        # check out the files with CRLF on Windows.
        digests = {
            "linux": "4c15b59f9e95b06621c6be76258d8551013cd0d87587d6e01d50255eef3bd4d8",
            "windows": "9f6ce3b5cdfbc5bd7e51088c32b092a98f940a0a4c2606b0fb246eca576708df",
        }
        seen = set()
        for platform, digest in digests.items():
            with self.subTest(platform=platform):
                raw = (evidence / f"{platform}.json").read_bytes().replace(b"\r\n", b"\n")
                self.assertEqual(sha256(raw).hexdigest(), digest)
                generations = validate(json.loads(raw), platform)
                self.assertTrue(seen.isdisjoint(generations))
                seen.update(generations)
        self.assertEqual(len(seen), 8)

    def test_platform_and_metadata_are_required(self):
        for platform in ("wsl", "linux", "windows"):
            self.assertEqual(len(validate(fixture(platform), platform)), 4)
        for field, value in [("platform", "linux"), ("watcher", 0), ("mtime_preserved", False),
                             ("bytes", 18), ("path", "other.rs"), ("steps", [])]:
            with self.subTest(field=field), self.assertRaises(ValueError):
                validate({**fixture("wsl"), field: value}, "wsl")

    def test_rejects_stale_incomplete_or_reordered_snapshots(self):
        for i, field, value in [(0, "sha256", "d60d63387e1f"), (1, "phase", "initial"),
                                (2, "generation", "4369d68d"), (3, "documents", False),
                                (3, "sha256", "expired"), (4, "generation", str(uuid4())),
                                (4, "results", {}), (4, "documents", 1)]:
            with self.subTest(phase=i, field=field), self.assertRaises(ValueError):
                report = fixture("linux")
                report["steps"][i][field] = value
                validate(report, "linux")
        for i in range(1, 5):
            with self.subTest(stale=i), self.assertRaises(ValueError):
                report = fixture("linux")
                report["steps"][i]["results"]["alpha"] = ["one.rs"]
                validate(report, "linux")
        report = fixture("linux")
        report["steps"][2]["generation"] = report["steps"][0]["generation"]
        with self.assertRaisesRegex(ValueError, "reused"):
            validate(report, "linux")
        report = fixture("linux")
        del report["steps"][3]["sha256"]
        with self.assertRaisesRegex(ValueError, "digest"):
            validate(report, "linux")

    def test_single_report_checks_the_expected_platform_only(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "report.json"
            args = ["validate_t11.py", "--single"]
            for platform in ("wsl", "linux", "windows"):
                path.write_text(json.dumps(fixture(platform)), encoding="utf8")
                with patch("sys.argv", args + ["--" + platform, str(path)]), \
                        contextlib.redirect_stdout(io.StringIO()) as out:
                    main()
                    self.assertIn("single T11 report for " + platform, out.getvalue())
            for extra in ([], ["--linux", str(path)], ["--linux", str(path), "--windows", str(path)]):
                with self.subTest(extra=extra), patch("sys.argv", args + extra), \
                        contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as error:
                    main()
                self.assertEqual(error.exception.code, 2)

    def test_revision_manifest_binds_reports_to_one_git_revision(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            reports = {}
            digests = {}
            original_bytes = {}
            for platform in ("wsl", "linux", "windows"):
                path = root / f"{platform}.json"
                path.write_text(json.dumps(fixture(platform)), encoding="utf8")
                reports[platform] = path
                original_bytes[platform] = path.read_bytes()
                digests[platform] = sha256(original_bytes[platform]).hexdigest()
            revision = "a" * 40
            manifest = root / "revisions.json"
            manifest.write_text(json.dumps({
                "reports": {
                    platform: {"path": path.name, "revision": revision, "sha256": digests[platform]}
                    for platform, path in reports.items()
                }
            }), encoding="utf8")
            self.assertEqual(validate_revision_manifest(manifest, reports), (revision, original_bytes))
            args = ["validate_t11.py", "--revision-manifest", str(manifest)]
            for platform, flag in (("wsl", "--wsl"), ("linux", "--linux"),
                                   ("windows", "--windows")):
                args += [flag, str(reports[platform])]
            with patch("sys.argv", args), contextlib.redirect_stdout(io.StringIO()) as out:
                main()
                self.assertIn("revision " + revision, out.getvalue())
            manifest_data = json.loads(manifest.read_text(encoding="utf8"))
            for entry in manifest_data["reports"].values():
                entry["revision"] = "b" * 64
            manifest.write_text(json.dumps(manifest_data), encoding="utf8")
            self.assertEqual(validate_revision_manifest(manifest, reports), ("b" * 64, original_bytes))
            manifest.write_text(json.dumps({
                "reports": {
                    platform: {"path": path.name, "revision": revision, "sha256": digests[platform]}
                    for platform, path in reports.items()
                }
            }), encoding="utf8")
            reports["linux"].write_text(json.dumps(fixture("linux")), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "sha256 mismatch"):
                validate_revision_manifest(manifest, reports)
            reports["linux"].write_bytes(original_bytes["linux"])
            bad = json.loads(manifest.read_text(encoding="utf8"))
            bad["reports"]["linux"]["revision"] = "b" * 40
            manifest.write_text(json.dumps(bad), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "one identical"):
                validate_revision_manifest(manifest, reports)
            bad["reports"]["linux"]["revision"] = revision
            bad["reports"]["linux"]["path"] = "other.json"
            manifest.write_text(json.dumps(bad), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "path mismatch"):
                validate_revision_manifest(manifest, reports)
            bad["reports"]["linux"]["path"] = reports["linux"].name
            bad["reports"]["linux"]["sha256"] = "c" * 64
            manifest.write_text(json.dumps(bad), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "sha256 mismatch"):
                validate_revision_manifest(manifest, reports)
            bad["reports"]["linux"]["sha256"] = digests["linux"]
            bad["reports"]["linux"]["revision"] = "d" * 42
            manifest.write_text(json.dumps(bad), encoding="utf8")
            with self.assertRaisesRegex(ValueError, "invalid linux revision"):
                validate_revision_manifest(manifest, reports)

    def test_cli_requires_independent_wsl_and_linux_reports(self):
        with tempfile.TemporaryDirectory() as root:
            wsl = Path(root) / "wsl.json"
            linux = Path(root) / "linux.json"
            report = fixture("wsl")
            wsl.write_text(json.dumps(report), encoding="utf8")
            args = ["validate_t11.py", "--wsl", str(wsl)]
            with patch("sys.argv", args), contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                main()
            args += ["--linux", str(linux)]
            linux.write_text(json.dumps(dict(report, platform="linux")), encoding="utf8")
            with patch("sys.argv", args), contextlib.redirect_stderr(io.StringIO()) as err:
                with self.assertRaises(SystemExit):
                    main()
                self.assertIn("shared across reports", err.getvalue())
            linux.write_text(json.dumps(fixture("linux")), encoding="utf8")
            with patch("sys.argv", args), contextlib.redirect_stdout(io.StringIO()) as out:
                main()
                self.assertIn("wsl, linux", out.getvalue())


if __name__ == "__main__":
    unittest.main()
