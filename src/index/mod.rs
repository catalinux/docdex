mod content;
mod documents;
mod extension_stats;
pub use documents::DocumentLinks;
pub use extension_stats::{
    ExtensionCoverage, ExtractionCoverage, IndexExtensionStats, StatsOptions,
};
mod focus;
mod generated;
mod generation;
mod indexing_stats;
mod mcp_routes;
mod recovery;
pub use indexing_stats::IndexingRun;
pub(crate) mod intent;
pub(crate) mod pdf_text;
mod references;
pub use generation::{IndexGeneration, SearchFreshness};
mod ignore_rules;
mod impact;
pub(crate) mod libs;
mod symbols;
pub(crate) mod table;
#[cfg(windows)]
mod windows_directory;

use crate::error::{
    repo_resolution_details, AppError, ERR_BACKOFF_REQUIRED, ERR_INTERNAL_ERROR,
    ERR_INVALID_ARGUMENT, ERR_MISSING_INDEX, ERR_MISSING_REPO_PATH,
    ERR_REPO_ENCRYPTION_UNSUPPORTED, ERR_REPO_STATE_MISMATCH, ERR_STALE_INDEX,
};
use crate::impact::{extract_import_edges, impact_graph_path, ImpactGraphEdge};
use crate::repo_encryption::{repo_encryption_domain_id, RepoEncryptionConfig};
use crate::symbols::{
    AstQuery, AstQueryMatch, AstResponseV1, AstSearchMatch, AstSearchMode, SymbolSearchMatch,
    SymbolsParserStatus, SymbolsResponseV1, SymbolsStore,
};
use anyhow::{anyhow, Context, Result};
use fs4::FileExt;
use ignore_rules::{build_ignore_matcher, IgnoreMatcher};
use once_cell::sync::Lazy;
use parking_lot::{Mutex, RwLock};
use regex::Regex;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex as StdMutex, Once};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tantivy::collector::TopDocs;
use tantivy::directory::{Directory, MmapDirectory, INDEX_WRITER_LOCK};
use tantivy::query::{BooleanQuery, BoostQuery, Occur, Query, QueryParser};
use tantivy::query_grammar::{self, UserInputAst};
use tantivy::schema::{Schema, TextOptions, FAST, STORED, STRING, TEXT};
use tantivy::DocAddress;
use tantivy::{
    doc, Document, Index, IndexReader, IndexWriter, ReloadPolicy, SnippetGenerator, Term,
};
use thiserror::Error;
use tracing::{debug, warn};
use walkdir::WalkDir;

const MAX_INDEX_RAM_BYTES: usize = 16 * 1024 * 1024;
const MAX_BINARY_FILE_BYTES: u64 = 5 * 1024 * 1024;
const BINARY_SNIFF_BYTES: usize = 8192;
const INDEX_READY_FILENAME: &str = "index_ready.json";
const RUN_TESTS_CONFIG_PATH: &str = ".docdex/run-tests.json";
const MAX_EXPLANATION_SUMMARY_CHARS: usize = crate::capabilities::EXPLANATION_MAX_CHARS;
const DOC_EXTENSIONS: &[&str] = &[".md", ".markdown", ".mdx", ".txt", ".yaml", ".yml"];
const CODE_EXTENSIONS: &[&str] = &[
    ".rs", ".py", ".pyi", ".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts", ".go",
    ".java", ".cs", ".c", ".h", ".cc", ".cpp", ".cxx", ".hh", ".hpp", ".hxx", ".php", ".kt",
    ".kts", ".swift", ".rb", ".lua", ".dart", ".gradle", ".vue", ".scss", ".css",
];
const DEFAULT_EXTENSIONS: &[&str] = &[
    ".md",
    ".markdown",
    ".mdx",
    ".txt",
    ".csv",
    ".tsv",
    ".json",
    ".sh",
    ".toml",
    ".cfg",
    ".xml",
    ".mod",
    ".sum",
    ".yaml",
    ".yml",
    ".rs",
    ".py",
    ".pyi",
    ".js",
    ".jsx",
    ".mjs",
    ".cjs",
    ".ts",
    ".tsx",
    ".mts",
    ".cts",
    ".go",
    ".java",
    ".cs",
    ".c",
    ".h",
    ".cc",
    ".cpp",
    ".cxx",
    ".hh",
    ".hpp",
    ".hxx",
    ".php",
    ".kt",
    ".kts",
    ".swift",
    ".rb",
    ".lua",
    ".dart",
    ".gradle",
    ".vue",
    ".scss",
    ".css",
];
const DEFAULT_EXCLUDED_DIR_NAMES: &[&str] = &[
    // Core VCS / tooling
    ".git",
    ".idea",
    ".vscode",
    ".cache",
    ".mcoda",
    "tmp",
    "temp",
    ".hg",
    ".svn",
    ".bzr",
    ".darcs",
    ".fossil",
    ".pijul",
    "cvs",
    // JS / TS / Node ecosystem
    "node_modules",
    ".pnpm-store",
    ".yarn",
    ".yarn-cache",
    ".npm",
    "dist",
    "build",
    "coverage",
    ".vite",
    ".turbo",
    ".nx",
    ".parcel-cache",
    ".rollup-cache",
    ".webpack-cache",
    ".tsbuildinfo",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".angular",
    ".expo",
    // Python
    "__pycache__",
    ".venv",
    "venv",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    ".tox",
    ".ipynb_checkpoints",
    // Rust
    "target",
    ".cargo",
    // Go
    "bin",
    "go-build",
    // Java / Kotlin / JVM
    ".gradle",
    ".mvn",
    "out",
    // .NET / C# / Visual Studio
    "obj",
    ".vs",
    ".nuget",
    "testresults",
    // Swift / Xcode / Apple
    "deriveddata",
    ".build",
    ".swiftpm",
    "carthage",
    // PHP / Composer
    "vendor",
    // Ruby / Bundler
    ".bundle",
    // Dart / Flutter
    ".dart_tool",
    ".flutter-plugins",
    ".flutter-plugins-dependencies",
    ".pub-cache",
    // Kotlin
    ".kotlin",
    // Android
    ".android",
    // iOS / CocoaPods
    "pods",
    // C / C++ / CMake / native
    "debug",
    "release",
    "cmake-build-debug",
    "cmake-build-release",
    "cmakefiles",
    ".conan",
    "vcpkg_installed",
    // Lua
    ".luarocks",
    // Haskell
    ".stack-work",
    "dist-newstyle",
    "cabal-dev",
    // Elixir / Erlang
    "_build",
    "deps",
    ".elixir_ls",
    // Scala / Metals / Bloop
    ".bloop",
    ".metals",
    // Clojure
    ".cpcache",
    // Elm
    "elm-stuff",
    // Nim
    "nimcache",
    // OCaml / Dune / opam
    "_opam",
    // R / RStudio
    ".rproj.user",
    // Game engines: Unity / Unreal / Godot
    "library",
    "logs",
    "obj",
    "binaries",
    "deriveddatacache",
    "intermediate",
    ".godot",
    // Infra / deployment / serverless
    ".docker",
    "docker-data",
    ".terraform",
    ".serverless",
    ".vercel",
    ".netlify",
];
const DEFAULT_EXCLUDED_RELATIVE_PREFIXES: &[&str] = &[
    "logs/",
    ".docdex/",
    ".docdex/logs/",
    ".docdex/tmp/",
    ".mcoda/",
    ".gpt-creator/logs/",
    ".gpt-creator/tmp/",
    ".mastercoda/logs/",
    ".mastercoda/tmp/",
    "docker/.data/",
    "docker-data/",
    ".docker/",
];
const MAX_SUMMARY_CHARS: usize = 360;
const MAX_SUMMARY_SEGMENTS: usize = 4;
const MAX_SNIPPET_CHARS: usize = 420;
const SNIPPET_SHARDS: usize = 32;
const MAX_INDEXED_QUERY_SNIPPETS: usize = 4096;
const MAX_CACHED_QUERY_BYTES: usize = 512;
const FALLBACK_PREVIEW_LINES: usize = 60;

type IndexedQuerySnippet = (String, bool, usize, usize);

struct CachedQuerySnippet {
    generation: u64,
    address: DocAddress,
    query: Box<str>,
    snippet: IndexedQuerySnippet,
}

#[derive(Default)]
struct QuerySnippetCache([Mutex<VecDeque<CachedQuerySnippet>>; SNIPPET_SHARDS]);

impl QuerySnippetCache {
    fn get_or_compute(
        &self,
        generation: u64,
        address: DocAddress,
        query: &str,
        compute: impl FnOnce() -> Option<IndexedQuerySnippet>,
    ) -> Option<IndexedQuerySnippet> {
        if query.len() > MAX_CACHED_QUERY_BYTES {
            return compute();
        }
        // Keep disjoint queries off the same lock without increasing the
        // number of comparisons on a miss. Never hold a lock while scoring.
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        (address, query).hash(&mut hash);
        let shard = &self.0[hash.finish() as usize % SNIPPET_SHARDS];
        let matches = |entry: &CachedQuerySnippet| {
            entry.generation == generation
                && entry.address == address
                && entry.query.as_ref() == query
        };
        if let Some(entry) = shard.lock().iter().rev().find(|entry| matches(entry)) {
            return Some(entry.snippet.clone());
        }
        let snippet = compute()?;
        let mut entries = shard.lock();
        if !entries.iter().rev().any(matches) {
            if entries.len() == MAX_INDEXED_QUERY_SNIPPETS / SNIPPET_SHARDS {
                entries.pop_front();
            }
            entries.push_back(CachedQuerySnippet {
                generation,
                address,
                query: query.into(),
                snippet: snippet.clone(),
            });
        }
        Some(snippet)
    }
}

#[derive(Clone)]
pub struct IndexConfig {
    state_dir: PathBuf,
    #[cfg(all(test, windows))]
    metadata_blocker: Arc<Mutex<Option<File>>>,
    excluded_dir_names: Vec<String>,
    excluded_relative_prefixes: Vec<String>,
    symbols_enabled: bool,
    ignore_matcher: Option<Arc<IgnoreMatcher>>,
    repo_encryption: RepoEncryptionConfig,
}

