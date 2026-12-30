use super::*;
use sha2::{Digest, Sha256};
use std::ops::Bound::{Excluded, Unbounded};

impl FileStamp {
    pub(super) fn matches_metadata(&self, other: &Self) -> bool {
        self.bytes == other.bytes && self.modified_ns == other.modified_ns
    }
    pub(super) fn bind(&mut self, ingest: &DocumentIngest, encrypted: bool) {
        if !encrypted && ingest.read_error.is_none() {
            self.digest = Some(Sha256::digest(ingest.content.as_bytes()).into());
        }
    }
    pub(super) fn matches_content(&self, path: &Path) -> bool {
        self.check_content(path).unwrap_or(false)
    }

    fn check_content(&self, path: &Path) -> io::Result<bool> {
        let Some(expected) = self.digest else {
            return Ok(false);
        };
        let mut file = File::open(path)?.take(self.bytes.saturating_add(1));
        let mut hash = Sha256::new();
        let size = io::copy(&mut file, &mut hash)?;
        Ok(size == self.bytes && <[u8; 32]>::from(hash.finalize()) == expected)
    }
}

enum FileState {
    Missing,
    Excluded,
    Changed(FileStamp, String),
    Unchanged,
    Unavailable(io::Error),
}

impl FileState {
    fn from_probe(result: io::Result<Self>) -> Self {
        match result {
            Ok(state) => state,
            Err(err) if err.kind() == io::ErrorKind::NotFound => Self::Missing,
            Err(err) => Self::Unavailable(err),
        }
    }
}

impl Indexer {
    /// Read source bytes only when they still match a complete indexed generation.
    /// Callers assembling several pieces must also compare their generations and
    /// recheck the evidence immediately before delivering the result.
    pub(crate) fn read_verified_source(
        &self,
        path: &str,
        max_bytes: usize,
    ) -> Result<Option<(String, String, IndexGeneration)>> {
        if self.config.repo_encryption().is_enabled() || !self.search_hit_allowed(path) {
            return Ok(None);
        }
        let (source, generation) = self.observe_generation(|| {
            let Some(stamp) = self.evidence_stamp(path) else {
                return Ok(None);
            };
            let Some(expected) = stamp.digest else {
                return Ok(None);
            };
            if stamp.bytes > max_bytes as u64 {
                return Ok(None);
            }
            let resolved = match self.repo_root.join(path).canonicalize() {
                Ok(path) if path.starts_with(&self.repo_root) => path,
                _ => return Ok(None),
            };
            let mut bytes = Vec::new();
            match File::open(resolved).and_then(|file| {
                file.take((max_bytes as u64).saturating_add(1))
                    .read_to_end(&mut bytes)
            }) {
                Ok(_) => {}
                Err(_) => return Ok(None),
            }
            let digest: [u8; 32] = Sha256::digest(&bytes).into();
            if bytes.len() as u64 != stamp.bytes || digest != expected {
                return Ok(None);
            }
            let Ok(content) = String::from_utf8(bytes) else {
                return Ok(None);
            };
            Ok(Some((content, hex::encode(digest))))
        })?;
        if generation.partial {
            return Ok(None);
        }
        Ok(source.map(|(content, digest)| (content, digest, generation)))
    }

    pub(super) fn indexed_stamp(&self, path: &str) -> Option<FileStamp> {
        self.file_stamps.read().as_ref()?.get(path).cloned()
    }

    fn evidence_stamp(&self, path: &str) -> Option<FileStamp> {
        let stamp = self.indexed_stamp(path)?;
        if let Some(view) = self.overlay.read().as_ref() {
            let digest = view.read_digest(Path::new(path)).ok()??;
            if hex::encode(stamp.digest?) != digest {
                return None;
            }
        }
        Some(stamp)
    }
    pub(super) fn evidence_current(&self, path: &str) -> bool {
        self.verify_evidence(path).is_some()
    }

