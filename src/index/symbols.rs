use crate::symbols::{self as doc_symbols, SymbolOutcome, SymbolOutcomeStatus, SymbolsStore};
use std::path::Path;
use tracing::warn;

use super::{DocumentIngest, Indexer};

#[cfg(test)]
mod lineage_tests {
    use super::*;
    use crate::index::IndexConfig;
    use anyhow::Result;
    use std::fs;

    fn open(root: &Path, state: &Path) -> Result<Indexer> {
        let config =
            IndexConfig::with_overrides(root, Some(state.to_owned()), vec![], vec![], true)?;
        Indexer::with_config(root.to_owned(), config)
    }

    fn function(index: &Indexer, path: &str) -> Result<String> {
        Ok(index
            .read_symbols(path)?
            .unwrap()
            .symbols
            .into_iter()
            .find(|s| s.kind == "function")
            .unwrap()
            .symbol_id)
    }

    #[test]
    fn aliases_follow_rust_and_vue_across_rebuild_reopen_and_move() -> Result<()> {
        for (ext, before, after) in [
            (
                "rs",
                "fn read(x: i32) -> i32 { x + 1 }",
                "fn load(x: i32) -> i32 { x + 1 }",
            ),
            (
                "rs",
                "mod inner { impl Owner { fn read(&self) -> u32 { 1 } } }",
                "mod inner { impl Owner { fn load(&self) -> u32 { 1 } } }",
            ),
            (
                "vue",
                "<script setup lang=\"ts\">function read(x: number) { return x + 1 }</script>",
                "<script setup lang=\"ts\">function load(x: number) { return x + 1 }</script>",
            ),
        ] {
            let repo = tempfile::tempdir()?;
            let state = tempfile::tempdir()?;
            let root = repo.path().canonicalize()?;
            let old = format!("old.{ext}");
            let new = format!("new.{ext}");
            fs::write(root.join(&old), before)?;
            let index = open(&root, state.path())?;
            index.reindex_all_blocking()?;
            let first = function(&index, &old)?;
            let initial = index.current_symbol_lineage(&first)?.unwrap();
            fs::remove_file(root.join(&old))?;
            fs::write(root.join(&new), after)?;
            index.apply_watcher_batch(vec![root.join(&new), root.join(&old)])?;
            let second = function(&index, &new)?;
            assert_ne!(first, second);
            assert_eq!(
                index
                    .resolve_symbol_alias(&first, &initial)?
                    .unwrap()
                    .after_symbol_id,
                second
            );
            assert!(index.current_symbol_lineage(&first)?.is_none());
            fs::write(root.join(&new), format!("\n\n{after}"))?;
            assert!(index.resolve_symbol_alias(&first, &initial)?.is_none());
            index.reindex_all_blocking()?;
            drop(index);
            let index = open(&root, state.path())?;
            let third = function(&index, &new)?;
            assert_ne!(second, third);
            for alias in [&first, &second] {
                let resolved = index.resolve_symbol_alias(alias, &initial)?.unwrap();
                assert_eq!(resolved.lineage_id, initial);
                assert_eq!(resolved.after_symbol_id, third);
            }
        }
        Ok(())
    }

    #[test]
    fn matching_bodies_cannot_transfer_history_between_containers() -> Result<()> {
        for (path, before, after) in [
            (
                "a.rs",
                "impl Left { fn read(&self) -> u32 { 1 } }",
                "impl Right { fn load(&self) -> u32 { 1 } }",
            ),
            (
                "a.rs",
                "mod left { fn read() -> u32 { 1 } }",
                "mod right { fn load() -> u32 { 1 } }",
            ),
            (
                "a.vue",
                "<script>function read() { return 1 }</script>",
                "<script setup>function load() { return 1 }</script>",
            ),
            (
                "a.vue",
                "<script>function read() { return 1 }</script>",
                "<script lang=\"ts\">function load() { return 1 }</script>",
            ),
        ] {
            let repo = tempfile::tempdir()?;
            let state = tempfile::tempdir()?;
            let root = repo.path().canonicalize()?;
            let file = root.join(path);
            fs::write(&file, before)?;
            let index = open(&root, state.path())?;
            index.reindex_all_blocking()?;
            let first = function(&index, path)?;
            let initial = index.current_symbol_lineage(&first)?.unwrap();
            fs::write(&file, after)?;
            index.ingest_file_blocking(file)?;
            assert!(
                index.resolve_symbol_alias(&first, &initial)?.is_none(),
                "{after}"
            );
            let current = function(&index, path)?;
            assert_ne!(index.current_symbol_lineage(&current)?.unwrap(), initial);
        }
        Ok(())
    }