#[derive(Clone)]
pub struct Indexer {
    repo_root: PathBuf,
    canonical_state_dir: PathBuf,
    config: IndexConfig,
    index: Index,
    reader: IndexReader,
    doc_id_field: tantivy::schema::Field,
    path_field: tantivy::schema::Field,
    body_field: tantivy::schema::Field,
    summary_field: tantivy::schema::Field,
    body_index_field: Option<tantivy::schema::Field>,
    summary_index_field: Option<tantivy::schema::Field>,
    protected_body_field: Option<tantivy::schema::Field>,
    protected_summary_field: Option<tantivy::schema::Field>,
    protection_key_id_field: Option<tantivy::schema::Field>,
    token_field: tantivy::schema::Field,
    kind_field: Option<tantivy::schema::Field>,
    writer: Option<Arc<Mutex<IndexWriter>>>,
    symbols_store: Option<SymbolsStore>,
    indexing_gate: Arc<IndexingGate>,
    reindex_job: Arc<Mutex<Option<ReindexJobStatus>>>,
    generation: Arc<Mutex<IndexGeneration>>,
    freshness: Arc<generation::FreshnessCache>,
    query_snippets: Arc<QuerySnippetCache>,
    focus_scores: Arc<focus::ScoreCache>,
    focus_words: Arc<Mutex<focus::WordCache>>,
    mcp_routes: Arc<Mutex<mcp_routes::RouteCache>>,
    #[cfg(test)]
    evidence_hashes: Arc<std::sync::atomic::AtomicUsize>,
    #[cfg(test)]
    live_path_checks: Arc<std::sync::atomic::AtomicUsize>,
    #[cfg(test)]
    pub(crate) reference_scans: Arc<std::sync::atomic::AtomicUsize>,
    file_stamps: Arc<RwLock<Option<BTreeMap<String, FileStamp>>>>,
    overlay: Arc<RwLock<Option<crate::repo_manager::overlay::WorktreeOverlay>>>,
    memory_sources: Arc<std::sync::OnceLock<crate::memory::MemoryStore>>,
    _lifecycle_lock: Arc<File>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ReindexJobStatus {
    pub operation_id: String,
    pub status: String,
    pub started_at_epoch_ms: u128,
    pub finished_at_epoch_ms: Option<u128>,
    pub processed_files: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct IndexReadyRecord {
    #[serde(default)]
    generation: Option<IndexGeneration>,
    indexed_at_epoch_ms: u128,
    docs_indexed: u64,
    #[serde(default)]
    files: Option<BTreeMap<String, FileStamp>>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct FileStamp {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    digest: Option<[u8; 32]>,
    bytes: u64,
    modified_ns: u128,
}

fn file_stamp(path: &Path) -> Result<FileStamp> {
    Ok(FileStamp::from_metadata(&fs::metadata(path)?)?)
}

impl FileStamp {
    fn from_metadata(metadata: &fs::Metadata) -> io::Result<Self> {
        Ok(Self {
            bytes: metadata.len(),
            digest: None,
            modified_ns: metadata
                .modified()?
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(io::Error::other)?
                .as_nanos(),
        })
    }
}

struct IndexingGate {
    state: StdMutex<IndexingGateState>,
    cvar: Condvar,
}

struct IndexingGateState {
    in_progress: bool,
}

impl IndexingGate {
    fn new() -> Self {
        Self {
            state: StdMutex::new(IndexingGateState { in_progress: false }),
            cvar: Condvar::new(),
        }
    }

    fn acquire(self: &Arc<Self>) -> Result<IndexingGateGuard> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| AppError::new(ERR_INTERNAL_ERROR, "indexing gate poisoned"))?;
        while state.in_progress {
            state = self
                .cvar
                .wait(state)
                .map_err(|_| AppError::new(ERR_INTERNAL_ERROR, "indexing gate poisoned"))?;
        }
        state.in_progress = true;
        Ok(IndexingGateGuard { gate: self.clone() })
    }
}

struct IndexingGateGuard {
    gate: Arc<IndexingGate>,
}

impl Drop for IndexingGateGuard {
    fn drop(&mut self) {
        if let Ok(mut state) = self.gate.state.lock() {
            state.in_progress = false;
            self.gate.cvar.notify_all();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentKind {
    Doc,
    Code,
}

impl DocumentKind {
    fn as_str(&self) -> &'static str {
        match self {
            DocumentKind::Doc => "doc",
            DocumentKind::Code => "code",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocType {
    Pdr,
    Sds,
    Openapi,
    Code,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct HitScoreBreakdown {
    pub query_relevance: f32,
    pub structural_relevance: f32,
    pub recency_diff_relevance: f32,
    pub total: f32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProvenanceAnchorKind {
    ExactLineWindow,
    FileLevelFallback,
    TableRow,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct HitProvenance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_rank: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<usize>,
    pub doc_id: String,
    pub rel_path: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_start: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_end: Option<usize>,
    pub anchor_kind: ProvenanceAnchorKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_number: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headers: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<BTreeMap<String, String>>,
    /// Positional fallback for duplicate, empty, or mismatched headers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document_links: Option<DocumentLinks>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RetrievalExplanation {
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signals: Vec<String>,
}

/// Keep the first known position across ranking stages, but always expose
/// the actual one-based position after the last sort or filter.
pub(crate) fn annotate_hits(hits: &mut [Hit]) {
    for (i, hit) in hits.iter_mut().enumerate() {
        if let Some(provenance) = &mut hit.provenance {
            provenance.initial_rank.get_or_insert(i + 1);
            provenance.rank = Some(i + 1);
        }
        if let Some(explanation) = &mut hit.retrieval_explanation {
            let has = |name: &str| explanation.signals.iter().any(|s| s == name);
            let reason = if has("rerank_applied") {
                "rerank"
            } else if has("trace_location") {
                "trace"
            } else if has("manifest_alias") {
                "alias"
            } else if has("path_query_match") || has("exact_indexed_path") {
                "exact_path"
            } else if hit.doc_id.starts_with("libs:") {
                "library"
            } else if has("symbol_match_boost") || has("mcp_handler_definition") {
                "symbol"
            } else if has("ast_match_boost") {
                "ast"
            } else {
                "lexical"
            };
            if explanation.reason.as_deref() != Some(reason) {
                explanation.reason = Some(reason.to_owned());
            }
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Hit {
    #[serde(default)]
    pub content_verification: ContentVerification,
    pub doc_id: String,
    pub rel_path: String,
    // Stable search contract alias for `rel_path` (preferred by downstream clients).
    pub path: String,
    pub kind: DocumentKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc_type: Option<DocType>,
    pub score: f32,
    pub summary: String,
    pub snippet: String,
    pub token_estimate: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet_origin: Option<SearchSnippetOrigin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet_truncated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_start: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_end: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score_breakdown: Option<HitScoreBreakdown>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provenance: Option<HitProvenance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retrieval_explanation: Option<RetrievalExplanation>,
}

impl Hit {
    fn keyword_match(&self) -> bool {
        self.retrieval_explanation.as_ref().is_some_and(|e| {
            e.signals
                .iter()
                .any(|s| s == KEYWORD_PATH || s == KEYWORD_NAME)
        })
    }

    pub(crate) fn has_verified_keyword_match(&self) -> bool {
        self.content_verification == ContentVerification::Verified
            && matches!(self.snippet_origin, Some(SearchSnippetOrigin::Query))
            && self.keyword_match()
    }

    // Relevance checks tokenize excerpts again. Only expand the declaration
    // line selected by the index, and keep the original snippet intact.
    pub(crate) fn matched_declaration_words(&self) -> Option<String> {
        let signals = &self.retrieval_explanation.as_ref()?.signals;
        if signals.iter().any(|s| s == COMPACT_DECLARATION) {
            focus::declaration_words(&self.snippet)
        } else {
            None
        }
    }

    pub(crate) fn is_conjunctive_table_match(&self) -> bool {
        self.retrieval_explanation
            .as_ref()
            .is_some_and(|explanation| {
                explanation
                    .signals
                    .iter()
                    .any(|signal| signal == CONJUNCTIVE_TABLE_MATCH)
            })
    }

    pub fn clear_snippet(&mut self) {
        self.snippet.clear();
        if let Some(p) = &mut self.provenance {
            p.headers = None;
            p.fields = None;
            p.values = None;
            p.document_links = None;
        }
    }
}

const CONJUNCTIVE_TABLE_MATCH: &str = "table_conjunction_match";
const COMPACT_DECLARATION: &str = "compact_declaration_match";
const KEYWORD_PATH: &str = "focused_path_components";
const KEYWORD_NAME: &str = "focused_named_declaration";

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ContentVerification {
    Verified,
    Unverified { reason: VerificationReason },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationReason {
    NotChecked,
    EncryptedSnapshot,
    MissingStamp,
    LibrarySnapshot,
    PartialGeneration,
}

impl Default for ContentVerification {
    fn default() -> Self {
        Self::unverified(VerificationReason::NotChecked)
    }
}

impl ContentVerification {
    pub(crate) fn unverified(reason: VerificationReason) -> Self {
        Self::Unverified { reason }
    }

    pub(crate) fn with_generation(self, generation: &IndexGeneration) -> Self {
        if self == Self::Verified && generation.partial {
            Self::unverified(VerificationReason::PartialGeneration)
        } else {
            self
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchSnippetOrigin {
    Query,
    Preview,
    Summary,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryRewrite {
    None,
    Sanitized,
}

// DocAddress is meaningful only on the searcher shared by both passes.
// Retain the paths for the empty-page check and byte counts for diagnostics.
type Unsupported = HashMap<DocAddress, (usize, String)>;

enum LexicalPass<'a> {
    Regular,
    Shadow(&'a std::collections::HashSet<&'a str>),
    Initial(usize),
    Refill(&'a Unsupported, &'a FocusProbes),
}

// These bounded probes are independent of the requested BM25 window. Keep
// even addresses already present in that window, so a refill can merge them
// against its own top docs without changing order or declaration checks.
#[derive(Default)]
struct FocusProbes {
    pairs: Vec<DocAddress>,
    compact: Vec<DocAddress>,
    keywords: Vec<DocAddress>,
}

// Share the budget between initial scans and refills across all repositories.
// Busy workers queue more windows instead of spilling scans onto async callers.
fn candidate_pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: std::sync::OnceLock<Option<rayon::ThreadPool>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let workers = std::thread::available_parallelism().ok()?.get().min(8);
        if workers < 2 {
            return None;
        }
        rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .thread_name(|i| format!("docdex-rank-{i}"))
            .build()
            .ok()
    })
    .as_ref()
}

fn evaluate_window<T: Send>(
    pool: &rayon::ThreadPool,
    docs: &[(f32, DocAddress)],
    evaluate: impl Fn((usize, &(f32, DocAddress))) -> T + Send + Sync,
) -> Vec<T> {
    use rayon::prelude::*;
    pool.install(|| {
        docs.par_iter()
            .enumerate()
            .with_min_len(4)
            .map(evaluate)
            .collect()
    })
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SearchQueryMeta {
    pub intent: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation: Option<IndexGeneration>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freshness: Option<SearchFreshness>,
    pub raw: String,
    pub effective: String,
    pub rewrite: QueryRewrite,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub omissions: BTreeMap<&'static str, usize>,
}

impl SearchQueryMeta {
    pub(crate) async fn observe_freshness(&mut self, indexer: &Indexer, check_worktree: bool) {
        if let Some(generation) = &self.generation {
            self.freshness = Some(indexer.search_freshness(generation, check_worktree).await);
        }
    }

    pub(crate) fn omit(&mut self, reason: &'static str, count: usize) {
        if count > 0 {
            *self.omissions.entry(reason).or_default() += count;
        }
    }
}

#[derive(Error, Debug)]
pub enum SearchError {
    #[error("invalid query: {reason}")]
    InvalidQuery { reason: String },
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SnippetOrigin {
    Query,
    Preview,
}

#[derive(Debug, Clone)]
pub struct SnippetResult {
    pub text: String,
    pub html: Option<String>,
    pub truncated: bool,
    pub origin: SnippetOrigin,
    pub line_start: Option<usize>,
    pub line_end: Option<usize>,
}

pub(crate) fn build_hit_score_breakdown(
    query_relevance: f32,
    structural_relevance: f32,
    recency_diff_relevance: f32,
) -> HitScoreBreakdown {
    HitScoreBreakdown {
        query_relevance,
        structural_relevance,
        recency_diff_relevance,
        total: query_relevance + structural_relevance + recency_diff_relevance,
    }
}

pub(crate) fn build_hit_provenance(
    doc_id: &str,
    rel_path: &str,
    path: &str,
    line_start: Option<usize>,
    line_end: Option<usize>,
) -> HitProvenance {
    let anchor_kind = if line_start.is_some() && line_end.is_some() {
        ProvenanceAnchorKind::ExactLineWindow
    } else {
        ProvenanceAnchorKind::FileLevelFallback
    };
    HitProvenance {
        initial_rank: None,
        rank: None,
        doc_id: doc_id.to_string(),
        rel_path: rel_path.to_string(),
        path: path.to_string(),
        line_start,
        line_end,
        anchor_kind,
        record_number: None,
        headers: None,
        fields: None,
        values: None,
        document_links: None,
    }
}

pub(crate) fn build_retrieval_explanation(
    summary: impl Into<String>,
    signals: Vec<String>,
) -> RetrievalExplanation {
    let summary = summary.into();
    let truncated = if summary.chars().count() <= MAX_EXPLANATION_SUMMARY_CHARS {
        summary
    } else {
        summary
            .chars()
            .take(MAX_EXPLANATION_SUMMARY_CHARS.saturating_sub(1))
            .collect::<String>()
            + "…"
    };
    RetrievalExplanation {
        summary: truncated,
        reason: None,
        signals,
    }
}

#[derive(Debug, serde::Serialize)]
pub struct DocSnapshot {
    #[serde(skip)]
    pub(crate) content_verification: ContentVerification,
    pub doc_id: String,
    pub rel_path: String,
    pub kind: DocumentKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc_type: Option<DocType>,
    pub summary: String,
    pub token_estimate: u64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct IndexStats {
    pub num_docs: u64,
    pub state_dir: PathBuf,
    pub index_size_bytes: u64,
    pub symbols_size_bytes: u64,
    pub memory_size_bytes: u64,
    pub repo_state_size_bytes: u64,
    pub segments: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_bytes_per_doc: Option<u64>,
    pub generated_at_epoch_ms: u128,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_updated_epoch_ms: Option<u128>,
}

fn storage_bytes(path: &Path) -> u64 {
    WalkDir::new(path)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| entry.metadata().ok())
        .map(|meta| meta.len())
        .sum()
}

fn database_bytes(path: &Path) -> u64 {
    ["", "-wal", "-shm"]
        .iter()
        .map(|suffix| {
            let mut file = path.as_os_str().to_os_string();
            file.push(suffix);
            fs::metadata(PathBuf::from(file))
                .map(|meta| meta.len())
                .unwrap_or(0)
        })
        .sum()
}

impl IndexConfig {
    #[allow(dead_code)]
    pub fn for_repo(repo_root: &Path) -> Result<Self> {
        if env_flag_disabled("DOCDEX_ENABLE_SYMBOL_EXTRACTION") {
            warn!(
                target: "docdexd",
                "symbol + impact extraction are always enabled; ignoring DOCDEX_ENABLE_SYMBOL_EXTRACTION=0"
            );
        }
        Self::with_overrides(repo_root, None, Vec::new(), Vec::new(), true)
    }

    pub fn with_overrides(
        repo_root: &Path,
        state_dir: Option<PathBuf>,
        extra_excluded_dirs: Vec<String>,
        extra_excluded_prefixes: Vec<String>,
        symbols_enabled: bool,
    ) -> Result<Self> {
        if !symbols_enabled {
            warn!(
                target: "docdexd",
                "symbol + impact extraction are always enabled; ignoring symbols_enabled=false"
            );
        }
        let state_dir = resolve_state_dir(repo_root, state_dir)?;
        let mut excluded_dir_names: Vec<String> = DEFAULT_EXCLUDED_DIR_NAMES
            .iter()
            .map(|value| value.to_string())
            .collect();
        for dir in extra_excluded_dirs {
            let lowered = dir.trim().to_lowercase();
            if lowered.is_empty() {
                continue;
            }
            if !excluded_dir_names.contains(&lowered) {
                excluded_dir_names.push(lowered);
            }
        }
        let mut excluded_relative_prefixes: Vec<String> = DEFAULT_EXCLUDED_RELATIVE_PREFIXES
            .iter()
            .map(|value| value.to_string())
            .collect();
        for prefix in extra_excluded_prefixes {
            let normalized = normalize_prefix(&prefix);
            if normalized.is_empty() {
                continue;
            }
            if !excluded_relative_prefixes.contains(&normalized) {
                excluded_relative_prefixes.push(normalized);
            }
        }
        if let Ok(rel_state) = state_dir.strip_prefix(repo_root) {
            let normalized = normalize_prefix(rel_state.to_string_lossy().as_ref());
            if !normalized.is_empty() && !excluded_relative_prefixes.contains(&normalized) {
                excluded_relative_prefixes.push(normalized);
            }
        }
        let ignore_matcher = build_ignore_matcher(repo_root, &excluded_dir_names).map(Arc::new);
        Ok(Self {
            state_dir,
            #[cfg(all(test, windows))]
            metadata_blocker: Arc::default(),
            excluded_dir_names,
            excluded_relative_prefixes,
            symbols_enabled: true,
            ignore_matcher,
            repo_encryption: RepoEncryptionConfig::default(),
        })
    }

    pub fn with_repo_encryption(mut self, mut repo_encryption: RepoEncryptionConfig) -> Self {
        repo_encryption.apply_defaults();
        self.repo_encryption = repo_encryption;
        self
    }

    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    pub fn excluded_dir_names(&self) -> &[String] {
        &self.excluded_dir_names
    }

    pub fn excluded_relative_prefixes(&self) -> &[String] {
        &self.excluded_relative_prefixes
    }

    pub fn symbols_enabled(&self) -> bool {
        self.symbols_enabled
    }

    pub fn ignore_matcher(&self) -> Option<&IgnoreMatcher> {
        self.ignore_matcher.as_deref()
    }

    pub fn repo_encryption(&self) -> &RepoEncryptionConfig {
        &self.repo_encryption
    }
}

fn repo_index_directory(config: &IndexConfig) -> tantivy::Result<impl Directory> {
    let directory = MmapDirectory::open(config.state_dir())?;
    #[cfg(windows)]
    let directory = windows_directory::WindowsDirectory {
        inner: directory,
        #[cfg(test)]
        metadata_blocker: config.metadata_blocker.clone(),
    };
    Ok(directory)
}

impl Indexer {
    #[allow(dead_code)]
    pub fn new(repo_root: PathBuf) -> Result<Self> {
        if !repo_root.exists() {
            return Err(missing_repo_path_error(&repo_root).into());
        }
        if !repo_root.is_dir() {
            return Err(AppError::new(
                ERR_INVALID_ARGUMENT,
                format!("repo root is not a directory: {}", repo_root.display()),
            )
            .into());
        }
        let repo_root = repo_root.canonicalize().context("resolve repo root")?;
        let config = IndexConfig::for_repo(&repo_root)?;
        Self::with_config(repo_root, config)
    }

    pub fn with_config(repo_root: PathBuf, config: IndexConfig) -> Result<Self> {
        Self::open_with_auto_reindex(repo_root, config, false)
    }

    pub fn with_config_read_only(repo_root: PathBuf, config: IndexConfig) -> Result<Self> {
        Self::open_with_auto_reindex(repo_root, config, true)
    }

    fn open_with_auto_reindex(
        repo_root: PathBuf,
        config: IndexConfig,
        read_only: bool,
    ) -> Result<Self> {
        let lifecycle_lock = Arc::new(Self::acquire_lifecycle_lock(&config, false)?);
        match Self::open_indexer(repo_root.clone(), config.clone(), read_only, lifecycle_lock) {
            Ok(indexer) => Ok(indexer),
            Err(err) => {
                if is_stale_index_error(&err) && !read_only {
                    Self::reindex_stale_index(&repo_root, &config)?;
                    let lifecycle_lock = Arc::new(Self::acquire_lifecycle_lock(&config, false)?);
                    Self::open_indexer(repo_root, config, read_only, lifecycle_lock)
                } else {
                    Err(err)
                }
            }
        }
    }

    fn open_indexer(
        repo_root: PathBuf,
        config: IndexConfig,
        read_only: bool,
        lifecycle_lock: Arc<File>,
    ) -> Result<Self> {
        let _operation = crate::resources::Operation::enter(&repo_root, "index_open");
        if !repo_root.exists() {
            return Err(missing_repo_path_error(&repo_root).into());
        }
        if !repo_root.is_dir() {
            return Err(AppError::new(
                ERR_INVALID_ARGUMENT,
                format!("repo root is not a directory: {}", repo_root.display()),
            )
            .into());
        }
        let repo_root = repo_root.canonicalize().context("resolve repo root")?;
        if read_only && !config.state_dir().exists() {
            return Err(AppError::new(
                ERR_MISSING_INDEX,
                format!(
                    "index not found at {}; run `docdexd index --repo {}` first",
                    config.state_dir().display(),
                    repo_root.display()
                ),
            )
            .into());
        }
        let created_state_dir = !config.state_dir().exists();
        if created_state_dir {
            ensure_state_dir_secure(config.state_dir())?;
        }
        let (schema, _, _, _, _, _, _, _, _, _, _, _) = build_schema();
        let index = if config.state_dir().join("meta.json").exists() {
            repo_index_directory(&config)
                .and_then(Index::open)
                .map_err(|_| stale_index_error(config.state_dir(), Some(&repo_root)))?
        } else if read_only {
            return Err(stale_index_error(config.state_dir(), Some(&repo_root)).into());
        } else {
            let directory = repo_index_directory(&config)?;
            // Preserve create_in_dir's protection against a concurrent creator.
            if Index::exists(&directory)? {
                return Err(tantivy::TantivyError::IndexAlreadyExists.into());
            }
            Index::create(directory, schema.clone(), Default::default())?
        };
        if !read_only {
            ensure_state_dir_secure(config.state_dir())?;
            hold_after_state_dir_created();
        }
        let schema = index.schema();
        let doc_id_field = schema
            .get_field("doc_id")
            .map_err(|_| stale_index_error(config.state_dir(), Some(&repo_root)))?;
        let path_field = schema
            .get_field("rel_path")
            .map_err(|_| stale_index_error(config.state_dir(), Some(&repo_root)))?;
        let body_field = schema
            .get_field("body")
            .map_err(|_| stale_index_error(config.state_dir(), Some(&repo_root)))?;
        let summary_field = schema
            .get_field("summary")
            .map_err(|_| stale_index_error(config.state_dir(), Some(&repo_root)))?;
        let body_index_field = schema.get_field("body_index").ok();
        let summary_index_field = schema.get_field("summary_index").ok();
        let protected_body_field = schema.get_field("protected_body").ok();
        let protected_summary_field = schema.get_field("protected_summary").ok();
        let protection_key_id_field = schema.get_field("protection_key_id").ok();
        if config.repo_encryption().is_enabled()
            && (body_index_field.is_none()
                || summary_index_field.is_none()
                || protected_body_field.is_none()
                || protected_summary_field.is_none()
                || protection_key_id_field.is_none())
        {
            return Err(stale_index_error(config.state_dir(), Some(&repo_root)).into());
        }
        let token_field = schema
            .get_field("token_estimate")
            .map_err(|_| stale_index_error(config.state_dir(), Some(&repo_root)))?;
        let kind_field = schema.get_field("kind").ok();
        // Reject incompatible schemas before mapping segments or starting readers.
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::OnCommit)
            .try_into()?;
        let writer = if read_only {
            None
        } else {
            Some(index.writer_with_num_threads(1, MAX_INDEX_RAM_BYTES)?)
        };
        if config.repo_encryption().is_enabled() && !read_only {
            purge_unprotected_code_intelligence_state(config.state_dir());
        }
        let warn_on_error = !read_only;
        let symbols_store = if config.symbols_enabled() && !config.repo_encryption().is_enabled() {
            symbols::open_symbols_store(&repo_root, config.state_dir(), warn_on_error)
        } else {
            None
        };
        if read_only {
            if let Err(err) =
                crate::repo_manager::validate_repo_state_dir(&repo_root, config.state_dir())
            {
                if let Some(identity) = err.downcast_ref::<crate::repo_manager::RepoIdentityError>()
                {
                    return Err(repo_state_mismatch_error(
                        &repo_root,
                        Some(config.state_dir()),
                        identity,
                    )
                    .into());
                }
                return Err(err).context("validate repo identity metadata");
            }
        } else if let Err(err) =
            crate::repo_manager::record_repo_opened(&repo_root, config.state_dir())
        {
            if let Some(identity) = err.downcast_ref::<crate::repo_manager::RepoIdentityError>() {
                return Err(repo_state_mismatch_error(
                    &repo_root,
                    Some(config.state_dir()),
                    identity,
                )
                .into());
            }
            return Err(err).context("record repo identity metadata");
        }
        let mut generation = IndexGeneration::initial(&repo_root, &config, &index)?;
        let mut file_stamps = None;
        if let Some(record) = fs::read(config.state_dir().join(INDEX_READY_FILENAME))
            .ok()
            .and_then(|raw| serde_json::from_slice::<IndexReadyRecord>(&raw).ok())
        {
            if let Some(old) = record.generation.filter(|g| generation.compatible(g)) {
                generation = old;
                file_stamps = record.files;
            }
        }
        generation.partial |= config.state_dir().join("index.pending").exists()
            || file_stamps.is_none()
            || (!generation.encrypted && symbols_store.is_none());
        let overlay = generation::local_overlay(&repo_root, &generation, file_stamps.as_ref())?;
        Ok(Self {
            repo_root,
            canonical_state_dir: config
                .state_dir()
                .canonicalize()
                .context("resolve index state directory")?,
            config,
            index,
            reader,
            doc_id_field,
            path_field,
            body_field,
            summary_field,
            body_index_field,
            summary_index_field,
            protected_body_field,
            protected_summary_field,
            protection_key_id_field,
            token_field,
            kind_field,
            writer: writer.map(|writer| Arc::new(Mutex::new(writer))),
            symbols_store,
            indexing_gate: Arc::new(IndexingGate::new()),
            reindex_job: Arc::new(Mutex::new(None)),
            generation: Arc::new(Mutex::new(generation)),
            freshness: Arc::default(),
            query_snippets: Arc::default(),
            focus_scores: Arc::default(),
            focus_words: Arc::default(),
            mcp_routes: Arc::default(),
            #[cfg(test)]
            evidence_hashes: Arc::default(),
            #[cfg(test)]
            live_path_checks: Arc::default(),
            #[cfg(test)]
            reference_scans: Arc::default(),
            file_stamps: Arc::new(RwLock::new(file_stamps)),
            overlay: Arc::new(RwLock::new(overlay)),
            memory_sources: Default::default(),
            _lifecycle_lock: lifecycle_lock,
        })
    }

    fn reindex_stale_index(repo_root: &Path, config: &IndexConfig) -> Result<()> {
        let state_dir = config.state_dir();
        let lifecycle_lock = Arc::new(Self::acquire_lifecycle_lock(config, true)?);
        if !state_dir.exists() {
            let indexer = Self::open_indexer(
                repo_root.to_path_buf(),
                config.clone(),
                false,
                Arc::clone(&lifecycle_lock),
            )?;
            indexer.reindex_all_blocking()?;
            return Ok(());
        }

        // Do not parse the stale index merely to acquire Tantivy's writer lock.
        // Corrupt or truncated metadata is precisely one of the states this path
        // must be able to quarantine and rebuild.
        let stale_directory = MmapDirectory::open(state_dir).map_err(|err| {
            AppError::new(
                ERR_STALE_INDEX,
                format!(
                    "cannot safely open stale index directory {} to verify its writer lock: {err}",
                    state_dir.display()
                ),
            )
        })?;
        let writer_lock = stale_directory
            .acquire_lock(&INDEX_WRITER_LOCK)
            .map_err(|err| {
                AppError::new(
                    ERR_BACKOFF_REQUIRED,
                    format!(
                        "stale index {} is still owned by another writer; retry after that process exits: {err}",
                        state_dir.display()
                    ),
                )
            })?;

        let quarantine = Self::stale_quarantine_path(state_dir);
        // Windows forbids renaming the parent while this lock handle is open.
        // The exclusive lifecycle lock outside the directory still guards writers.
        #[cfg(windows)]
        {
            drop(writer_lock);
            drop(stale_directory);
        }
        fs::rename(state_dir, &quarantine).map_err(|err| {
            let message = format!(
                "move stale index {} to quarantine {}: {err}",
                state_dir.display(),
                quarantine.display()
            );
            anyhow::Error::new(err).context(message)
        })?;
        #[cfg(not(windows))]
        {
            drop(writer_lock);
            drop(stale_directory);
        }

        let rebuild = (|| -> Result<()> {
            let indexer = Self::open_indexer(
                repo_root.to_path_buf(),
                config.clone(),
                false,
                Arc::clone(&lifecycle_lock),
            )?;
            indexer.reindex_all_blocking()?;
            Ok(())
        })();

        if let Err(err) = rebuild {
            if state_dir.exists() {
                let _ = Self::remove_dir_all_with_retries(state_dir);
            }
            if let Err(restore_err) = fs::rename(&quarantine, state_dir) {
                return Err(err).with_context(|| {
                    format!(
                        "stale index rebuild failed and rollback from {} also failed: {restore_err}",
                        quarantine.display()
                    )
                });
            }
            return Err(err).context("rebuild stale index");
        }

        if let Err(err) = Self::remove_dir_all_with_retries(&quarantine) {
            warn!(
                target: "docdexd",
                path = %quarantine.display(),
                error = ?err,
                "rebuilt stale index but could not remove quarantine directory"
            );
        }
        Ok(())
    }

    fn acquire_lifecycle_lock(config: &IndexConfig, exclusive: bool) -> Result<File> {
        let state_dir = config.state_dir();
        let parent = state_dir.parent().ok_or_else(|| {
            AppError::new(
                ERR_INTERNAL_ERROR,
                format!(
                    "index state directory has no parent: {}",
                    state_dir.display()
                ),
            )
        })?;
        fs::create_dir_all(parent).with_context(|| {
            format!(
                "create index lifecycle lock parent without changing its permissions: {}",
                parent.display()
            )
        })?;
        let lock_path = state_dir.with_extension("lifecycle.lock");
        let mut options = OpenOptions::new();
        options.create(true).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock_file = options
            .open(&lock_path)
            .with_context(|| format!("open index lifecycle lock {}", lock_path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let metadata = lock_file
                .metadata()
                .with_context(|| format!("inspect index lifecycle lock {}", lock_path.display()))?;
            if metadata.permissions().mode() & 0o777 != 0o600 {
                let mut permissions = metadata.permissions();
                permissions.set_mode(0o600);
                lock_file.set_permissions(permissions).with_context(|| {
                    format!("secure index lifecycle lock {}", lock_path.display())
                })?;
            }
        }
        let lock_result = if exclusive {
            FileExt::try_lock_exclusive(&lock_file)
        } else {
            FileExt::try_lock_shared(&lock_file)
        };
        lock_result.map_err(|err| {
            AppError::new(
                ERR_BACKOFF_REQUIRED,
                format!(
                    "index lifecycle is busy for {}; retry after the active open or migration completes: {err}",
                    state_dir.display()
                ),
            )
        })?;
        Ok(lock_file)
    }

    fn stale_quarantine_path(state_dir: &Path) -> PathBuf {
        let parent = state_dir.parent().unwrap_or_else(|| Path::new("."));
        let name = state_dir
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("index");
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        parent.join(format!(".{name}.stale-{}-{timestamp}", std::process::id()))
    }

    fn remove_dir_all_with_retries(path: &Path) -> io::Result<()> {
        const ATTEMPTS: usize = 5;
        for attempt in 0..ATTEMPTS {
            match fs::remove_dir_all(path) {
                Ok(()) => return Ok(()),
                Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(_) if attempt + 1 < ATTEMPTS => {
                    std::thread::sleep(Duration::from_millis(20 * (attempt as u64 + 1)));
                    if !path.exists() {
                        return Ok(());
                    }
                    if attempt + 2 == ATTEMPTS {
                        fs::remove_dir_all(path)?;
                    }
                }
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    pub fn ensure_indexed_blocking(&self) -> Result<bool> {
        // Only the writer can repair an interrupted publication. A reader
        // may still serve its committed snapshot with explicit partial status.
        if self.is_read_only() && self.index_ready() {
            self.generation();
            return Ok(false);
        }
        if self.index_ready_marker_exists() && !self.generation().partial {
            return Ok(false);
        }
        let _gate = self.indexing_gate.acquire()?;
        if self.index_ready_marker_exists() && !self.generation().partial {
            return Ok(false);
        }
        let _background = crate::resources::Background::enter();
        self.reindex_all_uncoordinated()?;
        Ok(true)
    }

    pub fn reindex_job_status(&self) -> Option<ReindexJobStatus> {
        self.reindex_job.lock().clone()
    }

    pub fn start_reindex_job(&self) -> Result<ReindexJobStatus> {
        let runtime = tokio::runtime::Handle::try_current()
            .context("asynchronous reindex requires a runtime")?;
        self.writer()?;
        let mut current = self.reindex_job.lock();
        if let Some(job) = current
            .as_ref()
            .filter(|job| matches!(job.status.as_str(), "queued" | "running"))
        {
            return Ok(job.clone());
        }
        let job = ReindexJobStatus {
            operation_id: uuid::Uuid::new_v4().to_string(),
            status: "queued".to_string(),
            started_at_epoch_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            finished_at_epoch_ms: None,
            processed_files: 0,
            error: None,
        };
        *current = Some(job.clone());
        drop(current);
        let indexer = self.clone();
        runtime.spawn(async move {
            if let Some(job) = indexer.reindex_job.lock().as_mut() {
                job.status = "running".to_string();
            }
            let result = indexer.reindex_all().await;
            if let Some(job) = indexer.reindex_job.lock().as_mut() {
                job.status = if result.is_ok() {
                    "completed"
                } else {
                    "failed"
                }
                .to_string();
                job.finished_at_epoch_ms = Some(
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis(),
                );
                job.error = result.err().map(|error| error.to_string());
            }
        });
        Ok(job)
    }

    pub async fn reindex_all(&self) -> Result<()> {
        if tokio::runtime::Handle::try_current().is_err() {
            return self.reindex_all_blocking();
        }
        let indexer = self.clone();
        tokio::task::spawn_blocking(move || indexer.reindex_all_blocking())
            .await
            .map_err(|err| anyhow!("indexing task aborted: {err}"))?
    }

    pub(crate) fn reindex_all_blocking(&self) -> Result<()> {
        let _gate = self.indexing_gate.acquire()?;
        let _background = crate::resources::Background::enter();
        self.reindex_all_uncoordinated()
    }

    fn reindex_all_uncoordinated(&self) -> Result<()> {
        let started_at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        let timer = std::time::Instant::now();
        let mut processed_files = 0;
        let result = self.reindex_all_contents(&mut processed_files);
        self.record_indexing_run(
            started_at,
            timer.elapsed().as_millis(),
            processed_files,
            &result,
        );
        result
    }

    fn reindex_all_contents(&self, processed_files: &mut u64) -> Result<()> {
        let _operation = crate::resources::Operation::enter(&self.repo_root, "full_reindex");
        self.begin_update(true)?;
        let writer_arc = self.writer()?;
        let mut writer = writer_arc.lock();
        writer.delete_all_documents()?;
        self.reset_symbols_store();
        let mut stamps = BTreeMap::new();
        let mut impact_edges: BTreeSet<ImpactGraphEdge> = BTreeSet::new();
        let mut impact_diagnostics: HashMap<String, crate::impact::ImpactDiagnostics> =
            HashMap::new();
        for entry in WalkDir::new(&self.repo_root)
            .into_iter()
            .filter_entry(|entry| {
                !entry.file_type().is_dir()
                    || crate::watcher::should_track_subtree(
                        entry.path(),
                        &self.repo_root,
                        &self.config,
                    )
            })
            .filter_map(|e| e.map_err(|_| self.generation.lock().partial = true).ok())
            .filter(|e| e.file_type().is_file())
        {
            let path = entry.path();
            let decision = decide_file(path, &self.repo_root, &self.config);
            if !decision.should_index() {
                continue;
            }
            let mut stamp = file_stamp(path)?;
            let ingest = self.add_document(&mut writer, path, fs::read_to_string(path))?;
            stamp.bind(&ingest, self.config.repo_encryption().is_enabled());
            stamps.insert(ingest.rel_path.clone(), stamp);
            *processed_files = stamps.len() as u64;
            self.maybe_update_symbols(&ingest);
            if let Some(job) = self.reindex_job.lock().as_mut() {
                if job.status == "running" {
                    job.processed_files = stamps.len() as u64;
                }
            }
            if self.symbols_store.is_some() {
                for edge in ingest.impact_edges {
                    impact_edges.insert(edge);
                }
                if let Some(diag) = ingest.impact_diagnostics {
                    impact_diagnostics.insert(ingest.rel_path.clone(), diag);
                }
            }
        }
        writer.commit()?;
        self.reader.reload()?;
        if self.symbols_store.is_some() {
            self.write_impact_graph(impact_edges.into_iter().collect(), impact_diagnostics)?;
        }
        *self.file_stamps.write() = Some(stamps);
        self.publish_generation(None)?;
        if let Err(err) = self.ensure_run_tests_config() {
            warn!(
                target: "docdexd",
                error = ?err,
                "run-tests config initialization failed"
            );
        }
        Ok(())
    }

    fn ensure_run_tests_config(&self) -> Result<()> {
        if matches!(
            std::env::var("DOCDEX_WORKSPACE_METADATA").ok().as_deref(),
            Some("0" | "false" | "off")
        ) {
            return Ok(());
        }
        let config_path = self.repo_root.join(RUN_TESTS_CONFIG_PATH);
        if config_path.exists() {
            return Ok(());
        }
        let (command, args) = Self::detect_run_tests_command(&self.repo_root)
            .unwrap_or_else(Self::fallback_run_tests_command);
        if let Some(parent) = config_path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create run-tests config dir {}", parent.display()))?;
        }
        let payload = serde_json::to_vec_pretty(&serde_json::json!({
            "command": command,
            "args": args,
            "env": {},
        }))?;
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&config_path)
        {
            Ok(mut file) => {
                file.write_all(&payload)?;
                file.write_all(b"\n")?;
                Ok(())
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(err) => Err(err.into()),
        }
    }

    fn detect_run_tests_command(repo_root: &Path) -> Option<(String, Vec<String>)> {
        if Self::has_repo_file(repo_root, "Cargo.toml") {
            return Some(("cargo".to_string(), vec!["test".to_string()]));
        }
        if Self::has_repo_file(repo_root, "go.mod") {
            return Some((
                "go".to_string(),
                vec!["test".to_string(), "./...".to_string()],
            ));
        }
        if Self::has_repo_file(repo_root, "package.json") {
            return Some(("npm".to_string(), vec!["test".to_string()]));
        }
        if Self::has_any_repo_file(
            repo_root,
            &[
                "pyproject.toml",
                "setup.cfg",
                "setup.py",
                "requirements.txt",
                "Pipfile",
            ],
        ) {
            return Some((
                "python".to_string(),
                vec!["-m".to_string(), "pytest".to_string()],
            ));
        }
        if Self::has_repo_file(repo_root, "pom.xml") {
            return Some(("mvn".to_string(), vec!["test".to_string()]));
        }
        if Self::has_any_repo_file(repo_root, &["build.gradle", "build.gradle.kts"]) {
            #[cfg(windows)]
            {
                if Self::has_repo_file(repo_root, "gradlew.bat") {
                    return Some(("gradlew.bat".to_string(), vec!["test".to_string()]));
                }
            }
            #[cfg(unix)]
            {
                if Self::has_repo_file(repo_root, "gradlew") {
                    return Some(("./gradlew".to_string(), vec!["test".to_string()]));
                }
            }
            return Some(("gradle".to_string(), vec!["test".to_string()]));
        }
        if Self::has_repo_file(repo_root, "Makefile") {
            return Some(("make".to_string(), vec!["test".to_string()]));
        }
        None
    }

    #[cfg(unix)]
    fn fallback_run_tests_command() -> (String, Vec<String>) {
        let script = "echo 'No test runner detected; update .docdex/run-tests.json' 1>&2; exit 1";
        ("sh".to_string(), vec!["-c".to_string(), script.to_string()])
    }

    #[cfg(windows)]
    fn fallback_run_tests_command() -> (String, Vec<String>) {
        let script = "echo No test runner detected; update .docdex\\run-tests.json & exit /b 1";
        (
            "cmd".to_string(),
            vec!["/c".to_string(), script.to_string()],
        )
    }

    fn has_repo_file(repo_root: &Path, name: &str) -> bool {
        repo_root.join(name).is_file()
    }

    fn has_any_repo_file(repo_root: &Path, names: &[&str]) -> bool {
        names.iter().any(|name| repo_root.join(name).is_file())
    }

    pub async fn ingest_file(&self, file: PathBuf) -> Result<FileDecision> {
        if tokio::runtime::Handle::try_current().is_err() {
            return self.ingest_file_blocking(file);
        }
        let indexer = self.clone();
        tokio::task::spawn_blocking(move || indexer.ingest_file_blocking(file))
            .await
            .map_err(|err| anyhow!("file ingestion task aborted: {err}"))?
    }

    pub(crate) fn ingest_file_blocking(&self, file: PathBuf) -> Result<FileDecision> {
        let _gate = self.indexing_gate.acquire()?;
        let _background = crate::resources::Background::enter();
        self.ingest_file_uncoordinated(file, true)
    }

    fn ingest_file_uncoordinated(&self, file: PathBuf, publish: bool) -> Result<FileDecision> {
        let _operation = crate::resources::Operation::enter(&self.repo_root, "incremental_index");
        let path = file.canonicalize().context("resolve file")?;
        let decision = decide_file(&path, &self.repo_root, &self.config);
        if !decision.should_index() {
            return Ok(decision);
        }
        let rel = self.rel_path(&path)?;
        let stamp = file_stamp(&path)?;
        if publish
            && self.indexed_stamp(&rel).is_some_and(|old| {
                old.matches_metadata(&stamp)
                    && (self.config.repo_encryption().is_enabled() || old.matches_content(&path))
            })
        {
            let _cached =
                crate::resources::Operation::enter(&self.repo_root, "unchanged_file_skipped");
            return Ok(decision);
        }
        let content = fs::read_to_string(&path)?;
        if publish {
            self.begin_update(false)?;
        }
        self.replace_document(&path, rel.clone(), stamp, content)?;
        if publish {
            self.publish_generation(Some(&[rel]))?;
        }
        Ok(decision)
    }

    fn replace_document(
        &self,
        path: &Path,
        rel: String,
        mut stamp: FileStamp,
        content: String,
    ) -> Result<()> {
        let writer_arc = self.writer()?;
        let mut writer = writer_arc.lock();
        // A table's header and all its rows share one physical path.
        let term = Term::from_field_text(self.path_field, &rel);
        writer.delete_term(term);
        let ingest = self.add_document(&mut writer, path, Ok(content))?;
        stamp.bind(&ingest, self.config.repo_encryption().is_enabled());
        self.maybe_update_symbols(&ingest);
        writer.commit()?;
        self.reader.reload()?;
        if self.symbols_store.is_some() {
            self.update_impact_graph_for_file(
                &rel,
                &ingest.impact_edges,
                ingest.impact_diagnostics,
            )?;
        }
        if let Some(stamps) = self.file_stamps.write().as_mut() {
            stamps.insert(rel, stamp);
        }
        Ok(())
    }

    pub async fn delete_file(&self, file: PathBuf) -> Result<()> {
        if tokio::runtime::Handle::try_current().is_err() {
            return self.delete_file_blocking(file);
        }
        let indexer = self.clone();
        tokio::task::spawn_blocking(move || indexer.delete_file_blocking(file))
            .await
            .map_err(|err| anyhow!("file deletion task aborted: {err}"))?
    }

    pub(crate) fn delete_file_blocking(&self, file: PathBuf) -> Result<()> {
        let _gate = self.indexing_gate.acquire()?;
        let _background = crate::resources::Background::enter();
        self.delete_file_uncoordinated(file, true)
    }

    fn delete_file_uncoordinated(&self, file: PathBuf, publish: bool) -> Result<()> {
        let _operation = crate::resources::Operation::enter(&self.repo_root, "incremental_delete");
        let rel = match self.rel_path(&file) {
            Ok(rel) => rel,
            Err(_) => return Ok(()),
        };
        if publish {
            self.begin_update(false)?;
        }
        let writer_arc = self.writer()?;
        let mut writer = writer_arc.lock();
        let term = Term::from_field_text(self.path_field, &rel);
        writer.delete_term(term);
        writer.commit()?;
        self.reader.reload()?;
        self.delete_symbols_record(&rel);
        if self.symbols_store.is_some() {
            self.remove_impact_edges_for_file(&rel)?;
        }
        if let Some(stamps) = self.file_stamps.write().as_mut() {
            stamps.remove(&rel);
        }
        if publish {
            self.publish_generation(Some(&[rel]))?;
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Hit>> {
        let (hits, _meta) = self.search_with_query_meta(query, limit)?;
        Ok(hits)
    }

    // A persisted lexical or structural index can predate the current exclusions.
    // Encrypted snapshots remain searchable without a plaintext source file.
    fn search_hit_allowed(&self, rel_path: &str) -> bool {
        self.search_path(rel_path)
            .is_some_and(|path| self.live_path_allowed(&path))
    }

    fn search_path(&self, rel_path: &str) -> Option<PathBuf> {
        if !is_safe_rel_path(rel_path) {
            return None;
        }
        let relative = Path::new(rel_path);
        let path = self.repo_root.join(relative);
        if path.starts_with(&self.canonical_state_dir)
            || !file_path_policy(&path, relative, &self.config).should_index()
        {
            return None;
        }
        Some(path)
    }

    fn live_path_allowed(&self, path: &Path) -> bool {
        // Never consult the current source for an encrypted snapshot.
        if self.config.repo_encryption().is_enabled() {
            return true;
        }
        #[cfg(test)]
        self.live_path_checks
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Ok(resolved) = path.canonicalize() else {
            return false;
        };
        let Ok(target) = resolved.strip_prefix(&self.repo_root) else {
            return false;
        };
        !resolved.starts_with(&self.canonical_state_dir)
            && (resolved == path
                || file_path_policy(&resolved, target, &self.config).should_index())
            && resolved.is_file()
    }

    fn searchable_fields(&self) -> Result<Vec<tantivy::schema::Field>> {
        if !self.config.repo_encryption().is_enabled() {
            return Ok(vec![self.body_field, self.summary_field, self.path_field]);
        }
        let _key = self.config.repo_encryption().require_key()?;
        if !self.config.repo_encryption().plaintext_term_index_enabled {
            return Err(AppError::new(
                ERR_REPO_ENCRYPTION_UNSUPPORTED,
                "repository encryption search is disabled because plaintext term indexing is disabled",
            )
            .into());
        }
        let Some(body_index_field) = self.body_index_field else {
            return Err(stale_index_error(self.config.state_dir(), Some(&self.repo_root)).into());
        };
        let Some(summary_index_field) = self.summary_index_field else {
            return Err(stale_index_error(self.config.state_dir(), Some(&self.repo_root)).into());
        };
        Ok(vec![body_index_field, summary_index_field, self.path_field])
    }

    pub fn search_with_query_meta(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<(Vec<Hit>, SearchQueryMeta)> {
        self.search_with_refill(query, limit, limit)
    }

    pub(crate) fn search_with_refill(
        &self,
        query: &str,
        limit: usize,
        refill_limit: usize,
    ) -> Result<(Vec<Hit>, SearchQueryMeta)> {
        let _operation = crate::resources::Operation::enter(&self.repo_root, "search");
        let ((mut hits, mut meta), generation) = self.observe_generation(|| {
            let mode = generated::Mode::configured();
            if mode == generated::Mode::Focused && refill_limit > limit && limit > 0 {
                return self.lexical_search(
                    &self.reader.searcher(),
                    query,
                    limit,
                    mode,
                    LexicalPass::Initial(refill_limit),
                );
            }
            let initial = self.search_with_mode(query, limit, mode)?;
            if initial.0.len() >= limit || refill_limit <= limit {
                return Ok(initial);
            }
            let _refill = crate::search::timing::phase("lexical_refill");
            match self.search_with_mode(query, refill_limit, mode) {
                Ok(refilled) => Ok(refilled),
                Err(err) => {
                    warn!(target: "docdexd", error = ?err, requested_limit = limit, refill_limit,
                        "bounded repo search refill failed; returning the initial page");
                    Ok(initial)
                }
            }
        })?;
        for hit in &mut hits {
            hit.content_verification = hit.content_verification.with_generation(&generation);
        }
        meta.generation = Some(generation);
        Ok((hits, meta))
    }

    fn search_with_mode(
        &self,
        query: &str,
        limit: usize,
        mode: generated::Mode,
    ) -> Result<(Vec<Hit>, SearchQueryMeta)> {
        let searcher = self.reader.searcher();
        if mode != generated::Mode::Shadow {
            return self.lexical_search(&searcher, query, limit, mode, LexicalPass::Regular);
        }
        let started = Instant::now();
        let result = self.lexical_search(
            &searcher,
            query,
            limit,
            generated::Mode::Off,
            LexicalPass::Regular,
        )?;
        let legacy_elapsed_us = started.elapsed().as_micros() as u64;
        // A failed experiment must never suppress the original response.
        let started = Instant::now();
        let verified: std::collections::HashSet<_> =
            result.0.iter().map(|h| h.doc_id.as_str()).collect();
        let candidate = self.lexical_search(
            &searcher,
            query,
            limit,
            generated::Mode::On,
            LexicalPass::Shadow(&verified),
        );
        let generated_elapsed_us = started.elapsed().as_micros() as u64;
        match candidate {
            Ok((candidate, _)) => {
                let changed = result
                    .0
                    .iter()
                    .map(|h| &h.doc_id)
                    .ne(candidate.iter().map(|h| &h.doc_id));
                debug!(target: "docdexd", changed, legacy_elapsed_us, generated_elapsed_us,
                    "generated ranking shadow comparison");
            }
            Err(_) => warn!(target: "docdexd", legacy_elapsed_us, generated_elapsed_us,
                "generated ranking shadow comparison failed"),
        }
        Ok(result)
    }

    fn lexical_search(
        &self,
        searcher: &tantivy::Searcher,
        query: &str,
        limit: usize,
        mode: generated::Mode,
        pass: LexicalPass<'_>,
    ) -> Result<(Vec<Hit>, SearchQueryMeta)> {
        let shadow_verified = match &pass {
            LexicalPass::Shadow(verified) => Some(*verified),
            _ => None,
        };
        let rerank = mode != generated::Mode::Off;
        let prepare = crate::search::timing::phase("lexical_prepare");
        let raw = query.trim();
        if raw.is_empty() {
            return Err(SearchError::InvalidQuery {
                reason: "query must not be empty".to_string(),
            }
            .into());
        }
        // Tantivy's query parser accepts some operator-only inputs (e.g. "!!!") that contain
        // no searchable terms. Enforce a strict "must contain at least one term" rule for
        // determinism and predictable validation behavior.
        if sanitize_query(raw).trim().is_empty() {
            return Err(SearchError::InvalidQuery {
                reason: "query contains no searchable terms".to_string(),
            }
            .into());
        }
        let parser = QueryParser::for_index(&self.index, self.searchable_fields()?);
        let (tantivy_query, mut query_meta) = match parser.parse_query(raw) {
            Ok(q) => (
                q,
                SearchQueryMeta {
                    raw: raw.to_string(),
                    effective: raw.to_string(),
                    rewrite: QueryRewrite::None,
                    intent: intent::classify(raw).0,
                    generation: None,
                    freshness: None,
                    omissions: Default::default(),
                },
            ),
            Err(err) => {
                let sanitized = sanitize_query(raw);
                if sanitized.trim().is_empty() {
                    return Err(SearchError::InvalidQuery {
                        reason: "query contains no searchable terms".to_string(),
                    }
                    .into());
                }
                match parser.parse_query(&sanitized) {
                    Ok(q) => (
                        q,
                        SearchQueryMeta {
                            raw: raw.to_string(),
                            effective: sanitized.clone(),
                            rewrite: QueryRewrite::Sanitized,
                            intent: intent::classify(raw).0,
                            generation: None,
                            freshness: None,
                            omissions: Default::default(),
                        },
                    ),
                    Err(err2) => {
                        return Err(SearchError::InvalidQuery {
                            reason: format!(
                                "query parse failed: {err}; sanitized parse failed: {err2}"
                            ),
                        }
                        .into());
                    }
                }
            }
        };
        // Only the original parsed query can prove that each required clause matched.
        let is_conjunction = matches!(query_meta.rewrite, QueryRewrite::None)
            && is_conjunctive_query(&parser, raw, tantivy_query.as_ref());
        if limit == 0 {
            return Ok((Vec::new(), query_meta));
        }
        let (kind, normalized) = intent::classify(raw);
        let focused =
            mode == generated::Mode::Focused && !self.config.repo_encryption().is_enabled();
        let type_hint = if focused && matches!(query_meta.rewrite, QueryRewrite::None) {
            focus::type_hint(kind, raw)
        } else {
            None
        };
        let window = if type_hint.is_some() {
            // Even a single requested hit should see the normal top-ten
            // candidate window when looking for a declaration.
            generated::window(limit.max(10))
        } else if rerank {
            generated::window(limit)
        } else {
            limit
        };
        let collect = window.saturating_add(usize::from(rerank));
        drop(prepare);
        let tantivy = crate::search::timing::phase("tantivy_collect");
        let mut top_docs = searcher.search(&tantivy_query, &TopDocs::with_limit(collect))?;
        drop(tantivy);
        let candidates = crate::search::timing::phase("lexical_candidates");
        let truncated = top_docs.len() > window;
        query_meta.omit("window_overflow_observed", usize::from(truncated));
        top_docs.truncate(window);
        let top_score = top_docs.first().map_or(0.0, |(score, _)| *score);
        let focus = if focused && kind == "description" {
            focus::Focus::parse(raw)
        } else {
            None
        };
        let focus_scores = focus.as_ref().map(|plan| {
            let scores = self
                .focus_scores
                .for_query(searcher.generation().generation_id(), raw);
            (plan, scores)
        });
        let original_len = top_docs.len();
        let phrase = focus
            .as_ref()
            .and_then(|plan| plan.question_name.as_deref())
            .unwrap_or(raw);
        let keywords = if focused
            && kind == "description"
            && !is_conjunction
            && matches!(query_meta.rewrite, QueryRewrite::None)
        {
            focus::Keywords::parse(raw)
        } else {
            None
        };
        let mut collected = FocusProbes::default();
        let probes = if let LexicalPass::Refill(_, probes) = pass {
            probes
        } else {
            if let Some(plan) = &focus {
                let pair = plan.pair();
                for terms in std::iter::once(&pair).chain(plan.subject_pair.as_ref()) {
                    let pair = parser.parse_query(terms)?;
                    for (_, addr) in searcher.search(&pair, &TopDocs::with_limit(32))? {
                        collected.pairs.push(addr);
                    }
                }
            }
            if focused
                && matches!(kind, "description" | "error")
                && matches!(query_meta.rewrite, QueryRewrite::None)
                && !is_conjunction
            {
                if let Some(name) = focus::compact_term(phrase) {
                    let lookup = tantivy::query::TermQuery::new(
                        Term::from_field_text(self.body_field, &name),
                        tantivy::schema::IndexRecordOption::Basic,
                    );
                    // The default tokenizer splits underscores. Adjacency nominates
                    // candidates only, the stored declaration must still match.
                    let tokens = phrase
                        .split_ascii_whitespace()
                        .map(|w| Term::from_field_text(self.body_field, &w.to_ascii_lowercase()))
                        .collect();
                    let adjacent = tantivy::query::PhraseQuery::new(tokens);
                    for query in [&lookup as &dyn tantivy::query::Query, &adjacent] {
                        for (_, addr) in searcher.search(query, &TopDocs::with_limit(16))? {
                            collected.compact.push(addr);
                        }
                    }
                }
            }
            if let Some(hints) = &keywords {
                let mut nominate = |q: &dyn Query, cap| -> Result<bool> {
                    let docs = searcher.search(q, &TopDocs::with_limit(cap))?;
                    let full = docs.len() == cap;
                    collected
                        .keywords
                        .extend(docs.into_iter().map(|(_, addr)| addr));
                    Ok(full)
                };
                for name in hints.names.iter().take(2) {
                    let mut terms: Vec<_> = name
                        .split('_')
                        .filter(|w| !w.is_empty())
                        .map(|w| Term::from_field_text(self.body_field, &w.to_ascii_lowercase()))
                        .collect();
                    let full = if terms.len() > 1 {
                        nominate(&tantivy::query::PhraseQuery::new(terms.clone()), 16)?
                    } else {
                        nominate(
                            &tantivy::query::TermQuery::new(
                                terms[0].clone(),
                                tantivy::schema::IndexRecordOption::Basic,
                            ),
                            16,
                        )?
                    };
                    // Frequent calls can crowd out a definition. A declaration
                    // probe still has to pass the exact name and line checks.
                    if full {
                        terms.insert(0, Term::from_field_text(self.body_field, "fn"));
                        nominate(&tantivy::query::PhraseQuery::new(terms), 8)?;
                    }
                }
                if hints.names.is_empty() {
                    // Paths are indexed as whole strings. Bound both the manifest
                    // scan and exact probes, and release the lock before I/O.
                    let mut buckets: [Vec<String>; 4] = Default::default();
                    if let Some(files) = self.file_stamps.read().as_ref() {
                        for path in files.keys().take(8192) {
                            let priority = hints.priority(path);
                            if priority > 0 {
                                let bucket = &mut buckets[priority as usize - 1];
                                if bucket.len() < 12 {
                                    bucket.push(path.clone());
                                }
                            }
                        }
                    }
                    for path in buckets.into_iter().rev().flatten().take(24) {
                        let term = Term::from_field_text(self.doc_id_field, &path);
                        nominate(
                            &tantivy::query::TermQuery::new(
                                term,
                                tantivy::schema::IndexRecordOption::Basic,
                            ),
                            1,
                        )?;
                    }
                }
            }
            &collected
        };
        // Recompute nomination boundaries against each BM25 window. No
        // secondary score is comparable to the original BM25 scores.
        let mut merge = |docs: &[DocAddress]| {
            let start = top_docs.len();
            for &addr in docs {
                if !top_docs.iter().any(|(_, doc)| *doc == addr) {
                    top_docs.push((0.0, addr));
                }
            }
            start
        };
        merge(&probes.pairs);
        let compact_start = merge(&probes.compact);
        let keyword_start = merge(&probes.keywords);
        let alias = if rerank && kind == "path" && self.indexed_stamp(&normalized).is_none() {
            self.local_alias(&normalized)
        } else {
            None
        };
        let exact = if !rerank {
            raw
        } else {
            alias.as_deref().unwrap_or(&normalized)
        };
        // Use the same index snapshot and never synthesize a hit from disk.
        let mut injected_path_match = None;
        if rerank && (exact.contains('/') || exact.contains('.')) && is_safe_rel_path(exact) {
            let term = Term::from_field_text(self.doc_id_field, exact);
            let lookup =
                tantivy::query::TermQuery::new(term, tantivy::schema::IndexRecordOption::Basic);
            if let Some((_, addr)) = searcher.search(&lookup, &TopDocs::with_limit(1))?.pop() {
                if !top_docs.iter().any(|(_, doc)| *doc == addr) {
                    top_docs.push((0.0, addr));
                    injected_path_match = Some(addr);
                }
            }
        }
        let mut evidence = HashMap::new();
        let mut candidate_bytes = 0usize;
        let mut addresses = HashMap::new();
        let encrypted = self.config.repo_encryption().is_enabled();
        let mut results = Vec::with_capacity(top_docs.len());
        enum Candidate {
            Skip(usize),
            Ineligible,
            Unsupported(usize, String),
            Match(Hit, Option<generated::Evidence>, usize, Option<usize>),
        }
        let rejected = match &pass {
            LexicalPass::Refill(rejected, _) => Some(*rejected),
            _ => None,
        };
        let evaluate =
            |(position, &(mut score, addr)): (usize, &(f32, DocAddress))| -> Result<Candidate> {
                if let Some((bytes, path)) = rejected.and_then(|map| map.get(&addr)) {
                    return Ok(Candidate::Unsupported(*bytes, path.clone()));
                }
                // A compact nomination or a probe-only position can change
                // how a score miss is handled. Only reuse ordinary rejections
                // for this exact query on the same reader generation.
                let ordinary = position < compact_start && !probes.compact.contains(&addr);
                if ordinary {
                    if let Some((bytes, path)) = focus_scores
                        .as_ref()
                        .and_then(|(_, scores)| scores.rejection(addr))
                    {
                        return Ok(if self.search_path(&path).is_some() {
                            Candidate::Unsupported(bytes, path)
                        } else {
                            Candidate::Ineligible
                        });
                    }
                }
                let retrieved = match searcher.doc(addr) {
                    Ok(doc) => doc,
                    Err(err) => {
                        warn!(
                            target: "docdexd",
                            error = ?err,
                            ?addr,
                            "failed to load search hit; skipping"
                        );
                        return Ok(Candidate::Skip(0));
                    }
                };
                let doc_id = retrieved
                    .get_first(self.doc_id_field)
                    .and_then(|v| v.as_text().map(|s| s.to_string()))
                    .unwrap_or_default();
                let rel_path = retrieved
                    .get_first(self.path_field)
                    .and_then(|v| v.as_text().map(|s| s.to_string()))
                    .unwrap_or_default();
                let Some(source) = self.search_path(&rel_path) else {
                    return Ok(Candidate::Ineligible);
                };
                // Description support depends only on the pinned document.
                // Check the live target once it can actually enter ranking.
                if focus_scores.is_none() && !self.live_path_allowed(&source) {
                    return Ok(Candidate::Ineligible);
                }
                let kind = self.document_kind_from_doc(&retrieved, &rel_path);
                let mut type_match = false;
                let mut declaration_line = None;
                let mut keyword_signal = None;
                let mut bytes = 0;
                let mut info = None;
                if rerank {
                    let body_text = self.document_body_text(&retrieved, &rel_path)?;
                    bytes = body_text.len();
                    if let Some(hints) = &keywords {
                        if kind == DocumentKind::Code {
                            declaration_line = hints.named_line(&body_text);
                        }
                        if declaration_line.is_some() {
                            keyword_signal = Some(KEYWORD_NAME);
                        } else if doc_id == rel_path && hints.supports(&rel_path, &body_text, kind)
                        {
                            keyword_signal = Some(KEYWORD_PATH);
                        } else if position >= keyword_start {
                            return Ok(Candidate::Skip(bytes));
                        }
                    }
                    if probes.compact.contains(&addr) {
                        if kind == DocumentKind::Code && declaration_line.is_none() {
                            declaration_line = focus::declaration_line(&body_text, phrase);
                            if declaration_line.is_some() {
                                keyword_signal = None;
                            }
                        }
                        if position >= compact_start && declaration_line.is_none() {
                            return Ok(Candidate::Skip(bytes));
                        }
                    }
                    if let Some((plan, scores)) = &focus_scores {
                        let weight = scores.get_or_compute(addr, || {
                            let words = focus::WordCache::for_body(
                                &self.focus_words,
                                (searcher.generation().generation_id(), addr),
                                &body_text,
                            );
                            plan.score_body(&rel_path, &body_text, kind, words.as_deref())
                        });
                        if let Some(weight) = weight {
                            score = weight * 3.0 + score * 0.1;
                        } else if declaration_line.is_none() && keyword_signal.is_none() {
                            if ordinary {
                                scores.remember_rejection(addr, bytes, &rel_path);
                            }
                            return Ok(Candidate::Unsupported(bytes, rel_path));
                        }
                        if !self.live_path_allowed(&source) {
                            return Ok(Candidate::Ineligible);
                        }
                    } else if kind == DocumentKind::Code
                        && type_hint
                            .as_deref()
                            .is_some_and(|name| focus::declares_type(&body_text, name))
                    {
                        // Lift definitions above uses on this query's own BM25
                        // scale, retaining lexical order among definitions.
                        score += top_score;
                        type_match = true;
                    }
                    if declaration_line.is_some() && keyword_signal.is_none() {
                        // A standalone compact lookup can have no original BM25 hit.
                        score += top_score + 1.0;
                    }
                    info = Some(generated::Evidence::new(
                        &rel_path,
                        &body_text,
                        // A file digest cannot identify the contents of a single row.
                        (doc_id == rel_path)
                            .then(|| self.indexed_stamp(&rel_path))
                            .flatten()
                            .and_then(|s| s.digest),
                    ));
                }
                let path = rel_path.clone();
                let summary = if shadow_verified.is_some() {
                    String::new()
                } else {
                    self.document_summary_text(&retrieved, &rel_path)?
                };
                let doc_type = document_type_for_path(&rel_path, kind);
                let token_estimate = retrieved
                    .get_first(self.token_field)
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let score_breakdown = Some(build_hit_score_breakdown(score, 0.0, 0.0));
                let provenance = Some(build_hit_provenance(&doc_id, &rel_path, &path, None, None));
                let mut signals = vec!["bm25_query_match".to_string()];
                if let Some(signal) = keyword_signal {
                    if position >= keyword_start {
                        signals.clear();
                    }
                    signals.push(signal.into());
                } else if declaration_line.is_some() {
                    if position >= compact_start {
                        signals.clear();
                    }
                    signals.push(COMPACT_DECLARATION.into());
                }
                if type_match {
                    signals.push("lexical_type_declaration".into());
                }
                if focus.is_some() && position < keyword_start {
                    if (original_len..compact_start).contains(&position) {
                        signals[0] = "normalized_pair_match".into();
                    }
                    signals.push("focused_query_match".into());
                }
                let retrieval_explanation =
                    Some(build_retrieval_explanation(String::new(), signals));
                let hit = Hit {
                    content_verification: ContentVerification::default(),
                    doc_id,
                    rel_path,
                    path,
                    kind,
                    doc_type,
                    score,
                    summary,
                    snippet: String::new(),
                    token_estimate,
                    snippet_origin: None,
                    snippet_truncated: None,
                    line_start: None,
                    line_end: None,
                    score_breakdown,
                    provenance,
                    retrieval_explanation,
                };
                Ok(Candidate::Match(hit, info, bytes, declaration_line))
            };
        // Indexed parallel iteration preserves the lexical order. Merge only
        // lightweight results here, never retain a window of stored bodies.
        let evaluated: Box<dyn Iterator<Item = Result<Candidate>> + '_> = if let Some(pool) =
            (focused && top_docs.len() >= 16)
                .then(candidate_pool)
                .flatten()
        {
            let items = evaluate_window(pool, &top_docs, evaluate);
            Box::new(items.into_iter())
        } else {
            Box::new(top_docs.iter().enumerate().map(evaluate))
        };
        let mut unsupported = HashMap::new();
        for (&(_, addr), item) in top_docs.iter().zip(evaluated) {
            let bytes = match item? {
                Candidate::Skip(bytes) => bytes,
                Candidate::Ineligible => {
                    query_meta.omit("ineligible", 1);
                    continue;
                }
                Candidate::Unsupported(bytes, path) => {
                    unsupported.insert(addr, (bytes, path));
                    bytes
                }
                Candidate::Match(hit, info, bytes, line) => {
                    if let Some(info) = info {
                        evidence.insert(hit.doc_id.clone(), info);
                    }
                    if shadow_verified.is_none() {
                        addresses.insert(hit.doc_id.clone(), (addr, line));
                    }
                    results.push(hit);
                    bytes
                }
            };
            candidate_bytes = candidate_bytes.saturating_add(bytes);
        }
        drop(candidates);
        // Ranking and verification can only shorten this page. If it is
        // already short, try the wider window before materializing winners.
        // Only Initial can refill, and the original candidates remain intact
        // for fallback on a failed second search.
        let refill = || {
            let LexicalPass::Initial(refill_limit) = pass else {
                return None;
            };
            let _refill = crate::search::timing::phase("lexical_refill");
            self.lexical_search(
                searcher,
                query,
                refill_limit,
                mode,
                LexicalPass::Refill(&unsupported, probes),
            )
            .map_err(|err| {
                warn!(target: "docdexd", error = ?err, requested_limit = limit, refill_limit,
                    "bounded repo search refill failed; returning the initial page");
            })
            .ok()
        };
        let initially_short = results.len() < limit;
        if initially_short && truncated {
            if let Some(page) = refill() {
                return Ok(page);
            }
        }
        let ranking = crate::search::timing::phase("lexical_candidates");
        sort_hits_deterministically(&mut results);
        // Bring corroborated candidates into contention without displacing
        // the strongest lexical matches. Origin and duplicate penalties still
        // apply to every candidate, including the additional probes.
        if let Some(hints) = keywords.as_ref().filter(|_| results.len() > 5) {
            let floor = results[5].score;
            let step = ((results[4].score - floor) / 5.0).max(f32::EPSILON * floor);
            for hit in &mut results[5..] {
                if hit.keyword_match() {
                    let priority: u8 = match hints.priority(&hit.rel_path) {
                        // Single-directory matches require a compound
                        // declaration. Prefer those to paths alone.
                        1 if hints.names.is_empty() => 1,
                        3 if hints.names.is_empty() => 3,
                        _ => 4,
                    };
                    hit.score = hit.score.max(floor + step * f32::from(priority));
                }
            }
            sort_hits_deterministically(&mut results);
        }
        annotate_hits(&mut results);
        if rerank {
            generated::rank(&mut results, evidence, exact, truncated, candidate_bytes);
            if let Some(explanation) = results
                .iter_mut()
                .find(|h| h.rel_path == exact)
                .and_then(|hit| hit.retrieval_explanation.as_mut())
            {
                if kind == "trace" || alias.is_some() {
                    explanation.signals.retain(|s| s != "exact_indexed_path");
                    explanation.signals.push(
                        if kind == "trace" {
                            "trace_location"
                        } else {
                            "manifest_alias"
                        }
                        .into(),
                    );
                }
            }
            query_meta.omit("lexical_cutoff", results.len().saturating_sub(limit));
            results.truncate(limit);
            annotate_hits(&mut results);
        }
        let count = results.len();
        drop(ranking);
        let verification = crate::search::timing::phase("verify_content");
        // The discarded shadow pass compares IDs on the same searcher.
        // Reuse the first pass's checks and verify only new winners.
        if let Some(verified) = shadow_verified {
            results.retain(|hit| {
                verified.contains(hit.doc_id.as_str()) || self.evidence_current(&hit.rel_path)
            });
            return Ok((results, query_meta));
        }
        let mut verified_paths = HashMap::new();
        results.retain_mut(|hit| {
            let Some(verification) = *verified_paths
                .entry(hit.rel_path.clone())
                .or_insert_with(|| self.verify_evidence(&hit.rel_path))
            else {
                return false;
            };
            hit.content_verification = verification;
            true
        });
        query_meta.omit("stale_content", count - results.len());
        drop(verification);
        // A full first page can also become short after rejecting stale hits.
        if !initially_short
            && results.len() < limit
            && (truncated || query_meta.omissions.contains_key("lexical_cutoff"))
        {
            if let Some(page) = refill() {
                return Ok(page);
            }
        }
        // An empty page suppresses structural fallback only if at least
        // one live candidate failed the support test. Missing files alone
        // must never suppress it. Keep long negative scans on the same pool.
        if !unsupported.is_empty() {
            let reason = if !results.is_empty() || self.has_live_rejection(&unsupported) {
                "insufficient_term_support"
            } else {
                "ineligible"
            };
            query_meta.omit(reason, unsupported.len());
        }
        let _snippets = crate::search::timing::phase("snippets");
        let snippet_generator = if results.is_empty() {
            None
        } else {
            self.make_snippet_generator(searcher, tantivy_query.as_ref())
        };
        let identifier = if focused && matches!(query_meta.rewrite, QueryRewrite::None) {
            focus::identifier_hint(kind, raw)
        } else {
            None
        };
        let mut document_lookup = if results.is_empty() {
            None
        } else {
            self.document_lookup()
        };
        let render = |hit: &mut Hit| -> Result<()> {
            let (address, declaration_line) = addresses[&hit.doc_id];
            let retrieved = searcher.doc(address)?;
            let rel_path = &hit.rel_path;
            let body_text = self.document_body_text(&retrieved, rel_path)?;
            let summary = &hit.summary;
            // A dense cluster of common words can push the actual declaration
            // out of a bounded snippet. Anchor only verified code on this reader.
            let declaration = declaration_line
                .and_then(|line| body_text.lines().nth(line).map(|text| (line, text)))
                .or_else(|| {
                    let name = identifier?;
                    if hit.kind != DocumentKind::Code
                        || hit.content_verification != ContentVerification::Verified
                    {
                        return None;
                    }
                    focus::identifier_line(&body_text, name)
                });
            let (snippet, snippet_origin, snippet_truncated, line_start, line_end) =
                if let Some((line, text)) = declaration {
                    Some((text.to_owned(), SearchSnippetOrigin::Query, false, Some(line + 1), Some(line + 1)))
                } else if encrypted {
                    line_safe_snippet_for_query(&body_text, raw, MAX_SNIPPET_CHARS).map(
                        |(text, snippet_truncated, start_line, end_line)| {
                            (
                                text,
                                SearchSnippetOrigin::Query,
                                snippet_truncated,
                                Some(start_line),
                                Some(end_line),
                            )
                        },
                    )
                } else {
                    snippet_generator.as_ref().and_then(|gen| {
                        // The file has already passed this request's evidence check.
                        // Reuse only fragments computed from this immutable reader snapshot.
                        self.query_snippets
                            .get_or_compute(searcher.generation().generation_id(), address, raw, || {
                                let snippet = if retrieved.get_all(self.body_field).nth(1).is_none() {
                                    gen.snippet(&body_text)
                                } else {
                                    gen.snippet_from_doc(&retrieved)
                                };
                                let fragment = snippet.fragment().trim();
                                if fragment.is_empty() {
                                    return None;
                                }
                                let inferred_truncated =
                                    fragment.chars().count() >= MAX_SNIPPET_CHARS.saturating_sub(1);
                                line_safe_snippet_for_fragment(&body_text, fragment, MAX_SNIPPET_CHARS)
                                    .map(|(text, truncated, start, end)| {
                                        (text, truncated || inferred_truncated, start, end)
                                    })
                            })
                            .map(|(text, truncated, start, end)| {
                                (text, SearchSnippetOrigin::Query, truncated, Some(start), Some(end))
                            })
                    })
                }
                .or_else(|| {
                    if encrypted {
                        line_safe_snippet_preview_from_text(&body_text, MAX_SNIPPET_CHARS).map(
                            |(text, truncated, start_line, end_line)| {
                                (
                                    text,
                                    SearchSnippetOrigin::Preview,
                                    truncated,
                                    Some(start_line),
                                    Some(end_line),
                                )
                            },
                        )
                    } else if hit.content_verification == ContentVerification::Verified {
                        preview_snippet_from_indexed_body(&body_text, FALLBACK_PREVIEW_LINES).map(
                            |(text, truncated, start_line, end_line)| {
                                (text, SearchSnippetOrigin::Preview, truncated, Some(start_line), Some(end_line))
                            },
                        )
                    } else {
                        match self.preview_snippet(rel_path, FALLBACK_PREVIEW_LINES) {
                            Ok(Some((text, truncated, start_line, end_line))) => {
                                Some((
                                    text,
                                    SearchSnippetOrigin::Preview,
                                    truncated,
                                    Some(start_line),
                                    Some(end_line),
                                ))
                            }
                            Ok(None) => None,
                            Err(err) => {
                                warn!(target: "docdexd", error = ?err, %rel_path, "failed to build fallback snippet");
                                None
                            }
                        }
                    }
                })
                .unwrap_or_else(|| {
                    (
                        summary.clone(),
                        SearchSnippetOrigin::Summary,
                        false,
                        None,
                        None,
                    )
                });
            let snippet_signal = match snippet_origin {
                SearchSnippetOrigin::Query => "query_snippet",
                SearchSnippetOrigin::Preview => "preview_snippet",
                SearchSnippetOrigin::Summary => "summary_fallback",
            };

            hit.snippet = snippet;
            hit.snippet_origin = Some(snippet_origin);
            hit.snippet_truncated = Some(snippet_truncated);
            hit.line_start = line_start;
            hit.line_end = line_end;
            let mut provenance =
                build_hit_provenance(&hit.doc_id, rel_path, &hit.path, line_start, line_end);
            provenance.initial_rank = hit.provenance.as_ref().and_then(|p| p.initial_rank);
            hit.provenance = Some(provenance);
            if let Some(explanation) = &mut hit.retrieval_explanation {
                explanation.summary =
                    format!("Ranked by lexical query relevance ({snippet_signal}).");
                explanation.signals.insert(1, snippet_signal.to_string());
            }
            Ok(())
        };
        // A refill can materialize many independent fragments. Share the
        // existing worker budget and attach relationships in rank order.
        // Table rows share headers and keep the serial path.
        let parallel = focused
            && matches!(pass, LexicalPass::Refill(..))
            && results.len() >= 2
            && results.iter().all(|hit| {
                hit.content_verification == ContentVerification::Verified
                    && table::Row::from_id(&hit.doc_id, &hit.rel_path).is_none()
            });
        if let Some(pool) = parallel.then(candidate_pool).flatten() {
            use rayon::prelude::*;
            pool.install(|| results.par_iter_mut().try_for_each(render))?;
            if let Some(lookup) = &mut document_lookup {
                for hit in &mut results {
                    lookup.attach(hit, None);
                }
            }
        } else {
            let mut table_headers = HashMap::new();
            for hit in &mut results {
                let rel_path = &hit.rel_path;
                if let Some(row) = table::Row::from_id(&hit.doc_id, rel_path) {
                    let address = addresses[&hit.doc_id].0;
                    let retrieved = searcher.doc(address)?;
                    let body_text = self.document_body_text(&retrieved, rel_path)?;
                    let headers = match table_headers.entry(rel_path.clone()) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            let header = self
                                .fetch_document_in(searcher, rel_path)?
                                .context("missing table header in index snapshot")?;
                            let header = self.document_body_text(&header, rel_path)?;
                            entry.insert(table::cells(rel_path, &header)?)
                        }
                    };
                    row.attach(hit, &body_text, headers, snippet_generator.as_ref())?;
                    if let Some(lookup) = &mut document_lookup {
                        lookup.attach(hit, Some((headers, &body_text)));
                    }
                    if is_conjunction && Some(address) != injected_path_match {
                        if let Some(explanation) = &mut hit.retrieval_explanation {
                            explanation.signals.push(CONJUNCTIVE_TABLE_MATCH.into());
                        }
                    }
                } else {
                    render(hit)?;
                    if let Some(lookup) = &mut document_lookup {
                        lookup.attach(hit, None);
                    }
                }
            }
        }
        if focused && matches!(query_meta.rewrite, QueryRewrite::None) {
            if let Some(hit) = self.mcp_handler_hit(searcher, raw, &results) {
                results.retain(|candidate| candidate.doc_id != hit.doc_id);
                results.insert(0, hit);
                results.truncate(limit);
            }
        }
        annotate_hits(&mut results);
        Ok((results, query_meta))
    }

    fn has_live_rejection(&self, unsupported: &Unsupported) -> bool {
        let live = |(_, path): &(usize, String)| self.search_hit_allowed(path);
        if let Some(pool) = (unsupported.len() >= 16).then(candidate_pool).flatten() {
            use rayon::prelude::*;
            pool.install(|| {
                let mut entries = unsupported.values();
                // One successful lookup usually establishes the answer.
                entries.next().is_some_and(live) || entries.par_bridge().any(live)
            })
        } else {
            unsupported.values().any(live)
        }
    }

    fn document_lookup(&self) -> Option<documents::Lookup<'_>> {
        match documents::Lookup::load(self) {
            Ok(lookup) => lookup,
            Err(error) => {
                warn!(target: "docdexd", %error, "document relationship manifest unavailable");
                None
            }
        }
    }

    pub(crate) fn attach_document_links(&self, hit: &mut Hit) {
        if let Some(mut lookup) = self.document_lookup() {
            lookup.attach(hit, None);
        }
    }

    fn snippet_body_field(&self) -> Option<tantivy::schema::Field> {
        if self.config.repo_encryption().is_enabled() {
            self.body_index_field
        } else {
            Some(self.body_field)
        }
    }

    fn make_snippet_generator(
        &self,
        searcher: &tantivy::Searcher,
        query: &dyn tantivy::query::Query,
    ) -> Option<SnippetGenerator> {
        let mut generator =
            SnippetGenerator::create(searcher, query, self.snippet_body_field()?).ok()?;
        generator.set_max_num_chars(MAX_SNIPPET_CHARS);
        Some(generator)
    }

    fn fetch_document_in(
        &self,
        searcher: &tantivy::Searcher,
        doc_id: &str,
    ) -> Result<Option<Document>> {
        let term = Term::from_field_text(self.doc_id_field, doc_id);
        let term_query =
            tantivy::query::TermQuery::new(term, tantivy::schema::IndexRecordOption::Basic);
        let top_docs = searcher.search(&term_query, &TopDocs::with_limit(1))?;
        if let Some((_score, addr)) = top_docs.into_iter().next() {
            let doc = searcher.doc(addr)?;
            return Ok(Some(doc));
        }
        Ok(None)
    }

    pub fn preview_snippet(
        &self,
        rel_path: &str,
        max_lines: usize,
    ) -> Result<Option<(String, bool, usize, usize)>> {
        if self.config.repo_encryption().is_enabled() {
            return Err(AppError::new(
                ERR_REPO_ENCRYPTION_UNSUPPORTED,
                "direct source preview snippets are disabled for encrypted repositories",
            )
            .into());
        }
        if max_lines == 0 {
            return Ok(None);
        }
        if !is_safe_rel_path(rel_path) {
            return Ok(None);
        }
        let path = self.repo_root.join(rel_path);
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(err) => {
                if err.kind() == io::ErrorKind::NotFound {
                    return Ok(None);
                }
                return Err(err).with_context(|| format!("open {}", path.display()));
            }
        };
        let reader = BufReader::new(file);
        let mut preview_lines: Vec<(usize, String)> = Vec::new();
        let mut truncated = false;
        for (idx, line_res) in reader.lines().enumerate() {
            if idx >= max_lines {
                truncated = true;
                break;
            }
            let line = line_res?;
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                preview_lines.push((idx + 1, trimmed.to_string()));
            }
        }
        if preview_lines.is_empty() {
            return Ok(None);
        }
        let (snippet, snippet_truncated, start_line, end_line) =
            line_safe_snippet_from_lines(&preview_lines, MAX_SNIPPET_CHARS);
        if snippet.is_empty() {
            return Ok(None);
        }
        let start_line =
            start_line.unwrap_or_else(|| preview_lines.first().map(|(line, _)| *line).unwrap_or(1));
        let end_line = end_line.unwrap_or(start_line);
        Ok(Some((
            snippet,
            truncated || snippet_truncated,
            start_line,
            end_line,
        )))
    }

    pub fn repo_root(&self) -> &Path {
        &self.repo_root
    }

    pub fn read_symbols(&self, rel_path: &str) -> Result<Option<SymbolsResponseV1>> {
        let _operation = crate::resources::Operation::enter(&self.repo_root, "symbols_read");
        self.ensure_code_intelligence_allowed()?;
        let Some(store) = self.symbols_store.as_ref() else {
            return Ok(None);
        };
        if store.requires_reindex()? {
            return Ok(None);
        }
        self.read_structural_evidence(rel_path, || store.read_symbols(rel_path))
    }

    pub fn read_ast(&self, rel_path: &str, max_nodes: usize) -> Result<Option<AstResponseV1>> {
        let _operation = crate::resources::Operation::enter(&self.repo_root, "ast_read");
        self.ensure_code_intelligence_allowed()?;
        let Some(store) = self.symbols_store.as_ref() else {
            return Ok(None);
        };
        if store.requires_reindex()? {
            return Ok(None);
        }
        self.read_structural_evidence(rel_path, || store.read_ast(rel_path, max_nodes))
    }

    pub fn symbols_parser_status(&self) -> Result<SymbolsParserStatus> {
        self.ensure_code_intelligence_allowed()?;
        match self.symbols_store.as_ref() {
            Some(store) => store.parser_status(),
            None => {
                let store = SymbolsStore::new(self.repo_root(), self.config.state_dir())?;
                store.parser_status()
            }
        }
    }

    pub fn symbols_reindex_required(&self) -> Result<bool> {
        self.ensure_code_intelligence_allowed()?;
        let status = match self.symbols_store.as_ref() {
            Some(store) => store.parser_status()?,
            None => {
                let store = SymbolsStore::new(self.repo_root(), self.config.state_dir())?;
                store.parser_status()?
            }
        };
        Ok(status.requires_reindex || status.drift)
    }

    pub fn search_symbols(
        &self,
        query: &str,
        max_files: usize,
        max_symbols_per_file: usize,
    ) -> Result<Vec<SymbolSearchMatch>> {
        self.ensure_code_intelligence_allowed()?;
        let Some(store) = self.symbols_store.as_ref() else {
            return Ok(Vec::new());
        };
        if store.requires_reindex()? {
            return Ok(Vec::new());
        }
        store.search_symbols(query, max_files, max_symbols_per_file)
    }

    pub fn search_ast_kinds(
        &self,
        kinds: &[String],
        max_files: usize,
    ) -> Result<Vec<AstSearchMatch>> {
        self.ensure_code_intelligence_allowed()?;
        let Some(store) = self.symbols_store.as_ref() else {
            return Ok(Vec::new());
        };
        if store.requires_reindex()? {
            return Ok(Vec::new());
        }
        store.search_ast_kinds(kinds, max_files)
    }

    pub fn search_ast_kinds_with_mode(
        &self,
        kinds: &[String],
        max_files: usize,
        mode: AstSearchMode,
    ) -> Result<Vec<AstSearchMatch>> {
        self.ensure_code_intelligence_allowed()?;
        let Some(store) = self.symbols_store.as_ref() else {
            return Ok(Vec::new());
        };
        if store.requires_reindex()? {
            return Ok(Vec::new());
        }
        let (mut matches, generation) =
            self.observe_generation(|| store.search_ast_kinds_with_mode(kinds, max_files, mode))?;
        self.retain_current_matches(&mut matches, &generation, |m| &m.file);
        Ok(matches)
    }

    pub fn ast_kind_counts_for_file(
        &self,
        rel_path: &str,
        kinds: &[String],
    ) -> Result<BTreeMap<String, usize>> {
        self.ensure_code_intelligence_allowed()?;
        let Some(store) = self.symbols_store.as_ref() else {
            return Ok(BTreeMap::new());
        };
        if store.requires_reindex()? {
            return Ok(BTreeMap::new());
        }
        store.ast_kind_counts_for_file(rel_path, kinds)
    }

    pub fn query_ast(&self, query: &AstQuery) -> Result<Vec<AstQueryMatch>> {
        self.ensure_code_intelligence_allowed()?;
        let Some(store) = self.symbols_store.as_ref() else {
            return Ok(Vec::new());
        };
        if store.requires_reindex()? {
            return Ok(Vec::new());
        }
        let (mut matches, generation) = self.observe_generation(|| store.query_ast(query))?;
        self.retain_current_matches(&mut matches, &generation, |m| &m.file);
        Ok(matches)
    }

    fn ensure_code_intelligence_allowed(&self) -> Result<()> {
        if self.config.repo_encryption().is_enabled() {
            return Err(AppError::new(
                ERR_REPO_ENCRYPTION_UNSUPPORTED,
                "symbols, AST, and impact graph are disabled for encrypted repositories until their stores are protected",
            )
            .into());
        }
        Ok(())
    }

    pub fn state_dir(&self) -> &Path {
        self.config.state_dir()
    }

    pub fn index_ready(&self) -> bool {
        self.index_ready_marker_exists() || self.num_docs() > 0
    }

    /// Return true when the repository tree no longer matches the last complete
    /// index snapshot. This is intentionally metadata-only so a daemon can
    /// reconcile changes made while it was stopped without rereading every file
    /// during mount.
    pub fn needs_reconciliation(&self) -> Result<bool> {
        let _operation =
            crate::resources::Operation::enter(&self.repo_root, "reconciliation_check");
        let generation = self.generation();
        if generation.partial
            || (self.overlay.read().is_some() && generation.head_changed(&self.repo_root))
        {
            return Ok(true);
        }
        let Some(stamps) = self.file_stamps.read().clone() else {
            return Ok(true);
        };
        let scanned = self.scan_file_stamps()?;
        Ok(stamps.len() != scanned.len()
            || scanned.iter().any(|(path, stamp)| {
                !stamps
                    .get(path)
                    .is_some_and(|old| old.matches_metadata(stamp))
            }))
    }

    fn scan_file_stamps(&self) -> Result<BTreeMap<String, FileStamp>> {
        let mut stamps = BTreeMap::new();
        for entry in WalkDir::new(&self.repo_root)
            .into_iter()
            .filter_entry(|entry| {
                !entry.file_type().is_dir()
                    || crate::watcher::should_track_subtree(
                        entry.path(),
                        &self.repo_root,
                        &self.config,
                    )
            })
        {
            let entry = entry?;
            if entry.file_type().is_file()
                && decide_file(entry.path(), &self.repo_root, &self.config).should_index()
            {
                stamps.insert(self.rel_path(entry.path())?, file_stamp(entry.path())?);
            }
        }
        Ok(stamps)
    }

    /// Reconcile changed/deleted files without deleting and rebuilding the index.
    /// A persisted metadata manifest avoids decompressing every stored document
    /// on later mounts. A legacy index is upgraded once, without losing data.
    pub async fn reconcile_all(&self) -> Result<()> {
        let indexer = self.clone();
        tokio::task::spawn_blocking(move || indexer.reconcile_all_blocking())
            .await
            .map_err(|err| anyhow!("reconciliation task aborted: {err}"))?
    }

    fn reconcile_all_blocking(&self) -> Result<()> {
        let _gate = self.indexing_gate.acquire()?;
        let _background = crate::resources::Background::enter();
        let _operation = crate::resources::Operation::enter(&self.repo_root, "reconcile");
        if self.generation().partial {
            return self.reindex_all_uncoordinated();
        }
        let Some(previous) = self.file_stamps.read().clone() else {
            return Err(anyhow!("missing manifest"));
        };
        let current = self.scan_file_stamps()?;
        if !self.config.repo_encryption().is_enabled() {
            // An inaccessible file may be absent from a directory scan.
            // Recheck old paths before treating absence as deletion.
            let paths = previous
                .keys()
                .chain(current.keys().filter(|key| !previous.contains_key(*key)));
            let before = self.generation();
            self.apply_paths(paths.map(|key| self.repo_root.join(key)))?;
            // Empty commits and switches between identical trees have no file event.
            if self.generation().id == before.id && before.head_changed(&self.repo_root) {
                self.begin_update(false)?;
                // Read-only peers use the lexical opstamp to notice publications.
                self.writer()?.lock().commit()?;
                self.reader.reload()?;
                self.publish_generation(Some(&[]))?;
            }
            return Ok(());
        }
        let mut changed = false;
        for (path, stamp) in &current {
            if previous
                .get(path)
                .is_some_and(|old| old.matches_metadata(stamp))
            {
                continue;
            }
            if !changed {
                self.begin_update(false)?;
                changed = true;
            }
            self.ingest_file_uncoordinated(self.repo_root.join(path), false)?;
        }
        for deleted in previous.keys().filter(|path| !current.contains_key(*path)) {
            if !changed {
                self.begin_update(false)?;
                changed = true;
            }
            self.delete_file_uncoordinated(self.repo_root.join(deleted), false)?;
        }
        if changed {
            self.publish_generation(None)?;
        }
        Ok(())
    }

    pub fn indexing_in_progress(&self) -> Result<bool> {
        let state = self
            .indexing_gate
            .state
            .lock()
            .map_err(|_| AppError::new(ERR_INTERNAL_ERROR, "indexing gate poisoned"))?;
        Ok(state.in_progress)
    }

    pub fn is_read_only(&self) -> bool {
        self.writer.is_none()
    }

    fn index_ready_path(&self) -> PathBuf {
        self.config.state_dir().join(INDEX_READY_FILENAME)
    }

    fn index_ready_marker_exists(&self) -> bool {
        self.index_ready_path().exists()
    }

    fn writer(&self) -> Result<Arc<Mutex<IndexWriter>>> {
        self.writer.clone().ok_or_else(|| {
            AppError::new(
                ERR_BACKOFF_REQUIRED,
                "index writer unavailable (another docdexd may be indexing); retry later",
            )
            .into()
        })
    }

    pub fn config(&self) -> &IndexConfig {
        &self.config
    }

    pub fn symbols_enabled(&self) -> bool {
        self.config.symbols_enabled()
    }

    pub fn num_docs(&self) -> u64 {
        let searcher = self.reader.searcher();
        self.file_count(&searcher)
            .unwrap_or_else(|_| searcher.num_docs())
    }

    fn file_count(&self, searcher: &tantivy::Searcher) -> Result<u64> {
        let Some(kind) = self.kind_field else {
            return Ok(searcher.num_docs());
        };
        let rows = tantivy::query::TermQuery::new(
            Term::from_field_text(kind, table::ROW_KIND),
            tantivy::schema::IndexRecordOption::Basic,
        );
        Ok(searcher
            .num_docs()
            .saturating_sub(searcher.search(&rows, &tantivy::collector::Count)? as u64))
    }

    pub(crate) fn last_updated_epoch_ms(&self) -> Option<u128> {
        walkdir::WalkDir::new(self.state_dir())
            .into_iter()
            .filter_map(Result::ok)
            .filter_map(|entry| entry.metadata().ok()?.modified().ok())
            .filter_map(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis())
            .max()
    }

    pub fn stats(&self) -> Result<IndexStats> {
        let searcher = self.reader.searcher();
        self.stats_in(&searcher)
    }

    fn stats_in(&self, searcher: &tantivy::Searcher) -> Result<IndexStats> {
        let num_docs = self
            .file_count(searcher)
            .unwrap_or_else(|_| searcher.num_docs());
        let mut segments: usize = 0;
        for _ in searcher.segment_readers() {
            segments += 1;
        }
        let state_dir = self.config.state_dir().to_path_buf();
        let index_size_bytes = storage_bytes(&state_dir);
        let repo_state_dir = crate::memory::repo_state_root_from_state_dir(&state_dir);
        let symbols_size_bytes = database_bytes(&repo_state_dir.join("symbols.db"));
        let memory_size_bytes = database_bytes(&repo_state_dir.join("memory.db"));
        let repo_state_size_bytes = storage_bytes(&repo_state_dir);
        let last_updated_epoch_ms = self.last_updated_epoch_ms();
        let generated_at_epoch_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let avg_bytes_per_doc = if num_docs > 0 {
            Some(index_size_bytes / num_docs)
        } else {
            None
        };
        Ok(IndexStats {
            num_docs,
            state_dir,
            index_size_bytes,
            symbols_size_bytes,
            memory_size_bytes,
            repo_state_size_bytes,
            segments,
            avg_bytes_per_doc,
            generated_at_epoch_ms,
            last_updated_epoch_ms,
        })
    }

    pub fn snapshot_with_snippet(
        &self,
        doc_id: &str,
        query: Option<&str>,
        fallback_lines: usize,
    ) -> Result<Option<(DocSnapshot, Option<SnippetResult>)>> {
        self.snapshot_with_evidence(doc_id, Some((query, fallback_lines)))
    }

    pub(crate) fn verified_snapshot(&self, doc_id: &str) -> Result<Option<DocSnapshot>> {
        Ok(self
            .snapshot_with_evidence(doc_id, None)?
            .map(|(snapshot, _)| snapshot))
    }

    fn snapshot_with_evidence(
        &self,
        doc_id: &str,
        snippet: Option<(Option<&str>, usize)>,
    ) -> Result<Option<(DocSnapshot, Option<SnippetResult>)>> {
        let (result, generation) = self.observe_generation(|| {
            let searcher = self.reader.searcher();
            let Some(doc) = self.fetch_document_in(&searcher, doc_id)? else {
                return Ok(None);
            };
            let mut snapshot = self.snapshot_from_document(doc_id, &doc)?;
            if !self.search_hit_allowed(&snapshot.rel_path) {
                return Ok(None);
            }
            let Some(verification) = self.verify_evidence(&snapshot.rel_path) else {
                return Ok(None);
            };
            snapshot.content_verification = verification;
            let Some((query, fallback_lines)) = snippet else {
                return Ok(Some((snapshot, None)));
            };
            if let Some(row) = table::Row::from_id(doc_id, &snapshot.rel_path) {
                let body = self.document_body_text(&doc, &snapshot.rel_path)?;
                let generator = query.and_then(|query| {
                    let parser =
                        QueryParser::for_index(&self.index, vec![self.snippet_body_field()?]);
                    let parsed = parser
                        .parse_query(query)
                        .or_else(|_| parser.parse_query(&sanitize_query(query)))
                        .ok()?;
                    self.make_snippet_generator(&searcher, parsed.as_ref())
                });
                return Ok(Some((
                    snapshot,
                    Some(row.snippet(&body, generator.as_ref())),
                )));
            }
            let snippet = self.snippet_from_document(
                &doc,
                Some(&snapshot.rel_path),
                query,
                fallback_lines,
                verification,
            )?;
            Ok(Some((snapshot, snippet)))
        })?;
        Ok(result.map(|(mut snapshot, snippet)| {
            snapshot.content_verification =
                snapshot.content_verification.with_generation(&generation);
            (snapshot, snippet)
        }))
    }

    pub fn list_docs(&self, offset: usize, limit: usize) -> Result<(Vec<DocSnapshot>, u64)> {
        let searcher = self.reader.searcher();
        let mut snapshots = Vec::new();
        let mut skipped = 0usize;
        // Count against the same immutable searcher snapshot used for pagination. This keeps the
        // total independent of where the requested page ends without materializing every stored
        // document (which can include large bodies).
        use tantivy::DocSet;
        let total_live = self.file_count(&searcher)?;
        'outer: for (segment_ord, segment_reader) in searcher.segment_readers().iter().enumerate() {
            let mut rows = match self.kind_field {
                Some(kind) => segment_reader.inverted_index(kind)?.read_postings(
                    &Term::from_field_text(kind, table::ROW_KIND),
                    tantivy::schema::IndexRecordOption::Basic,
                )?,
                None => None,
            };
            let alive = segment_reader.alive_bitset();
            let max_doc = segment_reader.max_doc();
            let doc_iter: Box<dyn Iterator<Item = u32>> = if let Some(bits) = alive {
                Box::new(bits.iter_alive())
            } else {
                Box::new(0..max_doc)
            };
            for doc_id in doc_iter {
                if let Some(rows) = &mut rows {
                    if rows.doc() < doc_id {
                        rows.seek(doc_id);
                    }
                    if rows.doc() == doc_id {
                        continue;
                    }
                }
                if skipped < offset {
                    skipped += 1;
                    continue;
                }
                if snapshots.len() >= limit {
                    break 'outer;
                }
                let address = DocAddress::new(segment_ord as u32, doc_id);
                let doc = searcher.doc(address)?;
                let doc_id_text = doc
                    .get_first(self.doc_id_field)
                    .and_then(|v| v.as_text())
                    .unwrap_or_default();
                snapshots.push(self.snapshot_from_document(doc_id_text, &doc)?);
            }
        }
        Ok((snapshots, total_live))
    }

    fn add_document(
        &self,
        writer: &mut IndexWriter,
        path: &Path,
        source: io::Result<String>,
    ) -> Result<DocumentIngest> {
        let rel = self.rel_path(path)?;
        let rel_for_return = rel.clone();
        let (content, read_error) = match source {
            Ok(content) => (content, None),
            Err(err) => (String::new(), Some(err.to_string())),
        };
        let lfs_pointer = documents::is_lfs_pointer(&content);
        let content_for_symbols = if !self.config.repo_encryption().is_enabled() {
            content.clone()
        } else {
            String::new()
        };
        let (impact_edges, impact_diagnostics) =
            if self.symbols_store.is_some() && read_error.is_none() && !lfs_pointer {
                let result = extract_import_edges(
                    &self.repo_root,
                    self.config.state_dir(),
                    &rel_for_return,
                    &content,
                );
                (result.edges, result.diagnostics)
            } else {
                (Vec::new(), None)
            };
        if lfs_pointer {
            // Preserve a path entry and the original source stamp for hydration.
            self.write_text_document(writer, &rel, &rel, "")?;
        } else if let Some(delimiter) = table::delimiter(&rel) {
            table::for_each_record(&content, delimiter, |row, body| {
                let id = row.map(|r| r.id(&rel));
                self.write_text_document(writer, &rel, id.as_deref().unwrap_or(&rel), body)
            })?;
        } else {
            self.write_text_document(writer, &rel, &rel, &content)?;
        }
        Ok(DocumentIngest {
            rel_path: rel_for_return,
            content: content_for_symbols,
            read_error,
            lfs_pointer,
            impact_edges,
            impact_diagnostics,
        })
    }

    fn write_text_document(
        &self,
        writer: &mut IndexWriter,
        rel: &str,
        doc_id: &str,
        content: &str,
    ) -> Result<()> {
        let summary = summarize(content);
        let tokens = estimate_tokens(content);
        let kind = document_kind_for_path(rel);
        let mut document = Document::default();
        document.add_text(self.doc_id_field, doc_id);
        document.add_text(self.path_field, rel);
        if self.config.repo_encryption().is_enabled() {
            let key = self.config.repo_encryption().require_key()?;
            let domain_id = repo_encryption_domain_id(&self.repo_root);
            let protected_body = self
                .config
                .repo_encryption()
                .protect_text(&key, &domain_id, rel, "body", content)?;
            let protected_summary = self
                .config
                .repo_encryption()
                .protect_text(&key, &domain_id, rel, "summary", &summary)?;
            let Some(protected_body_field) = self.protected_body_field else {
                return Err(
                    stale_index_error(self.config.state_dir(), Some(&self.repo_root)).into(),
                );
            };
            let Some(protected_summary_field) = self.protected_summary_field else {
                return Err(
                    stale_index_error(self.config.state_dir(), Some(&self.repo_root)).into(),
                );
            };
            let Some(protection_key_id_field) = self.protection_key_id_field else {
                return Err(
                    stale_index_error(self.config.state_dir(), Some(&self.repo_root)).into(),
                );
            };
            document.add_text(protected_body_field, protected_body);
            document.add_text(protected_summary_field, protected_summary);
            document.add_text(protection_key_id_field, key.key_id.clone());
            if self.config.repo_encryption().plaintext_term_index_enabled {
                let Some(body_index_field) = self.body_index_field else {
                    return Err(
                        stale_index_error(self.config.state_dir(), Some(&self.repo_root)).into(),
                    );
                };
                let Some(summary_index_field) = self.summary_index_field else {
                    return Err(
                        stale_index_error(self.config.state_dir(), Some(&self.repo_root)).into(),
                    );
                };
                document.add_text(body_index_field, content);
                document.add_text(summary_index_field, summary);
            }
        } else {
            document.add_text(self.body_field, content);
            document.add_text(self.summary_field, summary);
        }
        document.add_u64(self.token_field, tokens);
        if let Some(kind_field) = self.kind_field {
            document.add_text(
                kind_field,
                if doc_id == rel {
                    kind.as_str()
                } else {
                    table::ROW_KIND
                },
            );
        }
        writer.add_document(document)?;
        Ok(())
    }

    fn rel_path(&self, path: &Path) -> Result<String> {
        let rel = path
            .strip_prefix(&self.repo_root)
            .map_err(|_| anyhow!("{} is outside repo root", path.display()))?;
        Ok(rel.to_string_lossy().replace('\\', "/"))
    }

    fn snapshot_from_document(&self, doc_id: &str, doc: &Document) -> Result<DocSnapshot> {
        let rel_path = doc
            .get_first(self.path_field)
            .and_then(|v| v.as_text().map(|s| s.to_string()))
            .unwrap_or_default();
        let summary = self.document_summary_text(doc, &rel_path)?;
        let kind = self.document_kind_from_doc(doc, &rel_path);
        let doc_type = document_type_for_path(&rel_path, kind);
        let token_estimate = doc
            .get_first(self.token_field)
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        Ok(DocSnapshot {
            content_verification: ContentVerification::default(),
            doc_id: doc_id.to_string(),
            rel_path,
            kind,
            doc_type,
            summary,
            token_estimate,
        })
    }

    fn document_body_text<'a>(&self, doc: &'a Document, rel_path: &str) -> Result<Cow<'a, str>> {
        if !self.config.repo_encryption().is_enabled() {
            return Ok(Cow::Borrowed(
                doc.get_first(self.body_field)
                    .and_then(|v| v.as_text())
                    .unwrap_or_default(),
            ));
        }
        let key = self.config.repo_encryption().require_key()?;
        let Some(field) = self.protected_body_field else {
            return Err(stale_index_error(self.config.state_dir(), Some(&self.repo_root)).into());
        };
        let protected = doc
            .get_first(field)
            .and_then(|v| v.as_text())
            .ok_or_else(|| {
                AppError::new(
                    ERR_REPO_ENCRYPTION_UNSUPPORTED,
                    "encrypted repository document is missing protected body content",
                )
            })?;
        self.config
            .repo_encryption()
            .unprotect_text(
                &key,
                &repo_encryption_domain_id(&self.repo_root),
                rel_path,
                "body",
                protected,
            )
            .map(Cow::Owned)
    }

    fn document_summary_text(&self, doc: &Document, rel_path: &str) -> Result<String> {
        if !self.config.repo_encryption().is_enabled() {
            return Ok(doc
                .get_first(self.summary_field)
                .and_then(|v| v.as_text().map(|s| s.to_string()))
                .unwrap_or_default());
        }
        let key = self.config.repo_encryption().require_key()?;
        let Some(field) = self.protected_summary_field else {
            return Err(stale_index_error(self.config.state_dir(), Some(&self.repo_root)).into());
        };
        let protected = doc
            .get_first(field)
            .and_then(|v| v.as_text())
            .ok_or_else(|| {
                AppError::new(
                    ERR_REPO_ENCRYPTION_UNSUPPORTED,
                    "encrypted repository document is missing protected summary content",
                )
            })?;
        self.config.repo_encryption().unprotect_text(
            &key,
            &repo_encryption_domain_id(&self.repo_root),
            rel_path,
            "summary",
            protected,
        )
    }

    fn snippet_from_document(
        &self,
        doc: &Document,
        rel_path_hint: Option<&str>,
        query: Option<&str>,
        fallback_lines: usize,
        verification: ContentVerification,
    ) -> Result<Option<SnippetResult>> {
        let searcher = self.reader.searcher();
        if let Some(query) = query.and_then(|q| {
            let trimmed = q.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        }) {
            if self.config.repo_encryption().is_enabled() {
                let rel_path = rel_path_hint
                    .map(|value| value.to_string())
                    .or_else(|| {
                        doc.get_first(self.path_field)
                            .and_then(|v| v.as_text().map(|s| s.to_string()))
                    })
                    .unwrap_or_default();
                let body_text = self.document_body_text(doc, &rel_path)?;
                if let Some((text, truncated, start_line, end_line)) =
                    line_safe_snippet_for_query(&body_text, query, MAX_SNIPPET_CHARS)
                {
                    return Ok(Some(SnippetResult {
                        text,
                        html: None,
                        truncated,
                        origin: SnippetOrigin::Query,
                        line_start: Some(start_line),
                        line_end: Some(end_line),
                    }));
                }
            } else {
                let parser = QueryParser::for_index(&self.index, vec![self.body_field]);
                if let Ok(parsed) = parser.parse_query(query) {
                    if let Ok(mut generator) =
                        SnippetGenerator::create(&searcher, parsed.as_ref(), self.body_field)
                    {
                        generator.set_max_num_chars(MAX_SNIPPET_CHARS);
                        let snippet = generator.snippet_from_doc(doc);
                        let fragment = snippet.fragment().trim();
                        if !fragment.is_empty() {
                            let inferred_truncated =
                                fragment.chars().count() >= MAX_SNIPPET_CHARS.saturating_sub(1);
                            let body_text = doc
                                .get_first(self.body_field)
                                .and_then(|v| v.as_text())
                                .unwrap_or_default();
                            if let Some((text, snippet_truncated, start_line, end_line)) =
                                line_safe_snippet_for_fragment(
                                    body_text,
                                    fragment,
                                    MAX_SNIPPET_CHARS,
                                )
                            {
                                let html = if text.trim() == fragment {
                                    Some(snippet.to_html())
                                } else {
                                    None
                                };
                                return Ok(Some(SnippetResult {
                                    text,
                                    html,
                                    truncated: snippet_truncated || inferred_truncated,
                                    origin: SnippetOrigin::Query,
                                    line_start: Some(start_line),
                                    line_end: Some(end_line),
                                }));
                            }
                        }
                    }
                }
            }
        }

        let rel_path = rel_path_hint.map(|p| p.to_string()).or_else(|| {
            doc.get_first(self.path_field)
                .and_then(|v| v.as_text().map(|s| s.to_string()))
                .map(|text| text.to_string())
        });
        if let Some(rel_path) = rel_path {
            let snippet = if self.config.repo_encryption().is_enabled() {
                let body_text = self.document_body_text(doc, &rel_path)?;
                line_safe_snippet_preview_from_text(&body_text, MAX_SNIPPET_CHARS)
            } else if verification == ContentVerification::Verified {
                let body = doc
                    .get_first(self.body_field)
                    .and_then(|v| v.as_text())
                    .unwrap_or_default();
                preview_snippet_from_indexed_body(body, fallback_lines)
            } else {
                self.preview_snippet(&rel_path, fallback_lines)?
            };
            if let Some((text, truncated, line_start, line_end)) = snippet {
                return Ok(Some(SnippetResult {
                    text,
                    html: None,
                    truncated,
                    origin: SnippetOrigin::Preview,
                    line_start: Some(line_start),
                    line_end: Some(line_end),
                }));
            }
        }
        Ok(None)
    }
}

pub async fn ensure_indexed(indexer: Arc<Indexer>) -> Result<bool> {
    if tokio::runtime::Handle::try_current().is_err() {
        return indexer.ensure_indexed_blocking();
    }
    let indexer_clone = indexer.clone();
    tokio::task::spawn_blocking(move || indexer_clone.ensure_indexed_blocking())
        .await
        .map_err(|err| anyhow!("indexing task aborted: {err}"))?
}

struct DocumentIngest {
    rel_path: String,
    content: String,
    read_error: Option<String>,
    lfs_pointer: bool,
    impact_edges: Vec<ImpactGraphEdge>,
    impact_diagnostics: Option<crate::impact::ImpactDiagnostics>,
}

fn env_flag_disabled(key: &str) -> bool {
    std::env::var(key)
        .ok()
        .map(|v| {
            matches!(
                v.trim().to_lowercase().as_str(),
                "0" | "false" | "no" | "off"
            )
        })
        .unwrap_or(false)
}

fn build_schema() -> (
    Schema,
    tantivy::schema::Field,
    tantivy::schema::Field,
    tantivy::schema::Field,
    tantivy::schema::Field,
    tantivy::schema::Field,
    tantivy::schema::Field,
    tantivy::schema::Field,
    tantivy::schema::Field,
    tantivy::schema::Field,
    tantivy::schema::Field,
    tantivy::schema::Field,
) {
    let mut builder = Schema::builder();
    let doc_id_field = builder.add_text_field("doc_id", STRING | STORED);
    let path_field = builder.add_text_field("rel_path", STRING | STORED);
    let body_field = builder.add_text_field("body", TEXT | STORED);
    let summary_field = builder.add_text_field("summary", TEXT | STORED);
    let body_index_field = builder.add_text_field("body_index", TEXT);
    let summary_index_field = builder.add_text_field("summary_index", TEXT);
    let protected_body_field =
        builder.add_text_field("protected_body", TextOptions::default().set_stored());
    let protected_summary_field =
        builder.add_text_field("protected_summary", TextOptions::default().set_stored());
    let protection_key_id_field = builder.add_text_field("protection_key_id", STRING | STORED);
    let token_field = builder.add_u64_field("token_estimate", FAST | STORED);
    let kind_field = builder.add_text_field("kind", STRING | STORED);
    let schema = builder.build();
    (
        schema,
        doc_id_field,
        path_field,
        body_field,
        summary_field,
        body_index_field,
        summary_index_field,
        protected_body_field,
        protected_summary_field,
        protection_key_id_field,
        token_field,
        kind_field,
    )
}

fn document_kind_from_text(value: &str) -> Option<DocumentKind> {
    match value.trim() {
        "doc" => Some(DocumentKind::Doc),
        "code" => Some(DocumentKind::Code),
        _ => None,
    }
}

fn document_kind_for_path(rel_path: &str) -> DocumentKind {
    let extension = Path::new(rel_path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| format!(".{}", ext.to_lowercase()));
    if let Some(extension) = extension {
        if DOC_EXTENSIONS.contains(&extension.as_str()) {
            return DocumentKind::Doc;
        }
        if CODE_EXTENSIONS.contains(&extension.as_str()) {
            return DocumentKind::Code;
        }
    }
    DocumentKind::Doc
}

fn document_type_for_path(rel_path: &str, kind: DocumentKind) -> Option<DocType> {
    if matches!(kind, DocumentKind::Code) {
        return Some(DocType::Code);
    }
    let lowered = rel_path.to_ascii_lowercase();
    if lowered.starts_with("pdr/")
        || lowered.contains("/pdr/")
        || lowered.contains("pdr_")
        || lowered.contains("pdr-")
    {
        return Some(DocType::Pdr);
    }
    if lowered.starts_with("sds/")
        || lowered.contains("/sds/")
        || lowered.contains("sds_")
        || lowered.contains("sds-")
    {
        return Some(DocType::Sds);
    }
    if lowered.starts_with("openapi/")
        || lowered.contains("/openapi/")
        || lowered.contains("openapi")
    {
        return Some(DocType::Openapi);
    }
    None
}

impl Indexer {
    fn document_kind_from_doc(&self, doc: &Document, rel_path: &str) -> DocumentKind {
        if let Some(kind_field) = self.kind_field {
            if let Some(raw) = doc.get_first(kind_field).and_then(|v| v.as_text()) {
                if let Some(kind) = document_kind_from_text(raw) {
                    return kind;
                }
            }
        }
        document_kind_for_path(rel_path)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileDecisionOutcome {
    Include,
    Exclude,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case", tag = "code")]
pub enum FileDecisionReason {
    OutsideRepo,
    StateDir,
    NotAFile,
    ExcludedPrefix { prefix: String },
    ExcludedDirName { name: String },
    IgnoredByPattern,
    MissingExtension,
    UnsupportedExtension { extension: String },
    BinaryTooLarge { bytes: u64 },
    AllowedExtension { extension: String },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FileDecision {
    pub decision: FileDecisionOutcome,
    pub reason: FileDecisionReason,
}

impl FileDecision {
    fn include(reason: FileDecisionReason) -> Self {
        Self {
            decision: FileDecisionOutcome::Include,
            reason,
        }
    }

    fn exclude(reason: FileDecisionReason) -> Self {
        Self {
            decision: FileDecisionOutcome::Exclude,
            reason,
        }
    }

    pub fn should_index(&self) -> bool {
        matches!(self.decision, FileDecisionOutcome::Include)
    }
}

pub(crate) fn decide_file(path: &Path, repo_root: &Path, config: &IndexConfig) -> FileDecision {
    if path.starts_with(config.state_dir()) {
        return FileDecision::exclude(FileDecisionReason::StateDir);
    }
    if let (Ok(state_dir), Ok(canonical)) = (config.state_dir().canonicalize(), path.canonicalize())
    {
        if canonical.starts_with(state_dir) {
            return FileDecision::exclude(FileDecisionReason::StateDir);
        }
    }

    let metadata = path.metadata().ok();
    if metadata.as_ref().is_some_and(|meta| !meta.is_file()) {
        return FileDecision::exclude(FileDecisionReason::NotAFile);
    }

    let relative: PathBuf = if path.starts_with(repo_root) {
        match path.strip_prefix(repo_root) {
            Ok(value) => value.to_path_buf(),
            Err(_) => {
                return FileDecision::exclude(FileDecisionReason::OutsideRepo);
            }
        }
    } else if let (Ok(repo_canon), Ok(path_canon)) = (repo_root.canonicalize(), path.canonicalize())
    {
        if path_canon.starts_with(&repo_canon) {
            match path_canon.strip_prefix(&repo_canon) {
                Ok(value) => value.to_path_buf(),
                Err(_) => {
                    return FileDecision::exclude(FileDecisionReason::OutsideRepo);
                }
            }
        } else {
            return FileDecision::exclude(FileDecisionReason::OutsideRepo);
        }
    } else {
        return FileDecision::exclude(FileDecisionReason::OutsideRepo);
    };

    let decision = file_path_policy(path, &relative, config);
    if decision.should_index() {
        if let Some(meta) = metadata {
            if meta.len() > MAX_BINARY_FILE_BYTES && is_probably_binary(path).unwrap_or(true) {
                return FileDecision::exclude(FileDecisionReason::BinaryTooLarge {
                    bytes: meta.len(),
                });
            }
        }
    }
    decision
}

// Only lexical rules belong here. Search and ingestion share these exclusions,
// but binary sniffing and source inspection belong to ingestion alone.
fn file_path_policy(path: &Path, relative: &Path, config: &IndexConfig) -> FileDecision {
    if let Some(reason) = file_location_exclusion(path, relative, config) {
        return FileDecision::exclude(reason);
    }

    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return FileDecision::exclude(FileDecisionReason::MissingExtension);
    };
    let extension = format!(".{}", ext.to_lowercase());
    if !DEFAULT_EXTENSIONS.contains(&extension.as_str()) {
        return FileDecision::exclude(FileDecisionReason::UnsupportedExtension { extension });
    }

    FileDecision::include(FileDecisionReason::AllowedExtension { extension })
}

fn file_location_exclusion(
    path: &Path,
    relative: &Path,
    config: &IndexConfig,
) -> Option<FileDecisionReason> {
    if path.starts_with(config.state_dir()) {
        return Some(FileDecisionReason::StateDir);
    }
    let normalized = relative
        .to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_string()
        .to_lowercase();

    if let Some(matcher) = config.ignore_matcher() {
        if matcher.is_ignored(path, false) {
            return Some(FileDecisionReason::IgnoredByPattern);
        }
    }

    let mut best_prefix: Option<&String> = None;
    for prefix in config.excluded_relative_prefixes().iter() {
        if !normalized.starts_with(prefix) {
            continue;
        }
        best_prefix = match best_prefix {
            None => Some(prefix),
            Some(current) => {
                if prefix.len() > current.len()
                    || (prefix.len() == current.len() && prefix.as_str() < current.as_str())
                {
                    Some(prefix)
                } else {
                    Some(current)
                }
            }
        };
    }
    if let Some(prefix) = best_prefix {
        return Some(FileDecisionReason::ExcludedPrefix {
            prefix: prefix.clone(),
        });
    }

    for component in relative.components() {
        if let Component::Normal(name) = component {
            let name_lower = name.to_string_lossy().to_lowercase();
            if config
                .excluded_dir_names()
                .iter()
                .any(|excluded| excluded == &name_lower)
            {
                return Some(FileDecisionReason::ExcludedDirName { name: name_lower });
            }
        }
    }

    None
}

pub(crate) fn should_index(path: &Path, repo_root: &Path, config: &IndexConfig) -> bool {
    decide_file(path, repo_root, config).should_index()
}

fn is_probably_binary(path: &Path) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let mut buffer = [0u8; BINARY_SNIFF_BYTES];
    let read = file.read(&mut buffer)?;
    let sample = &buffer[..read];
    if sample.iter().any(|byte| *byte == 0) {
        return Ok(true);
    }
    Ok(std::str::from_utf8(sample).is_err())
}

#[cfg(test)]
mod file_decision_tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn decide_file_picks_longest_excluded_prefix() {
        let repo = TempDir::new().expect("temp repo");
        let repo_root = repo.path().canonicalize().expect("canonical repo root");
        let config = IndexConfig::with_overrides(
            &repo_root,
            Some(repo_root.join(".docdex-state")),
            Vec::new(),
            vec!["docs/".into(), "docs/private/".into()],
            true,
        )
        .expect("config");
        let file = repo_root.join("docs/private/a.md");
        fs::create_dir_all(file.parent().expect("parent dir")).expect("mkdir");
        fs::write(&file, "# test\n").expect("write file");

        let decision = decide_file(&file, &repo_root, &config);
        assert_eq!(decision.decision, FileDecisionOutcome::Exclude);
        assert_eq!(
            decision.reason,
            FileDecisionReason::ExcludedPrefix {
                prefix: "docs/private/".to_string()
            }
        );
    }

    #[test]
    fn decide_file_excludes_state_dir_before_prefix_rules() {
        let repo = TempDir::new().expect("temp repo");
        let repo_root = repo.path().canonicalize().expect("canonical repo root");
        let state_dir = repo_root.join(".docdex-state");
        let config = IndexConfig::with_overrides(
            &repo_root,
            Some(state_dir.clone()),
            Vec::new(),
            Vec::new(),
            true,
        )
        .expect("config");
        let file = config.state_dir().join("doc.md");
        fs::create_dir_all(file.parent().expect("parent dir")).expect("mkdir");
        fs::write(&file, "# state dir\n").expect("write file");

        let decision = decide_file(&file, &repo_root, &config);
        assert_eq!(decision.decision, FileDecisionOutcome::Exclude);
        assert_eq!(decision.reason, FileDecisionReason::StateDir);
    }

    #[test]
    fn decide_file_excludes_default_vendor_dir() {
        let repo = TempDir::new().expect("temp repo");
        let repo_root = repo.path().canonicalize().expect("canonical repo root");
        let config = IndexConfig::with_overrides(
            &repo_root,
            Some(repo_root.join(".docdex-state")),
            Vec::new(),
            Vec::new(),
            true,
        )
        .expect("config");
        let file = repo_root.join("vendor/doc.md");
        fs::create_dir_all(file.parent().expect("parent dir")).expect("mkdir");
        fs::write(&file, "# vendor\n").expect("write file");

        let decision = decide_file(&file, &repo_root, &config);
        assert_eq!(decision.decision, FileDecisionOutcome::Exclude);
        assert_eq!(
            decision.reason,
            FileDecisionReason::ExcludedDirName {
                name: "vendor".to_string()
            }
        );
    }

    #[test]
    fn decide_file_excludes_default_tool_artifacts() {
        let repo = TempDir::new().expect("temp repo");
        let repo_root = repo.path().canonicalize().expect("canonical repo root");
        let config = IndexConfig::with_overrides(
            &repo_root,
            Some(repo_root.join(".docdex-state")),
            Vec::new(),
            Vec::new(),
            true,
        )
        .expect("config");

        let mcoda_file = repo_root.join(".mcoda/notes.md");
        fs::create_dir_all(mcoda_file.parent().expect("parent dir")).expect("mkdir");
        fs::write(&mcoda_file, "# mcoda\n").expect("write mcoda file");
        let decision = decide_file(&mcoda_file, &repo_root, &config);
        assert_eq!(decision.decision, FileDecisionOutcome::Exclude);
        assert_eq!(
            decision.reason,
            FileDecisionReason::ExcludedPrefix {
                prefix: ".mcoda/".to_string()
            }
        );

        let node_file = repo_root.join("node_modules/pkg/readme.md");
        fs::create_dir_all(node_file.parent().expect("parent dir")).expect("mkdir");
        fs::write(&node_file, "# node\n").expect("write node file");
        let decision = decide_file(&node_file, &repo_root, &config);
        assert_eq!(decision.decision, FileDecisionOutcome::Exclude);
        assert_eq!(
            decision.reason,
            FileDecisionReason::ExcludedDirName {
                name: "node_modules".to_string()
            }
        );

        let build_file = repo_root.join("build/output.md");
        fs::create_dir_all(build_file.parent().expect("parent dir")).expect("mkdir");
        fs::write(&build_file, "# build\n").expect("write build file");
        let decision = decide_file(&build_file, &repo_root, &config);
        assert_eq!(decision.decision, FileDecisionOutcome::Exclude);
        assert_eq!(
            decision.reason,
            FileDecisionReason::ExcludedDirName {
                name: "build".to_string()
            }
        );
    }

    #[test]
    fn decide_file_excludes_outside_repo() {
        let repo = TempDir::new().expect("temp repo");
        let repo_root = repo.path().canonicalize().expect("canonical repo root");
        let config = IndexConfig::with_overrides(
            &repo_root,
            Some(repo_root.join(".docdex-state")),
            Vec::new(),
            Vec::new(),
            true,
        )
        .expect("config");

        let other = TempDir::new().expect("other repo");
        let outside = other.path().join("note.md");
        fs::write(&outside, "# outside\n").expect("write file");

        let decision = decide_file(&outside, &repo_root, &config);
        assert_eq!(decision.decision, FileDecisionOutcome::Exclude);
        assert_eq!(decision.reason, FileDecisionReason::OutsideRepo);
    }

    #[test]
    fn decide_file_excludes_large_binary() {
        let repo = TempDir::new().expect("temp repo");
        let repo_root = repo.path().canonicalize().expect("canonical repo root");
        let config = IndexConfig::with_overrides(
            &repo_root,
            Some(repo_root.join(".docdex-state")),
            Vec::new(),
            Vec::new(),
            true,
        )
        .expect("config");
        let binary_path = repo_root.join("large.md");
        let blob = vec![0u8; (MAX_BINARY_FILE_BYTES as usize) + 1];
        fs::write(&binary_path, blob).expect("write binary");

        let decision = decide_file(&binary_path, &repo_root, &config);
        assert_eq!(
            decision.reason,
            FileDecisionReason::BinaryTooLarge {
                bytes: (MAX_BINARY_FILE_BYTES + 1)
            }
        );
    }

    #[test]
    fn decide_file_includes_supported_extensions() {
        let repo = TempDir::new().expect("temp repo");
        let repo_root = repo.path().canonicalize().expect("canonical repo root");
        let config = IndexConfig::with_overrides(
            &repo_root,
            Some(repo_root.join(".docdex-state")),
            Vec::new(),
            Vec::new(),
            true,
        )
        .expect("config");
        let file = repo_root.join("docs/notes.txt");
        fs::create_dir_all(file.parent().expect("parent dir")).expect("mkdir");
        fs::write(&file, "hello\n").expect("write file");

        let decision = decide_file(&file, &repo_root, &config);
        assert_eq!(decision.decision, FileDecisionOutcome::Include);
        assert_eq!(
            decision.reason,
            FileDecisionReason::AllowedExtension {
                extension: ".txt".to_string()
            }
        );

        let json_file = repo_root.join("docs/config.json");
        fs::write(&json_file, "{\"ok\":true}\n").expect("write json file");
        let json_decision = decide_file(&json_file, &repo_root, &config);
        assert_eq!(json_decision.decision, FileDecisionOutcome::Include);
        assert_eq!(
            json_decision.reason,
            FileDecisionReason::AllowedExtension {
                extension: ".json".to_string()
            }
        );

        let sh_file = repo_root.join("docs/run.sh");
        fs::write(&sh_file, "echo test\n").expect("write sh file");
        let sh_decision = decide_file(&sh_file, &repo_root, &config);
        assert_eq!(sh_decision.decision, FileDecisionOutcome::Include);
        assert_eq!(
            sh_decision.reason,
            FileDecisionReason::AllowedExtension {
                extension: ".sh".to_string()
            }
        );

        let toml_file = repo_root.join("docs/config.toml");
        fs::write(&toml_file, "key = \"value\"\n").expect("write toml file");
        let toml_decision = decide_file(&toml_file, &repo_root, &config);
        assert_eq!(toml_decision.decision, FileDecisionOutcome::Include);
        assert_eq!(
            toml_decision.reason,
            FileDecisionReason::AllowedExtension {
                extension: ".toml".to_string()
            }
        );

        let cjs_file = repo_root.join("docs/release.cjs");
        fs::write(&cjs_file, "module.exports = {}\n").expect("write cjs file");
        let cjs_decision = decide_file(&cjs_file, &repo_root, &config);
        assert_eq!(cjs_decision.decision, FileDecisionOutcome::Include);
        assert_eq!(
            cjs_decision.reason,
            FileDecisionReason::AllowedExtension {
                extension: ".cjs".to_string()
            }
        );

        for (rel_path, contents, extension) in [
            ("docs/module.mjs", "export const v = 1;\n", ".mjs"),
            ("docs/module.mts", "export const v: number = 1;\n", ".mts"),
            ("docs/module.cts", "export const v: number = 1;\n", ".cts"),
            ("docs/types.pyi", "def f(x: int) -> int: ...\n", ".pyi"),
            ("docs/settings.cfg", "[tool]\nname=value\n", ".cfg"),
            ("docs/pom.xml", "<project></project>\n", ".xml"),
            ("go.mod", "module example.com/app\n", ".mod"),
            ("go.sum", "example.com/mod v1.0.0 h1:abc\n", ".sum"),
            ("build.gradle", "plugins { id 'java' }\n", ".gradle"),
            ("docs/App.vue", "<template>hello</template>\n", ".vue"),
            ("docs/Upper.VUE", "<template>hello</template>\n", ".vue"),
        ] {
            let path = repo_root.join(rel_path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("mkdir");
            }
            fs::write(&path, contents).expect("write supported extension file");
            let decision = decide_file(&path, &repo_root, &config);
            assert_eq!(decision.decision, FileDecisionOutcome::Include);
            assert_eq!(
                decision.reason,
                FileDecisionReason::AllowedExtension {
                    extension: extension.to_string()
                }
            );
        }
    }

    #[test]
    fn decide_file_respects_gitignore() {
        let repo = TempDir::new().expect("temp repo");
        let repo_root = repo.path().canonicalize().expect("canonical repo root");
        let ignore_path = repo_root.join(".gitignore");
        fs::write(&ignore_path, "ignored.md\n").expect("write gitignore");
        let file = repo_root.join("ignored.md");
        fs::write(&file, "ignore me\n").expect("write file");

        let config = IndexConfig::with_overrides(
            &repo_root,
            Some(repo_root.join(".docdex-state")),
            Vec::new(),
            Vec::new(),
            true,
        )
        .expect("config");
        let decision = decide_file(&file, &repo_root, &config);
        assert_eq!(decision.decision, FileDecisionOutcome::Exclude);
        assert_eq!(decision.reason, FileDecisionReason::IgnoredByPattern);
    }

    #[test]
    fn decide_file_scopes_nested_gitignore() {
        let repo = TempDir::new().expect("temp repo");
        let repo_root = repo.path().canonicalize().expect("canonical repo root");
        let root_file = repo_root.join("README.md");
        fs::write(&root_file, "hello\n").expect("write root file");

        let nested_dir = repo_root.join("nested");
        fs::create_dir_all(&nested_dir).expect("mkdir");
        fs::write(nested_dir.join(".gitignore"), "*\n").expect("write nested gitignore");
        let nested_file = nested_dir.join("notes.md");
        fs::write(&nested_file, "ignore me\n").expect("write nested file");

        let config = IndexConfig::with_overrides(
            &repo_root,
            Some(repo_root.join(".docdex-state")),
            Vec::new(),
            Vec::new(),
            true,
        )
        .expect("config");

        let root_decision = decide_file(&root_file, &repo_root, &config);
        assert_eq!(root_decision.decision, FileDecisionOutcome::Include);

        let nested_decision = decide_file(&nested_file, &repo_root, &config);
        assert_eq!(nested_decision.decision, FileDecisionOutcome::Exclude);
        assert_eq!(nested_decision.reason, FileDecisionReason::IgnoredByPattern);
    }

    #[test]
    fn decide_file_respects_docdexignore() {
        let repo = TempDir::new().expect("temp repo");
        let repo_root = repo.path().canonicalize().expect("canonical repo root");
        let ignore_path = repo_root.join(".docdexignore");
        fs::write(&ignore_path, "docs/private/\n").expect("write docdexignore");
        let file = repo_root.join("docs/private/notes.md");
        fs::create_dir_all(file.parent().expect("parent dir")).expect("mkdir");
        fs::write(&file, "ignore me\n").expect("write file");

        let config = IndexConfig::with_overrides(
            &repo_root,
            Some(repo_root.join(".docdex-state")),
            Vec::new(),
            Vec::new(),
            true,
        )
        .expect("config");
        let decision = decide_file(&file, &repo_root, &config);
        assert_eq!(decision.decision, FileDecisionOutcome::Exclude);
        assert_eq!(decision.reason, FileDecisionReason::IgnoredByPattern);
    }
}

fn hold_after_state_dir_created() {
    let Ok(value) = std::env::var("DOCDEX_TEST_HOLD_AFTER_STATE_DIR_CREATED_MS") else {
        return;
    };
    let Ok(ms) = value.trim().parse::<u64>() else {
        return;
    };
    static HOLD_ONCE: Once = Once::new();
    HOLD_ONCE.call_once(|| std::thread::sleep(std::time::Duration::from_millis(ms)));
}

pub(crate) fn ensure_state_dir_secure(path: &Path) -> Result<()> {
    crate::state_layout::ensure_state_dir_secure(path)
}

fn normalize_for_error(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn known_canonical_path_from_repo_meta(index_state_dir: &Path) -> Option<String> {
    if index_state_dir.file_name().and_then(|s| s.to_str())? != "index" {
        return None;
    }
    let state_key_dir = index_state_dir.parent()?;
    let state_key = state_key_dir.file_name()?.to_string_lossy().to_string();
    let repos_dir = state_key_dir.parent()?;
    if repos_dir.file_name().and_then(|s| s.to_str())? != "repos" {
        return None;
    }
    let base_dir = repos_dir.parent()?;
    let registry_path = base_dir.join("repos").join("repo_registry.json");
    if let Ok(raw) = fs::read_to_string(&registry_path) {
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(repos) = parsed.get("repos").and_then(|v| v.as_object()) {
                for entry in repos.values() {
                    let entry_state_key = entry.get("state_key").and_then(|v| v.as_str())?;
                    if entry_state_key == state_key {
                        return entry
                            .get("canonical_path")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                    }
                }
            }
        }
    }
    None
}

fn canonical_path_from_repo_meta(
    repo_root: &Path,
    index_state_dir: Option<&Path>,
) -> Option<String> {
    if let Some(index_state_dir) = index_state_dir {
        if index_state_dir.file_name().and_then(|s| s.to_str())? == "index" {
            let state_key_dir = index_state_dir.parent()?;
            let meta_path = state_key_dir.join("repo_meta.json");
            if let Ok(raw) = fs::read_to_string(&meta_path) {
                if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(path) = parsed.get("canonical_path").and_then(|v| v.as_str()) {
                        return Some(path.to_string());
                    }
                }
            }
        }
    }

    let workspace_meta = repo_root.join(".docdex").join("repo_meta.json");
    if let Ok(raw) = fs::read_to_string(&workspace_meta) {
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(path) = parsed.get("canonical_path").and_then(|v| v.as_str()) {
                return Some(path.to_string());
            }
        }
    }

    let legacy_meta = repo_root.join("repo_meta.json");
    let raw = fs::read_to_string(&legacy_meta).ok()?;
    let parsed = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    parsed
        .get("canonical_path")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn missing_repo_path_error(repo_root: &Path) -> AppError {
    AppError::new(ERR_MISSING_REPO_PATH, "repo path not found").with_details(repo_resolution_details(
        normalize_for_error(repo_root),
        None,
        None,
        vec![
            "Repo may have moved or been renamed.".to_string(),
            "Re-run with the repo's current path.".to_string(),
            format!(
                "If you previously indexed this repo, you may need to reindex after moving it: `docdexd index --repo {}`.",
                normalize_for_error(repo_root)
            ),
        ],
    ))
}

fn stale_index_error(state_dir: &Path, repo_root: Option<&Path>) -> AppError {
    let reindex_hint = repo_root
        .map(|root| format!("docdexd index --repo {}", normalize_for_error(root)))
        .unwrap_or_else(|| "docdexd index --repo <repo>".to_string());
    AppError::new(
        ERR_STALE_INDEX,
        format!(
            "index schema mismatch at {}; reindex with `{}`",
            state_dir.display(),
            reindex_hint
        ),
    )
    .with_details(serde_json::json!({
        "staleIndex": true,
        "stateDir": state_dir.display().to_string(),
        "reindexHint": reindex_hint,
    }))
}

fn is_stale_index_error(err: &anyhow::Error) -> bool {
    err.downcast_ref::<AppError>()
        .map(|app| app.code == ERR_STALE_INDEX)
        .unwrap_or(false)
}

fn repo_state_mismatch_error(
    repo_root: &Path,
    index_state_dir: Option<&Path>,
    identity: &crate::repo_manager::RepoIdentityError,
) -> AppError {
    let attempted_fingerprint = crate::repo_manager::repo_fingerprint_sha256(repo_root).ok();
    let mut known_canonical_path = index_state_dir.and_then(known_canonical_path_from_repo_meta);
    if known_canonical_path.is_none() {
        known_canonical_path = canonical_path_from_repo_meta(repo_root, index_state_dir);
    }
    if let crate::repo_manager::RepoIdentityError::CanonicalPathCollision {
        canonical_path, ..
    } = identity
    {
        known_canonical_path = Some(canonical_path.clone());
    }
    if let crate::repo_manager::RepoIdentityError::ReassociationRequired {
        registered_canonical_path,
        ..
    } = identity
    {
        known_canonical_path = Some(registered_canonical_path.clone());
    }
    AppError::new(
        ERR_REPO_STATE_MISMATCH,
        "repo state mismatch; refusing to associate this repo with the existing state directory",
    )
    .with_details(repo_resolution_details(
        normalize_for_error(repo_root),
        attempted_fingerprint,
        known_canonical_path,
        vec![
            "Repo may have moved or been renamed.".to_string(),
            "Verify you are using the correct `--repo` and `--state-dir` combination.".to_string(),
            "Run: `docdexd repo inspect --repo <repo> --state-dir <shared_state_dir>` to see the repo fingerprint and any known canonical/alias mappings.".to_string(),
            "To explicitly re-associate a moved repo to existing shared state, run: `docdexd repo reassociate --repo <new_path> --state-dir <shared_state_dir> --old-path <knownCanonicalPath>` (or `--fingerprint <attemptedFingerprint>`)."
                .to_string(),
            "Do not reuse a shared `--state-dir` across unrelated repos; choose a different state dir or clear the conflicting state."
                .to_string(),
        ],
    ))
}

/// True when `candidate` is Docdex's own global state directory rather than a
/// state directory the caller chose to keep inside the repository.
///
/// The "state dir lives inside the repo" shortcut exists for a repo-local
/// `.docdex` directory. It misfires when the indexed repository *is* the home
/// directory, because `~/.docdex/state` is then a subdirectory of the repo
/// root: scoping is skipped and every file lands in the unscoped root
/// `symbols.db`, shared with every other unscoped repo.
fn is_global_state_base(candidate: &Path) -> bool {
    let Ok(global) = crate::state_paths::default_state_base_dir() else {
        return false;
    };
    let normalized = candidate.canonicalize();
    let candidate = normalized.as_deref().unwrap_or(candidate);
    let global_normalized = global.canonicalize();
    let global = global_normalized.as_deref().unwrap_or(global.as_path());
    // The state base itself, and the docdex data root that contains it.
    candidate == global || global.parent().is_some_and(|root| candidate == root)
}

fn resolve_state_dir(repo_root: &Path, state_dir: Option<PathBuf>) -> Result<PathBuf> {
    if !repo_root.exists() {
        return Err(missing_repo_path_error(repo_root).into());
    }
    if !repo_root.is_dir() {
        return Err(AppError::new(
            ERR_INVALID_ARGUMENT,
            format!("repo root is not a directory: {}", repo_root.display()),
        )
        .into());
    }

    match state_dir {
        Some(custom) if custom.is_absolute() => {
            // Guardrail: when an absolute state dir is provided outside the repo root,
            // treat it as a shared *base* directory and scope all state under a repo id.
            // This prevents accidental cross-repo mixing when the same `--state-dir` is
            // used across multiple repos.
            let repo_root = repo_root
                .canonicalize()
                .unwrap_or_else(|_| repo_root.to_path_buf());
            if custom.starts_with(&repo_root) && !is_global_state_base(&custom) {
                return Ok(custom);
            }
            match crate::repo_manager::resolve_shared_index_state_dir(&repo_root, &custom) {
                Ok(path) => Ok(path),
                Err(err) => {
                    if let Some(identity) =
                        err.downcast_ref::<crate::repo_manager::RepoIdentityError>()
                    {
                        let index_dir_hint = match identity {
                            crate::repo_manager::RepoIdentityError::StateMetaFingerprintMismatch { state_key, .. } => {
                                Some(custom.join("repos").join(state_key).join("index"))
                            }
                            crate::repo_manager::RepoIdentityError::StateKeyConflict {
                                existing_state_key,
                                ..
                            } => Some(custom.join("repos").join(existing_state_key).join("index")),
                            _ => None,
                        };
                        return Err(repo_state_mismatch_error(
                            &repo_root,
                            index_dir_hint.as_deref(),
                            identity,
                        )
                        .into());
                    }
                    Err(err)
                }
            }
        }
        Some(custom) => Ok(repo_root.join(custom)),
        None => {
            let base_dir = crate::state_paths::default_state_base_dir()?;
            let repo_root = repo_root
                .canonicalize()
                .unwrap_or_else(|_| repo_root.to_path_buf());
            crate::repo_manager::resolve_shared_index_state_dir(&repo_root, &base_dir)
        }
    }
}

fn purge_unprotected_code_intelligence_state(state_dir: &Path) {
    let mut candidates = vec![state_dir.join("symbols.db"), impact_graph_path(state_dir)];
    if state_dir.file_name().and_then(|name| name.to_str()) == Some("index") {
        if let Some(repo_state_root) = state_dir.parent() {
            candidates.push(repo_state_root.join("symbols.db"));
        }
    }
    for path in candidates {
        if path.exists() {
            if let Err(err) = fs::remove_file(&path) {
                warn!(
                    target: "docdexd",
                    error = ?err,
                    path = %path.display(),
                    "failed to remove unprotected code-intelligence state for encrypted repository"
                );
            }
        }
    }
}

fn normalize_prefix(input: &str) -> String {
    let mut cleaned = input
        .replace('\\', "/")
        .trim()
        .trim_start_matches('/')
        .to_lowercase();
    if cleaned.is_empty() {
        return String::new();
    }
    if !cleaned.ends_with('/') {
        cleaned.push('/');
    }
    cleaned
}

fn summarize(content: &str) -> String {
    let cleaned = strip_front_matter(content);
    let segments = collect_segments(cleaned, MAX_SUMMARY_SEGMENTS);
    if segments.is_empty() {
        let collapsed = collapse_whitespace(cleaned);
        let (truncated, was_truncated) = truncate_to_limit(&collapsed, MAX_SUMMARY_CHARS);
        return if was_truncated { truncated } else { collapsed };
    }
    let mut summary = String::new();
    let mut awaiting_break_after_heading = false;
    for segment in segments {
        if summary.is_empty() {
            summary.push_str(&segment.text);
            awaiting_break_after_heading = segment.is_heading;
            continue;
        }
        if awaiting_break_after_heading {
            summary.push_str(" — ");
            awaiting_break_after_heading = false;
        } else {
            summary.push(' ');
        }
        summary.push_str(&segment.text);
        if summary.chars().count() >= MAX_SUMMARY_CHARS {
            break;
        }
    }
    let summary = summary.trim().to_string();
    if summary.is_empty() {
        let fallback = cleaned
            .split_whitespace()
            .take(60)
            .collect::<Vec<_>>()
            .join(" ");
        let (truncated, was_truncated) = truncate_to_limit(&fallback, MAX_SUMMARY_CHARS);
        return if was_truncated { truncated } else { fallback };
    }
    let (truncated, was_truncated) = truncate_to_limit(&summary, MAX_SUMMARY_CHARS);
    if was_truncated {
        truncated
    } else {
        summary
    }
}

fn strip_front_matter(content: &str) -> &str {
    let text = content.trim_start_matches('\u{feff}');
    if !text.starts_with("---") {
        return text;
    }
    let mut iter = text.split_inclusive('\n');
    let Some(first_line) = iter.next() else {
        return text;
    };
    if first_line.trim_end() != "---" {
        return text;
    }
    let mut offset = first_line.len();
    for line in iter {
        offset += line.len();
        if line.trim_end() == "---" {
            let remainder = text[offset..].trim_start_matches(|c| c == '\n' || c == '\r');
            return remainder;
        }
    }
    text
}

#[derive(Clone)]
struct Segment {
    text: String,
    is_heading: bool,
}

fn collect_segments(text: &str, max_segments: usize) -> Vec<Segment> {
    let mut segments = Vec::with_capacity(max_segments);
    let mut buffer: Vec<String> = Vec::new();
    let mut in_code_block = false;
    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if is_code_fence(trimmed) {
            in_code_block = !in_code_block;
            continue;
        }
        if in_code_block {
            continue;
        }
        if trimmed.is_empty() {
            push_buffer_segment(&mut segments, &mut buffer, max_segments);
            if segments.len() >= max_segments {
                break;
            }
            continue;
        }
        let Some((normalized, is_heading)) = normalize_line(trimmed) else {
            continue;
        };
        if is_heading {
            push_buffer_segment(&mut segments, &mut buffer, max_segments);
            if segments.len() >= max_segments {
                break;
            }
            segments.push(Segment {
                text: normalized,
                is_heading: true,
            });
            if segments.len() >= max_segments {
                break;
            }
        } else {
            buffer.push(normalized);
        }
    }
    if segments.len() < max_segments {
        push_buffer_segment(&mut segments, &mut buffer, max_segments);
    }
    segments
}

fn push_buffer_segment(segments: &mut Vec<Segment>, buffer: &mut Vec<String>, max_segments: usize) {
    if buffer.is_empty() {
        return;
    }
    let joined = buffer.join(" ");
    buffer.clear();
    if joined.trim().is_empty() {
        return;
    }
    if segments.len() >= max_segments {
        return;
    }
    let collapsed = collapse_whitespace(&joined);
    if collapsed.is_empty() {
        return;
    }
    segments.push(Segment {
        text: collapsed,
        is_heading: false,
    });
}

fn normalize_line(line: &str) -> Option<(String, bool)> {
    let mut text = line.trim();
    if text.is_empty() {
        return None;
    }
    let mut is_heading = false;
    if text.starts_with('#') {
        is_heading = true;
        text = text.trim_start_matches('#').trim_start();
    }
    while text.starts_with('>') {
        text = text[1..].trim_start();
    }
    text = strip_list_prefix(text);
    if text.is_empty() {
        return None;
    }
    let mut owned = text.to_string();
    owned = MARKDOWN_LINK_RE.replace_all(&owned, "$1").into_owned();
    owned = INLINE_CODE_RE.replace_all(&owned, "$1").into_owned();
    owned = HTML_TAG_RE.replace_all(&owned, "").into_owned();
    owned = owned.replace('`', "");
    let collapsed = collapse_whitespace(&owned);
    if collapsed.is_empty() {
        return None;
    }
    Some((collapsed, is_heading))
}

fn strip_list_prefix(text: &str) -> &str {
    let working = text.trim_start();
    for prefix in &["- [ ]", "- [x]", "- [X]", "* [ ]", "* [x]", "* [X]"] {
        if starts_with_case_insensitive(working, prefix) {
            let (_, rest) = working.split_at(prefix.len());
            return rest.trim_start();
        }
    }
    for prefix in &["- ", "* ", "+ "] {
        if working.starts_with(prefix) {
            let (_, rest) = working.split_at(prefix.len());
            return rest.trim_start();
        }
    }
    if let Some(mat) = ORDERED_LIST_RE.find(working) {
        let rest = working[mat.end()..].trim_start_matches(|c: char| c == ')' || c == '.');
        return rest.trim_start();
    }
    working
}

fn starts_with_case_insensitive(value: &str, prefix: &str) -> bool {
    value
        .get(0..prefix.len())
        .map(|candidate| candidate.eq_ignore_ascii_case(prefix))
        .unwrap_or(false)
}

fn is_code_fence(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("```") || trimmed.starts_with("~~~")
}

fn collapse_whitespace(text: &str) -> String {
    MULTISPACE_RE.replace_all(text, " ").trim().to_string()
}

fn truncate_to_limit(text: &str, max_chars: usize) -> (String, bool) {
    if max_chars == 0 {
        return (String::new(), true);
    }
    let char_count = text.chars().count();
    if char_count <= max_chars {
        return (text.to_string(), false);
    }
    let take_chars = max_chars.saturating_sub(1);
    let mut truncated = String::new();
    for (idx, ch) in text.chars().enumerate() {
        if idx >= take_chars {
            break;
        }
        truncated.push(ch);
    }
    while truncated
        .chars()
        .last()
        .map(|c| c.is_whitespace())
        .unwrap_or(false)
    {
        truncated.pop();
    }
    truncated.push('…');
    (truncated, true)
}

fn preview_snippet_from_indexed_body(
    body: &str,
    max_lines: usize,
) -> Option<(String, bool, usize, usize)> {
    let mut lines = body.lines().enumerate();
    let preview: Vec<_> = lines
        .by_ref()
        .take(max_lines)
        .filter_map(|(index, line)| {
            let line = line.trim();
            (!line.is_empty()).then(|| (index + 1, line.to_owned()))
        })
        .collect();
    let has_more = lines.next().is_some();
    let (text, truncated, start, end) = line_safe_snippet_from_lines(&preview, MAX_SNIPPET_CHARS);
    start
        .zip(end)
        .map(|(start, end)| (text, truncated || has_more, start, end))
}

fn line_safe_snippet_from_lines(
    lines: &[(usize, String)],
    max_chars: usize,
) -> (String, bool, Option<usize>, Option<usize>) {
    if lines.is_empty() {
        return (String::new(), false, None, None);
    }
    let mut selected: Vec<(usize, String)> = Vec::new();
    let mut used_chars = 0usize;
    let mut truncated = false;
    for (line_no, line) in lines {
        if max_chars == 0 {
            truncated = true;
            break;
        }
        let line_text = line.trim_end();
        let line_len = line_text.chars().count();
        let extra = if selected.is_empty() { 0 } else { 1 };
        if !selected.is_empty() && used_chars + extra + line_len > max_chars {
            truncated = true;
            break;
        }
        if selected.is_empty() && line_len > max_chars {
            selected.push((*line_no, line_text.to_string()));
            truncated = lines.len() > 1;
            break;
        }
        selected.push((*line_no, line_text.to_string()));
        used_chars += line_len + extra;
    }
    if selected.is_empty() {
        return (String::new(), truncated, None, None);
    }
    if selected.len() < lines.len() {
        truncated = true;
    }
    let mut snippet = selected
        .iter()
        .map(|(_, line)| line.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if truncated && !snippet.is_empty() && !snippet.ends_with('…') {
        snippet.push('\n');
        snippet.push('…');
    }
    let start_line = selected.first().map(|(line_no, _)| *line_no);
    let end_line = selected.last().map(|(line_no, _)| *line_no);
    (snippet, truncated, start_line, end_line)
}

fn line_safe_snippet_for_fragment(
    body: &str,
    fragment: &str,
    max_chars: usize,
) -> Option<(String, bool, usize, usize)> {
    let (start_line, end_line) = line_range_for_fragment(body, fragment)?;
    let lines = body
        .lines()
        .enumerate()
        .take(end_line)
        .skip(start_line - 1)
        .map(|(idx, line)| (idx + 1, line.to_string()))
        .collect::<Vec<_>>();
    let (snippet, truncated, safe_start, safe_end) =
        line_safe_snippet_from_lines(&lines, max_chars);
    if snippet.trim().is_empty() {
        return None;
    }
    let start = safe_start.unwrap_or(start_line);
    let end = safe_end.unwrap_or(end_line);
    Some((snippet, truncated, start, end))
}

fn line_safe_snippet_for_query(
    body: &str,
    query: &str,
    max_chars: usize,
) -> Option<(String, bool, usize, usize)> {
    let terms = query_terms(query);
    if terms.is_empty() {
        return line_safe_snippet_preview_from_text(body, max_chars);
    }
    let lowered_terms = terms
        .into_iter()
        .map(|term| term.to_ascii_lowercase())
        .collect::<Vec<_>>();
    let lines = body
        .lines()
        .enumerate()
        .map(|(idx, line)| (idx + 1, line.trim()))
        .collect::<Vec<_>>();
    let Some((idx, _)) = lines.iter().enumerate().find(|(_, (_, line))| {
        let lowered = line.to_ascii_lowercase();
        lowered_terms.iter().any(|term| lowered.contains(term))
    }) else {
        return line_safe_snippet_preview_from_text(body, max_chars);
    };
    let start_idx = idx.saturating_sub(1);
    let end_idx = (idx + 2).min(lines.len().saturating_sub(1));
    let selected = lines[start_idx..=end_idx]
        .iter()
        .filter_map(|(line_no, line)| {
            if line.is_empty() {
                None
            } else {
                Some((*line_no, (*line).to_string()))
            }
        })
        .collect::<Vec<_>>();
    if selected.is_empty() {
        return line_safe_snippet_preview_from_text(body, max_chars);
    }
    let (text, truncated, start_line, end_line) =
        line_safe_snippet_from_lines(&selected, max_chars);
    Some((
        text,
        truncated,
        start_line.unwrap_or(selected[0].0),
        end_line.unwrap_or(selected[0].0),
    ))
}

fn line_safe_snippet_preview_from_text(
    body: &str,
    max_chars: usize,
) -> Option<(String, bool, usize, usize)> {
    let preview_lines = body
        .lines()
        .enumerate()
        .filter_map(|(idx, line)| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some((idx + 1, trimmed.to_string()))
            }
        })
        .take(FALLBACK_PREVIEW_LINES)
        .collect::<Vec<_>>();
    if preview_lines.is_empty() {
        return None;
    }
    let (text, truncated, start_line, end_line) =
        line_safe_snippet_from_lines(&preview_lines, max_chars);
    if text.trim().is_empty() {
        return None;
    }
    Some((
        text,
        truncated,
        start_line.unwrap_or(preview_lines[0].0),
        end_line.unwrap_or(preview_lines[0].0),
    ))
}

fn query_terms(query: &str) -> Vec<String> {
    static TERM_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"[A-Za-z0-9_]{2,}").expect("query term regex"));
    TERM_RE
        .find_iter(query)
        .map(|mat| mat.as_str().to_string())
        .take(8)
        .collect()
}

fn is_safe_rel_path(rel_path: &str) -> bool {
    let path = Path::new(rel_path);
    if path.is_absolute() {
        return false;
    }
    path.components()
        .all(|component| matches!(component, Component::CurDir | Component::Normal(_)))
}

fn is_conjunctive_query(parser: &QueryParser, raw: &str, query: &dyn Query) -> bool {
    let unboosted;
    let query = if query.is::<BoostQuery>() {
        // BoostQuery changes scoring only and exposes no inner query. Inspect
        // a separate unboosted query built with the same parser and fields.
        let Ok(mut ast) = query_grammar::parse_query(raw) else {
            return false;
        };
        while let UserInputAst::Boost(inner, _) = ast {
            ast = *inner;
        }
        let Ok(probe) = parser.build_query_from_user_input_ast(ast) else {
            return false;
        };
        unboosted = probe;
        unboosted.as_ref()
    } else {
        query
    };
    query.downcast_ref::<BooleanQuery>().is_some_and(|query| {
        query
            .clauses()
            .iter()
            .filter(|(occur, _)| *occur == Occur::Must)
            .take(2)
            .count()
            == 2
    })
}

fn sanitize_query(input: &str) -> String {
    let cleaned: String = input
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c.is_whitespace() || c == '_' {
                c
            } else {
                ' '
            }
        })
        .collect();
    cleaned
        .split_whitespace()
        .filter(|token| !token.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn estimate_tokens(text: &str) -> u64 {
    text.split_whitespace().count() as u64
}

static MARKDOWN_LINK_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\[([^\]]+)\]\([^)]+\)").unwrap());
static INLINE_CODE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"`([^`]+)`").unwrap());
static HTML_TAG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]+>").unwrap());
static MULTISPACE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());
static ORDERED_LIST_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(?:\d+[\.)])+").unwrap());

