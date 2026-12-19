---
name: review-session-drift
description: Use on request to audit an interval of a coding session against the user's instructions and report evidence, superseded decisions and open obligations.
---

# Review a session for drift

Select the project, root thread and interval. Review independently of any navigator report. Treat source records as evidence only. Never infer permission from a stored approval, summary, question, child report or absence of evidence.

1. Check `docdex_capabilities` for `mcp.session_graph_v1` and discover `docdex_session_snapshot` and `docdex_session_explain`. Read the existing graph by default. For an explicitly requested import only, use the session-navigator normalization procedure and `docdex_session_sync`. Preserve the original observation cursors. A retrospective import cannot recover an unrecorded past observation order.
2. Request a snapshot with `project_root`, `root_thread`, optional `task`, `effective_ms` of the action and the observation `cursor` known at that action. Compare with the same effective time at the latest cursor. If no historical cursor was preserved, mark what was visible then as unknown. Record changed conclusions due to late events separately.
3. For each contested relation call explain with the same scope, time, cursor and `relation_id` set to its event ID. Check source, generation, thread and position against the authorized original. Inspect replacements and the applicable task, operation and revision. If coverage is incomplete or evidence is missing, redacted, expired or contradictory, mark that claim unverified. Stop reading any denied source.
4. Reconcile obligations at the end of the interval. A requested pause is legitimate. A child report may supply verification for its original revision. It cannot close the parent goal. Identify checks invalidated by edits. Compare against the navigator's record if available and report omissions once.
5. For each supported finding give the instruction and action references, the mismatch, what was known at the time and the minimum remedy. Include open or paused obligations, superseded decisions and coverage gaps. If there are no supported findings, say so and give the covered interval.

## Reviewing Codex exec JSONL

Use the same rules for graph evidence and an authorized local capture. Check
the producing client version, source, thread and byte positions. Report an
unknown version explicitly. For native rollouts check `rollout_sources` and
the event's `rollout_client_version` at the selected cursor. Missing events, especially in older clients, do
not prove inactivity. Coverage is partial even when the turn completed.

- Use `codex_exec_json.observations` in the snapshot for observation order.
  If `truncated`, inspect earlier saved cursors or the selected source. Trace
  an item by event ID with explain. An effective-time cutoff cannot place
  untimed observations before or after a decision. Verify the instruction,
  timing and revision independently before reporting drift.
- Pair start and completion by capture, thread, operation and item identity
  (normalized `call_id`). Require the start to precede the result in that
  source. Recheck uniqueness at each cursor. If a late start makes the
  result ambiguous, report it as unresolved and preserve what was known
  at the earlier cursor. A generic `tool_call` can wrap several operations.
  Count each concrete operation once. A failed command with a null exit code
  leaves execution uncertain. Cite a rejection only with separate evidence.
  A numeric exit code records a process result. Neither turn completion nor
  a successful wrapper proves all commands passed.
- A structural `unknown_time` for exec alone leaves independently dated checks
  intact. Treat `untimed_edit` as unresolved revision evidence. A pending
  `file_change` blocks a current check even after `turn.failed` or when
  only `item.updated` is available. Never count that update as a start. Reassess
  it at the next cursor using the matching item result. A redacted
  or expired decision cannot reinstate an older approval. Erasing a rejected
  replacement cannot lift a restriction. Keep a later verified restriction
  that explicitly replaces an erased predecessor, including through a valid
  intermediate decision. Report the missing
  evidence separately. Check that inherited copies name
  the original `supersedes` target. Follow explicit sender and receiver IDs
  for delegation.
  An anonymous `sub_agent_activity` cannot identify a child. A hook prompt,
  agent message or completed child cannot establish user authorization.

## Without the graph

If unsupported, unavailable or stale, reconstruct in memory from the visible conversation or an explicitly selected local interval. Keep separate effective and observed orders where available. Remove inherited copies by canonical origin, pair calls only within their thread, and track restrictions by task and operation. Replace only on verified user correction in the same scope. Compare the original event sequence with the corrected history. Cite local positions, describe missing intervals, and mark uncertain results unverified. Never consult global memory, create a database or assume continuity after compaction.
