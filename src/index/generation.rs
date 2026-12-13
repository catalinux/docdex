use super::*;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct IndexGeneration {
    pub id: String,
    pub partial: bool,
    pub repository: String,
    pub worktree: String,
    pub revision: Option<String>,
    pub dirty: Option<bool>,
    pub parsers: serde_json::Value,
    pub manifest_version: u32,
    pub symbols_version: u32,
    pub impact_version: u32,
    pub lexical_opstamp: u64,
    pub encrypted: bool,
}

impl IndexGeneration {
    pub(super) fn initial(root: &Path, config: &IndexConfig, index: &Index) -> Result<Self> {
        Ok(Self {
            id: uuid::Uuid::new_v4().to_string(),
            partial: true,
            repository: crate::repo_manager::repo_fingerprint_sha256(root)?,
            worktree: crate::repo_manager::fingerprint::legacy_repo_id_for_root(root),
            revision: None,
            dirty: None,
            parsers: crate::symbols::current_parser_versions(),
            manifest_version: 1,
            symbols_version: crate::symbols::SYMBOLS_SCHEMA_VERSION,
            impact_version: crate::impact::IMPACT_GRAPH_SCHEMA_VERSION,
            lexical_opstamp: index.load_metas()?.opstamp,
            encrypted: config.repo_encryption().is_enabled(),
        })
    }
    pub(super) fn compatible(&self, old: &Self) -> bool {
        self.repository == old.repository
            && self.worktree == old.worktree
            && self.parsers == old.parsers
            && self.manifest_version == old.manifest_version
            && self.symbols_version == old.symbols_version
            && self.impact_version == old.impact_version
            && self.lexical_opstamp == old.lexical_opstamp
            && self.encrypted == old.encrypted
    }
    fn git_state(&mut self, root: &Path) {
        self.revision = None;
        self.dirty = None;
        if self.encrypted || !root.join(".git").exists() {
            return;
        }
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .current_dir(root)
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env_remove("GIT_INDEX_FILE")
                .args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
                .args(args)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| o.stdout)
        };
        self.revision = git(&["rev-parse", "--verify", "HEAD"])
            .and_then(|b| String::from_utf8(b).ok())
            .map(|s| s.trim().to_owned());
        self.dirty = git(&[
            "status",
            "--porcelain",
            "--untracked-files=normal",
            "--ignore-submodules=all",
        ])
        .map(|b| !b.is_empty());
    }
}

impl Indexer {
    pub fn generation(&self) -> IndexGeneration {
        let mut current = self.generation.lock();
        if self.pending_path().exists() {
            let mut observed = current.clone();
            observed.partial = true;
            return observed;
        }
        // A read-only MCP service can share its state directory with an HTTP
        // writer. Tantivy's automatic reload does not refresh our manifest.
        if self.is_read_only() && self.refresh_reader(&mut current).is_err() {
            current.partial = true;
        }
        current.clone()
    }

    /// Keep the identity seen before reading any layer, even if a writer
    /// finishes publication between the document read and response assembly.
    pub(crate) fn observe_generation<T>(
        &self,
        read: impl FnOnce() -> Result<T>,
    ) -> Result<(T, IndexGeneration)> {
        let mut start = self.generation();
        let value = read()?;
        start.partial |= start != self.generation();
        Ok((value, start))
    }

    fn refresh_reader(&self, current: &mut IndexGeneration) -> Result<()> {
        let opstamp = self.index.load_metas()?.opstamp;
        if current.lexical_opstamp == opstamp && !current.partial {
            return Ok(());
        }
        let record: IndexReadyRecord = serde_json::from_slice(&fs::read(self.index_ready_path())?)?;
        let mut expected = current.clone();
        expected.lexical_opstamp = opstamp;
        let mut published = record
            .generation
            .filter(|g| expected.compatible(g))
            .ok_or_else(|| anyhow!("generation does not match the committed index"))?;
        self.reader.reload()?;
        if self.pending_path().exists() || self.index.load_metas()?.opstamp != opstamp {
            return Err(anyhow!("index changed while refreshing the reader"));
        }
        published.partial |=
            record.files.is_none() || (!published.encrypted && self.symbols_store.is_none());
        *self.file_stamps.lock() = record.files;
        *current = published;
        Ok(())
    }
    fn pending_path(&self) -> PathBuf {
        self.config.state_dir().join("index.pending")
    }
    pub(super) fn begin_update(&self, rebuild: bool) -> Result<()> {
        self.writer()?;
        let mut g = self.generation.lock();
        let pending = self.pending_path();
        let interrupted = pending.exists();
        File::create(pending)?.sync_all()?;
        if rebuild {
            g.partial = !g.encrypted && self.symbols_store.is_none();
        } else {
            g.partial |= interrupted;
        }
        Ok(())
    }
    pub(super) fn publish_generation(&self) -> Result<()> {
        let mut g = self.generation.lock().clone();
        g.id = uuid::Uuid::new_v4().to_string();
        g.lexical_opstamp = self.index.load_metas()?.opstamp;
        g.git_state(&self.repo_root);
        let record = IndexReadyRecord {
            generation: Some(g.clone()),
            indexed_at_epoch_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis(),
            docs_indexed: self.num_docs(),
            files: self.file_stamps.lock().clone(),
        };
        let mut file = tempfile::NamedTempFile::new_in(self.config.state_dir())?;
        {
            let mut buffered = std::io::BufWriter::new(&mut file);
            serde_json::to_writer(&mut buffered, &record)?;
            buffered.flush()?;
        }
        file.as_file().sync_all()?;
        file.persist(self.index_ready_path())?;
        *self.generation.lock() = g;
        fs::remove_file(self.pending_path())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_gitless_generation_stays_partial_until_rebuilt() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        fs::write(repo.path().join("one.rs"), "pub fn alpha() {}")?;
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
        let first = index.generation();
        assert!(!first.partial);
        assert_eq!((first.revision.as_ref(), first.dirty), (None, None));
        let mut other = first.clone();
        other.worktree.push('x');
        assert!(!first.compatible(&other));
        let reader = Indexer::with_config_read_only(repo.path().to_path_buf(), config.clone())?;
        index.begin_update(true)?;
        assert!(!reader.ensure_indexed_blocking()?);
        let (hits, meta) = reader.search_with_query_meta("alpha", 1)?;
        assert_eq!(hits.len(), 1);
        assert!(meta.generation.unwrap().partial);
        drop(reader);
        assert!(
            index
                .search_with_query_meta("alpha", 2)?
                .1
                .generation
                .unwrap()
                .partial
        );
        drop(index);
        let reopened = open()?;
        assert!(reopened.generation().partial);
        assert!(reopened.ensure_indexed_blocking()?);
        assert_ne!(first.id, reopened.generation().id);
        assert!(!reopened.generation().partial);
        Ok(())
    }
}
