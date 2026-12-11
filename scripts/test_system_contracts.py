#!/usr/bin/env python3
"""Exercise the fork's public API/MCP contracts in disposable local state."""
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import tempfile
import time
import uuid
from urllib.request import Request, urlopen
from urllib.error import HTTPError

binary = Path(sys.argv[1]).resolve(strict=True)
with tempfile.TemporaryDirectory(prefix="docdex-system-contracts-") as directory:
    root = Path(directory)
    repo = root / "repo"
    repo.mkdir()
    (repo / "Example.ts").write_text("export function example() {}", encoding="utf-8")
    (repo / "Cargo.toml").write_text('[package]\nname="fixture"\n[dependencies]\nserde="1"\n', encoding="utf-8")
    state = root / "repo-state"
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    base = f"http://127.0.0.1:{port}"
    config = root / "config.toml"
    config.write_text(
        f'[core]\nglobal_state_dir = "{(root / "global").as_posix()}"\n'
        '[llm]\nbase_url = "http://127.0.0.1:9"\ndefault_model = "unavailable"\n'
        '[memory.profile]\nembedding_dim = 4\nembedding_model = "fixture"\n'
        '[personal_preferences]\nenabled = false\n[web]\nenabled = false\n',
        encoding="utf-8",
    )
    env = dict(os.environ, DOCDEX_CONFIG_PATH=str(config), DOCDEX_CLI_LOCAL="1",
               DOCDEX_WEB_ENABLED="0", DOCDEX_PERSONAL_PREFERENCES_ENABLED="0",
               DOCDEX_HTTP_BASE_URL=base, DOCDEX_DAEMON_LOCK_PATH=str(root / "daemon.lock"),
               DOCDEX_BROWSER_AUTO_INSTALL="0", DOCDEX_WORKSPACE_METADATA="0")
    indexed = subprocess.run([str(binary), "index", "--repo", str(repo), "--state-dir", str(state)],
                             env=env, capture_output=True, text=True, timeout=60)
    assert indexed.returncode == 0, indexed.stderr

    def request(path, payload=None, expected_status=200):
        data = None if payload is None else json.dumps(payload).encode()
        with urlopen(Request(base + path, data=data, headers={"Content-Type": "application/json"}), timeout=30) as response:
            assert response.status == expected_status, response.status
            return json.load(response)

    with (root / "server.log").open("w", encoding="utf-8") as log:
        process = subprocess.Popen(
            [str(binary), "serve", "--repo", str(repo), "--state-dir", str(state),
             "--host", "127.0.0.1", "--port", str(port), "--enable-mcp=true",
             "--enable-memory=false", "--secure-mode=false", "--mcp-ipc", "off", "--log", "warn"],
            env=env, stdout=log, stderr=log,
            creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0,
        )
        try:
            for _ in range(150):
                if process.poll() is not None:
                    raise RuntimeError((root / "server.log").read_text(encoding="utf-8"))
                try:
                    with urlopen(base + "/healthz", timeout=1) as response:
                        if response.status == 200:
                            break
                except OSError:
                    pass
                time.sleep(.1)
            else:
                raise TimeoutError("Temporary daemon failed to start")
            before_request = datetime.now(timezone.utc)
            with urlopen(base + "/v1/build-info", timeout=5) as response:
                assert response.status == 200
                assert response.headers.get_content_type() == "application/json"
                assert response.headers["Cache-Control"] == "no-store"
                info = json.load(response)
            version = subprocess.check_output([str(binary), "--version"], env=env, text=True).strip()
            assert version == "docdexd " + info["version"], info
            assert re.fullmatch(r"[a-f0-9]{40}|[a-f0-9]{64}|unavailable", info["git_commit"]), info
            assert uuid.UUID(info["build_id"]).version == 4, info
            started_at = datetime.fromisoformat(info["started_at"].replace("Z", "+00:00"))
            assert started_at.utcoffset() == timezone.utc.utcoffset(None) and started_at <= before_request
            assert request("/v1/build-info") == info
            if len(sys.argv) > 2:
                artifact = json.loads(Path(sys.argv[2]).read_text(encoding="utf-8-sig"))
                for field in ("version", "git_commit", "build_id"):
                    assert info[field] == artifact[field], (field, info, artifact)
            headers = {"Accept": "application/json, text/event-stream", "Content-Type": "application/json"}
            sequence = 0

            def rpc(method, params):
                global sequence
                sequence += 1
                body = json.dumps({"jsonrpc": "2.0", "id": sequence, "method": method, "params": params}).encode()
                with urlopen(Request(base + "/v1/mcp", data=body, headers=headers), timeout=30) as response:
                    session = response.headers.get("Mcp-Session-Id")
                    if session:
                        headers["Mcp-Session-Id"] = session
                    payload = json.load(response)
                assert "error" not in payload, payload
                return payload["result"]

            def tool(name, args):
                result = rpc("tools/call", {"name": name, "arguments": {"project_root": repo.as_posix(), **args}})
                assert not result.get("isError"), result
                return json.loads(result["content"][0]["text"])

            rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                              "clientInfo": {"name": "system-contracts", "version": "1.0"}, "rootUri": repo.as_uri()})
            before = tool("docdex_stats", {})
            assert before["index_size_bytes"] > 0 and before["symbols_size_bytes"] > 0, before
            assert before["repo_state_size_bytes"] >= before["index_size_bytes"] + before["symbols_size_bytes"], before

            started = tool("docdex_index", {})
            identifier = started["operation_id"]
            assert started["status"] in ("queued", "running", "completed"), started
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline:
                status = tool("docdex_index", {"operation_id": identifier})
                assert status["operation_id"] == identifier, status
                assert status["status"] != "failed", status
                if status["status"] == "completed":
                    break
                time.sleep(.05)
            else:
                raise TimeoutError("Asynchronous reindex did not finish")
            assert status["operation"]["processed_files"] >= 1, status

            http_started = request("/v1/index/rebuild", {"asynchronous": True}, expected_status=202)
            http_id = http_started["operation_id"]
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline:
                http_status = request("/v1/index/status?operation_id=" + http_id)
                assert http_status["reindex_job"]["status"] != "failed", http_status
                if http_status["reindex_job"]["status"] == "completed":
                    break
                time.sleep(.05)
            else:
                raise TimeoutError("HTTP async reindex did not finish")
            try:
                request("/v1/index/status?operation_id=unknown")
                raise AssertionError("Unknown job was accepted")
            except HTTPError as error:
                assert error.code == 404, error.code
            # Existing callers without the async flag still receive a completed rebuild.
            request("/v1/index/rebuild", {})

            # Seed only the disposable global profile; no installed profile is touched.
            for index in range(40):
                request("/v1/profile/add", {"agent_id": "contracts", "category": "constraint",
                        "content": f"Preference {index}: preserve authorization conditions. " + "Use clear and precise language. " * 4})
            full_before = tool("docdex_get_profile", {"agent_id": "contracts", "full": True})
            core = tool("docdex_get_profile", {"agent_id": "contracts", "max_tokens": 512})
            full_after = tool("docdex_get_profile", {"agent_id": "contracts", "full": True})
            assert full_before == full_after
            assert len(full_before["preferences"]) == 40
            assert core["selection"]["truncated"] and len(core["preferences"]) < 40, core
            assert len(json.dumps(core, separators=(",", ":"), ensure_ascii=False).encode()) <= 512 * 4, core
            matched = tool("docdex_get_profile", {"agent_id": "contracts", "query": "authorization", "max_tokens": 512})
            assert matched["preferences"], matched
            assert all(item in full_after["preferences"] for item in core["preferences"])
            print(json.dumps({"build_info": info, "stats": "passed", "async_reindex": "passed", "http_async_and_legacy": "passed", "processed_files": status["operation"]["processed_files"],
                              "profile_budget": "passed", "profile_before": 40, "profile_after": 40,
                              "core_preferences": len(core["preferences"]), "profile_query": "passed",
                              "isolation": "Disposable repository, config, global profile, state and TCP port"}, indent=2))
        finally:
            process.terminate()
            process.wait(timeout=15)
