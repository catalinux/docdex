//! Explicit decisions use a request key scoped to this repository database.
//! Replay is checked before observing new evidence or changing any facts.
use super::*;
use crate::error::{AppError, ERR_REPO_STATE_MISMATCH};
use anyhow::ensure;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(serde::Deserialize, serde::Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Action {
    Dispute,
    Supersede,
    Retract,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Decision {
    id: String,
    action: Action,
    author: String,
    reason: String,
    targets: Vec<String>,
}

fn conflict(message: &'static str) -> AppError {
    AppError::new(ERR_REPO_STATE_MISMATCH, message)
}

impl Decision {
    pub(super) fn parse(metadata: &Value) -> Result<Option<Self>> {
        let Some(raw) = metadata.get("memory_decision") else {
            return Ok(None);
        };
        let d: Self = serde_json::from_value(raw.clone()).context("invalid memory decision")?;
        ensure!(
            !d.targets.is_empty()
                && d.targets.len() + usize::from(d.action == Action::Dispute) <= 128
                && d.targets.iter().collect::<BTreeSet<_>>().len() == d.targets.len()
                && d.targets.iter().all(|id| Uuid::parse_str(id).is_ok()),
            "invalid decision targets"
        );
        ensure!(
            [&d.id, &d.author, &d.reason]
                .iter()
                .all(|s| !s.trim().is_empty() && s.len() <= 512)
                && !metadata_is_superseded(metadata)
                && metadata.get("status").is_none()
                && metadata.get("dispute_members").is_none()
                && crate::memory::ops::supersedes_from_metadata(metadata).is_empty(),
            "invalid or conflicting decision metadata"
        );
        Ok(Some(d))
    }

    pub(super) fn replaces(&self) -> bool {
        self.action == Action::Supersede
    }

    pub(super) fn record(
        &self,
        tx: &Connection,
        metadata: &mut Value,
        content: &str,
        new_id: Uuid,
        now: i64,
    ) -> Result<Option<(Uuid, i64)>> {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS memory_decisions(
            request_id TEXT PRIMARY KEY, digest TEXT NOT NULL, result_id TEXT UNIQUE NOT NULL,
            recorded_at_ms INTEGER NOT NULL, decision TEXT NOT NULL);",
        )?;
        let digest = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(content, &*metadata))?)
        );
        let replay: Option<(String, String, i64)> = tx
            .query_row(
                "SELECT digest,result_id,recorded_at_ms FROM memory_decisions WHERE request_id=?1",
                [&self.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        if let Some((saved, id, time)) = replay {
            // Older MCP writes did not add the server-owned repoId field.
            if saved != digest {
                let mut legacy = metadata.clone();
                if let Some(fields) = legacy.as_object_mut() {
                    fields.remove("repoId");
                }
                let prior = hex::encode(Sha256::digest(serde_json::to_vec(&(content, legacy))?));
                ensure!(
                    saved == prior,
                    conflict("decision key reused for different content")
                );
            }
            return Ok(Some((Uuid::parse_str(&id)?, time)));
        }

        for id in &self.targets {
            // A deleted initiator must not erase the time at which a dispute opened.
            let (raw, last_change): (String, i64) = tx
                .query_row(
                    "SELECT metadata,MAX(created_at,COALESCE(
                        (SELECT MAX(recorded_at_ms) FROM memory_corrections WHERE old_id=?1),
                        created_at)) FROM memories WHERE id=?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .ok_or_else(|| conflict("decision target unavailable"))?;
            let mut previous: Value = serde_json::from_str(&raw)?;
            ensure!(
                last_change <= now
                    && previous.is_object()
                    && !metadata_is_superseded(&previous)
                    && previous["status"] != "retracted"
                    && previous["status"] != "superseded",
                conflict("decision target is stale")
            );
            if let Some(group) = previous["dispute_members"].as_array() {
                ensure!(
                    self.action != Action::Dispute,
                    conflict("target already disputed")
                );
                // An explicit deletion leaves the historical group intact.
                // All surviving members still have to be resolved together.
                for member in group {
                    let member = member.as_str().context("invalid dispute member")?;
                    if !self.targets.iter().any(|target| target == member) {
                        let exists: bool = tx.query_row(
                            "SELECT EXISTS(SELECT 1 FROM memories WHERE id=?1)",
                            [member],
                            |row| row.get(0),
                        )?;
                        ensure!(!exists, conflict("resolve the complete dispute"));
                    }
                }
            }
            if self.action == Action::Dispute {
                ensure!(
                    previous["status"] != "disputed" && previous["status"] != "contradictory",
                    conflict("target already disputed")
                );
                let mut group = self.targets.clone();
                group.push(new_id.to_string());
                previous["dispute_members"] = json!(group);
                metadata["dispute_members"] = json!(group);
                previous["status"] = json!("disputed");
                metadata["status"] = json!("disputed");
            } else {
                mark_superseded_metadata(&mut previous, &new_id.to_string(), now);
                previous["status"] = json!(if self.action == Action::Retract {
                    "retracted"
                } else {
                    "superseded"
                });
            }
            tx.execute(
                "UPDATE memories SET metadata=?1 WHERE id=?2",
                params![previous.to_string(), id],
            )?;
            tx.execute("INSERT INTO memory_corrections(old_id,recorded_at_ms,valid_from_ms) VALUES(?1,?2,?2)",params![id,now])?;
        }
        if self.action == Action::Retract {
            metadata["status"] = json!("retracted");
        }
        if self.action == Action::Supersede {
            metadata["supersedes"] = json!(self.targets);
        }
        tx.execute("INSERT INTO memory_decisions(request_id,digest,result_id,recorded_at_ms,decision) VALUES(?1,?2,?3,?4,?5)",
            params![self.id,digest,new_id.to_string(),now,serde_json::to_string(self)?])?;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const VECTOR: [f32; 2] = [1., 0.];
    fn request(id: &str, action: &str, targets: &[Uuid]) -> Value {
        json!({"memory_decision":{"id":id,"action":action,"targets":targets.iter().map(ToString::to_string).collect::<Vec<_>>(),"author":"reviewer","reason":"verified"}})
    }
    fn current(store: &MemoryStore) -> Result<Vec<String>> {
        Ok(store
            .recall_page(&VECTOR, 10, true)?
            .results
            .into_iter()
            .map(|m| m.content)
            .collect())
    }
    #[test]
    fn disputes_leave_room_for_the_new_fact_in_the_resolution() {
        let ids = (0..128).map(|_| Uuid::new_v4()).collect::<Vec<_>>();
        assert!(Decision::parse(&request("a", "dispute", &ids)).is_err());
        assert!(Decision::parse(&request("b", "dispute", &ids[..127])).is_ok());
        assert!(Decision::parse(&request("c", "supersede", &ids)).is_ok());
    }

    #[test]
    fn legacy_mcp_decision_replays_with_injected_repo_identity() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = MemoryStore::new(dir.path());
        let a = store.store("A", &VECTOR, json!({}), 10)?.0;
        let original = request("replace", "supersede", &[a]);
        let saved = store.store("B", &VECTOR, original.clone(), 20)?;
        let mut retry = crate::memory::inject_repo_metadata(original, "repo");
        assert_eq!(store.store("B", &VECTOR, retry.clone(), 30)?, saved);
        retry["memory_decision"]["reason"] = json!("changed");
        assert!(store.store("B", &VECTOR, retry, 40).is_err());
        Ok(())
    }

    #[test]
    fn resolution_cannot_predate_a_deleted_dispute_initiator() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = MemoryStore::new(dir.path());
        let a = store
            .store_with_validity("A", &VECTOR, json!({}), 10, Some(10), None)?
            .0;
        let b = store
            .store("B", &VECTOR, request("open", "dispute", &[a]), 30)?
            .0;
        assert!(store.delete(&b.to_string())?);
        let resolve = request("close", "supersede", &[a]);
        assert!(store.store("C", &VECTOR, resolve.clone(), 20).is_err());
        assert_eq!(store.memories_at(25, 40, 5)?[0].content, "A");
        assert!(current(&store)?.is_empty());
        store.store("C", &VECTOR, resolve, 40)?;
        assert_eq!(current(&store)?, ["C"]);
        Ok(())
    }

    #[test]
    fn resolution_requires_only_surviving_dispute_members() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = MemoryStore::new(dir.path());
        let a = store.store("A", &VECTOR, json!({}), 10)?.0;
        let b = store.store("B", &VECTOR, json!({}), 11)?.0;
        let c = store
            .store("C", &VECTOR, request("conflict", "dispute", &[a, b]), 20)?
            .0;
        assert!(store.delete(&b.to_string())?);
        assert!(current(&store)?.is_empty());
        assert!(store
            .store(
                "partial",
                &VECTOR,
                request("partial", "supersede", &[a]),
                21
            )
            .is_err());
        store.store(
            "resolved",
            &VECTOR,
            request("resolved", "supersede", &[a, c]),
            22,
        )?;
        assert_eq!(current(&store)?, ["resolved"]);
        Ok(())
    }

    #[test]
    fn dispute_resolution_and_retraction_replay_across_compaction() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = MemoryStore::new(dir.path());
        let a = store
            .store_with_validity("A", &VECTOR, json!({}), 10, Some(10), None)?
            .0;
        let b = store
            .store("B", &VECTOR, request("conflict", "dispute", &[a]), 20)?
            .0;
        assert!(current(&store)?.is_empty());
        assert_eq!(store.recall_page(&VECTOR, 10, false)?.results.len(), 2);
        assert_eq!(store.compact_superseded(false)?.deleted, 0);
        assert!(store
            .store("partial", &VECTOR, request("oops", "supersede", &[a]), 21)
            .is_err());
        assert!(store
            .store(
                "implicit",
                &VECTOR,
                json!({"supersedes":[a.to_string()]}),
                22
            )
            .is_err());
        let resolve = request("resolution", "supersede", &[a, b]);
        let saved = store.store("C", &VECTOR, resolve.clone(), 30)?;
        assert_eq!(store.store("C", &VECTOR, resolve.clone(), 31)?, saved);
        assert!(store
            .store("changed", &VECTOR, resolve.clone(), 32)
            .is_err());
        assert_eq!(current(&store)?, ["C"]);
        assert_eq!(store.memories_at(15, 35, 10)?[0].content, "A");
        assert!(store.memories_at(25, 35, 10)?.is_empty());
        assert_eq!(store.memories_at(35, 35, 10)?[0].content, "C");
        let retract = request("withdraw", "retract", &[saved.0]);
        let receipt = store.store("withdraw C", &VECTOR, retract.clone(), 40)?;
        assert!(current(&store)?.is_empty());
        assert!(store.memories_at(45, 45, 10)?.is_empty());
        assert_eq!(store.compact_superseded(true)?.superseded, 3);
        assert_eq!(store.compact_superseded(false)?.deleted, 3);
        let reopened = MemoryStore::new(dir.path());
        assert_eq!(reopened.store("C", &VECTOR, resolve, 50)?, saved);
        assert_eq!(reopened.store("withdraw C", &VECTOR, retract, 51)?, receipt);
        assert!(current(&reopened)?.is_empty());
        let db = Connection::open(store.path())?;
        let log: String = db.query_row(
            "SELECT decision FROM memory_decisions WHERE request_id='resolution'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(serde_json::from_str::<Value>(&log)?["author"], "reviewer");
        Ok(())
    }
    #[test]
    fn competing_writers_and_interrupted_decision() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = MemoryStore::new(dir.path());
        let target = store.store("base", &VECTOR, json!({}), 1)?.0;
        let conn = Connection::open(store.path())?;
        conn.execute_batch("CREATE TRIGGER interrupt BEFORE INSERT ON memories BEGIN SELECT RAISE(ABORT,'rollback'); END;")?;
        assert!(store
            .store("left", &VECTOR, request("left", "supersede", &[target]), 2)
            .is_err());
        assert_eq!(current(&store)?, ["base"]);
        conn.execute_batch("DROP TRIGGER interrupt")?;
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let handles = ["left", "right"].map(|name| {
            let db = MemoryStore::new(dir.path());
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                db.store(name, &VECTOR, request(name, "supersede", &[target]), 3)
            })
        });
        let results = handles.map(|h| h.join().unwrap());
        assert_eq!(
            results.iter().filter(|r| r.is_ok()).count(),
            1,
            "{results:?}"
        );
        assert_eq!(
            current(&store)?,
            [if results[0].is_ok() { "left" } else { "right" }]
        );
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM memory_decisions", [], |r| r
                .get::<_, i64>(0))?,
            1
        );
        Ok(())
    }
}
