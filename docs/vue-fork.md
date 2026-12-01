# Vue text indexing in this fork

Branch: codex/vue-indexing-windows, based on upstream Docdex 0.2.103

This patch indexes .vue single-file components as code. Search includes the original
template, script and style contents, preserving source paths and line numbers.
The existing ignore rules, full indexing and incremental ingestion also apply.

Vue symbols, AST and outgoing dependency extraction remain unsupported.
An empty Vue impact graph must not be interpreted as proof that no dependencies exist.

## Build and verification

The **Vue indexing and Windows build** workflow runs on branch pushes or manually
through GitHub Actions. It uses GitHub-hosted runners and does not publish to npm,
deploy a server or require the upstream author's private runners.

The Linux job runs indexer and relevant HTTP regression tests. Both jobs run the Vue
CLI regression test against their built binary. The Windows job uploads:

- docdexd.exe
- docdexd.exe.sha256
- build-info.json, recording the exact source commit

Download the docdexd-vue-win32-x64-<commit> artifact from a successful workflow run.
Keep the build metadata with the executable: the package version remains 0.2.103,
so --version alone does not distinguish this fork from the official release.

For local verification with an already built binary:

~~~powershell
python scripts/test_vue_search.py C:\path\to\docdexd.exe
~~~

The test uses disposable repositories and isolated state; it does not replace or
restart the installed daemon.

## Local use

Keep the official executable and its install metadata as a rollback option.
Stop the existing daemon before starting the fork on the same address.
Codex can continue using http://127.0.0.1:28491/v1/mcp.

Existing repositories need a full reindex after switching to this build, so previously
excluded Vue files enter the index. The official npm installer and its startup
registration still manage the official installation; updating npm does not rebuild
this branch or reliably select the fork executable.

Keep startup explicitly pointed at the fork when adopting it. To update the fork,
merge upstream changes into this branch and let the workflow rebuild and reverify it.
