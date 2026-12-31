use crate::memory::ops::{
    apply_supersedes_penalty, mark_superseded_metadata, metadata_is_superseded,
    normalize_supersedes_metadata, MemoryCandidate, MemoryItem,
};
use anyhow::{Context, Result};
use fs4::FileExt;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::Once;
use tracing::warn;
use uuid::Uuid;

mod decision;

const MEMORY_WARN_ROWS: i64 = 50_000;
const MEMORY_PRUNE_TARGET_ROWS: i64 = 45_000;
const MEMORY_META_EMBED_DIM: &str = "embedding_dim";
const MEMORY_META_SCHEMA_VERSION: &str = "schema_version";
const MEMORY_SCHEMA_VERSION: u32 = 2;
const MEMORY_COMPACT_CHUNK: usize = 500;
// At most one extra vector search, even if the whole neighborhood is obsolete.
const RECALL_REFILL: usize = 128;
const SQLITE_VEC_MAX_K: usize = 4096;
static MEMORY_WARNED: AtomicBool = AtomicBool::new(false);
static SQLITE_VEC_INIT: Once = Once::new();

#[derive(Clone)]
pub struct MemoryStore {
    index: std::sync::Weak<crate::index::Indexer>,
    path: PathBuf,
    lock: Arc<parking_lot::Mutex<()>>,
    lock_path: PathBuf,
}

