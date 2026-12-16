use super::*;
use crate::symbols::{FileExtractionSummary, SymbolOutcomeStatus};
use tantivy::{schema::IndexRecordOption, DocSet, TERMINATED};

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct ExtractionCoverage {
    pub ok: u64,
    pub with_data: u64,
    pub failed: u64,
    pub skipped: u64,
    pub missing: u64,
}

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct ExtensionCoverage {
    pub indexed_files: u64,
    pub ast: ExtractionCoverage,
    pub symbols: ExtractionCoverage,
    pub ast_error_files: u64,
    pub ast_missing_files: u64,
    pub files_with_errors: u64,
    pub files_with_skipped_extraction: u64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct IndexExtensionStats {
    #[serde(flatten)]
    pub stats: IndexStats,
    pub generation: IndexGeneration,
    pub structural_status: String,
    pub by_extension: BTreeMap<String, ExtensionCoverage>,
}

impl ExtractionCoverage {
    fn add(&mut self, status: Option<&SymbolOutcomeStatus>, has_data: bool) {
        match status {
            Some(SymbolOutcomeStatus::Ok) => self.ok += 1,
            Some(SymbolOutcomeStatus::Failed) => self.failed += 1,
            Some(SymbolOutcomeStatus::Skipped) => self.skipped += 1,
            None => self.missing += 1,
        }
        self.with_data += u64::from(has_data);
    }
}

impl Indexer {
    /// File coverage from one lexical snapshot, joined to compact extraction metadata.
    /// Generation changes invalidate structural counts rather than reporting mixed data.
    pub fn stats_with_extensions(&self) -> Result<IndexExtensionStats> {
        let ((stats, paths, metadata), generation) = self.observe_generation(|| {
            let searcher = self.reader.searcher();
            let stats = self.stats_in(&searcher)?;
            let paths = self.indexed_file_paths(&searcher)?;
            let metadata = self.extension_metadata();
            Ok((stats, paths, metadata))
        })?;
        let (mut structural_status, mut summaries) = metadata;
        if generation.partial {
            structural_status = "partial";
            summaries.clear();
        }
        let mut by_extension: BTreeMap<String, ExtensionCoverage> = BTreeMap::new();
        for path in paths {
            let extension = Path::new(&path)
                .extension()
                .and_then(|value| value.to_str())
                .filter(|value| !value.is_empty())
                .map(|value| format!(".{}", value.to_lowercase()))
                .unwrap_or_else(|| "(none)".to_string());
            let entry = by_extension.entry(extension).or_default();
            entry.indexed_files += 1;
            let summary = summaries.get(&path);
            let ast = summary.and_then(|s| s.ast_status.as_ref());
            let symbols = summary.and_then(|s| s.symbols_status.as_ref());
            let ast_errors = summary.is_some_and(|s| s.has_ast_errors);
            let ast_missing = summary.is_some_and(|s| s.has_ast_missing);
            entry.ast.add(ast, summary.is_some_and(|s| s.has_ast));
            entry
                .symbols
                .add(symbols, summary.is_some_and(|s| s.has_symbols));
            entry.ast_error_files += u64::from(ast_errors);
            entry.ast_missing_files += u64::from(ast_missing);
            entry.files_with_errors += u64::from(
                ast_errors
                    || ast_missing
                    || matches!(ast, Some(SymbolOutcomeStatus::Failed))
                    || matches!(symbols, Some(SymbolOutcomeStatus::Failed)),
            );
            entry.files_with_skipped_extraction += u64::from(
                matches!(ast, Some(SymbolOutcomeStatus::Skipped))
                    || matches!(symbols, Some(SymbolOutcomeStatus::Skipped)),
            );
        }
        Ok(IndexExtensionStats {
            stats,
            generation,
            structural_status: structural_status.to_string(),
            by_extension,
        })
    }

    fn extension_metadata(&self) -> (&'static str, BTreeMap<String, FileExtractionSummary>) {
        if self.config.repo_encryption().is_enabled() {
            return ("disabled_encrypted", BTreeMap::new());
        }
        let Some(store) = self.symbols_store.as_ref() else {
            return ("unavailable", BTreeMap::new());
        };
        let result = (|| -> Result<_> {
            let status = store.parser_status()?;
            if status.requires_reindex || status.drift {
                return Ok(("reindex_required", BTreeMap::new()));
            }
            Ok(("available", store.file_extraction_summaries()?))
        })();
        result.unwrap_or_else(|error| {
            tracing::warn!(%error, "extraction coverage unavailable");
            ("unavailable", BTreeMap::new())
        })
    }

    fn indexed_file_paths(&self, searcher: &tantivy::Searcher) -> Result<BTreeSet<String>> {
        let mut paths = BTreeSet::new();
        for segment in searcher.segment_readers() {
            let path_index = segment.inverted_index(self.path_field)?;
            let id_index = segment.inverted_index(self.doc_id_field)?;
            let mut terms = path_index.terms().stream()?;
            while terms.advance() {
                let path = std::str::from_utf8(terms.key())?;
                // File heads use doc_id == rel_path; CSV/TSV row documents do not.
                let term = Term::from_field_text(self.doc_id_field, path);
                if let Some(mut postings) =
                    id_index.read_postings(&term, IndexRecordOption::Basic)?
                {
                    while postings.doc() != TERMINATED {
                        if segment
                            .alive_bitset()
                            .map_or(true, |alive| alive.is_alive(postings.doc()))
                        {
                            paths.insert(path.to_string());
                            break;
                        }
                        postings.advance();
                    }
                }
            }
        }
        Ok(paths)
    }
}
