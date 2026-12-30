# Docdex HTTP API

Docdex exposes a local HTTP server (default `127.0.0.1:28491`). Use it directly or through MCP.

## Base URL and auth

- Default base URL: `http://127.0.0.1:28491`
- Secure mode is on by default for non-loopback binds.
- If `--auth-token` is set, include `Authorization: Bearer <token>`.

## IPC transport (local)

Docdex can serve the same HTTP endpoints over local IPC (Unix domain socket or Windows named pipe).
Use the `/v1/mcp` JSON-RPC endpoint over IPC with the same request/response payloads as HTTP.
HTTP/SSE (`/v1/mcp/sse`) remains available over TCP.

## Repo scoping

Docdex can run in two modes:

- Per-repo daemon: `repo_id` is optional but must match the daemon repo when provided.
- Singleton daemon: mount repos with `POST /v1/initialize` and pass `repo_id` on later requests. If the daemon starts without a default repo or has more than one repo mounted, `repo_id` becomes required for all repo-scoped endpoints.

Repo selection rules:

- `repo_id` can be sent in the query/body or in the header `x-docdex-repo-id`.
- MCP initialize over `/sse` + `/v1/mcp/message` must include `rootUri` when multiple repos are active.
- MCP SSE sessions bind to the repo and reuse it for subsequent tool calls.
- `/v1/mcp` requests can override the bound repo using `project_root`/`repo_path`.

## Common headers

- `Authorization: Bearer <token>`
- `x-docdex-repo-id: <sha256>`
- `x-docdex-agent-id: <agent>`

## Health and metrics

- `GET /healthz` - basic health check.
- `GET /metrics` - Prometheus counters and timers.
- `GET /v1/telemetry/delegation` - delegation savings telemetry (repo-scoped by default; add `?all=true` for daemon-global totals across all mounted repos).
- `GET /v1/gates/status` - quality gate summary.
- `GET /v1/llm/diagnostics?refresh=false` - local LLM/delegation library diagnostics; omit `refresh=false` to refresh stale cache before returning.
- `POST /v1/llm/diagnostics` - same response as GET; JSON body accepts `{ "refresh": false }`.

## Repo lifecycle

### Initialize

`POST /v1/initialize`

Request body:
```json
{ "rootUri": "file:///path/to/repo" }
```

Behavior:
- Validates repo context.
- Mounts the repo in singleton mode.
- Triggers background indexing if needed.

Response:
```json
{ "repo_id": "<sha256>", "status": "ready|indexing", "repo_root": "/path" }
```

## Search and snippets

### Search

`GET /search`

Query params:
- `q` (required)
- `limit`
- `snippets`
- `max_tokens`
- `include_libs`
- `check_worktree` (default `false`, compare eligible worktree file metadata to the search generation)
- `force_web`
- `async_web`
- `skip_local_search`
- `no_cache`
- `max_web_results`
- `llm_filter_local_results`
- `diff_mode`, `diff_base`, `diff_head`, `diff_path`
- `dag_session_id`
- `repo_id`

Example:
```bash
curl "http://127.0.0.1:28491/search?q=payment%20retry&limit=5"
```

Notes:
- `async_web=true` (default) returns local hits immediately and defers web discovery in the background; `web_discovery.status` returns `skipped` with reason `async_deferred`.
- If the index is missing or still building, `/search` returns HTTP 202 with `indexing_in_progress` and a `status_url` to poll.

Header:
- `x-docdex-dag-session` (optional)


### Capabilities

`GET /v1/capabilities`

Returns the optional-feature capability contract and bounded limits for retrieval enhancements.

Response fields include:
- `contract_version`
- retrieval feature flags (`score_breakdown`, `rerank`, `snippet_provenance`, `retrieval_explanation`, `selection_reasons`, `batch_search`)
- MCP/HTTP feature flags
- limit values (`rerank_max_candidates`, `batch_search_max_queries`, `explanation_max_chars`)

### CSV and TSV search

The repository index reads UTF-8 `.csv` (comma) and `.tsv` (tab) files, including
an optional UTF-8 BOM. The first nonblank record is the header. Each subsequent
record is searched independently. Quoted delimiters, doubled quotes and embedded
newlines are supported. Existing ignore rules apply. Reindex existing repositories
if the new formats have not been picked up by reconciliation.

HTTP and MCP search (including batch search) return a separate hit for each
matching record. For example, a table with header `id,year` and row `007,1895`
can return this subset of a hit:

```json
{
  "path": "catalog.csv",
  "doc_id": "catalog.csv@row-1-2-2",
  "snippet": "007,1895",
  "provenance": {
    "anchor_kind": "table_row",
    "record_number": 1,
    "line_start": 2,
    "line_end": 2,
    "headers": ["id", "year"],
    "fields": {"id": "007", "year": "1895"}
  }
}
```

Record numbers start at 1 after the header. Physical lines are one-based and
inclusive. Use the opaque `doc_id` with `/snippet` for the indexed record, or
`path` and the line range with HTTP `/v1/open` or MCP `docdex_open` for the source.
For long rows, search and `/snippet?q=...` use a bounded excerpt around the
matched text when available. The line range still identifies the whole record.
Positions can change after edits. Use explicit `AND` to require both terms in a single record,
for example `007 AND 1895`. Matches on the header itself use the file's own
document ID. File listings count each table once.