/// Metadata about later supersession must not leak into an earlier answer.
#[derive(Debug, Clone, Serialize)]
pub struct TemporalMemory {
    pub id: String,
    pub content: String,
    pub valid_from_ms: i64,
    pub valid_to_ms: Option<i64>,
    pub recorded_at_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecallPage<T> {
    pub results: Vec<T>,
    pub partial: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MemoryCompactSummary {
    pub total: usize,
    pub superseded: usize,
    pub deleted: usize,
    pub dry_run: bool,
}

impl MemoryStore {
    pub fn new(state_dir: &Path) -> Self {
        let _ = crate::memory::ensure_repo_state_dir(state_dir);
        let path = crate::memory::memory_path(state_dir);
        let lock_dir = crate::memory::locks_dir_from_state_dir(state_dir);
        let _ = crate::state_layout::ensure_state_dir_secure(&lock_dir);
        let lock_path = crate::memory::memory_lock_path(state_dir);
        Self {
            index: Default::default(),
            path,
            lock: Arc::new(parking_lot::Mutex::new(())),
            lock_path,
        }
    }

    pub(crate) fn with_index(mut self, index: &Arc<crate::index::Indexer>) -> Self {
        if self.path == crate::memory::memory_path(index.state_dir()) {
            self.index = Arc::downgrade(index);
        }
        self
    }

    pub(crate) fn refresh_sources(
        &self,
        index: &crate::index::Indexer,
        paths: Option<&[String]>,
    ) -> Result<()> {
        if !self.path.is_file() || paths == Some(&[]) {
            return Ok(());
        }
        let _guard = self.lock.lock();
        let _file_lock = self.lock_exclusive()?;
        let (mut conn, _) = self.open_connection(None)?;
        super::evidence::refresh(&mut conn, index, paths)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn open_connection(&self, embedding_dim: Option<usize>) -> Result<(Connection, Option<usize>)> {
        ensure_vec_extension_loaded()?;
        let conn = crate::sqlite::open_rw_create_full_mutex(&self.path, "memory")?;
        let stored_dim = ensure_schema(&conn, embedding_dim)?;
        Ok((conn, stored_dim))
    }

    pub fn check_access(&self) -> Result<()> {
        let _guard = self.lock.lock();
        let _file_lock = self.lock_exclusive()?;
        let _ = self.open_connection(None)?;
        Ok(())
    }

    pub fn embedding_dim(&self) -> Result<Option<usize>> {
        let _guard = self.lock.lock();
        let _file_lock = self.lock_shared()?;
        let (_, stored_dim) = self.open_connection(None)?;
        Ok(stored_dim)
    }

    /// Optional metadata.code_evidence binds a path and optional symbol_id
    /// to source verified by the repository index at write time.
    pub fn store(
        &self,
        content: &str,
        embedding: &[f32],
        metadata: Value,
        created_at_ms: i64,
    ) -> Result<(Uuid, i64)> {
        self.store_with_validity(content, embedding, metadata, created_at_ms, None, None)
    }

    /// Validity is half-open. An unknown start is retained for legacy recall
    /// but cannot prove a fact at a specific time.
    pub fn store_with_validity(
        &self,
        content: &str,
        embedding: &[f32],
        metadata: Value,
        recorded_at_ms: i64,
        valid_from_ms: Option<i64>,
        valid_to_ms: Option<i64>,
    ) -> Result<(Uuid, i64)> {
        anyhow::ensure!(
            !matches!((valid_from_ms, valid_to_ms), (Some(a), Some(b)) if a >= b),
            "empty memory validity interval"
        );
        let created_at_ms = recorded_at_ms;
        let _operation = crate::resources::Operation::enter(&self.path, "memory_store");
        let _guard = self.lock.lock();
        let _file_lock = self.lock_exclusive()?;
        let id = Uuid::new_v4();
        let embedding_blob = encode_embedding(embedding);
        let decision = decision::Decision::parse(&metadata).map_err(|_| {
            crate::error::AppError::new(
                crate::error::ERR_INVALID_ARGUMENT,
                "invalid memory decision",
            )
        })?;
        let (mut metadata, supersedes) = normalize_supersedes_metadata(metadata, created_at_ms);
        let (mut conn, _) = self.open_connection(Some(embedding.len()))?;
        let tx = conn.transaction()?;
        let temporal = load_schema_version(&tx)? == Some(MEMORY_SCHEMA_VERSION);
        let mut valid_from_ms = valid_from_ms;
        if let Some(decision) = decision {
            anyhow::ensure!(
                temporal && valid_from_ms.is_none() && valid_to_ms.is_none(),
                crate::error::AppError::new(
                    crate::error::ERR_INVALID_ARGUMENT,
                    "memory decisions require schema v2 and take effect at recording time"
                )
            );
            if let Some(saved) = decision.record(&tx, &mut metadata, content, id, recorded_at_ms)? {
                return Ok(saved);
            }
            if decision.replaces() {
                valid_from_ms = Some(recorded_at_ms);
            }
        }
        let evidence = super::evidence::capture(self.index.upgrade().as_deref(), &mut metadata)
            .map_err(|_| {
                crate::error::AppError::new(
                    crate::error::ERR_INVALID_ARGUMENT,
                    "invalid or unverifiable code_evidence",
                )
            })?;
        let metadata_json = serde_json::to_string(&metadata).context("serialize metadata")?;
        anyhow::ensure!(
            temporal || (valid_from_ms.is_none() && valid_to_ms.is_none()),
            crate::error::AppError::new(
                crate::error::ERR_REPO_STATE_MISMATCH,
                "explicit validity requires migration of this memory store",
            )
        );
        tx.execute(
            "INSERT INTO memories (id, content, embedding, created_at, metadata)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                id.to_string(),
                content,
                embedding_blob,
                created_at_ms,
                metadata_json
            ],
        )
        .context("insert memory record")?;
        let rowid = tx.last_insert_rowid();
        if let Some(anchor) = evidence {
            super::evidence::init(&tx)?;
            anchor.save(&tx, &id.to_string())?;
        }
        if temporal {
            tx.execute("UPDATE memories SET recorded_at_ms=?2,valid_from_ms=?3,valid_to_ms=?4 WHERE rowid=?1",
                params![rowid, recorded_at_ms, valid_from_ms, valid_to_ms])?;
        }
        let embedding_json = embedding_to_json(embedding).context("serialize embedding")?;
        tx.execute(
            "INSERT INTO memory_vec (rowid, embedding) VALUES (?1, ?2)",
            params![rowid, embedding_json],
        )
        .context("insert memory vector")?;
        if !supersedes.is_empty() {
            let superseded_by = id.to_string();
            let _ = self.update_superseded_metadata(
                &tx,
                &supersedes,
                &superseded_by,
                created_at_ms,
                temporal,
            )?;
        }
        tx.commit()?;
        self.enforce_guardrails(&mut conn)?;
        Ok((id, created_at_ms))
    }

    /// Return only facts provable at valid_at_ms with knowledge available by known_at_ms.
    pub fn memories_at(
        &self,
        valid_at_ms: i64,
        known_at_ms: i64,
        limit: usize,
    ) -> Result<Vec<TemporalMemory>> {
        let _guard = self.lock.lock();
        let _file_lock = self.lock_shared()?;
        let (conn, _) = self.open_connection(None)?;
        if load_schema_version(&conn)? != Some(MEMORY_SCHEMA_VERSION) {
            return Ok(Vec::new());
        }
        let mut stmt = conn.prepare(
            "SELECT id, content, valid_from_ms, valid_to_ms, recorded_at_ms FROM memories m
             WHERE recorded_at_ms <= ?2 AND valid_from_ms <= ?1
               AND (valid_to_ms IS NULL OR valid_to_ms > ?1)
               AND NOT EXISTS (
                 SELECT 1 FROM memory_corrections c WHERE c.old_id = m.id
                   AND c.recorded_at_ms <= ?2
                   AND (c.valid_from_ms IS NULL OR c.valid_from_ms <= ?1)
                   AND (c.valid_to_ms IS NULL OR c.valid_to_ms > ?1))
             ORDER BY recorded_at_ms DESC, id LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![valid_at_ms, known_at_ms, i64::try_from(limit)?],
            |row| {
                Ok(TemporalMemory {
                    id: row.get(0)?,
                    content: row.get(1)?,
                    valid_from_ms: row.get(2)?,
                    valid_to_ms: row.get(3)?,
                    recorded_at_ms: row.get(4)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn recall_candidates(
        &self,
        query_embedding: &[f32],
        top_k: usize,
    ) -> Result<Vec<MemoryCandidate>> {
        Ok(self
            .recall_candidate_page(query_embedding, top_k, false)?
            .results)
    }

    // Both wakeup and vector recall use the same validity columns, including
    // stores that have not opted into the temporal migration yet.
    fn validity_columns(conn: &Connection) -> Result<&'static str> {
        Ok(
            if load_schema_version(conn)? == Some(MEMORY_SCHEMA_VERSION) {
                "m.valid_from_ms, m.valid_to_ms"
            } else {
                "NULL, NULL"
            },
        )
    }

    pub(crate) fn current_code_source(&self, id: &str) -> Result<bool> {
        if !self.path.is_file() {
            return Ok(false);
        }
        let _guard = self.lock.lock();
        let _file_lock = self.lock_shared()?;
        let (conn, _) = self.open_connection(None)?;
        let sql = format!(
            "SELECT m.metadata, e.anchor, {} FROM memories m
            JOIN memory_evidence e ON e.memory_id=m.id WHERE m.id=?1",
            Self::validity_columns(&conn)?
        );
        Ok(conn
            .query_row(&sql, [id], |r| {
                let raw: String = r.get(0)?;
                let Some(mut metadata) = serde_json::from_str::<Value>(&raw)
                    .ok()
                    .filter(Value::is_object)
                else {
                    return Ok(false);
                };
                super::evidence::assess(
                    self.index.upgrade().as_deref(),
                    Some(&r.get::<_, String>(1)?),
                    &mut metadata,
                    r.get(2)?,
                    r.get(3)?,
                    super::evidence::now_ms(),
                );
                Ok(!metadata_is_superseded(&metadata) && metadata.get("history_reason").is_none())
            })
            .optional()?
            .unwrap_or(false))
    }

    pub fn recall_candidate_page(
        &self,
        query_embedding: &[f32],
        top_k: usize,
        current_only: bool,
    ) -> Result<RecallPage<MemoryCandidate>> {
        let _operation = crate::resources::Operation::enter(&self.path, "memory_recall");
        let _guard = self.lock.lock();
        let _file_lock = self.lock_shared()?;
        let (conn, stored_dim) = self.open_connection(None)?;
        let Some(expected_dim) = stored_dim else {
            return Ok(RecallPage {
                results: Vec::new(),
                partial: false,
            });
        };
        if expected_dim != query_embedding.len() {
            return Err(anyhow::anyhow!(
                "embedding dimension mismatch: expected {expected_dim}, got {}",
                query_embedding.len()
            ));
        }
        let query_json = embedding_to_json(query_embedding).context("serialize query embedding")?;
        let index = self.index.upgrade();
        let now = super::evidence::now_ms();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT m.id, m.content, m.created_at, m.metadata, v.distance, e.anchor, {}
                 FROM memory_vec v
                 JOIN memories m ON m.rowid = v.rowid
                 LEFT JOIN memory_evidence e ON e.memory_id = m.id
                 WHERE v.embedding MATCH ?1 AND k = ?2
                 ORDER BY v.distance ASC, m.created_at DESC, m.id ASC",
                Self::validity_columns(&conn)?
            ))
            .context("prepare memory recall")?;
        let mut nearest = |limit: usize| -> Result<Vec<MemoryCandidate>> {
            let rows = stmt.query_map(params![query_json, i64::try_from(limit)?], |row| {
                let raw: String = row.get(3)?;
                let mut metadata = serde_json::from_str::<Value>(&raw)
                    .ok()
                    .filter(Value::is_object)
                    .unwrap_or_else(|| json!({}));
                super::evidence::assess(
                    index.as_deref(),
                    row.get::<_, Option<String>>(5)?.as_deref(),
                    &mut metadata,
                    row.get(6)?,
                    row.get(7)?,
                    now,
                );
                Ok(MemoryCandidate {
                    id: row.get(0)?,
                    content: row.get(1)?,
                    created_at_ms: row.get(2)?,
                    metadata,
                    score: distance_to_score(row.get(4)?),
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        };
        let mut scored = nearest(top_k)?;
        let mut partial = false;
        let eligible = |c: &MemoryCandidate| {
            !metadata_is_superseded(&c.metadata)
                && (!current_only || c.metadata.get("history_reason").is_none())
        };
        if scored.len() == top_k && scored.iter().any(|c| !eligible(c)) {
            // Re-query under the same lock. One lookahead row distinguishes a
            // genuinely exhausted store from a truncated candidate window.
            let limit = top_k
                .saturating_add(RECALL_REFILL + 1)
                .min(SQLITE_VEC_MAX_K);
            if limit > top_k {
                scored = nearest(limit)?;
                if scored.len() == limit {
                    scored.pop();
                    partial = scored.iter().filter(|c| eligible(c)).count() < top_k;
                }
            } else {
                partial = true;
            }
        }
        if current_only {
            scored.retain(eligible);
        } else if apply_supersedes_penalty(&mut scored) > 0 {
            scored.sort_by(|a, b| {
                b.score
                    .total_cmp(&a.score)
                    .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
                    .then_with(|| a.id.cmp(&b.id))
            });
        }
        scored.truncate(top_k);
        Ok(RecallPage {
            results: scored,
            partial,
        })
    }

    pub fn recall(&self, query_embedding: &[f32], top_k: usize) -> Result<Vec<MemoryItem>> {
        Ok(self.recall_page(query_embedding, top_k, false)?.results)
    }

    pub fn recall_page(
        &self,
        query_embedding: &[f32],
        top_k: usize,
        current_only: bool,
    ) -> Result<RecallPage<MemoryItem>> {
        let page = self.recall_candidate_page(query_embedding, top_k, current_only)?;
        let results = page
            .results
            .into_iter()
            .map(|item| MemoryItem {
                content: item.content,
                score: item.score,
                metadata: item.metadata,
            })
            .collect();
        Ok(RecallPage {
            results,
            partial: page.partial,
        })
    }

    pub fn delete(&self, memory_id: &str) -> Result<bool> {
        let _guard = self.lock.lock();
        let _file_lock = self.lock_exclusive()?;
        let (mut conn, _) = self.open_connection(None)?;
        let rowid: Option<i64> = conn
            .query_row(
                "SELECT rowid FROM memories WHERE id = ?1",
                params![memory_id],
                |row| row.get(0),
            )
            .optional()
            .context("lookup memory rowid")?;
        let Some(rowid) = rowid else {
            return Ok(false);
        };
        let tx = conn
            .transaction()
            .context("start memory delete transaction")?;
        tx.execute("DELETE FROM memories WHERE id = ?1", params![memory_id])
            .context("delete memory record")?;
        tx.execute("DELETE FROM memory_vec WHERE rowid = ?1", params![rowid])
            .context("delete memory vector")?;
        tx.commit().context("commit memory delete")?;
        Ok(true)
    }

    pub fn compact_superseded(&self, dry_run: bool) -> Result<MemoryCompactSummary> {
        let _guard = self.lock.lock();
        let _file_lock = self.lock_exclusive()?;
        let (mut conn, _) = self.open_connection(None)?;
        let mut total = 0usize;
        let mut superseded = 0usize;
        let mut to_delete: Vec<i64> = Vec::new();
        {
            let mut stmt = conn
                .prepare("SELECT rowid, metadata FROM memories")
                .context("prepare memory scan")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (rowid, metadata_raw) = match row {
                    Ok(row) => row,
                    Err(_) => continue,
                };
                total += 1;
                let metadata_value =
                    serde_json::from_str::<Value>(&metadata_raw).unwrap_or_else(|_| json!({}));
                let metadata = match metadata_value {
                    Value::Object(_) => metadata_value,
                    _ => json!({}),
                };
                if metadata_is_superseded(&metadata) {
                    superseded += 1;
                    to_delete.push(rowid);
                }
            }
        }

        let mut deleted = 0usize;
        if !dry_run && !to_delete.is_empty() {
            let tx = conn
                .transaction()
                .context("start memory compaction transaction")?;
            for chunk in to_delete.chunks(MEMORY_COMPACT_CHUNK) {
                let placeholders = std::iter::repeat("?")
                    .take(chunk.len())
                    .collect::<Vec<_>>()
                    .join(", ");
                let delete_memories =
                    format!("DELETE FROM memories WHERE rowid IN ({placeholders})");
                let delete_vec = format!("DELETE FROM memory_vec WHERE rowid IN ({placeholders})");
                deleted += tx
                    .execute(&delete_memories, params_from_iter(chunk.iter()))
                    .context("delete superseded memories")? as usize;
                tx.execute(&delete_vec, params_from_iter(chunk.iter()))
                    .context("delete superseded memory vectors")?;
            }
            tx.execute(
                "DELETE FROM memory_vec WHERE rowid NOT IN (SELECT rowid FROM memories)",
                [],
            )
            .context("cleanup memory vector rows")?;
            tx.commit().context("commit memory compaction")?;
            let _ = conn.execute_batch("PRAGMA optimize;");
        }

        Ok(MemoryCompactSummary {
            total,
            superseded,
            deleted,
            dry_run,
        })
    }

    fn lock_shared(&self) -> Result<FileLock> {
        FileLock::acquire(&self.lock_path, true)
    }

    fn lock_exclusive(&self) -> Result<FileLock> {
        FileLock::acquire(&self.lock_path, false)
    }

    fn update_superseded_metadata(
        &self,
        conn: &Connection,
        superseded_ids: &[String],
        superseded_by: &str,
        superseded_at_ms: i64,
        temporal: bool,
    ) -> Result<usize> {
        if superseded_ids.is_empty() {
            return Ok(0);
        }
        let mut updated = 0usize;
        let mut select = conn
            .prepare("SELECT metadata FROM memories WHERE id = ?1")
            .context("prepare superseded metadata fetch")?;
        let mut update = conn
            .prepare("UPDATE memories SET metadata = ?1 WHERE id = ?2")
            .context("prepare superseded metadata update")?;
        for superseded_id in superseded_ids {
            if superseded_id == superseded_by {
                continue;
            }
            let raw: Option<String> = select
                .query_row(params![superseded_id], |row| row.get(0))
                .optional()
                .context("fetch superseded metadata")?;
            let Some(raw) = raw else { continue };
            let mut metadata_value =
                serde_json::from_str::<Value>(&raw).unwrap_or_else(|_| json!({}));
            if !matches!(metadata_value, Value::Object(_)) {
                metadata_value = json!({});
            }
            anyhow::ensure!(
                metadata_value.get("dispute_members").is_none()
                    && !matches!(
                        metadata_value["status"].as_str(),
                        Some("retracted" | "superseded")
                    ),
                "explicit decision required or target already closed"
            );
            mark_superseded_metadata(&mut metadata_value, superseded_by, superseded_at_ms);
            let metadata_json =
                serde_json::to_string(&metadata_value).context("serialize metadata")?;
            update.execute(params![metadata_json, superseded_id])?;
            // Keep the correction interval even if the replacement is later
            // removed. This prevents a deleted replacement reviving stale text.
            if temporal {
                conn.execute(
                "INSERT INTO memory_corrections(old_id, recorded_at_ms, valid_from_ms, valid_to_ms)
                 SELECT ?1, recorded_at_ms, valid_from_ms, valid_to_ms FROM memories WHERE id=?2",
                params![superseded_id, superseded_by],
            )?;
            }
            updated += 1;
        }
        Ok(updated)
    }

    fn enforce_guardrails(&self, conn: &mut Connection) -> Result<()> {
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM memories", [], |row| row.get(0))
            .unwrap_or(0);
        if count >= MEMORY_WARN_ROWS && !MEMORY_WARNED.swap(true, Ordering::Relaxed) {
            warn!(
                target: "docdexd",
                count,
                "memory.db exceeds {MEMORY_WARN_ROWS} rows; pruning/compaction guardrail enabled"
            );
        }
        if count > MEMORY_WARN_ROWS {
            let target_rows = MEMORY_PRUNE_TARGET_ROWS.min(MEMORY_WARN_ROWS).max(1);
            let to_delete = count.saturating_sub(target_rows).max(1);
            let tx = conn
                .transaction()
                .context("start memory prune transaction")?;
            tx.execute(
                "DELETE FROM memories
                 WHERE rowid IN (
                    SELECT rowid FROM memories
                    WHERE CASE WHEN json_valid(metadata) THEN
                       COALESCE(json_extract(metadata,'$.status'),'') NOT IN ('disputed','contradictory')
                       ELSE 0 END
                    ORDER BY created_at ASC, rowid ASC
                    LIMIT ?1
                 )",
                params![to_delete],
            )
            .context("prune memory rows")?;
            tx.execute(
                "DELETE FROM memory_vec WHERE rowid NOT IN (SELECT rowid FROM memories)",
                [],
            )
            .context("prune memory vector rows")?;
            tx.commit().context("commit memory prune")?;
            let _ = conn.execute_batch("PRAGMA optimize;");
            warn!(
                target: "docdexd",
                count,
                pruned = to_delete,
                remaining = target_rows,
                "memory.db pruned to enforce guardrail"
            );
        }
        Ok(())
    }
}

#[cfg(not(target_env = "musl"))]
pub(crate) fn ensure_vec_extension_loaded() -> Result<()> {
    SQLITE_VEC_INIT.call_once(|| unsafe {
        rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute(
            sqlite_vec::sqlite3_vec_init as *const (),
        )));
    });
    Ok(())
}

#[cfg(target_env = "musl")]
fn ensure_vec_extension_loaded() -> Result<()> {
    anyhow::bail!("sqlite-vec is not available on musl builds; memory vector search is disabled");
}

fn ensure_schema(conn: &Connection, embedding_dim: Option<usize>) -> Result<Option<usize>> {
    let existing: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='memories')",
        [],
        |r| r.get(0),
    )?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
        PRAGMA foreign_keys = ON;
        CREATE TABLE IF NOT EXISTS memories(
            id TEXT PRIMARY KEY,
            content TEXT NOT NULL,
            embedding BLOB NOT NULL,
            created_at INTEGER NOT NULL,
            metadata TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS memory_meta(
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );",
    )
    .context("ensure memory schema")?;

    // A normal daemon open must not make a legacy store unreadable by 0.2.103.
    match (existing, load_schema_version(conn)?) {
        (true, Some(1)) => {}
        (true, None | Some(0)) => store_schema_version(conn, 1)?,
        _ => ensure_schema_version(conn)?,
    }

    // Reads of a migrated bundle must preserve its manifest for rollback.
    // The persistent relation is created only by the first anchored write.
    if embedding_dim.is_none()
        && !conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='memory_evidence')",
            [],
            |r| r.get::<_, bool>(0),
        )?
    {
        conn.execute_batch(
            "CREATE TEMP VIEW memory_evidence AS
            SELECT NULL AS memory_id, NULL AS path, NULL AS anchor, NULL AS status WHERE 0",
        )?;
    }
    let stored_dim = load_embedding_dim(conn)?;
    if let (Some(stored), Some(requested)) = (stored_dim, embedding_dim) {
        if stored != requested {
            return Err(anyhow::anyhow!(
                "embedding dimension mismatch: stored {stored}, requested {requested}"
            ));
        }
    }

    let inferred = if stored_dim.is_some() {
        stored_dim
    } else if embedding_dim.is_some() {
        embedding_dim
    } else {
        infer_embedding_dim(conn)?
    };

    if let Some(dim) = inferred {
        ensure_vec_table(conn, dim)?;
        if stored_dim.is_none() {
            conn.execute(
                "INSERT OR REPLACE INTO memory_meta (key, value) VALUES (?1, ?2)",
                params![MEMORY_META_EMBED_DIM, dim.to_string()],
            )
            .context("store embedding dimension")?;
        }
        backfill_vec_table(conn, dim)?;
    }

    Ok(inferred)
}

pub(crate) fn ensure_schema_version(conn: &Connection) -> Result<()> {
    let stored = load_schema_version(conn)?;
    if stored == Some(MEMORY_SCHEMA_VERSION) {
        return Ok(());
    }
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    let version = load_schema_version(&tx)?.unwrap_or(1).max(1);
    anyhow::ensure!(
        version <= MEMORY_SCHEMA_VERSION,
        "memory schema version {version} is newer than supported {MEMORY_SCHEMA_VERSION}"
    );
    migrate_schema(&tx, version, MEMORY_SCHEMA_VERSION)?;
    store_schema_version(&tx, MEMORY_SCHEMA_VERSION)?;
    tx.commit()?;
    Ok(())
}

fn load_schema_version(conn: &Connection) -> Result<Option<u32>> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM memory_meta WHERE key = ?1",
            params![MEMORY_META_SCHEMA_VERSION],
            |row| row.get(0),
        )
        .optional()
        .context("read schema version")?;
    match raw {
        None => Ok(None),
        Some(value) => value
            .trim()
            .parse::<u32>()
            .map(Some)
            .context("parse schema version"),
    }
}

