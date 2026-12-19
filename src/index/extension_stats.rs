use super::*;
use crate::symbols::{AstDiagnostic, FileExtractionSummary, SymbolOutcomeStatus};
use sha2::{Digest, Sha256};
use std::io::Read;
use tantivy::{schema::IndexRecordOption, DocSet, TERMINATED};

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct ExtractionCoverage {
    pub ok: u64,
    pub with_data: u64,
    pub failed: u64,
    pub skipped: u64,
    pub missing: u64,
    pub failed_reasons: BTreeMap<String, u64>,
    pub skipped_reasons: BTreeMap<String, u64>,
}

/// Diagnostics default to 20 files, capped at 100; offset counts files, not nodes.
/// Source SHA-256 verification is opt-in and checks indexed paths only.
#[derive(Debug, Clone)]
pub struct StatsOptions {
    pub diagnostics_limit: usize,
    pub diagnostics_offset: usize,
    pub check_worktree: bool,
}

impl Default for StatsOptions {
    fn default() -> Self {
        Self {
            diagnostics_limit: 20,
            diagnostics_offset: 0,
            check_worktree: false,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ExtractionFailure {
    pub reason: Option<String>,
    pub error_summary: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct FileDiagnostics {
    pub path: String,
    pub source_status: String,
    pub ast_diagnostics: Vec<AstDiagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ast_failure: Option<ExtractionFailure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbols_failure: Option<ExtractionFailure>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DiagnosticsPage {
    pub available: bool,
    pub total_files: Option<usize>,
    pub offset: usize,
    pub limit: usize,
    pub truncated: bool,
    pub files: Vec<FileDiagnostics>,
}

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct StatsFreshness {
    pub verification: String,
    pub source_matching_files: u64,
    pub source_changed_files: u64,
    pub source_missing_files: u64,
    pub source_unknown_files: u64,
    pub current_ast_files: u64,
    pub current_symbol_files: u64,
    pub requires_reindex_files: u64,
}

#[derive(Debug, Clone, Copy)]
enum SourceFreshness {
    Matching,
    Changed,
    Missing,
    Unknown,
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
    pub diagnostics: DiagnosticsPage,
    pub freshness: StatsFreshness,
    pub last_indexing: Option<IndexingRun>,
    pub reindex_operation: Option<ReindexJobStatus>,
}

impl ExtractionCoverage {
    fn add(&mut self, status: Option<&SymbolOutcomeStatus>, has_data: bool, reason: Option<&str>) {
        match status {
            Some(SymbolOutcomeStatus::Ok) => self.ok += 1,
            Some(SymbolOutcomeStatus::Failed) => self.failed += 1,
            Some(SymbolOutcomeStatus::Skipped) => self.skipped += 1,
            None => self.missing += 1,
        }
        self.with_data += u64::from(has_data);
        let reasons = match status {
            Some(SymbolOutcomeStatus::Failed) => Some(&mut self.failed_reasons),
            Some(SymbolOutcomeStatus::Skipped) => Some(&mut self.skipped_reasons),
            _ => None,
        };
        if let Some(reasons) = reasons {
            *reasons
                .entry(
                    reason
                        .filter(|r| !r.is_empty())
                        .unwrap_or("unspecified")
                        .to_string(),
                )
                .or_default() += 1;
        }
    }
}

impl Indexer {
    /// File coverage from one lexical snapshot, joined to compact extraction metadata.
    /// Generation changes invalidate structural counts rather than reporting mixed data.
    pub fn stats_with_extensions(&self) -> Result<IndexExtensionStats> {
        self.stats_with_options(StatsOptions::default())
    }

    pub fn stats_with_options(&self, options: StatsOptions) -> Result<IndexExtensionStats> {
        let ((stats, paths, metadata, sources), generation) = self.observe_generation(|| {
            let searcher = self.reader.searcher();
            let stats = self.stats_in(&searcher)?;
            let paths = self.indexed_file_paths(&searcher)?;
            let mut sources = BTreeMap::new();
            if options.check_worktree && !self.config.repo_encryption().is_enabled() {
                let stamps = self.file_stamps.lock().clone().unwrap_or_default();
                for path in &paths {
                    sources.insert(
                        path.clone(),
                        self.stats_source_freshness(path, stamps.get(path)),
                    );
                }
            }
            let metadata = self.extension_metadata();
            Ok((stats, paths, metadata, sources))
        })?;
        let (mut structural_status, mut summaries) = metadata;
        if generation.partial {
            structural_status = "partial";
            summaries.clear();
        }
        let mut by_extension: BTreeMap<String, ExtensionCoverage> = BTreeMap::new();
        let mut diagnostics = DiagnosticsPage {
            available: structural_status == "available",
            total_files: (structural_status == "available").then_some(0),
            offset: options.diagnostics_offset,
            limit: options.diagnostics_limit.min(100),
            truncated: false,
            files: Vec::new(),
        };
        let mut freshness = StatsFreshness {
            verification: if generation.partial {
                "partial"
            } else if self.config.repo_encryption().is_enabled() {
                "disabled_encrypted"
            } else if options.check_worktree {
                "sha256"
            } else {
                "not_checked"
            }
            .to_string(),
            ..StatsFreshness::default()
        };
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
            entry.ast.add(
                ast,
                summary.is_some_and(|s| s.has_ast),
                summary.and_then(|s| s.ast_reason.as_deref()),
            );
            entry.symbols.add(
                symbols,
                summary.is_some_and(|s| s.has_symbols),
                summary.and_then(|s| s.symbols_reason.as_deref()),
            );
            entry.ast_error_files += u64::from(ast_errors);
            entry.ast_missing_files += u64::from(ast_missing);
            let has_errors = ast_errors
                || ast_missing
                || matches!(ast, Some(SymbolOutcomeStatus::Failed))
                || matches!(symbols, Some(SymbolOutcomeStatus::Failed));
            entry.files_with_errors += u64::from(has_errors);
            entry.files_with_skipped_extraction += u64::from(
                matches!(ast, Some(SymbolOutcomeStatus::Skipped))
                    || matches!(symbols, Some(SymbolOutcomeStatus::Skipped)),
            );
            let source = if generation.partial {
                SourceFreshness::Unknown
            } else {
                sources
                    .get(&path)
                    .copied()
                    .unwrap_or(SourceFreshness::Unknown)
            };
            if has_errors {
                let total = diagnostics
                    .total_files
                    .as_mut()
                    .expect("errors require available metadata");
                if *total >= diagnostics.offset && diagnostics.files.len() < diagnostics.limit {
                    let summary = summary.expect("errors require a stored summary");
                    diagnostics.files.push(FileDiagnostics {
                        path: path.clone(),
                        source_status: if !options.check_worktree {
                            "not_checked"
                        } else {
                            match source {
                                SourceFreshness::Matching => "matching",
                                SourceFreshness::Changed => "changed",
                                SourceFreshness::Missing => "missing",
                                SourceFreshness::Unknown => "unknown",
                            }
                        }
                        .to_string(),
                        ast_diagnostics: summary.diagnostics.clone(),
                        ast_failure: matches!(ast, Some(SymbolOutcomeStatus::Failed)).then(|| {
                            ExtractionFailure {
                                reason: summary.ast_reason.clone(),
                                error_summary: summary.ast_error.clone(),
                            }
                        }),
                        symbols_failure: matches!(symbols, Some(SymbolOutcomeStatus::Failed)).then(
                            || ExtractionFailure {
                                reason: summary.symbols_reason.clone(),
                                error_summary: summary.symbols_error.clone(),
                            },
                        ),
                    });
                }
                *total += 1;
            }
            match source {
                SourceFreshness::Matching => {
                    freshness.source_matching_files += 1;
                    freshness.current_ast_files +=
                        u64::from(matches!(ast, Some(SymbolOutcomeStatus::Ok)));
                    freshness.current_symbol_files +=
                        u64::from(matches!(symbols, Some(SymbolOutcomeStatus::Ok)));
                }
                SourceFreshness::Changed => freshness.source_changed_files += 1,
                SourceFreshness::Missing => freshness.source_missing_files += 1,
                SourceFreshness::Unknown => freshness.source_unknown_files += 1,
            }
            freshness.requires_reindex_files += u64::from(
                !generation.partial
                    && (matches!(source, SourceFreshness::Changed | SourceFreshness::Missing)
                        || structural_status == "reindex_required"
                        || (structural_status == "available"
                            && (ast.is_none() || symbols.is_none()))),
            );
        }
        diagnostics.truncated = diagnostics.total_files.is_some_and(|total| {
            total > diagnostics.offset.saturating_add(diagnostics.files.len())
        });
        Ok(IndexExtensionStats {
            stats,
            generation,
            structural_status: structural_status.to_string(),
            by_extension,
            diagnostics,
            freshness,
            last_indexing: self.last_indexing_run(),
            reindex_operation: self.reindex_job_status(),
        })
    }

    fn stats_source_freshness(&self, path: &str, stamp: Option<&FileStamp>) -> SourceFreshness {
        let Some(stamp) = stamp else {
            return SourceFreshness::Unknown;
        };
        let Some(expected) = stamp.digest else {
            return SourceFreshness::Unknown;
        };
        if !is_safe_rel_path(path) {
            return SourceFreshness::Unknown;
        }
        let check = || -> io::Result<SourceFreshness> {
            let file = references::file::open_for_read(&self.repo_root.join(path))?;
            if file.metadata()?.len() != stamp.bytes {
                return Ok(SourceFreshness::Changed);
            }
            let mut hash = Sha256::new();
            let size = io::copy(&mut file.take(stamp.bytes.saturating_add(1)), &mut hash)?;
            Ok(
                if size == stamp.bytes && <[u8; 32]>::from(hash.finalize()) == expected {
                    SourceFreshness::Matching
                } else {
                    SourceFreshness::Changed
                },
            )
        };
        match check() {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::NotFound => SourceFreshness::Missing,
            Err(_) => SourceFreshness::Unknown,
        }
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
