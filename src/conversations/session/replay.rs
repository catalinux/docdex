use super::reader::{diagnostic, discover, read_thread, SourceThread};
use super::types::*;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

type Identity = (String, String, String);

fn identity(event: &Event) -> Option<Identity> {
    // Text equality is never an event identity. Missing IDs/times stay unknown.
    Some((
        event.kind.clone(),
        event.event_id.as_ref()?.clone(),
        event.timestamp.as_ref()?.clone(),
    ))
}

fn diag(
    thread: &SourceThread,
    diagnostics: &mut Vec<Diagnostic>,
    index: usize,
    severity: &'static str,
    code: &'static str,
) {
    if let Some(event) = thread.events.get(index) {
        diagnostic(diagnostics, &thread.report.file, event, severity, code);
    }
}

/// Validate links iteratively, so depth and cycles cannot overflow the stack.
fn hierarchy(threads: &[SourceThread], diagnostics: &mut Vec<Diagnostic>) -> Vec<Option<usize>> {
    let mut ids: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, thread) in threads.iter().enumerate() {
        ids.entry(&thread.report.thread_id).or_default().push(i);
    }
    let mut parents = vec![None; threads.len()];
    for (i, thread) in threads.iter().enumerate() {
        if ids[thread.report.thread_id.as_str()].len() > 1 {
            diag(thread, diagnostics, 0, "error", "duplicate_thread_identity");
        }
        if let Some(parent) = thread.report.parent_thread_id.as_deref() {
            match ids.get(parent).map(Vec::as_slice) {
                Some([index]) => parents[i] = Some(*index),
                Some(_) => diag(thread, diagnostics, 0, "error", "ambiguous_parent"),
                None => diag(thread, diagnostics, 0, "warning", "missing_parent"),
            }
        }
    }
    let mut colors = vec![0u8; threads.len()];
    for start in 0..threads.len() {
        if colors[start] != 0 {
            continue;
        }
        let mut path = Vec::new();
        let mut current = Some(start);
        while let Some(node) = current {
            if colors[node] == 2 {
                break;
            }
            if colors[node] == 1 {
                if let Some(position) = path.iter().position(|v| *v == node) {
                    for &cycle in &path[position..] {
                        diag(&threads[cycle], diagnostics, 0, "error", "cyclic_parent");
                        parents[cycle] = None;
                    }
                }
                break;
            }
            colors[node] = 1;
            path.push(node);
            current = parents[node];
        }
        for node in path {
            colors[node] = 2;
        }
    }
    parents
}

/// Without an explicit fork boundary, recognize only a contiguous, identified
/// parent prefix. A single equal message is insufficient evidence of inheritance.
fn inherited_prefixes(
    threads: &mut [SourceThread],
    parents: &[Option<usize>],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let indexes: Vec<BTreeMap<Identity, Vec<usize>>> = threads
        .iter()
        .map(|thread| {
            let mut map: BTreeMap<Identity, Vec<usize>> = BTreeMap::new();
            for (i, event) in thread.events.iter().enumerate() {
                if let Some(id) = identity(event) {
                    map.entry(id).or_default().push(i);
                }
            }
            map
        })
        .collect();
    for child in 0..threads.len() {
        let Some(parent) = parents[child] else {
            continue;
        };
        if threads[child].history_end.is_some() {
            continue;
        }
        let first_index = usize::from(
            threads[child]
                .events
                .first()
                .is_some_and(|e| e.ordinal == threads[child].owner_ordinal),
        );
        let Some(first) = threads[child].events.get(first_index).and_then(identity) else {
            continue;
        };
        let Some(candidates) = indexes[parent].get(&first) else {
            continue;
        };
        if candidates.len() != 1 {
            diag(
                &threads[child],
                diagnostics,
                first_index,
                "warning",
                "ambiguous_inherited_prefix",
            );
            continue;
        }
        let mut count = 0;
        let start = candidates[0];
        while let (Some(a), Some(b)) = (
            threads[child].events.get(count + first_index),
            threads[parent].events.get(start + count),
        ) {
            if a.ordinal == threads[child].owner_ordinal
                || identity(a).is_none()
                || identity(a) != identity(b)
            {
                break;
            }
            count += 1;
        }
        if count >= 2 {
            for event in &mut threads[child].events[first_index..first_index + count] {
                event.inherited = true;
            }
        } else {
            diag(
                &threads[child],
                diagnostics,
                first_index,
                "warning",
                "unconfirmed_inherited_prefix",
            );
        }
    }
}

