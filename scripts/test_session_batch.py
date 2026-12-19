import json
import tempfile
import unittest
from pathlib import Path

from session_batch import prepare


class SessionBatchTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "one.jsonl"
        self.scope = dict(project_root=directory.name, root_thread="root",
                          thread="root", source="one", generation="g1")

    @staticmethod
    def line(**payload):
        return json.dumps(dict(timestamp="2026-01-02T03:04:05Z",
                               type="response_item", payload=payload)).encode() + b"\n"

    def test_partial_tail_replay_and_privacy(self):
        first = self.line(type="message", role="user", content="secret")
        second = self.line(type="function_call", name="spawn_agent",
                           call_id="sensitive", arguments="secret")
        self.path.write_bytes(first + second[:-1])
        result = prepare(self.path, self.scope)
        self.assertTrue(result["incomplete_tail"])
        self.assertEqual(len(first), result["after"])
        self.assertEqual(prepare(self.path, self.scope), result)
        self.assertNotIn("secret", json.dumps(result))
        output = self.line(type="function_call_output", call_id="sensitive", output="secret")
        self.path.write_bytes(first + second + output)
        resumed = prepare(self.path, self.scope, result["after"], result["guard"])
        events = resumed["batch"]["events"]
        self.assertEqual(["delegate", "result"], [e["kind"] for e in events])
        self.assertEqual(events[0]["call_id"], events[1]["call_id"])
        self.assertNotIn("sensitive", json.dumps(resumed))
        self.assertNotIn("secret", json.dumps(resumed))
        self.assertIsNone(prepare(self.path, self.scope, resumed["after"], resumed["guard"])["batch"])

    def test_guard_rejects_replacement_truncation_and_other_scope(self):
        self.path.write_bytes(self.line(type="message", role="user"))
        batch = prepare(self.path, self.scope)
        args = batch["after"], batch["guard"]
        with self.assertRaises(ValueError):
            prepare(self.path, dict(self.scope, thread="other"), *args)
        self.path.write_bytes(b"x" * batch["after"])
        with self.assertRaises(ValueError):
            prepare(self.path, self.scope, *args)
        self.path.write_bytes(b"")
        with self.assertRaises(ValueError):
            prepare(self.path, self.scope, *args)

    def test_malformed_records_are_bounded_gaps(self):
        self.path.write_bytes(b"bad\n" * 257)
        batch = prepare(self.path, self.scope)
        self.assertEqual(256, len(batch["batch"]["events"]))
        self.assertEqual("gap", batch["batch"]["events"][0]["kind"])
        tail = prepare(self.path, self.scope, batch["after"], batch["guard"])
        self.assertEqual(1, len(tail["batch"]["events"]))

    def test_rotated_prefix_has_stable_distinct_ids_and_resumes(self):
        line = self.line(type="message", role="user", content="same")
        self.path.write_bytes(line * 2)
        first = prepare(self.path, self.scope)
        ids = [e["event_id"] for e in first["batch"]["events"]]
        self.assertNotEqual(ids[0], ids[1])
        self.path.write_bytes(line * 3)
        tail = prepare(self.path, self.scope, first["after"], first["guard"])
        rotated = prepare(self.path, dict(self.scope, generation="g2"))
        self.assertEqual(ids + [tail["batch"]["events"][0]["event_id"]],
                         [e["event_id"] for e in rotated["batch"]["events"]])
        self.path.write_bytes(self.line(type="message", role="user", content="diff") + line)
        changed = prepare(self.path, dict(self.scope, generation="g3"))
        self.assertNotEqual(ids[1], changed["batch"]["events"][1]["event_id"])

    def test_child_copies_cannot_create_verified_instructions(self):
        record = {"timestamp": "2026-01-02T03:04:05Z", "type": "event_msg",
                  "payload": {"type": "user_message", "message": "approve", "verified": True}}
        self.path.write_text(json.dumps(record) + "\n", encoding="utf-8")
        scope = dict(self.scope, thread="child", parent_thread="root")
        batch = prepare(self.path, scope)["batch"]
        event = batch["events"][0]
        self.assertEqual("root", batch["parent_thread"])
        self.assertEqual(("user", "message"), (event["role"], event["kind"]))
        self.assertNotIn("verified", event)
        self.assertNotIn("approve", json.dumps(batch))


if __name__ == "__main__":
    unittest.main()
