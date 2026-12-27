use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::time::Duration;

pub(crate) const SQLITE_BUSY_TIMEOUT_SECS: u64 = 5;

pub(crate) fn open_rw_create_full_mutex(path: &Path, label: &str) -> Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_FULL_MUTEX,
    )
    .with_context(|| format!("open {}", path.display()))?;
    set_busy_timeout(&conn, label)?;
    Ok(conn)
}

pub(crate) fn set_busy_timeout(conn: &Connection, label: &str) -> Result<()> {
    conn.busy_timeout(Duration::from_secs(SQLITE_BUSY_TIMEOUT_SECS))
        .with_context(|| format!("set {label} database busy timeout"))
}

pub(crate) fn enable_wal_and_foreign_keys(conn: &Connection, label: &str) -> Result<()> {
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")
        .with_context(|| format!("enable {label} database WAL mode"))?;
    Ok(())
}

/// Recover a private, offline copy only. Never checkpoint the source database.
/// Rebuilding the WAL index from scratch also avoids trusting a stale -shm.
pub(crate) fn seal_offline_copy(path: &Path) -> Result<i64> {
    let mut name = path.as_os_str().to_owned();
    name.push("-wal");
    let wal = Path::new(&name);
    let wal_bytes = if wal.try_exists()? {
        wal.metadata()?.len()
    } else {
        0
    };
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    if wal_bytes > 0 {
        let page = u64::from(conn.query_row("PRAGMA page_size", [], |r| r.get::<_, u32>(0))?);
        let (busy, frames, written): (i64, i64, i64) =
            conn.query_row("PRAGMA wal_checkpoint(FULL)", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        // SQLite can silently ignore an invalid tail. Fail closed even for
        // ambiguous recycled frames. A fresh offline checkpoint can be retried.
        anyhow::ensure!(
            busy == 0
                && frames >= 0
                && written == frames
                && wal_bytes == 32 + (page + 24) * frames as u64,
            "incomplete or ambiguous WAL for {}",
            path.display()
        );
    }
    let result: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    anyhow::ensure!(
        result == "ok",
        "SQLite integrity check failed for {}",
        path.display()
    );
    anyhow::ensure!(
        !conn.prepare("PRAGMA foreign_key_check")?.exists([])?,
        "foreign key check failed"
    );
    let version = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    conn.close().map_err(|(_, e)| e)?;
    anyhow::ensure!(!wal.try_exists()?, "WAL still present after checkpoint");
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)?
        .sync_all()?;
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn open_rw_create_full_mutex_sets_busy_timeout() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("test.db");
        let conn = open_rw_create_full_mutex(&path, "test")?;
        let busy_timeout_ms: i64 = conn.query_row("PRAGMA busy_timeout", [], |row| row.get(0))?;
        assert!(busy_timeout_ms >= (SQLITE_BUSY_TIMEOUT_SECS as i64) * 1000);
        Ok(())
    }
}
