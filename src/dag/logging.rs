use anyhow::{Context, Result};
use fs4::FileExt;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::info;

use crate::dag::repo as dag_repo;

const DAG_META_SCHEMA_VERSION: &str = "schema_version";
const DAG_SCHEMA_VERSION: u32 = 1;

const MAX_PENDING_NODES: usize = 128;

struct PendingNode {
    session_id: String,
    node_type: &'static str,
    payload: Value,
    created_at: i64,
}

struct PendingWrites {
    nodes: Vec<PendingNode>,
    room: tokio::sync::watch::Sender<()>,
}

// One blocking writer per active repository. Keep the registry lock out of
// filesystem and SQLite work, including waits for another process's DAG lock.
static WRITES: once_cell::sync::Lazy<
    parking_lot::Mutex<std::collections::HashMap<PathBuf, PendingWrites>>,
> = once_cell::sync::Lazy::new(Default::default);

pub(crate) async fn queue_dag_log(
    root: &Path,
    session_id: &str,
    node_type: &'static str,
    payload: Value,
) {
    use std::collections::hash_map::Entry;
    let node = PendingNode {
        session_id: session_id.to_owned(),
        node_type,
        payload,
        created_at: current_timestamp_ms(),
    };
    loop {
        let mut room = {
            let mut writes = WRITES.lock();
            match writes.entry(root.to_owned()) {
                Entry::Vacant(slot) => {
                    slot.insert(PendingWrites {
                        nodes: vec![node],
                        room: tokio::sync::watch::channel(()).0,
                    });
                    let root = root.to_owned();
                    tokio::task::spawn_blocking(move || drain_writes(root));
                    return;
                }
                Entry::Occupied(mut slot) => {
                    let pending = slot.get_mut();
                    if pending.nodes.len() < MAX_PENDING_NODES {
                        pending.nodes.push(node);
                        return;
                    }
                    pending.room.subscribe()
                }
            }
        };
        // Apply backpressure without occupying a blocking worker or dropping
        // a node. Retirement also wakes waiters, which start a new writer.
        let _ = room.changed().await;
    }
}

fn drain_writes(root: PathBuf) {
    loop {
        let nodes = {
            let mut writes = WRITES.lock();
            let pending = writes.get_mut(&root).expect("registered DAG writer");
            if pending.nodes.is_empty() {
                writes.remove(&root);
                return;
            }
            pending.room.send_replace(());
            std::mem::take(&mut pending.nodes)
        };
        if let Err(error) = append_nodes(
            &root,
            nodes
                .iter()
                .map(|n| (n.session_id.as_str(), n.node_type, &n.payload, n.created_at)),
        ) {
            tracing::warn!(%error, count = nodes.len(), repo = %root.display(), "DAG batch write failed");
        }
    }
}

/// Append a node to the repo-scoped DAG. Creates the database if needed.
pub fn log_node(
    repo_state_dir: &Path,
    session_id: &str,
    node_type: &str,
    payload: &Value,
) -> Result<()> {
    append_nodes(
        repo_state_dir,
        [(session_id, node_type, payload, current_timestamp_ms())],
    )
}

fn append_nodes<'a>(
    repo_state_dir: &Path,
    nodes: impl IntoIterator<Item = (&'a str, &'a str, &'a Value, i64)>,
) -> Result<()> {
    let _lock = lock_repo(repo_state_dir)?;
    let mut conn = open_connection(repo_state_dir)?;
    let tx = conn.transaction()?;
    let mut requests = Vec::new();
    {
        let mut insert = tx.prepare(
            "INSERT INTO nodes (session_id, type, payload, created_at) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (session_id, node_type, payload, created_at) in nodes {
            insert
                .execute(params![
                    session_id,
                    node_type,
                    serde_json::to_string(payload)?,
                    created_at
                ])
                .context("insert dag node")?;
            if node_type.eq_ignore_ascii_case("UserRequest") {
                requests.push(session_id);
            }
        }
    }
    tx.commit()?;
    for session_id in requests {
        info!(
            target: "docdexd",
            repo_state_dir = %repo_state_dir.display(),
            session_id = %session_id,
            "dag session created"
        );
    }
    Ok(())
}

pub fn check_access(repo_state_dir: &Path) -> Result<()> {
    let _lock = lock_repo(repo_state_dir)?;
    let _conn = open_connection(repo_state_dir)?;
    Ok(())
}

