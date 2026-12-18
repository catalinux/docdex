use super::types::*;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{value::RawValue, Value};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

// Bound one allocation, even for corrupt or unexpectedly large records.
pub(super) const MAX_RECORD_BYTES: usize = 16 * 1024 * 1024;
const MAX_SPAWN_RESULT_BYTES: usize = 64 * 1024;

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    timestamp: Option<String>,
    #[serde(default)]
    ordinal: Option<u64>,
    #[serde(borrow)]
    payload: Option<&'a RawValue>,
}

#[derive(Default, Deserialize)]
struct Header {
    #[serde(default, rename = "type")]
    kind: String,
}

// Unlisted fields are skipped by serde, including content, arguments, input,
// reasoning, encrypted_content and nested telemetry bodies.
#[derive(Default, Deserialize)]
struct Fields<'a> {
    id: Option<String>,
    thread_id: Option<String>,
    session_id: Option<String>,
    parent_thread_id: Option<String>,
    forked_from_id: Option<String>,
    subagent_history_start_ordinal: Option<usize>,
    thread_source: Option<String>,
    role: Option<String>,
    call_id: Option<String>,
    name: Option<String>,
    agent_path: Option<String>,
    #[serde(borrow)]
    source: Option<&'a RawValue>,
    #[serde(borrow)]
    output: Option<&'a RawValue>,
    #[serde(borrow)]
    recipient: Option<&'a RawValue>,
}

pub(super) struct SourceThread {
    pub report: ThreadReport,
    pub events: Vec<Event>,
    pub agent_path: Option<String>,
    pub history_end: Option<usize>,
    pub owner_ordinal: usize,
}

pub(super) fn diagnostic(
    diagnostics: &mut Vec<Diagnostic>,
    file: &str,
    event: &Event,
    severity: &'static str,
    code: &'static str,
) {
    diagnostics.push(Diagnostic {
        file: file.into(),
        ordinal: event.ordinal,
        byte_offset: event.byte_offset,
        severity,
        code,
    });
}

pub(super) fn discover(input: &Path) -> Result<(PathBuf, Vec<PathBuf>)> {
    let meta = std::fs::symlink_metadata(input).context("session input is inaccessible")?;
    if meta.file_type().is_symlink() {
        bail!("session input must not be a symlink");
    }
    if meta.is_file() {
        return Ok((
            input.parent().unwrap_or(Path::new(".")).to_path_buf(),
            vec![input.to_path_buf()],
        ));
    }
    if !meta.is_dir() {
        bail!("session input must be a file or directory");
    }
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(input).follow_links(false) {
        let entry = entry.context("session input traversal failed")?;
        if entry.file_type().is_file() && entry.path().extension().is_some_and(|v| v == "jsonl") {
            files.push(entry.into_path());
        }
    }
    files.sort();
    if files.is_empty() {
        bail!("session input contains no JSONL files");
    }
    Ok((input.to_path_buf(), files))
}

/// Read a bounded physical line; discard oversized tails without allocating them.
fn read_line(reader: &mut impl BufRead, buf: &mut Vec<u8>) -> std::io::Result<(usize, bool)> {
    buf.clear();
    let mut count = (&mut *reader)
        .take((MAX_RECORD_BYTES + 1) as u64)
        .read_until(b'\n', buf)?;
    let oversized = buf.len() > MAX_RECORD_BYTES;
    if oversized && buf.last() != Some(&b'\n') {
        loop {
            let chunk = reader.fill_buf()?;
            if chunk.is_empty() {
                break;
            }
            let newline = chunk.iter().position(|v| *v == b'\n');
            let used = newline.map_or(chunk.len(), |i| i + 1);
            reader.consume(used);
            count += used;
            if newline.is_some() {
                break;
            }
        }
    }
    Ok((count, oversized))
}

fn empty_event(ordinal: usize, byte_offset: u64) -> Event {
    Event {
        ordinal,
        source_ordinal: None,
        byte_offset,
        timestamp: None,
        kind: "invalid".into(),
        class: "invalid".into(),
        role: None,
        event_id: None,
        call_id: None,
        tool_kind: None,
        is_call: false,
        is_output: false,
        is_spawn: false,
        inherited: false,
        selected: false,
        duplicate_of: None,
        matched_ordinal: None,
        child_thread_id: None,
        spawn_target: None,
        spawn_task_name: None,
        recipient: None,
    }
}

