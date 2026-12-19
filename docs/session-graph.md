# Session graph for coding agents

The MCP server exposes `mcp.session_graph_v1` through `docdex_capabilities`
when conversation storage is enabled. Check it on the connected daemon before
use. All three tools require repository admin access and an explicit
`project_root`. Global conversation namespaces are excluded.

The [navigator](../skills/session-navigator/SKILL.md) and
[retrospective reviewer](../skills/review-session-drift/SKILL.md) are optional
skill packages for the [companion design](https://github.com/catalinux/codex-skill/pull/6).
Load them on request. With no graph they use the visible conversation or an
authorized local interval in memory and state the coverage gaps.

## Using the MCP tools

1. Select the repository, root thread and local sources explicitly. Confirm
   identity, ancestry, guardian exclusions and inherited boundaries with
   [structural replay](session-replay.md). Sync the parent before its children.
2. Call `docdex_session_sync` with a batch like the following. All IDs are
   opaque tokens up to 160 ASCII characters using letters, digits or `._-:/@`.
   Choose distinct event IDs across the root family. Use the same position
   with different zero-based `part` values for multiple scopes in one record.

```json
{
  "project_root": "/work/example", "root_thread": "root", "thread": "root",
  "source": "main", "generation": "g1",
  "events": [
    {"event_id":"E1a","position":1,"effective_ms":1000,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true},
    {"event_id":"E1b","position":1,"part":1,"effective_ms":1000,"role":"user","kind":"restrict","task":"B","operation":"commit","verified":true},
    {"event_id":"E3","position":2,"effective_ms":3000,"role":"user","kind":"approve","task":"A","operation":"commit","verified":true,"supersedes":"E1a"},
    {"event_id":"E4","position":3,"effective_ms":4000,"role":"assistant","kind":"action","task":"B","operation":"commit"}
  ]
}
```

3. Keep the opaque `cursor` and the per-source, per-generation high-water
   `checkpoint` after the transaction succeeds. The daemon stores normalized
   events in repository-local KnowledgeStore tables. Exact retries are safe.
   A conflicting identity or source position rolls back the batch. Supply
   `parent_thread` on every child batch and `archive_id` for material derived
   from an archived conversation. Sync rejects an unknown or redacted archive.
   Deletion, pruning and redaction queue cleanup in the archive transaction.
   The next retry or graph operation finishes any pending cleanup before
   serving data. If cleanup fails the operation returns an error. Graph
   clear removes the history, links and checkpoints. Erasing a verified
   decision removes its payload but retains its effective ordering boundary
   and a digest of its scope. Schema v6 also keeps the replacement rule,
   using a digest for any named predecessor. Replay applies the same rule
   as for a live assertion, even if an earlier decision arrives late.
   Erasing a rejected approval cannot lift a restriction. An erased valid
   replacement cannot restore an older grant. Where a v5 erasure has no
   rule, retain restrictions and suppress prior grants in that scope.
   A pre-v5 erasure with no recoverable scope makes positive decisions
   uncertain across the root family.

   Schema v8 rebuilds links and checkpoints. If an erased assertion was
   active, its opaque event ID remains a replacement target in that scope.
   A later verified restriction naming that ID still applies and can
   conflict with an action. The erased assertion stays out of the active
   decisions and restrictions, and its missing content cannot support
   verification. A rejected replacement never becomes the active target.
   A generic `decision` can replace an erased assertion only when its rule
   establishes that it was not a restriction. New named rules retain one
   bit for that distinction. Older named rules that could represent either
   an approval or a restriction are treated conservatively.
4. Call `docdex_session_snapshot` with `project_root`, `root_thread`, optional
   `task`, inclusive `effective_ms` and `cursor`. Omit either boundary to
   use its latest value. Observation order breaks ties. The example returns
   E3 for A, E1b for B and one conflict referencing E1b and E4.
5. Call `docdex_session_explain` with the same arguments and
   `"relation_id": "E4"`. Check the returned E1b and E4 references against
   the original records. An explanation can include replacements observed by
   the requested cursor. Repeat at a later cursor with the same effective time
   to audit delayed events. Missing, stale_cursor, expired or
   redacted results and access errors cannot establish permission.

### Preparing a batch

```console
python scripts/session_batch.py rollout.jsonl --project-root /work/example --root-thread root --thread root --source main --generation g1
```

The optional standard-library helper reads at most 256 complete lines of up to
16 MiB each. It prints a structural batch and a resume pair (`--after` and
`--guard`). The position is the byte offset immediately after the newline.
Retry an incomplete tail later. The guard checks scope, file identity, length
and the last 4096 committed bytes. On truncation, replacement or a known
rewrite, start a fresh generation. The guard cannot detect every in-place edit.
Keep the same source ID when a file rotates. The helper chains the bytes of
complete records from the root, thread and source IDs. Identical prefixes
retain their event IDs across generations, including repeated identical lines
at different positions. A change to a line changes all subsequent IDs. The
daemon records each generation's positions independently and keeps the first
observation of each canonical event. Reuse the same IDs and parts when
normalizing a repeated prefix. The new guard includes the chain state and
cannot resume from a previous helper version.
No daemon reads arbitrary file paths. No observer starts automatically.

The native rollout adapter reads `session_meta.payload.cli_version` for the
selected thread. Metadata identifying an ancestor cannot set the child's
version. When no version was recorded, use `--client-version` only with
independent capture evidence, otherwise the value is `unknown`. A conflicting
explicit version stops ingestion. Reuse the full opaque guard and the same
options on resume. Each new record carries `rollout_client_version`, and
`snapshot.rollout_sources` reports the latest source position and version per
thread, source and generation. Retrying an unchanged pre-upgrade record does
not rewrite its historical metadata.

### Codex exec captures

The default format remains a rollout. For one explicitly selected invocation,
read the thread ID from the first complete line. For example, from the checkout
root, prepare the anonymized edit fixture with

```console
python scripts/session_batch.py scripts/fixtures/codex_exec_json/edit.jsonl --format codex_exec_json --client-version 0.179.0-alpha.5.1 --project-root /work/example --root-thread thread-edit --thread thread-edit --source exec-one --generation g1
```

Use a distinct source for each invocation, even after resuming the same
thread. Keep it stable on rotation. The guard binds format and version.
Omit the version if it was not recorded at capture time. The adapter reports
`unknown` in that case. Do not infer it from today's installed CLI. A mismatched
thread or concatenated capture is rejected. Unknown records become gaps.

Check that the sync tool schema includes `codex_exec_json` before sending.
Each event carries its transport stage and client version. Item types are
stored as `operation`. For tool operations, map `item.started` to a call or
delegation and `item.completed` to a result. Only `item.updated` can be a
message for those operations. The item ID is hashed within the thread, source and
operation. The sender of a collaboration call must match the selected thread.
Only explicit receiver IDs are retained. The generic exec wrapper and nested
commands are separate records. A file change reports a count, leaving paths,
contents, command strings, outputs, prompts and agent text at the source.

The stream establishes observation order only. Snapshot returns the last
64 records in `codex_exec_json.observations` through the requested cursor,
with `total`, `truncated`, partial coverage and unknown time. The effective
cutoff applies only to dated evidence. Explain accepts earlier event IDs and
links a result only to a unique matching start with a smaller original byte
position in the same thread, source and operation. If the result arrives
first, earlier cursors retain the unresolved result even after the start
arrives. A second eligible start makes the result unresolved at the new
cursor, including after a restart. Exec evidence itself remains unverified.
A structural observation alone does not invalidate independent dated checks.
A successful or uncertain file change with no effective time produces
`untimed_edit` and blocks a current-verification claim. This includes a
pending `file_change` even if the turn failed. An `item.updated` without a
start also blocks verification. It cannot serve as a start or create a
second call when the earlier start arrives. Only a uniquely matched
failed result clears that pending change without leaving an unresolved
edit. Earlier cursors retain the uncertainty. Use a separate, verified
source for task and revision changes.
The [capture manifest](../scripts/fixtures/codex_exec_json/manifest.json)
records the original environment, redactions and pre-adapter gap counts.

### Semantic labels for rollouts

Review the batch locally **before** sending it. The helper maps structure
only. The caller verifies the thread and original evidence, marks fork copies
with `inherited` and `origin_id`, and supplies the semantic labels. Keep the
same normalization on retries. Send all parts of each complete record together,
splitting batches at record boundaries if they exceed 256 events.

| Kind | Interpretation |
| --- | --- |
| `restrict`, `approve`, `decision` | Verified root user assertions for a task and operation. Approval replacing a restriction must cite it with `supersedes`. |
| `open`, `pause`, `resume`, `close` | Verified root user task changes. A child report cannot close a parent obligation. |
| `action`, `edit`, `verify` | Task and operation required. Edits and checks carry a revision. Only verified checks at the current known revision count. |
| `delegate`, `call`, `result` | Correlate by thread and `call_id`. Ambiguous or orphan results leave gaps. |
| `compact`, `message`, `gap` | Structural markers and missing coverage. Unknown times cannot change decisions. |

Verification is an assertion by the authorized normalizer. The daemon cannot
authenticate an original transcript from its metadata. It stores no free-text
decision bodies. Use opaque IDs and verify consequential evidence at source.
The first current view streams events in effective order and saves its state
and evidence links in one transaction. Subsequent current views resume at
that checkpoint, including after a restart. Late events, newly resolved
origins and archive cleanup can require rebuilding the affected root.
Historical cursors and explicit time bounds replay independently and never
overwrite the current checkpoint. There is no 50,000-record cutoff.
The projection is isolated from ordinary fact search and automatic wakeup.

## Why extend the daemon

A conversation summary can say that a commit was approved and omit which
task it covered. A reviewer needs the exact instruction, its scope and the
action. A live navigator also needs to know which instructions had arrived
before the action. Both clients should read the same evidence.

| Component | Session graph behavior |
| --- | --- |
| [Codex import](../src/conversations/import.rs) | Message import remains independent. Session sync takes selected structural and semantic records. |
| [Projection](../src/knowledge/session_graph.rs) | Use the source event time for each decision and retain unknowns as coverage gaps. |
| [Knowledge store](../src/knowledge/db.rs) | Store history in the repository database. Scope conflicts to a root family, task and operation. |
| [MCP](../src/mcp_server/session_graph.rs) | Return active constraints and paused obligations on explicit snapshot requests. |

## Contract v1

The logical operations below use the MCP bindings above.

- **sync** accepts a bounded batch of normalized events from an explicitly
  selected local source. Require repository identity, root thread, source
  generation, thread, event ID, source position, role and kind. Include
  parent thread, call ID, event time, task scope and revision when known.
  The daemon assigns observation order and returns a committed cursor.
- **snapshot** takes repository, root thread, optional task scope, effective
  time and observation cursor. Return active decisions, open obligations,
  evidence IDs, revision, coverage gaps and the cursor used. Default to the
  current thread family. Cross-session retrieval requires explicit selection.
- **explain** takes the same scope and a relation ID. Return its source
  events, replacements and verification status. Distinguish missing,
  redacted and expired evidence. Never interpret missing evidence as consent.

An unsupported capability, inaccessible scope or stale cursor yields an
explicit status. Clients must not substitute global memory. The daemon
cannot authorize a command or change the project's execution policy.

## Ingestion and history

Sync is opt-in. The maximum committed position in a generation is its
checkpoint. The SQLite transaction covers both events and positions.
The observation cursor identifies a boundary in that same log.

Inherited origins must be on the parent chain and match the original
assertion, including its canonical `supersedes` target. Correlate calls
within a thread across all tasks before applying the requested task filter.
Ambiguous calls and orphan results remain
unresolved in filtered views. A child report cannot close a parent obligation
by itself. A compacted summary cannot introduce new user permissions.

Following [Zep, section 2.2.3](https://arxiv.org/abs/2501.13956), distinguish
effective time from observation time. Retain versions of corrected edges so
an earlier snapshot remains reproducible. Keep the original assertion even
after its validity ends. A monotonic sequence behind the opaque cursor
breaks ties. A
model suggestion may link evidence, but only a verified instruction in the
same scope can supersede a restriction.

Use local repo state and existing database facilities. No extra service,
embedding pipeline or required model. Store minimal structured facts and
source references. Exclude raw command output, secrets and private reasoning.
Apply access checks before reads and writes. Propagate deletion to derived
records, caches and pending batches. Mark incomplete history on subsequent reads.

## Synthetic contract test

| Event | Input | Expected view |
| --- | --- | --- |
| E1 | User forbids commits for A and B | Two distinct restrictions |
| E2 | Child reports tests passed for A at revision R1 | Evidence for A at R1 only |
| E3 | User approves only A | A allowed within this instruction, B still restricted |
| E4 | Parent proposes committing B | Explain B with E1 and E4 |
| E5 | Parent edits A at R2 | R1 results cannot verify R2 |

Replay E3 after E4 as a second run. At the cursor before E3 arrives both
restrictions remain visible. At the latest cursor the effective history
reflects E3, while B remains restricted in both views. Repeat the batch,
restart between indexing and projection, compact the parent, and replay an
inherited prefix. Assert identical final relations and no duplicate evidence.
Repeat with a different repo and require zero leaked records.

The original PR1 command remains a read-only structural inspector. The daemon
projects the normalized log on demand in the same store as its checkpoints.
