use super::*;
use serde_json::{json, Value};

fn write(dir: &std::path::Path, name: &str, values: &[Value]) {
    let text = values
        .iter()
        .map(|v| serde_json::to_string(v).unwrap())
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    std::fs::write(dir.join(name), text).unwrap();
}

fn meta(id: &str, parent: Option<&str>, source: &str) -> Value {
    json!({"type":"session_meta","payload":{"id":id,"session_id":"shared-family", "parent_thread_id":parent,"thread_source":source}})
}

fn event(kind: &str, payload: Value) -> Value {
    json!({"type":kind,"timestamp":"2026-01-01T00:00:00Z","payload":payload})
}

fn call(id: &str) -> Value {
    event(
        "response_item",
        json!({"type":"function_call","name":"test_tool","call_id":id,"arguments":"same action"}),
    )
}

fn output(id: &str) -> Value {
    event(
        "response_item",
        json!({"type":"function_call_output","call_id":id,"output":"private result"}),
    )
}

fn run(dir: &std::path::Path) -> ReplayReport {
    replay(dir, ReplayOptions::default()).unwrap()
}

fn has(report: &ReplayReport, code: &str) -> bool {
    report.diagnostics.iter().any(|d| d.code == code)
}

#[test]
fn simple_thread_preserves_all_source_records() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main.jsonl");
    std::fs::write(&path, concat!(
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"main\",\"session_id\":\"family\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[]}}\n"
    )).unwrap();
    assert_eq!(run(&path).totals.raw_events, 2);
}

#[test]
fn nested_threads_share_session_but_keep_identity_and_guardian_filter() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "a.jsonl",
        &[meta("main", None, "user"), call("shared"), output("shared")],
    );
    write(
        dir.path(),
        "b.jsonl",
        &[
            meta("worker", Some("main"), "subagent"),
            call("shared"),
            output("shared"),
        ],
    );
    write(
        dir.path(),
        "c.jsonl",
        &[meta("nested", Some("worker"), "subagent")],
    );
    write(
        dir.path(),
        "d.jsonl",
        &[
            meta("guardian", Some("nested"), "guardian_review"),
            call("shared"),
            output("shared"),
        ],
    );
    let report = run(dir.path());
    assert_eq!(report.threads.len(), 4);
    assert_eq!(report.totals.raw_events, 10);
    assert_eq!(report.totals.selected_events, 7);
    assert_eq!(report.totals.tool_calls, 2);
    assert_eq!(report.totals.matched_calls, 2);
    assert_eq!(report.call_id_cross_thread_reuse, 1);
    assert_eq!(
        report.threads[3].parent_thread_id.as_deref(),
        Some("nested")
    );
    let included = replay(
        dir.path(),
        ReplayOptions {
            include_guardian: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(included.totals.matched_calls, 3);
}

#[test]
fn explicit_fork_boundary_preserves_owner_and_excludes_inherited_calls() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = meta("child", Some("main"), "subagent");
    child["payload"]["forked_from_id"] = json!("main");
    child["payload"]["subagent_history_start_ordinal"] = json!(4);
    let spawn = event(
        "response_item",
        json!({"type":"function_call","call_id":"spawn","name":"spawn_agent"}),
    );
    write(
        dir.path(),
        "a.jsonl",
        &[meta("main", None, "user"), spawn.clone(), output("spawn")],
    );
    write(
        dir.path(),
        "b.jsonl",
        &[
            child,
            meta("main", None, "user"),
            spawn,
            output("spawn"),
            call("local"),
            output("local"),
        ],
    );
    let report = run(dir.path());
    assert_eq!(report.threads[1].thread_id, "child");
    assert_eq!(report.threads[1].metadata.len(), 2);
    assert_eq!(report.threads[1].stats.inherited_events, 3);
    assert_eq!(report.threads[1].stats.local_events, 3);
    assert_eq!(report.threads[1].stats.inherited_delegations, 1);
    assert_eq!(report.threads[1].stats.tool_calls, 1);
    assert!(!has(&report, "conflicting_thread_metadata"));
    let inherited = replay(
        dir.path(),
        ReplayOptions {
            include_inherited: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(inherited.threads[1].stats.tool_calls, 2);
}

#[test]
fn complete_calls_orphans_and_identical_legitimate_actions() {
    let dir = tempfile::tempdir().unwrap();
    let custom_call = event(
        "response_item",
        json!({"type":"custom_tool_call","call_id":"a","name":"tool","input":"same action"}),
    );
    let custom_output = event(
        "response_item",
        json!({"type":"custom_tool_call_output","call_id":"a","output":"done"}),
    );
    write(
        dir.path(),
        "main.jsonl",
        &[
            meta("main", None, "user"),
            output("orphan"),
            call("a"),
            call("b"),
            custom_call,
            output("a"),
            output("b"),
            custom_output,
            call("unfinished"),
        ],
    );
    let report = run(dir.path());
    assert_eq!(report.totals.tool_calls, 4);
    assert_eq!(report.totals.matched_calls, 3);
    assert_eq!(report.totals.unmatched_calls, 1);
    assert_eq!(report.totals.orphan_outputs, 1);
    assert_eq!(report.totals.duplicate_events, 0);
}

#[test]
fn duplicate_call_ids_remain_ambiguous_and_output_cannot_match_future_call() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.jsonl",
        &[
            meta("main", None, "user"),
            output("future"),
            call("future"),
            call("same"),
            call("same"),
            output("same"),
        ],
    );
    let report = run(dir.path());
    assert_eq!(report.totals.matched_calls, 0);
    assert_eq!(report.totals.orphan_outputs, 1);
    assert_eq!(report.totals.ambiguous_outputs, 1);
    assert_eq!(report.totals.unmatched_calls, 3);
    assert!(report.has_errors());
}

