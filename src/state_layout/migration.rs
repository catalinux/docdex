//! Offline 0.2.103 migration rehearsal. The caller supplies a frozen bundle
//! (state/ and optionally personal_preferences/) and a separate private job
//! directory. No default paths, daemon registration, or in-place downgrade.
//! Only durable stores and scope metadata belong in this bundle. Rebuild
//! indexes and keep keys outside it. The journal is the sole generation pointer.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use tempfile::{Builder, NamedTempFile};
use walkdir::WalkDir;

const FORMAT: u32 = 2;
const LEGACY: &str = "0.2.103";

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Phase {
    Inventoried,
    BackedUp,
    RestoreVerified,
    Ready,
    Active,
    Restored,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Fingerprint {
    bytes: u64,
    sha256: String,
    permissions: String,
}

#[cfg(unix)]
fn permissions(path: &Path) -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    let m = path.metadata()?;
    Ok(format!("{}:{}:{:o}", m.uid(), m.gid(), m.mode() & 0o7777))
}

#[cfg(windows)]
fn permissions(path: &Path) -> Result<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Security::{
        GetFileSecurityW, DACL_SECURITY_INFORMATION, GROUP_SECURITY_INFORMATION,
        OWNER_SECURITY_INFORMATION,
    };
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let flags = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let mut bytes = 0;
    // SAFETY: name is NUL terminated. The first call just requests the size.
    unsafe {
        GetFileSecurityW(name.as_ptr(), flags, std::ptr::null_mut(), 0, &mut bytes);
    }
    if bytes == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let mut descriptor = vec![0u32; (bytes as usize).div_ceil(4)];
    // SAFETY: DWORD-aligned buffer holds at least bytes bytes and stays live
    // for the call. A concurrent change that needs more space fails closed.
    if unsafe {
        GetFileSecurityW(
            name.as_ptr(),
            flags,
            descriptor.as_mut_ptr().cast(),
            bytes,
            &mut bytes,
        )
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    let mut hash = Sha256::new();
    for word in descriptor {
        hash.update(word.to_ne_bytes());
    }
    hash.update([u8::from(path.metadata()?.permissions().readonly())]);
    Ok(hex::encode(hash.finalize()))
}

type Manifest = BTreeMap<PathBuf, Fingerprint>;

#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    format: u32,
    source_version: String,
    target_schemas: BTreeMap<String, u32>,
    source: PathBuf,
    input: Manifest,
    sealed: Manifest,
    upgraded: Manifest,
    user_versions: BTreeMap<PathBuf, i64>,
    phase: Phase,
    backup: Option<String>,
    restored: Option<String>,
    candidate: Option<String>,
}

fn target_schemas() -> BTreeMap<String, u32> {
    BTreeMap::from([
        ("memories".to_owned(), 2),
        ("knowledge_facts".to_owned(), 9),
    ])
}

fn is_db(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|s| s.to_str()),
        Some("db" | "sqlite")
    )
}

fn supported(path: &Path) -> bool {
    let parts: Vec<_> = path.iter().filter_map(|s| s.to_str()).collect();
    matches!(
        parts.as_slice(),
        [
            "state",
            "repos",
            _,
            "memory.db"
                | "knowledge.db"
                | "conversation.db"
                | "dag.db"
                | "symbols.db"
                | "repo_meta.json"
        ] | ["state", "repos", "repo_registry.json"]
            | [
                "state",
                "conversation_namespaces",
                _,
                "knowledge.db" | "conversation.db"
            ]
            | ["state", "profiles", "main.db"]
            | ["state", "auth", "repo_access.sqlite"]
            | ["personal_preferences", "personal_preferences.db"]
    )
}

