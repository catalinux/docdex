#!/usr/bin/env python3
"""Check real rendered-page content through a running Docdex API and its CLI."""
import json
import os
from pathlib import Path
import subprocess
import sys
from urllib.request import Request, urlopen

binary = str(Path(sys.argv[1]).resolve(strict=True))
base = sys.argv[2].rstrip("/") if len(sys.argv) > 2 else "http://127.0.0.1:28491"
url = "https://vuejs.org/guide/introduction.html"
body = json.dumps({"url": url}).encode()
with urlopen(Request(base + "/v1/web/fetch", data=body,
                     headers={"Content-Type": "application/json"}), timeout=45) as response:
    api = json.load(response)
env = dict(os.environ, DOCDEX_HTTP_BASE_URL=base, DOCDEX_CLI_LOCAL="0")
cli = subprocess.run([binary, "web-fetch", "--url", url], env=env,
                     capture_output=True, text=True, encoding="utf-8", timeout=45)
assert cli.returncode == 0, cli.stderr
cli_body = json.loads(cli.stdout)
for name, result in (("API", api), ("CLI", cli_body)):
    content = result["content"]
    assert result["status"] == 200, (name, result["status"])
    assert len(content) > 1000, (name, len(content), content[:100])
    assert "what is vue" in content.lower(), (name, "Missing main article")
    assert "javascript" in content.lower(), (name, "Missing rendered documentation")
print(json.dumps({"source": url, "api": "passed", "cli": "passed",
                  "api_text_length": len(api["content"]),
                  "cli_text_length": len(cli_body["content"]),
                  "evidence": "Live site through configured Chromium; public documentation, no challenge bypass"}, indent=2))
