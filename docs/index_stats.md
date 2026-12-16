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