#[derive(Default)]
struct Calls {
    pending: Vec<usize>,
    completed: usize,
    occurrences: usize,
    marked_ambiguous: usize,
}

fn correlate(thread: &mut SourceThread, diagnostics: &mut Vec<Diagnostic>) {
    let mut buckets: BTreeMap<(String, String), Calls> = BTreeMap::new();
    let mut records: BTreeMap<usize, CallRecord> = BTreeMap::new();
    let mut identities: BTreeMap<Identity, usize> = BTreeMap::new();
    for index in 0..thread.events.len() {
        let event = &thread.events[index];
        if !event.selected {
            continue;
        }
        if let Some(id) = identity(event) {
            if let Some(&previous) = identities.get(&id) {
                // Preserve both records: equal structural IDs can be revisions.
                thread.events[index].duplicate_of = Some(thread.events[previous].ordinal);
                thread.report.stats.duplicate_events += 1;
                diag(
                    thread,
                    diagnostics,
                    index,
                    "warning",
                    "duplicate_event_identity",
                );
            } else {
                identities.insert(id, index);
            }
        }
        let event = &thread.events[index];
        if !event.is_call && !event.is_output {
            continue;
        }
        let Some(call_id) = &event.call_id else {
            diag(
                thread,
                diagnostics,
                index,
                if event.is_call { "error" } else { "warning" },
                "missing_call_id",
            );
            if event.is_call {
                thread.report.stats.tool_calls += 1;
                thread.report.stats.unmatched_calls += 1;
                records.insert(
                    index,
                    CallRecord {
                        call_ordinal: event.ordinal,
                        output_ordinal: None,
                        status: "missing_call_id",
                        is_spawn: event.is_spawn,
                        child_thread_id: None,
                        child_link_basis: None,
                    },
                );
            } else {
                thread.report.stats.orphan_outputs += 1;
            }
            continue;
        };
        let key = (event.tool_kind.clone().unwrap_or_default(), call_id.clone());
        let bucket = buckets.entry(key).or_default();
        if event.is_call {
            thread.report.stats.tool_calls += 1;
            if bucket.occurrences > 0 {
                diag(thread, diagnostics, index, "warning", "reused_call_id");
            }
            bucket.occurrences += 1;
            bucket.pending.push(index);
            records.insert(
                index,
                CallRecord {
                    call_ordinal: event.ordinal,
                    output_ordinal: None,
                    status: "unmatched",
                    is_spawn: event.is_spawn,
                    child_thread_id: None,
                    child_link_basis: None,
                },
            );
        } else {
            match bucket.pending.as_slice() {
                [call] => {
                    let call = *call;
                    let call_ordinal = thread.events[call].ordinal;
                    let output_ordinal = thread.events[index].ordinal;
                    let record = records.get_mut(&call).expect("pending call record");
                    record.output_ordinal = Some(output_ordinal);
                    record.status = "matched";
                    thread.events[index].matched_ordinal = Some(call_ordinal);
                    thread.events[call].matched_ordinal = Some(output_ordinal);
                    thread.report.stats.matched_calls += 1;
                    bucket.pending.clear();
                    bucket.marked_ambiguous = 0;
                    bucket.completed += 1;
                }
                [] if bucket.completed > 0 => {
                    thread.report.stats.duplicate_outputs += 1;
                    diag(thread, diagnostics, index, "warning", "duplicate_output");
                }
                [] => {
                    thread.report.stats.orphan_outputs += 1;
                    diag(thread, diagnostics, index, "warning", "orphan_output");
                }
                _ => {
                    thread.report.stats.ambiguous_outputs += 1;
                    for call in &bucket.pending[bucket.marked_ambiguous..] {
                        if let Some(record) = records.get_mut(call) {
                            record.status = "ambiguous";
                        }
                    }
                    bucket.marked_ambiguous = bucket.pending.len();
                    diag(thread, diagnostics, index, "error", "ambiguous_output");
                    // Keep all candidates unresolved; do not guess a pairing.
                }
            }
        }
    }
    thread.report.stats.unmatched_calls += records
        .values()
        .filter(|r| r.output_ordinal.is_none() && r.status != "missing_call_id")
        .count();
    thread.report.calls = records.into_values().collect();
}

