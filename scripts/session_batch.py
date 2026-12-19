"""Prepare one bounded, text-free MCP batch from an explicitly selected Codex rollout."""

import argparse
import hashlib
import json
import os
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


def normalize(line, identity, position):
    event = dict(event_id=identity, position=position, role="system", kind="gap")
    try:
        record = json.loads(line)
        if not isinstance(record, dict):
            return event
        timestamp = datetime.fromisoformat(record["timestamp"])
        if timestamp.tzinfo is None:
            return event
        event["effective_ms"] = int(timestamp.timestamp() * 1000)
        payload = record.get("payload")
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


def prepare(path, scope, after=0, guard=None):
    if path.is_symlink() or not path.is_file():
        raise ValueError("select a regular file")
    # A stable content chain distinguishes repeated identical records while
    # preserving the common prefix across file replacement and generation changes.
    origin = [scope["root_thread"], scope["thread"], scope["source"]]
    chain = hashlib.sha256(json.dumps(origin).encode()).hexdigest()
    binding = hashlib.sha256(json.dumps(scope, sort_keys=True).encode()).hexdigest()
    events = []
    with path.open("rb") as stream:
        if after:
            if not guard or len(guard) != 128:
                raise ValueError("missing resume guard, restart this generation")
            chain = guard[:64]
            if guard[64:] != fingerprint(stream, after, binding + chain):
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
            events.append(normalize(line, chain, offset))
        return {"batch": dict(scope, events=events) if events else None,
                "after": offset, "guard": chain + fingerprint(stream, offset, binding + chain),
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
    args = vars(parser.parse_args())
    path, after, guard = args.pop("path"), args.pop("after"), args.pop("guard")
    scope = {k: v for k, v in args.items() if v is not None}
    if (scope["thread"] == scope["root_thread"]) == ("parent_thread" in scope):
        parser.error("only child threads require a parent")
    try:
        print(json.dumps(prepare(path, scope, after, guard)))
    except (OSError, ValueError) as error:
        parser.exit(1, f"Cannot prepare batch: {error}\n")


if __name__ == "__main__":
    main()