fn line_range_for_fragment(body: &str, fragment: &str) -> Option<(usize, usize)> {
    if fragment.is_empty() {
        return None;
    }
    if let Some(idx) = body.find(fragment) {
        let prefix = &body[..idx];
        let start_line = prefix.bytes().filter(|&byte| byte == b'\n').count() + 1;
        let lines_in_fragment = fragment.lines().count().max(1);
        let end_line = start_line + lines_in_fragment - 1;
        return Some((start_line, end_line));
    }
    // fallback: match on first/last non-empty lines of the fragment
    let frag_lines: Vec<&str> = fragment.lines().filter(|l| !l.trim().is_empty()).collect();
    if frag_lines.is_empty() {
        return None;
    }
    let body_lines: Vec<&str> = body.lines().collect();
    let first = frag_lines.first().copied().unwrap_or("");
    let last = frag_lines.last().copied().unwrap_or(first);
    let mut start_line = None;
    for (idx, line) in body_lines.iter().enumerate() {
        if line.contains(first) {
            start_line = Some(idx + 1);
            break;
        }
    }
    let Some(start) = start_line else {
        return None;
    };
    let mut end_line_val = start;
    for (idx, line) in body_lines.iter().enumerate().skip(start - 1) {
        if line.contains(last) {
            end_line_val = idx + 1;
            break;
        }
    }
    Some((start, end_line_val))
}