    #[test]
    fn pending_publication_hides_aliases_and_rebuild_checks_fresh_evidence() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let root = repo.path().canonicalize()?;
        let file = root.join("read.rs");
        fs::write(&file, "fn read(x: u32) -> u32 { x + 1 }")?;
        let index = open(&root, state.path())?;
        index.reindex_all_blocking()?;
        let old = function(&index, "read.rs")?;
        let lineage = index.current_symbol_lineage(&old)?.unwrap();
        index.begin_update(false)?;
        assert!(index.resolve_symbol_alias(&old, &lineage)?.is_none());
        drop(index);
        let reopened = open(&root, state.path())?;
        assert!(reopened.resolve_symbol_alias(&old, &lineage)?.is_none());
        fs::write(&file, "fn load(x: u32) -> u32 { x - 1 }")?;
        reopened.reindex_all_blocking()?;
        assert!(reopened.resolve_symbol_alias(&old, &lineage)?.is_none());
        let new = function(&reopened, "read.rs")?;
        assert!(reopened.current_symbol_lineage(&new)?.is_some());
        Ok(())
    }

    #[test]
    fn same_length_body_edit_does_not_redirect_historical_identity() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let root = repo.path().canonicalize()?;
        let file = root.join("a.rs");
        fs::write(&file, "fn read() -> u32 { 1 }")?;
        let index = open(&root, state.path())?;
        index.reindex_all_blocking()?;
        let physical = function(&index, "a.rs")?;
        let old = index.current_symbol_lineage(&physical)?.unwrap();
        fs::write(&file, "fn read() -> u32 { 2 }")?;
        index.ingest_file_blocking(file.clone())?;
        assert_eq!(physical, function(&index, "a.rs")?);
        let new = index.current_symbol_lineage(&physical)?.unwrap();
        assert_ne!(old, new);
        assert!(index.resolve_symbol_alias(&physical, &old)?.is_none());
        fs::write(&file, "fn load() -> u32 { 2 }")?;
        index.ingest_file_blocking(file)?;
        assert!(index.resolve_symbol_alias(&physical, &old)?.is_none());
        assert_eq!(
            index
                .resolve_symbol_alias(&physical, &new)?
                .unwrap()
                .after_symbol_id,
            function(&index, "a.rs")?
        );
        Ok(())
    }

    #[test]
    fn aliases_stop_at_ambiguity_body_change_and_deletion() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let root = repo.path().canonicalize()?;
        let index = open(&root, state.path())?;
        let path = root.join("a.rs");
        let other = root.join("b.rs");
        fs::write(&path, "fn read() -> u32 { 1 }")?;
        index.reindex_all_blocking()?;
        let first = function(&index, "a.rs")?;
        let initial = index.current_symbol_lineage(&first)?.unwrap();
        fs::write(&other, "fn clone() -> u32 { 1 }")?;
        index.ingest_file_blocking(other.clone())?;
        assert!(index.resolve_symbol_alias(&first, &initial)?.is_none());
        fs::remove_file(&path)?;
        index.delete_file_blocking(path)?;
        assert!(index.resolve_symbol_alias(&first, &initial)?.is_none());
        let second = function(&index, "b.rs")?;
        let next = index.current_symbol_lineage(&second)?.unwrap();
        fs::write(&other, "fn update() -> u32 { 2 }")?;
        index.ingest_file_blocking(other.clone())?;
        assert!(index.resolve_symbol_alias(&second, &next)?.is_none());
        let last = function(&index, "b.rs")?;
        let final_id = index.current_symbol_lineage(&last)?.unwrap();
        fs::remove_file(&other)?;
        index.delete_file_blocking(other)?;
        assert!(index.resolve_symbol_alias(&last, &final_id)?.is_none());
        Ok(())
    }
}

pub(super) fn open_symbols_store(
    repo_root: &Path,
    state_dir: &Path,
    warn_on_error: bool,
) -> Option<SymbolsStore> {
    match SymbolsStore::new(repo_root, state_dir) {
        Ok(store) => Some(store),
        Err(err) => {
            if warn_on_error {
                warn!(target: "docdexd", error = ?err, "symbols store init failed; symbol + impact extraction disabled for this run");
            }
            None
        }
    }
}

impl Indexer {
    /// Capture the lineage of a current declaration before tracking moves.
    pub fn current_symbol_lineage(&self, physical: &str) -> anyhow::Result<Option<String>> {
        Ok(self
            .verified_symbol_alias(physical)?
            .filter(|m| m.after_symbol_id == physical)
            .map(|m| m.lineage_id))
    }

