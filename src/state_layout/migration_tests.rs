use super::*;
use rusqlite::Connection;
use tempfile::tempdir;

const A: &str = "state/repos/a/memory.db";

fn fixture(root: &Path) -> Result<Connection> {
    #[cfg(not(target_env = "musl"))]
    crate::memory::db::ensure_vec_extension_loaded()?;
    for name in [
        "state/repos/b/memory.db",
        "state/repos/a/conversation.db",
        "state/repos/a/knowledge.db",
        "state/repos/a/dag.db",
        "state/repos/a/symbols.db",
        "state/profiles/main.db",
        "state/conversation_namespaces/team/conversation.db",
        "state/auth/repo_access.sqlite",
        "personal_preferences/personal_preferences.db",
        A,
    ] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        let conn = crate::sqlite::open_rw_create_full_mutex(&path, "fixture")?;
        crate::sqlite::enable_wal_and_foreign_keys(&conn, "fixture")?;
        conn.execute_batch(
            "PRAGMA wal_autocheckpoint=0;
            CREATE TABLE facts(id INTEGER PRIMARY KEY, body TEXT, tombstone INTEGER);",
        )?;
        conn.execute(
            "INSERT INTO facts VALUES (7, ?1, 1)",
            [format!("șț 東京 {name}")],
        )?;
        if name.ends_with("memory.db") {
            conn.execute_batch(include_str!("fixtures/memory-v1.sql"))?;
            #[cfg(not(target_env = "musl"))]
            conn.execute_batch(
                "CREATE VIRTUAL TABLE memory_vec USING vec0(embedding float[2]);
                 INSERT INTO memory_vec(rowid, embedding) VALUES(42,'[1.0,0.0]');",
            )?;
        }
        if name.ends_with("knowledge.db") {
            conn.execute_batch(include_str!("fixtures/knowledge-v8.sql"))?;
        }
        if name == A {
            return Ok(conn);
        }
    }
    unreachable!()
}

fn run(source: &Path, job: &Path) -> Result<()> {
    for _ in 0..6 {
        if advance(source, job)? == Phase::Active {
            return Ok(());
        }
    }
    anyhow::bail!("migration did not converge")
}