fn sort_hits_deterministically(hits: &mut [Hit]) {
    hits.sort_by(|a, b| {
        let score_cmp = b.score.total_cmp(&a.score);
        if score_cmp != Ordering::Equal {
            return score_cmp;
        }
        let path_cmp = a.rel_path.cmp(&b.rel_path);
        if path_cmp != Ordering::Equal {
            return path_cmp;
        }
        a.doc_id.cmp(&b.doc_id)
    });
}

#[cfg(test)]
mod tests {
    use super::{
        resolve_state_dir, sort_hits_deterministically, DocSnapshot, DocumentKind, Hit,
        IndexConfig, Indexer, IndexingGate,
    };
    use anyhow::Result;
    use std::fs;
    use std::sync::{mpsc, Arc, Barrier};
    use std::time::Duration;
    use tempfile::TempDir;

    fn hit(doc_id: &str, rel_path: &str, score: f32) -> Hit {
        Hit {
            content_verification: Default::default(),
            doc_id: doc_id.to_string(),
            rel_path: rel_path.to_string(),
            path: rel_path.to_string(),
            kind: DocumentKind::Doc,
            doc_type: None,
            score,
            summary: String::new(),
            snippet: String::new(),
            token_estimate: 0,
            snippet_origin: None,
            snippet_truncated: None,
            line_start: None,
            line_end: None,
            score_breakdown: None,
            provenance: None,
            retrieval_explanation: None,
        }
    }

