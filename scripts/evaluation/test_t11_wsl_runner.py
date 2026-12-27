from contextlib import chdir
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from t11_wsl_runner import replay_hosted, reproduce, run_hosted_probe, validate_output
from test_validate_t11 import fixture


def report(platform):
    return json.dumps(fixture(platform)).encode()


class T11WslRunnerTests(unittest.TestCase):
    def isolated_case(self):
        # A parent checkout or test runner can supply an index and partial Git config.
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        self.enterContext(patch.dict(os.environ, env, clear=True))
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        repo = root / "repo"
        repo.mkdir()
        subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
        (repo / "README.md").write_text("fixture\n", encoding="utf8")
        (repo / "nested").mkdir()
        subprocess.run(["git", "add", "README.md"], cwd=repo, check=True)
        subprocess.run(
            ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
             "commit", "--no-gpg-sign", "-qm", "fixture"],
            cwd=repo, check=True,
        )
        revision = subprocess.run(["git", "rev-parse", "HEAD"], cwd=repo, check=True, capture_output=True, text=True).stdout.strip()
        evidence = root / "evidence"
        evidence.mkdir()
        raws = {"linux": report("linux"), "windows": report("windows")}
        for platform, raw in raws.items():
            (evidence / f"{platform}.json").write_bytes(raw)
        manifest = {"revision": revision, "reports": {}}
        for platform, raw in raws.items():
            manifest["reports"][platform] = {"path": f"{platform}.json", "revision": revision,
                                              "sha256": hashlib.sha256(raw).hexdigest()}
        (evidence / "manifest.json").write_text(json.dumps(manifest), encoding="utf8")
        return root, repo, revision, evidence

    def hosted_case(self):
        root, repo, revision, evidence = self.isolated_case()
        self.enterContext(chdir(repo))
        for name in ("Windows", "Linux"):
            directory = root / f"t11-{name}-{revision}"
            directory.mkdir()
            (directory / "t11-reconciliation.json").write_bytes((evidence / f"{name.lower()}.json").read_bytes())
        probe = root / f"t11-probe-{revision}" / "t11-probe"
        probe.parent.mkdir()
        probe.write_bytes(b"fixture")
        return root, revision, probe, hashlib.sha256(probe.read_bytes()).hexdigest()

    def test_hosted_rejects_wrong_checkout_changed_executable_and_old_output(self):
        root, revision, probe, digest = self.hosted_case()
        with patch("t11_wsl_runner.run_hosted_probe") as run:
            with self.assertRaisesRegex(ValueError, "checkout"):
                replay_hosted(root, root / "parity", "0" * 40, digest)
            with self.assertRaisesRegex(ValueError, "executable"):
                replay_hosted(root, root / "parity", revision, "0" * 64)
            run.assert_not_called()
        self.assertFalse((root / "parity").exists())
        (probe.parent / "wsl.json").write_bytes(report("wsl"))
        with self.assertRaisesRegex(FileExistsError, "reuse WSL"):
            run_hosted_probe(probe, digest)

    def test_hosted_fixture_validates_triplet_before_publishing(self):
        root, revision, probe, digest = self.hosted_case()
        output = root / "parity"
        with patch("t11_wsl_runner.run_hosted_probe", return_value=report("linux")):
            with self.assertRaisesRegex(ValueError, "wrong or missing platform"):
                replay_hosted(root, root / "wrong", revision, digest)
            self.assertFalse((root / "wrong" / "manifest.json").exists())
        with patch("t11_wsl_runner.run_hosted_probe", return_value=report("wsl")) as run, patch("builtins.print"):
            replay_hosted(root, output, revision, digest)
            run.assert_called_once_with(probe, digest)
        manifest = output / "manifest.json"
        self.assertEqual(json.loads(manifest.read_bytes())["revision"], revision)
        self.assertFalse((output / "manifest.pending.json").exists())
        with (output / "wsl.json").open("ab") as stream:
            stream.write(b" ")
        with self.assertRaisesRegex(ValueError, "sha256 mismatch"):
            validate_output(Path.cwd(), output, manifest)

    def test_refuses_non_wsl_before_creating_output(self):
        with tempfile.TemporaryDirectory() as root:
            output = Path(root) / "matched"
            with self.assertRaisesRegex(RuntimeError, "genuine WSL"):
                reproduce(Path.cwd(), "0" * 40, Path(root), output, wsl_check=lambda: False)
            self.assertFalse(output.exists())

    def test_rejects_digest_and_revision_mismatch_without_touching_output(self):
        root, repo, revision, evidence = self.isolated_case()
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

    def test_swapped_native_output_fails_before_attestation(self):
        root, repo, revision, evidence = self.isolated_case()
        def swapped_runner(source, report_path, target, log):
            target.mkdir()
            report_path.write_bytes(report("wsl"))
            (report_path.parent / "linux.json").write_bytes((report_path.parent / "windows.json").read_bytes())
            log.write_text("controlled fixture\n", encoding="utf8")

        with self.assertRaisesRegex(RuntimeError, "native linux report changed"):
            reproduce(repo, revision, evidence, root / "swapped", wsl_check=lambda: True, runner=swapped_runner)
        self.assertFalse((root / "swapped" / "manifest.json").exists())

    def test_native_generation_overlap_fails_before_runner(self):
        root, repo, revision, evidence = self.isolated_case()
        shared = json.loads((evidence / "linux.json").read_bytes())
        shared["platform"] = "windows"
        (evidence / "windows.json").write_text(json.dumps(shared))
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

    def test_success_validates_synthetic_fixture_with_real_validator(self):
        root, repo, revision, evidence = self.isolated_case()

        def controlled_runner(source, report_path, target, log):
            target.mkdir()
            report_path.write_bytes(report("wsl"))
            log.write_text("controlled fixture\n", encoding="utf8")

        output = root / "matched"
        result = reproduce(repo / "nested", revision, evidence, output, wsl_check=lambda: True, runner=controlled_runner)
        self.assertEqual(result, output)
        self.assertTrue((output / "manifest.json").is_file())

    def test_invalid_wsl_report_does_not_publish_manifest(self):
        root, repo, revision, evidence = self.isolated_case()

        def incorrect_platform(source, report_path, target, log):
            report_path.write_bytes(report("linux"))

        with self.assertRaisesRegex(ValueError, "wsl: wrong or missing platform"):
            reproduce(repo, revision, evidence, root / "invalid", wsl_check=lambda: True, runner=incorrect_platform)
        self.assertFalse((root / "invalid" / "manifest.json").exists())


if __name__ == "__main__":
    unittest.main()
