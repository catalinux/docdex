use super::*;
use crate::repo_manager::overlay::{OverlayBase, WorktreeOverlay};

pub(super) fn local_overlay(
    root: &Path,
    generation: &IndexGeneration,
    files: Option<&BTreeMap<String, FileStamp>>,
) -> Result<Option<WorktreeOverlay>> {
    let (Some(revision), Some(files)) = (generation.revision.as_deref(), files) else {
        return Ok(None);
    };
    if generation.encrypted || generation.partial || !root.join(".git").is_file() {
        return Ok(None);
    }
    // Linked checkouts start private. Never infer authorization from a matching HEAD.
    let digests = files
        .iter()
        .filter_map(|(path, stamp)| stamp.digest.map(|d| (path.clone(), hex::encode(d))))
        .collect();
    let base = OverlayBase::new(revision, &[root], digests)?;
    Ok(Some(WorktreeOverlay::for_repo(root, revision, base)?))
}

const FRESHNESS_TTL: std::time::Duration = std::time::Duration::from_secs(5);
const HEAD_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);
const HEAD_ARGS: [&str; 3] = ["rev-parse", "--verify", "HEAD"];

#[derive(Debug, Clone, serde::Serialize)]
pub struct SearchFreshness {
    pub head: HeadFreshness,
    pub worktree: WorktreeFreshness,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct HeadFreshness {
    pub status: HeadStatus,
    pub revision: Option<String>,
    pub observed_at_epoch_ms: Option<u128>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadStatus {
    Same,
    Different,
    Unknown,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct WorktreeFreshness {
    pub status: WorktreeStatus,
    pub generation_id: Option<String>,
    pub observed_at_epoch_ms: Option<u128>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeStatus {
    MetadataMatch,
    ChangesDetected,
    #[default]
    Unknown,
}

#[derive(Default)]
pub(super) struct FreshnessCache {
    head: tokio::sync::Mutex<Option<Observation<std::result::Result<String, &'static str>>>>,
    worktree: Mutex<Option<Observation<WorktreeFreshness>>>,
    worktree_refresh: Arc<tokio::sync::Mutex<()>>,
    #[cfg(test)]
    worktree_scans: std::sync::atomic::AtomicUsize,
}

struct Observation<T> {
    completed: Instant,
    at_epoch_ms: u128,
    value: T,
}

impl<T> Observation<T> {
    fn new(value: T) -> Self {
        Self {
            completed: Instant::now(),
            at_epoch_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            value,
        }
    }

    fn fresh(&self) -> bool {
        self.completed.elapsed() < FRESHNESS_TTL
    }
}

fn git_command(root: &Path) -> std::process::Command {
    let mut command = std::process::Command::new("git");
    command
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false"]);
    command
}

fn current_head(root: &Path) -> Option<String> {
    // Never let Git discover a parent repository after worktree removal.
    if !root.join(".git").exists() {
        return None;
    }
    let output = git_command(root).args(HEAD_ARGS).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let head = std::str::from_utf8(&output.stdout).ok()?.trim();
    (!head.is_empty()).then(|| head.to_owned())
}

async fn observe_head(root: &Path) -> std::result::Result<String, &'static str> {
    if tokio::fs::metadata(root.join(".git")).await.is_err() {
        return Err("git_directory_unavailable");
    }
    let mut command = tokio::process::Command::from(git_command(root));
    command.kill_on_drop(true).args(HEAD_ARGS);
    let output = command.output().await.map_err(|_| "head_read_failed")?;
    if !output.status.success() {
        return Err("head_read_failed");
    }
    let revision = std::str::from_utf8(&output.stdout)
        .map_err(|_| "head_read_failed")?
        .trim();
    (!revision.is_empty())
        .then(|| revision.to_owned())
        .ok_or("head_read_failed")
}

impl FreshnessCache {
    async fn cached_head(
        &self,
        probe: impl std::future::Future<Output = std::result::Result<String, &'static str>>,
    ) -> (Option<String>, Option<u128>, Option<&'static str>) {
        let mut cached = self.head.lock().await;
        let observation = match cached.as_ref() {
            Some(observation) if observation.fresh() => observation,
            _ => {
                let result = tokio::time::timeout(HEAD_TIMEOUT, probe)
                    .await
                    .unwrap_or(Err("head_timeout"));
                cached.insert(Observation::new(result))
            }
        };
        let (revision, reason) = match &observation.value {
            Ok(revision) => (Some(revision.clone()), None),
            Err(reason) => (None, Some(*reason)),
        };
        (revision, Some(observation.at_epoch_ms), reason)
    }
}

impl WorktreeFreshness {
    fn unknown(reason: &'static str) -> Self {
        Self {
            reason: Some(reason),
            ..Self::default()
        }
    }
}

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
    pub(super) fn head_changed(&self, root: &Path) -> bool {
        !self.encrypted
            && current_head(root).is_some_and(|head| self.revision.as_ref() != Some(&head))
    }

    fn git_state(&mut self, root: &Path) {
        self.revision = None;
        self.dirty = None;
        if self.encrypted || !root.join(".git").exists() {
            return;
        }
        let git = |args: &[&str]| {
            git_command(root)
                .args(args)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| o.stdout)
        };
        self.revision = git(&HEAD_ARGS)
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
    /// Explicit opt-in for callers holding an authorized immutable snapshot.
    /// Only digests are shared. Lexical documents and symbol stores stay local.
    pub fn bind_worktree_base(&self, base: Arc<OverlayBase>) -> Result<()> {
        let _gate = self.indexing_gate.acquire()?;
        let generation = self.generation();
        anyhow::ensure!(
            !generation.partial && !generation.encrypted && !self.is_read_only(),
            "a complete writable plaintext index is required"
        );
        let revision = generation
            .revision
            .as_deref()
            .context("missing indexed revision")?;
        anyhow::ensure!(
            current_head(&self.repo_root).as_deref() == Some(revision),
            "worktree HEAD is unavailable or changed; reconcile before binding a base"
        );
        let mut overlay = WorktreeOverlay::for_repo(&self.repo_root, revision, base)?;
        let files = self.file_stamps.read();
        overlay.reconcile(files.as_ref().context("missing manifest")?, |stamp| {
            stamp.digest
        })?;
        *self.overlay.write() = Some(overlay);
        Ok(())
    }

    fn refresh_overlay(
        &self,
        generation: &IndexGeneration,
        files: Option<&BTreeMap<String, FileStamp>>,
    ) -> Result<()> {
        let mut current = self.overlay.write();
        if let (Some(overlay), Some(files)) = (current.as_mut(), files) {
            if !generation.partial
                && !generation.encrypted
                && generation.revision.as_ref() == Some(&overlay.key().revision)
            {
                return overlay.reconcile(files, |stamp| stamp.digest);
            }
        }
        *current = local_overlay(&self.repo_root, generation, files)?;
        Ok(())
    }

    pub(crate) async fn search_freshness(
        &self,
        generation: &IndexGeneration,
        check_worktree: bool,
    ) -> SearchFreshness {
        let (revision, observed_at_epoch_ms, reason) = if generation.encrypted {
            (None, None, Some("encrypted_snapshot"))
        } else {
            self.freshness
                .cached_head(observe_head(&self.repo_root))
                .await
        };
        let status = match (&generation.revision, &revision) {
            (Some(published), Some(observed)) if published == observed => HeadStatus::Same,
            (Some(_), Some(_)) => HeadStatus::Different,
            _ => HeadStatus::Unknown,
        };
        let reason = reason.or_else(|| {
            generation
                .revision
                .is_none()
                .then_some("published_revision_unavailable")
        });
        let worktree = if generation.encrypted {
            WorktreeFreshness::unknown("encrypted_snapshot")
        } else if generation.partial {
            WorktreeFreshness::unknown("partial_generation")
        } else if check_worktree {
            let refresh = self.freshness.worktree_refresh.clone().lock_owned().await;
            let cached = cached_worktree(&self.freshness.worktree.lock(), generation);
            if let Some(value) = cached {
                value
            } else {
                let indexer = self.clone();
                let generation = generation.clone();
                tokio::task::spawn_blocking(move || {
                    // Keep the scan single-flight even if its request is cancelled.
                    let _refresh = refresh;
                    indexer.check_worktree(&generation)
                })
                .await
                .unwrap_or_else(|_| WorktreeFreshness::unknown("check_failed"))
            }
        } else {
            cached_worktree(&self.freshness.worktree.lock(), generation)
                .unwrap_or_else(|| WorktreeFreshness::unknown("no_recent_observation"))
        };
        SearchFreshness {
            head: HeadFreshness {
                status,
                revision,
                observed_at_epoch_ms,
                reason,
            },
            worktree,
        }
    }

    fn check_worktree(&self, generation: &IndexGeneration) -> WorktreeFreshness {
        if self.generation() != *generation {
            return WorktreeFreshness::unknown("generation_changed");
        }
        #[cfg(test)]
        self.freshness
            .worktree_scans
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let status = match self.needs_reconciliation() {
            Ok(true) => WorktreeStatus::ChangesDetected,
            Ok(false) => WorktreeStatus::MetadataMatch,
            Err(_) => WorktreeStatus::Unknown,
        };
        if self.generation() != *generation {
            return WorktreeFreshness::unknown("generation_changed");
        }
        let mut observation = Observation::new(WorktreeFreshness {
            status,
            generation_id: Some(generation.id.clone()),
            observed_at_epoch_ms: None,
            reason: (status == WorktreeStatus::Unknown).then_some("check_failed"),
        });
        observation.value.observed_at_epoch_ms = Some(observation.at_epoch_ms);
        let result = observation.value.clone();
        *self.freshness.worktree.lock() = Some(observation);
        result
    }

    pub(crate) fn capsule_head_matches(&self, generation: &IndexGeneration) -> bool {
        current_head(&self.repo_root) == generation.revision
    }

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
        self.refresh_overlay(&published, record.files.as_ref())?;
        *self.file_stamps.write() = record.files;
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
    // Keep an unbound store in the index so no Arc cycle retains the writer.
    pub(crate) fn memory_store(self: &Arc<Self>) -> crate::memory::MemoryStore {
        self.memory_sources
            .get_or_init(|| crate::memory::MemoryStore::new(self.state_dir()))
            .clone()
            .with_index(self)
    }

    pub(super) fn publish_generation(&self, changed: Option<&[String]>) -> Result<()> {
        let mut g = self.generation.lock().clone();
        let previous = std::mem::replace(&mut g.id, uuid::Uuid::new_v4().to_string());
        g.lexical_opstamp = self.index.load_metas()?.opstamp;
        g.git_state(&self.repo_root);
        if let Some(store) = &self.symbols_store {
            store.publish_lineages(&previous, &g.id, g.partial)?;
        }
        let record = IndexReadyRecord {
            generation: Some(g.clone()),
            indexed_at_epoch_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis(),
            docs_indexed: self.num_docs(),
            files: self.file_stamps.read().clone(),
        };
        self.refresh_overlay(&g, record.files.as_ref())?;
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
        crate::impact::ImpactGraphStore::new(self.state_dir()).generation_published();
        if let Some(store) = self.memory_sources.get() {
            if let Err(err) = store.refresh_sources(self, changed) {
                warn!(target:"docdexd",error=?err,"memory source refresh deferred to recall");
            }
        }
        Ok(())
    }
}

fn cached_worktree(
    cached: &Option<Observation<WorktreeFreshness>>,
    generation: &IndexGeneration,
) -> Option<WorktreeFreshness> {
    let observation = cached.as_ref()?;
    (observation.fresh()
        && observation.value.generation_id.as_deref() == Some(generation.id.as_str()))
    .then(|| observation.value.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn worktree_search_isolates_edits_deletes_switches_and_cleanup() -> Result<()> {
        let parent = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let repo = parent.path().join("repo");
        let linked = parent.path().join("linked");
        fs::create_dir(&repo)?;
        let git = |root: &Path, args: &[&str]| -> Result<()> {
            let output = git_command(root)
                .args([
                    "-c",
                    "user.name=Docdex",
                    "-c",
                    "user.email=test@example.com",
                ])
                .args(args)
                .output()?;
            anyhow::ensure!(
                output.status.success(),
                "git: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            Ok(())
        };
        git(&repo, &["init", "-q"])?;
        // Include both registry exclusions so mounting leaves tracked files clean.
        fs::write(repo.join(".gitignore"), "/.docdex/\n/.docdex-state/\n")?;
        fs::write(repo.join("one.rs"), "fn commonneedle() {}\n")?;
        git(&repo, &["add", "one.rs", ".gitignore"])?;
        git(&repo, &["commit", "-qm", "base"])?;
        git(
            &repo,
            &["worktree", "add", "--detach", linked.to_str().unwrap()],
        )?;
        let open = |root: &Path| -> Result<Indexer> {
            let config = IndexConfig::with_overrides(
                root,
                Some(state.path().to_owned()),
                vec![],
                vec![],
                true,
            )?;
            let index = Indexer::with_config(root.to_owned(), config)?;
            index.reindex_all_blocking()?;
            Ok(index)
        };
        let a = open(&repo)?;
        let b = open(&linked)?;
        let head = a.generation().revision.unwrap();
        let base = OverlayBase::new(
            &head,
            &[&repo, &linked],
            BTreeMap::from([(
                "one.rs".into(),
                hex::encode(a.indexed_stamp("one.rs").unwrap().digest.unwrap()),
            )]),
        )?;
        a.bind_worktree_base(base.clone())?;
        b.bind_worktree_base(base.clone())?;
        assert!(b
            .bind_worktree_base(OverlayBase::new(&head, &[&repo], BTreeMap::new())?)
            .is_err());
        let check = |index: &Indexer, needle: &str, found: bool| -> Result<()> {
            let hits = index.search(needle, 5)?;
            assert_eq!(hits.iter().any(|h| h.path == "one.rs"), found, "{needle}");
            Ok(())
        };
        check(&b, "commonneedle", true)?;
        fs::write(repo.join("one.rs"), "fn leftneedle() {}\n")?;
        fs::remove_file(linked.join("one.rs"))?;
        a.reconcile_all_blocking()?;
        b.reconcile_all_blocking()?;
        check(&a, "leftneedle", true)?;
        check(&b, "leftneedle", false)?;
        check(&b, "commonneedle", false)?;
        assert!(!b
            .overlay
            .read()
            .as_ref()
            .unwrap()
            .contains(Path::new("one.rs"))?);
        fs::write(linked.join("one.rs"), "fn rightneedle() {}\n")?;
        b.reconcile_all_blocking()?;
        check(&a, "rightneedle", false)?;
        check(&b, "rightneedle", true)?;
        let reader = Indexer::with_config_read_only(linked.clone(), b.config().clone())?;
        git(&linked, &["commit", "--allow-empty", "-qm", "another HEAD"])?;
        assert!(b.needs_reconciliation()?);
        // The last published revision still matches the base, but HEAD no longer does.
        assert!(b.bind_worktree_base(base.clone()).is_err());
        b.reconcile_all_blocking()?;
        assert_ne!(b.generation().revision.as_deref(), Some(head.as_str()));
        assert_eq!(reader.generation(), b.generation());
        drop(reader);
        assert!(b.bind_worktree_base(base.clone()).is_err());
        check(&b, "rightneedle", true)?;
        git(&linked, &["restore", "one.rs"])?;
        b.reconcile_all_blocking()?;
        check(&b, "commonneedle", true)?;
        check(&b, "rightneedle", false)?;
        fs::write(linked.join("one.rs"), "fn branchneedle() {}\n")?;
        git(&linked, &["commit", "-qam", "different content"])?;
        b.reconcile_all_blocking()?;
        check(&b, "branchneedle", true)?;
        git(&linked, &["switch", "--detach", &head])?;
        b.reconcile_all_blocking()?;
        b.bind_worktree_base(base.clone())?;
        check(&b, "commonneedle", true)?;
        check(&b, "branchneedle", false)?;
        // Leave an indexed change behind and reuse the exact same checkout path.
        fs::write(linked.join("one.rs"), "fn transientneedle() {}\n")?;
        b.reconcile_all_blocking()?;
        check(&b, "transientneedle", true)?;
        git(&linked, &["restore", "one.rs"])?;
        drop(b);
        git(&repo, &["worktree", "remove", linked.to_str().unwrap()])?;
        git(
            &repo,
            &[
                "worktree",
                "add",
                "--detach",
                linked.to_str().unwrap(),
                &head,
            ],
        )?;
        let config = IndexConfig::with_overrides(
            &linked,
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let remounted = Indexer::with_config(linked.clone(), config)?;
        check(&remounted, "transientneedle", false)?;
        remounted.reconcile_all_blocking()?;
        check(&remounted, "commonneedle", true)?;
        check(&remounted, "transientneedle", false)?;
        check(&remounted, "leftneedle", false)?;
        drop(remounted);
        git(&repo, &["worktree", "remove", linked.to_str().unwrap()])?;
        check(&a, "leftneedle", true)?;
        Ok(())
    }

    #[tokio::test]
    async fn search_freshness_observes_head_after_publication() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let git = |args: &[&str]| -> Result<String> {
            let output = git_command(repo.path())
                .args([
                    "-c",
                    "user.name=Docdex",
                    "-c",
                    "user.email=test@example.com",
                ])
                .args(args)
                .output()?;
            anyhow::ensure!(
                output.status.success(),
                "git: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            Ok(String::from_utf8(output.stdout)?.trim().to_owned())
        };
        git(&["init", "-q"])?;
        fs::write(repo.path().join("one.rs"), "pub fn old_body() {}\n")?;
        git(&["add", "one.rs"])?;
        git(&["commit", "-qm", "First"])?;
        let first = git(&["rev-parse", "HEAD"])?;
        fs::write(repo.path().join("one.rs"), "pub fn current_body() {}\n")?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_path_buf()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(repo.path().to_path_buf(), config)?;
        index.reindex_all_blocking()?;
        git(&["add", "one.rs"])?;
        git(&["commit", "-qm", "Second"])?;
        let second = git(&["rev-parse", "HEAD"])?;

        let (hits, mut query) = index.search_with_query_meta("current_body", 2)?;
        assert_eq!(hits[0].content_verification, ContentVerification::Verified);
        assert_eq!(index.evidence_hashes.load(Ordering::Relaxed), 1);
        assert_eq!(
            query.generation.as_ref().unwrap().revision.as_deref(),
            Some(first.as_str())
        );
        query.observe_freshness(&index, false).await;
        assert_eq!(index.evidence_hashes.load(Ordering::Relaxed), 1);
        let freshness = query.freshness.unwrap();
        assert_eq!(freshness.head.status, HeadStatus::Different);
        assert_eq!(freshness.head.revision.as_deref(), Some(second.as_str()));
        assert_eq!(freshness.worktree.reason, Some("no_recent_observation"));
        assert_eq!(index.freshness.worktree_scans.load(Ordering::Relaxed), 0);

        let generation = index.generation();
        let checks =
            futures::future::join_all((0..24).map(|_| index.search_freshness(&generation, true)))
                .await;
        assert!(checks
            .iter()
            .all(|result| result.worktree.status == WorktreeStatus::MetadataMatch));
        assert_eq!(index.freshness.worktree_scans.load(Ordering::Relaxed), 1);
        assert_eq!(
            index
                .search_freshness(&generation, false)
                .await
                .worktree
                .status,
            WorktreeStatus::MetadataMatch
        );
        fs::write(repo.path().join("new.rs"), "pub fn new_file() {}")?;
        index.freshness.worktree.lock().as_mut().unwrap().completed -= FRESHNESS_TTL;
        assert_eq!(
            index
                .search_freshness(&generation, true)
                .await
                .worktree
                .status,
            WorktreeStatus::ChangesDetected
        );
        Ok(())
    }

    #[tokio::test]
    async fn head_timeout_is_shared_within_one_repo_and_independent_across_repos() {
        let slow = FreshnessCache::default();
        let fast_repos: Vec<_> = (0..16).map(|_| FreshnessCache::default()).collect();
        let probes = AtomicUsize::new(0);
        let slow_requests = futures::future::join_all((0..32).map(|_| {
            slow.cached_head(async {
                probes.fetch_add(1, Ordering::Relaxed);
                std::future::pending().await
            })
        }));
        let fast_requests = async {
            // The slow probe already holds its own repo lock.
            assert_eq!(probes.load(Ordering::Relaxed), 1);
            tokio::time::timeout(
                std::time::Duration::from_millis(100),
                futures::future::join_all(fast_repos.iter().enumerate().map(|(index, repo)| {
                    repo.cached_head(async move { Ok(format!("head-{index}")) })
                })),
            )
            .await
            .unwrap()
        };
        let (slow_results, fast_results) = tokio::join!(biased; slow_requests, fast_requests);
        for (index, (head, _, reason)) in fast_results.into_iter().enumerate() {
            assert_eq!(head, Some(format!("head-{index}")));
            assert_eq!(reason, None);
        }
        assert_eq!(probes.load(Ordering::Relaxed), 1);
        assert!(slow_results.iter().all(|result| result == &slow_results[0]));
        assert_eq!(slow_results[0].2, Some("head_timeout"));
    }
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
        assert_eq!(
            hits[0].content_verification,
            ContentVerification::unverified(VerificationReason::PartialGeneration)
        );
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
