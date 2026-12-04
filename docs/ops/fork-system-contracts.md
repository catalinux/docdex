# Fork system contracts

The fork remains based on upstream 0.2.103. Vue files are indexed as text, and
JavaScript/TypeScript script blocks expose symbols and AST positions in the
original .vue source.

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
