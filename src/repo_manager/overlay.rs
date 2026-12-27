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

#[derive(Debug, Clone)]
pub struct WorktreeOverlay {
    key: WorktreeOverlayKey,
    base: Arc<BTreeMap<String, String>>,
    changes: BTreeMap<String, OverlayEntry>,
}

impl WorktreeOverlay {
    pub fn new(
        repository: impl Into<String>,
        worktree: impl Into<String>,
        revision: impl Into<String>,
        base: Arc<BTreeMap<String, String>>,
    ) -> Self {
        Self {
            key: WorktreeOverlayKey {
                repository: repository.into(),
                worktree: worktree.into(),
                revision: revision.into(),
            },
            base,
            changes: BTreeMap::new(),
        }
    }

    pub fn for_repo(
        repo_root: &Path,
        revision: impl Into<String>,
        base: Arc<BTreeMap<String, String>>,
    ) -> Result<Self> {
        let repository = crate::repo_manager::repo_fingerprint_sha256(repo_root)?;
        let worktree = crate::repo_manager::fingerprint::legacy_repo_id_for_root(repo_root);
        Ok(Self::new(repository, worktree, revision, base))
    }

    pub fn key(&self) -> &WorktreeOverlayKey {
        &self.key
    }

    pub fn stable_id(&self) -> String {
        self.key.stable_id()
    }

    pub fn base(&self) -> &Arc<BTreeMap<String, String>> {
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
            None => Ok(self.base.get(&path).map(String::as_str)),
        }
    }

    pub fn contains(&self, relative: &Path) -> Result<bool> {
        Ok(self.read_digest(relative)?.is_some())
    }

    /// Switch to a new HEAD and immutable base. Local changes are discarded
    /// so state from one revision cannot leak into another.
    pub fn switch(&mut self, revision: impl Into<String>, base: Arc<BTreeMap<String, String>>) {
        self.key.revision = revision.into();
        self.base = base;
        self.changes.clear();
    }

    pub fn cleanup(&mut self) {
        self.changes.clear();
    }
}

fn safe_relative(path: &Path) -> Result<String> {
    let raw = path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("overlay path must be UTF-8"))?;
    if path.as_os_str().is_empty() || path.is_absolute() || raw.contains('\\') {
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

        let base = Arc::new(BTreeMap::from([
            ("one.rs".to_owned(), "base-digest".to_owned()),
            ("deleted.rs".to_owned(), "deleted-digest".to_owned()),
        ]));
        let mut left = WorktreeOverlay::for_repo(&a, "same-head", Arc::clone(&base))?;
        let mut right = WorktreeOverlay::for_repo(&b, "same-head", base)?;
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
        let base = Arc::new(BTreeMap::from([("one.rs".to_owned(), "base".to_owned())]));
        let next = Arc::new(BTreeMap::from([("two.rs".to_owned(), "next".to_owned())]));
        let mut overlay = WorktreeOverlay::new("repo", "worktree", "head-a", base);
        let old_id = overlay.stable_id();
        overlay.tombstone(Path::new("one.rs"))?;
        assert!(!overlay.contains(Path::new("one.rs"))?);
        overlay.switch("head-b", Arc::clone(&next));
        assert_ne!(old_id, overlay.stable_id());
        assert_eq!(overlay.read_digest(Path::new("one.rs"))?, None);
        assert_eq!(overlay.read_digest(Path::new("two.rs"))?, Some("next"));
        overlay.set_digest(Path::new("two.rs"), "local")?;
        overlay.cleanup();
        assert_eq!(overlay.read_digest(Path::new("two.rs"))?, Some("next"));
        Ok(())
    }

    #[test]
    fn unsafe_overlay_paths_are_rejected() -> Result<()> {
        let base = Arc::new(BTreeMap::new());
        let mut overlay = WorktreeOverlay::new("repo", "worktree", "head", base);
        assert!(overlay.set_digest(Path::new("../escape"), "x").is_err());
        assert!(overlay.set_digest(Path::new("/absolute"), "x").is_err());
        assert!(overlay.tombstone(Path::new("a/../b")).is_err());
        Ok(())
    }
}