fn inventory(root: &Path, raw: bool) -> Result<Manifest> {
    let mut files = Manifest::new();
    for entry in WalkDir::new(root).follow_root_links(false) {
        let entry = entry?;
        ensure!(!entry.path_is_symlink(), "linked entry in migration bundle");
        if entry.file_type().is_dir() {
            continue;
        }
        ensure!(entry.file_type().is_file(), "unsupported migration entry");
        let rel = entry.path().strip_prefix(root)?;
        let name = rel.to_str().context("non-UTF8 store path")?;
        // Store readers create advisory lock files even with no durable writes.
        if rel.parent() == Some(Path::new("state/locks")) && name.ends_with(".lock") {
            continue;
        }
        if let Some(base) = name
            .strip_suffix("-shm")
            .or_else(|| name.strip_suffix("-wal"))
        {
            let base = Path::new(base);
            ensure!(
                raw && supported(base) && is_db(base) && root.join(base).is_file(),
                "unexpected SQLite sidecar"
            );
            if name.ends_with("-shm") {
                continue;
            }
        } else {
            ensure!(supported(rel), "unsupported store {}", rel.display());
        }
        let mut hash = Sha256::new();
        let bytes = io::copy(&mut File::open(entry.path())?, &mut hash)?;
        ensure!(!is_db(rel) || bytes >= 100, "empty or truncated database");
        files.insert(
            rel.to_owned(),
            Fingerprint {
                bytes,
                sha256: hex::encode(hash.finalize()),
                permissions: permissions(entry.path())?,
            },
        );
    }
    ensure!(files.keys().any(|p| is_db(p)), "no databases to migrate");
    Ok(files)
}

fn check_space(files: &Manifest, copies: u64, free: u64) -> Result<()> {
    let bytes = files.values().fold(0u64, |sum, f| {
        sum.saturating_add(f.bytes).saturating_add(4096)
    });
    let needed = bytes
        .checked_mul(copies)
        .and_then(|v| v.checked_add(1024 * 1024))
        .context("migration size overflow")?;
    ensure!(
        free >= needed,
        "migration requires {needed} bytes, only {free} available"
    );
    Ok(())
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> Result<()> {
    Ok(File::open(dir)?.sync_all()?)
}
#[cfg(not(unix))]
fn sync_dir(_: &Path) -> Result<()> {
    Ok(())
}

fn publish(dir: &Path, journal: &Journal) -> Result<()> {
    let mut next = NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut next, journal)?;
    next.as_file().sync_all()?;
    next.persist(dir.join("journal.json"))?;
    sync_dir(dir)
}

fn verified(dir: &Path, name: &Option<String>, expected: &Manifest) -> Result<PathBuf> {
    let name = name.as_deref().context("missing generation")?;
    ensure!(
        name.starts_with("generation-")
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
        "invalid generation"
    );
    let home = dir.join(name);
    ensure!(
        home.symlink_metadata()?.file_type().is_dir(),
        "invalid generation root"
    );
    let path = home.join(".docdex");
    ensure!(
        inventory(&path, false)? == *expected,
        "generation changed, reconciliation required"
    );
    Ok(path)
}