fn lock_repo(repo_state_dir: &Path) -> Result<DagLock> {
    dag_repo::ensure_repo_state_dir(repo_state_dir)?;
    let lock_path = dag_repo::dag_lock_path(repo_state_dir);
    crate::state_layout::ensure_state_dir_secure(&dag_repo::locks_dir_from_repo_state_root(
        repo_state_dir,
    ))?;
    DagLock::acquire(&lock_path)
}

fn open_connection(repo_state_dir: &Path) -> Result<Connection> {
    let db_path = dag_repo::dag_db_path(repo_state_dir);
    let conn = crate::sqlite::open_rw_create_full_mutex(&db_path, "dag")?;
    crate::sqlite::enable_wal_and_foreign_keys(&conn, "dag")?;
    ensure_schema(&conn)?;
    Ok(conn)
}

fn current_timestamp_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis() as i64)
        .unwrap_or_else(|_| 0)
}

/// Loads the JSON trace for a session if present.
pub fn load_json_trace(repo_state_dir: &Path, session_id: &str) -> Result<Option<Value>> {
    let trace_path = repo_state_dir
        .join("dag")
        .join(format!("{session_id}.json"));
    if !trace_path.exists() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&trace_path)
        .with_context(|| format!("read {}", trace_path.display()))?;
    let parsed: Value =
        serde_json::from_str(&raw).with_context(|| format!("parse {}", trace_path.display()))?;
    Ok(Some(parsed))
}

pub fn repo_state_dir_for_root(state_root: &Path, state_key: &str) -> PathBuf {
    state_root.join("repos").join(state_key)
}

fn ensure_schema(conn: &Connection) -> Result<()> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS nodes (
            session_id TEXT NOT NULL,
            type TEXT NOT NULL,
            payload TEXT NOT NULL,
            created_at INTEGER NOT NULL
        )",
        [],
    )
    .context("prepare dag schema")?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_nodes_session_id ON nodes(session_id)",
        [],
    )
    .context("prepare dag schema index")?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS dag_meta(
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        )",
        [],
    )
    .context("prepare dag meta table")?;
    ensure_schema_version(conn)?;
    Ok(())
}

fn ensure_schema_version(conn: &Connection) -> Result<()> {
    let stored = load_schema_version(conn)?;
    match stored {
        None | Some(0) => {
            store_schema_version(conn, DAG_SCHEMA_VERSION)?;
        }
        Some(version) if version == DAG_SCHEMA_VERSION => {}
        Some(version) if version > DAG_SCHEMA_VERSION => {
            return Err(anyhow::anyhow!(
                "dag schema version {version} is newer than supported {DAG_SCHEMA_VERSION}"
            ));
        }
        Some(version) => {
            migrate_schema(conn, version, DAG_SCHEMA_VERSION)?;
            store_schema_version(conn, DAG_SCHEMA_VERSION)?;
        }
    }
    Ok(())
}

fn load_schema_version(conn: &Connection) -> Result<Option<u32>> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM dag_meta WHERE key = ?1",
            params![DAG_META_SCHEMA_VERSION],
            |row| row.get(0),
        )
        .optional()
        .context("read dag schema version")?;
    match raw {
        None => Ok(None),
        Some(value) => value
            .trim()
            .parse::<u32>()
            .map(Some)
            .context("parse dag schema version"),
    }
}

fn store_schema_version(conn: &Connection, version: u32) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO dag_meta (key, value) VALUES (?1, ?2)",
        params![DAG_META_SCHEMA_VERSION, version.to_string()],
    )
    .context("store dag schema version")?;
    Ok(())
}

fn migrate_schema(conn: &Connection, from: u32, to: u32) -> Result<()> {
    let mut current = from;
    while current < to {
        let next = current + 1;
        match next {
            1 => {
                migrate_to_v1(conn)?;
            }
            _ => {
                return Err(anyhow::anyhow!(
                    "unsupported dag schema migration {current}->{next}"
                ));
            }
        }
        current = next;
    }
    Ok(())
}

fn migrate_to_v1(conn: &Connection) -> Result<()> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS nodes (
            session_id TEXT NOT NULL,
            type TEXT NOT NULL,
            payload TEXT NOT NULL,
            created_at INTEGER NOT NULL
        )",
        [],
    )
    .context("prepare dag schema")?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_nodes_session_id ON nodes(session_id)",
        [],
    )
    .context("prepare dag schema index")?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS dag_meta(
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        )",
        [],
    )
    .context("prepare dag meta table")?;
    Ok(())
}

struct DagLock {
    file: std::fs::File,
}

impl DagLock {
    fn acquire(path: &Path) -> Result<Self> {
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(path)
            .with_context(|| format!("open lock file {}", path.display()))?;
        file.lock_exclusive()
            .with_context(|| format!("lock {}", path.display()))?;
        Ok(Self { file })
    }
}

