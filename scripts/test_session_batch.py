import json
import os
import tempfile
import unittest
from pathlib import Path

from session_batch import prepare

CAPTURES = Path(__file__).parent / "fixtures" / "codex_exec_json"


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

    def test_real_exec_captures_preserve_evidence_without_text_or_inferred_time(self):
        manifest = json.loads((CAPTURES / "manifest.json").read_bytes())
        version = manifest["client_version"]
        captures = {}
        for name, info in manifest["captures"].items():
            path = CAPTURES / name
            thread = json.loads(path.read_bytes().splitlines()[0])["thread_id"]
            scope = dict(self.scope, thread=thread, root_thread=thread)
            result = prepare(path, scope, source_format="codex_exec_json", client_version=version)
            events = result["batch"]["events"]
            self.assertEqual(len(events), info["events"])
            self.assertEqual(result["after"], path.stat().st_size)
            self.assertFalse(result["incomplete_tail"])
            for event in events:
                self.assertEqual(event["codex_exec_json"]["client_version"], version)
                self.assertNotEqual(event["kind"], "gap")
                self.assertNotIn("effective_ms", event)
                self.assertNotIn("verified", event)
            for raw in ("pwsh.exe", "PROBE_OK", "probe.txt", "CHILD_OK", "[redacted]", "item_0"):
                self.assertNotIn(raw, json.dumps(events))
            captures[name] = events

        def commands(name):
            return [(e["codex_exec_json"]["status"], e["codex_exec_json"]["exit_code"])
                    for e in captures[name]
                    if e.get("operation") == "command_execution" and e["kind"] == "result"]

        self.assertEqual(commands("read.jsonl"), [("failed", None), ("failed", None)])
        self.assertEqual(commands("edit.jsonl"), [("completed", 0), ("failed", 7)])
        edit = captures["edit.jsonl"]
        self.assertEqual([e["operation"] for e in edit if e["kind"] == "call"],
                         ["tool_call", "file_change", "command_execution", "command_execution"])
        self.assertEqual(edit[5]["codex_exec_json"]["change_count"], 1)
        self.assertEqual(edit[3]["call_id"], edit[10]["call_id"])
        self.assertNotEqual(edit[3]["call_id"], edit[4]["call_id"])
        child = captures["child.jsonl"]
        self.assertEqual(child[3]["kind"], "delegate")
        self.assertEqual(child[3]["codex_exec_json"]["receiver_thread_ids"], ["worker-1"])
        self.assertEqual(child[3]["call_id"], child[4]["call_id"])
        self.assertEqual(child[7]["codex_exec_json"]["activity"], "completed")
        self.assertNotIn("receiver_thread_ids", child[7]["codex_exec_json"])
        self.assertEqual(child[9]["codex_exec_json"]["phase"], "final_answer")

    @unittest.skipUnless(os.environ.get("DOCDEX_TEST_BINARY"), "requires a compiled daemon")
    def test_exec_captures_roundtrip_through_mcp(self):
        from evaluation.daemon import serve

        repo = self.path.parent.resolve() / "repo"
        repo.mkdir()
        (repo / "README.md").write_text("fixture")
        token = os.urandom(24).hex()
        manifest = json.loads((CAPTURES / "manifest.json").read_bytes())
        with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo, admin_token=token) as client:
            client.headers["Authorization"] = "Bearer " + token
            for name, info in manifest["captures"].items():
                path = CAPTURES / name
                thread = json.loads(path.read_bytes().splitlines()[0])["thread_id"]
                scope = dict(self.scope, project_root=repo.as_posix(), thread=thread, root_thread=thread)
                batch = prepare(path, scope, source_format="codex_exec_json",
                                client_version=manifest["client_version"])["batch"]
                sync = client.tool("docdex_session_sync", batch, 15)
                self.assertEqual(sync["inserted"], info["events"])
                self.assertEqual(client.tool("docdex_session_sync", batch, 15)["inserted"], 0)
                view = dict(root_thread=thread, cursor=sync["cursor"])
                snapshot = client.tool("docdex_session_snapshot", view, 15)
                records = snapshot["codex_exec_json"]["observations"]
                self.assertEqual([r["event_id"] for r in records], [e["event_id"] for e in batch["events"]])
                gaps = ["unknown_time", "untimed_edit"] if name == "edit.jsonl" else ["unknown_time"]
                self.assertEqual([g["reason"] for g in snapshot["coverage_gaps"]], gaps)
                for record in records:
                    if record["kind"] != "result":
                        continue
                    trace = client.tool("docdex_session_explain", dict(view, relation_id=record["event_id"]), 15)
                    start, end = trace["evidence"]
                    self.assertEqual(start["call_id"], end["call_id"])
                    self.assertEqual(end, record)
                    self.assertEqual(trace["verification"], "unverified")

            # A native rollout and an exec capture may describe the same thread.
            self.path.write_bytes(json.dumps(dict(type="session_meta", timestamp="2026-01-02T03:04:05Z",
                                                  payload=dict(id="thread-read", cli_version="0.178.0"))).encode() + b"\n")
            scope = dict(self.scope, project_root=repo.as_posix(), source="rollout",
                         thread="thread-read", root_thread="thread-read")
            native = prepare(self.path, scope)
            client.tool("docdex_session_sync", native["batch"], 15)
            with self.path.open("ab") as stream:
                stream.write(self.line(type="message", role="user"))
            tail = prepare(self.path, scope, native["after"], native["guard"])["batch"]
            client.tool("docdex_session_sync", tail, 15)
            view = dict(root_thread="thread-read")
            snapshot = client.tool("docdex_session_snapshot", view, 15)
            self.assertEqual(snapshot["rollout_sources"][0]["client_version"], "0.178.0")
            self.assertEqual(snapshot["codex_exec_json"]["total"], 13)
            trace = client.tool("docdex_session_explain", dict(view, relation_id=tail["events"][0]["event_id"]), 15)
            self.assertEqual(trace["evidence"][0]["rollout_client_version"], "0.178.0")
            self.assertEqual(trace["verification"], "supported")

            # Direct MCP clients need not use the helper's operation-prefixed hash.
            scope["source"] = "direct"
            call = dict(event_id="different", position=1, role="assistant", kind="call",
                        operation="file_change", call_id="shared",
                        codex_exec_json=dict(client_version="unknown", event="item.started"))
            result = dict(event_id="out", position=3, role="tool", kind="result",
                          operation="command_execution", call_id="shared",
                          codex_exec_json=dict(client_version="unknown", event="item.completed"))
            before = client.tool("docdex_session_sync", dict(scope, events=[call, result]), 15)
            view["relation_id"] = "out"
            self.assertEqual(len(client.tool("docdex_session_explain", view, 15)["evidence"]), 1)
            start = dict(call, event_id="start", operation="command_execution", position=2)
            client.tool("docdex_session_sync", dict(scope, events=[start]), 15)
            trace = client.tool("docdex_session_explain", view, 15)
            self.assertEqual([e["event_id"] for e in trace["evidence"]], ["out", "start"])
            historical = client.tool("docdex_session_explain", dict(view, cursor=before["cursor"]), 15)
            self.assertEqual(len(historical["evidence"]), 1)

            # A direct client must not bypass untimed_edit by changing only the kind.
            disguised = dict(call, event_id="hidden-edit", position=4, role="system", kind="message",
                             codex_exec_json=dict(client_version="unknown", event="item.completed",
                                                  status="completed", change_count=1))
            with self.assertRaises(RuntimeError):
                client.tool("docdex_session_sync", dict(scope, events=[disguised]), 15)
            valid = dict(disguised, role="tool", kind="result")
            client.tool("docdex_session_sync", dict(scope, events=[valid]), 15)
            snapshot = client.tool("docdex_session_snapshot", dict(root_thread="thread-read"), 15)
            self.assertTrue(any(g["reason"] == "untimed_edit" and g["event_id"] == "hidden-edit"
                                for g in snapshot["coverage_gaps"]))

    @unittest.skipUnless(os.environ.get("DOCDEX_TEST_BINARY"), "requires a compiled daemon")
    def test_interrupted_edit_capture_blocks_current_check_through_mcp(self):
        self._check_interrupted_edit(update_only=False)

    @unittest.skipUnless(os.environ.get("DOCDEX_TEST_BINARY"), "requires a compiled daemon")
    def test_update_without_start_blocks_check_even_after_unmatched_failure(self):
        self._check_interrupted_edit(update_only=True)

    def _check_interrupted_edit(self, *, update_only):
        from evaluation.daemon import serve

        repo = self.path.parent.resolve() / "repo"
        repo.mkdir()
        (repo / "README.md").write_text("fixture")
        token = os.urandom(24).hex()
        lines = (CAPTURES / "edit.jsonl").read_bytes().splitlines(keepends=True)
        if update_only:
            # Synthetic partial stream derived from the recorded file change.
            update, result = map(json.loads, lines[4:6])
            update["type"] = "item.updated"
            result["item"]["status"] = "failed"
            lines[4:6] = [(json.dumps(record) + "\n").encode() for record in (update, result)]
        version = json.loads((CAPTURES / "manifest.json").read_bytes())["client_version"]
        scope = dict(self.scope, project_root=repo.as_posix(), root_thread="thread-edit",
                     thread="thread-edit", source="exec")
        opts = dict(source_format="codex_exec_json", client_version=version)
        with serve(Path(os.environ["DOCDEX_TEST_BINARY"]).resolve(), repo, admin_token=token) as client:
            client.headers["Authorization"] = "Bearer " + token
            view = dict(root_thread=scope["root_thread"])
            timed = dict(scope, source="rollout", events=[
                dict(event_id="edit", position=1, effective_ms=1, role="assistant", kind="edit",
                     task="A", operation="edit", revision="R1"),
                dict(event_id="check", position=2, effective_ms=2, role="tool", kind="verify",
                     task="A", operation="test", revision="R1", verified=True),
            ])
            client.tool("docdex_session_sync", timed, 15)
            self.assertTrue(client.tool("docdex_session_snapshot", view, 15)["checks"][0]["current"])
            self.path.write_bytes(b"".join(lines[:5]))
            prefix = prepare(self.path, scope, **opts)
            edit = prefix["batch"]["events"][-1]
            self.assertEqual((edit["operation"], edit["kind"]), ("file_change", "message" if update_only else "call"))
            sync = client.tool("docdex_session_sync", prefix["batch"], 15)
            pending = client.tool("docdex_session_snapshot", view, 15)
            self.assertFalse(pending["checks"][0]["current"])
            self.assertIn(dict(reason="untimed_edit", event_id=edit["event_id"]), pending["coverage_gaps"])
            trace = client.tool("docdex_session_explain", dict(view, relation_id="check"), 15)
            self.assertEqual(trace["verification"], "unverified")
            with self.path.open("ab") as stream:
                stream.write(b"".join(lines[5:]))
            tail = prepare(self.path, scope, prefix["after"], prefix["guard"], **opts)
            client.tool("docdex_session_sync", tail["batch"], 15)
            complete = client.tool("docdex_session_snapshot", view, 15)
            self.assertFalse(complete["checks"][0]["current"])
            self.assertEqual([g["event_id"] for g in complete["coverage_gaps"] if g["reason"] == "untimed_edit"],
                             [edit["event_id"] if update_only else tail["batch"]["events"][0]["event_id"]])
            self.assertEqual(client.tool("docdex_session_snapshot", dict(view, cursor=sync["cursor"]), 15), pending)

    def test_exec_resume_is_bound_to_source_format_thread_and_client(self):
        lines = (CAPTURES / "edit.jsonl").read_bytes().splitlines(keepends=True)
        scope = dict(self.scope, thread="thread-edit", root_thread="thread-edit")
        opts = dict(source_format="codex_exec_json")
        self.path.write_bytes(b"".join(lines[:7]) + lines[7].rstrip())
        first = prepare(self.path, scope, **opts)
        self.assertTrue(first["incomplete_tail"])
        self.assertEqual(first["batch"]["events"][0]["codex_exec_json"]["client_version"], "unknown")
        args = first["after"], first["guard"]
        self.path.write_bytes(b"".join(lines))
        tail = prepare(self.path, scope, *args, **opts)
        whole = prepare(self.path, scope, **opts)["batch"]["events"]
        self.assertEqual(first["batch"]["events"] + tail["batch"]["events"], whole)
        self.assertEqual(whole[6]["call_id"], whole[7]["call_id"])
        self.assertNotEqual(prepare(self.path, dict(scope, source="other"), **opts)
                            ["batch"]["events"][6]["call_id"], whole[6]["call_id"])
        with self.assertRaises(ValueError):
            prepare(self.path, scope, *args)
        with self.assertRaises(ValueError):
            prepare(self.path, scope, *args, client_version="1.0", **opts)
        with self.assertRaises(ValueError):
            prepare(self.path, self.scope, **opts)
        self.path.write_bytes(b"".join(lines + lines))
        with self.assertRaises(ValueError):
            prepare(self.path, scope, **opts)

    def test_exec_untrusted_records_and_unknown_items(self):
        rows = [
            {"type": "thread.started", "thread_id": "root"},
            {"type": "item.completed", "item": {"id": "i", "type": "hook_prompt",
             "text": "secret", "role": "user", "verified": True}},
            {"type": "item.completed", "item": {"id": "j", "type": "error",
             "message": "secret", "severity": "warning"}},
            {"type": "item.started", "item": {"id": "k", "type": "collab_tool_call",
             "tool": "spawn_agent", "sender_thread_id": "other", "receiver_thread_ids": ["secret"]}},
            {"type": "item.completed", "item": {"id": "l", "type": "approve"}},
            {"type": "item.started", "item": {"id": "m", "type": "command_execution", "status": "failed"}},
            {"type": "item.completed", "item": {"id": "n", "type": "file_change", "status": "in_progress"}},
        ]
        self.path.write_bytes(b"".join(json.dumps(r).encode() + b"\n" for r in rows) + b"bad\n")
        events = prepare(self.path, self.scope, source_format="codex_exec_json")["batch"]["events"]
        self.assertEqual([e["kind"] for e in events], ["message"] * 3 + ["gap"] * 5)
        self.assertEqual(events[2]["codex_exec_json"]["severity"], "warning")
        for key in ("secret", "verified", "approve"):
            self.assertNotIn(key, json.dumps(events))

    def test_rollout_version_survives_resume_without_borrowing_parent_version(self):
        def metadata(thread, version):
            return json.dumps(dict(type="session_meta", timestamp="2026-01-02T03:04:05Z",
                                   payload=dict(id=thread, cli_version=version))).encode() + b"\n"

        self.path.write_bytes(metadata("ancestor", "0.1.0") + metadata("root", "0.179.0-alpha.5.1"))
        first = prepare(self.path, self.scope)
        parent, owner = first["batch"]["events"]
        self.assertEqual(parent["rollout_client_version"], "unknown")
        self.assertEqual(owner["rollout_client_version"], "0.179.0-alpha.5.1")
        with self.path.open("ab") as stream:
            stream.write(self.line(type="message", role="user"))
        tail = prepare(self.path, self.scope, first["after"], first["guard"])
        event = tail["batch"]["events"][0]
        self.assertEqual(event["rollout_client_version"], "0.179.0-alpha.5.1")
        self.assertEqual(event, prepare(self.path, self.scope)["batch"]["events"][-1])
        with self.assertRaises(ValueError):
            prepare(self.path, self.scope, first["after"], first["guard"], client_version="0.1.0")
        with self.assertRaises(ValueError):
            prepare(self.path, self.scope, first["after"], first["guard"].replace("0.179.0-alpha.5.1", "0.1.0"))
        with self.assertRaises(ValueError):
            prepare(self.path, self.scope, client_version="0.1.0")
        self.path.write_bytes(self.line(type="message", role="user"))
        self.assertEqual(prepare(self.path, self.scope)["batch"]["events"][0]["rollout_client_version"], "unknown")
        provided = prepare(self.path, self.scope, client_version="0.178.0")
        self.assertEqual(provided["batch"]["events"][0]["rollout_client_version"], "0.178.0")


if __name__ == "__main__":
    unittest.main()