#[test]
fn restart_after_each_phase_restore_wal_and_scope() -> Result<()> {
    let source = tempdir()?;
    let root = source.path();
    let _frozen = fixture(root)?;
    assert!(root.join(format!("{A}-wal")).metadata()?.len() > 32);
    let initial = inventory(root, true)?;
    for (stop, phase) in [
        Phase::Inventoried,
        Phase::BackedUp,
        Phase::RestoreVerified,
        Phase::Ready,
        Phase::Active,
    ]
    .into_iter()
    .enumerate()
    {
        let dir = tempdir()?;
        let job = dir.path();
        for _ in 0..=stop {
            advance(root, job)?;
        }
        assert_eq!(read(job)?.phase, phase);
        if phase != Phase::Active {
            assert!(active_bundle(job).is_err());
        }
        // Unpublished files left by a process that died before journal replacement.
        fs::create_dir(job.join("generation-orphan"))?;
        fs::write(job.join("journal.tmp"), b"{")?;
        run(root, job)?;
        let candidate = active_bundle(job)?;
        assert_eq!(advance(root, job)?, Phase::Active);
        assert_eq!(active_bundle(job)?, candidate);
        {
            let db = Connection::open(candidate.join(A))?;
            #[cfg(not(target_env = "musl"))]
            assert_eq!(
                db.query_row(
                    "SELECT rowid FROM memory_vec WHERE embedding MATCH '[1.0,0.0]' AND k=1",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                42
            );
            assert!(db.query_row(
                "SELECT rowid=42 AND recorded_at_ms IS NULL AND valid_from_ms IS NULL
                AND content LIKE '%repos/a/%' FROM memories",
                [],
                |r| r.get::<_, bool>(0)
            )?);
            let kg = Connection::open(candidate.join("state/repos/a/knowledge.db"))?;
            assert!(kg.query_row(
                "SELECT f.recorded_at_ms IS NULL AND f.valid_from_ms=10
                FROM knowledge_facts f JOIN knowledge_edges e ON e.fact_id=f.id",
                [],
                |r| r.get::<_, bool>(0)
            )?);
        }
        let restored = rollback(job)?;
        assert_ne!(candidate, restored);
        assert_eq!(rollback(job)?, restored);
        assert_eq!(advance(root, job)?, Phase::Restored);
        assert_eq!(active_bundle(job)?, restored);
        {
            let db = Connection::open(restored.join(A))?;
            assert!(db.query_row(
                "SELECT value='1' FROM memory_meta WHERE key='schema_version'",
                [],
                |r| r.get::<_, bool>(0)
            )?);
            assert!(db.prepare("SELECT recorded_at_ms FROM memories").is_err());
            let kg = Connection::open(restored.join("state/repos/a/knowledge.db"))?;
            assert!(kg.query_row(
                "SELECT value='8' FROM knowledge_meta WHERE key='schema_version'",
                [],
                |r| r.get::<_, bool>(0)
            )?);
        }
        let j = read(job)?;
        assert_eq!(j.user_versions.len(), 10);
        for (rel, version) in j.user_versions {
            assert_eq!(version, 0);
            let db = Connection::open(restored.join(&rel))?;
            let body: String = db.query_row(
                "SELECT body FROM facts WHERE id=7 AND tombstone=1",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(
                body,
                format!("șț 東京 {}", rel.to_str().unwrap().replace('\\', "/"))
            );
        }
        assert_eq!(inventory(root, true)?, initial);
    }
    Ok(())
}

#[test]
fn rollback_at_interruption_without_finishing_upgrade() -> Result<()> {
    for stop in 1..=4 {
        let source = tempdir()?;
        let job = tempdir()?;
        let frozen = fixture(source.path())?;
        for _ in 0..stop {
            advance(source.path(), job.path())?;
        }
        if stop >= 2 {
            drop(frozen);
            source.close()?;
        }
        let restored = rollback(job.path())?;
        assert_eq!(active_bundle(job.path())?, restored);
        assert_eq!(rollback(job.path())?, restored);
        let db = Connection::open(restored.join(A))?;
        assert_eq!(
            db.query_row("SELECT content FROM memories WHERE rowid=42", [], |r| {
                r.get::<_, String>(0)
            })?,
            format!("șț 東京 {A}")
        );
    }
    Ok(())
}

#[test]
#[cfg(not(target_env = "musl"))]
fn daemon_stores_read_both_generations_and_keep_legacy_writes_compatible() -> Result<()> {
    use crate::knowledge::{KnowledgeFactCandidate, KnowledgeStore};
    use crate::memory::MemoryStore;
    let source = tempdir()?;
    let job = tempdir()?;
    let _frozen = fixture(source.path())?;
    run(source.path(), job.path())?;
    let candidate = active_bundle(job.path())?;
    let read_generation = |bundle: &Path| -> Result<()> {
        assert_eq!(bundle.file_name().unwrap(), ".docdex");
        let state = bundle.join("state");
        let a = state.join("repos/a/index");
        let b = state.join("repos/b/index");
        let memory = MemoryStore::new(&a);
        assert_eq!(
            memory.recall(&[1., 0.], 1)?[0].content,
            format!("șț 東京 {A}")
        );
        assert!(MemoryStore::new(&b).recall(&[1., 0.], 1)?[0]
            .content
            .contains("repos/b"));
        assert!(memory.memories_at(20, 30, 10)?.is_empty());
        let knowledge = KnowledgeStore::new(&a);
        let facts = knowledge.query_facts("endpoint", Some("located_in"), 10, 0)?;
        assert_eq!(facts.total, 1);
        assert_eq!(facts.facts[0].object_text, "src/ș.rs");
        assert!(knowledge
            .query_facts_at("endpoint", None, 20, 30, 10)?
            .is_empty());
        let db = Connection::open(knowledge.path())?;
        assert!(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM session_erased
            JOIN session_events USING(observed) WHERE payload IS NULL AND replacement_rule='rule')
            AND EXISTS(SELECT 1 FROM session_links WHERE replacement=1)
            AND EXISTS(SELECT 1 FROM knowledge_edge_invalidations WHERE replacement_edge_id='edge')
            AND EXISTS(SELECT 1 FROM knowledge_edge_evidence WHERE snippet='東京')",
            [],
            |r| r.get::<_, bool>(0)
        )?);
        assert_eq!(
            permissions(&bundle.join(A))?,
            permissions(&source.path().join(A))?
        );
        Ok(())
    };
    read_generation(&candidate)?;
    let restored = rollback(job.path())?;
    read_generation(&restored)?;
    let index = restored.join("state/repos/a/index");
    let memory = MemoryStore::new(&index);
    memory.store(
        "legacy",
        &[0., 1.],
        serde_json::json!({"supersedes":["id"]}),
        1000,
    )?;
    assert!(memory
        .store_with_validity(
            "upgrade required",
            &[0., 1.],
            serde_json::json!({}),
            1000,
            Some(12),
            None
        )
        .is_err());
    assert_eq!(memory.recall(&[0., 1.], 1)?[0].content, "legacy");
    let kg = KnowledgeStore::new(&index);
    let fact = KnowledgeFactCandidate {
        subject: "Endpoint".into(),
        relation: "located_in".into(),
        object_text: "src/new.rs".into(),
        object_entity: Some("src/new.rs".into()),
        object_type_hint: Some("file".into()),
        subject_type_hint: Some("symbol".into()),
        summary: "Endpoint moved".into(),
        category: "repo_fact".into(),
        confidence: "high".into(),
        valid_from_ms: Some(20),
        ..Default::default()
    };
    assert_eq!(kg.store_candidates("update", 1000, &[fact])?.len(), 1);
    assert!(Connection::open(kg.path())?
        .prepare("SELECT recorded_at_ms FROM knowledge_facts")
        .is_err());
    assert!(Connection::open(memory.path())?
        .prepare("SELECT recorded_at_ms FROM memories")
        .is_err());
    Ok(())
}