    #[tokio::test]
    async fn reconciliation_preserves_unchanged_segments_and_detects_offline_changes() -> Result<()>
    {
        let repo = tempfile::TempDir::new()?;
        let state = tempfile::TempDir::new()?;
        fs::write(repo.path().join("one.rs"), "pub fn original() {}")?;
        fs::write(repo.path().join("two.rs"), "pub fn retained() {}")?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_path_buf()),
            vec![],
            vec![],
            true,
        )?;
        let indexer = Indexer::with_config(repo.path().to_path_buf(), config.clone())?;
        indexer.reindex_all().await?;
        indexer.reconcile_all().await?; // include optional generated workspace metadata
        let metadata = fs::read(indexer.state_dir().join("meta.json"))?;
        indexer.reconcile_all().await?;
        assert_eq!(metadata, fs::read(indexer.state_dir().join("meta.json"))?);
        // An unrelated ingest must not hide a prior offline change.
        fs::write(repo.path().join("one.rs"), "pub fn updated_sentinel() {}")?;
        fs::write(repo.path().join("three.rs"), "pub fn inserted() {}")?;
        indexer.ingest_file(repo.path().join("three.rs")).await?;
        assert!(indexer.needs_reconciliation()?);
        fs::remove_file(repo.path().join("two.rs"))?;
        indexer.reconcile_all().await?;
        assert!(!indexer.needs_reconciliation()?);
        assert!(indexer
            .read_symbols("one.rs")?
            .unwrap()
            .symbols
            .iter()
            .any(|s| s.name == "updated_sentinel"));
        assert!(indexer.read_symbols("two.rs")?.is_none());
        drop(indexer);
        let reopened = Indexer::with_config(repo.path().to_path_buf(), config)?;
        assert!(!reopened.needs_reconciliation()?);
        Ok(())
    }

    #[test]
    fn deterministic_sorting_orders_by_score_then_path_then_doc_id() {
        let mut hits = vec![
            hit("b", "docs/b.md", 1.0),
            hit("a", "docs/a.md", 1.0),
            hit("z", "docs/c.md", 2.0),
            hit("c", "docs/a.md", 1.0),
        ];
        sort_hits_deterministically(&mut hits);
        let ordered = hits
            .iter()
            .map(|h| (h.score, h.rel_path.as_str(), h.doc_id.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            ordered,
            vec![
                (2.0, "docs/c.md", "z"),
                (1.0, "docs/a.md", "a"),
                (1.0, "docs/a.md", "c"),
                (1.0, "docs/b.md", "b"),
            ]
        );
    }

    #[test]
    fn indexing_gate_serializes_waiters_and_releases_after_panic() -> Result<()> {
        let gate = Arc::new(IndexingGate::new());
        let release_first = Arc::new(Barrier::new(2));
        let (entered_tx, entered_rx) = mpsc::channel();

        let first_gate = gate.clone();
        let first_release = release_first.clone();
        let first_tx = entered_tx.clone();
        let first = std::thread::spawn(move || {
            let _guard = first_gate.acquire().expect("first gate acquisition");
            first_tx.send("first").expect("signal first acquisition");
            first_release.wait();
        });
        assert_eq!(entered_rx.recv_timeout(Duration::from_secs(1))?, "first");

        let second_gate = gate.clone();
        let second = std::thread::spawn(move || {
            let _guard = second_gate.acquire().expect("second gate acquisition");
            entered_tx
                .send("second")
                .expect("signal second acquisition");
        });
        assert!(
            entered_rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "second waiter entered while the first guard was held"
        );
        release_first.wait();
        assert_eq!(entered_rx.recv_timeout(Duration::from_secs(1))?, "second");
        first.join().expect("first indexing thread");
        second.join().expect("second indexing thread");

        let panic_gate = gate.clone();
        let panic_result = std::panic::catch_unwind(move || {
            let _guard = panic_gate.acquire().expect("panic gate acquisition");
            panic!("simulated indexing panic");
        });
        assert!(panic_result.is_err());
        let _guard = gate.acquire()?;
        Ok(())
    }

    #[test]
    fn incremental_mutations_share_the_rebuild_gate() -> Result<()> {
        let repo = TempDir::new()?;
        let state = TempDir::new()?;
        let path = repo.path().join("gate.md");
        std::fs::write(&path, "# INCREMENTAL_GATE_NEEDLE\n")?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_path_buf()),
            Vec::new(),
            Vec::new(),
            true,
        )?;
        let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;

        let ingest_gate = indexer.indexing_gate.acquire()?;
        let ingest_indexer = indexer.clone();
        let ingest_path = path.clone();
        let (ingest_tx, ingest_rx) = mpsc::channel();
        let ingest_thread = std::thread::spawn(move || {
            ingest_tx
                .send(ingest_indexer.ingest_file_blocking(ingest_path))
                .expect("send ingest result");
        });
        assert!(
            ingest_rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "incremental ingest bypassed the rebuild gate"
        );
        drop(ingest_gate);
        ingest_rx.recv_timeout(Duration::from_secs(2))??;
        ingest_thread.join().expect("join ingest thread");
        assert_eq!(indexer.search("INCREMENTAL_GATE_NEEDLE", 5)?.len(), 1);

        std::fs::remove_file(&path)?;
        let delete_gate = indexer.indexing_gate.acquire()?;
        let delete_indexer = indexer.clone();
        let delete_path = path.clone();
        let (delete_tx, delete_rx) = mpsc::channel();
        let delete_thread = std::thread::spawn(move || {
            delete_tx
                .send(delete_indexer.delete_file_blocking(delete_path))
                .expect("send delete result");
        });
        assert!(
            delete_rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "incremental delete bypassed the rebuild gate"
        );
        drop(delete_gate);
        delete_rx.recv_timeout(Duration::from_secs(2))??;
        delete_thread.join().expect("join delete thread");
        assert!(indexer.search("INCREMENTAL_GATE_NEEDLE", 5)?.is_empty());
        Ok(())
    }

    #[test]
    fn search_filters_missing_repo_docs() -> Result<()> {
        let repo = TempDir::new()?;
        let state = TempDir::new()?;
        let docs = repo.path().join("docs");
        std::fs::create_dir_all(&docs)?;
        let doomed = docs.join("deleted.md");
        std::fs::write(&doomed, "# Deleted\nSTALE_SEARCH_NEEDLE\n")?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_path_buf()),
            Vec::new(),
            Vec::new(),
            true,
        )?;
        let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;
        indexer.ensure_indexed_blocking()?;

        assert_eq!(indexer.search("STALE_SEARCH_NEEDLE", 5)?.len(), 1);

        std::fs::remove_file(&doomed)?;

        assert!(indexer.search("STALE_SEARCH_NEEDLE", 5)?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn list_docs_has_stable_pages_and_page_invariant_total_across_segments() -> Result<()> {
        let repo = TempDir::new()?;
        let state = TempDir::new()?;
        let first = repo.path().join("z.md");
        std::fs::write(&first, "# Zed\n")?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state.path().to_path_buf()),
            Vec::new(),
            Vec::new(),
            true,
        )?;
        let reopen_config = config.clone();
        let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;
        indexer.reindex_all_blocking()?;

        for (name, body) in [("a.md", "# Alpha\n"), ("m.md", "# Middle\n")] {
            let path = repo.path().join(name);
            std::fs::write(&path, body)?;
            indexer.ingest_file(path).await?;
        }
        assert!(
            indexer.stats()?.segments >= 2,
            "fixture must exercise pagination across multiple index segments"
        );

        let doc_ids = |docs: &[DocSnapshot]| {
            docs.iter()
                .map(|doc| doc.doc_id.clone())
                .collect::<Vec<_>>()
        };
        let (all, total) = indexer.list_docs(0, usize::MAX)?;
        assert_eq!(total, 3);
        assert_eq!(all.len(), 3);

        let mut paged_ids = Vec::new();
        for offset in 0..all.len() {
            let (page, page_total) = indexer.list_docs(offset, 1)?;
            assert_eq!(page_total, total, "total changed at offset {offset}");
            assert_eq!(page.len(), 1);
            paged_ids.extend(doc_ids(&page));
        }
        assert_eq!(paged_ids, doc_ids(&all));

        let (repeated, repeated_total) = indexer.list_docs(0, usize::MAX)?;
        assert_eq!(repeated_total, total);
        assert_eq!(doc_ids(&repeated), doc_ids(&all));

        let (empty_page, past_end_total) = indexer.list_docs(99, 1)?;
        assert!(empty_page.is_empty());
        assert_eq!(past_end_total, total);
        let (zero_limit_page, zero_limit_total) = indexer.list_docs(0, 0)?;
        assert!(zero_limit_page.is_empty());
        assert_eq!(zero_limit_total, total);

        drop(indexer);
        let reopened = Indexer::with_config_read_only(repo.path().to_path_buf(), reopen_config)?;
        let (after_reopen, after_reopen_total) = reopened.list_docs(0, usize::MAX)?;
        assert_eq!(after_reopen_total, total);
        assert_eq!(doc_ids(&after_reopen), doc_ids(&all));
        Ok(())
    }
    #[test]
    fn indexing_a_home_directory_does_not_write_to_the_global_state_base() -> Result<()> {
        let _guard = crate::setup::test_support::ENV_LOCK.lock();
        let home = TempDir::new()?;
        let previous_home = std::env::var("HOME").ok();
        std::env::set_var("HOME", home.path());

        // `~/.docdex/state` is a subdirectory of the home directory, so indexing
        // $HOME used to satisfy the "state dir lives inside the repo" shortcut,
        // skip scoping, and write the unscoped root symbols.db.
        let global_base = crate::state_paths::default_state_base_dir()?;
        std::fs::create_dir_all(&global_base)?;

        let resolved = resolve_state_dir(home.path(), Some(global_base.clone()));

        match previous_home {
            Some(value) => std::env::set_var("HOME", value),
            None => std::env::remove_var("HOME"),
        }

        let resolved = resolved?;
        assert_ne!(
            resolved, global_base,
            "state must be scoped, not written to the global base"
        );
        assert!(
            resolved.ends_with("index"),
            "expected a scoped repos/<key>/index dir, got {}",
            resolved.display()
        );
        Ok(())
    }

    #[test]
    fn a_repo_local_state_dir_is_still_used_verbatim() -> Result<()> {
        let repo = TempDir::new()?;
        // Canonicalize first: on macOS TempDir yields /var/... while the resolver
        // canonicalizes the repo root to /private/var/..., and the repo-local
        // shortcut compares the two with starts_with.
        let repo_root = repo.path().canonicalize()?;
        let inside = repo_root.join(".docdex-state");
        std::fs::create_dir_all(&inside)?;

        let resolved = resolve_state_dir(&repo_root, Some(inside.clone()))?;

        // The shortcut still applies to a genuinely repo-local directory.
        assert_eq!(resolved.canonicalize()?, inside.canonicalize()?);
        Ok(())
    }
}