fn classify(outer: &str, inner: &str, role: Option<&str>) -> &'static str {
    match (outer, inner) {
        ("response_item", "reasoning" | "compaction") => "ignored",
        ("response_item", "message" | "agent_message") => "conversation",
        (
            "event_msg",
            "user_message" | "assistant_message" | "agent_message" | "system_message"
            | "developer_message",
        ) => "conversation",
        (
            "response_item",
            "function_call"
            | "function_call_output"
            | "custom_tool_call"
            | "custom_tool_call_output",
        ) => "structural",
        (
            "session_meta" | "compacted" | "inter_agent_communication_metadata" | "turn_context",
            _,
        ) => "structural",
        (
            "event_msg",
            "task_started" | "task_complete" | "turn_aborted" | "thread_goal_updated",
        ) => "structural",
        ("token_usage_record", _)
        | (
            "event_msg",
            "token_count" | "item_completed" | "raw_response_completed" | "thread_settings_applied",
        ) => "telemetry",
        ("world_state", _) | ("response_item", "additional_tools") => "ignored",
        (_, "message") if role.is_some() => "conversation",
        _ => "unknown",
    }
}

fn safe_kind(outer: &str, inner: &str) -> String {
    match outer {
        "response_item" => match inner {
            "message"
            | "agent_message"
            | "function_call"
            | "function_call_output"
            | "custom_tool_call"
            | "custom_tool_call_output"
            | "reasoning"
            | "compaction"
            | "additional_tools" => format!("response_item/{inner}"),
            _ => "response_item/unknown".into(),
        },
        "event_msg" => match inner {
            "user_message"
            | "assistant_message"
            | "agent_message"
            | "system_message"
            | "developer_message"
            | "task_started"
            | "task_complete"
            | "turn_aborted"
            | "thread_goal_updated"
            | "token_count"
            | "item_completed"
            | "raw_response_completed"
            | "thread_settings_applied" => format!("event_msg/{inner}"),
            _ => "event_msg/unknown".into(),
        },
        "session_meta"
        | "compacted"
        | "inter_agent_communication_metadata"
        | "turn_context"
        | "token_usage_record"
        | "world_state" => outer.into(),
        _ => "unknown".into(),
    }
}

fn source_position(event: &Event) -> u64 {
    event
        .source_ordinal
        .unwrap_or(event.ordinal.saturating_sub(1) as u64)
}

