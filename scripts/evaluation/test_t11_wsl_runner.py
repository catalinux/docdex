import json
from pathlib import Path
import shutil
import tempfile
import unittest
from unittest.mock import Mock

from t11_wsl_runner import reproduce


class T11WslRunnerTests(unittest.TestCase):
    @property
    def repo(self):
        return Path(__file__).resolve().parents[2]

    @property
    def evidence(self):
        return self.repo / "docs/roadmap/evidence/t11-bc7352e"

    def test_refuses_non_wsl_before_creating_output(self):
        with tempfile.TemporaryDirectory() as root:
            output = Path(root) / "matched"
            with self.assertRaisesRegex(RuntimeError, "genuine WSL"):
                reproduce(
                    self.repo,
                    "bc7352ec596b6a8cdd2fd4be4cb069739a11260e",
                    self.evidence,
                    output,
                    wsl_check=lambda: False,
                )
            self.assertFalse(output.exists())

    def test_rejects_pinned_revision_mismatch_without_touching_output(self):
        with tempfile.TemporaryDirectory() as root:
            evidence = Path(root) / "evidence"
            evidence.mkdir()
            for name in ("linux.json", "windows.json"):
                shutil.copy2(self.evidence / name, evidence / name)
            manifest = json.loads((self.evidence / "manifest.json").read_text(encoding="utf8"))
            manifest["reports"]["linux"]["sha256"] = "0" * 64
            (evidence / "manifest.json").write_text(json.dumps(manifest), encoding="utf8")
            output = Path(root) / "digest-mismatch"
            with self.assertRaisesRegex(ValueError, "sha256 mismatch"):
                reproduce(
                    self.repo,
                    "bc7352ec596b6a8cdd2fd4be4cb069739a11260e",
                    evidence,
                    output,
                    wsl_check=lambda: True,
                )
            self.assertFalse(output.exists())

            manifest = json.loads((self.evidence / "manifest.json").read_text(encoding="utf8"))
            manifest["revision"] = "0" * 40
            for entry in manifest["reports"].values():
                entry["revision"] = "0" * 40
            (evidence / "manifest.json").write_text(json.dumps(manifest), encoding="utf8")
            output = Path(root) / "matched"
            with self.assertRaisesRegex(ValueError, "revision"):
                reproduce(
                    self.repo,
                    "bc7352ec596b6a8cdd2fd4be4cb069739a11260e",
                    evidence,
                    output,
                    wsl_check=lambda: True,
                )
            self.assertFalse(output.exists())

    def test_mocked_runner_creates_matched_set_and_preserves_pinned_reports(self):
        revision = "bc7352ec596b6a8cdd2fd4be4cb069739a11260e"
        original = {
            name: (self.evidence / name).read_bytes() for name in ("linux.json", "windows.json")
        }
        validator = Mock()

        def fake_runner(source, report, target, log):
            target.mkdir()
            report.write_bytes((self.evidence / "linux.json").read_bytes().replace(b'"linux"', b'"wsl"'))
            log.write_text("mocked runner\n", encoding="utf8")

        with tempfile.TemporaryDirectory() as root:
            output = Path(root) / "matched"
            result = reproduce(
                self.repo,
                revision,
                self.evidence,
                output,
                wsl_check=lambda: True,
                runner=fake_runner,
                validator=validator,
            )
            self.assertEqual(result, output)
            self.assertEqual((output / "linux.json").read_bytes(), original["linux.json"])
            self.assertEqual((output / "windows.json").read_bytes(), original["windows.json"])
            self.assertTrue((output / "wsl.json").is_file())
            self.assertTrue((output / "source").is_dir())
            self.assertTrue((output / "target").is_dir())
            manifest = json.loads((output / "manifest.json").read_text(encoding="utf8"))
            self.assertEqual(manifest["revision"], revision)
            self.assertEqual(set(manifest["reports"]), {"wsl", "linux", "windows"})
            validator.assert_called_once_with(self.repo, output, output / "manifest.json")


if __name__ == "__main__":
    unittest.main()