    // None preserves the existing stale/unreadable-content filter.
    pub(super) fn verify_evidence(&self, path: &str) -> Option<ContentVerification> {
        if self.config.repo_encryption().is_enabled() {
            return Some(ContentVerification::unverified(
                VerificationReason::EncryptedSnapshot,
            ));
        }
        let Some(stamp) = self.evidence_stamp(path) else {
            if self.overlay.read().is_some() {
                return None;
            }
            return Some(ContentVerification::unverified(
                VerificationReason::MissingStamp,
            ));
        };
        #[cfg(test)]
        if stamp.digest.is_some() {
            self.evidence_hashes
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        stamp
            .matches_content(&self.repo_root.join(path))
            .then_some(ContentVerification::Verified)
    }

    // SQLite records carry no generation identifier. Only return them
    // when the publication stayed stable and their source still matches.
    pub(super) fn read_structural_evidence<T>(
        &self,
        path: &str,
        read: impl FnOnce() -> Result<Option<T>>,
    ) -> Result<Option<T>> {
        let (record, generation) = self.observe_generation(|| {
            if !self.search_hit_allowed(path) || !self.evidence_current(path) {
                return Ok(None);
            }
            read()
        })?;
        Ok(if generation.partial { None } else { record })
    }

    pub(super) fn retain_current_matches<T>(
        &self,
        rows: &mut Vec<T>,
        generation: &IndexGeneration,
        path: impl Fn(&T) -> &str,
    ) {
        if generation.partial {
            rows.clear();
            return;
        }
        rows.retain(|row| self.search_hit_allowed(path(row)) && self.evidence_current(path(row)));
        if *generation != self.generation() {
            rows.clear();
        }
    }

    // Rotate by key so a batch never has to materialize the full manifest.
    pub(crate) fn verify_batch(&self, after: &str, limit: usize) -> Result<String> {
        let _gate = self.indexing_gate.acquire()?;
        if self.config.repo_encryption().is_enabled() || self.generation().partial {
            return Ok(String::new());
        }
        let keys: Vec<_> = {
            let guard = self.file_stamps.read();
            let Some(map) = guard.as_ref() else {
                return Ok(String::new());
            };
            map.range::<str, _>((Excluded(after), Unbounded))
                .take(limit)
                .map(|(k, _)| k.clone())
                .collect()
        };
        self.apply_paths(keys.iter().map(|key| self.repo_root.join(key)))?;
        Ok(keys.last().cloned().unwrap_or_default())
    }

    // Notification events can be stale by the time the queue drains. Check
    // the current state before deleting anything or replacing a document.
    fn probe(&self, path: &Path, rel: &str, old: Option<&FileStamp>) -> io::Result<FileState> {
        let resolved = path.canonicalize()?;
        if resolved != path
            || resolved.starts_with(&self.canonical_state_dir)
            || !file_path_policy(path, Path::new(rel), &self.config).should_index()
        {
            return Ok(FileState::Excluded);
        }
        let metadata = resolved.metadata()?;
        if !metadata.is_file()
            || (metadata.len() > MAX_BINARY_FILE_BYTES && is_probably_binary(path)?)
        {
            return Ok(FileState::Excluded);
        }
        let stamp = FileStamp::from_metadata(&metadata)?;
        if let Some(old) = old {
            if old.matches_metadata(&stamp) && old.check_content(path)? {
                return Ok(FileState::Unchanged);
            }
        }
        Ok(FileState::Changed(stamp, fs::read_to_string(path)?))
    }

    pub(crate) fn apply_watcher_batch(&self, paths: Vec<PathBuf>) -> Result<()> {
        let _gate = self.indexing_gate.acquire()?;
        let _background = crate::resources::Background::enter();
        if self.config.repo_encryption().is_enabled() {
            return Ok(());
        }
        self.apply_paths(paths)
    }

    pub(super) fn apply_paths(&self, paths: impl IntoIterator<Item = PathBuf>) -> Result<()> {
        let mut changed = Vec::new();
        for path in paths {
            let Ok(key) = self.rel_path(&path) else {
                continue;
            };
            if !is_safe_rel_path(&key) {
                continue;
            }
            let old = self.indexed_stamp(&key);
            let state = FileState::from_probe(self.probe(&path, &key, old.as_ref()));
            match state {
                FileState::Unavailable(err) => {
                    warn!(target:"docdexd",error=?err,rel_path=%key,"source unavailable; preserving indexed document for retry");
                    continue;
                }
                FileState::Unchanged => continue,
                FileState::Missing | FileState::Excluded if old.is_none() => continue,
                FileState::Missing | FileState::Excluded => {
                    if changed.is_empty() {
                        self.begin_update(false)?;
                    }
                    self.delete_file_uncoordinated(path, false)?;
                }
                FileState::Changed(stamp, content) => {
                    if changed.is_empty() {
                        self.begin_update(false)?;
                    }
                    self.replace_document(&path, key.clone(), stamp, content)?;
                }
            }
            changed.push(key);
        }
        if !changed.is_empty() {
            self.publish_generation(Some(&changed))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_context_refuses_a_partially_published_batch() -> Result<()> {
        use crate::orchestrator::{budget::Counter, task_context::assemble};

        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let root = repo.path().canonicalize()?;
        let first = root.join("one.rs");
        let second = root.join("two.rs");
        fs::write(&first, "pub fn old_one() {}\n")?;
        fs::write(&second, "pub fn old_two() {}\n")?;
        let config = IndexConfig::with_overrides(
            &root,
            Some(state.path().to_path_buf()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(root, config)?;
        index.reindex_all_blocking()?;
        let before = index.generation();
        fs::write(&first, "pub fn new_one() {}\n")?;
        fs::write(&second, "pub fn new_two() {}\n")?;
        let paths = [first, second].into_iter().enumerate().map(|(i, path)| {
            if i == 1 {
                assert!(index.generation().partial);
                let error = assemble(&index, "new", &[], false, 4_000, Counter::Utf8Bytes)
                    .expect_err("partially published context must be rejected");
                assert_eq!(
                    error
                        .downcast_ref::<crate::error::AppError>()
                        .map(|e| e.code),
                    Some("snapshot_changed")
                );
            }
            path
        });
        index.apply_paths(paths)?;
        let after = index.generation();
        assert!(!after.partial);
        assert_ne!(before.id, after.id);
        let packet = assemble(
            &index,
            "new",
            &["one.rs".into(), "two.rs".into()],
            false,
            4_000,
            Counter::Utf8Bytes,
        )?;
        assert_eq!(packet["snapshot"], after.id);
        let evidence = packet["evidence"].as_array().unwrap();
        for (path, expected) in [("one.rs", "new_one"), ("two.rs", "new_two")] {
            assert!(evidence.iter().any(|item| {
                item["path"] == path && item["text"].as_str().unwrap().contains(expected)
            }));
        }
        Ok(())
    }

    #[test]
    #[cfg(windows)]
    fn indexer_retries_blocked_metadata_on_create_and_reopen() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let source = repo.path().join("one.rs");
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let open = || Indexer::with_config(repo.path().to_owned(), config.clone());
        let block_metadata = |index: &Indexer| -> Result<()> {
            let reader = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .open(index.state_dir().join("meta.json"))?;
            *index.config().metadata_blocker.lock() = Some(reader);
            Ok(())
        };

        fs::write(&source, "pub fn alpha() {}")?;
        let index = open()?;
        block_metadata(&index)?;
        index
            .reindex_all_blocking()
            .context("commit new index under contention")?;
        assert!(config.metadata_blocker.lock().is_none());
        let first = index.generation();
        assert!(!first.partial);
        drop(index);

        let index = open()?;
        assert_eq!(index.generation(), first);
        reconciliation_snapshot(&index, "reopen after blocked creation", Some("alpha"))?;
        fs::write(&source, "pub fn bravo() {}")?;
        block_metadata(&index)?;
        index
            .verify_batch("", 32)
            .context("commit reopened index under contention")?;
        assert!(config.metadata_blocker.lock().is_none());
        let updated = index.generation();
        assert!(!updated.partial);
        assert_ne!(updated.id, first.id);
        drop(index);

        let reader = Indexer::with_config_read_only(repo.path().to_owned(), config)?;
        assert_eq!(reader.generation(), updated);
        reconciliation_snapshot(&reader, "reopen after blocked update", Some("bravo"))?;
        Ok(())
    }

    #[test]
    fn verified_source_requires_current_indexed_bytes_and_complete_generation() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let root = repo.path().canonicalize()?;
        let source = root.join("one.rs");
        fs::write(&source, "pub fn alpha() {}")?;
        let config = IndexConfig::with_overrides(
            &root,
            Some(state.path().to_path_buf()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(root, config).context("open source verification index")?;
        index
            .reindex_all_blocking()
            .context("index initial source")?;

        let (text, digest, generation) = index.read_verified_source("one.rs", 100)?.unwrap();
        assert_eq!(text, "pub fn alpha() {}");
        assert_eq!(digest, hex::encode(Sha256::digest(text.as_bytes())));
        assert_eq!(generation, index.generation());
        assert!(index.read_verified_source("one.rs", 1)?.is_none());
        assert!(index.read_verified_source("../one.rs", 100)?.is_none());
        let pending = index.config().state_dir().join("index.pending");
        fs::write(&pending, "pending")?;
        assert!(index.read_verified_source("one.rs", 100)?.is_none());
        fs::remove_file(pending)?;

        fs::write(&source, "pub fn bravo() {}")?;
        assert!(index.read_verified_source("one.rs", 100)?.is_none());
        index
            .verify_batch("", 32)
            .context("publish changed source")?;
        assert_eq!(
            index.read_verified_source("one.rs", 100)?.unwrap().0,
            "pub fn bravo() {}"
        );
        fs::remove_file(source)?;
        assert!(index.read_verified_source("one.rs", 100)?.is_none());
        Ok(())
    }

    #[test]
    fn unavailable_input_is_retried_and_batch_publishes_once() -> Result<()> {
        assert!(matches!(
            FileState::from_probe(Err(io::ErrorKind::PermissionDenied.into())),
            FileState::Unavailable(_)
        ));
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let root = repo.path().canonicalize()?;
        let first = root.join("one.rs");
        let second = root.join("two.rs");
        fs::write(&first, "pub fn retained() {}")?;
        fs::write(&second, "pub fn removed() {}")?;
        let config = IndexConfig::with_overrides(
            &root,
            Some(state.path().to_path_buf()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(root.clone(), config)?;
        index.reindex_all_blocking()?;
        index.reconcile_all_blocking()?;
        let before = index.generation();
        let stamp = index.indexed_stamp("one.rs");
        // A failed UTF-8 read exercises the same retry path on all platforms.
        fs::write(&first, [0xff, 0xff])?;
        index.verify_batch("", 32)?;
        index.reconcile_all_blocking()?;
        assert_eq!(before, index.generation());
        assert_eq!(index.indexed_stamp("one.rs"), stamp);
        assert!(index
            .fetch_document_in(&index.reader.searcher(), "one.rs")?
            .is_some());
        assert!(index.read_symbols("one.rs")?.is_none());
        fs::write(&first, "pub fn restored() {}")?;
        index.verify_batch("", 32)?;
        assert!(index
            .read_symbols("one.rs")?
            .unwrap()
            .symbols
            .iter()
            .any(|s| s.name == "restored"));
        let previous = index.generation();
        fs::remove_file(&second)?;
        fs::write(&first, "pub fn updated() {}")?;
        let paths = [second, first].into_iter().enumerate().map(|(i, path)| {
            if i == 1 {
                let during = index.generation();
                assert!(during.partial);
                assert_eq!(during.id, previous.id);
            }
            path
        });
        index.apply_paths(paths)?;
        assert!(!index.generation().partial);
        assert_ne!(previous.id, index.generation().id);
        assert!(index.indexed_stamp("two.rs").is_none());
        assert_eq!(index.search("updated", 1)?.len(), 1);
        Ok(())
    }

    fn reconciliation_snapshot(
        index: &Indexer,
        phase: &str,
        expected: Option<&str>,
    ) -> Result<serde_json::Value> {
        let generation = index.generation();
        assert!(!generation.partial, "{phase}");
        let mut results = std::collections::BTreeMap::new();
        for term in ["alpha", "bravo", "gamma"] {
            let hits = index.search(term, 2)?;
            let paths: Vec<_> = hits
                .into_iter()
                .map(|hit| {
                    assert_eq!(
                        hit.content_verification,
                        ContentVerification::Verified,
                        "{phase}"
                    );
                    hit.rel_path
                })
                .collect();
            if expected == Some(term) {
                assert_eq!(paths, ["one.rs"], "{phase}: {term}");
            } else {
                assert!(paths.is_empty(), "{phase}: {term}");
            }
            results.insert(term, paths);
        }
        let digest = index
            .indexed_stamp("one.rs")
            .and_then(|stamp| stamp.digest)
            .map(hex::encode);
        let source = index.read_verified_source("one.rs", 100)?;
        if let Some(term) = expected {
            let (text, verified, observed) = source.expect("verified source");
            assert_eq!(text, format!("pub fn {term}() {{}}"));
            assert_eq!(digest.as_ref(), Some(&verified));
            assert_eq!(generation, observed);
        } else {
            assert!(source.is_none());
            assert!(index.indexed_stamp("one.rs").is_none());
            assert!(index.snapshot_with_snippet("one.rs", None, 2)?.is_none());
            assert!(index.read_symbols("one.rs")?.is_none());
            assert!(index.read_ast("one.rs", 100)?.is_none());
        }
        Ok(serde_json::json!({
            "phase": phase, "generation": generation.id, "sha256": digest,
            "documents": index.num_docs(), "results": results,
        }))
    }

    #[tokio::test]
    async fn same_timestamp_and_size_are_verified_without_watcher() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let path = repo.path().join("one.rs");
        fs::write(&path, "pub fn alpha() {}")?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_path_buf()),
            vec![],
            vec![],
            true,
        )?;
        let open = || Indexer::with_config(repo.path().to_path_buf(), config.clone());
        let index = open()?;
        index.reindex_all_blocking()?;
        index.reconcile_all_blocking()?;
        let initial = reconciliation_snapshot(&index, "initial", Some("alpha"))?;
        let original = fs::metadata(&path)?;
        let time = original.modified()?;
        drop(index);
        fs::write(&path, "pub fn bravo() {}")?;
        fs::OpenOptions::new()
            .write(true)
            .open(&path)?
            .set_times(fs::FileTimes::new().set_modified(time))?;
        let edited = fs::metadata(&path)?;
        assert_eq!(original.len(), edited.len());
        assert_eq!(time, edited.modified()?);
        let index = open()?;
        assert!(!index.needs_reconciliation()?);
        let (hits, mut query) = index.search_with_query_meta("alpha", 2)?;
        query.observe_freshness(&index, true).await;
        assert_eq!(
            serde_json::to_value(query.freshness)?["worktree"]["status"],
            "metadata_match"
        );
        assert!(hits.is_empty());
        assert_eq!(query.omissions.get("stale_content"), Some(&1));
        assert!(index.snapshot_with_snippet("one.rs", None, 2)?.is_none());
        assert!(index.read_symbols("one.rs")?.is_none());
        assert!(index.read_ast("one.rs", 100)?.is_none());
        assert!(index
            .search_ast_kinds_with_mode(&["function".into()], 10, AstSearchMode::Any)?
            .iter()
            .all(|m| m.file != "one.rs"));
        index.reconcile_all_blocking()?;
        let reconciled = reconciliation_snapshot(&index, "reconciled", Some("bravo"))?;
        assert_ne!(initial["generation"], reconciled["generation"]);
        assert_ne!(initial["sha256"], reconciled["sha256"]);
        let stamp = index
            .file_stamps
            .write()
            .as_mut()
            .unwrap()
            .remove("one.rs")
            .unwrap();
        assert_eq!(
            index.search("bravo", 2)?[0].content_verification,
            ContentVerification::unverified(VerificationReason::MissingStamp)
        );
        index
            .file_stamps
            .write()
            .as_mut()
            .unwrap()
            .insert("one.rs".to_owned(), stamp);
        assert!(index
            .read_symbols("one.rs")?
            .unwrap()
            .symbols
            .iter()
            .any(|s| s.name == "bravo"));
        assert!(index.read_ast("one.rs", 100)?.is_some());
        fs::write(&path, "pub fn gamma() {}")?;
        fs::OpenOptions::new()
            .write(true)
            .open(&path)?
            .set_times(fs::FileTimes::new().set_modified(time))?;
        assert!(!index.needs_reconciliation()?);
        index.verify_batch("", 32)?;
        let batch = reconciliation_snapshot(&index, "verified_batch", Some("gamma"))?;
        assert_ne!(reconciled["generation"], batch["generation"]);
        let documents = index.num_docs();

        fs::remove_file(&path)?;
        assert!(index.needs_reconciliation()?);
        assert!(index.search("gamma", 2)?.is_empty());
        index.reconcile_all_blocking()?;
        let deleted = reconciliation_snapshot(&index, "deleted", None)?;
        assert_ne!(batch["generation"], deleted["generation"]);
        assert_eq!(index.num_docs() + 1, documents);
        drop(index);

        // Reopen the persisted generation without reindexing or starting a watcher.
        let index = open()?;
        assert!(!index.needs_reconciliation()?);
        let reopened = reconciliation_snapshot(&index, "reopened", None)?;
        assert_eq!(deleted["generation"], reopened["generation"]);
        assert_eq!(index.num_docs() + 1, documents);

        if let Some(output) = std::env::var_os("DOCDEX_T11_REPORT") {
            let platform = if cfg!(target_os = "linux")
                && fs::read_to_string("/proc/sys/kernel/osrelease")
                    .is_ok_and(|s| s.to_lowercase().contains("microsoft"))
            {
                "wsl"
            } else {
                std::env::consts::OS
            };
            let report = serde_json::json!({
                "platform": platform, "watcher": false, "path": "one.rs",
                "bytes": original.len(), "mtime_preserved": true,
                "steps": [initial, reconciled, batch, deleted, reopened],
            });
            fs::write(output, serde_json::to_vec_pretty(&report)?)?;
        }
        Ok(())
    }
}