#[test]
fn duplicate_outputs_are_separate_from_orphans() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.jsonl",
        &[
            meta("main", None, "user"),
            call("a"),
            output("a"),
            output("a"),
        ],
    );
    let report = run(dir.path());
    assert_eq!(report.totals.matched_calls, 1);
    assert_eq!(report.totals.duplicate_outputs, 1);
    assert_eq!(report.totals.orphan_outputs, 0);
}

#[test]
fn source_positions_unknown_types_compaction_and_private_payloads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main.jsonl");
    let marker = "PRIVATE_CONTENT_MUST_NOT_ESCAPE";
    let values = [
        meta("main", None, "user"),
        event("compacted", json!({"message":marker})),
        event(
            "response_item",
            json!({"type":"reasoning", "encrypted_content":marker, "summary":marker}),
        ),
        event("future_record", json!({"secret":marker})),
        event("token_usage_record", json!({"thread_id":"main"})),
        event(
            "response_item",
            json!({"type":"agent_message","content":marker}),
        ),
        event(
            "inter_agent_communication_metadata",
            json!({"trigger_turn":marker}),
        ),
    ];
    write(dir.path(), "main.jsonl", &values);
    let mut text = std::fs::read_to_string(&path).unwrap();
    let first_bytes = text.find('\n').unwrap() + 1;
    text.insert(first_bytes, '\n');
    text.push_str("{\"secret\":\"PRIVATE_CONTENT_MUST_NOT_ESCAPE\"");
    std::fs::write(&path, text).unwrap();
    let report = run(dir.path());
    assert_eq!(report.totals.raw_events, 8);
    assert_eq!(report.totals.compactions, 1);
    assert_eq!(report.totals.invalid_events, 1);
    assert_eq!(report.threads[0].events[1].ordinal, 3);
    assert_eq!(
        report.threads[0].events[1].byte_offset,
        (first_bytes + 1) as u64
    );
    assert!(has(&report, "invalid_final_record"));
    let serialized = serde_json::to_string(&report).unwrap();
    assert!(!serialized.contains(marker));
    assert!(report.totals.event_types.contains_key("unknown"));
}

#[test]
fn invalid_records_do_not_discard_following_valid_records() {
    let dir = tempfile::tempdir().unwrap();
    let mut text = serde_json::to_string(&meta("main", None, "user")).unwrap() + "\nnot-json\n";
    text += &serde_json::to_string(&call("a")).unwrap();
    std::fs::write(dir.path().join("main.jsonl"), text).unwrap();
    let report = run(dir.path());
    assert_eq!(report.totals.raw_events, 3);
    assert_eq!(report.totals.invalid_events, 1);
    assert_eq!(report.totals.tool_calls, 1);
    assert!(has(&report, "invalid_json"));
}

