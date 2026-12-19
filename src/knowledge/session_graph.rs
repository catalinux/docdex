//! Versioned, repository-local evidence. The event log is the projection source:
//! no copy in the unscoped fact search, and no second commit or pending queue.
use super::KnowledgeStore;
use anyhow::{ensure, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use uuid::Uuid;

#[cfg(test)]
#[path = "session_graph_tests.rs"]
mod tests;

#[cfg(test)]
thread_local! { static REPLAYED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS session_events(
 observed INTEGER PRIMARY KEY AUTOINCREMENT,
 cursor TEXT UNIQUE NOT NULL,
 root TEXT NOT NULL, thread TEXT NOT NULL, parent TEXT,
 source TEXT NOT NULL, generation TEXT NOT NULL, position INTEGER NOT NULL,
 part INTEGER NOT NULL, event_id TEXT NOT NULL, archive_id TEXT, payload TEXT,
 unavailable TEXT,
 UNIQUE(root, event_id), UNIQUE(root, source, generation, position, part)
);
CREATE INDEX IF NOT EXISTS session_by_root ON session_events(root, observed);
CREATE INDEX IF NOT EXISTS session_by_thread ON session_events(root, thread);
CREATE INDEX IF NOT EXISTS session_by_archive ON session_events(archive_id);
CREATE TABLE IF NOT EXISTS session_erased(
 observed INTEGER PRIMARY KEY REFERENCES session_events(observed) ON DELETE CASCADE,
 effective_ms INTEGER, scope_key TEXT NOT NULL, replacement_rule TEXT
);
CREATE TABLE IF NOT EXISTS session_positions(
 root TEXT NOT NULL, source TEXT NOT NULL, generation TEXT NOT NULL,
 position INTEGER NOT NULL, part INTEGER NOT NULL, event_id TEXT NOT NULL,
 PRIMARY KEY(root,source,generation,position,part)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS session_checkpoints(
 root TEXT PRIMARY KEY, observed INTEGER NOT NULL, state TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS session_links(
 root TEXT NOT NULL, event_id TEXT NOT NULL, target TEXT NOT NULL, replacement INTEGER NOT NULL,
 PRIMARY KEY(root,event_id,replacement)
) WITHOUT ROWID;";

pub(super) fn migrate_positions(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "INSERT OR IGNORE INTO session_positions
        SELECT root,source,generation,position,part,event_id FROM session_events;",
    )?;
    Ok(())
}

fn decision_scope(root: &str, task: &str, operation: &str) -> String {
    format!("{:x}", Sha256::digest(format!("{root}#{task}#{operation}")))
}

// A removed assertion can still be the target of an explicit replacement.
// Retain the opaque ID and replacement constraint, never a usable instruction.
#[derive(Serialize, Deserialize)]
enum DecisionHead {
    Live(Box<Event>),
    Erased { id: String, restrictive: bool },
}

impl DecisionHead {
    fn id(&self) -> &str {
        match self {
            Self::Live(event) => &event.event_id,
            Self::Erased { id, .. } => id,
        }
    }

    fn live(&self) -> Option<&Event> {
        match self {
            Self::Live(event) => Some(event),
            Self::Erased { .. } => None,
        }
    }

    fn restrictive(&self) -> bool {
        match self {
            Self::Live(event) => event.kind == Kind::Restrict,
            Self::Erased { restrictive, .. } => *restrictive,
        }
    }
}

// Evaluate the same rule for live and erased assertions. Storing only whether
// a replacement succeeded would be wrong if an older event arrives later.
#[derive(Serialize, Deserialize)]
enum ReplacementRule {
    Always,
    Never,
    Named {
        target_digest: String,
        can_lift: bool,
        #[serde(default)]
        restrictive: Option<bool>,
    },
}

impl ReplacementRule {
    fn for_event(e: &Event) -> Self {
        match e.supersedes.as_deref() {
            Some(target) => Self::Named {
                target_digest: format!("{:x}", Sha256::digest(target)),
                can_lift: e.kind != Kind::Decision,
                restrictive: Some(e.kind == Kind::Restrict),
            },
            None if e.kind == Kind::Restrict => Self::Always,
            None => Self::Never,
        }
    }

    fn restrictive(&self) -> bool {
        match self {
            Self::Always => true,
            Self::Never => false,
            // Before v8 a named approval and restriction shared can_lift=true.
            // Only a generic decision (false) is known to be non-restrictive.
            Self::Named {
                restrictive,
                can_lift,
                ..
            } => restrictive.unwrap_or(*can_lift),
        }
    }

    fn replaces(&self, old: &DecisionHead) -> bool {
        match self {
            Self::Always => true,
            Self::Never => false,
            Self::Named {
                target_digest,
                can_lift,
                ..
            } => {
                (*can_lift || !old.restrictive())
                    && *target_digest == format!("{:x}", Sha256::digest(old.id()))
            }
        }
    }
}

// Keep a tombstone so a replay cannot resurrect deleted evidence or silently
// make an earlier permission applicable again.
pub(super) fn forget_session(tx: &Connection, session: &str, reason: &str) -> Result<()> {
    // Preserve the ordering boundary without retaining the erased decision.
    // Cleanup can precede the very first snapshot.
    let mut decisions = tx.prepare(
        "SELECT observed,root,payload FROM session_events
         WHERE (archive_id=?1 OR root=?1 OR thread=?1) AND thread=root
         AND json_extract(payload,'$.kind') IN ('restrict','approve','decision')",
    )?;
    let mut rows = decisions.query([session])?;
    while let Some(row) = rows.next()? {
        let e: Event = serde_json::from_str(&row.get::<_, String>(2)?)?;
        if e.verified && e.role == Role::User && !e.inherited {
            if let (Some(ms), Some(task), Some(operation)) = (e.effective_ms, &e.task, &e.operation)
            {
                let key = decision_scope(&row.get::<_, String>(1)?, task, operation);
                let rule = serde_json::to_string(&ReplacementRule::for_event(&e))?;
                tx.execute(
                    "INSERT INTO session_erased(observed,effective_ms,scope_key,replacement_rule)
                     VALUES (?1,?2,?3,?4)",
                    params![row.get::<_, i64>(0)?, ms, key, rule],
                )?;
            }
        }
    }
    for sql in [
        "DELETE FROM session_checkpoints WHERE root IN (SELECT root FROM session_events WHERE archive_id=?1 OR root=?1 OR thread=?1)",
        "DELETE FROM session_links WHERE root IN (SELECT root FROM session_events WHERE archive_id=?1 OR root=?1 OR thread=?1)",
    ] {
        tx.execute(sql, [session])?;
    }
    tx.execute(
        "UPDATE session_events SET payload=NULL, unavailable=?2
        WHERE archive_id=?1 OR root=?1 OR thread=?1",
        [session, reason],
    )?;
    Ok(())
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Role {
    User,
    Assistant,
    Tool,
    System,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Restrict,
    Approve,
    Decision,
    Open,
    Pause,
    Resume,
    Close,
    Action,
    Edit,
    Verify,
    Delegate,
    Call,
    Result,
    Compact,
    Message,
    Gap,
}

// A bounded, text-free projection of the CLI transport. In particular there
// is no field for a command, prompt, path, tool arguments or tool output.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ExecObservation {
    client_version: String,
    event: String,
    status: Option<String>,
    exit_code: Option<i32>,
    tool: Option<String>,
    phase: Option<String>,
    activity: Option<String>,
    severity: Option<String>,
    change_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    receiver_thread_ids: Vec<String>,
}

impl ExecObservation {
    fn validate(&self, e: &Event) -> Result<()> {
        let stage = self.event.as_str();
        let call_operation = matches!(
            e.operation.as_deref(),
            Some(
                "command_execution"
                    | "file_change"
                    | "mcp_tool_call"
                    | "collab_tool_call"
                    | "web_search"
                    | "tool_call"
            )
        );
        let spawn = e.operation.as_deref() == Some("collab_tool_call")
            && self.tool.as_deref() == Some("spawn_agent");
        let valid_stage = match e.kind {
            Kind::Call | Kind::Delegate => {
                stage == "item.started"
                    && e.role == Role::Assistant
                    && (e.kind == Kind::Delegate) == spawn
                    && matches!(self.status.as_deref(), None | Some("in_progress"))
            }
            Kind::Result => {
                stage == "item.completed"
                    && e.role == Role::Tool
                    && matches!(
                        self.status.as_deref(),
                        None | Some("completed" | "failed" | "interrupted")
                    )
            }
            Kind::Message if call_operation => stage == "item.updated",
            Kind::Message => matches!(
                stage,
                "turn.started"
                    | "thread.started"
                    | "turn.failed"
                    | "turn.completed"
                    | "error"
                    | "item.started"
                    | "item.updated"
                    | "item.completed"
            ),
            Kind::Gap => true,
            _ => false,
        };
        ensure!(valid_stage, "inconsistent exec stage");
        if matches!(e.kind, Kind::Call | Kind::Delegate | Kind::Result) {
            ensure!(call_operation, "invalid exec operation");
        }
        ensure!(
            self.exit_code.is_none()
                || (e.kind == Kind::Result && e.operation.as_deref() == Some("command_execution")),
            "unexpected exit code"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Event {
    event_id: String,
    position: i64,
    #[serde(default)]
    part: u16,
    effective_ms: Option<i64>,
    role: Role,
    kind: Kind,
    task: Option<String>,
    operation: Option<String>,
    revision: Option<String>,
    call_id: Option<String>,
    supersedes: Option<String>,
    origin_id: Option<String>,
    #[serde(default)]
    verified: bool,
    #[serde(default)]
    inherited: bool,
    // Keep legacy payload bytes stable for idempotent retries.
    #[serde(skip_serializing_if = "Option::is_none")]
    codex_exec_json: Option<ExecObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rollout_client_version: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Batch {
    root_thread: String,
    thread: String,
    parent_thread: Option<String>,
    source: String,
    generation: String,
    archive_id: Option<String>,
    events: Vec<Event>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct View {
    root_thread: String,
    task: Option<String>,
    effective_ms: Option<i64>,
    cursor: Option<String>,
    relation_id: Option<String>,
}

fn valid(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 160
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-:/@".contains(&b))
}

impl Batch {
    pub(crate) fn check_archive(&self, conn: &Connection) -> Result<()> {
        if let Some(id) = &self.archive_id {
            ensure!(conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM conversation_sessions WHERE id=?1 AND redacted_at_ms IS NULL)",
                [id], |r|r.get::<_,bool>(0))?, "archive unavailable");
        }
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        ensure!((1..=256).contains(&self.events.len()), "invalid batch size");
        ensure!(
            [
                &self.root_thread,
                &self.thread,
                &self.source,
                &self.generation
            ]
            .into_iter()
            .chain(self.parent_thread.iter())
            .chain(self.archive_id.iter())
            .all(|id| valid(id)),
            "invalid source identity"
        );
        ensure!(
            (self.thread == self.root_thread) == self.parent_thread.is_none(),
            "invalid thread lineage"
        );
        for e in &self.events {
            ensure!(
                e.position >= 0
                    && valid(&e.event_id)
                    && [
                        &e.task,
                        &e.operation,
                        &e.revision,
                        &e.call_id,
                        &e.supersedes,
                        &e.origin_id,
                        &e.rollout_client_version
                    ]
                    .into_iter()
                    .flatten()
                    .all(|id| valid(id)),
                "invalid event"
            );
            use Kind::*;
            if let Some(exec) = &e.codex_exec_json {
                exec.validate(e)?;
                ensure!(
                    e.effective_ms.is_none()
                        && e.rollout_client_version.is_none()
                        && !e.verified
                        && !e.inherited
                        && e.role != Role::User
                        && e.task.is_none()
                        && e.revision.is_none()
                        && valid(&exec.client_version)
                        && valid(&exec.event)
                        && exec.receiver_thread_ids.len() <= 256
                        && exec.receiver_thread_ids.iter().all(|id| valid(id))
                        && [
                            &exec.status,
                            &exec.tool,
                            &exec.phase,
                            &exec.activity,
                            &exec.severity
                        ]
                        .into_iter()
                        .flatten()
                        .all(|v| valid(v)),
                    "invalid exec observation"
                );
            }
            ensure!(
                e.inherited || e.origin_id.is_none(),
                "unexpected inherited origin"
            );
            ensure!(
                e.supersedes.is_none() || matches!(e.kind, Restrict | Approve | Decision),
                "unexpected replacement"
            );
            if !matches!(e.kind, Message | Compact | Gap | Delegate | Call | Result) {
                ensure!(
                    e.task.is_some() && e.operation.is_some(),
                    "missing task or operation"
                );
            }
            if matches!(e.kind, Delegate | Call | Result) {
                ensure!(e.call_id.is_some(), "missing call id");
            }
            if matches!(e.kind, Edit | Verify) {
                ensure!(e.revision.is_some(), "missing revision");
            }
        }
        Ok(())
    }
}

impl KnowledgeStore {
    pub(crate) fn session_sync(&self, batch: Batch) -> Result<Value> {
        batch.validate()?;
        let _guard = self.lock.lock();
        let _file = self.lock_exclusive()?;
        let mut conn = self.open_connection()?;
        let tx = conn.transaction()?;
        let root = &batch.root_thread;
        if let Some(parent) = &batch.parent_thread {
            // Requiring an existing parent and immutable ancestry prevents cycles.
            ensure!(
                parent != &batch.thread
                    && tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM session_events WHERE root=?1 AND thread=?2)",
                        params![root, parent],
                        |r| r.get::<_, bool>(0)
                    )?,
                "unknown parent"
            );
        }
        if let Some(parent) = tx
            .query_row(
                "SELECT parent FROM session_events
            WHERE root=?1 AND thread=?2 LIMIT 1",
                params![root, batch.thread],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
        {
            ensure!(parent == batch.parent_thread, "conflicting parent");
        }
        if let Some((thread, archive)) = tx
            .query_row(
                "SELECT e.thread,e.archive_id FROM session_positions p JOIN session_events e
             ON e.root=p.root AND e.event_id=p.event_id
             WHERE p.root=?1 AND p.source=?2 AND p.generation=?3 LIMIT 1",
                params![root, batch.source, batch.generation],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
            )
            .optional()?
        {
            ensure!(
                thread == batch.thread && archive == batch.archive_id,
                "conflicting source generation"
            );
        }
        let mut inserted = 0;
        for e in &batch.events {
            let located = tx.prepare_cached("INSERT INTO session_positions VALUES (?1,?2,?3,?4,?5,?6)
                ON CONFLICT(root,source,generation,position,part) DO UPDATE SET event_id=excluded.event_id
                WHERE event_id=excluded.event_id")?.execute(params![root,batch.source,batch.generation,
                    e.position,e.part,e.event_id])?;
            ensure!(located == 1, "conflicting source position");
            let payload = serde_json::to_string(e)?;
            let previous = tx
                .prepare_cached(
                    "SELECT payload,source,thread,archive_id FROM session_events
                WHERE root=?1 AND event_id=?2",
                )?
                .query_row(params![root, e.event_id], |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                })
                .optional()?;
            if let Some((old, source, thread, archive)) = previous {
                // Older rollout batches did not carry provenance. A retry may
                // add that field only, without rewriting historical evidence.
                let mut same = old.as_ref() == Some(&payload);
                if !same && old.is_some() && e.rollout_client_version.is_some() {
                    let mut legacy = e.clone();
                    legacy.rollout_client_version = None;
                    same = old.as_ref() == Some(&serde_json::to_string(&legacy)?);
                }
                ensure!(
                    same && source == batch.source
                        && thread == batch.thread
                        && archive == batch.archive_id,
                    "conflicting or unavailable event"
                );
                continue;
            }
            tx.prepare_cached(
                "INSERT INTO session_events
                (cursor,root,thread,parent,source,generation,position,event_id,archive_id,payload,part)
                VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)")?.execute(
                params![
                    Uuid::new_v4().to_string(),
                    root,
                    batch.thread,
                    batch.parent_thread,
                    batch.source,
                    batch.generation,
                    e.position,
                    e.event_id,
                    batch.archive_id,
                    payload,
                    e.part
                ],
            )?;
            inserted += 1;
        }
        let checkpoint: i64 = tx.query_row(
            "SELECT MAX(position) FROM session_positions
            WHERE root=?1 AND source=?2 AND generation=?3",
            params![root, batch.source, batch.generation],
            |r| r.get(0),
        )?;
        let cursor: String = tx.query_row(
            "SELECT cursor FROM session_events
            WHERE root=?1 ORDER BY observed DESC LIMIT 1",
            [root],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(json!({"status":"ok","inserted":inserted,"cursor":cursor,"checkpoint":checkpoint}))
    }

    pub(crate) fn session_view(&self, view: View, explain: bool) -> Result<Value> {
        ensure!(
            valid(&view.root_thread)
                && view
                    .task
                    .iter()
                    .chain(view.relation_id.iter())
                    .all(|id| valid(id))
                && explain == view.relation_id.is_some(),
            "invalid session view"
        );
        // Publishing a checkpoint and its evidence links is one transaction.
        let _guard = self.lock.lock();
        let _file = self.lock_exclusive()?;
        let mut conn = self.open_connection()?;
        let tx = conn.transaction()?;
        let root = &view.root_thread;
        let latest = tx
            .query_row(
                "SELECT observed,cursor FROM session_events WHERE root=?1
            ORDER BY observed DESC LIMIT 1",
                [root],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        let Some((head, head_cursor)) = latest else {
            return Ok(
                json!({"status":if view.cursor.is_some() {"stale_cursor"} else {"missing"}}),
            );
        };
        let cursor = view.cursor.as_ref().unwrap_or(&head_cursor);
        let end = if cursor == &head_cursor {
            head
        } else {
            let Some(end) = tx
                .query_row(
                    "SELECT observed FROM session_events WHERE root=?1 AND cursor=?2",
                    params![root, cursor],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
            else {
                return Ok(json!({"status":"stale_cursor"}));
            };
            end
        };
        let current = end == head && view.effective_ms.is_none();
        let (mut state, mut after) = if current {
            load_checkpoint(&tx, root)?
        } else {
            (Projection::default(), 0)
        };
        if after < end {
            if after > 0
                && (state.needs_replay(&tx, root, after)?
                    || tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM session_events WHERE root=?1 AND observed>?2
                 AND json_extract(payload,'$.effective_ms') < ?3)",
                        params![root, after, state.last_ms],
                        |r| r.get::<_, bool>(0),
                    )?)
            {
                // A late event can change earlier matches, replacements and alerts.
                state = Projection::default();
                after = 0;
            }
            if current && after == 0 {
                tx.execute("DELETE FROM session_links WHERE root=?1", [root])?;
            }
            let mut stmt = tx.prepare(
                "SELECT thread,event_id,payload,unavailable,source,erased.scope_key,erased.effective_ms,generation,erased.replacement_rule
                 FROM session_events LEFT JOIN session_erased AS erased USING(observed)
                 WHERE root=?1 AND observed>?2 AND observed<=?3
                 ORDER BY coalesce(json_extract(payload,'$.effective_ms'),erased.effective_ms),observed",
            )?;
            let mut rows = stmt.query(params![root, after, end])?;
            while let Some(row) = rows.next()? {
                #[cfg(test)]
                REPLAYED.with(|count| count.set(count.get() + 1));
                let Some(payload) = row.get::<_, Option<String>>(2)? else {
                    if let Some(key) = row.get::<_, Option<String>>(5)? {
                        if key == "*" {
                            // Pre-migration erasures have no recoverable scope.
                            state.legacy_erasure = true;
                        } else {
                            let ms = row.get::<_, i64>(6)?;
                            if view.effective_ms.is_some_and(|limit| ms > limit) {
                                continue;
                            }
                            state.last_ms = Some(ms);
                            let rule = row
                                .get::<_, Option<String>>(8)?
                                .map(|s| serde_json::from_str::<ReplacementRule>(&s))
                                .transpose()?;
                            state.apply_erasure(key, row.get(1)?, rule);
                        }
                    }
                    state.gaps.push(json!({"event_id":row.get::<_,String>(1)?,"reason":row.get::<_,String>(3)?}));
                    continue;
                };
                let e: Event = serde_json::from_str(&payload)?;
                if view.includes_time(&e) {
                    let thread: String = row.get(0)?;
                    let source: String = row.get(4)?;
                    if let Some(version) =
                        e.rollout_client_version.as_ref().filter(|_| !e.inherited)
                    {
                        let generation: String = row.get(7)?;
                        let latest = state
                            .rollout_sources
                            .entry(format!("{thread}#{source}#{generation}"))
                            .or_default();
                        if latest["position"]
                            .as_i64()
                            .is_none_or(|pos| pos < e.position)
                        {
                            *latest = json!({"thread":thread,"source":source,"generation":generation,
                                "position":e.position,"client_version":version});
                        }
                    }
                    state.apply(&tx, &view, end, &thread, &source, e)?;
                }
            }
            state.match_exec_calls();
            if current {
                state.save(&tx, root, end)?;
            }
        }
        let answer = state.render(&tx, &view, end, cursor, current)?;
        tx.commit()?;
        Ok(answer)
    }
}

impl View {
    fn includes_time(&self, e: &Event) -> bool {
        !matches!((e.effective_ms,self.effective_ms),(Some(time),Some(limit)) if time>limit)
    }

    fn includes_task(&self, task: Option<&str>) -> bool {
        self.task.is_none() || task.is_none() || self.task.as_deref() == task
    }
}

#[derive(Serialize)]
struct Record {
    #[serde(skip)]
    observed: i64,
    thread: String,
    parent: Option<String>,
    source: String,
    generation: String,
    cursor: String,
    #[serde(flatten)]
    event: Event,
}

#[derive(Serialize, Deserialize)]
struct ExecEndpoint {
    id: String,
    position: i64,
    stage: ExecStage,
}

// At equal offsets neither a result nor an update can use the new start.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum ExecStage {
    Result,
    EditUpdate,
    Start { edit: bool },
}

// Only active state and reportable results live in the checkpoint. Completed
// calls and superseded assertions are followed by ID on demand.
#[derive(Default, Serialize, Deserialize)]
struct Projection {
    last_ms: Option<i64>,
    legacy_erasure: bool,
    rollout_sources: BTreeMap<String, Value>,
    exec_pending: BTreeMap<String, Vec<ExecEndpoint>>,
    exec_positions: BTreeMap<String, i64>,
    missing_origins: HashSet<String>,
    decisions: BTreeMap<String, DecisionHead>,
    obligations: BTreeMap<String, Event>,
    revisions: BTreeMap<String, Event>,
    checks: Vec<Event>,
    calls: BTreeMap<String, Vec<String>>,
    conflicts: Vec<Value>,
    gaps: Vec<Value>,
    #[serde(default)]
    exec_recent: VecDeque<String>,
    #[serde(default)]
    exec_count: usize,
    #[serde(skip)]
    links: HashMap<String, String>,
    #[serde(skip)]
    replacements: HashMap<String, String>,
}

fn load_checkpoint(conn: &Connection, root: &str) -> Result<(Projection, i64)> {
    let saved = conn
        .query_row(
            "SELECT state,observed FROM session_checkpoints WHERE root=?1",
            [root],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()?;
    match saved {
        Some((json, end)) => Ok((serde_json::from_str(&json)?, end)),
        None => Ok((Projection::default(), 0)),
    }
}

fn lookup(conn: &Connection, view: &View, end: i64, id: &str) -> Result<Option<Record>> {
    let mut stmt = conn.prepare_cached(
        "SELECT thread,parent,source,generation,cursor,payload,observed
        FROM session_events WHERE root=?1 AND event_id=?2 AND observed<=?3 AND payload IS NOT NULL",
    )?;
    let mut rows = stmt.query(params![view.root_thread, id, end])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let event: Event = serde_json::from_str(&row.get::<_, String>(5)?)?;
    if !view.includes_time(&event) {
        return Ok(None);
    }
    Ok(Some(Record {
        observed: row.get(6)?,
        thread: row.get(0)?,
        parent: row.get(1)?,
        source: row.get(2)?,
        generation: row.get(3)?,
        cursor: row.get(4)?,
        event,
    }))
}

fn confirmed_origin(
    conn: &Connection,
    view: &View,
    end: i64,
    thread: &str,
    e: &Event,
) -> Result<bool> {
    let Some(id) = e.origin_id.as_deref() else {
        return Ok(false);
    };
    let Some(origin) = lookup(conn, view, end, id)? else {
        return Ok(false);
    };
    let original = &origin.event;
    if original.inherited
        || original.kind != e.kind
        || original.role != e.role
        || original.task != e.task
        || original.operation != e.operation
        || original.revision != e.revision
        || original.call_id != e.call_id
        || original.supersedes != e.supersedes
    {
        return Ok(false);
    }
    // Parents are immutable and always inserted before their children.
    let mut stmt = conn.prepare_cached(
        "SELECT parent FROM session_events
        WHERE root=?1 AND thread=?2 AND observed<=?3 LIMIT 1",
    )?;
    let mut next = Some(thread.to_owned());
    while let Some(child) = next {
        next = stmt
            .query_row(params![view.root_thread, child, end], |r| {
                r.get::<_, Option<String>>(0)
            })
            .optional()?
            .flatten();
        if next.as_ref() == Some(&origin.thread) {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Projection {
    fn apply_erasure(&mut self, key: String, id: String, rule: Option<ReplacementRule>) {
        let old = self.decisions.get(&key);
        let Some(rule) = rule else {
            // v5 had no rule. Never use that uncertainty to lift a live
            // restriction or to establish a new replacement target.
            if old
                .and_then(DecisionHead::live)
                .is_some_and(|e| e.kind != Kind::Restrict)
            {
                self.decisions.remove(&key);
            }
            return;
        };
        let accepted = match old {
            Some(old) => rule.replaces(old),
            None => !matches!(rule, ReplacementRule::Named { .. }),
        };
        if accepted {
            self.decisions.insert(
                key,
                DecisionHead::Erased {
                    id,
                    restrictive: rule.restrictive(),
                },
            );
        }
    }

    fn needs_replay(&self, conn: &Connection, root: &str, after: i64) -> Result<bool> {
        if self.missing_origins.is_empty() && self.exec_positions.is_empty() {
            return Ok(false);
        }
        let mut stmt = conn.prepare_cached(
            "SELECT event_id, thread, source, position FROM session_events
                             WHERE root=?1 AND observed>?2",
        )?;
        let mut rows = stmt.query(params![root, after])?;
        while let Some(row) = rows.next()? {
            if self.missing_origins.contains(&row.get::<_, String>(0)?) {
                return Ok(true);
            }
            // A late start can make an already persisted pair ambiguous.
            let source = format!("{}#{}", row.get::<_, String>(1)?, row.get::<_, String>(2)?);
            let position = row.get::<_, i64>(3)?;
            if self
                .exec_positions
                .get(&source)
                .is_some_and(|last| position < *last)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn save(&self, conn: &Connection, root: &str, end: i64) -> Result<()> {
        let mut insert = conn.prepare_cached("INSERT INTO session_links VALUES (?1,?2,?3,?4)")?;
        for (replacement, map) in [(false, &self.links), (true, &self.replacements)] {
            for (id, target) in map {
                insert.execute(params![root, id, target, replacement])?;
            }
        }
        conn.execute(
            "INSERT OR REPLACE INTO session_checkpoints VALUES (?1,?2,?3)",
            params![root, end, serde_json::to_string(self)?],
        )?;
        Ok(())
    }

    // Untimed structural records never enter the effective-time state machine.
    fn observe_exec(&mut self, thread: &str, source: &str, e: &Event, exec: &ExecObservation) {
        let id = &e.event_id;
        if self.exec_count == 0 {
            self.gaps.push(
                json!({"event_id":id,"reason":"unknown_time","source_format":"codex_exec_json"}),
            );
        }
        self.exec_count += 1;
        if self.exec_recent.len() == 64 {
            self.exec_recent.pop_front();
        }
        self.exec_recent.push_back(id.clone());
        // A pre-upgrade client could submit inconsistent stages or no operation.
        if e.kind == Kind::Gap || exec.validate(e).is_err() {
            self.gaps
                .push(json!({"event_id":id,"reason":"incomplete_source"}));
            return;
        }
        let edit = e.operation.as_deref() == Some("file_change");
        let stage = match e.kind {
            Kind::Call | Kind::Delegate => ExecStage::Start { edit },
            Kind::Result => ExecStage::Result,
            Kind::Message if edit => ExecStage::EditUpdate,
            _ => return,
        };
        let Some(call_id) = &e.call_id else {
            // A message without an identity can never be reconciled.
            if edit {
                self.gaps
                    .push(json!({"event_id":id,"reason":"untimed_edit"}));
            }
            return;
        };
        let operation = e.operation.as_deref().expect("validated exec operation");
        if edit && stage == ExecStage::Result && exec.status.as_deref() != Some("failed") {
            self.gaps
                .push(json!({"event_id":id,"reason":"untimed_edit"}));
        }
        let capture = format!("{thread}#{source}");
        let key = format!("{capture}#{operation}#{call_id}");
        let last = self.exec_positions.entry(capture).or_default();
        *last = (*last).max(e.position);
        self.exec_pending
            .entry(key)
            .or_default()
            .push(ExecEndpoint {
                id: id.clone(),
                position: e.position,
                stage,
            });
    }

    fn match_exec_calls(&mut self) {
        // Pair in capture order only after all endpoints at this cursor are known.
        self.exec_pending.retain(|_, endpoints| {
            if endpoints.len() == 1 && endpoints[0].stage != ExecStage::EditUpdate {
                return true;
            }
            endpoints.sort_by_key(|e| (e.position, e.stage));
            let mut starts = Vec::new();
            for endpoint in std::mem::take(endpoints) {
                match endpoint.stage {
                    ExecStage::Start { .. } => starts.push(endpoint),
                    ExecStage::EditUpdate => {
                        // Pending starts already block verification. An orphan update
                        // cannot pair with a result. A late earlier start triggers replay.
                        if starts.is_empty() {
                            self.gaps
                                .push(json!({"event_id":endpoint.id,"reason":"untimed_edit"}));
                        }
                    }
                    ExecStage::Result if starts.len() == 1 => {
                        self.links.insert(endpoint.id, starts.pop().unwrap().id);
                    }
                    ExecStage::Result => endpoints.push(endpoint),
                }
            }
            endpoints.extend(starts);
            !endpoints.is_empty()
        });
    }

    fn apply(
        &mut self,
        conn: &Connection,
        view: &View,
        end: i64,
        thread: &str,
        source: &str,
        e: Event,
    ) -> Result<()> {
        use Kind::*;
        let id = e.event_id.clone();
        let task = e.task.as_deref().unwrap_or_default();
        // '#' is outside the token alphabet, so scope keys cannot collide.
        let operation = e.operation.as_deref().unwrap_or_default();
        let key = if matches!(e.kind, Restrict | Approve | Decision | Action) {
            decision_scope(&view.root_thread, task, operation)
        } else {
            format!("{task}#{operation}")
        };
        let root_user = thread == view.root_thread && e.role == Role::User && e.verified;
        let mut gap = |reason: &str| {
            self.gaps
                .push(json!({"event_id":id,"reason":reason,"task":e.task}))
        };
        if e.inherited {
            if confirmed_origin(conn, view, end, thread, &e)? {
                self.links.insert(id, e.origin_id.unwrap());
            } else {
                if let Some(origin) = &e.origin_id {
                    self.missing_origins.insert(origin.clone());
                }
                gap("unknown_origin");
            }
            return Ok(());
        }
        if let Some(exec) = &e.codex_exec_json {
            self.observe_exec(thread, source, &e, exec);
            return Ok(());
        }
        let Some(ms) = e.effective_ms else {
            gap("unknown_time");
            return Ok(());
        };
        self.last_ms = Some(ms);
        match e.kind {
            Restrict | Approve | Decision => {
                if self.legacy_erasure && e.kind != Restrict {
                    gap("unknown_mandate");
                    return Ok(());
                }
                if !root_user {
                    gap("unverified_instruction");
                    return Ok(());
                }
                if let Some(old) = self.decisions.get(&key) {
                    if !ReplacementRule::for_event(&e).replaces(old) {
                        gap("unresolved_replacement");
                        return Ok(());
                    }
                    self.links.insert(id.clone(), old.id().to_owned());
                    self.replacements.insert(old.id().to_owned(), id);
                } else if e.supersedes.is_some() {
                    gap("missing_replacement_target");
                    return Ok(());
                }
                self.decisions.insert(key, DecisionHead::Live(Box::new(e)));
            }
            Open | Pause | Resume | Close => {
                if !root_user {
                    gap("unverified_task_change");
                    return Ok(());
                }
                if let Some(old) = self.obligations.get(&key) {
                    self.links.insert(id, old.event_id.clone());
                } else if e.kind != Open {
                    gap("missing_task");
                    return Ok(());
                }
                if e.kind == Close {
                    self.obligations.remove(&key);
                } else {
                    self.obligations.insert(key, e);
                }
            }
            Action => {
                if let Some(d) = self.decisions.get(&key).and_then(DecisionHead::live) {
                    self.links.insert(id.clone(), d.event_id.clone());
                    if d.kind == Restrict {
                        self.conflicts
                            .push(json!({"restriction":d.event_id,"action":id,
                            "task":e.task,"operation":e.operation}));
                    }
                }
            }
            Edit => {
                self.revisions.insert(task.to_owned(), e);
            }
            Verify => {
                if e.verified {
                    self.checks.push(e);
                } else {
                    gap("unverified_check");
                }
            }
            Delegate | Call | Result => {
                let call = format!("{}#{}", thread, e.call_id.as_deref().unwrap());
                if e.kind != Result {
                    self.calls.entry(call).or_default().push(id);
                } else if self
                    .calls
                    .get(&call)
                    .is_some_and(|pending| pending.len() == 1)
                {
                    let pending = self.calls.remove(&call).unwrap();
                    self.links.insert(id, pending.into_iter().next().unwrap());
                } else {
                    gap("unresolved_call");
                }
            }
            Gap => gap("incomplete_source"),
            Compact | Message => {}
        }
        Ok(())
    }

    fn render(
        &self,
        conn: &Connection,
        view: &View,
        end: i64,
        cursor: &str,
        current: bool,
    ) -> Result<Value> {
        let selected = |e: &&Event| view.includes_task(e.task.as_deref());
        let visible = |g: &&Value| view.includes_task(g["task"].as_str());
        let mut gaps: Vec<_> = self.gaps.iter().filter(visible).cloned().collect();
        for id in self.calls.values().flatten() {
            if view.task.is_none()
                || lookup(conn, view, end, id)?
                    .is_some_and(|r| view.includes_task(r.event.task.as_deref()))
            {
                gaps.push(json!({"event_id":id,"reason":"pending_call"}));
            }
        }
        for endpoint in self.exec_pending.values().flatten() {
            // Derive this gap at the requested cursor. A later matched failure
            // resolves the uncertainty without rewriting historical views.
            if matches!(endpoint.stage, ExecStage::Start { edit: true }) {
                gaps.push(json!({"event_id":endpoint.id,"reason":"untimed_edit"}));
            }
            let reason = if endpoint.stage == ExecStage::Result {
                "unresolved_call"
            } else {
                "pending_call"
            };
            gaps.push(json!({"event_id":endpoint.id,"reason":reason}));
        }
        let incomplete = gaps.iter().any(|g| {
            if g["source_format"] == "codex_exec_json" {
                return false;
            }
            matches!(
                g["reason"].as_str(),
                Some("redacted" | "expired" | "incomplete_source" | "unknown_time")
            )
        });
        let untimed_edit = gaps.iter().any(|g| g["reason"] == "untimed_edit");
        let revision = |e: &Event| self.revisions.get(e.task.as_deref().unwrap_or_default());
        let valid_check = |e: &Event| {
            !incomplete
                && !untimed_edit
                && revision(e).is_some_and(|change| change.revision == e.revision)
        };
        if let Some(id) = view.relation_id.as_deref() {
            if let Some(reason) = conn
                .query_row(
                    "SELECT unavailable FROM session_events
                WHERE root=?1 AND event_id=?2 AND observed<=?3",
                    params![view.root_thread, id, end],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten()
            {
                return Ok(json!({"status":reason,"cursor":cursor}));
            }
            let mut evidence = Vec::new();
            let mut wanted = HashSet::new();
            let mut stack = vec![id.to_owned()];
            let mut replacement = None;
            let mut check = None;
            let mut missing = false;
            let mut query = conn.prepare_cached(
                "SELECT target,replacement FROM session_links
                WHERE root=?1 AND event_id=?2",
            )?;
            while let Some(next) = stack.pop() {
                if !wanted.insert(next.clone()) {
                    continue;
                }
                let Some(record) = lookup(conn, view, end, &next)? else {
                    missing = true;
                    continue;
                };
                if !view.includes_task(record.event.task.as_deref()) {
                    missing = true;
                    continue;
                }
                if record.event.kind == Kind::Verify {
                    if next == id {
                        check = Some(record.event.verified && valid_check(&record.event));
                    }
                    if let Some(change) = revision(&record.event) {
                        stack.push(change.event_id.clone());
                    }
                }
                if current {
                    let mut rows = query.query(params![view.root_thread, next])?;
                    while let Some(row) = rows.next()? {
                        let target: String = row.get(0)?;
                        if next == id && row.get::<_, bool>(1)? {
                            replacement = Some(target.clone());
                        }
                        stack.push(target);
                    }
                } else {
                    if next == id {
                        replacement = self.replacements.get(&next).cloned();
                    }
                    stack.extend(self.links.get(&next).cloned());
                    stack.extend(self.replacements.get(&next).cloned());
                }
                evidence.push(record);
            }
            if evidence.is_empty() {
                return Ok(json!({"status":"missing","cursor":cursor}));
            }
            evidence.sort_by_key(|r| (r.event.effective_ms, r.observed));
            let uncertain = incomplete
                || evidence.iter().any(|r| r.event.codex_exec_json.is_some())
                || missing
                || check == Some(false)
                || gaps
                    .iter()
                    .any(|g| g["event_id"].as_str().is_some_and(|id| wanted.contains(id)));
            return Ok(
                json!({"status":"ok","cursor":cursor,"relation_id":id,"evidence":evidence,
                "superseded_by":replacement,"current":check,
                "verification":if uncertain {"unverified"} else {"supported"},"coverage_gaps":gaps}),
            );
        }
        let checks: Vec<_> = self
            .checks
            .iter()
            .filter(selected)
            .map(|e| {
                json!({
            "event_id":e.event_id,"task":e.task,"operation":e.operation,"revision":e.revision,
            "current":valid_check(e)})
            })
            .collect();
        let (restrictions, decisions): (Vec<_>, Vec<_>) = self
            .decisions
            .values()
            .filter_map(DecisionHead::live)
            .filter(selected)
            .partition(|e| e.kind == Kind::Restrict);
        let mut snapshot = json!({"status":"ok","cursor":cursor,"root_thread":view.root_thread,
            "effective_ms":view.effective_ms,"decisions":decisions,"restrictions":restrictions,
            "obligations":self.obligations.values().filter(selected).collect::<Vec<_>>(),
            "revisions":self.revisions.values().filter(selected).collect::<Vec<_>>(),
            "checks":checks,"conflicts":self.conflicts.iter().filter(visible).collect::<Vec<_>>(),
            "coverage_gaps":gaps});
        if !self.rollout_sources.is_empty() {
            snapshot["rollout_sources"] = json!(self.rollout_sources.values().collect::<Vec<_>>());
        }
        if self.exec_count > 0 {
            let mut observations = Vec::new();
            for id in &self.exec_recent {
                if let Some(record) = lookup(conn, view, end, id)? {
                    observations.push(record);
                }
            }
            snapshot["codex_exec_json"] = json!({
                "coverage":"partial", "time":"unknown", "total":self.exec_count,
                "truncated":self.exec_count > observations.len(), "observations":observations
            });
        }
        Ok(snapshot)
    }
}