fn store_schema_version(conn: &Connection, version: u32) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO memory_meta (key, value) VALUES (?1, ?2)",
        params![MEMORY_META_SCHEMA_VERSION, version.to_string()],
    )
    .context("store schema version")?;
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
            2 => {
                // Legacy creation timestamps do not prove observation or validity.
                conn.execute_batch(
                    "ALTER TABLE memories ADD COLUMN recorded_at_ms INTEGER;
                     ALTER TABLE memories ADD COLUMN valid_from_ms INTEGER;
                     ALTER TABLE memories ADD COLUMN valid_to_ms INTEGER;
                     CREATE INDEX memories_recorded ON memories(recorded_at_ms DESC, id);
                     CREATE TABLE memory_corrections(
                         old_id TEXT NOT NULL, recorded_at_ms INTEGER NOT NULL,
                         valid_from_ms INTEGER, valid_to_ms INTEGER
                     );
                     CREATE INDEX memory_corrections_by_id ON memory_corrections(old_id, recorded_at_ms);
                     CREATE TRIGGER memory_corrections_delete AFTER DELETE ON memories BEGIN
                         DELETE FROM memory_corrections WHERE old_id=OLD.id;
                     END;"
                )?;
            }
            _ => {
                return Err(anyhow::anyhow!(
                    "unsupported memory schema migration {current}->{next}"
                ));
            }
        }
        current = next;
    }
    Ok(())
}

