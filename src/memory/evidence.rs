//! Source anchors are created by the index, never asserted by a memory client.
use crate::index::Indexer;
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(super) fn init(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS memory_evidence(
            memory_id TEXT PRIMARY KEY REFERENCES memories(id) ON DELETE CASCADE,
            path TEXT NOT NULL, anchor TEXT NOT NULL, status TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS memory_evidence_path ON memory_evidence(path);",
    )?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Locator {
    path: String,
    symbol_id: Option<String>,
    digest: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Anchor {
    repository: String,
    worktree: String,
    generation: String,
    path: String,
    digest: String,
    symbol_id: Option<String>,
    range: Option<crate::symbols::SymbolRange>,
    lineage_id: Option<String>,
}

pub(super) fn capture(index: Option<&Indexer>, metadata: &mut Value) -> Result<Option<Anchor>> {
    let Some(value) = metadata
        .as_object_mut()
        .and_then(|m| m.remove("code_evidence"))
    else {
        return Ok(None);
    };
    let locator: Locator = serde_json::from_value(value).context("invalid code_evidence")?;
    let index = index.context("code evidence requires a repository index")?;
    let anchor = Anchor::read(index, &locator.path, locator.symbol_id.as_deref())?
        .context("missing or unverifiable code evidence")?;
    ensure!(
        locator.digest.is_none_or(|d| d == anchor.digest),
        "code evidence digest changed"
    );
    Ok(Some(anchor))
}

impl Anchor {
    fn read(index: &Indexer, path: &str, physical: Option<&str>) -> Result<Option<Self>> {
        ensure!(
            !path.contains(['\\', ':', '\0'])
                && path.split('/').all(|p| !matches!(p, "" | "." | "..")),
            "invalid evidence path"
        );
        let Some((_, digest, generation)) = index.read_verified_source(path, 8 * 1024 * 1024)?
        else {
            return Ok(None);
        };
        let (range, lineage_id) = if let Some(id) = physical {
            let Some(symbol) = index
                .read_symbols(path)?
                .and_then(|s| s.symbols.into_iter().find(|s| s.symbol_id == id))
            else {
                return Ok(None);
            };
            (Some(symbol.range), index.current_symbol_lineage(id)?)
        } else {
            (None, None)
        };
        if generation != index.generation() {
            return Ok(None);
        }
        Ok(Some(Self {
            repository: generation.repository,
            worktree: generation.worktree,
            generation: generation.id,
            path: path.into(),
            digest,
            symbol_id: physical.map(str::to_owned),
            range,
            lineage_id,
        }))
    }

    fn current(&self, index: &Indexer) -> Result<Option<Self>> {
        let generation = index.generation();
        if generation.partial
            || generation.repository != self.repository
            || generation.worktree != self.worktree
        {
            return Ok(None);
        }
        let current = if let (Some(physical), Some(lineage)) = (&self.symbol_id, &self.lineage_id) {
            let Some((path, resolved)) = index.verified_symbol_location(physical)? else {
                return Ok(None);
            };
            if resolved.lineage_id != *lineage {
                return Ok(None);
            }
            Self::read(index, &path, Some(&resolved.after_symbol_id))?
                .filter(|a| a.lineage_id.as_ref() == Some(lineage))
        } else {
            // Without a unique lineage the whole file must still match.
            Self::read(index, &self.path, self.symbol_id.as_deref())?
                .filter(|a| a.digest == self.digest)
        };
        Ok(current.filter(|a| a.generation == generation.id))
    }

    pub(super) fn save(&self, conn: &Connection, id: &str) -> Result<()> {
        conn.execute(
            "INSERT OR REPLACE INTO memory_evidence(memory_id,path,anchor,status)
             VALUES (?1,?2,?3,'verified')",
            params![id, self.path, serde_json::to_string(self)?],
        )?;
        Ok(())
    }
}

// One query per changed path. A full rebuild also visits files that disappeared.
pub(super) fn refresh(
    conn: &mut Connection,
    index: &Indexer,
    paths: Option<&[String]>,
) -> Result<()> {
    let tx = conn.transaction()?;
    let rows = {
        let mut stmt = tx.prepare(if paths.is_some() {
            "SELECT memory_id,anchor FROM memory_evidence WHERE path=?1"
        } else {
            "SELECT memory_id,anchor FROM memory_evidence"
        })?;
        let read = |r: &rusqlite::Row<'_>| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?));
        let mut rows = Vec::new();
        if let Some(paths) = paths {
            for path in paths {
                rows.extend(
                    stmt.query_map([path], read)?
                        .collect::<rusqlite::Result<Vec<_>>>()?,
                );
            }
        } else {
            rows = stmt.query_map([], read)?.collect::<rusqlite::Result<_>>()?;
        }
        rows
    };
    for (id, raw) in rows {
        let anchor: Anchor = serde_json::from_str(&raw)?;
        if let Some(updated) = anchor.current(index)? {
            updated.save(&tx, &id)?;
        } else {
            tx.execute(
                "UPDATE memory_evidence SET status='needs_revalidation' WHERE memory_id=?1",
                [id],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

// Only the separate table can attest to an anchor. Never trust a status
// embedded by a legacy client or a previously published index.
pub(super) fn assess(
    index: Option<&Indexer>,
    raw: Option<&str>,
    metadata: &mut Value,
    from: Option<i64>,
    to: Option<i64>,
    now: i64,
) {
    metadata.as_object_mut().unwrap().remove("history_reason");
    let reason = match metadata.get("status").and_then(Value::as_str) {
        Some("disputed" | "contradictory") => Some("disputed"),
        Some("retracted" | "superseded") => Some("withdrawn"),
        _ if from.is_some_and(|t| t > now) || to.is_some_and(|t| t <= now) => {
            Some("outside_validity")
        }
        _ => None,
    };
    let evidence_reason =
        if raw.is_some() || metadata.get("code_evidence").is_some() || metadata["kind"] == "code" {
            let saved = raw.and_then(|s| serde_json::from_str::<Anchor>(s).ok());
            let current = saved
                .as_ref()
                .zip(index)
                .and_then(|(a, i)| a.current(i).ok().flatten());
            let mut source = serde_json::to_value(current.as_ref().or(saved.as_ref()))
                .ok()
                .filter(Value::is_object)
                .unwrap_or_else(|| serde_json::json!({}));
            source["status"] = if current.is_some() {
                "verified"
            } else {
                "needs_revalidation"
            }
            .into();
            metadata["code_evidence"] = source;
            if saved.is_none() {
                Some("missing_evidence")
            } else if index.is_none() {
                Some("index_unavailable")
            } else if current.is_none() {
                Some("source_changed_or_unavailable")
            } else {
                None
            }
        } else {
            None
        };
    if let Some(reason) = reason.or(evidence_reason) {
        metadata["history_reason"] = reason.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::IndexConfig;
    use serde_json::json;
    use std::{fs, sync::Arc};

    fn open(root: &std::path::Path, state: &std::path::Path) -> Result<Arc<Indexer>> {
        let config =
            IndexConfig::with_overrides(root, Some(state.to_owned()), vec![], vec![], true)?;
        let index = Arc::new(Indexer::with_config(root.to_owned(), config)?);
        index.reindex_all_blocking()?;
        Ok(index)
    }

    #[test]
    fn strict_recall_rechecks_live_files_and_refills_before_top_k() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let root = repo.path().canonicalize()?;
        let path = root.join("a.rs");
        fs::write(&path, "fn old() {}")?;
        let index = open(&root, state.path())?;
        let store = index.memory_store();
        let vector = [1., 0.];
        let (id, _) = store.store("code", &vector, json!({"code_evidence":{"path":"a.rs"}}), 1)?;
        store.store("disputed", &vector, json!({"status":"disputed"}), 2)?;
        store.store("legacy code", &vector, json!({"kind":"code"}), 3)?;
        store.store_with_validity("expired", &vector, json!({}), 4, Some(2), Some(8))?;
        store.store_with_validity("future", &vector, json!({}), 5, Some(i64::MAX), None)?;
        store.store("decision", &[1., 0.2], json!({}), 6)?;
        let strict = || store.recall_page(&vector, 1, true);
        assert_eq!(strict()?.results[0].content, "code");
        fs::write(&path, "fn new() {}")?;
        let page = strict()?;
        assert_eq!(page.results[0].content, "decision");
        assert!(!page.partial);
        let history = store.recall(&vector, 10)?;
        assert_eq!(history.len(), 6);
        for (name, reason) in [
            ("legacy code", "missing_evidence"),
            ("disputed", "disputed"),
            ("expired", "outside_validity"),
            ("future", "outside_validity"),
            ("code", "source_changed_or_unavailable"),
        ] {
            assert_eq!(
                history.iter().find(|r| r.content == name).unwrap().metadata["history_reason"],
                reason
            );
        }
        fs::write(&path, "fn old() {}")?;
        assert!(store.current_code_source(&id.to_string())?);
        fs::remove_file(&path)?;
        assert!(!store.current_code_source(&id.to_string())?);
        assert_eq!(strict()?.results[0].content, "decision");
        Ok(())
    }

    #[tokio::test]
    async fn wakeup_omits_changed_linked_episode_with_or_without_query() -> Result<()> {
        use crate::conversations::{
            assemble_wakeup_with_memory, record_diary_entry_episode, ConversationStore,
        };
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let root = repo.path().canonicalize()?;
        let path = root.join("a.rs");
        fs::write(&path, "fn before() {}")?;
        let index = open(&root, state.path())?;
        let memory = index.memory_store();
        let (id, _) = memory.store(
            "code",
            &[1., 0.],
            json!({"code_evidence":{"path":"a.rs"}}),
            1,
        )?;
        let store = ConversationStore::new(state.path());
        let knowledge = crate::knowledge::KnowledgeStore::new(state.path());
        for (text, meta) in [
            ("general decision", json!({})),
            ("codename example", json!({"code_memory_id":id.to_string()})),
        ] {
            let entry = store.write_diary_entry(Some("codex"), "note", text, None, meta)?;
            record_diary_entry_episode(knowledge.clone(), entry).await?;
        }
        let mut config = crate::config::MemoryConversationConfig::default();
        config.wakeup_include_recent_diary_episodes = true;
        config.max_wakeup_diary_episodes = 4;
        let wake = |m, query| {
            assemble_wakeup_with_memory(
                &store,
                &knowledge,
                m,
                &config,
                Some("codex"),
                query,
                3,
                4,
                0,
            )
        };
        let query = Some("codename");
        assert_eq!(wake(Some(&memory), query)?.knowledge_episodes.len(), 2);
        assert_eq!(wake(None, query)?.knowledge_episodes.len(), 1);
        fs::write(&path, "fn after() {}")?;
        for q in [None, query] {
            let result = wake(Some(&memory), q)?;
            assert_eq!(result.knowledge_episodes.len(), 1);
            let text = crate::conversations::render_wakeup_bundle(&result, 500).0;
            assert!(text.contains("general decision") && !text.contains("codename"));
        }
        assert_eq!(
            store
                .read_diary_entries(Some("codex"), 10, 0)?
                .entries
                .len(),
            2
        );
        Ok(())
    }

    #[test]

    fn reverse_index_tracks_only_affected_symbols_across_move_clone_and_delete() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let root = repo.path().canonicalize()?;
        let a = root.join("a.rs");
        let b = root.join("b.rs");
        fs::write(&a, "fn one() -> u8 { 1 }\nfn two(x: i32) -> i32 { x }")?;
        let index = open(&root, state.path())?;
        let store = index.memory_store();
        assert_eq!(Arc::strong_count(&index), 1);
        let symbols = index.read_symbols("a.rs")?.unwrap().symbols;
        for symbol in symbols {
            store.store(
                &symbol.name,
                &[1., 0.],
                json!({"code_evidence":{"path":"a.rs","symbol_id":symbol.symbol_id}}),
                1,
            )?;
        }
        let evidence = |name: &str| -> Result<Value> {
            let item = store
                .recall(&[1., 0.], 5)?
                .into_iter()
                .find(|r| r.content == name)
                .unwrap();
            Ok(item.metadata["code_evidence"].clone())
        };
        let before = evidence("two")?;
        assert_eq!(before["generation"], index.generation().id);
        assert!(before["lineage_id"].is_string());
        fs::write(&a, "fn one() -> u8 { 2 }\nfn two(x: i32) -> i32 { x }")?;
        index.ingest_file_blocking(a.clone())?;
        assert_eq!(evidence("one")?["status"], "needs_revalidation");
        assert_eq!(evidence("two")?["status"], "verified");
        fs::remove_file(&a)?;
        fs::write(&b, "fn renamed(x: i32) -> i32 { x }")?;
        index.apply_watcher_batch(vec![a.clone(), b.clone()])?;
        let moved = evidence("two")?;
        assert_eq!(moved["path"], "b.rs");
        assert_eq!(moved["lineage_id"], before["lineage_id"]);
        assert_ne!(moved["digest"], before["digest"]);
        fs::write(&a, "fn other(x: i32) -> i32 { x }")?;
        fs::write(&b, "fn duplicate(x: i32) -> i32 { x }")?;
        index.apply_watcher_batch(vec![a.clone(), b.clone()])?;
        assert_eq!(evidence("two")?["status"], "needs_revalidation");
        let (id, _) = store.store(
            "file",
            &[1., 0.],
            json!({"code_evidence":{"path":"a.rs"}}),
            2,
        )?;
        fs::remove_file(&a)?;
        index.delete_file_blocking(a)?;
        assert_eq!(evidence("file")?["status"], "needs_revalidation");
        assert!(store.delete(&id.to_string())?);
        let conn = Connection::open(store.path())?;
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM memory_evidence", [], |r| r
                .get::<_, i64>(0))?,
            2
        );
        Ok(())
    }

    #[test]
    fn reject_untrusted_or_unverifiable_anchors_before_supersession() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let root = repo.path().canonicalize()?;
        fs::write(root.join("a.rs"), "fn safe() {}")?;
        let index = open(&root, state.path())?;
        let store = index.memory_store();
        let (id, _) = store.store("old", &[1., 0.], json!({}), 1)?;
        // A store without source links must stay byte-identical across recall,
        // including after an offline migration with a frozen manifest.
        let before = fs::read(store.path())?;
        assert_eq!(store.recall(&[1., 0.], 1)?.len(), 1);
        assert_eq!(fs::read(store.path())?, before);
        assert!(!Connection::open(store.path())?.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='memory_evidence')",
            [],
            |r| r.get::<_, bool>(0)
        )?);
        for locator in [
            json!({"path":"../a.rs"}),
            json!({"path":"a.rs","status":"verified"}),
            json!({"path":"a.rs","digest":"wrong"}),
            json!({"path":"a.rs","symbol_id":"missing"}),
        ] {
            let err = store
                .store(
                    "bad",
                    &[1., 0.],
                    json!({"supersedes":[id.to_string()],"code_evidence":locator}),
                    2,
                )
                .unwrap_err();
            assert_eq!(
                err.downcast_ref::<crate::error::AppError>().unwrap().code,
                crate::error::ERR_INVALID_ARGUMENT
            );
        }
        fs::write(root.join("a.rs"), "fn changed() {}")?;
        assert!(store
            .store(
                "bad",
                &[1., 0.],
                json!({"code_evidence":{"path":"a.rs"}}),
                3
            )
            .is_err());
        let page = store.recall_page(&[1., 0.], 5, true)?;
        assert_eq!(page.results.len(), 1);
        assert_eq!(page.results[0].content, "old");
        Ok(())
    }
}
