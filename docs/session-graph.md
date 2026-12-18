# Session graph for coding agents

Design proposal for the Docdex daemon. The companion [skill proposal](https://github.com/catalinux/codex-skill/pull/6)
covers interruption policy and retrospective review. The capability below is
proposed and unavailable until implemented and tested. The separate
[offline structural replay](session-replay.md) implements the PR1 inspection
foundation; it does not advertise `session_graph_v1` or implement sync,
snapshot, explain, persistence or semantic decisions.

## Why extend the daemon

A conversation summary can say that a commit was approved and omit which
task it covered. A reviewer needs the exact instruction, its scope and the
action. A live navigator also needs to know which instructions had arrived
before the action. Both clients should read the same evidence.

| Existing component | Proposed change |
| --- | --- |
| [Codex import](../src/conversations/import.rs) | Keep message import compatible. Capture tool calls, results, delegation, agent replies and compaction boundaries in a separate event projection. The current response item filter accepts messages only. |
| [Fact extraction](../src/conversations/extract.rs) | Use the source event time for each decision. The current candidate builder uses the last message time. Preserve unknown times explicitly. |
| [Knowledge store](../src/knowledge/db.rs) and [ontology](../src/knowledge/ontology.rs) | Reuse repo storage, episode evidence and temporal edges. Scope conflict checks to the same task and operation before applying cardinality rules. |
| [Wakeup](../src/conversations/recall.rs) | Include active constraints, paused obligations and unresolved evidence only when the caller requests the session view. |

## Proposed contract v1

Advertise `session_graph_v1` through capability negotiation after the replay
tests pass. The names below describe logical operations. Transport bindings
can follow the existing MCP or HTTP conventions.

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

Start with opt-in replay. Add incremental reads only after replay is stable.
Checkpoint complete JSONL lines per source generation. Commit event records
and offsets together. If graph updates use a separate database, replay a
durable pending batch idempotently and publish the snapshot cursor only
after projection succeeds. A truncated or replaced file needs a fresh
generation. Retry incomplete final lines on the next read.

Deduplicate by canonical origin, including inherited prefixes across forks.
Use call IDs within a thread to join results. Keep ambiguous origins and
orphan results unresolved. A child report cannot close a parent obligation
by itself. A compacted summary cannot introduce new user permissions.

Following [Zep, section 2.2.3](https://arxiv.org/abs/2501.13956), distinguish
effective time from observation time. Retain versions of corrected edges so
an earlier snapshot remains reproducible. Keep the original assertion even
after its validity ends. Use a monotonic observation cursor for ties. A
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

Ship the read-only replay and evidence checks first. Evaluate incremental
latency, storage and missed events before enabling a live integration.
Keep semantic classification and alert evaluation in the companion pilot.

## Implementation stages after PR1

- PR2 is limited to incremental persistence, checkpoints and idempotent replay.
- PR3 adds KnowledgeStore projection.
- PR4 adds semantic interpretation.

The structural replay command and its delegation-link correction do not implement
these later stages or advertise `session_graph_v1`.