#[test]
fn missing_parent_and_cycles_are_diagnostics_not_recursion() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "a.jsonl", &[meta("a", Some("b"), "subagent")]);
    write(dir.path(), "b.jsonl", &[meta("b", Some("a"), "subagent")]);
    write(
        dir.path(),
        "c.jsonl",
        &[meta("c", Some("absent"), "subagent")],
    );
    let report = run(dir.path());
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|d| d.code == "cyclic_parent")
            .count(),
        2
    );
    assert!(has(&report, "missing_parent"));
}

#[test]
fn timestamp_order_is_not_global_order_and_replay_is_deterministic() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = call("a");
    first["timestamp"] = json!("2026-01-02T00:00:00Z");
    first["ordinal"] = json!(99);
    write(
        dir.path(),
        "main.jsonl",
        &[meta("main", None, "user"), first, output("a")],
    );
    let a = run(dir.path());
    let b = run(dir.path());
    assert_eq!(a.totals.matched_calls, 1);
    assert_eq!(a.threads[0].events[1].source_ordinal, Some(99));
    fn stable(report: ReplayReport) -> Value {
        let mut value = serde_json::to_value(report).unwrap();
        value.as_object_mut().unwrap().remove("elapsed_ms");
        value.as_object_mut().unwrap().remove("events_per_second");
        value
    }
    assert_eq!(stable(a), stable(b));
}

#[test]
fn spawn_outputs_link_only_with_structural_target_and_parent_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let spawn = event(
        "response_item",
        json!({"type":"function_call","name":"collaboration.spawn_agent","call_id":"spawn"}),
    );
    let result = event(
        "response_item",
        json!({"type":"function_call_output","call_id":"spawn","output":"{\"agent_id\":\"child\"}"}),
    );
    write(
        dir.path(),
        "a.jsonl",
        &[meta("main", None, "user"), spawn, result],
    );
    write(
        dir.path(),
        "b.jsonl",
        &[meta("child", Some("main"), "subagent")],
    );
    let report = run(dir.path());
    assert_eq!(report.totals.delegations, 1);
    assert_eq!(
        report.threads[0].calls[0].child_thread_id.as_deref(),
        Some("child")
    );
}

#[test]
fn source_descriptor_supports_original_rollouts_without_archive_layout() {
    let dir = tempfile::tempdir().unwrap();
    let original = json!({"type":"session_meta","payload":{"id":"worker","session_id":"family","source":{"subagent":{"thread_spawn":{"parent_thread_id":"main"}}}}});
    write(dir.path(), "arbitrary.jsonl", &[original]);
    let report = run(dir.path());
    assert_eq!(report.threads[0].kind, "working");
    assert_eq!(report.threads[0].parent_thread_id.as_deref(), Some("main"));
}

#[test]
fn oversized_record_is_bounded_and_reader_resumes() {
    let dir = tempfile::tempdir().unwrap();
    let mut text = serde_json::to_string(&meta("main", None, "user")).unwrap() + "\n";
    text.push_str(&"x".repeat(super::reader::MAX_RECORD_BYTES + 100));
    text.push('\n');
    text.push_str(&serde_json::to_string(&call("a")).unwrap());
    std::fs::write(dir.path().join("main.jsonl"), text).unwrap();
    let report = run(dir.path());
    assert!(has(&report, "record_too_large"));
    assert_eq!(report.totals.raw_events, 3);
    assert_eq!(report.totals.tool_calls, 1);
}

#[test]
fn nested_inherited_parent_metadata_does_not_replace_guardian_owner() {
    let dir = tempfile::tempdir().unwrap();
    let mut guardian = meta("guardian", Some("worker"), "guardian_review");
    guardian["payload"]["subagent_history_start_ordinal"] = json!(2);
    write(
        dir.path(),
        "nested.jsonl",
        &[
            meta("worker", Some("root"), "subagent"),
            call("inherited"),
            guardian,
            call("guardian-local"),
        ],
    );
    let report = run(dir.path());
    assert_eq!(report.threads[0].thread_id, "guardian");
    assert_eq!(report.threads[0].kind, "guardian_review");
    assert_eq!(report.totals.tool_calls, 0);
    assert_eq!(report.threads[0].stats.inherited_events, 2);
}

