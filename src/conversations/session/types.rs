use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default)]
pub struct ReplayOptions {
    pub include_guardian: bool,
    pub include_inherited: bool,
    /// Omit the event inventory for aggregate-only CLI output.
    pub stats_only: bool,
}

#[derive(Debug, Serialize)]
pub struct ReplayReport {
    pub schema_version: u32,
    pub threads: Vec<ThreadReport>,
    pub totals: Stats,
    pub diagnostics: Vec<Diagnostic>,
    pub call_id_cross_thread_reuse: usize,
    pub elapsed_ms: f64,
    pub events_per_second: f64,
}

impl ReplayReport {
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.severity == "error")
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Stats {
    pub raw_events: usize,
    pub invalid_events: usize,
    pub local_events: usize,
    pub inherited_events: usize,
    pub excluded_events: usize,
    pub selected_events: usize,
    pub ignored_events: usize,
    pub duplicate_events: usize,
    pub compactions: usize,
    pub tool_calls: usize,
    pub matched_calls: usize,
    pub unmatched_calls: usize,
    pub orphan_outputs: usize,
    pub duplicate_outputs: usize,
    pub ambiguous_outputs: usize,
    pub delegations: usize,
    pub inherited_delegations: usize,
    pub event_types: BTreeMap<String, usize>,
    pub event_classes: BTreeMap<String, usize>,
}

#[derive(Debug, Serialize)]
pub struct ThreadReport {
    pub thread_id: String,
    pub session_ids: Vec<String>,
    pub parent_thread_id: Option<String>,
    pub kind: String,
    pub file: String,
    pub metadata: Vec<MetadataRecord>,
    pub stats: Stats,
    pub calls: Vec<CallRecord>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<Event>,
}

/// Only structural metadata is retained. Instructions and workspace data are skipped.
#[derive(Debug, Clone, Serialize)]
pub struct MetadataRecord {
    pub ordinal: usize,
    pub thread_id: Option<String>,
    pub session_id: Option<String>,
    pub parent_thread_id: Option<String>,
    pub forked_from_id: Option<String>,
    pub kind: String,
    pub history_start_ordinal: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Event {
    /// Physical JSONL line, 1-based, including blank lines in positioning.
    pub ordinal: usize,
    /// Codex's own ordinal is optional and can be zero-based.
    pub source_ordinal: Option<u64>,
    pub byte_offset: u64,
    pub timestamp: Option<String>,
    pub kind: String,
    pub class: String,
    pub role: Option<crate::conversations::ConversationRole>,
    pub event_id: Option<String>,
    pub call_id: Option<String>,
    pub tool_kind: Option<String>,
    pub is_call: bool,
    pub is_output: bool,
    pub is_spawn: bool,
    pub inherited: bool,
    pub selected: bool,
    pub duplicate_of: Option<usize>,
    pub matched_ordinal: Option<usize>,
    pub child_thread_id: Option<String>,
    #[serde(skip)]
    pub(crate) spawn_target: Option<String>,
    #[serde(skip)]
    pub(crate) spawn_task_name: Option<String>,
    #[serde(skip)]
    pub(crate) recipient: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CallRecord {
    pub call_ordinal: usize,
    pub output_ordinal: Option<usize>,
    pub status: &'static str,
    pub is_spawn: bool,
    pub child_thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub child_link_basis: Option<&'static str>,
}

/// Fixed codes only: never include parser errors or any source payload.
#[derive(Debug, Serialize)]
pub struct Diagnostic {
    pub file: String,
    pub ordinal: usize,
    pub byte_offset: u64,
    pub severity: &'static str,
    pub code: &'static str,
}