#[test]
fn interrupted_upgrade_retains_restore_on_unknown_schema() -> Result<()> {
    let source = tempdir()?;
    let job = tempdir()?;
    let frozen = fixture(source.path())?;
    frozen.execute(
        "UPDATE memory_meta SET value='99' WHERE key='schema_version'",
        [],
    )?;
    assert!(run(source.path(), job.path()).is_err());
    assert_eq!(read(job.path())?.phase, Phase::RestoreVerified);
    assert!(active_bundle(job.path()).is_err());
    let restored = rollback(job.path())?;
    assert!(Connection::open(restored.join(A))?.query_row(
        "SELECT value='99' FROM memory_meta WHERE key='schema_version'",
        [],
        |r| r.get::<_, bool>(0)
    )?);
    Ok(())
}

#[test]
fn refuse_changed_generation_and_unknown_journal() -> Result<()> {
    let source = tempdir()?;
    let dir = tempdir()?;
    let _frozen = fixture(source.path())?;
    let job = dir.path();
    run(source.path(), job)?;
    let path = active_bundle(job)?.join(A);
    Connection::open(&path)?.execute("INSERT INTO facts VALUES(9, 'new', 0)", [])?;
    assert!(rollback(job).is_err());
    assert_eq!(read(job)?.phase, Phase::Active);
    assert_eq!(
        Connection::open(path)?
            .query_row("SELECT count(*) FROM facts", [], |r| r.get::<_, i64>(0))?,
        2
    );
    let mut journal = read(job)?;
    journal.format += 1;
    publish(job, &journal)?;
    assert!(advance(source.path(), job).is_err());
    assert!(rollback(job).is_err());
    Ok(())
}

#[test]
fn refuse_missing_space_changed_source_and_damaged_backup() -> Result<()> {
    let source = tempdir()?;
    let dir = tempdir()?;
    let job = dir.path();
    let root = source.path();
    let _frozen = fixture(root)?;
    assert!(check_space(&inventory(root, true)?, 4, 1).is_err());
    assert!(advance(root, root).is_err());
    assert_eq!(advance(root, job)?, Phase::Inventoried);
    let other = tempdir()?;
    let _other = fixture(other.path())?;
    assert!(advance(other.path(), job).is_err());
    let meta = root.join("state/repos/a/repo_meta.json");
    fs::write(&meta, "{}")?;
    assert!(advance(root, job).is_err());
    fs::remove_file(meta)?;
    assert_eq!(advance(root, job)?, Phase::BackedUp);
    let j = read(job)?;
    let backup = verified(job, &j.backup, &j.sealed)?;
    fs::write(backup.join(A), b"bad")?;
    assert!(advance(root, job).is_err());
    assert!(rollback(job).is_err());
    assert_eq!(read(job)?.phase, Phase::BackedUp);
    Ok(())
}

#[test]
fn refuse_truncated_wal_and_concurrent_runner() -> Result<()> {
    let source = tempdir()?;
    let dir = tempdir()?;
    let file = source.path().join(A);
    fs::create_dir_all(file.parent().unwrap())?;
    Connection::open(file)?.execute_batch("CREATE TABLE t(id);")?;
    fs::write(source.path().join(format!("{A}-wal")), b"broken")?;
    let guard = lock(dir.path())?;
    assert!(advance(source.path(), dir.path()).is_err());
    drop(guard);
    assert_eq!(advance(source.path(), dir.path())?, Phase::Inventoried);
    assert!(advance(source.path(), dir.path()).is_err());
    assert!(active_bundle(dir.path()).is_err());
    Ok(())
}