#[test]
fn invalid_boundary_still_allows_identified_parent_prefix_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let mut one = call("one");
    one["payload"]["id"] = json!("event-one");
    let mut two = call("two");
    two["payload"]["id"] = json!("event-two");
    let mut child = meta("child", Some("root"), "subagent");
    child["payload"]["subagent_history_start_ordinal"] = json!(999);
    write(
        dir.path(),
        "a.jsonl",
        &[meta("root", None, "user"), one.clone(), two.clone()],
    );
    write(dir.path(), "b.jsonl", &[child, one, two, call("local")]);
    let report = run(dir.path());
    assert!(has(&report, "invalid_history_boundary"));
    assert_eq!(report.threads[1].stats.inherited_events, 2);
    assert_eq!(report.threads[1].stats.tool_calls, 1);
}

#[test]
fn unknown_type_values_cannot_disclose_private_payload() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.jsonl",
        &[
            meta("root", None, "user"),
            event(
                "PRIVATE_TYPE_MARKER",
                json!({"type":"PRIVATE_INNER_MARKER"}),
            ),
            event("response_item", json!({"type":"PRIVATE_SUBTYPE_MARKER"})),
        ],
    );
    let report = run(dir.path());
    let text = serde_json::to_string(&report).unwrap();
    assert!(!text.contains("PRIVATE_"));
    assert_eq!(report.totals.event_classes.get("unknown"), Some(&2));
}

#[test]
fn orphan_output_without_identifier_is_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.jsonl",
        &[
            meta("root", None, "user"),
            event(
                "response_item",
                json!({"type":"function_call_output","output":"unlinked"}),
            ),
        ],
    );
    let report = run(dir.path());
    assert_eq!(report.totals.orphan_outputs, 1);
    assert!(!report.has_errors());
}

#[test]
fn fork_boundary_uses_source_ordinals_without_reordering_records() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = meta("child", Some("root"), "subagent");
    child["ordinal"] = json!(0);
    child["payload"]["subagent_history_start_ordinal"] = json!(20);
    let mut inherited = call("inherited");
    inherited["ordinal"] = json!(10);
    let mut local = call("local");
    local["ordinal"] = json!(20);
    write(dir.path(), "main.jsonl", &[child, inherited, local]);
    let report = run(dir.path());
    assert_eq!(report.threads[0].stats.inherited_events, 1);
    assert_eq!(report.threads[0].stats.tool_calls, 1);
}

#[test]
fn user_and_assistant_message_roles_remain_structurally_distinct() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.jsonl",
        &[
            meta("root", None, "user"),
            event(
                "response_item",
                json!({"type":"message","role":"user","content":"private"}),
            ),
            event(
                "response_item",
                json!({"type":"message","role":"assistant","content":"private"}),
            ),
        ],
    );
    let report = serde_json::to_value(run(dir.path())).unwrap();
    assert_eq!(report["threads"][0]["events"][1]["role"], "user");
    assert_eq!(report["threads"][0]["events"][2]["role"], "assistant");
}

#[test]
fn large_ambiguous_bucket_preserves_every_unresolved_call() {
    let dir = tempfile::tempdir().unwrap();
    let mut values = vec![meta("root", None, "user")];
    values.extend((0..4000).map(|_| call("reused")));
    values.extend((0..4000).map(|_| output("reused")));
    write(dir.path(), "main.jsonl", &values);
    let report = run(dir.path());
    assert_eq!(report.totals.tool_calls, 4000);
    assert_eq!(report.totals.ambiguous_outputs, 4000);
    assert_eq!(report.totals.unmatched_calls, 4000);
    assert!(report.threads[0]
        .calls
        .iter()
        .all(|c| c.status == "ambiguous"));
}

fn spawn_task_result(call_id: &str, task: &str) -> Value {
    event(
        "response_item",
        json!({"type":"function_call_output","call_id":call_id,
        "output":serde_json::to_string(&json!({"task_name":task})).unwrap()}),
    )
}

fn agent_recipient(recipient: &str) -> Value {
    event(
        "response_item",
        json!({"type":"agent_message","recipient":recipient,
        "content":"PRIVATE_AGENT_MESSAGE"}),
    )
}

fn write_spawn_parent(dir: &std::path::Path) {
    write(
        dir,
        "a.jsonl",
        &[
            meta("parent", None, "user"),
            event(
                "response_item",
                json!({"type":"function_call","name":"spawn_agent","call_id":"spawn"}),
            ),
            spawn_task_result("spawn", "opaque-task"),
        ],
    );
}