    /// A physical ID can be reused by an edit at the same name and range.
    /// Require the lineage observed when the caller captured that ID.
    pub fn resolve_symbol_alias(
        &self,
        physical: &str,
        lineage: &str,
    ) -> anyhow::Result<Option<doc_symbols::SymbolLineageMatch>> {
        Ok(self
            .verified_symbol_alias(physical)?
            .filter(|m| m.lineage_id == lineage))
    }

    fn verified_symbol_alias(
        &self,
        physical: &str,
    ) -> anyhow::Result<Option<doc_symbols::SymbolLineageMatch>> {
        Ok(self.verified_symbol_location(physical)?.map(|(_, m)| m))
    }

    pub(crate) fn verified_symbol_location(
        &self,
        physical: &str,
    ) -> anyhow::Result<Option<(String, doc_symbols::SymbolLineageMatch)>> {
        self.ensure_code_intelligence_allowed()?;
        let Some(store) = &self.symbols_store else {
            return Ok(None);
        };
        let generation = self.generation();
        if generation.partial || store.requires_reindex()? {
            return Ok(None);
        }
        let Some((path, matched)) = store.resolve_alias(&generation.id, physical)? else {
            return Ok(None);
        };
        self.read_structural_evidence(&path, || {
            Ok((self.generation() == generation).then_some((path.clone(), matched)))
        })
    }

    pub(crate) fn scss_class_selectors(
        &self,
        name: &str,
        limit: usize,
    ) -> anyhow::Result<Vec<(String, doc_symbols::SymbolItem)>> {
        self.ensure_code_intelligence_allowed()?;
        let Some(store) = self.symbols_store.as_ref() else {
            return Ok(Vec::new());
        };
        store.scss_class_selectors(name, limit)
    }

    pub(super) fn reset_symbols_store(&self) {
        let Some(store) = self.symbols_store.as_ref() else {
            return;
        };
        if let Err(err) = store.reset() {
            self.generation.lock().partial = true;
            warn!(target: "docdexd", error = ?err, "failed to reset symbols store; continuing without clearing old symbols");
        }
    }

    pub(super) fn delete_symbols_record(&self, rel_path: &str) {
        let Some(store) = self.symbols_store.as_ref() else {
            return;
        };
        if let Err(err) = store.delete_symbols(rel_path) {
            self.generation.lock().partial = true;
            warn!(target: "docdexd", error = ?err, rel_path = %rel_path, "failed to delete symbols record");
        }
    }