fn link_delegations(threads: &mut [SourceThread], diagnostics: &mut Vec<Diagnostic>) {
    // Both indexes are scoped by the declared parent. Repeated messages from
    // one child are one candidate, while aliases shared by children stay ambiguous.
    let mut targets: BTreeMap<(&str, &str), BTreeSet<usize>> = BTreeMap::new();
    let mut recipients: BTreeMap<(&str, &str), BTreeSet<usize>> = BTreeMap::new();
    for (i, thread) in threads.iter().enumerate() {
        let Some(parent) = thread.report.parent_thread_id.as_deref() else {
            continue;
        };
        targets
            .entry((parent, &thread.report.thread_id))
            .or_default()
            .insert(i);
        if let Some(path) = &thread.agent_path {
            targets.entry((parent, path)).or_default().insert(i);
        }
        for event in &thread.events {
            if event.selected && !event.inherited {
                if let Some(recipient) = event.recipient.as_deref() {
                    recipients.entry((parent, recipient)).or_default().insert(i);
                }
            }
        }
    }
    // Resolve into owned IDs before updating events; the indexes borrow only
    // compact structural strings and never retain message bodies.
    let mut links = Vec::new();
    for source in 0..threads.len() {
        let local_spawns: BTreeSet<usize> = threads[source]
            .events
            .iter()
            .filter(|event| event.is_spawn && !event.inherited)
            .map(|event| event.ordinal)
            .collect();
        let spawn_records: BTreeMap<usize, usize> = threads[source]
            .report
            .calls
            .iter()
            .enumerate()
            .filter(|(_, record)| record.is_spawn && local_spawns.contains(&record.call_ordinal))
            .map(|(index, record)| (record.call_ordinal, index))
            .collect();
        for index in 0..threads[source].events.len() {
            let event = &threads[source].events[index];
            if !event.selected || event.inherited || !event.is_output {
                continue;
            }
            let Some(call_ordinal) = event.matched_ordinal else {
                continue;
            };
            let Some(&record_index) = spawn_records.get(&call_ordinal) else {
                continue;
            };
            let parent = threads[source].report.thread_id.as_str();
            let direct = event
                .spawn_target
                .as_deref()
                .and_then(|target| targets.get(&(parent, target)));
            // A nonempty ambiguous direct identity must not be hidden by fallback.
            let (candidates, basis) = if direct.is_some() {
                (direct, "id_or_agent_path")
            } else {
                (
                    event
                        .spawn_task_name
                        .as_deref()
                        .and_then(|task| recipients.get(&(parent, task))),
                    "agent_message_recipient",
                )
            };
            if let Some(child) = candidates
                .filter(|set| set.len() == 1)
                .and_then(|set| set.first())
            {
                links.push((
                    source,
                    index,
                    record_index,
                    threads[*child].report.thread_id.clone(),
                    basis,
                ));
            } else {
                diag(
                    &threads[source],
                    diagnostics,
                    index,
                    "warning",
                    "unresolved_spawn_target",
                );
            }
        }
    }
    for (source, event, record, id, basis) in links {
        threads[source].events[event].child_thread_id = Some(id.clone());
        threads[source].report.calls[record].child_thread_id = Some(id);
        threads[source].report.calls[record].child_link_basis = Some(basis);
    }
}

