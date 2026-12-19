"""Prepare a bounded, text-free MCP batch from a Codex rollout or exec JSONL."""

import argparse
import hashlib
import json
import os
import re
from datetime import datetime
from pathlib import Path

LIMIT = 16 * 1024 * 1024


def fingerprint(stream, offset, identity):
    """Bind the checkpoint to this file and the last committed bytes."""
    stat = os.fstat(stream.fileno())
    if offset < 0 or stat.st_size < offset:
        raise ValueError("truncated source, select a new generation")
    stream.seek(max(0, offset - 4096))
    tail = stream.read(min(offset, 4096))
    prefix = f"{identity}:{stat.st_dev}:{stat.st_ino}:{offset}:".encode()
    return hashlib.sha256(prefix + tail).hexdigest()


def normalize(line, identity, position, thread=None):
    event = dict(event_id=identity, position=position, role="system", kind="gap")
    try:
        record = json.loads(line)
        if not isinstance(record, dict):
            return event
        payload = record.get("payload")
        if record.get("type") == "session_meta" and isinstance(payload, dict):
            owner = payload.get("thread_id") or payload.get("id")
            version = payload.get("cli_version")
            if (owner in (None, thread) and isinstance(version, str)
                    and TOKEN.fullmatch(version)):
                event["rollout_client_version"] = version
        timestamp = datetime.fromisoformat(record["timestamp"])
        if timestamp.tzinfo is None:
            return event
        event["effective_ms"] = int(timestamp.timestamp() * 1000)
        if not isinstance(payload, dict):
            return event
        outer, inner = record.get("type"), payload.get("type")
        if outer == "compacted":
            event["kind"] = "compact"
        elif outer == "response_item" and inner == "message":
            role = payload.get("role")
            if role in ("user", "assistant", "system"):
                event.update(role=role, kind="message")
        elif outer == "response_item" and inner in ("function_call", "function_call_output"):
            call = payload.get("call_id")
            if isinstance(call, str) and call:
                # A call key is only used for correlation. Never forward a raw tool payload.
                event["call_id"] = hashlib.sha256(call.encode()).hexdigest()
                if inner == "function_call_output":
                    event.update(role="tool", kind="result")
                elif payload.get("name") == "spawn_agent":
                    event.update(role="assistant", kind="delegate")
                else:
                    event.update(role="assistant", kind="call")
        elif outer == "event_msg" and inner in ("user_message", "agent_message"):
            event.update(kind="message", role="user" if inner == "user_message" else "assistant")
        elif outer in ("session_meta", "turn_context", "event_msg") or inner == "reasoning":
            event["kind"] = "message"
    except (TypeError, KeyError, ValueError, OverflowError, OSError, RecursionError):
        pass
    return event


TOKEN = re.compile(r"[a-zA-Z0-9._:/@-]{1,160}")
EXEC_CALLS = ("command_execution", "file_change", "mcp_tool_call", "collab_tool_call",
              "web_search", "tool_call")
EXEC_MESSAGES = ("agent_message", "hook_prompt", "sub_agent_activity", "function_call_output",
                 "error", "reasoning", "todo_list")


def normalize_exec(line, identity, position, scope, client_version, first):
    # These are observations only. Neither receipt order nor a CLI-supplied
    # wall clock establishes the effective time of an instruction or edit.
    meta = dict(client_version=client_version, event="unknown")
    event = dict(event_id=identity, position=position, role="system", kind="gap",
                 codex_exec_json=meta)
    try:
        record = json.loads(line)
    except (ValueError, RecursionError):
        record = None
    tag = record.get("type") if isinstance(record, dict) else None
    if first or tag == "thread.started":
        if not first or tag != "thread.started" or record.get("thread_id") != scope["thread"]:
            raise ValueError("expected one matching thread.started per exec capture")
    if tag in ("thread.started", "turn.started", "turn.completed", "turn.failed", "error"):
        meta["event"] = tag
        event["kind"] = "message"
        return event
    if tag not in ("item.started", "item.updated", "item.completed"):
        return event
    meta["event"] = tag
    item = record.get("item")
    if not isinstance(item, dict):
        return event
    key, kind = item.get("id"), item.get("type")
    if not isinstance(key, str) or not key or kind not in EXEC_CALLS + EXEC_MESSAGES:
        return event
    # item_0 etc. restart in every invocation. Use a distinct source per
    # capture and keep the same correlation key across a rotated prefix.
    key = [scope["root_thread"], scope["thread"], scope["source"], kind, key]
    event.update(operation=kind, call_id=hashlib.sha256(json.dumps(key).encode()).hexdigest())
    if kind == "collab_tool_call":
        receivers = item.get("receiver_thread_ids")
        if (item.get("sender_thread_id") != scope["thread"]
                or not isinstance(receivers, list) or len(receivers) > 256
                or not all(isinstance(t, str) and TOKEN.fullmatch(t) for t in receivers)):
            return event
        meta["receiver_thread_ids"] = receivers
        if item.get("tool") in ("spawn_agent", "wait", "send_input", "resume_agent", "close_agent"):
            meta["tool"] = item["tool"]
    elif kind == "tool_call" and item.get("tool") == "exec":
        meta["tool"] = "exec"
    elif kind == "file_change" and isinstance(item.get("changes"), list):
        meta["change_count"] = len(item["changes"])
    elif kind == "agent_message" and item.get("phase") in ("commentary", "final_answer"):
        meta["phase"] = item["phase"]
    elif kind == "sub_agent_activity" and item.get("kind") in ("completed", "interrupted", "interacted"):
        meta["activity"] = item["kind"]
    elif kind == "error" and item.get("severity") == "warning":
        meta["severity"] = "warning"
    if kind in EXEC_CALLS and item.get("status") in ("in_progress", "completed", "failed", "interrupted"):
        if ((tag == "item.started" and item["status"] != "in_progress")
                or (tag == "item.completed" and item["status"] == "in_progress")):
            return event
        meta["status"] = item["status"]
    if kind == "command_execution" and tag == "item.completed":
        code = item.get("exit_code")
        if code is not None and (type(code) is not int or not -(2**31) <= code < 2**31):
            return event
        meta["exit_code"] = code
    event["kind"] = "message"
    if kind == "agent_message":
        event["role"] = "assistant"
    if kind in EXEC_CALLS:
        if tag == "item.started":
            event.update(role="assistant", kind="delegate" if meta.get("tool") == "spawn_agent" else "call")
        elif tag == "item.completed":
            event.update(role="tool", kind="result")
    return event


