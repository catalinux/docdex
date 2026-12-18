"""Keep default PR validation portable to forks without private runners."""
from pathlib import Path
import re
import unittest


class PullRequestCI(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.workflow = (
            Path(__file__).resolve().parents[2] / ".github/workflows/ci.yml"
        ).read_text(encoding="utf-8")

    def test_pr_jobs_do_not_require_private_runners(self):
        # These jobs use literal selectors. Checking the job headers avoids
        # accepting an empty match or a selector found only in a comment.
        jobs = dict(re.findall(
            r"^  ([\w-]+):\n    runs-on: ([^\n]+)", self.workflow, re.M
        ))
        self.assertTrue(
            {"test", "npm-installer-e2e", "windows-smoke"}.issubset(jobs), jobs
        )
        private = {name: selector for name, selector in jobs.items()
                   if "self-hosted" in selector}
        self.assertFalse(private, f"PR jobs require unavailable private runners: {private}")

    def test_windows_test_failure_cannot_be_masked_by_doctor(self):
        steps = self.workflow.split("      - name:")
        tests = [step for step in steps
                 if "shell: pwsh" in step and "node --test" in step]
        self.assertEqual(len(tests), 1)
        self.assertNotIn("doctor", tests[0],
                         "doctor must not replace the test exit status")

    def test_complete_validation_commands_remain_required(self):
        for command in (
            "cargo fmt --all -- --check", "cargo test --locked --all", "node --test"
        ):
            with self.subTest(command=command):
                self.assertIn(command, self.workflow)
        self.assertNotIn("continue-on-error:", self.workflow)


if __name__ == "__main__":
    unittest.main()
