//! In-memory mutable state for one repository worktree.
//!
//! The immutable index remains in the normal repository store. This layer
//! keeps only metadata/digests and tombstones, so opening a repository never
//! creates a second copy of source blobs on disk.

use anyhow::{bail, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Component, Path};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayEntry {
    Digest(String),
    Tombstone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeOverlayKey {
    pub repository: String,
    pub worktree: String,
    pub revision: String,
}

impl WorktreeOverlayKey {
    pub fn stable_id(&self) -> String {
        let mut hasher = Sha256::new();
        for value in [&self.repository, &self.worktree, &self.revision] {
            hasher.update((value.len() as u64).to_le_bytes());
            hasher.update(value.as_bytes());
        }
        hex::encode(hasher.finalize())
    }
}

/// Immutable digests for a revision and an explicit set of authorized roots.
/// The caller supplies the authorized roots. A shared HEAD alone grants no access.
#[derive(Debug)]
pub struct OverlayBase {
    revision: String,
    roots: std::collections::BTreeSet<(String, String)>,
    digests: BTreeMap<String, String>,
}

fn identity(root: &Path) -> Result<(String, String)> {
    let root = root.canonicalize()?;
    if !root.is_dir() || root.to_str().is_none() {
        bail!("invalid overlay root");
    }
    Ok((
        crate::repo_manager::repo_fingerprint_sha256(&root)?,
        // A backslash can be a literal filename character on Unix. Preserve
        // the canonical spelling even if repository normalization folds it.
        hex::encode(Sha256::digest(root.as_os_str().as_encoded_bytes())),
    ))
}

impl OverlayBase {
    pub fn new(
        revision: &str,
        authorized_roots: &[&Path],
        digests: BTreeMap<String, String>,
    ) -> Result<Arc<Self>> {
        if revision.trim().is_empty() || authorized_roots.is_empty() {
            bail!("missing revision or authorized worktree");
        }
        for path in digests.keys() {
            safe_relative(Path::new(path))?;
        }
        Ok(Arc::new(Self {
            revision: revision.to_owned(),
            roots: authorized_roots
                .iter()
                .map(|root| identity(root))
                .collect::<Result<_>>()?,
            digests,
        }))
    }

    fn check(&self, revision: &str, repository: &str, worktree: &str) -> Result<()> {
        if revision != self.revision
            || !self
                .roots
                .contains(&(repository.to_owned(), worktree.to_owned()))
        {
            bail!("overlay base does not cover this worktree and revision");
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct WorktreeOverlay {
    key: WorktreeOverlayKey,
    base: Arc<OverlayBase>,
    changes: BTreeMap<String, OverlayEntry>,
}

impl WorktreeOverlay {
    /// Reconstruct local changes from a complete, root-scoped manifest.
    /// A shared base never supplies evidence for files absent from this root.
    pub(crate) fn reconcile<T>(
        &mut self,
        files: &BTreeMap<String, T>,
        digest: impl Fn(&T) -> Option<[u8; 32]>,
    ) -> Result<()> {
        let mut changes = BTreeMap::new();
        for (path, stamp) in files {
            safe_relative(Path::new(path))?;
            if let Some(value) = digest(stamp) {
                let value = hex::encode(value);
                if self.base.digests.get(path) != Some(&value) {
                    changes.insert(path.clone(), OverlayEntry::Digest(value));
                }
            }
        }
        for path in self.base.digests.keys() {
            if files.get(path).and_then(&digest).is_none() {
                changes.insert(path.clone(), OverlayEntry::Tombstone);
            }
        }
        self.changes = changes;
        Ok(())
    }

    pub fn for_repo(repo_root: &Path, revision: &str, base: Arc<OverlayBase>) -> Result<Self> {
        let (repository, worktree) = identity(repo_root)?;
        base.check(revision, &repository, &worktree)?;
        Ok(Self {
            key: WorktreeOverlayKey {
                repository,
                worktree,
                revision: revision.to_owned(),
            },
            base,
            changes: BTreeMap::new(),
        })
    }

    pub fn key(&self) -> &WorktreeOverlayKey {
        &self.key
    }

    pub fn stable_id(&self) -> String {
        self.key.stable_id()
    }

    pub fn base(&self) -> &Arc<OverlayBase> {
        &self.base
    }

    pub fn changed_paths(&self) -> impl Iterator<Item = &str> {
        self.changes.keys().map(String::as_str)
    }

    pub fn set_digest(&mut self, relative: &Path, digest: impl Into<String>) -> Result<()> {
        let path = safe_relative(relative)?;
        self.changes
            .insert(path, OverlayEntry::Digest(digest.into()));
        Ok(())
    }

    pub fn tombstone(&mut self, relative: &Path) -> Result<()> {
        let path = safe_relative(relative)?;
        self.changes.insert(path, OverlayEntry::Tombstone);
        Ok(())
    }

    /// Read the merged metadata view. A tombstone deliberately wins over the
    /// immutable base and returns `None`, just like an absent base path.
    pub fn read_digest(&self, relative: &Path) -> Result<Option<&str>> {
        let path = safe_relative(relative)?;
        match self.changes.get(&path) {
            Some(OverlayEntry::Digest(digest)) => Ok(Some(digest.as_str())),
            Some(OverlayEntry::Tombstone) => Ok(None),
            None => Ok(self.base.digests.get(&path).map(String::as_str)),
        }
    }

    pub fn contains(&self, relative: &Path) -> Result<bool> {
        Ok(self.read_digest(relative)?.is_some())
    }

    /// Switch to a new HEAD and immutable base. Local changes are discarded
    /// so state from one revision cannot leak into another.
    pub fn switch(&mut self, revision: &str, base: Arc<OverlayBase>) -> Result<()> {
        base.check(revision, &self.key.repository, &self.key.worktree)?;
        self.key.revision = revision.to_owned();
        self.base = base;
        self.changes.clear();
        Ok(())
    }

    pub fn cleanup(&mut self) {
        self.changes.clear();
    }
}

fn safe_relative(path: &Path) -> Result<String> {
    let raw = path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("overlay path must be UTF-8"))?;
    if path.as_os_str().is_empty() || path.is_absolute() || raw.contains(['\\', '\0']) {
        bail!("overlay path must be relative")
    }
    if raw
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        bail!("overlay path contains an unsafe component")
    }
    for component in path.components() {
        if !matches!(component, Component::Normal(value) if !value.is_empty()) {
            bail!("overlay path contains an unsafe component")
        }
    }
    Ok(raw.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;
    use tempfile::TempDir;

    fn git(root: &Path, args: &[&str]) -> anyhow::Result<()> {
        let output = Command::new("git").args(args).current_dir(root).output()?;
        if !output.status.success() {
            bail!(
                "git {:?}: {}",
                args,
                String::from_utf8_lossy(&output.stderr)
            );
        }
        Ok(())
    }

    #[test]
    fn same_head_worktrees_have_isolated_edits_and_tombstones() -> Result<()> {
        let temp = TempDir::new()?;
        git(temp.path(), &["init"])?;
        git(
            temp.path(),
            &["config", "user.email", "test@example.invalid"],
        )?;
        git(temp.path(), &["config", "user.name", "Docdex Test"])?;
        fs::write(temp.path().join("one.rs"), "base")?;
        git(temp.path(), &["add", "one.rs"])?;
        git(temp.path(), &["commit", "-m", "base"])?;
        let a = temp.path().join("worktree-a");
        let b = temp.path().join("worktree-b");
        git(
            temp.path(),
            &["worktree", "add", "--detach", a.to_str().unwrap()],
        )?;
        git(
            temp.path(),
            &["worktree", "add", "--detach", b.to_str().unwrap()],
        )?;

        let head = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(temp.path())
            .output()?;
        assert!(head.status.success());
        let hash = String::from_utf8(head.stdout)?;
        let revision = hash.trim();
        let base = OverlayBase::new(
            revision,
            &[&a, &b],
            BTreeMap::from([
                ("one.rs".to_owned(), "base-digest".to_owned()),
                ("deleted.rs".to_owned(), "deleted-digest".to_owned()),
            ]),
        )?;
        assert!(WorktreeOverlay::for_repo(temp.path(), revision, Arc::clone(&base)).is_err());
        assert!(WorktreeOverlay::for_repo(&a, "wrong-revision", Arc::clone(&base)).is_err());
        let mut left = WorktreeOverlay::for_repo(&a, revision, Arc::clone(&base))?;
        let mut right = WorktreeOverlay::for_repo(&b, revision, base)?;
        assert!(Arc::ptr_eq(left.base(), right.base()));
        assert_ne!(left.key().worktree, right.key().worktree);
        left.set_digest(Path::new("one.rs"), "left-digest")?;
        right.tombstone(Path::new("one.rs"))?;
        assert_eq!(left.read_digest(Path::new("one.rs"))?, Some("left-digest"));
        assert_eq!(right.read_digest(Path::new("one.rs"))?, None);
        assert_eq!(
            left.read_digest(Path::new("deleted.rs"))?,
            Some("deleted-digest")
        );
        assert_eq!(left.stable_id(), left.key().stable_id());
        Ok(())
    }

    #[test]
    fn switch_and_cleanup_drop_local_state_without_touching_base() -> Result<()> {
        let worktree = TempDir::new()?;
        let root = worktree.path();
        let base = OverlayBase::new(
            "head-a",
            &[root],
            BTreeMap::from([("one.rs".to_owned(), "base".to_owned())]),
        )?;
        let next = OverlayBase::new(
            "head-b",
            &[root],
            BTreeMap::from([("two.rs".to_owned(), "next".to_owned())]),
        )?;
        let mut overlay = WorktreeOverlay::for_repo(root, "head-a", base)?;
        let old_id = overlay.stable_id();
        overlay.tombstone(Path::new("one.rs"))?;
        assert!(!overlay.contains(Path::new("one.rs"))?);
        let other = TempDir::new()?;
        let foreign = OverlayBase::new("head-b", &[other.path()], BTreeMap::new())?;
        assert!(overlay.switch("head-b", foreign).is_err());
        assert_eq!(overlay.stable_id(), old_id);
        assert!(!overlay.contains(Path::new("one.rs"))?);
        overlay.switch("head-b", next)?;
        assert_ne!(old_id, overlay.stable_id());
        assert_eq!(overlay.read_digest(Path::new("one.rs"))?, None);
        assert_eq!(overlay.read_digest(Path::new("two.rs"))?, Some("next"));
        overlay.set_digest(Path::new("two.rs"), "local")?;
        overlay.cleanup();
        assert_eq!(overlay.read_digest(Path::new("two.rs"))?, Some("next"));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn literal_backslash_does_not_grant_access_to_a_different_root() -> Result<()> {
        let parent = TempDir::new()?;
        let allowed = parent.path().join("a/b");
        let unrelated = parent.path().join(r"a\b");
        fs::create_dir_all(&allowed)?;
        fs::create_dir(&unrelated)?;
        let base = OverlayBase::new("head", &[&allowed], BTreeMap::new())?;
        assert!(WorktreeOverlay::for_repo(&unrelated, "head", base).is_err());
        Ok(())
    }

    #[test]
    fn unsafe_overlay_paths_are_rejected() -> Result<()> {
        let worktree = TempDir::new()?;
        let base = OverlayBase::new("head", &[worktree.path()], BTreeMap::new())?;
        let mut overlay = WorktreeOverlay::for_repo(worktree.path(), "head", base)?;
        for alias in ["", "./a", "a/./b", "a//b", "a/", r"..\x"] {
            assert!(overlay.tombstone(Path::new(alias)).is_err());
        }
        assert!(overlay.set_digest(Path::new("../escape"), "x").is_err());
        assert!(overlay.set_digest(Path::new("/absolute"), "x").is_err());
        assert!(overlay.tombstone(Path::new("a/../b")).is_err());
        Ok(())
    }
}