fn migrate_to_v1(conn: &Connection) -> Result<()> {
    let stored_dim = load_embedding_dim(conn)?;
    let inferred = if stored_dim.is_some() {
        stored_dim
    } else {
        infer_embedding_dim(conn)?
    };
    if let Some(dim) = inferred {
        ensure_vec_table(conn, dim)?;
        backfill_vec_table(conn, dim)?;
        if stored_dim.is_none() {
            conn.execute(
                "INSERT OR REPLACE INTO memory_meta (key, value) VALUES (?1, ?2)",
                params![MEMORY_META_EMBED_DIM, dim.to_string()],
            )
            .context("store embedding dimension")?;
        }
    }
    Ok(())
}

fn load_embedding_dim(conn: &Connection) -> Result<Option<usize>> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM memory_meta WHERE key = ?1",
            params![MEMORY_META_EMBED_DIM],
            |row| row.get(0),
        )
        .optional()
        .context("read embedding dimension")?;
    match raw {
        None => Ok(None),
        Some(value) => value
            .trim()
            .parse::<usize>()
            .map(Some)
            .context("parse embedding dimension"),
    }
}

fn infer_embedding_dim(conn: &Connection) -> Result<Option<usize>> {
    let maybe_blob: Option<Vec<u8>> = conn
        .query_row("SELECT embedding FROM memories LIMIT 1", [], |row| {
            row.get(0)
        })
        .optional()
        .context("inspect existing embeddings")?;
    let Some(blob) = maybe_blob else {
        return Ok(None);
    };
    Ok(decode_embedding(&blob).map(|embedding| embedding.len()))
}

