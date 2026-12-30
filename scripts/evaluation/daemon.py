"""One disposable single-repo Docdex process per measured pair of requests."""
from contextlib import contextmanager
import json
import os
import shutil
import socket
import subprocess
import sys
import time
from urllib.request import build_opener, ProxyHandler, Request
from urllib.error import HTTPError


def resident_bytes(process):
    """Current daemon working set, sampled outside the timed request."""
    if sys.platform == "linux":
        from pathlib import Path
        fields = Path(f"/proc/{process.pid}/statm").read_text().split()
        return int(fields[1]) * os.sysconf("SC_PAGE_SIZE")
    if os.name == "nt":
        import ctypes as c
        # PROCESS_MEMORY_COUNTERS has two DWORDs followed by eight SIZE_T values.
        counters = (c.c_uint32 * (2 + 8 * c.sizeof(c.c_size_t) // 4))()
        handle = c.c_void_p(int(process._handle))
        if c.windll.psapi.GetProcessMemoryInfo(handle, counters, c.sizeof(counters)):
            return c.c_size_t.from_buffer(counters, 8 + c.sizeof(c.c_size_t)).value
    return None


class Client:
    def __init__(self, base, repo):
        self.base = base
        self.repo = repo
        self.headers = {"Content-Type": "application/json", "Accept": "application/json, text/event-stream"}
        self.opener = build_opener(ProxyHandler({}))
        self.seq = 0

    def request(self, route, timeout, data=None):
        req = Request(self.base + route, data=data, headers=self.headers)
        with self.opener.open(req, timeout=timeout) as response:
            if "Mcp-Session-Id" in response.headers:
                self.headers["Mcp-Session-Id"] = response.headers["Mcp-Session-Id"]
            if route != "/healthz":
                return json.load(response)

    def rpc(self, method, params, timeout=10):
        self.seq += 1
        data = json.dumps(dict(jsonrpc="2.0", id=self.seq, method=method, params=params)).encode()
        response = self.request("/v1/mcp", timeout, data)
        if "error" in response or response.get("id") != self.seq:
            raise RuntimeError("MCP protocol error")
        return response["result"]

    def tool(self, name, args, timeout):
        result = self.rpc("tools/call", {"name": name, "arguments": {
            "project_root": self.repo.as_posix(), **args}}, timeout)
        if not isinstance(result, dict) or result.get("isError"):
            raise RuntimeError("MCP tool error")
        content = result.get("content")
        if (not isinstance(content, list) or not content or not isinstance(content[0], dict)
                or not isinstance(content[0].get("text"), str)):
            raise ValueError("MCP tool returned no text")
        return json.loads(content[0]["text"])


GENERATED_RANKING_MODES = ("off", "shadow", "on", "focused")


def build_info(client, allow_missing=False):
    try:
        info = client.request("/v1/build-info", 5)
    except HTTPError as error:
        # Upstream v0.2.103 predates this endpoint. Never invent a revision.
        if not allow_missing or error.code != 404:
            raise
        return dict(version=None, build_id=None, git_commit=None)
    return {key: info[key] for key in ("version", "build_id", "git_commit")}


@contextmanager
def serve(binary, repo, generated_ranking="off", *, state_root=None, library_sources=None,
          mcp_max_results=None, admin_token=None, pdf_python=None, tesseract=None,
          allow_missing_build_info=False, save_index=None, restore_index=None, search_timings=False,
          disable_mcp_routes=False):
    if generated_ranking is not None and generated_ranking not in GENERATED_RANKING_MODES:
        raise ValueError("invalid generated ranking mode")
    root = repo.parent if state_root is None else state_root
    state = root / "state"
    if save_index is not None or restore_index is not None:
        if state_root is None or library_sources or state.exists() or (
                save_index is not None and restore_index is not None):
            raise ValueError("snapshot requires a fresh isolated state and a single copy direction")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    base = f"http://127.0.0.1:{port}"
    config = root / "config.toml"
    config.write_text(
        f'[core]\nglobal_state_dir = "{(root / "global").as_posix()}"\n'
        '[llm]\nbase_url = "http://127.0.0.1:9"\ndefault_model = "unavailable"\n'
        '[llm.delegation]\nenabled = false\nauto_enable = false\n'
        '[personal_preferences]\nenabled = false\n[web]\nenabled = false\n',
        encoding="utf-8")
    keep = {"PATH", "SYSTEMROOT", "WINDIR", "TEMP", "TMP", "TMPDIR", "PATHEXT", "LANG", "LD_LIBRARY_PATH"}
    env = {k: v for k, v in os.environ.items() if k.upper() in keep}
    env.update(HOME=str(root), USERPROFILE=str(root), DOCDEX_CONFIG_PATH=str(config),
               DOCDEX_CLI_LOCAL="1", DOCDEX_WEB_ENABLED="0", DOCDEX_ENABLE_MEMORY="0",
               DOCDEX_PERSONAL_PREFERENCES_ENABLED="0", DOCDEX_HTTP_BASE_URL=base,
               DOCDEX_DAEMON_LOCK_PATH=str(root / "daemon.lock"), DOCDEX_BROWSER_AUTO_INSTALL="0",
               DOCDEX_WORKSPACE_METADATA="0")
    if generated_ranking is not None:
        env["DOCDEX_GENERATED_RANKING"] = generated_ranking
    if search_timings:
        env["DOCDEX_SEARCH_TIMINGS"] = "1"
    if disable_mcp_routes:
        env["DOCDEX_DISABLE_MCP_ROUTES"] = "1"
    if mcp_max_results is not None:
        env["DOCDEX_MCP_MAX_RESULTS"] = str(mcp_max_results)
    if pdf_python is not None:
        env["DOCDEX_PDF_PYTHON"] = str(pdf_python)
    if tesseract is not None:
        env["DOCDEX_TESSERACT"] = str(tesseract)
    if admin_token:
        with config.open("a", encoding="utf-8") as file:
            file.write("[auth.service_token]\nenabled = true\n")
        env["DOCDEX_ADMIN_SERVICE_TOKEN"] = admin_token
    args = ["--repo", str(repo), "--state-dir", str(state)]
    start = time.perf_counter()
    if restore_index is not None:
        shutil.copytree(restore_index, state)
    else:
        subprocess.run([binary, "index", *args], env=env, check=True,
                       timeout=1200 if state_root else 60, capture_output=True)
        if save_index is not None:
            # The indexer has exited and no server has opened this state yet.
            shutil.copytree(state, save_index)
    index_ms = (time.perf_counter() - start) * 1000
    if library_sources:
        subprocess.run([binary, "libs-ingest", *args, "--sources", str(library_sources)],
                       env=env, check=True, timeout=60, capture_output=True)
    process = subprocess.Popen(
        [binary, "serve", *args, "--host", "127.0.0.1", "--port", str(port),
         "--enable-mcp=true", "--enable-memory=false", "--secure-mode=false",
         "--mcp-ipc", "off", "--log", "warn"], env=env,
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0)
    try:
        client = Client(base, repo)
        client.process = process
        for _ in range(150):
            if process.poll() is not None:
                raise RuntimeError("temporary daemon exited")
            try:
                client.request("/healthz", 1)
                break
            except OSError:
                time.sleep(.1)
        else:
            raise TimeoutError("daemon startup")
        client.build = build_info(client, allow_missing_build_info)
        client.rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                   "clientInfo": {"name": "docdex-eval", "version": "1"}, "rootUri": repo.as_uri()})
        client.tools = {item["name"] for item in client.rpc("tools/list", {})["tools"]}
        client.index_ms = round(index_ms, 3)
        client.state_bytes = sum(p.stat().st_size for p in state.rglob("*") if p.is_file())
        yield client
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
