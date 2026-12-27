"""Fixture preflight only. No live retrieval, model, scoring run or shared state."""
from pathlib import Path
import tempfile
import unittest

from a3_a4_cases import PAIRS
from agent_driver import FixtureTools
from corpus import case_spec, restore, snapshot
from local_agent_pilot import grade, task_text


class PairedFixtures(unittest.TestCase):
    def test_isolated_initial_trees_and_hidden_oracles(self):
        self.assertEqual(len({case[0] for case in PAIRS}), 7)
        self.assertEqual({case[1] for case in PAIRS}, {"symbol", "trace", "bug", "api", "test", "resume"})
        for case in PAIRS:
            key, _, _, _, before, after, target, _, _ = case
            with self.subTest(case=key), tempfile.TemporaryDirectory() as root:
                spec = case_spec(case)
                a, b = Path(root) / "A3", Path(root) / "A4"
                for repo in (a, b):
                    self.assertEqual(restore(repo, key), spec["initial_tree"])
                answer = dict(failure=None, answer="done" if target else "not_found")
                if target:
                    self.assertNotIn(target, task_text(case))
                    self.assertFalse(grade(case, a, answer))
                    action = dict(action="replace", path=target, old=before, new=after)
                    FixtureTools(a, snapshot(key), None, "A3").call(action, 1)
                    self.assertFalse(grade(case, b, answer))
                    FixtureTools(b, snapshot(key), None, "A4").call(action, 1)
                else:
                    self.assertFalse(grade(case, a, dict(failure=None, answer="done")))
                self.assertTrue(grade(case, a, answer))
                self.assertTrue(grade(case, b, answer))

    def test_wrong_file_with_same_literal_fails(self):
        case = next(c for c in PAIRS if c[0] == "test-total")
        with tempfile.TemporaryDirectory() as root:
            repo = Path(root) / "repo"
            restore(repo, case[0])
            tools = FixtureTools(repo, snapshot(case[0]), None, "A3")
            tools.call(dict(action="replace", path="billing/rates.py", old=case[4], new=case[5]), 1)
            self.assertFalse(grade(case, repo, dict(failure=None, answer="done")))