impl Drop for DagLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::TempDir;

    async fn wait_until_drained(root: &Path) {
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            while WRITES.lock().contains_key(root) {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("DAG writer did not retire");
    }

    #[tokio::test]
    async fn blocked_writer_bounds_backlog_and_keeps_repos_independent() -> Result<()> {
        let temp = TempDir::new()?;
        let root = temp.path().join("busy");
        let other = temp.path().join("other");
        let lock = lock_repo(&root)?;
        queue_dag_log(&root, "session", "UserRequest", json!(0)).await;
        // Wait until the writer has taken the first batch and is blocked on
        // the external lock. Fill exactly one pending batch behind it.
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !WRITES.lock()[&root].nodes.is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        for i in 1..=MAX_PENDING_NODES {
            queue_dag_log(&root, "session", "Thought", json!(i)).await;
        }
        let last = MAX_PENDING_NODES + 1;
        let enqueue = queue_dag_log(&root, "session", "Decision", json!(last));
        tokio::pin!(enqueue);
        tokio::select! {
            biased;
            _ = &mut enqueue => panic!("a full queue must wait for room"),
            _ = tokio::task::yield_now() => {}
        }
        queue_dag_log(&other, "session", "UserRequest", json!("other")).await;
        wait_until_drained(&other).await;
        let conn = Connection::open(dag_repo::dag_db_path(&other))?;
        let payload: String = conn.query_row("SELECT payload FROM nodes", [], |row| row.get(0))?;
        assert_eq!(payload, json!("other").to_string());
        drop(lock);
        tokio::time::timeout(std::time::Duration::from_secs(30), enqueue).await?;
        wait_until_drained(&root).await;
        let conn = Connection::open(dag_repo::dag_db_path(&root))?;
        let mut stmt = conn.prepare("SELECT payload FROM nodes ORDER BY rowid")?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        assert_eq!(rows, (0..=last).map(|i| i.to_string()).collect::<Vec<_>>());
        Ok(())
    }

    #[tokio::test]
    async fn concurrent_sessions_preserve_each_stream_and_restart_after_idle() -> Result<()> {
        let temp = TempDir::new()?;
        let root = temp.path();
        let mut jobs = Vec::new();
        for client in 0..8 {
            let dir = root.to_owned();
            jobs.push(tokio::spawn(async move {
                let session = client.to_string();
                for i in 0..64 {
                    queue_dag_log(&dir, &session, "Thought", json!(i)).await;
                }
            }));
        }
        for job in jobs {
            job.await?;
        }
        wait_until_drained(root).await;
        queue_dag_log(root, "later", "Decision", json!(true)).await;
        wait_until_drained(root).await;
        let conn = Connection::open(dag_repo::dag_db_path(root))?;
        let total: i64 = conn.query_row("SELECT COUNT(*) FROM nodes", [], |r| r.get(0))?;
        assert_eq!(total, 8 * 64 + 1);
        for client in 0..8 {
            let mut stmt = conn.prepare(
                "SELECT payload FROM nodes WHERE session_id = ?1 AND type = 'Thought' ORDER BY rowid",
            )?;
            let rows = stmt
                .query_map([client.to_string()], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(rows, (0..64).map(|i| i.to_string()).collect::<Vec<_>>());
        }
        Ok(())
    }

    #[test]
    fn log_node_creates_db() -> Result<()> {
        let temp = TempDir::new()?;
        let repo_dir = temp.path().join("repo");
        std::fs::create_dir_all(&repo_dir)?;
        let output = log_node(
            &repo_dir,
            "session-1",
            "UserRequest",
            &json!({"text": "hi"}),
        )?;
        assert_eq!(output, ());
        let conn = Connection::open(repo_dir.join("dag.db"))?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM nodes WHERE session_id = ?1",
            params!["session-1"],
            |row| row.get(0),
        )?;
        assert_eq!(count, 1);
        Ok(())
    }

    #[test]
    fn connection_enables_wal_and_busy_timeout() -> Result<()> {
        let temp = TempDir::new()?;
        let repo_dir = temp.path().join("repo");
        std::fs::create_dir_all(&repo_dir)?;

        let conn = open_connection(&repo_dir)?;
        let journal_mode: String = conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
        let busy_timeout_ms: i64 = conn.query_row("PRAGMA busy_timeout", [], |row| row.get(0))?;

        assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
        assert!(busy_timeout_ms >= (crate::sqlite::SQLITE_BUSY_TIMEOUT_SECS as i64) * 1000);
        Ok(())
    }
}
