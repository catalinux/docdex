"""Build docdexd and record the successful Cargo invocation's identity beside it."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def main(args):
    build_env = {}
    binary = None
    command = ["cargo", "build", "--bin", "docdexd", "--message-format=json-render-diagnostics", *args]
    with subprocess.Popen(command, stdout=subprocess.PIPE, encoding="utf-8") as cargo:
        for line in cargo.stdout:
            event = json.loads(line)
            if event["reason"] == "build-script-executed":
                build_env[event["package_id"]] = dict(event["env"])
            elif event["reason"] == "compiler-artifact" and event.get("executable"):
                if event["target"]["name"] == "docdexd":
                    binary = Path(event["executable"])
                    package = event["package_id"]
        if cargo.wait():
            return cargo.returncode
    if binary is None:
        raise RuntimeError("Cargo did not report the docdexd executable")
    env = build_env[package]
    info = {"version": env["DOCDEX_BUILD_VERSION"], "git_commit": env["DOCDEX_GIT_COMMIT"],
            "build_id": env["DOCDEX_BUILD_ID"]}
    with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=binary.parent, delete=False) as output:
        json.dump(info, output, indent=2)
        output.write("\n")
    sidecar = binary.with_name("build-info.json")
    os.replace(output.name, sidecar)
    print(sidecar)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