fn metadata(fields: &Fields<'_>, ordinal: usize) -> MetadataRecord {
    // Only the small source descriptor is parsed; base_instructions is skipped.
    let source: Value = fields
        .source
        .filter(|v| v.get().len() <= MAX_SPAWN_RESULT_BYTES)
        .and_then(|v| serde_json::from_str(v.get()).ok())
        .unwrap_or(Value::Null);
    let spawn = source.pointer("/subagent/thread_spawn");
    let parent = fields.parent_thread_id.clone().or_else(|| {
        spawn
            .and_then(|v| v.get("parent_thread_id"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    });
    let kind = if fields.thread_source.as_deref() == Some("guardian_review")
        || source.pointer("/subagent/other").and_then(Value::as_str) == Some("guardian_review")
    {
        "guardian_review"
    } else if parent.is_some()
        || spawn.is_some()
        || fields.thread_source.as_deref() == Some("subagent")
    {
        "working"
    } else {
        "main"
    };
    MetadataRecord {
        ordinal,
        thread_id: fields.thread_id.clone().or_else(|| fields.id.clone()),
        session_id: fields.session_id.clone(),
        parent_thread_id: parent,
        forked_from_id: fields.forked_from_id.clone(),
        kind: kind.into(),
        history_start_ordinal: fields.subagent_history_start_ordinal,
    }
}

struct SpawnResult {
    target: Option<String>,
    task_name: Option<String>,
}

fn spawn_result(raw: Option<&RawValue>) -> Option<SpawnResult> {
    let raw = raw?;
    if raw.get().len() > MAX_SPAWN_RESULT_BYTES {
        return None;
    }
    let output: Value = serde_json::from_str(raw.get()).ok()?;
    let parsed;
    let object = if let Some(text) = output.as_str() {
        parsed = serde_json::from_str::<Value>(text).ok()?;
        &parsed
    } else {
        &output
    };
    let target = ["agent_id", "thread_id", "task_name"]
        .iter()
        .find_map(|key| object.get(key).and_then(Value::as_str).map(str::to_owned));
    Some(SpawnResult {
        target,
        task_name: object
            .get("task_name")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

pub(super) fn read_thread(
    root: &Path,
    path: &Path,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<SourceThread> {
    let file = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    let mut reader = BufReader::new(File::open(path).context("session file is inaccessible")?);
    let mut events = Vec::new();
    let mut records = Vec::new();
    let mut agent_paths = Vec::new();
    let mut spawn_calls = BTreeSet::new();
    let mut buf = Vec::new();
    let mut offset = 0;
    let mut ordinal = 0;
    loop {
        let (bytes, oversized) =
            read_line(&mut reader, &mut buf).context("session record read failed")?;
        if bytes == 0 {
            break;
        }
        ordinal += 1;
        let mut event = empty_event(ordinal, offset);
        offset += bytes as u64;
        if buf.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let parsed = if oversized {
            None
        } else {
            serde_json::from_slice::<Envelope<'_>>(&buf).ok()
        };
        let Some(envelope) = parsed else {
            let code = if oversized {
                "record_too_large"
            } else if buf.last() != Some(&b'\n') {
                "invalid_final_record"
            } else {
                "invalid_json"
            };
            diagnostic(diagnostics, &file, &event, "error", code);
            events.push(event);
            continue;
        };
        let raw = envelope.payload.map(RawValue::get).unwrap_or("{}");
        let header = serde_json::from_str::<Header>(raw);
        let Ok(header) = header else {
            diagnostic(diagnostics, &file, &event, "error", "invalid_payload");
            events.push(event);
            continue;
        };
        event.source_ordinal = envelope.ordinal;
        event.timestamp = envelope.timestamp;
        event.kind = safe_kind(&envelope.kind, &header.kind);
        event.class = classify(&envelope.kind, &header.kind, None).into();
        if event.class == "unknown" {
            events.push(event);
            continue;
        }
        // Never deserialize a reasoning/compaction body, even to inspect IDs.
        if envelope.kind == "response_item"
            && matches!(header.kind.as_str(), "reasoning" | "compaction")
        {
            event.class = "ignored".into();
            events.push(event);
            continue;
        }
        let fields = serde_json::from_str::<Fields<'_>>(raw);
        let Ok(fields) = fields else {
            diagnostic(
                diagnostics,
                &file,
                &event,
                "error",
                "invalid_structural_fields",
            );
            event.class = "invalid".into();
            events.push(event);
            continue;
        };
        event.class = classify(&envelope.kind, &header.kind, fields.role.as_deref()).into();
        if event.class == "conversation" {
            let role = fields.role.as_deref().or(match header.kind.as_str() {
                "user_message" => Some("user"),
                "assistant_message" | "agent_message" => Some("assistant"),
                "system_message" => Some("system"),
                "developer_message" => Some("developer"),
                _ => None,
            });
            event.role = role.map(crate::conversations::ConversationRole::from_str);
        }
        event.event_id = fields.id.clone();
        event.call_id = fields.call_id.clone();
        if matches!(envelope.kind.as_str(), "response_item" | "event_msg")
            && header.kind == "agent_message"
        {
            event.recipient = fields
                .recipient
                .filter(|raw| raw.get().len() <= MAX_SPAWN_RESULT_BYTES)
                .and_then(|raw| serde_json::from_str::<String>(raw.get()).ok());
        }
        if envelope.kind == "session_meta" {
            records.push(metadata(&fields, ordinal));
            agent_paths.push(fields.agent_path.clone());
        }
        if envelope.kind == "response_item" {
            match header.kind.as_str() {
                "function_call" | "custom_tool_call" => {
                    event.is_call = true;
                    event.tool_kind = Some(
                        if header.kind == "function_call" {
                            "function"
                        } else {
                            "custom"
                        }
                        .into(),
                    );
                    event.is_spawn = fields.name.as_deref().is_some_and(|name| {
                        name == "spawn_agent" || name.ends_with(".spawn_agent")
                    });
                    if event.is_spawn {
                        if let Some(id) = &event.call_id {
                            spawn_calls.insert(id.clone());
                        }
                    }
                }
                "function_call_output" | "custom_tool_call_output" => {
                    event.is_output = true;
                    event.tool_kind = Some(
                        if header.kind == "function_call_output" {
                            "function"
                        } else {
                            "custom"
                        }
                        .into(),
                    );
                    if event
                        .call_id
                        .as_ref()
                        .is_some_and(|id| spawn_calls.contains(id))
                    {
                        if let Some(result) = spawn_result(fields.output) {
                            event.spawn_target = result.target;
                            event.spawn_task_name = result.task_name;
                        }
                    }
                }
                _ => {}
            }
        }
        events.push(event);
    }
    // The owning thread is the unique leaf among the metadata lineage, whether
    // its record precedes or follows the copied ancestor records.
    let ancestors: BTreeSet<&str> = records
        .iter()
        .flat_map(|m| {
            [m.parent_thread_id.as_deref(), m.forked_from_id.as_deref()]
                .into_iter()
                .flatten()
        })
        .collect();
    let candidates: BTreeSet<&str> = records
        .iter()
        .filter_map(|m| m.thread_id.as_deref())
        .filter(|id| !ancestors.contains(id))
        .collect();
    let owner = records
        .iter()
        .position(|m| {
            m.thread_id
                .as_deref()
                .is_some_and(|id| candidates.contains(id))
        })
        .unwrap_or(0);
    if candidates.len() > 1 || (candidates.is_empty() && !records.is_empty()) {
        diagnostic(
            diagnostics,
            &file,
            &empty_event(1, 0),
            "error",
            "ambiguous_thread_owner",
        );
    }
    let owning_meta = records.get(owner);
    let thread_id = owning_meta
        .and_then(|m| m.thread_id.clone())
        .unwrap_or_else(|| format!("unidentified:{file}"));
    let kind = owning_meta
        .map(|m| m.kind.clone())
        .unwrap_or_else(|| "unknown".into());
    let parent_thread_id = owning_meta.and_then(|m| m.parent_thread_id.clone());
    let mut history_end = owning_meta.and_then(|m| m.history_start_ordinal);
    let owner_ordinal = owning_meta.map_or(1, |m| m.ordinal);
    let session_ids = records
        .iter()
        .filter_map(|m| m.session_id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if owning_meta.and_then(|m| m.thread_id.as_ref()).is_none() {
        diagnostic(
            diagnostics,
            &file,
            &empty_event(1, 0),
            "error",
            "missing_thread_identity",
        );
    }
    if let Some(end) = history_end {
        let last_position = events.iter().map(source_position).max().unwrap_or(0);
        if end < 1 || end as u64 > last_position.saturating_add(1) {
            diagnostic(
                diagnostics,
                &file,
                &empty_event(1, 0),
                "error",
                "invalid_history_boundary",
            );
            history_end = None;
        } else {
            for event in &mut events {
                event.inherited =
                    event.ordinal != owner_ordinal && source_position(event) < end as u64;
            }
        }
    }
    let inherited_ordinals: BTreeSet<usize> = events
        .iter()
        .filter(|e| e.inherited)
        .map(|e| e.ordinal)
        .collect();
    for meta in &records {
        let inherited = inherited_ordinals.contains(&meta.ordinal);
        if !inherited && meta.thread_id.as_deref() != Some(&thread_id) {
            diagnostic(
                diagnostics,
                &file,
                &empty_event(meta.ordinal, 0),
                "error",
                "conflicting_thread_metadata",
            );
        }
    }
    Ok(SourceThread {
        report: ThreadReport {
            thread_id,
            session_ids,
            parent_thread_id,
            kind,
            file,
            metadata: records,
            stats: Stats::default(),
            calls: Vec::new(),
            events: Vec::new(),
        },
        events,
        agent_path: agent_paths.get(owner).cloned().flatten(),
        history_end,
        owner_ordinal,
    })
}