    pub(super) fn maybe_update_symbols(&self, ingest: &DocumentIngest) {
        let Some(store) = self.symbols_store.as_ref() else {
            return;
        };

        let language = doc_symbols::language_for_path(&ingest.rel_path);
        if ingest.lfs_pointer || language.is_none() {
            let reason = if ingest.lfs_pointer {
                "lfs_pointer"
            } else {
                "unsupported_language"
            };
            let payload = doc_symbols::build_symbols_payload(
                store.repo_id(),
                &ingest.rel_path,
                Vec::new(),
                SymbolOutcome {
                    status: SymbolOutcomeStatus::Skipped,
                    reason: Some(reason.to_string()),
                    error_summary: None,
                },
            );
            if let Err(err) = store.upsert_symbols(&ingest.rel_path, &payload) {
                self.generation.lock().partial = true;
                warn!(target: "docdexd", error = ?err, rel_path = %ingest.rel_path, "failed to persist symbols outcome");
            }
            let ast_payload = doc_symbols::build_ast_payload(
                store.repo_id(),
                &ingest.rel_path,
                language.map(|lang| lang.as_str().to_string()),
                Vec::new(),
                0,
                false,
                SymbolOutcome {
                    status: SymbolOutcomeStatus::Skipped,
                    reason: Some(reason.to_string()),
                    error_summary: None,
                },
            );
            if let Err(err) = store.upsert_ast(&ingest.rel_path, &ast_payload) {
                self.generation.lock().partial = true;
                warn!(target: "docdexd", error = ?err, rel_path = %ingest.rel_path, "failed to persist ast outcome");
            }
            return;
        }
        let language = language.expect("supported language was checked above");

        if let Some(err) = ingest.read_error.as_ref() {
            let payload = doc_symbols::build_symbols_payload(
                store.repo_id(),
                &ingest.rel_path,
                Vec::new(),
                SymbolOutcome {
                    status: SymbolOutcomeStatus::Failed,
                    reason: Some(format!("read_failed ({})", language.as_str())),
                    error_summary: Some(err.clone()),
                },
            );
            if let Err(err) = store.upsert_symbols(&ingest.rel_path, &payload) {
                self.generation.lock().partial = true;
                warn!(target: "docdexd", error = ?err, rel_path = %ingest.rel_path, "failed to persist symbols outcome");
            }
            let ast_payload = doc_symbols::build_ast_payload(
                store.repo_id(),
                &ingest.rel_path,
                Some(language.as_str().to_string()),
                Vec::new(),
                0,
                false,
                SymbolOutcome {
                    status: SymbolOutcomeStatus::Failed,
                    reason: Some(format!("read_failed ({})", language.as_str())),
                    error_summary: Some(err.clone()),
                },
            );
            if let Err(err) = store.upsert_ast(&ingest.rel_path, &ast_payload) {
                self.generation.lock().partial = true;
                warn!(target: "docdexd", error = ?err, rel_path = %ingest.rel_path, "failed to persist ast outcome");
            }
            return;
        }

        match doc_symbols::extract_symbols_for_index(
            store.repo_id(),
            &ingest.rel_path,
            &ingest.content,
            language,
        ) {
            Ok((symbols, contexts)) => {
                let payload = doc_symbols::build_symbols_payload(
                    store.repo_id(),
                    &ingest.rel_path,
                    symbols,
                    SymbolOutcome {
                        status: SymbolOutcomeStatus::Ok,
                        reason: None,
                        error_summary: None,
                    },
                );
                if let Err(err) = store.upsert_with_contexts(&ingest.rel_path, &payload, &contexts)
                {
                    self.generation.lock().partial = true;
                    warn!(target: "docdexd", error = ?err, rel_path = %ingest.rel_path, "failed to persist symbols outcome");
                }
            }
            Err(err) => {
                let payload = doc_symbols::build_symbols_payload(
                    store.repo_id(),
                    &ingest.rel_path,
                    Vec::new(),
                    SymbolOutcome {
                        status: SymbolOutcomeStatus::Failed,
                        reason: Some(format!("extract_failed ({})", language.as_str())),
                        error_summary: Some(err.to_string()),
                    },
                );
                if let Err(err) = store.upsert_symbols(&ingest.rel_path, &payload) {
                    self.generation.lock().partial = true;
                    warn!(target: "docdexd", error = ?err, rel_path = %ingest.rel_path, "failed to persist symbols outcome");
                }
            }
        };

        if language == doc_symbols::SourceLanguage::Markdown {
            let ast_payload = doc_symbols::build_ast_payload(
                store.repo_id(),
                &ingest.rel_path,
                Some(language.as_str().to_string()),
                Vec::new(),
                0,
                false,
                SymbolOutcome {
                    status: SymbolOutcomeStatus::Skipped,
                    reason: Some("unsupported_language".to_string()),
                    error_summary: None,
                },
            );
            if let Err(err) = store.upsert_ast(&ingest.rel_path, &ast_payload) {
                self.generation.lock().partial = true;
                warn!(target: "docdexd", error = ?err, rel_path = %ingest.rel_path, "failed to persist ast outcome");
            }
        } else {
            match doc_symbols::extract_ast_nodes_best_effort(
                &ingest.rel_path,
                &ingest.content,
                language,
            ) {
                Ok(result) => {
                    let ast_payload = doc_symbols::build_ast_payload(
                        store.repo_id(),
                        &ingest.rel_path,
                        Some(language.as_str().to_string()),
                        result.nodes,
                        result.total_nodes,
                        result.truncated,
                        SymbolOutcome {
                            status: SymbolOutcomeStatus::Ok,
                            reason: None,
                            error_summary: None,
                        },
                    );
                    if let Err(err) = store.upsert_ast(&ingest.rel_path, &ast_payload) {
                        self.generation.lock().partial = true;
                        warn!(target: "docdexd", error = ?err, rel_path = %ingest.rel_path, "failed to persist ast outcome");
                    }
                }
                Err(err) => {
                    let ast_payload = doc_symbols::build_ast_payload(
                        store.repo_id(),
                        &ingest.rel_path,
                        Some(language.as_str().to_string()),
                        Vec::new(),
                        0,
                        false,
                        SymbolOutcome {
                            status: SymbolOutcomeStatus::Failed,
                            reason: Some(format!("extract_failed ({})", language.as_str())),
                            error_summary: Some(err.to_string()),
                        },
                    );
                    if let Err(err) = store.upsert_ast(&ingest.rel_path, &ast_payload) {
                        self.generation.lock().partial = true;
                        warn!(target: "docdexd", error = ?err, rel_path = %ingest.rel_path, "failed to persist ast outcome");
                    }
                }
            }
        }
    }
}
