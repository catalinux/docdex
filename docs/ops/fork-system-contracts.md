# Fork system contracts

The fork remains based on upstream 0.2.103. Vue files are indexed as text, and
JavaScript/TypeScript script blocks expose symbols and AST positions in the
original .vue source.

## Integration branch and local project

`catalinux` is the stable integration and default branch of `catalinux/docdex`.
It contains the complete Vue, system-fix and Windows/web-reading history.
The older feature branches remain available as historical checkpoints.

Start new work from `catalinux`, use `cata-work/` feature branches, and integrate
verified changes back into `catalinux`. The fork workflow builds and tests pushes
to this branch and publishes the Windows executable with source provenance.
Changing branch names does not replace the locally installed daemon; activate a
new executable only after its checks pass.

The local repository is `D:/work/docdex`. Add that folder as a separate Codex
project so its chats and repository operations are scoped independently from
Imopedia. Keep upstream `main` as the original release baseline.

## Web source constraints

Discovery, phrase cache hits, finalized-answer cache hits and fetched URLs honor
explicit `site:` and `-site:` constraints. Multiple positive sites are alternatives;
a path constraint permits that path and its descendants. Query simplification
preserves site constraints. Rejected relevance candidates are not backfilled to
make the response appear successful. An empty eligible discovery is unavailable.

Results without title/snippet metadata retain the existing URL-only behavior.
This does not guarantee semantic correctness; callers must still assess sources.

## Library documentation

Dependency discovery inventories manifests. A dependency manifest is not that
dependency's documentation and is not converted into an ingest source.
`libs fetch` ingests explicitly configured local documentation files. Existing
incorrect corpora need a separate, backed-up cleanup; upgrading alone does not
rewrite stored documents.

## Global profile retrieval

`docdex_get_profile` returns a bounded core by default: 2048 approximate tokens
and at most 32 complete preferences. `max_tokens` supports 256–16384 and
`max_items` 1–128. The budget counts serialized UTF-8 bytes divided by four;
it is an estimate, not model-specific tokenization. Oversized preferences are
omitted, never rewritten. Selection metadata reports omitted information.

Use `agent_id` plus `query` for relevant preferences, or `full: true` for an
explicit complete export. Full and query cannot be combined. Stored preferences
and the existing HTTP list/search/export contracts are unchanged.

## Storage metrics

`index_size_bytes` counts regular files under the index directory without source
watcher filters. `symbols_size_bytes` and `memory_size_bytes` include SQLite WAL
and SHM files. `repo_state_size_bytes` counts regular files in the repository's
state root. Values are snapshots and may change while indexing.

## Reindex jobs

A full MCP `docdex_index` returns immediately with `operation_id` and
`operation`. Poll the same tool with the same repository and `operation_id`,
without `paths`. File ingestion with `paths` remains synchronous.

HTTP callers can opt in using
`POST /v1/index/rebuild {"repo_id":"…","asynchronous":true}` (202).
Poll `GET /v1/index/status?repo_id=…&operation_id=…`. Omitting the flag retains
the existing synchronous response. Async rebuilds do not accept `libs_sources`.

A repository coalesces queued/running requests. Status is queued, running,
completed or failed, with processed-file count, timestamps and an optional error.
Only the latest operation per loaded indexer is retained; restart or repository
eviction loses job status. Unknown operation IDs fail rather than reporting
another operation's result. The indexing gate still serializes writes.

## Reproducible verification

Run Rust tests through `docdexd run-tests` with Cargo arguments for
`system_index_stats`, `system_reindex_job`, profile lifecycle and web relevance.
`python scripts/test_system_contracts.py PATH_TO_DOCDEXD` exercises public
API/MCP behavior with disposable repository, configuration, profile and state.
The fork workflow runs Linux regressions and Windows release executable probes,
then publishes the executable, SHA-256 and source commit metadata together.

## Windows locks and CLI discovery

Windows byte-range locks prevent other file handles from reading the locked
daemon metadata. The daemon keeps its OS lock authoritative and atomically
publishes an adjacent `.metadata.json` snapshot. Discovery falls back to that
snapshot only for a lock/permission read failure; legacy unlocked JSON lock
files remain readable. Tests verify metadata access, exclusive ownership and
replacement after release.

Browser installation compares contention against fs4's platform-specific error,
so Windows lock violation follows the bounded wait instead of failing
immediately. A lock is available again after its holder releases it.

Windows mcoda discovery resolves the installed executable/npm batch shim through
the existing which dependency, then uses std process argument handling. Timeout
fixtures use native Windows batch files and retain the Unix shell fixtures.

## Reading rendered public pages

Configure `[web.scraper].chrome_binary_path` to an available Chromium-compatible
browser when automatic discovery finds none. Headless rendering uses Docdex's
separate browser profile. A direct HTTP fallback cannot render JavaScript.

Search, HTTP web fetch and CLI web fetch share `extract_rendered_text`. When
article extraction yields fewer than 400 characters, the helper can use the
longer visible browser `innerText`; complete articles retain the focused
extraction. Hidden text and script contents are not used as the fallback.

A script-heavy page with sparse HTML alone is not evidence of an anti-bot
challenge. Challenge detection requires a short visible verification message
together with a known challenge mechanism. CAPTCHA and access controls are not
solved; existing status checks, outbound policy, cookie-wall handling and
cooldowns remain active.

Rendered text and phrase summaries use a new cache namespace. Old sparse
extractions remain stored but are not reused as fresh rendered content.

`python scripts/test_web_reading.py PATH_TO_DOCDEXD [HTTP_BASE_URL]` checks real
Vue documentation through a running Docdex API and its CLI. It requires the
configured browser and public network, and asserts the main article is present
rather than treating HTTP 200 as success. The full library suite runs on both
Linux and Windows in CI; the live site probe is separate from deterministic CI.

The Windows process-tree fixture protects its environment and allows a bounded
cold PowerShell startup; the five-second process-termination assertions are unchanged.
