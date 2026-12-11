# Vue support in this fork

Branch: codex/vue-indexing-windows, based on upstream Docdex 0.2.103

Vue single-file components are indexed as code with their original paths and source
lines. Text search includes template, script and style contents.

## Script symbols and AST

Inline top-level script and script setup blocks are parsed with the existing
JavaScript/TypeScript grammars. Template interpolation text is masked only for
block delimiting, preserving byte offsets; scripts are parsed from original source.
The default language is JavaScript; lang values js,
javascript, ts and typescript are supported.

Symbols include functions, classes and TypeScript types, plus Vue script variable
bindings and functions assigned to variables. Destructuring bindings are included.
Source coordinates retain the existing contract: one-based lines and UTF-8 byte
columns in the original .vue file. Symbol IDs use the original file and coordinates.

An AST contains a program root for each script block, unique node IDs and valid
parent references across the resulting forest. The existing 50,000-node storage
limit applies to the whole file, including both blocks.

Template and style structural analysis, JSX/TSX script languages and outgoing Vue
import/dependency extraction are outside this change. External script src, other
script languages and non-JavaScript script types produce explicit failed outcomes;
their contents remain searchable. A template-only component has successful empty
script results. JS/TS parsing remains best effort, matching other Docdex languages.

## Build and verification

The **Vue indexing and Windows build** workflow runs on branch pushes. It uses
GitHub-hosted runners and does not publish to npm or deploy a server.

Linux runs indexer, symbol, parser-version, AST and relevant HTTP regressions.
Both Linux and Windows run native CLI text-search and MCP script-analysis checks.
The Windows artifact contains docdexd.exe, its SHA-256 checksum and build-info.json
recording the exact source commit and artifact build ID. Compare its `build_id`
with `GET /v1/build-info` after installing the executable.

The package version remains 0.2.103. Keep the build metadata with the executable:
--version alone does not distinguish this fork from the official release.

~~~powershell
python scripts/test_vue_search.py C:\path\to\docdexd.exe
python scripts/test_vue_scripts.py C:\path\to\docdexd.exe
~~~

Both scripts use disposable repositories and isolated state without replacing or
restarting the installed daemon.

## Local use and updates

Keep the previous binary, install metadata and startup runner for rollback. Stop
the existing daemon before activating another build on the same address.
Codex can continue using http://127.0.0.1:28491/v1/mcp.

Reindex existing repositories after activation. Parser metadata includes the HTML
grammar and Vue script-extractor versions, invalidating earlier skipped results.
Check that indexing has finished and requires_reindex is false before relying on
structural results.

The official npm installer can replace the selected binary and startup runner.
To update this fork, merge upstream changes into the branch, rebuild, verify the
artifact and explicitly activate its recorded commit.
