# Offline Codex session replay (PR1)

`docdexd session replay` reads one local JSONL file or recursively discovers
JSONL files in an explicitly selected directory. It does not start or contact
the daemon, load configuration, import conversations, write databases, use a
model, or read an archive's `relationships.json`. Extract ZIP archives locally
before use. Directory discovery does not follow symlinks.

```console
docdexd session replay --input /local/rollouts --format json
docdexd session replay --input /local/rollouts --stats-only --strict
docdexd session replay --input /local/rollouts --include-guardian --include-inherited
```

The single replay command includes statistics. `--stats-only` omits per-event
inventories while retaining threads, metadata, call records and diagnostics.
Guardian reviews and inherited history are inventoried but excluded from
selection by default. Inclusion flags affect selected-event and tool-call
statistics; raw event distributions remain available for every thread.

## Structural contract

- Thread identity comes from `session_meta.thread_id` or `session_meta.id`,
  never from `session_id`. Multiple threads can share a session ID. Metadata
  records remain separate; the unique leaf of the declared metadata lineage
  identifies the owner even when inherited ancestor metadata comes first.
  Inherited metadata cannot replace that owner; competing leaves are diagnosed.
- Parent links come from `parent_thread_id` or
  `source.subagent.thread_spawn.parent_thread_id`. Guardian classification uses
  explicit source metadata, not filenames. Missing and conflicting identities,
  missing parents, ambiguous parents and cycles produce fixed diagnostic codes.
- Fork history uses `subagent_history_start_ordinal` against Codex source
  ordinals when present (otherwise zero-based physical positions), excluding
  the owning metadata record. An invalid boundary is diagnosed and allows
  conservative prefix recovery. Without a
  declared boundary, only a contiguous parent sequence with at least two
  identified, timestamped records is recognized. Repeated text alone never
  establishes identity. Unconfirmed prefixes remain local with a diagnostic.
- Source order is authoritative within each file. Physical ordinals are 1-based;
  `source_ordinal` preserves Codex's optional original value, including zero.
  Byte offsets identify the beginning of a physical line. Timestamps are
  preserved without imposing a global chronological order.
- Calls correlate within the source thread, by `call_id` and function/custom
  family, and only to a preceding unmatched call. Multiple pending calls with
  one key remain ambiguous. Reuse across threads is counted but cannot link
  their calls. Repeated outputs, orphans and unmatched calls remain distinct.
- Spawn results first match an explicit result ID/task path against thread
  metadata under the declared parent. When that has no candidate, an exact
  `task_name` match against a child's local `agent_message.recipient` is a
  structural fallback under the same parent. Repeated messages from one child
  remain one candidate; multiple children remain unresolved. Inherited source
  spawn copies and inherited recipient messages cannot establish links, even
  with `--include-inherited`. Ambiguous direct identities cannot be overridden
  by fallback. `calls[].child_link_basis` identifies either `id_or_agent_path`
  or `agent_message_recipient`; recipient aliases and message bodies are not
  emitted. Missing evidence yields `unresolved_spawn_target`; timestamps cannot
  create a link.
- Duplicate structural identities are flagged and retained, because equal IDs
  can represent revisions. They are not silently removed. Inherited history is
  excluded from local activity by default and can be inspected explicitly.

`raw_events` counts nonblank physical records, including invalid records.
`local_events + inherited_events = raw_events` for each thread.
`selected_events + excluded_events = raw_events`. Global totals sum all
thread inventories; to compare main plus working history, sum the corresponding
thread rows. Tool/compaction/delegation counters apply to selected events;
`inherited_delegations` inventories inherited spawn calls regardless of selection.
`compactions` counts top-level `compacted` records, avoiding double counting
encrypted response-item compaction markers.

Event classes distinguish structural records, conversation records, telemetry,
ignored records, unknown records and invalid input. Unknown types remain in the
distribution using fixed unknown buckets, so an arbitrary type string cannot
leak private text into the report. Reasoning and encrypted compaction bodies are skipped, as are
message content, tool arguments, input, ordinary outputs and telemetry bodies.
Only small spawn-result envelopes are inspected for structural target fields.

## Errors, privacy and resource use

Malformed records do not discard later records. `--strict` emits the JSON report
and then returns a nonzero status if error diagnostics exist. Warnings such as
missing parents, orphan outputs and unresolved spawn targets remain inspectable
without failing strict mode. Inaccessible input is a command failure.

Diagnostics contain fixed codes, severity, relative filename, physical ordinal
and byte offset; they never contain parser excerpts or source payloads. Reports
contain structural IDs and paths and should still be treated as private session
metadata. No conversation or command text is emitted.

The reader bounds each physical record at 16 MiB and discards oversized tails
without retaining them. It keeps compact structural events, not transcripts.
Memory grows with event count plus one bounded input buffer. Identity and call
indexes use ordered maps; processing is O(bytes + events log events + thread
links), without recursive hierarchy traversal. JSON field order, source-file
order and diagnostic order are stable. `elapsed_ms` and `events_per_second`
are the only intentionally variable output fields.

This module uses existing serde, serde_json (with its `raw_value` feature),
clap, anyhow and walkdir dependencies. Existing conversation import, routing,
normalization and SQLite schemas are unchanged.

## Session graph integration

Use the [session graph MCP tools](session-graph.md) for opt-in persistence,
source checkpoints, historical views and explanations of normalized assertions.

Temporal decision reconstruction and live navigator/review integration remain
outside this command. A structural observation cannot authorize an action or
infer a user decision.