/// Only the candidate receives schema writes. Check both the source schema
/// and the original fact rows, including rowids used by sqlite-vec.
fn upgrade(path: &Path) -> Result<()> {
    let (meta, data, old) = match path.file_name().and_then(|n| n.to_str()) {
        Some("memory.db") => ("memory_meta", "memories", "1"),
        Some("knowledge.db") => ("knowledge_meta", "knowledge_facts", "8"),
        _ => return Ok(()),
    };
    let db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let version = || {
        db.query_row(
            &format!("SELECT value FROM {meta} WHERE key='schema_version'"),
            [],
            |r| r.get::<_, String>(0),
        )
    };
    ensure!(version()? == old, "unexpected {data} source schema");
    let tables = if data == "memories" {
        let mut tables = vec!["memories"];
        if db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='memory_vec')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            tables.push("memory_vec");
        }
        tables
    } else {
        vec![
            "knowledge_entities",
            "knowledge_aliases",
            "knowledge_facts",
            "knowledge_episodes",
            "knowledge_edges",
            "knowledge_edge_evidence",
            "knowledge_edge_invalidations",
            "knowledge_entity_links",
            "session_events",
            "session_erased",
            "session_positions",
            "session_checkpoints",
            "session_links",
        ]
    };
    let mut queries = vec![format!(
        "SELECT key,value FROM {meta} WHERE key!='schema_version' ORDER BY key"
    )];
    for table in tables {
        let columns = db
            .prepare(&format!("SELECT * FROM {table} LIMIT 0"))?
            .column_names()
            .map(|name| format!("\"{}\"", name.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(",");
        queries.push(
            if matches!(
                table,
                "session_positions" | "session_checkpoints" | "session_links"
            ) {
                format!("SELECT {columns} FROM {table} ORDER BY {columns}")
            } else {
                format!("SELECT rowid, {columns} FROM {table} ORDER BY rowid")
            },
        );
    }
    let digest = || -> Result<Vec<_>> {
        queries
            .iter()
            .map(|query| -> Result<_> {
                let mut stmt = db.prepare(query)?;
                let count = stmt.column_count();
                let mut rows = stmt.query([])?;
                let mut hash = Sha256::new();
                while let Some(row) = rows.next()? {
                    for col in 0..count {
                        use rusqlite::types::ValueRef;
                        let value = row.get_ref(col)?;
                        match value {
                            ValueRef::Null => hash.update([0]),
                            ValueRef::Integer(i) => {
                                hash.update([1]);
                                hash.update(i.to_le_bytes());
                            }
                            ValueRef::Real(f) => {
                                hash.update([2]);
                                hash.update(f.to_le_bytes());
                            }
                            ValueRef::Text(b) | ValueRef::Blob(b) => {
                                hash.update([if matches!(value, ValueRef::Text(_)) {
                                    3
                                } else {
                                    4
                                }]);
                                hash.update((b.len() as u64).to_le_bytes());
                                hash.update(b);
                            }
                        }
                    }
                }
                Ok(hash.finalize())
            })
            .collect()
    };
    let before = digest()?;
    if data == "memories" {
        crate::memory::db::ensure_schema_version(&db)?;
    } else {
        crate::knowledge::KnowledgeStore::migrate_temporal_schema(&db)?;
    }
    ensure!(
        version()? == target_schemas()[data].to_string() && digest()? == before,
        "failed {data} comparison"
    );
    Ok(())
}

fn copy_generation(
    dir: &Path,
    from: &Path,
    expected: &Manifest,
    phase: Phase,
) -> Result<(String, Manifest, BTreeMap<PathBuf, i64>)> {
    let raw = phase == Phase::Inventoried;
    #[cfg(not(target_env = "musl"))]
    crate::memory::db::ensure_vec_extension_loaded()?;
    check_space(
        expected,
        if raw { 2 } else { 1 },
        fs4::available_space(dir)?,
    )?;
    let temp = Builder::new().prefix("generation-").tempdir_in(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700))?;
    }
    let root = temp.path().join(".docdex");
    fs::create_dir(&root)?;
    for (rel, fingerprint) in expected {
        let dest = root.join(rel);
        let parent = dest.parent().context("missing generation directory")?;
        fs::create_dir_all(parent)?;
        #[cfg(unix)]
        for dir in parent.ancestors().take_while(|d| *d != root) {
            let original = from.join(dir.strip_prefix(&root)?);
            fs::set_permissions(dir, original.metadata()?.permissions())?;
        }
        let mut output = File::create_new(&dest)?;
        #[cfg(unix)]
        output.set_permissions(from.join(rel).metadata()?.permissions())?;
        ensure!(
            permissions(&dest)? == fingerprint.permissions,
            "destination permissions differ for {}",
            rel.display()
        );
        io::copy(&mut File::open(from.join(rel))?, &mut output)?;
        output.sync_all()?;
    }
    ensure!(
        inventory(&root, raw)? == *expected && inventory(from, raw)? == *expected,
        "offline source changed during copy"
    );
    let mut versions = BTreeMap::new();
    for rel in expected.keys().filter(|p| is_db(p)) {
        if phase == Phase::RestoreVerified {
            upgrade(&root.join(rel))?;
        }
        let version = crate::sqlite::seal_offline_copy(&root.join(rel))
            .with_context(|| format!("verify {}", rel.display()))?;
        versions.insert(rel.clone(), version);
    }
    let sealed = inventory(&root, false)?;
    for (path, fingerprint) in &sealed {
        ensure!(
            expected
                .get(path)
                .is_some_and(|f| f.permissions == fingerprint.permissions),
            "permissions changed during migration"
        );
    }
    ensure!(
        phase != Phase::BackedUp || sealed == *expected,
        "restore differs from backup"
    );
    for entry in WalkDir::new(temp.path()).contents_first(true) {
        let entry = entry?;
        if entry.file_type().is_dir() {
            sync_dir(entry.path())?;
        }
    }
    // A crash before publishing leaves only an unreferenced generation.
    let path = temp.keep();
    sync_dir(dir)?;
    Ok((
        path.file_name().unwrap().to_str().unwrap().into(),
        sealed,
        versions,
    ))
}

