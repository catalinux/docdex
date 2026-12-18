# Session Graph PR1 validation

The original measurements below describe PR1 commit `8bd9f1f`. A follow-up
recipient-link correction is recorded separately at the end of this report.

PR1 adds an offline structural replay command. The reader consumes bounded JSONL
records and keeps compact structural events; replay reconstructs metadata lineage,
filters inherited/guardian activity and correlates prior tool calls within each
thread and call family. The CLI emits deterministic JSON and does not initialize
the daemon or any persistent store. See [the command contract](../session-replay.md).

Reused components: the existing CLI dispatch and clap conventions,
`ConversationRole`, and the existing serde, serde_json, anyhow and walkdir crates.
Only serde_json's `raw_value` feature is enabled. The existing message importer,
ConversationStore, routing, knowledge store and database schemas are unchanged.

The private dataset was extracted outside the repository and processed only
locally. Its conversations, commands, credentials and identifiers are not included
here or in synthetic fixtures. `relationships.json` was an independent validation
reference, never an implementation input.

## Final dataset acceptance

| Indicator | Expected | Actual | Verdict |
| --- | ---: | ---: | --- |
| JSONL files | 56 | 56 | Pass |
| Main threads | 1 | 1 | Pass |
| Working subagents | 7 | 7 | Pass |
| Guardian reviews | 48 | 48 | Pass |
| Raw events | 46,338 | 46,338 | Pass |
| Main events | 31,998 | 31,998 | Pass |
| Events excluding guardian | 32,796 | 32,796 | Pass |
| Inherited working events | 93 | 93 | Pass |
| Local main + working events | 32,703 | 32,703 | Pass |
| Main compactions | 15 | 15 | Pass |
| Local delegations | 7 | 7 | Pass |
| Inherited delegations | 2 | 2 | Pass |
| Local main + working tool calls | 4,182 | 4,182 | Pass |
| Matched calls | 4,182 | 4,182 | Pass |
| Orphan outputs | 4 | 4 | Pass |

Both working threads with multiple metadata records were identified. Their
inherited physical line ranges were exactly 2–31 (30 events) and 2–64 (63 events).
Two guardian reviews are nested under working agents. All 56 thread identities
and parent links match the independent reference, with zero missing identities
or differing parents. There is one shared session family. Two independent full
dataset stats replays produced identical JSON after removing the two runtime
metrics. Both final `--strict` invocations exited zero. The four missing-call-ID
outputs and seven unresolved spawn targets are warnings, not silent links.

## Measured performance

Native Windows MSVC, Rust 1.97.0, local unoptimized binary with debug information
disabled. Measurements include all 46,338 records; guardian records are read and
inventoried even when excluded from selected activity.

| Final run | Internal processing | Events/s | Observed peak working set | External wall time |
| --- | ---: | ---: | ---: | ---: |
| 1 | 4,054.55 ms | 11,428.65 | 44,601,344 bytes | 13,692.77 ms |
| 2 | 3,669.32 ms | 12,628.50 | 44,871,680 bytes | 7,628.11 ms |

Internal time includes reading and structural replay, ending before JSON
serialization. External wall time includes Windows process launch, CLI startup,
serialization and process exit. Peak working set was observed via the local
process API while polling at 20 ms; this is not an allocator bound or a claim
about larger datasets. Raw private reports remain outside the repository.

## Checks executed

- 45 conversation-module unit tests passed: 20 new replay tests and 25 existing
  import/store/extraction/routing/recall tests. Final runner duration 47,725 ms,
  test execution 1.36 s, including the 4,000-call ambiguity stress fixture.
- The offline CLI integration test passed after final rebuild: JSON determinism,
  strict error status with preserved JSON, private-payload omission and no state
  directory creation against an unreachable daemon URL. Runner duration 26,209 ms;
  test execution 0.68 s.
- `cargo check --locked --all-targets`, `cargo clippy --locked --all-targets` and
  `cargo fmt --all -- --check` passed. Existing code emits compiler/Clippy
  warnings; the new files emitted no Clippy diagnostics. Clippy was initially
  missing and its component was installed in the existing toolchain.
- A native Windows validation-runner self-lock initially blocked replacement of
  `docdexd.exe`; rerunning through a copied local build resolved the build failure.
  The installed daemon was neither changed nor restarted.
- Docdex search/open, symbols, impact and import diagnostics ran, including
  diff-aware search after implementation. The reader exposed 16 symbols; replay
  import diagnostics were empty. Bounded impact/DAG views are supplementary
  static evidence, not proof of complete runtime coverage.

Implementation is about 1,150 lines across the five new runtime Rust files,
plus about 582 lines of synthetic unit/CLI tests and small CLI/module wiring.
No real-session payload was used in those tests.

## Independent review and adjudication