fn add_stats(target: &mut Stats, value: &Stats) {
    macro_rules! sum { ($($field:ident),*) => { $(target.$field += value.$field;)* }; }
    sum!(
        raw_events,
        invalid_events,
        local_events,
        inherited_events,
        excluded_events,
        selected_events,
        ignored_events,
        duplicate_events,
        compactions,
        tool_calls,
        matched_calls,
        unmatched_calls,
        orphan_outputs,
        duplicate_outputs,
        ambiguous_outputs,
        delegations,
        inherited_delegations
    );
    for (key, count) in &value.event_types {
        *target.event_types.entry(key.clone()).or_default() += count;
    }
    for (key, count) in &value.event_classes {
        *target.event_classes.entry(key.clone()).or_default() += count;
    }
}

pub fn replay(input: &Path, options: ReplayOptions) -> Result<ReplayReport> {
    let started = Instant::now();
    let (root, files) = discover(input)?;
    let mut diagnostics = Vec::new();
    let mut threads: Vec<SourceThread> = files
        .iter()
        .map(|path| read_thread(&root, path, &mut diagnostics))
        .collect::<Result<_>>()?;
    let parents = hierarchy(&threads, &mut diagnostics);
    inherited_prefixes(&mut threads, &parents, &mut diagnostics);
    let mut cross_thread: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for (thread_index, thread) in threads.iter_mut().enumerate() {
        let excluded_thread = thread.report.kind == "guardian_review" && !options.include_guardian;
        for event in &mut thread.events {
            let stats = &mut thread.report.stats;
            stats.raw_events += 1;
            *stats.event_types.entry(event.kind.clone()).or_default() += 1;
            *stats.event_classes.entry(event.class.clone()).or_default() += 1;
            stats.invalid_events += usize::from(event.class == "invalid");
            stats.ignored_events += usize::from(event.class == "ignored");
            if event.inherited {
                stats.inherited_events += 1;
                stats.inherited_delegations += usize::from(event.is_spawn);
            } else {
                stats.local_events += 1;
            }
            event.selected = !excluded_thread && (!event.inherited || options.include_inherited);
            if !event.selected {
                stats.excluded_events += 1;
                continue;
            }
            stats.selected_events += 1;
            stats.compactions += usize::from(event.kind == "compacted");
            stats.delegations += usize::from(event.is_spawn);
            if event.is_call {
                if let Some(id) = &event.call_id {
                    cross_thread
                        .entry(id.clone())
                        .or_default()
                        .insert(thread_index);
                }
            }
        }
        correlate(thread, &mut diagnostics);
    }
    link_delegations(&mut threads, &mut diagnostics);
    let mut totals = Stats::default();
    for thread in &mut threads {
        add_stats(&mut totals, &thread.report.stats);
        if !options.stats_only {
            thread.report.events = std::mem::take(&mut thread.events);
        }
    }
    diagnostics.sort_by(|a, b| (&a.file, a.ordinal, a.code).cmp(&(&b.file, b.ordinal, b.code)));
    let elapsed = started.elapsed();
    let seconds = elapsed.as_secs_f64();
    Ok(ReplayReport {
        schema_version: 1,
        threads: threads.into_iter().map(|t| t.report).collect(),
        call_id_cross_thread_reuse: cross_thread.values().filter(|v| v.len() > 1).count(),
        elapsed_ms: seconds * 1000.0,
        events_per_second: if seconds > 0.0 {
            totals.raw_events as f64 / seconds
        } else {
            0.0
        },
        totals,
        diagnostics,
    })
}