Values stay strings. Empty or duplicate column names and unequal record widths
produce positional `values` alongside `headers` instead of a lossy map. Structured
cells are omitted when snippets are disabled, the record snippet is truncated,
or the header exceeds the metadata budget. Content verification applies to the
whole source file. It makes no claim about the accuracy of individual entries.

For `POST /v1/admin/repos/:repo_id/documents/ingest`, each processed item
includes the indexer's `decision` and `reason`. An unsupported extension yields
`indexed: false`, `decision: "exclude"` and `reason.code: "unsupported_extension"`.
The batch count includes excluded items. Ingestion errors still fail the request.

### Repository document relationships

Create `.docdex/documents.toml` in a repository to connect indexed notes and
CSV/TSV records to local originals. Here is a manifest for a synthetic archive.

```toml
version = 1

[[documents]]
reference = "VL-FD-00021-149-018"
year = 1895

[[documents.assets]]
path = "1895/record_IDX.txt"
role = "index_text"
stage = "raw_index"
pages = [{ path = "1895/scan.pdf", number = 7, label = "7r" }]

[[documents.assets]]
path = "1895/scan.pdf"
role = "scan"

[[documents.assets]]
path = "1895/research.md"
role = "research_note"
stage = "evaluated_evidence"

[[documents]]
reference = "VL-FD-00021-149-018"
year = 1912
assets = [{ path = "1912/scan.pdf", role = "scan" }]

[[tables]]
path = "catalog.tsv"
reference_column = "cota"
year_column = "an"
role = "catalog"
stage = "raw_index"
page = { column = "pagina", target_role = "scan" }
```

Docdex groups assets by the exact `reference` and numeric `year`. Roles are
labels chosen by the repository. The optional `stage` labels declared evidence
as `raw_index`, `extracted_text`, `evaluated_evidence`, or `accepted_fact`.
Docdex uses the declared label and makes no judgment about the evidence.

Asset paths are repository-relative. A page reference points to an asset of
the same document, with a one-based physical page number and optional printed
label. A table binding uses the named columns to resolve each record. Its
optional `page` binding applies when the record has a positive page number
and the matched document has exactly one asset with the target role. An
absent or ambiguous column leaves that reference unresolved.

HTTP and MCP lexical search, including batch search, return associations in
`hits[].provenance.document_links.matches`. HTTP exact-path search also returns
associations for matching indexed JSON, YAML, TXT, and Markdown (`.md` and
`.markdown`) assets. Each match gives the identity, the
source role and stage, the source page references, and the related assets.
This enriches existing search hits. Open the relative asset path in your
local viewer to inspect the cited page. Asset visibility follows repository
path exclusions and ignore rules. Paths resolving outside the repository are
excluded. Responses cap each hit at eight matches, each match at 64 assets,
and each page list at 64 entries. The associated `*_truncated` flags indicate
additional entries. The catalog is read when searching, so metadata edits
and LFS hydration are visible without rebuilding the catalog.

Availability distinguishes `available`, `missing`, `unavailable`,
`lfs_pointer`, and `invalid_lfs_pointer`. A valid Git LFS pointer, including
one with a legacy Git LFS version URL, exposes its declared SHA-256 `oid` and
original `size_bytes`. A recognizable pointer with a damaged version line
reports `invalid_lfs_pointer`. Docdex reads pointer
metadata locally without downloading the blob. An otherwise indexable LFS
placeholder can have a path entry, with its pointer text excluded from search.
`available` means the file is present locally. Reindex an older index to
remove pointer text that was indexed before this support was introduced.

The manifest is optional and limited to 2 MiB. Invalid manifests leave lexical
search available and generate a local daemon warning. Relationships are omitted
from encrypted snapshot searches and when the response suppresses snippets.

### Extract PDF page text

Use HTTP `POST /v1/documents/pdf-text` or MCP `docdex_pdf_text` to read text
from an eligible PDF in a plaintext repository checkout. Both accept the same
page options. HTTP accepts the standard repository header or `repo_id` in the
body. MCP uses the bound repository or a `project_root` argument.

```json
{ "path": "1895/scan.pdf", "pages": [7], "ocr": true, "language": "ron+eng" }
```

Use a repository-relative `path` and up to eight distinct, one-based physical
page numbers. Omit `pages` to read page 1. The response preserves the order
of the requested pages and identifies the original by its relative path and
SHA-256. A request outside the document's page range fails as a whole.

```json
{
  "path": "1895/scan.pdf",
  "source_sha256": "<hexadecimal SHA-256>",
  "page_count": 41,
  "pages": [
    { "page": 7, "text": "…", "method": "ocr", "status": "extracted", "stage": "extracted_text", "truncated": false }
  ]
}
```

Each extracted page has stage `extracted_text`. Evidence evaluation is a
separate step. A page with no extracted text reports `status: "no_text"`. With
`ocr: true`, Docdex rasterizes only requested pages that have no native text
and runs Tesseract locally. Native text takes precedence on pages with a text
layer. OCR language defaults to `eng`. Use installed language codes such as
`ron+eng`.

