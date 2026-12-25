# MCP tool output limits policy

This document defines repo-invariant output bounds and enforcement semantics for
MCP tools exposed by the shared HTTP/SSE MCP endpoint. The goal is predictable payload sizes and
stable JSON schemas across all clients.

## Scope

- Applies to MCP tools exposed by the shared HTTP/SSE endpoint.
- Limits are server-wide and repo-invariant. Repo configuration cannot increase
  maxima.
- Tools never aggregate across repos; responses are scoped to the server repo.
- Web research tools require `DOCDEX_WEB_ENABLED=1` (daemon enables by default);
  memory tools are enabled by default but can be disabled in config or via
  `DOCDEX_ENABLE_MEMORY=0`.
- Profile tools accept optional `agent_id`; `initialize.agent_id` sets the default
  for profile calls that omit it.

## Enforcement semantics

- Clamp for count-like inputs: `limit`, `offset`, and `top_k` are clamped to the
  server max; no error is returned for over-limit requests. Effective values are
  returned via existing fields (`limit`, `offset`, `top_k`).
- Validation error for invalid inputs or oversize content: return JSON-RPC
  `-32602` with Docdex codes from `docs/mcp/errors.md` (e.g. `invalid_query`,
  `invalid_argument`, `invalid_range`, `max_content_exceeded`).
- Schema stability: limit enforcement never introduces tool-specific fields or
  ad hoc flags (no "clamped" or "truncated" fields). Use the existing response
  schema or the canonical error envelope.

## Tool bounds (current implementation)

| Tool | Max items returned | Content/snippet bounds | Enforcement notes |
| --- | --- | --- | --- |
| `docdex_search` | `limit` clamped to `[1, max_results]` (default `8`, set by `--max-results` or `DOCDEX_MCP_MAX_RESULTS`) | Summary max `360` chars, snippet max `420` chars per hit | Clamp `limit`; empty/invalid query returns `invalid_query`. |
| `docdex_task_context` | Up to 16 explicitly requested files plus 8 search hits, with 8 symbols and 8 verified incident edges per retained file | At most 20 source lines per hit; input files at most 2 MiB; serialized JSON text respects `token_budget` | `token_budget` must be 1–16384. Strict mode requires a counter; unsupported counters return `unsupported_counter` and an insufficient envelope budget returns `budget_too_small`. |
| `docdex_web_research` | `limit` clamped to `[1, max_results]`; `web_limit` clamped to `[1, DOCDEX_WEB_MAX_HITS]` when set | Summary max `360` chars, snippet max `420` chars per hit | Clamp `limit`/`web_limit`; returns `webDiscovery` status for disabled/unavailable web. |
| `docdex_files` | `limit` clamped to `[1, 1000]`, `offset` clamped to `[0, 50000]` | Summary max `360` chars per result | Clamp `limit`/`offset`. |
| `docdex_open` | Single file slice | Content max `512 KiB` | Oversize content returns `max_content_exceeded`; invalid line window returns `invalid_range` unless `clamp=true` or `head=<N>` (auto-clamped). |
| `docdex_tree` | Single tree string | Output size depends on repo | Use `max_depth` and `dirs_only` to keep responses short; default excludes skip common noisy folders. |
| `docdex_index` | Output arrays are bounded by input `paths` length | N/A | No server-side expansion beyond input list. |
| `docdex_stats` | N/A | N/A | Fixed shape only. |
| `docdex_repo_inspect` | N/A | N/A | Fixed shape only. |
| `docdex_symbols` | Single file record | Schema-defined payload (`docs/contracts/code_intelligence_schema_v1.md`) | No multi-file aggregation; errors per `docs/mcp/errors.md`. |
| `docdex_ast` | `max_nodes` clamped to `[1, 100000]` (default `20000`) | Schema-defined payload (`docs/contracts/code_intelligence_schema_v1.md`) | Clamp `max_nodes`; errors per `docs/mcp/errors.md`. |
| `docdex_impact_diagnostics` | `limit` clamped to `[1, 1000]` when listing all files | Diagnostics are bounded by stored impact entries | Clamp `limit`; file-scoped queries return one entry. |
| `docdex_memory_save` | Single record | N/A | Rejects empty text (`invalid_argument`). |
| `docdex_memory_store` | Alias for `docdex_memory_save` | N/A | Same limits/errors as `docdex_memory_save`. |
| `docdex_memory_recall` | `top_k` clamped to `[1, 50]`, one refill of up to 128 candidates | `current_only=true` excludes superseded items. Default recall penalizes and marks them. | Check `partial` for incomplete recall. See [repo memory](../http_api.md#repo-memory). |
| `docdex_save_preference` | Single record | N/A | Rejects empty agent_id/content; requires category; uses default agent_id when configured. |
| `docdex_get_profile` | Full profile list | N/A | Returns agents/preferences; filters by agent_id when provided. |

`docdex_task_context` is an offline pilot. The response identifies the index
generation and marks the result partial because the static impact graph does not
cover all dependencies. Source content and both endpoints of each returned edge
must match the indexed digests; unavailable, unverified, or truncated results are
identified in the packet. `search_result_limit_reached` means the search returned
its full page and may have further matches; it does not prove that more exist.
When search reports omissions, `search_omissions` preserves its reason counts;
these describe the search stages and are not necessarily a count of unique files.
Each evidence item reports whether its language has an outbound import extractor
and whether impact diagnostics are `available`, `not_recorded`, or `unavailable`.
An absent diagnostic is not evidence that all dependencies are covered.
When a file is also a search hit, `search_reason` and `search_origin` expose
the available retrieval reason and origin heuristic; null means unavailable,
not that the file is confirmed to be source or generated content.
To fit the budget, the assembler removes impact edges
and symbols before shortening source excerpts at line boundaries; if a whole
requested file must be dropped, the packet says so. Its budget covers the JSON text inside the MCP tool
result, not the surrounding JSON-RPC envelope. `utf8_bytes` and `unicode_scalars`
count those units, while `cl100k_base` and `o200k_base` count their respective
tokenizers. `changed_files` prioritizes verified indexed files and reports missing
or omitted files without reading excluded paths. `include_instructions` opts in
to verified `AGENTS.md` files from the ancestors of retained evidence; each is
identified as untrusted repository content, not authority to execute actions.
Instruction files are limited to 32 KiB each, 32 files and 16 ancestor levels;
unavailable sources and budget omissions are reported. The tool does not support
encrypted repositories or claim complete graph coverage.

## Schema compatibility guarantees

- Response shapes and field names are stable; removing or renaming fields is a
  breaking change.
- Adding new optional fields is permitted if clients can ignore unknown fields.
- For schema-bearing payloads (e.g. `docdex.symbols`), use the `schema` object
  and compatibility window defined in `docs/contracts/code_intelligence_schema_v1.md`.