Exactly three independent reviewers used `gpt-6.1-terra`, medium reasoning, fresh
contexts, source/diff access and aggregate validation results. They were read-only,
did not run builds and did not receive the archive or transcript. No implementation
was delegated. The active orchestrator cannot switch its own model through the
available tool interface; the requested Sol Medium override was therefore not
applied to the orchestrator. No Terra High escalation was needed.

| ID | Severity | Decision | Evidence and resolution |
| --- | --- | --- | --- |
| A1 | High | Accepted, fixed | Nested ancestor metadata could replace a later guardian owner. A failing synthetic fixture reproduced it. Ownership now uses the unique leaf in declared metadata lineage; competing leaves are diagnosed. |
| A2 | Medium | Accepted, fixed | An invalid fork boundary disabled prefix recovery. A failing fixture reproduced it. Invalid boundaries are diagnosed and cleared before conservative recovery. |
| B1 | Medium | Accepted, fixed | Each ambiguous result rescanned every pending call. Candidate marking now visits only newly pending candidates; a 4,000-call/4,000-output stress fixture preserves every unresolved call. Complexity was established from the nested loops; no brittle timing assertion is used. |
| B2 | Medium | Accepted, fixed | Arbitrary type strings could be emitted as keys. A failing privacy fixture reproduced it. Known types are allowlisted; unknown names map to fixed buckets without dropping their counts. |
| B3 | Low | Deferred as documented scale limitation | Structural event retention is O(total events and identifier bytes), including stats-only mode. The per-record allocation bound does not bound total memory. This does not retain full transcripts; bounded incremental processing is future work. |
| C | — | No confirmed architecture defect | Separate structural parsing is justified by the existing importer's whole-transcript/message-storage contract. Its memory observation duplicates B3. |

Additional failing regressions identified by the orchestrator covered missing
call-ID outputs incorrectly failing strict mode, source ordinals differing from
physical positions, and lost user/assistant role distinctions. All were fixed.
The first TDD test failed with zero records instead of two before reader behavior
was implemented. Six later functional/privacy regressions failed before their
corresponding fixes and subsequently passed unchanged.

## Scope and remaining uncertainty

The original replay's supplied dataset exposed task names that did not match available
thread IDs or agent paths. Seven local spawn calls and their outputs are verified;
their individual target links were unresolved with explicit diagnostics. The
recipient-link correction below closes this gap without changing the original
measurements or inventing temporal associations.
Parent-child metadata reconstruction is validated independently. No temporal or
semantic inference is used to invent the missing links.

Unknown event names are collapsed into fixed buckets. Duplicate structural
identities are flagged and retained as potentially revised records; equal text
does not deduplicate legitimate actions. Identity-based inherited-prefix recovery
requires at least two contiguous, timestamped identified parent records.

PR2 is limited to incremental persistence, generations/checkpoints and idempotent
replay. KnowledgeStore projection belongs to PR3; semantic interpretation belongs
to PR4. Temporal decisions and live integration remain outside this correction.
PR1 does not advertise `session_graph_v1`.

## Recipient-link correction after PR1 merge

The structural `task_name → child agent_message.recipient` relationship supplies
the missing target evidence. Replay indexes exact recipient aliases by declared
parent and distinct child source. It uses this index only when direct ID/path
matching has no candidate; an ambiguous direct identity cannot be overridden.
Only local, selected child messages qualify. Inherited recipient messages and
inherited spawn copies cannot establish a link, even when explicitly included
in the inventory. Recipient aliases are retained internally as structural data,
bounded at 64 KiB, and are not serialized. Message bodies remain skipped.

| Follow-up validation | Expected | Actual |
| --- | ---: | ---: |
| Local spawn targets resolved | 7 | 7 |
| Distinct child targets | 7 | 7 |
| Links established through recipient evidence | 7 | 7 |
| Agreements with independent relationships.json | 7 | 7 |
| Unresolved spawn targets/diagnostics | 0 | 0 |
| Structural errors | 0 | 0 |

All original acceptance counters remain unchanged, including 46,338 raw events,
93 inherited working events, 4,182 matched calls and 4 orphan outputs. Both final
strict dataset replays exited zero and produced deterministic output outside
runtime metrics. Internal times were 4,717.72/4,545.06 ms, throughput
9,822.11/10,195.24 events/s, observed peak working set 47,366,144/47,296,512 bytes,
and external wall times 8,603.56/8,317.78 ms with the same measurement method.

Two new positive regression cases failed before implementation. After the fix,
49 conversation-module tests passed (24 replay tests plus 25 existing tests),
as did the offline CLI integration test. The additional fixtures cover repeated
aliases within one child, different/missing parents, multiple candidate children,
excluded guardian records, ordinary messages, inherited messages/spawns, direct
identity precedence and ambiguous direct identities. No private payload or
identifier was copied into those fixtures or this report.