#[cfg(test)]
mod snippet_integrity_tests {
    use super::{
        line_safe_snippet_for_fragment, line_safe_snippet_from_lines, DocAddress,
        QuerySnippetCache, MAX_INDEXED_QUERY_SNIPPETS, MAX_SNIPPET_CHARS,
    };

    #[test]
    fn query_snippets_are_scoped_to_the_snapshot_and_bounded() {
        let cache = QuerySnippetCache::default();
        let address = DocAddress::new(0, 0);
        let snippet = |text: &str| Some((text.to_string(), false, 1, 1));
        assert_eq!(
            cache.get_or_compute(1, address, "help", || snippet("old")),
            snippet("old")
        );
        assert_eq!(
            cache.get_or_compute(1, address, "help", || panic!("cache miss")),
            snippet("old")
        );
        assert_eq!(
            cache.get_or_compute(2, address, "help", || snippet("new")),
            snippet("new")
        );
        assert_eq!(
            cache.get_or_compute(1, address, "other", || snippet("other")),
            snippet("other")
        );
        assert_eq!(
            cache.get_or_compute(1, DocAddress::new(0, 1), "help", || snippet(
                "different address"
            )),
            snippet("different address")
        );
        for doc in 0..(2 * MAX_INDEXED_QUERY_SNIPPETS) as u32 {
            cache.get_or_compute(3, DocAddress::new(0, doc), "help", || snippet("current"));
        }
        assert_eq!(
            cache.0.iter().map(|s| s.lock().len()).sum::<usize>(),
            MAX_INDEXED_QUERY_SNIPPETS
        );
        assert_eq!(
            cache.get_or_compute(1, address, "help", || snippet("recomputed")),
            snippet("recomputed")
        );
    }