fn ensure_vec_table(conn: &Connection, embedding_dim: usize) -> Result<()> {
    let statement = format!(
        "CREATE VIRTUAL TABLE IF NOT EXISTS memory_vec USING vec0(embedding float[{embedding_dim}])"
    );
    conn.execute_batch(&statement)
        .context("ensure memory vector table")?;
    Ok(())
}

fn backfill_vec_table(conn: &Connection, embedding_dim: usize) -> Result<()> {
    let mem_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM memories", [], |row| row.get(0))
        .unwrap_or(0);
    if mem_count == 0 {
        return Ok(());
    }
    let vec_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM memory_vec", [], |row| row.get(0))
        .unwrap_or(0);
    if vec_count >= mem_count {
        return Ok(());
    }

    let mut stmt = conn
        .prepare(
            "SELECT rowid, embedding FROM memories
             WHERE rowid NOT IN (SELECT rowid FROM memory_vec)",
        )
        .context("prepare memory vec backfill")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
    })?;
    for row in rows {
        let (rowid, blob) = match row {
            Ok(row) => row,
            Err(_) => continue,
        };
        let Some(embedding) = decode_embedding(&blob) else {
            continue;
        };
        if embedding.len() != embedding_dim {
            continue;
        }
        let embedding_json = embedding_to_json(&embedding).context("serialize embedding")?;
        conn.execute(
            "INSERT OR IGNORE INTO memory_vec (rowid, embedding) VALUES (?1, ?2)",
            params![rowid, embedding_json],
        )
        .context("backfill memory vector")?;
    }
    Ok(())
}

