import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

from t11_wsl_runner import reproduce


TERMS = ("alpha", "bravo", "gamma")


def cleanup(path):
    def onerror(function, target, _exc):
        os.chmod(target, 0o700)
        function(target)
    shutil.rmtree(path, onerror=onerror)


def report(platform, base):
    generations = [f"00000000-0000-4000-8000-{base + index:012d}" for index in range(4)]
    steps = []
    for phase, term, generation in zip(
        ("initial", "reconciled", "verified_batch", "deleted"), TERMS + (None,), generations
    ):
        steps.append({
            "phase": phase,
            "generation": generation,
            "sha256": hashlib.sha256(f"pub fn {term}() {{}}".encode()).hexdigest() if term else None,
            "documents": int(term is not None),
            "results": {key: ["one.rs"] if key == term else [] for key in TERMS},
        })
    steps.append({"phase": "reopened", "generation": generations[-1], "sha256": None,
                  "documents": 0, "results": {key: [] for key in TERMS}})
    return json.dumps({"platform": platform, "watcher": False, "mtime_preserved": True,
                       "path": "one.rs", "bytes": len(b"pub fn alpha() {}"), "steps": steps},
                      separators=(",", ":")).encode() + b"\n"


class T11WslRunnerTests(unittest.TestCase):
    def isolated_case(self):
        root = Path(tempfile.mkdtemp())
        repo = root / "repo"
        repo.mkdir()
        subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
        (repo / "README.md").write_text("fixture\n", encoding="utf8")
        (repo / "nested").mkdir()
        subprocess.run(["git", "add", "README.md"], cwd=repo, check=True)
        subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "fixture"], cwd=repo, check=True)
        revision = subprocess.run(["git", "rev-parse", "HEAD"], cwd=repo, check=True, capture_output=True, text=True).stdout.strip()
        evidence = root / "evidence"
        evidence.mkdir()
        raws = {"linux": report("linux", 100), "windows": report("windows", 200)}
        for platform, raw in raws.items():
            (evidence / f"{platform}.json").write_bytes(raw)
        manifest = {"revision": revision, "reports": {}}
        for platform, raw in raws.items():
            manifest["reports"][platform] = {"path": f"{platform}.json", "revision": revision,
                                              "sha256": hashlib.sha256(raw).hexdigest()}
        (evidence / "manifest.json").write_text(json.dumps(manifest), encoding="utf8")
        return root, repo, revision, evidence

    def test_refuses_non_wsl_before_creating_output(self):
        with tempfile.TemporaryDirectory() as root:
            output = Path(root) / "matched"
            with self.assertRaisesRegex(RuntimeError, "genuine WSL"):
                reproduce(Path.cwd(), "0" * 40, Path(root), output, wsl_check=lambda: False)
            self.assertFalse(output.exists())

    def test_rejects_digest_and_revision_mismatch_without_touching_output(self):
        root, repo, revision, evidence = self.isolated_case()
        try:
            manifest_path = evidence / "manifest.json"
            manifest = json.loads(manifest_path.read_text())
            manifest["reports"]["linux"]["sha256"] = "0" * 64
            manifest_path.write_text(json.dumps(manifest))
            with self.assertRaisesRegex(ValueError, "sha256 mismatch"):
                reproduce(repo, revision, evidence, root / "digest", wsl_check=lambda: True)
            self.assertFalse((root / "digest").exists())
            manifest = json.loads(manifest_path.read_text())
            manifest["revision"] = "0" * 40
            for entry in manifest["reports"].values():
                entry["revision"] = "0" * 40
            manifest_path.write_text(json.dumps(manifest))
            with self.assertRaisesRegex(ValueError, "revision"):
                reproduce(repo, revision, evidence, root / "revision", wsl_check=lambda: True)
            self.assertFalse((root / "revision").exists())
        finally:
            cleanup(root)

    def test_swapped_native_output_fails_before_attestation(self):
        root, repo, revision, evidence = self.isolated_case()
        try:
            def swapped_runner(source, report_path, target, log):
                target.mkdir()
                report_path.write_bytes(report("wsl", 300))
                (report_path.parent / "linux.json").write_bytes((report_path.parent / "windows.json").read_bytes())
                log.write_text("controlled fixture\n", encoding="utf8")

            with self.assertRaisesRegex(RuntimeError, "native linux report changed"):
                reproduce(repo, revision, evidence, root / "swapped", wsl_check=lambda: True, runner=swapped_runner)
            self.assertFalse((root / "swapped" / "manifest.json").exists())
        finally:
            cleanup(root)

    def test_native_generation_overlap_fails_before_runner(self):
        root, repo, revision, evidence = self.isolated_case()
        try:
            (evidence / "windows.json").write_bytes(report("windows", 100))
            manifest_path = evidence / "manifest.json"
            manifest = json.loads(manifest_path.read_text())
            manifest["reports"]["windows"]["sha256"] = hashlib.sha256((evidence / "windows.json").read_bytes()).hexdigest()
            manifest_path.write_text(json.dumps(manifest))
            called = []

            def unexpected_runner(*args):
                called.append(args)

            with self.assertRaisesRegex(ValueError, "generation shared"):
                reproduce(repo, revision, evidence, root / "overlap", wsl_check=lambda: True, runner=unexpected_runner)
            self.assertFalse(called)
        finally:
            cleanup(root)

    def test_success_validates_synthetic_fixture_with_real_validator(self):
        root, repo, revision, evidence = self.isolated_case()
        try:
            def controlled_runner(source, report_path, target, log):
                target.mkdir()
                report_path.write_bytes(report("wsl", 300))
                log.write_text("controlled fixture\n", encoding="utf8")

            output = root / "matched"
            result = reproduce(repo / "nested", revision, evidence, output, wsl_check=lambda: True, runner=controlled_runner)
            self.assertEqual(result, output)
            self.assertTrue((output / "manifest.json").is_file())
        finally:
            cleanup(root)


if __name__ == "__main__":
    unittest.main()