    #[test]
    fn line_safe_snippet_from_fragment_returns_full_line() {
        let body = "alpha beta\ngamma delta\nepsilon zeta\n";
        let fragment = "mma del";
        let (snippet, truncated, start, end) =
            line_safe_snippet_for_fragment(body, fragment, MAX_SNIPPET_CHARS).expect("snippet");
        assert_eq!(snippet, "gamma delta");
        assert!(!truncated);
        assert_eq!(start, 2);
        assert_eq!(end, 2);
    }

    #[test]
    fn line_safe_snippet_preserves_unicode_crlf_boundaries() {
        let body = format!(
            "préface\r\nleft αlpha\r\nβeta right\r\n{}",
            "trailing text\r\n".repeat(4096)
        );
        let (snippet, truncated, start, end) =
            line_safe_snippet_for_fragment(&body, "αlpha\r\nβeta", MAX_SNIPPET_CHARS)
                .expect("snippet");
        assert_eq!(snippet, "left αlpha\nβeta right");
        assert_eq!((truncated, start, end), (false, 2, 3));
    }

    #[test]
    fn line_safe_snippet_does_not_cut_lines_on_budget() {
        let lines = vec![
            (1, "alpha beta".to_string()),
            (2, "gamma delta".to_string()),
        ];
        let (snippet, truncated, start, end) = line_safe_snippet_from_lines(&lines, 12);
        assert_eq!(snippet, "alpha beta\n…");
        assert!(truncated);
        assert_eq!(start, Some(1));
        assert_eq!(end, Some(1));
    }
}