fn embedding_to_json(embedding: &[f32]) -> Result<String> {
    serde_json::to_string(embedding).context("serialize embedding")
}

fn distance_to_score(distance: f64) -> f32 {
    let score = 1.0 / (1.0 + distance.max(0.0));
    score as f32
}

struct FileLock {
    file: std::fs::File,
}

impl FileLock {
    fn acquire(path: &Path, shared: bool) -> Result<Self> {
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(path)
            .with_context(|| format!("open lock file {}", path.display()))?;
        if shared {
            file.lock_shared()
                .with_context(|| format!("lock shared {}", path.display()))?;
        } else {
            file.lock_exclusive()
                .with_context(|| format!("lock exclusive {}", path.display()))?;
        }
        Ok(Self { file })
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

fn encode_embedding(embedding: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(embedding.len().saturating_mul(4));
    for value in embedding {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

fn decode_embedding(blob: &[u8]) -> Option<Vec<f32>> {
    if blob.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(blob.len() / 4);
    for chunk in blob.chunks_exact(4) {
        let bytes: [u8; 4] = chunk.try_into().ok()?;
        out.push(f32::from_le_bytes(bytes));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn temporal_correction_is_bounded_and_atomic() -> Result<()> {
        let dir = TempDir::new()?;
        let store = MemoryStore::new(dir.path());
        let vector = [1., 0.];
        let (old, _) = store.store_with_validity("old", &vector, json!({}), 10, Some(5), None)?;
        let correction = json!({"supersedes": [old.to_string()]});
        let conn = Connection::open(store.path())?;
        conn.execute_batch(
            "CREATE TRIGGER stop_correction BEFORE INSERT ON memory_corrections
            BEGIN SELECT RAISE(ABORT, 'interrupted'); END;",
        )?;
        assert!(store
            .store_with_validity("new", &vector, correction.clone(), 30, Some(15), Some(25))
            .is_err());
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM memories", [], |r| r.get::<_, i64>(0))?,
            1
        );
        conn.execute_batch("DROP TRIGGER stop_correction;")?;
        store.store_with_validity("new", &vector, correction, 30, Some(15), Some(25))?;
        store.store("unknown", &vector, json!({}), 12)?;
        let at = |v, k| -> Result<Vec<_>> {
            Ok(store
                .memories_at(v, k, 10)?
                .into_iter()
                .map(|m| m.content)
                .collect())
        };
        assert!(at(20, 9)?.is_empty());
        assert_eq!(at(20, 20)?, ["old"]);
        assert_eq!(at(20, 30)?, ["new"]);
        assert_eq!(at(14, 40)?, ["old"]);
        assert_eq!(at(15, 40)?, ["new"]);
        assert_eq!(at(25, 40)?, ["old"]);
        assert!(store
            .store_with_validity("bad", &vector, json!({}), 30, Some(5), Some(5))
            .is_err());
        Ok(())
    }

    #[test]
    fn temporal_v1_backfill_is_unknown_and_replayable() -> Result<()> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(
            "CREATE TABLE memories(id TEXT PRIMARY KEY, content TEXT NOT NULL,
                embedding BLOB NOT NULL, created_at INTEGER NOT NULL, metadata TEXT NOT NULL);
            CREATE TABLE memory_meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
            INSERT INTO memory_meta VALUES('schema_version','1');
            INSERT INTO memories VALUES('m','old',X'00',123,'{}');",
        )?;
        ensure_schema_version(&conn)?;
        ensure_schema_version(&conn)?;
        assert_eq!(load_schema_version(&conn)?, Some(2));
        assert!(conn.query_row(
            "SELECT valid_from_ms IS NULL AND valid_to_ms IS NULL AND
            recorded_at_ms IS NULL AND created_at=123 FROM memories",
            [],
            |r| r.get::<_, bool>(0)
        )?);
        Ok(())
    }

    #[test]
    fn recall_refills_a_window_of_superseded_neighbors() -> Result<()> {
        let query = [1., 0., 0., 0.];
        for k in [1, 5] {
            let dir = TempDir::new()?;
            let store = MemoryStore::new(dir.path());
            let mut ids = Vec::new();
            for i in 0..k {
                let (id, _) = store.store("old", &query, json!({}), i as i64 + 1)?;
                ids.push(id.to_string());
            }
            store.store(
                "current",
                &[1., 0.01, 0., 0.],
                json!({"supersedes": ids}),
                10,
            )?;

            let candidates = store.recall_candidates(&query, k)?;
            assert_eq!(candidates.len(), k);
            assert_eq!(candidates[0].content, "current", "k={k}");
            assert!(candidates[1..]
                .iter()
                .all(|c| c.metadata["superseded"] == true));

            let before = std::fs::read(store.path())?;
            let summary = store.compact_superseded(true)?;
            assert_eq!((summary.superseded, summary.deleted), (k, 0));
            assert_eq!(std::fs::read(store.path())?, before);
            let strict = store.recall_page(&query, k, true)?;
            assert!(!strict.partial);
            assert_eq!(strict.results.len(), 1);
            assert_eq!(strict.results[0].content, "current");
        }
        Ok(())
    }

    #[test]
    fn recall_distinguishes_exhausted_history_from_refill_limit() -> Result<()> {
        let dir = TempDir::new()?;
        let store = MemoryStore::new(dir.path());
        let query = [1., 0., 0., 0.];
        let empty = store.recall_page(&query, 1, true)?;
        assert!(empty.results.is_empty() && !empty.partial);

        for i in 0..=RECALL_REFILL {
            store.store("old", &query, json!({"superseded_at_ms": 1}), i as i64)?;
        }
        let history = store.recall_page(&query, 1, false)?;
        assert!(!history.partial);
        assert_eq!(history.results[0].metadata["superseded"], true);
        let exhausted = store.recall_page(&query, 1, true)?;
        assert!(exhausted.results.is_empty() && !exhausted.partial);

        store.store("beyond cap", &[1., 0.1, 0., 0.], json!({}), 200)?;
        let capped = store.recall_page(&query, 1, true)?;
        assert!(capped.results.is_empty() && capped.partial);
        assert!(store.recall_page(&query, 1, false)?.partial);
        let wider = store.recall_page(&query, 2, true)?;
        assert!(!wider.partial);
        assert_eq!(wider.results[0].content, "beyond cap");
        Ok(())
    }

    #[test]
    fn open_connection_enables_wal_and_busy_timeout() -> Result<()> {
        let dir = TempDir::new()?;
        let store = MemoryStore::new(dir.path());

        let (conn, _) = store.open_connection(None)?;
        let journal_mode: String = conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
        let busy_timeout_ms: i64 = conn.query_row("PRAGMA busy_timeout", [], |row| row.get(0))?;

        assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
        assert!(busy_timeout_ms >= (crate::sqlite::SQLITE_BUSY_TIMEOUT_SECS as i64) * 1000);

        Ok(())
    }

    #[test]
    fn delete_removes_memory_and_vector_once() -> Result<()> {
        let dir = TempDir::new()?;
        let store = MemoryStore::new(dir.path());
        let (id, _) = store.store(
            "remember the repo rule",
            &[0.1, 0.2, 0.3, 0.4],
            json!({}),
            1,
        )?;

        assert_eq!(store.recall(&[0.1, 0.2, 0.3, 0.4], 5)?.len(), 1);
        assert!(store.delete(&id.to_string())?);
        assert!(store.recall(&[0.1, 0.2, 0.3, 0.4], 5)?.is_empty());
        assert!(!store.delete(&id.to_string())?);

        Ok(())
    }
}
