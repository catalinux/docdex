#!/usr/bin/env python3
"""Exercise Vue text indexing through a built Docdex CLI in isolated temp state."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def main():
    binary = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="docdex-vue-") as directory:
        root = Path(directory)
        repo = root / "repo"
        state = root / "state"
        (repo / "src").mkdir(parents=True)
        (repo / "node_modules").mkdir()
        (repo / ".docdexignore").write_text("src/Hidden.vue\n", encoding="utf-8")
        component = repo / "src" / "App.vue"
        source = (
            "<template>\n  <h1>vuetemplateneedle</h1>\n</template>\n"
            '<script setup lang="ts">\nconst message = "vuescriptneedle";\n'
            "</script>\n<style scoped>\n.vuestyleneedle { color: red; }\n</style>\n"
        )
        component.write_text(source, encoding="utf-8")
        (repo / "src" / "Upper.VUE").write_text(
            "<template>vueupperneedle</template>\n", encoding="utf-8"
        )
        (repo / "src" / "Hidden.vue").write_text(
            "<template>vueignoredneedle</template>\n", encoding="utf-8"
        )
        (repo / "node_modules" / "Dependency.vue").write_text(
            "<template>vuevendorneedle</template>\n", encoding="utf-8"
        )
        (repo / "src" / "control.ts").write_text(
            'export const value = "typescriptcontrolneedle";\n', encoding="utf-8"
        )
        env = dict(os.environ)
        env.update(
            DOCDEX_CLI_LOCAL="1",
            DOCDEX_WEB_ENABLED="0",
            DOCDEX_ENABLE_MEMORY="0",
            DOCDEX_ENABLE_MCP="0",
            DOCDEX_STATE_DIR=str(state),
        )

        def run(command, *args):
            result = subprocess.run(
                [str(binary), command, "--repo", str(repo), "--state-dir", str(state), *args],
                cwd=repo,
                env=env,
                capture_output=True,
                text=True,
                encoding="utf-8",
                timeout=60,
            )
            if result.returncode:
                raise RuntimeError(
                    f"{command} failed ({result.returncode})\n"
                    f"{result.stdout}\n{result.stderr}"
                )
            return result.stdout

        def hits(token):
            return json.loads(run("search", "--query", token, "--include-libs", "false"))["hits"]

        def check_hit(token, path, contents):
            found = hits(token)
            assert len(found) == 1, (token, found)
            hit = found[0]
            assert hit["path"] == path and hit["doc_id"] == path, hit
            assert hit["kind"] == "code" and hit["doc_type"] == "code", hit
            start, end = hit["line_start"], hit["line_end"]
            assert 1 <= start <= end <= len(contents.splitlines()), hit
            window = "\n".join(contents.splitlines()[start - 1:end])
            assert token in window and token in hit["snippet"], hit

        run("index")
        check_hit(
            "typescriptcontrolneedle", "src/control.ts",
            (repo / "src" / "control.ts").read_text(encoding="utf-8"),
        )
        for token in ("vuetemplateneedle", "vuescriptneedle", "vuestyleneedle"):
            check_hit(token, "src/App.vue", source)
        check_hit(
            "vueupperneedle", "src/Upper.VUE",
            (repo / "src" / "Upper.VUE").read_text(encoding="utf-8"),
        )
        assert not hits("vueignoredneedle"), "docdexignore was bypassed"
        assert not hits("vuevendorneedle"), "node_modules was indexed"

        # Exercise the same incremental ingestion entry point used by file updates.
        updated = source.replace("vuescriptneedle", "vueupdatedneedle")
        component.write_text(updated, encoding="utf-8")
        run("ingest", "--file", str(component))
        check_hit("vueupdatedneedle", "src/App.vue", updated)
        assert not hits("vuescriptneedle"), "stale Vue contents remained searchable"

        added = repo / "src" / "Added.vue"
        added_source = "<template>vueaddedneedle</template>\n"
        added.write_text(added_source, encoding="utf-8")
        run("ingest", "--file", str(added))
        check_hit("vueaddedneedle", "src/Added.vue", added_source)
    print("PASS: Vue template/script/style search, source lines, ignores, and incremental updates")


if __name__ == "__main__":
    main()