#[cfg(test)]
mod reindex_tests {
    use super::{IndexConfig, Indexer};
    use crate::error::{AppError, ERR_STALE_INDEX};
    use anyhow::{Context, Result};
    use std::fs;
    use tantivy::schema::{Schema, STORED, TEXT};
    use tantivy::{doc, Index};
    use tempfile::TempDir;

    fn write_repo(repo_root: &std::path::Path) -> Result<()> {
        fs::create_dir_all(repo_root)?;
        fs::write(repo_root.join("doc.md"), "# Fixture\n\nSCHEMA_TOKEN\n")?;
        Ok(())
    }

    fn create_incompatible_index(index_dir: &std::path::Path) -> Result<()> {
        fs::create_dir_all(index_dir)?;
        let mut builder = Schema::builder();
        let title = builder.add_text_field("legacy_title", TEXT | STORED);
        let schema = builder.build();
        let index = Index::create_in_dir(index_dir, schema)?;
        let mut writer = index.writer(15_000_000)?;
        writer.add_document(doc!(title => "legacy"))?;
        writer.commit()?;
        Ok(())
    }

    fn assert_stale_index_error(err: &anyhow::Error, index_dir: &std::path::Path) {
        let app = err
            .downcast_ref::<AppError>()
            .expect("stale index errors must retain their AppError type");
        assert_eq!(app.code, ERR_STALE_INDEX);
        let details = app
            .details
            .as_ref()
            .expect("stale index error must include remediation context");
        assert_eq!(details["staleIndex"], true);
        assert_eq!(details["stateDir"], index_dir.display().to_string());
        assert!(details["reindexHint"]
            .as_str()
            .is_some_and(|hint| hint.contains("docdexd index --repo")));
    }

    #[cfg(unix)]
    #[test]
    fn in_repo_state_lifecycle_lock_preserves_repo_root_permissions() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let repo = TempDir::new()?;
        write_repo(repo.path())?;
        fs::set_permissions(repo.path(), fs::Permissions::from_mode(0o755))?;
        let state_dir = repo.path().join(".docdex-state");
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state_dir.clone()),
            Vec::new(),
            Vec::new(),
            true,
        )?;
        let lock_path = config.state_dir().with_extension("lifecycle.lock");

        let _indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;
        assert_eq!(
            fs::metadata(repo.path())?.permissions().mode() & 0o777,
            0o755,
            "opening an in-repo index must not chmod the repository root"
        );
        let lock_metadata = fs::metadata(&lock_path)
            .with_context(|| format!("expected lifecycle lock at {}", lock_path.display()))?;
        assert_eq!(
            lock_metadata.permissions().mode() & 0o777,
            0o600,
            "the lifecycle lock itself should remain private"
        );
        Ok(())
    }

    #[test]
    fn with_config_auto_reindexes_stale_index() -> Result<()> {
        let repo = TempDir::new()?;
        write_repo(repo.path())?;
        let state_root = TempDir::new()?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state_root.path().to_path_buf()),
            Vec::new(),
            Vec::new(),
            true,
        )?;
        let index_dir = config.state_dir().to_path_buf();
        create_incompatible_index(&index_dir)?;

        let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;
        let hits = indexer.search("SCHEMA_TOKEN", 1)?;
        assert!(!hits.is_empty(), "expected hits after auto reindex");
        Ok(())
    }

    #[test]
    fn with_config_auto_reindexes_index_with_malformed_metadata() -> Result<()> {
        let repo = TempDir::new()?;
        write_repo(repo.path())?;
        let state_root = TempDir::new()?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state_root.path().to_path_buf()),
            Vec::new(),
            Vec::new(),
            true,
        )?;
        let index_dir = config.state_dir().to_path_buf();
        create_incompatible_index(&index_dir)?;
        fs::write(index_dir.join("meta.json"), b"{truncated")?;

        let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;
        let hits = indexer.search("SCHEMA_TOKEN", 1)?;
        assert!(
            !hits.is_empty(),
            "malformed metadata must not prevent quarantine and rebuild"
        );
        Ok(())
    }

    #[test]
    fn with_config_read_only_rejects_stale_index_without_mutating_it() -> Result<()> {
        let repo = TempDir::new()?;
        write_repo(repo.path())?;
        let state_root = TempDir::new()?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state_root.path().to_path_buf()),
            Vec::new(),
            Vec::new(),
            true,
        )?;
        let index_dir = config.state_dir().to_path_buf();
        create_incompatible_index(&index_dir)?;
        let sentinel_path = index_dir.join("read-only-sentinel");
        fs::write(&sentinel_path, b"must survive stale read-only open")?;
        let meta_before = fs::read(index_dir.join("meta.json"))?;

        let err = match Indexer::with_config_read_only(repo.path().to_path_buf(), config) {
            Ok(_) => panic!("read-only open must not rebuild a stale index"),
            Err(err) => err,
        };

        assert_stale_index_error(&err, &index_dir);
        assert_eq!(fs::read(index_dir.join("meta.json"))?, meta_before);
        assert_eq!(
            fs::read(&sentinel_path)?,
            b"must survive stale read-only open"
        );
        Ok(())
    }

    #[test]
    fn with_config_read_only_does_not_create_index_in_incomplete_state_dir() -> Result<()> {
        let repo = TempDir::new()?;
        write_repo(repo.path())?;
        let state_root = TempDir::new()?;
        let config = IndexConfig::with_overrides(
            repo.path(),
            Some(state_root.path().to_path_buf()),
            Vec::new(),
            Vec::new(),
            true,
        )?;
        let index_dir = config.state_dir().to_path_buf();
        fs::create_dir_all(&index_dir)?;
        let sentinel_path = index_dir.join("incomplete-state-sentinel");
        fs::write(&sentinel_path, b"read only")?;
        assert!(!index_dir.join("meta.json").exists());

        let err = match Indexer::with_config_read_only(repo.path().to_path_buf(), config) {
            Ok(_) => panic!("read-only open must not create an index in stale state"),
            Err(err) => err,
        };

        assert_stale_index_error(&err, &index_dir);
        assert!(!index_dir.join("meta.json").exists());
        assert_eq!(fs::read(&sentinel_path)?, b"read only");
        Ok(())
    }
}

#[cfg(test)]
mod repo_encryption_index_tests {
    use super::{IndexConfig, Indexer};
    use crate::repo_encryption::{
        RepoEncryptionConfig, RepoEncryptionMode, DEFAULT_REPO_ENCRYPTION_KEY_ENV,
    };
    use anyhow::Result;
    use std::fs;
    use tempfile::TempDir;
    use walkdir::WalkDir;

    const TEST_KEY: &str = "01234567890123456789012345678901";
    const OTHER_TEST_KEY: &str = "abcdefghijklmnopqrstuvwxyz123456";
    const SECRET_PHRASE: &str = "ULTRA_SECRET_PHRASE_FOR_STORED_FIELD_TEST";

    fn encrypted_index_config(
        repo_root: &std::path::Path,
        state_root: &std::path::Path,
    ) -> Result<IndexConfig> {
        encrypted_index_config_with_key_id(repo_root, state_root, None)
    }

    fn encrypted_index_config_with_key_id(
        repo_root: &std::path::Path,
        state_root: &std::path::Path,
        key_id: Option<&str>,
    ) -> Result<IndexConfig> {
        let mut repo_encryption = RepoEncryptionConfig {
            encryption_mode: RepoEncryptionMode::ApplicationManagedEncryption,
            key_id: key_id.map(str::to_string),
            ..RepoEncryptionConfig::default()
        };
        repo_encryption.apply_defaults();
        Ok(IndexConfig::with_overrides(
            repo_root,
            Some(state_root.to_path_buf()),
            Vec::new(),
            Vec::new(),
            true,
        )?
        .with_repo_encryption(repo_encryption))
    }

    fn state_contains(path: &std::path::Path, needle: &[u8]) -> bool {
        WalkDir::new(path)
            .into_iter()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().is_file())
            .any(|entry| {
                fs::read(entry.path())
                    .map(|bytes| bytes.windows(needle.len()).any(|window| window == needle))
                    .unwrap_or(false)
            })
    }

    fn copy_dir_all(src: &std::path::Path, dst: &std::path::Path) -> Result<()> {
        for entry in WalkDir::new(src) {
            let entry = entry?;
            let rel = entry.path().strip_prefix(src)?;
            let target = dst.join(rel);
            if entry.file_type().is_dir() {
                fs::create_dir_all(&target)?;
            } else {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(entry.path(), &target)?;
            }
        }
        Ok(())
    }

    #[test]
    fn encrypted_table_rows_use_snapshot_headers_after_source_removal() -> Result<()> {
        let _guard = crate::setup::test_support::ENV_LOCK.lock();
        std::env::set_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV, TEST_KEY);
        let repo = TempDir::new()?;
        let state = TempDir::new()?;
        let path = repo.path().join("catalog.tsv");
        fs::write(&path, "id\tlabel\n001\tencryptedneedle\n")?;
        let index = Indexer::with_config(
            repo.path().into(),
            encrypted_index_config(repo.path(), state.path())?,
        )?;
        index.reindex_all_blocking()?;
        fs::remove_file(path)?;
        let hit = index.search("encryptedneedle", 2)?.remove(0);
        std::env::remove_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV);
        assert_eq!(hit.provenance.unwrap().fields.unwrap()["id"], "001");
        assert_eq!(hit.line_start, Some(2));
        assert_eq!(
            hit.content_verification,
            super::ContentVerification::unverified(super::VerificationReason::EncryptedSnapshot)
        );
        Ok(())
    }

    #[test]
    fn encrypted_search_uses_indexed_text_and_current_path_rules() -> Result<()> {
        let _guard = crate::setup::test_support::ENV_LOCK.lock();
        std::env::set_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV, TEST_KEY);
        let repo = TempDir::new()?;
        let state = TempDir::new()?;
        let source = repo.path().join("doc.md");
        fs::write(&source, SECRET_PHRASE)?;
        let open = || {
            Indexer::with_config(
                repo.path().to_owned(),
                encrypted_index_config(repo.path(), state.path())?,
            )
        };
        let index = open()?;
        index.reindex_all_blocking()?;
        let check = || -> Result<()> {
            for mode in [
                super::generated::Mode::Off,
                super::generated::Mode::Shadow,
                super::generated::Mode::On,
            ] {
                let (hits, _) = index.search_with_mode(SECRET_PHRASE, 3, mode)?;
                assert_eq!(hits.len(), 1);
                assert_eq!(
                    hits[0].content_verification,
                    super::ContentVerification::unverified(
                        super::VerificationReason::EncryptedSnapshot
                    )
                );
                assert!(hits[0].snippet.contains(SECRET_PHRASE));
            }
            assert!(index
                .snapshot_with_snippet("doc.md", Some(SECRET_PHRASE), 3)?
                .is_some());
            Ok(())
        };
        fs::write(&source, "replacement")?;
        check()?;
        fs::File::create(&source)?.set_len(super::MAX_BINARY_FILE_BYTES + 1)?;
        check()?;
        fs::remove_file(&source)?;
        check()?;
        drop(index);
        fs::write(repo.path().join(".docdexignore"), "doc.md\n")?;
        let reopened = open()?;
        assert_eq!(reopened.num_docs(), 1);
        assert!(reopened.search(SECRET_PHRASE, 3)?.is_empty());
        assert!(reopened.snapshot_with_snippet("doc.md", None, 3)?.is_none());
        std::env::remove_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV);
        Ok(())
    }

    #[test]
    fn encrypted_index_searches_without_plaintext_stored_body() -> Result<()> {
        let _guard = crate::setup::test_support::ENV_LOCK.lock();
        std::env::set_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV, TEST_KEY);
        let repo = TempDir::new()?;
        fs::write(
            repo.path().join("doc.md"),
            format!("# Secret\n\n{SECRET_PHRASE} appears here.\n"),
        )?;
        let state_root = TempDir::new()?;
        let config = encrypted_index_config(repo.path(), state_root.path())?;
        let state_dir = config.state_dir().to_path_buf();
        let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;

        indexer.reindex_all_blocking()?;
        let hits = indexer.search(SECRET_PHRASE, 3)?;

        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.contains(SECRET_PHRASE));
        assert!(
            !state_contains(&state_dir, SECRET_PHRASE.as_bytes()),
            "protected index state must not store the raw body phrase"
        );
        std::env::remove_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV);
        Ok(())
    }

    #[test]
    fn encrypted_indexing_fails_closed_without_key_material() -> Result<()> {
        let _guard = crate::setup::test_support::ENV_LOCK.lock();
        std::env::remove_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV);
        let repo = TempDir::new()?;
        fs::write(repo.path().join("doc.md"), SECRET_PHRASE)?;
        let state_root = TempDir::new()?;
        let config = encrypted_index_config(repo.path(), state_root.path())?;
        let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;

        let err = indexer
            .reindex_all_blocking()
            .expect_err("missing key must fail closed");
        assert!(err.to_string().contains("key material"));
        Ok(())
    }

    #[test]
    fn encrypted_index_search_fails_closed_after_key_removal() -> Result<()> {
        let _guard = crate::setup::test_support::ENV_LOCK.lock();
        std::env::set_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV, TEST_KEY);
        let repo = TempDir::new()?;
        fs::write(repo.path().join("doc.md"), SECRET_PHRASE)?;
        let state_root = TempDir::new()?;
        let config = encrypted_index_config(repo.path(), state_root.path())?;
        let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;
        indexer.reindex_all_blocking()?;
        drop(indexer);

        std::env::remove_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV);
        let config = encrypted_index_config(repo.path(), state_root.path())?;
        let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;
        let err = indexer
            .search(SECRET_PHRASE, 3)
            .expect_err("removed key must fail closed");

        assert!(err.to_string().contains("key material"));
        Ok(())
    }

    #[test]
    fn encrypted_index_search_fails_closed_with_wrong_key_material() -> Result<()> {
        let _guard = crate::setup::test_support::ENV_LOCK.lock();
        std::env::set_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV, TEST_KEY);
        let repo = TempDir::new()?;
        fs::write(repo.path().join("doc.md"), SECRET_PHRASE)?;
        let state_root = TempDir::new()?;
        let config =
            encrypted_index_config_with_key_id(repo.path(), state_root.path(), Some("stable-key"))?;
        let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;
        indexer.reindex_all_blocking()?;
        drop(indexer);

        std::env::set_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV, OTHER_TEST_KEY);
        let config =
            encrypted_index_config_with_key_id(repo.path(), state_root.path(), Some("stable-key"))?;
        let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;
        let err = indexer
            .search(SECRET_PHRASE, 3)
            .expect_err("wrong key must fail closed");

        assert!(err.to_string().contains("cannot decrypt"));
        std::env::remove_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV);
        Ok(())
    }

    #[test]
    fn encrypted_index_state_restore_preserves_authorized_search() -> Result<()> {
        let _guard = crate::setup::test_support::ENV_LOCK.lock();
        std::env::set_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV, TEST_KEY);
        let repo = TempDir::new()?;
        fs::write(repo.path().join("doc.md"), SECRET_PHRASE)?;
        let state_root = TempDir::new()?;
        let config = encrypted_index_config(repo.path(), state_root.path())?;
        let state_dir = config.state_dir().to_path_buf();
        let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;
        indexer.reindex_all_blocking()?;
        drop(indexer);

        let backup_root = TempDir::new()?;
        let backup_config = encrypted_index_config(repo.path(), backup_root.path())?;
        let backup_state_dir = backup_config.state_dir().to_path_buf();
        copy_dir_all(&state_dir, &backup_state_dir)?;
        let restored = Indexer::with_config(repo.path().to_path_buf(), backup_config)?;
        let hits = restored.search(SECRET_PHRASE, 3)?;

        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.contains(SECRET_PHRASE));
        std::env::remove_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV);
        Ok(())
    }

    #[test]
    fn encrypted_index_state_cannot_be_reused_for_another_repository() -> Result<()> {
        let _guard = crate::setup::test_support::ENV_LOCK.lock();
        std::env::set_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV, TEST_KEY);
        let source_repo = TempDir::new()?;
        fs::write(source_repo.path().join("doc.md"), SECRET_PHRASE)?;
        let source_state_root = TempDir::new()?;
        let source_config = encrypted_index_config(source_repo.path(), source_state_root.path())?;
        let source_state_dir = source_config.state_dir().to_path_buf();
        let source_indexer = Indexer::with_config(source_repo.path().to_path_buf(), source_config)?;
        source_indexer.reindex_all_blocking()?;
        drop(source_indexer);

        let other_repo = TempDir::new()?;
        fs::write(
            other_repo.path().join("doc.md"),
            "not the protected repository",
        )?;
        let other_state_root = TempDir::new()?;
        let other_config = encrypted_index_config(other_repo.path(), other_state_root.path())?;
        let other_state_dir = other_config.state_dir().to_path_buf();
        copy_dir_all(&source_state_dir, &other_state_dir)?;
        let other_indexer = Indexer::with_config(other_repo.path().to_path_buf(), other_config)?;
        let err = other_indexer
            .search(SECRET_PHRASE, 3)
            .expect_err("cross-repo encrypted state must fail closed");

        assert!(err.to_string().contains("cannot decrypt"));
        std::env::remove_var(DEFAULT_REPO_ENCRYPTION_KEY_ENV);
        Ok(())
    }
}

#[cfg(test)]
mod doc_type_tests {
    use super::{document_type_for_path, DocType, DocumentKind};

    #[test]
    fn doc_type_classifies_paths() {
        assert_eq!(
            document_type_for_path("docs/pdr/overview.md", DocumentKind::Doc),
            Some(DocType::Pdr)
        );
        assert_eq!(
            document_type_for_path("docs/sds/sds.md", DocumentKind::Doc),
            Some(DocType::Sds)
        );
        assert_eq!(
            document_type_for_path("openapi/mcoda.yaml", DocumentKind::Doc),
            Some(DocType::Openapi)
        );
        assert_eq!(
            document_type_for_path("src/main.rs", DocumentKind::Code),
            Some(DocType::Code)
        );
    }
}