#[test]
fn spawn_task_links_through_unique_local_child_recipient() {
    let dir = tempfile::tempdir().unwrap();
    write_spawn_parent(dir.path());
    write(
        dir.path(),
        "b.jsonl",
        &[
            meta("child", Some("parent"), "subagent"),
            agent_recipient("opaque-task"),
            agent_recipient("opaque-task"),
        ],
    );
    let report = run(dir.path());
    assert_eq!(
        report.threads[0].calls[0].child_thread_id.as_deref(),
        Some("child")
    );
    assert_eq!(
        report.threads[0].events[2].child_thread_id.as_deref(),
        Some("child")
    );
    assert!(!has(&report, "unresolved_spawn_target"));
    assert_eq!(
        report.threads[0].calls[0].child_link_basis,
        Some("agent_message_recipient")
    );
    assert!(!serde_json::to_string(&report)
        .unwrap()
        .contains("PRIVATE_AGENT_MESSAGE"));
}

#[test]
fn recipient_fallback_rejects_ambiguous_foreign_and_inherited_evidence() {
    for case in [
        "ambiguous",
        "foreign",
        "missing_parent",
        "inherited",
        "guardian",
        "ordinary_message",
    ] {
        let dir = tempfile::tempdir().unwrap();
        write_spawn_parent(dir.path());
        let mut metadata = meta(
            "child",
            match case {
                "foreign" => Some("another-parent"),
                "missing_parent" => None,
                _ => Some("parent"),
            },
            if case == "guardian" {
                "guardian_review"
            } else {
                "subagent"
            },
        );
        if case == "inherited" {
            metadata["payload"]["subagent_history_start_ordinal"] = json!(2);
        }
        let mut message = agent_recipient("opaque-task");
        if case == "ordinary_message" {
            message["payload"]["type"] = json!("message");
        }
        write(dir.path(), "b.jsonl", &[metadata, message, call("local")]);
        if case == "ambiguous" {
            write(
                dir.path(),
                "c.jsonl",
                &[
                    meta("other-child", Some("parent"), "subagent"),
                    agent_recipient("opaque-task"),
                ],
            );
        }
        let report = replay(
            dir.path(),
            ReplayOptions {
                include_inherited: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            report.threads[0].calls[0].child_thread_id.is_none(),
            "{case}"
        );
        assert!(has(&report, "unresolved_spawn_target"), "{case}");
    }
}

#[test]
fn recipient_alias_is_scoped_by_parent_and_cannot_override_direct_identity() {
    let dir = tempfile::tempdir().unwrap();
    write_spawn_parent(dir.path());
    write(
        dir.path(),
        "b.jsonl",
        &[
            meta("child", Some("parent"), "subagent"),
            agent_recipient("opaque-task"),
        ],
    );
    write(
        dir.path(),
        "c.jsonl",
        &[
            meta("foreign", Some("another-parent"), "subagent"),
            agent_recipient("opaque-task"),
        ],
    );
    assert_eq!(
        run(dir.path()).threads[0].calls[0]
            .child_thread_id
            .as_deref(),
        Some("child")
    );
    write(
        dir.path(),
        "d.jsonl",
        &[meta("opaque-task", Some("parent"), "subagent")],
    );
    assert_eq!(
        run(dir.path()).threads[0].calls[0]
            .child_thread_id
            .as_deref(),
        Some("opaque-task")
    );
    write(
        dir.path(),
        "e.jsonl",
        &[meta("opaque-task", Some("parent"), "subagent")],
    );
    assert!(run(dir.path()).threads[0].calls[0]
        .child_thread_id
        .is_none());
}

#[test]
fn inherited_spawn_copies_do_not_create_child_links() {
    let dir = tempfile::tempdir().unwrap();
    let mut parent = meta("parent", Some("ancestor"), "subagent");
    parent["payload"]["subagent_history_start_ordinal"] = json!(3);
    write(
        dir.path(),
        "a.jsonl",
        &[
            parent,
            event(
                "response_item",
                json!({"type":"function_call","name":"spawn_agent","call_id":"spawn"}),
            ),
            spawn_task_result("spawn", "opaque-task"),
            call("local"),
        ],
    );
    write(
        dir.path(),
        "b.jsonl",
        &[
            meta("child", Some("parent"), "subagent"),
            agent_recipient("opaque-task"),
        ],
    );
    let report = replay(
        dir.path(),
        ReplayOptions {
            include_inherited: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(report.threads[0].calls[0].child_thread_id.is_none());
}
