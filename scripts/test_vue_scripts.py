"""Verify Vue scripts and mixed CSS/SCSS support through an isolated MCP server."""
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time
from urllib.request import Request, urlopen

binary = Path(sys.argv[1]).resolve(strict=True)
output = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
with tempfile.TemporaryDirectory(prefix="docdex-vue-mcp-") as directory:
    root = Path(directory)
    repo = root / "repo"
    repo.mkdir()
    state = root / "state"
    source = "<!-- <script>function commentFake() {}</script> -->\r\n<template>😀 vuemcpneedle {{ \"<script>\" }}</template>\r\n<script lang=\"ts\" data-label=\"é > x\">export function normal(): number { return 1; }</script>\r\n<script setup lang=\"ts\">\r\ninterface Props { name: string }\r\nconst count = 0;\r\nconst reset = () => { count; };\r\n</script>\r\n<style>.fake { content: \"function styleFake() {}\"; }</style>\r\n"
    (repo / "App.vue").write_text(source, encoding="utf-8", newline="")
    (repo / "TemplateOnly.vue").write_text("<template>hello</template>", encoding="utf-8")
    (repo / "Unsupported.vue").write_text("<script lang='coffee'>x = 1</script>", encoding="utf-8")
    navigation_source = (
        "<template>\r\n"
        '  <span title="é" class="request-detail-placeholder other" :class="dynamic"/>\r\n'
        "</template>\r\n"
        "<style scoped>.request-detail-placeholder { color: red; }</style>\r\n"
    )
    (repo / "Navigation.vue").write_text(navigation_source, encoding="utf-8", newline="")
    (repo / "navigation.css").write_text(
        ".request-detail-placeholder { --accent: red; }\n"
        ".other { color: green; }\n",
        encoding="utf-8",
    )
    (repo / "_request.scss").write_text(
        '/* .request-detail-placeholder { color: red; } */\n'
        '[data-value=".request-detail-placeholder"] { content: ".request-detail-placeholder"; }\n'
        ".msg--fsbo .request-detail-placeholder { color: blue; }\n"
        ".request-detail-placeholder--line { color: green; }\n"
        ".one .other { color: red; }\n"
        ".two .other { color: blue; }\n"
        "$accent: blue;\n"
        "@mixin themed($color: $accent) { color: $color; }\n"
        ".extra { @include themed; }\n"
        "@each $state in ready, waiting { .state-#{$state} { color: $accent; } }\n",
        encoding="utf-8",
    )
    env = dict(os.environ)
    env.update(
        DOCDEX_CLI_LOCAL="1", DOCDEX_WEB_ENABLED="0", DOCDEX_ENABLE_MEMORY="0",
        DOCDEX_PERSONAL_PREFERENCES_ENABLED="0", DOCDEX_STATE_DIR=str(state),
        DOCDEX_DAEMON_LOCK_PATH=str(root / "daemon.lock"),
    )
    indexed = subprocess.run(
        [str(binary), "index", "--repo", str(repo), "--state-dir", str(state)],
        env=env, capture_output=True, text=True, timeout=60,
    )
    assert indexed.returncode == 0, indexed.stderr
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    base = f"http://127.0.0.1:{port}"
    headers = {"Accept": "application/json, text/event-stream", "Content-Type": "application/json"}
    with (root / "server.log").open("w", encoding="utf-8") as log:
        process = subprocess.Popen(
            [str(binary), "serve", "--repo", str(repo), "--state-dir", str(state),
             "--host", "127.0.0.1", "--port", str(port), "--enable-mcp=true",
             "--enable-memory=false", "--mcp-ipc", "off", "--log", "warn"],
            env=env, stdout=log, stderr=log,
            creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0,
        )
        try:
            for attempt in range(100):
                if process.poll() is not None:
                    raise RuntimeError((root / "server.log").read_text(encoding="utf-8"))
                try:
                    with urlopen(base + "/healthz", timeout=1) as response:
                        if response.status == 200:
                            break
                except OSError:
                    pass
                time.sleep(0.1)
            else:
                raise TimeoutError("Isolated fork server failed to become healthy")

            def rpc(identifier, method, params):
                data = json.dumps({"jsonrpc": "2.0", "id": identifier,
                                   "method": method, "params": params}).encode()
                request = Request(base + "/v1/mcp", data=data, headers=headers)
                with urlopen(request, timeout=30) as response:
                    session = response.headers.get("Mcp-Session-Id")
                    if session:
                        headers["Mcp-Session-Id"] = session
                    payload = json.load(response)
                assert "error" not in payload, payload
                return payload["result"]

            initialized = rpc(1, "initialize", {
                "protocolVersion": "2025-03-26", "capabilities": {},
                "clientInfo": {"name": "vue-fork-check", "version": "1.0"},
                "rootUri": repo.as_uri(),
            })

            def tool(identifier, name, args):
                result = rpc(identifier, "tools/call", {
                    "name": name, "arguments": {"project_root": repo.as_posix(), **args},
                })
                assert not result.get("isError"), result
                return json.loads(result["content"][0]["text"])

            def at(identifier, needle):
                line = navigation_source.splitlines()[1]
                column = len(line[:line.index(needle)].encode("utf-8")) + 1
                return tool(identifier, "docdex_vue_class_definition", {
                    "path": "Navigation.vue", "line": 2, "column": column,
                })

            css_symbols = tool(23, "docdex_symbols", {"path": "navigation.css"})
            scss_symbols = tool(24, "docdex_symbols", {"path": "_request.scss"})
            assert css_symbols["outcome"]["status"] == "ok", css_symbols
            assert scss_symbols["outcome"]["status"] == "ok", scss_symbols
            css_by_name = {item["name"]: item for item in css_symbols["symbols"]}
            assert css_by_name[".request-detail-placeholder"]["kind"] == "selector", css_symbols
            assert css_by_name[".other"]["kind"] == "selector", css_symbols
            assert css_by_name["--accent"]["kind"] == "variable", css_symbols
            assert any(item["name"] == "request-detail-placeholder"
                       and item["kind"] == "scss_class_selector"
                       for item in scss_symbols["symbols"]), scss_symbols
            assert all(item["kind"] == "scss_class_selector"
                       for item in scss_symbols["symbols"]), scss_symbols
            css_ast = tool(25, "docdex_ast", {"path": "navigation.css", "max_nodes": 500})
            scss_ast = tool(26, "docdex_ast", {"path": "_request.scss", "max_nodes": 500})
            assert css_ast["language"] == "css" and css_ast["outcome"]["status"] == "ok", css_ast
            assert any(node["kind"] == "rule_set" for node in css_ast["nodes"]), css_ast
            assert scss_ast["language"] == "scss", scss_ast
            assert scss_ast["outcome"]["status"] == "ok", scss_ast
            for kind in ("mixin_statement", "include_statement", "interpolation"):
                assert any(node["kind"] == kind for node in scss_ast["nodes"]), scss_ast
                assert not any(node["kind"] == kind for node in css_ast["nodes"]), css_ast
            assert not any(node["kind"] == "ERROR" for node in scss_ast["nodes"]), scss_ast

            # Identical CSS class names must not add SCSS navigation candidates.
            definition = at(20, "request-detail-placeholder")
            assert definition["status"] == "resolved", definition
            assert definition["class"] == "request-detail-placeholder", definition
            assert definition["definitions"] == [{
                "path": "_request.scss",
                "range": {"start_line": 3, "start_col": 12, "end_line": 3, "end_col": 39},
                "selector": ".msg--fsbo .request-detail-placeholder",
            }], definition
            ambiguous = at(21, "other")
            assert ambiguous["status"] == "ambiguous", ambiguous
            assert [item["selector"] for item in ambiguous["definitions"]] == [
                ".one .other", ".two .other",
            ], ambiguous
            assert all(item["path"] == "_request.scss"
                       for item in ambiguous["definitions"]), ambiguous
            dynamic = at(22, "dynamic")
            assert dynamic["status"] == "no_class_at_position", dynamic

            search = tool(2, "docdex_search", {"query": "vuemcpneedle", "limit": 1})
            assert len(search["hits"]) == 1, search
            hit = search["hits"][0]
            assert hit["path"] == "App.vue" and hit["kind"] == "code", hit
            assert "vuemcpneedle" in hit["snippet"], hit
            symbols = tool(3, "docdex_symbols", {"path": "App.vue"})
            ast = tool(4, "docdex_ast", {"path": "App.vue", "max_nodes": 5000})
            assert symbols["outcome"]["status"] == "ok", symbols
            assert ast["outcome"]["status"] == "ok" and ast["language"] == "vue", ast
            by_name = {symbol["name"]: symbol for symbol in symbols["symbols"]}
            for name, kind, needle in (
                ("normal", "function", "function normal"),
                ("Props", "interface", "interface Props"),
                ("count", "variable", "count ="),
                ("reset", "function", "reset ="),
            ):
                symbol = by_name[name]
                assert symbol["kind"] == kind, symbol
                prefix = source[:source.index(needle)]
                line = prefix.count("\n") + 1
                col = len(prefix.rsplit("\n", 1)[-1].encode("utf-8")) + 1
                assert (symbol["range"]["start_line"], symbol["range"]["start_col"]) == (line, col), symbol
                assert symbol["symbol_id"].startswith(f"{symbols['repo_id']}:App.vue#{line}:{col}-"), symbol
            assert not {"commentFake", "styleFake"} & by_name.keys(), by_name
            nodes = ast["nodes"]
            ids = {node["id"] for node in nodes}
            assert len(ids) == len(nodes), ast
            assert sum(node.get("parent_id") is None for node in nodes) == 2, ast
            assert all(node.get("parent_id") is None or node["parent_id"] in ids for node in nodes), ast
            bad_symbols = tool(5, "docdex_symbols", {"path": "Unsupported.vue"})
            bad_ast = tool(6, "docdex_ast", {"path": "Unsupported.vue", "max_nodes": 5})
            assert bad_symbols["outcome"]["status"] == "failed", bad_symbols
            assert bad_ast["outcome"]["status"] == "failed", bad_ast
            template = tool(7, "docdex_ast", {"path": "TemplateOnly.vue", "max_nodes": 5})
            assert template["outcome"]["status"] == "ok" and template["nodes"] == [], template
            result = {
                "server": initialized["serverInfo"],
                "mcp_search": "passed",
                "css_scss_separation": "passed",
                "scss_ast_outcome": scss_ast["outcome"],
                "scss_ast_nodes": len(scss_ast["nodes"]),
                "vue_class_definition": definition,
                "matched_path": hit["path"],
                "kind": hit["kind"],
                "line_start": hit["line_start"],
                "line_end": hit["line_end"],
                "script_symbols": sorted(by_name),
                "ast_nodes": len(nodes),
                "symbols_outcome": symbols["outcome"],
                "ast_outcome": ast["outcome"],
                "isolation": "Temporary repository, state and TCP port; original daemon unchanged",
            }
            if output:
                output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
            print(json.dumps(result, indent=2))
        finally:
            process.terminate()
            process.wait(timeout=15)