The daemon needs Python 3 with [PyMuPDF](https://pymupdf.readthedocs.io/en/latest/installation.html).
For OCR, install [Tesseract and the desired language files](https://tesseract-ocr.github.io/tessdoc/Installation.html).
Executables can be found on the daemon's absolute `PATH` entries or supplied
as absolute paths with `DOCDEX_PDF_PYTHON` and `DOCDEX_TESSERACT`. Set these in
the daemon environment and install PyMuPDF in the selected Python environment.
For a virtual environment, use its interpreter path and keep it outside the
repository checkout.

Docdex reads a private temporary copy of the local PDF. On Unix, the workspace
is created with owner-only permissions (`0700`). The original, rendered pages
and text stay on the machine. The operation returns its output directly and is
separate from lexical indexing. Limits are 128 MiB per source PDF, 16,384
characters per page, two simultaneous extraction jobs and 90 seconds of local
processing. A job keeps its slot until it finishes, even if its client
disconnects. A page shortened to the output limit sets `truncated: true`.

### Selection and freshness

When `selection_reasons` is enabled, HTTP and MCP expose optional fields on search hits.

- `provenance.initial_rank` is the first known one-based position in the originating candidate list. `provenance.rank` is the position in the returned list.
- `retrieval_explanation.reason` identifies the main selection signal. Values include `lexical`, `symbol`, `ast`, `library`, `exact_path`, `trace`, `alias` and `rerank`. The `signals` array retains secondary signals and score changes.
- `meta.query.intent` classifies the query. `meta.query.omissions` contains nonzero counters by stage, including `stale_content` and `token_budget`. `window_overflow_observed` is an indicator that another candidate existed. Counters do not estimate the number of matches outside the search window.
- `meta.query.generation` identifies the repository snapshot. A partial generation means that the index layers could not be confirmed as a coherent set. Retry after indexing completes for a consistent result. The generation is also available on index status and MCP `docdex_stats`. Git revision and dirty state are observations at publication and can be null.

Freshness and content verification are available in HTTP search, MCP `docdex_search` (including `compact`) and the per-query results of HTTP and MCP batch search. A web-only HTTP request with `skip_local_search=true` has no local query generation or freshness observation.

| Field | How to interpret it |
| --- | --- |
| `meta.query.freshness.head` | `same` and `different` compare the published revision with the observed HEAD SHA. `different` covers any distinct SHA, including a commit that changed only Git metadata. `unknown` means the comparison is unavailable. The reason distinguishes an unavailable Git directory, a failed or timed-out HEAD read, a missing published revision, or an encrypted snapshot. |
| `meta.query.freshness.worktree` | `metadata_match` means the metadata collected during the scan matched the eligible paths, sizes and modification times recorded for `generation_id`. `observed_at_epoch_ms` records when the scan finished. `changes_detected` means these metadata differed. `unknown` means there is no usable comparison. This can occur with no recent observation, a partial or changed generation, an encrypted snapshot, or a failed check. |
| `hits[].content_verification` | `verified` means the indexed body matched the file bytes during the search for a stable generation. `unverified` comes with a reason such as `missing_stamp`, `encrypted_snapshot`, `library_snapshot` or `partial_generation`. A candidate that fails the existing content check can be omitted from the results. |

HEAD observations and failures are shared across concurrent searches for the same repo and cached for five seconds. The HEAD probe has a 500 ms timeout. The worktree observation is cached for five seconds per generation. Request the scan explicitly with `/search?q=needle&check_worktree=true` or MCP `docdex_search` arguments `{"query":"needle","compact":true,"check_worktree":true}`. Batch searches and default searches reuse a recent worktree observation when available.

For example, `head.status: different` can accompany `content_verification.status: verified` after a commit with the same file bytes already indexed. An equal-size, same-mtime edit can produce `worktree.status: metadata_match` while the old hit is omitted and `meta.query.omissions.stale_content` increases. Use the per-hit result for claims about a returned document and the repository observations for claims about the search scope.

This excerpt can come from either a compact MCP response or an HTTP response for the same query. The repo has no usable Git HEAD, and an eligible file changed without a size or mtime change.

```json
{
  "hits": [],
  "meta": {
    "query": {
      "generation": {"id": "index-generation-id", "revision": null, "partial": false},
      "freshness": {
        "head": {"status": "unknown", "revision": null, "observed_at_epoch_ms": 1700000000000, "reason": "git_directory_unavailable"},
        "worktree": {"status": "metadata_match", "generation_id": "index-generation-id", "observed_at_epoch_ms": 1700000000001}
      },
      "omissions": {"stale_content": 1}
    }
  }
}
```

Existing clients can ignore these additions. Clients sending older hits for reranking may omit the extra fields.

### Rerank

`POST /v1/search/rerank`

Request body:
```json
{
  "query": "capabilities",
  "candidates": [
    {
      "doc_id": "docs/usage.md",
      "snippet": "..."
    }
  ],
  "limit": 5,
  "repo_id": "<required in multi-repo mode>"
}
```

Response fields:
- `hits`
- `returned_count`
- `input_count`
- `limit`
- `truncated`

Reranking accepts caller-supplied hits. Their content verification is `unverified` with reason `not_checked` in the rerank response.

Notes:
- `candidates` is required and must be non-empty.
- Candidate input is deterministically truncated to the runtime maximum (`rerank_max_candidates` from `/v1/capabilities`).

### Batch search

`POST /v1/search/batch`

Request body:
```json
{
  "queries": ["auth flow", "retry policy"],
  "limit": 8,
  "include_libs": true,
  "repo_id": "<optional>"
}
```

Response fields:
- `results` (per-query search responses)
- `query_count`
- `effective_query_count`
- `limit`
- `truncated`

Notes:
- `queries` is required and must include at least one non-empty value.
- Query lists are deterministically truncated to the runtime maximum (`batch_search_max_queries` from `/v1/capabilities`).

### Snippet

`GET /snippet/:doc_id`

Query params:
- `window`
- `q`
- `text_only`
- `max_tokens`

### Open file slice

`GET /v1/open`
`POST /v1/open`

Query params or JSON body:
- `path` (repo-relative; `file` is accepted as an alias)
- `start_line` / `end_line`
- `head`
- `clamp`
- `repo_id`

Response fields:
- `path`
- `start_line`
- `end_line`
- `total_lines`
- `content`
- `repo_root`
- `project_root`

Notes:
- Paths must stay inside the selected repo and response content is capped at 10 MiB.
- Encrypted repos reject full-file open unless `repo_encryption.full_file_open_enabled` is enabled; use `/search` and `/snippet/:doc_id` for encrypted deployments by default.

## Chat

`POST /v1/chat/completions`

OpenAI-compatible chat with Docdex context.

Request body:
```json
{
  "model": "fake-model",
  "messages": [{ "role": "user", "content": "Where is the retry logic?" }],
  "docdex": {
    "agent_id": "agent-1",
    "limit": 6,
    "compress_results": false,
    "skip_local_search": false,
    "force_web": false,
    "include_libs": true,
    "max_web_results": 8,
    "llm_filter_local_results": false,
    "no_cache": false,
    "dag_session_id": "session-123",
    "diff": { "mode": "head" }
  }
}
```

Notes:
- `x-docdex-agent-id` overrides `docdex.agent_id`.
- `x-docdex-dag-session` overrides `docdex.dag_session_id`.
- Non-streaming responses can include `reasoning_trace` with `behavioral_truth` and `technical_truth`.

### Exact response budgets

Use `docdex.token_budget` with `docdex.compress_results: true` to return a
budgeted packet of local search fragments. For example:

```json
{
  "messages": [{ "role": "user", "content": "Where is the retry logic?" }],
  "docdex": {
    "compress_results": true,
    "max_web_results": 0,
    "token_budget": 2000,
    "strict": true,
    "counter": "cl100k_base"
  }
}
```

| Field | Contract |
| --- | --- |
| `docdex.token_budget` | Optional nonnegative integer. Limits the complete successful response body in the units of `counter`; zero is accepted as input but cannot fit the mandatory envelope. Requires `compress_results: true`. |
| `docdex.counter` | Exact counter from the table below. Defaults to `utf8_bytes` when a budget is supplied and `strict` is false. |
| `docdex.strict` | Defaults to false. With a budget, true requires an explicit supported counter; no estimated counter is substituted. |

| Counter | Exact unit |
| --- | --- |
| `utf8_bytes` | UTF-8 bytes of the serialized response. |
| `unicode_scalars` | Unicode scalar values of the serialized response. |
| `cl100k_base` | Ordinary BPE tokens using the real cl100k_base encoding from pinned `tiktoken-rs` 0.12.1. |
| `o200k_base` | Ordinary BPE tokens using the real o200k_base encoding from pinned `tiktoken-rs` 0.12.1. |

Byte and scalar counts do not represent a model's BPE token count. Both BPE
vocabularies are included locally; counting requires no model or network call.
Without `token_budget`, the existing compressed or generated response format is
retained, and `strict`/`counter` do not activate budgeting.

For `stream: false`, the limit covers the entire serialized OpenAI-compatible
JSON response, including the escaped packet in `choices[0].message.content`,
metadata and `usage`. For `stream: true`, it covers the concatenation of all
serialized SSE frames, including frame metadata and `data: [DONE]\n\n`.
HTTP headers are excluded. The response is prepared before delivery; SSE frames
are serialized into a complete body rather than emitted during model generation.

The packet contains `budget`, `evidence` and `dropped`. Overlapping fragments of
the same document with matching source lines are merged and ordered stably.
Budget fitting preserves complete lines and UTF-8 boundaries. Evidence includes
`path`, `text`, `truncated` and, when its source coordinates are valid, an inclusive
`lines` range. `dropped` counts merged windows omitted entirely. A fitting packet
may have no evidence if individual source lines cannot fit; selection does not
guarantee maximum context retention.

The packet's `budget.counter` and `budget.limit` identify the requested units and
limit. Its legacy `budget.used` field exists only for byte/scalar counters and
counts the inner packet, not the complete response. BPE packets omit that field.
The outer `usage` fields retain the historical whitespace-based estimates; they
are not the exact BPE measurement that enforces the limit.

Budget validation failures return HTTP 400 with this error shape:

```json
{
  "error": {
    "message": "The complete response envelope exceeds token_budget",
    "type": "invalid_request_error",
    "code": "budget_too_small"
  }
}
```

| Error code | Trigger |
| --- | --- |
| `invalid_token_budget` | A budget is supplied with `compress_results: false` or omitted, whose default is false. |
| `unsupported_counter` | With a budget, `counter` is unknown, or `strict: true` has no explicit counter. |
| `budget_too_small` | The mandatory packet or final JSON/SSE envelope cannot fit, including budgets zero and one. |

These errors are returned as JSON before successful JSON/SSE delivery and are
outside the requested success-body budget. Their message may distinguish an
inner-packet failure from a complete-response envelope failure. Malformed field
types or negative integers are rejected during request deserialization before
these budget-specific branches.

## Conversation memory

These endpoints are available when `[memory.conversations].enabled = true`.

Scope rules:
- Conversation state is repo-scoped by default.
- Repo-less sessions must use `conversation_namespace` or the `x-docdex-conversation-namespace` header.
- `repo_id` and `conversation_namespace` are mutually exclusive on the same request.
- Namespace-scoped archives use their own `conversation.db` and `knowledge.db` under the global state directory.

### Import conversations

`POST /v1/conversations/import`

Request body:
```json
{
  "conversation_namespace": "shared-team",
  "source": "manual",
  "title": "Wake-up rollout",
  "agent_id": "codex",
  "format": "plain_text",
  "transcript_text": "user: Repo fact: knowledge.db uses timeline_index"
}
```

Response fields:
- `session_id`
- `deduplicated`
- `message_count`
- `capture_kind`
- `raw_messages_stored`
- `summary`
- `working_memory`
- `durable_memories`
- `knowledge_facts`

Supported formats:
- `auto`
- `plain_text`
- `generic_json`
- `codex_jsonl`
- `claude_jsonl`
- `chatgpt_export`

### List, search, read, export, redact, delete

- `GET /v1/conversations?agent_id=<optional>&limit=<n>&offset=<n>`
- `GET /v1/conversations/search?q=<query>&agent_id=<optional>&limit=<n>&offset=<n>`
- `GET /v1/conversations/:session_id`
- `GET /v1/conversations/:session_id/export`
- `POST /v1/conversations/:session_id/redact`
- `DELETE /v1/conversations/:session_id`

Notes:
- Redaction removes raw transcript searchability and derived wake-up signal for the session.
- After redaction, `read` and `export` preserve message slots but replace stored titles, summaries, and message contents with `[redacted]` placeholders.
- Export includes linked diary entries plus `knowledge_facts` derived from that session.
- List/search/read/export/redact/delete accept the same scope via `repo_id`, `conversation_namespace`, or `x-docdex-conversation-namespace`.
- Exporting a conversation from an encrypted repository requires `admin` on the resolved repository. The archive and knowledge store must belong to that repository. The server checks the binding again after assembling the export. Explicit conversation namespaces retain their separate scope.

### Retention and compaction

`POST /v1/conversations/prune`

Request body:
```json
{
  "apply": true,
  "manual_retention_days": 30,
  "auto_capture_retention_days": 14,
  "diary_retention_days": 30,
  "hook_event_retention_days": 7,
  "working_memory_retention_days": 7,
  "episodic_rollup_retention_days": 30
}
```

Response fields:
- `applied`
- `deleted_manual_sessions`
- `deleted_auto_sessions`
- `deleted_diary_entries`
- `deleted_hook_events`
- `deleted_working_memory_records`
- `deleted_rollups`
- `created_rollups`
- `deleted_knowledge_facts`
- `deleted_session_ids`

Notes:
- `apply=false` performs a dry run.
- Applied prune runs also compact `conversation.db` and `knowledge.db`.
- Background sweeps reuse the same retention policy via `memory.conversations.sweeper_interval_seconds`.
- Expired sessions are collapsed into episodic rollups before deletion, and working-memory rows tied to expired sessions are trimmed during the same lifecycle pass.

### Wake-up bundles

`POST /v1/wakeup`

Request body:
```json
{
  "conversation_namespace": "shared-team",
  "agent_id": "codex",
  "query": "knowledge.db",
  "max_tokens": 96
}
```

Response fields:
- `text`
- `trace`
- `working_memory`
- `episodic_summaries`
- `knowledge_facts`
- `transcript_snippets`

Retrieval order:
1. Working memory
2. Recent episodic summaries
3. Knowledge facts
4. Transcript snippets

### Knowledge graph query and timeline

- `GET /v1/kg/query?q=<query>&relation=<optional>&limit=<n>&offset=<n>`
- `GET /v1/kg/timeline?entity=<entity>&relation=<optional>&limit=<n>`

Example:
```bash
curl "http://127.0.0.1:28491/v1/kg/query?q=knowledge.db&limit=10"
curl "http://127.0.0.1:28491/v1/kg/timeline?entity=knowledge.db&limit=10"
curl "http://127.0.0.1:28491/v1/kg/query?q=timeline_index&conversation_namespace=shared-team&limit=10"
```

### Conversation hooks and diary

- `POST /v1/hooks/conversation`
- `POST /v1/diary/write`
- `GET /v1/diary/read?agent_id=<optional>&limit=<n>&offset=<n>`

Notes:
- Hook payloads can import a transcript, write a diary entry, or do both.
- Source policy is enforced through `memory.conversations.source_allowlist` / `source_denylist`.
- Hooks and diary endpoints accept `conversation_namespace` and the namespace header in the same way as import/wakeup/query endpoints.

## Delegation (local completion)

`POST /v1/delegate`

Request body:
```json
{
  "task_type": "format_code",
  "instruction": "Format this code",
  "context": "let  a=1;",
  "agent": "ollama-local",
  "caller_agent_id": "codex-gpt5",
  "caller_model": "gpt-5.2-codex",
  "primary_cost_per_million": 10.0,
  "max_tokens": 500000,
  "timeout_ms": 300000,
  "mode": "draft_only",
  "max_context_chars": 250000,
  "repo_id": "<optional>"
}
```

Response:
```json
{
  "id": "uuid",
  "adapter": "ollama",
  "model": "llama3",
  "output": "let a = 1;",
  "draft": true,
  "truncated": false,
  "warnings": []
}
```

Notes:
- Requires `[llm.delegation].enabled = true` or `auto_enable = true` with a local model/agent available.
- `task_type` must be one of: `generate_tests`, `write_docstring`, `scaffold_boilerplate`, `refactor_simple`, `format_code`, `general_question`.
- `mode` defaults to `[llm.delegation].mode` when omitted.
- `draft_then_refine` returns a primary-agent refinement when configured; otherwise returns the local draft with a warning.
- `agent` overrides the local/cloud agent id for this request only; otherwise Docdex selects from the local model library.
- `caller_agent_id` / `caller_model` let Docdex attribute avoided-cost savings to the actual expensive caller.
- In multi-repo daemon mode, send `repo_id` or `x-docdex-repo-id` just like other repo-scoped endpoints.
- `primary_cost_per_million` is an explicit override for avoided-cost accounting when caller metadata is unavailable.
- `x-docdex-agent-id` and `x-docdex-agent-model` headers are accepted as HTTP-side equivalents.
- With `[llm.delegation.cloud].enabled = true` plus a configured mswarm API key, Docdex can include managed `mswarm-cloud-*` mcoda agents discovered from `mcoda cloud agent list --json`. Local candidates are still preferred, and usage-limited cloud agents are skipped automatically.

## Delegation telemetry

`GET /v1/telemetry/delegation`

Response:
```json
{
  "generated_at_epoch_ms": 1710000000000,
  "delegate_requests_total": 12,
  "delegate_offloaded_total": 10,
  "delegate_fallbacks_total": 2,
  "delegate_token_estimate_total": 4200,
  "delegate_local_tokens_total": 3100,
  "delegate_primary_tokens_total": 400,
  "delegate_tokens_total": 3500,
  "delegate_token_savings_total": 3100,
  "delegate_local_cost_micros_total": 0,
  "delegate_primary_cost_micros_total": 1200000,
  "delegate_avoided_primary_cost_micros_total": 950000,
  "delegate_avoided_primary_cost_usd": 0.95,
  "delegate_cost_savings_micros_total": 950000,
  "delegate_cost_savings_usd": 0.95,
  "pricing": {
    "primary_usd_per_million_tokens": 2.5,
    "local_usd_per_million_tokens": 0.0,
    "primary_usd_per_1k_tokens": 2.5,
    "local_usd_per_1k_tokens": 0.0,
    "configured_primary_usd_per_million_tokens": 2.5,
    "configured_local_usd_per_million_tokens": 0.0,
    "effective_avoided_primary_usd_per_million_tokens": 306.4516,
    "effective_local_usd_per_million_tokens": 0.0
  }
}
```

Notes:
- The response is repo-scoped. In multi-repo daemon mode, send `repo_id` or `x-docdex-repo-id`; if more than one repo is mounted and no repo is selected, the endpoint returns `missing_repo`.
- `delegate_offloaded_total` counts requests that produced a local draft.
- `delegate_primary_cost_micros_total` is actual fallback/refinement spend on the primary path; it is not the avoided-cost baseline.
- `delegate_avoided_primary_cost_*` is the modeled cost Docdex avoided by delegating the saved tokens away from the expensive caller.
- Savings use runtime caller attribution when `caller_agent_id`, `caller_model`, or `primary_cost_per_million` is supplied. Static delegation config is a fallback only.
- `pricing.primary_usd_per_million_tokens` / `pricing.local_usd_per_million_tokens` are the canonical fallback-config rates from `[llm.delegation]`.
- `pricing.primary_usd_per_1k_tokens` / `pricing.local_usd_per_1k_tokens` are legacy compatibility mirrors of the same values.
- `pricing.configured_*` reflects `[llm.delegation]` fallback pricing, while `pricing.effective_*` reflects the weighted average derived from runtime-attributed runs.

## Code intelligence

Supported AST/symbols languages: Rust, Python, JavaScript, TypeScript, Go, Java, C#, C/C++, PHP, Kotlin, Swift, Ruby, Lua, Dart.

### Symbols

`GET /v1/symbols`

Query params:
- `path` (repo-relative)
- `repo_id`

### Symbols status

`GET /v1/symbols/status`

Query params:
- `repo_id`

### AST (file)

`GET /v1/ast`

Query params:
- `path` (repo-relative)
- `maxNodes`
- `repo_id`

### AST (search)

`GET /v1/ast/search`

Query params:
- `kinds`
- `mode`
- `limit`
- `repo_id`

### AST (query)

`POST /v1/ast/query`

Request body:
```json
{
  "kinds": ["function_item"],
  "name": "addressGenerator",
  "pathPrefix": "src",
  "limit": 20
}
```

Notes:
- `repo_id` may be provided in the query string or request body.
- AST kinds are tree-sitter node kinds and are language-specific (e.g. Rust: `function_item`, `struct_item`; JS/TS: `function_declaration`, `class_declaration`; Python: `function_definition`, `class_definition`).

### Impact graph

`GET /v1/graph/impact`

Query params:
- `file` (repo-relative path; `./` and backslash separators are normalized)
- `repo_id`
- `maxEdges`
- `maxDepth`
- `edgeTypes`
- `includeTextualReferences` (default `false`)

`coverage.edgeObservation` describes edges returned under the applied filters and limits. `none_observed` is an empty traversal result. `coverage.sourceOutboundParserSupported` indicates whether the source path has an outbound extractor. The model covers import, require, include, explicit import maps and supplied runtime import traces. Arbitrary runtime resource access is outside this coverage. Diagnostics attached to the requested file describe unresolved outbound imports.

To look for literal references to a resource, request `/v1/graph/impact?file=data/demo.sqlite&includeTextualReferences=true`. In MCP use `docdex_impact_graph` with `{"file":"data/demo.sqlite","include_textual_references":true}`. The CLI equivalent is `docdexd impact-graph --file data/demo.sqlite --include-textual-references`.

`textualReferences` looks for literal path or basename matches in current files selected by the repository's lexical index. Its `evidence` is `literal_hint`, and each match reports `file`, a one-based `line`, and `matchKind` (`repo_relative_path` or `basename`). An ambiguous basename or a filename built entirely from fragments can affect the results. `searched` describes the bounded candidate search. `limited` or `unavailable` includes reasons in `limitations`. A response can contain `edges: []` and still contain textual matches. Graph traversal and textual references have independent limits.

If the file-handle isolation mechanism is unavailable, such as when Linux cannot access `/proc/self/fd`, the lookup returns `unavailable` with `isolation_unavailable`. The graph is still returned. An individual open, verification or read failure is reported as `candidate_unreadable`.

The lookup considers up to 64 lexical candidates and reports up to 50 matches. The 256 KiB per-file and 4 MiB total budgets count bytes read from current worktree files, including bytes returned before a read error. A failed open or handle check consumes zero bytes. Candidate selection and decoding indexed documents to retrieve their paths are outside these byte budgets.

### DAG export

`GET /v1/dag/export`

Encrypted repositories require `open` for every output format. The server checks the repository binding before reading the trace and again before returning the result.

Query params:
- `session_id` (required)
- `format` (optional: json/text/dot; default json)
- `max_nodes` (optional)
- `repo_id` (required when multiple repos are mounted)

`GET /v1/graph/impact/diagnostics`

Query params:
- `file`
- `limit`
- `offset`

## Indexing

- `POST /v1/index/rebuild` - rebuild the repo index.
  - Body: `{ "libs_sources": "<path optional>" }`
- `POST /v1/index/ingest` - ingest a single file.
  - Body: `{ "file": "<path>" }`
- `GET /v1/index/status` - report index readiness, docs count, and last updated timestamp.
  - Query: `repo_id`

## Folder tree

- `GET /v1/tree` - render a filtered folder tree.
  - Query: `path`, `max_depth`, `dirs_only`, `repo_id`
- `GET /v1/files` - list indexed documents.
  - Query: `limit`, `offset`, `repo_id`
- `GET /v1/stats` - return index size and update metadata.
  - Query: `repo_id`
- `GET /v1/repo/inspect` - return repo identity and state mapping details.
  - Query: `repo_id`

## Library docs

- `POST /v1/libs/discover` - discover library sources.
- `POST /v1/libs/fetch` - discover + ingest library sources.
- `POST /v1/libs/ingest` - ingest from a sources file.

Each accepts `sources_path` and optional `repo_id`.

## Repo memory

- `POST /v1/memory/store`
  - Body: `{ "text": "...", "metadata": { ... } }`
  - To include the memory in historical queries, supply an inclusive start and optionally an exclusive end in Unix milliseconds, e.g. `{ "text": "API moved", "valid_from_ms": 1700000000000, "valid_to_ms": 1700000100000 }`. An end without an earlier start returns HTTP 400. The server assigns the recording time and returns it as `created_at`.
  - Omitting both fields keeps validity unknown. Ordinary recall still works. Explicit validity on a legacy store requires [offline migration](ops/offline-state-migration.md) and returns HTTP 409 (`repo_state_mismatch`) until then.
- `POST /v1/memory/recall`
  - Example body `{ "query": "...", "top_k": 5, "current_only": true }`
  - The response contains `results` and `partial`. Each result has `content`, `score` and `metadata`.
  - By default, superseded items remain eligible with a score multiplier of 0.1 and `metadata.superseded=true`. With `current_only=true`, recall excludes superseded, withdrawn, disputed, out-of-validity and unverifiable code facts before applying the limit. History reports `metadata.history_reason` when these additional checks fail. Ordinary legacy facts without code metadata remain eligible.
  - Store a source with `metadata.code_evidence`, for example `{"path":"src/lib.rs","symbol_id":"..."}`. The relative path is required. The symbol ID and expected file digest are optional. Unverifiable locators return HTTP 400. Recall rechecks the indexed file against live content. The returned `code_evidence.status` describes the source only. A fact can still be disputed or expired.
  - A diary entry can set `metadata.code_memory_id` to a source-backed memory ID in the same repository. Wakeup omits the linked episode and its derived facts and edges if the memory is disabled, missing or no longer current. Unlinked conversation history remains available.
  - Successful strict requests include the response header `x-docdex-memory-current-only: true`, even for empty or partial results. The HTTP CLI requires this confirmation with `--current-only`. If an older daemon ignores the option, the CLI exits with an error before printing results. Upgrade or restart the daemon. Default recall still works with older daemons.
  - `top_k` defaults to 5 and is clamped to 1–50. When ineligible neighbors fill part of the window, the store can examine up to 128 extra candidates in one retry. `partial=true` means the window ended before enough current items were found and more candidates exist, or repository filtering dropped results. An exhausted store can return fewer than `top_k` items with `partial=false`.
  - MCP `docdex_memory_recall` accepts the same option. CLI example `docdexd memory-recall --repo . --query "retry policy" --current-only`. Automatic memory context excludes superseded items.
- `POST /v1/memory/temporal`
  - Query repo memory and knowledge at explicit points in time without an embedding request.
  - Example body `{ "valid_at_ms": 1700000000000, "known_at_ms": 1700000100000, "query": "endpoint", "relation": "located_in", "limit": 50 }`.
  - Both timestamps are required. `valid_at_ms` selects when a fact was valid. `known_at_ms` selects what had been recorded by then. A retroactive correction can change the answer when only the second timestamp advances.
  - The response contains `memories` and `facts`. The limit applies separately to each array, defaults to 50 and is clamped to 1–200. The optional `query` and `relation` filter only knowledge facts. Omit both for memory alone. A relation requires a query.
  - Disabled repo memory returns HTTP 409 (`memory_disabled`). On success, `memory_available` and `knowledge_available` indicate configured stores. Entries without a known recording time or validity start are excluded. [Legacy stores](ops/offline-state-migration.md) can return empty arrays even when ordinary recall has results.

## Agent memory (profiles)

- `GET /v1/profile/list`
- `POST /v1/profile/add`
- `POST /v1/profile/save`
- `POST /v1/profile/search`
- `POST /v1/profile/export`
- `POST /v1/profile/import`

## Personal Preferences And Clone Context

Enabled by default with the server memory lanes. Disable it with `[personal_preferences].enabled = false`, `[memory.personal_preferences].enabled = false`, or `DOCDEX_PERSONAL_PREFERENCES_ENABLED=false`. `DOCDEX_ENABLE_MEMORY=false` disables repo/vector memory; explicitly configured personal preferences can still run for hosted chat clients.

- `GET /v1/personal-preferences/status`
- `GET /v1/personal-preferences/search?q=<query>`
- `POST /v1/personal-preferences/write`
- `POST /v1/personal-preferences/clone/context`
- `POST /v1/personal-preferences/clone/directive`
- `POST /v1/personal-preferences/clone/evaluate`

The encrypted-search compatibility aliases share this route family. `POST /v1/personal-preferences/write` stores captured conversations using the configured raw-archive, digest, secret-scrubber, and optional content-encryption settings.

## Hooks

`POST /v1/hooks/validate`

Body:
```json
{ "files": ["src/main.rs", "README.md"] }
```

## Web (optional)

Web discovery requires `DOCDEX_WEB_ENABLED=1` (daemon enables it by default).

- `POST /v1/web/search`
- `POST /v1/web/fetch`
- `POST /v1/web/cache/flush`

`POST /v1/web/search` body:
```json
{ "query": "...", "limit": 8, "dag_session_id": "session-123" }
```
Header:
- `x-docdex-dag-session` (optional)

## MCP transport

- `POST /v1/mcp` - MCP JSON-RPC over HTTP.
- `GET /v1/mcp/sse` or `GET /sse` - MCP SSE stream.
  - Response header `x-docdex-mcp-session` contains the session id.
- `POST /v1/mcp/message` - send MCP JSON-RPC to a session.
  - Use `x-docdex-mcp-session` header or `?session_id=` query.

## Local-only operations

Some CLI helpers intentionally remain local control-plane actions rather than remote HTTP endpoints:
- `docdexd run-tests`, `docdexd test run-node`, and `docdexd hook pre-commit` execute or inspect the local working tree.
- `docdexd file write` and `docdexd file ensure-newline` mutate repo files.
- `docdexd mcp add`, `docdexd browser install/setup`, `docdexd setup`, `docdexd llm-list`, and `docdexd tui` configure or inspect the host.

Use `/v1/mcp` or `/v1/mcp/sse` when a remote agent needs the MCP tool surface, and use the dedicated `/v1/...` endpoints above for direct HTTP integrations.

## Errors

Most endpoints return:
```json
{ "error": { "code": "<docdex_code>", "message": "..." } }
```

See `docs/mcp/errors.md` for shared error codes.

## Config highlights

- `[memory.profile]` controls profile embedding config.
  - `embedding_model` (default `nomic-embed-text`)
  - `embedding_dim` (default `768`)
- `DOCDEX_ENABLE_MEMORY=true` enables repo memory for server deployments.
- `DOCDEX_PERSONAL_PREFERENCES_ENABLED=true` enables personal preferences and clone context. Use `DOCDEX_PERSONAL_PREFERENCES_STORAGE_ROOT` for the shared store path and `DOCDEX_PERSONAL_PREFERENCES_CONTENT_ENCRYPTION_KEY_ENV` to point at an optional capture encryption key env var.
- `[server].default_agent_id` sets the fallback agent for requests without `agent_id`.
- `[server].hook_socket_path` enables a Unix socket transport for hooks.
- `[web.scraper]` stores browser detection and Linux auto-install settings.
