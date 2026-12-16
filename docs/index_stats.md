# MCP index coverage

Call `docdex_stats` with `project_root` (or `repo_path`) to inspect the bound repository. Existing totals, storage sizes, timestamps and `generation` are retained. The MCP response also includes `by_extension` and `structural_status`.

`by_extension` groups **indexed files** by their lowercase final extension, including the leading dot. For example, `a.TS` and `types.d.ts` belong to `.ts`; CSS and SCSS remain separate as `.css` and `.scss`. Paths with no extension use `(none)`. Each CSV/TSV file counts once, regardless of its indexed row count. Deleted files and orphan structural records do not contribute.

Each group contains:

| Field | Meaning |
| --- | --- |
| `indexed_files` | Number of live indexed files in this group. |
| `ast`, `symbols` | Separate extraction coverage objects, described below. |
| `ast_error_files` | Files with at least one stored AST node of kind `ERROR`. |
| `ast_missing_files` | Files with at least one stored AST recovery node of kind `MISSING`. |
| `files_with_errors` | Files with failed AST extraction, failed symbol extraction, or stored AST `ERROR`/`MISSING` nodes; each file counts once even if several conditions apply. |
| `files_with_skipped_extraction` | Files with either extraction explicitly marked `skipped`; each file counts once. |

Both `ast` and `symbols` contain `ok`, `failed`, `skipped`, `missing` and `with_data`. The first four counters partition `indexed_files`. `with_data` counts files with at least one stored node or symbol and is independent of outcome status. Successful extraction can be empty, so `ok` does not mean `with_data`. For example, a template-only Vue file can have successful empty extraction; Markdown can have symbols while AST extraction is skipped. `missing` means absent or unrecognized outcome metadata, rather than an explicit skip.

`structural_status` describes the availability of the structural counts:

| Value | Meaning |
| --- | --- |
| `available` | Metadata was read; individual files may still have missing outcomes. |
| `partial` | A publication is incomplete or changed during the read. |
| `reindex_required` | Parser metadata is stale or the structural store requires reindexing. |
| `unavailable` | The structural store could not be opened/read. |
| `disabled_encrypted` | Structural extraction is disabled by repository encryption policy. |

For all statuses except `available`, the response retains lexical file counts, sets structural outcomes to `missing`, and reports zero structural data/error/skip counts. These zeros mean unavailable information, not clean extraction. Check `structural_status` and `generation.partial` before interpreting coverage.

The extension totals and `num_docs` use the same immutable lexical snapshot. Structural metadata is read in a database transaction, and generation changes invalidate structural counts. Collection reads path terms and compact extraction metadata, without loading source bodies or full ASTs.

This is an inventory of files already in the index. It does not enumerate files excluded by `.gitignore`, indexing policy, size limits or other pre-index filters. Skipped extraction is different from exclusion from the index. The AST diagnostics detect stored `ERROR` and `MISSING` nodes; they are not a complete syntax/type check, compiler result or visual CSS/SCSS validation. Truncated ASTs can omit diagnostics beyond the stored nodes.

`MISSING` represents a token inserted by Tree-sitter during recovery, such as a missing closing brace. Its `name` contains the expected token kind and its range is zero-width at the insertion point. An extraction outcome of `ok` can still contain syntax diagnostics. The `ast_missing_node_extractor` parser-version marker invalidates older structural stores; reindex after upgrading so old records cannot report false clean coverage.

These detailed fields are exposed by the MCP `docdex_stats` tool; HTTP index-status responses retain their existing contract.

## Diagnostic files and extraction reasons

`diagnostics` lists files with stored `ERROR`/`MISSING` nodes or failed AST/symbol extraction. It contains `available`, `total_files`, `offset`, `limit`, `truncated` and `files`. When structural metadata is unavailable, `available=false`, `total_files=null`, and the list is empty; this is not a clean bill of health.

Call with `diagnostics_limit` (default 20, clamped to 100; zero returns totals only) and `diagnostics_offset` (default 0). Pagination counts files, sorted by repository-relative path. Each file contains at most the first stored node of each diagnostic kind, with its source range and, for `MISSING`, the expected token. Multiple nodes or failed extraction lanes never duplicate the file. `ast_failure` and `symbols_failure`, when present, contain the recorded reason and bounded error summary. Reasons and token names are bounded to 256 characters; error summaries to 512 characters.

Locations refer to the **indexed generation**. A diagnostic file's `source_status` is `not_checked` by default; with `check_worktree=true` it is `matching`, `changed`, `missing` or `unknown`. A stale location is not proof of an error in the current source file. Use `docdex_ast` or AST queries for additional stored nodes.

Each extension's `ast` and `symbols` objects also include `failed_reasons` and `skipped_reasons`, maps from recorded reason to file count. Missing/empty reason strings use `unspecified`. Explicitly skipped files are represented here, rather than mixed into the error file list. Orphan metadata and deleted lexical documents do not contribute.

Recognized Git LFS pointers are indexed as path placeholders and explicitly record `skipped/lfs_pointer` for both AST and symbols. Their unchanged bytes do not require reindexing solely because extraction is omitted. Hydrating the file or replacing content with a pointer updates both outcomes and removes stale structural data. The `lfs_pointer_outcome_extractor` version marker requires one rebuild for older stores that omitted these outcomes.

## Source freshness

`check_worktree=true` opts into reading indexed source files and comparing their SHA-256 hashes to the published manifest. The default does no source IO. The `freshness` object contains:

| Field | Meaning |
| --- | --- |
| `verification` | `not_checked`, `sha256`, `partial` or `disabled_encrypted`. |
| `source_matching_files` | Indexed source bytes match the recorded digest. |
| `source_changed_files` | Indexed source bytes/size differ. |
| `source_missing_files` | Indexed source path no longer exists. |
| `source_unknown_files` | Not checked, no usable digest, unreadable/unsafe source, or partial generation. |
| `current_ast_files`, `current_symbol_files` | Matching source and successful extraction outcome. Successful empty extraction is included; use `with_data` for actual stored data. |
| `requires_reindex_files` | Union of changed/missing source, missing extraction outcome metadata, or parser/store invalidation; each file counts once. |

The four `source_*` counts partition indexed files. Other counters overlap and must not be added together. Unchanged failed extraction remains a diagnostic rather than an automatic reindex recommendation. Partial generations suppress freshness claims and report indexed files as unknown. Encrypted repositories do not read plaintext sources for this check. Reads use verified regular-file handles and reject symlink/reparse redirection.

This checks indexed paths only, not unindexed or excluded files. Hashes are observations during the request, not a filesystem-wide atomic snapshot or type/syntax validation. Generation changes during the read invalidate structural/freshness success claims.

## Last full indexing attempt

`last_indexing` reports the latest finished **full reindex** attempt, including synchronous CLI indexing: repository identity, status (`completed`/`failed`), start/finish epoch milliseconds, monotonic `duration_ms`, processed file count and an optional bounded fatal error. It is persisted atomically as repository-local `last_indexing.json`, survives process restarts, and is `null` for older indexes without telemetry, corrupt/foreign records, or unavailable telemetry. Incremental file updates do not replace this report.

`error` describes failure of the indexing operation; a completed operation can still contain syntax or extraction problems, exposed in coverage and diagnostics. Encrypted repositories persist a generic failure message. Telemetry failure does not turn a successful index into a failed operation.

`reindex_operation` additionally exposes the process-local latest asynchronous job when known, including queued/running progress. It may be `null` after restart or in a separate reader process. Operational telemetry is observed independently of the captured lexical generation and may describe a newer attempt.