def prepare(path, scope, after=0, guard=None, *, source_format="rollout", client_version=None):
    if path.is_symlink() or not path.is_file():
        raise ValueError("select a regular file")
    # A stable content chain distinguishes repeated identical records while
    # preserving the common prefix across file replacement and generation changes.
    origin = [scope["root_thread"], scope["thread"], scope["source"]]
    binding_scope = scope
    if client_version is not None and not TOKEN.fullmatch(client_version):
        raise ValueError("invalid client version")
    if source_format == "codex_exec_json":
        client_version = client_version or "unknown"
        origin.extend([source_format, client_version])
        binding_scope = dict(scope, source_format=source_format, client_version=client_version)
    elif source_format != "rollout":
        raise ValueError("unknown source format")
    elif client_version is not None:
        binding_scope = dict(scope, client_version=client_version)
    chain = hashlib.sha256(json.dumps(origin).encode()).hexdigest()
    binding = hashlib.sha256(json.dumps(binding_scope, sort_keys=True).encode()).hexdigest()
    events = []
    # Carry the last owner metadata across batches, including metadata late
    # in a fork. Keep the original guard shape when the version is unknown.
    version = client_version or "unknown"
    suffix = ""
    with path.open("rb") as stream:
        if after:
            if not guard or len(guard) < 128:
                raise ValueError("missing resume guard, restart this generation")
            suffix = guard[128:]
            if suffix:
                if source_format != "rollout" or not suffix.startswith("|") or not TOKEN.fullmatch(suffix[1:]):
                    raise ValueError("invalid rollout version in guard")
                version = suffix[1:]
            chain = guard[:64]
            if guard[64:128] != fingerprint(stream, after, binding + chain + suffix):
                raise ValueError("source changed, select a new generation")
        offset = after
        while len(events) < 256 and offset - after < 2 * LIMIT:
            line = stream.readline(LIMIT + 1)
            if len(line) > LIMIT:
                raise ValueError("record exceeds limit")
            if not line.endswith(b"\n"):
                break
            offset = stream.tell()
            chain = hashlib.sha256(bytes.fromhex(chain) + line).hexdigest()
            if source_format == "codex_exec_json":
                events.append(normalize_exec(line, chain, offset, scope, client_version,
                                             first=not after and not events))
            else:
                event = normalize(line, chain, offset, scope["thread"])
                recorded = event.get("rollout_client_version")
                if recorded and recorded != "unknown":
                    if client_version and client_version != recorded:
                        raise ValueError("client version conflicts with rollout metadata")
                    version = recorded
                event["rollout_client_version"] = version
                events.append(event)
        if source_format == "rollout" and version != "unknown":
            suffix = "|" + version
        return {"batch": dict(scope, events=events) if events else None,
                "after": offset, "guard": chain + fingerprint(stream, offset, binding + chain + suffix) + suffix,
                "incomplete_tail": bool(line and not line.endswith(b"\n"))}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    for name in ("project-root", "root-thread", "thread", "source", "generation"):
        parser.add_argument("--" + name, required=True)
    parser.add_argument("--parent-thread")
    parser.add_argument("--archive-id")
    parser.add_argument("--after", type=int, default=0)
    parser.add_argument("--guard")
    parser.add_argument("--format", choices=("rollout", "codex_exec_json"), default="rollout")
    parser.add_argument("--client-version", help="Producing Codex version, if recorded")
    args = vars(parser.parse_args())
    source_format, version = args.pop("format"), args.pop("client_version")
    path, after, guard = args.pop("path"), args.pop("after"), args.pop("guard")
    scope = {k: v for k, v in args.items() if v is not None}
    if (scope["thread"] == scope["root_thread"]) == ("parent_thread" in scope):
        parser.error("only child threads require a parent")
    try:
        print(json.dumps(prepare(path, scope, after, guard,
                                 source_format=source_format, client_version=version)))
    except (OSError, ValueError) as error:
        parser.exit(1, f"Cannot prepare batch: {error}\n")


if __name__ == "__main__":
    main()
