//! Windows can deny an atomic replacement while another process has the
//! destination open without FILE_SHARE_DELETE. Retry only that replacement:
//! replaying a Tantivy commit would also replay stateful writer operations.
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tantivy::directory::error::{DeleteError, LockError, OpenReadError, OpenWriteError};
use tantivy::directory::{
    Directory, DirectoryLock, FileHandle, Lock, MmapDirectory, WatchCallback, WatchHandle, WritePtr,
};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION,
};

#[derive(Clone, Debug)]
pub(super) struct WindowsDirectory {
    pub(super) inner: MmapDirectory,
    #[cfg(test)]
    pub(super) metadata_blocker: Arc<parking_lot::Mutex<Option<std::fs::File>>>,
}

fn write_metadata(
    path: &Path,
    mut write: impl FnMut() -> io::Result<()>,
    mut wait: impl FnMut(Duration),
) -> io::Result<()> {
    // At most 635 ms of backoff. Preserve permanent errors and the original OS code.
    let mut delays = [5, 10, 20, 40, 80, 160, 320].into_iter();
    loop {
        let Err(error) = write() else { return Ok(()) };
        if !matches!(
            error.raw_os_error().map(|code| code as u32),
            Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
        ) {
            return Err(error);
        }
        let Some(ms) = delays.next() else {
            tracing::warn!(file = %path.display(), %error, "index metadata replacement still blocked");
            return Err(error);
        };
        tracing::debug!(file = %path.display(), %error, ms, "retrying index metadata replacement");
        wait(Duration::from_millis(ms));
    }
}

impl Directory for WindowsDirectory {
    fn atomic_write(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        if path == Path::new("meta.json") || path == Path::new(".managed.json") {
            write_metadata(
                path,
                || self.inner.atomic_write(path, data),
                |delay| {
                    // Release the test reader only after a real failed replacement.
                    #[cfg(test)]
                    if path == Path::new("meta.json") {
                        drop(self.metadata_blocker.lock().take());
                    }
                    std::thread::sleep(delay);
                },
            )
        } else {
            self.inner.atomic_write(path, data)
        }
    }

    // Keep MmapDirectory's native file locks, watcher and segment handling.
    fn acquire_lock(&self, lock: &Lock) -> Result<DirectoryLock, LockError> {
        self.inner.acquire_lock(lock)
    }

    fn watch(&self, callback: WatchCallback) -> tantivy::Result<WatchHandle> {
        self.inner.watch(callback)
    }

    fn get_file_handle(&self, path: &Path) -> Result<Arc<dyn FileHandle>, OpenReadError> {
        self.inner.get_file_handle(path)
    }

    fn delete(&self, path: &Path) -> Result<(), DeleteError> {
        self.inner.delete(path)
    }

    fn exists(&self, path: &Path) -> Result<bool, OpenReadError> {
        self.inner.exists(path)
    }

    fn open_write(&self, path: &Path) -> Result<WritePtr, OpenWriteError> {
        self.inner.open_write(path)
    }

    fn atomic_read(&self, path: &Path) -> Result<Vec<u8>, OpenReadError> {
        self.inner.atomic_read(path)
    }

    fn sync_directory(&self) -> io::Result<()> {
        self.inner.sync_directory()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

    #[test]
    fn blocked_replace_preserves_old_metadata_until_handle_closes() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        let directory = MmapDirectory::open(root.path())?;
        for path in [Path::new("meta.json"), Path::new(".managed.json")] {
            directory.atomic_write(path, b"old")?;
            let mut reader = Some(
                OpenOptions::new()
                    .read(true)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                    .open(root.path().join(path))?,
            );
            write_metadata(
                path,
                || directory.atomic_write(path, b"new"),
                |_| {
                    assert_eq!(directory.atomic_read(path).unwrap(), b"old");
                    drop(reader.take());
                },
            )?;
            assert!(reader.is_none(), "expected a real sharing conflict");
            assert_eq!(directory.atomic_read(path)?, b"new");
        }
        Ok(())
    }

    #[test]
    fn retries_are_bounded_and_unrelated_errors_return_immediately() {
        for (code, expected_waits) in [(5, 7), (32, 7), (33, 7), (112, 0)] {
            let mut waits = Vec::new();
            let error = write_metadata(
                Path::new("meta.json"),
                || Err(io::Error::from_raw_os_error(code)),
                |delay| waits.push(delay),
            )
            .unwrap_err();
            assert_eq!(error.raw_os_error(), Some(code));
            assert_eq!(waits.len(), expected_waits);
            assert!(waits.iter().sum::<Duration>() <= Duration::from_millis(635));
        }
    }
}