/// Advance exactly one durable step. A completed or rolled-back job is stable.
/// Pass the same frozen source on retries. The destination must already exist.
pub fn advance(source: &Path, job: &Path) -> Result<Phase> {
    let source = source.canonicalize()?;
    let job = job.canonicalize()?;
    ensure!(
        source.is_dir() && job.is_dir() && !source.starts_with(&job) && !job.starts_with(&source),
        "migration directories must be disjoint"
    );
    let _lock = lock(&job)?;
    let path = job.join("journal.json");
    let input = inventory(&source, true)?;
    if !path.try_exists()? {
        check_space(&input, 4, fs4::available_space(&job)?)?;
        let journal = Journal {
            format: FORMAT,
            source_version: LEGACY.into(),
            target_schemas: target_schemas(),
            source,
            input,
            sealed: Manifest::new(),
            upgraded: Manifest::new(),
            user_versions: BTreeMap::new(),
            phase: Phase::Inventoried,
            backup: None,
            restored: None,
            candidate: None,
        };
        publish(&job, &journal)?;
        return Ok(journal.phase);
    }
    let mut j = read(&job)?;
    ensure!(
        source == j.source && input == j.input,
        "source identity or contents changed"
    );
    step(&job, &mut j)?;
    Ok(j.phase)
}

fn step(job: &Path, j: &mut Journal) -> Result<()> {
    match j.phase {
        Phase::Inventoried => {
            let (name, sealed, versions) = copy_generation(job, &j.source, &j.input, j.phase)?;
            j.backup = Some(name);
            j.sealed = sealed;
            j.user_versions = versions;
            j.phase = Phase::BackedUp;
        }
        Phase::BackedUp | Phase::RestoreVerified => {
            let backup = verified(job, &j.backup, &j.sealed)?;
            let (name, manifest, versions) = copy_generation(job, &backup, &j.sealed, j.phase)?;
            ensure!(versions == j.user_versions, "schema versions changed");
            if j.phase == Phase::BackedUp {
                j.restored = Some(name);
                j.phase = Phase::RestoreVerified;
            } else {
                j.upgraded = manifest;
                j.candidate = Some(name);
                j.phase = Phase::Ready;
            }
        }
        Phase::Ready | Phase::Active | Phase::Restored => {
            verified(job, &j.backup, &j.sealed)?;
            verified(job, &j.restored, &j.sealed)?;
            if j.phase == Phase::Restored {
                return Ok(());
            }
            verified(job, &j.candidate, &j.upgraded)?;
            if j.phase == Phase::Active {
                return Ok(());
            }
            j.phase = Phase::Active;
        }
    }
    publish(job, j)
}

fn lock(dir: &Path) -> Result<File> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("migration.lock"))?;
    fs4::FileExt::try_lock_exclusive(&file)?;
    Ok(file)
}

fn read(job: &Path) -> Result<Journal> {
    let j: Journal = serde_json::from_reader(File::open(job.join("journal.json"))?)?;
    ensure!(
        j.format == FORMAT && j.source_version == LEGACY && j.target_schemas == target_schemas(),
        "unsupported migration version"
    );
    Ok(j)
}

/// Switch back to the tested restore. After backup, no source is required.
/// Refuse to hide post-upgrade writes. No generation is overwritten or deleted.
pub fn rollback(job: &Path) -> Result<PathBuf> {
    let _lock = lock(job)?;
    let mut j = read(job)?;
    if j.phase == Phase::Inventoried {
        ensure!(
            inventory(&j.source, true)? == j.input,
            "source changed before backup"
        );
        step(job, &mut j)?;
    }
    if j.phase == Phase::BackedUp {
        step(job, &mut j)?;
    }
    let path = verified(job, &j.restored, &j.sealed)?;
    if j.phase != Phase::Restored {
        if matches!(j.phase, Phase::Ready | Phase::Active) {
            verified(job, &j.candidate, &j.upgraded)?;
        }
        j.phase = Phase::Restored;
        publish(job, &j)?;
    }
    Ok(path)
}

/// Resolve the selected .docdex bundle. Its parent is the isolated daemon home.
pub fn active_bundle(job: &Path) -> Result<PathBuf> {
    let j = read(job)?;
    match j.phase {
        Phase::Active => verified(job, &j.candidate, &j.upgraded),
        Phase::Restored => verified(job, &j.restored, &j.sealed),
        _ => anyhow::bail!("no active generation"),
    }
}

#[cfg(test)]
#[path = "migration_tests.rs"]
mod tests;
