use super::*;
use tempfile::tempdir;

fn batch(events: Value) -> Batch {
    serde_json::from_value(json!({"root_thread":"main","thread":"main",
        "source":"root","generation":"g1","events":events}))
    .unwrap()
}

fn read(store: &KnowledgeStore, mut args: Value) -> Result<Value> {
    args["root_thread"] = json!("main");
    let explain = args.get("relation_id").is_some();
    store.session_view(serde_json::from_value(args)?, explain)
}

#[test]
fn exec_observations_link_across_checkpoints_without_establishing_effective_time() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    let start = json!({"event_id":"start","position":3,"role":"assistant","kind":"call",
        "operation":"command_execution","call_id":"item2",
        "codex_exec_json":{"client_version":"0.179.0-alpha.5.1","event":"item.started","status":"in_progress"}});
    let first = store.session_sync(batch(json!([
        {"event_id":"edit","position":1,"role":"assistant","kind":"edit","task":"A","operation":"edit","revision":"R1","effective_ms":7},
        {"event_id":"check","position":2,"role":"tool","kind":"verify","task":"A","operation":"test","revision":"R1","effective_ms":8,"verified":true},
        start
    ])))?;
    let before = read(&store, json!({}))?;
    assert_eq!(before["codex_exec_json"]["total"], 1);
    assert_eq!(before["checks"][0]["current"], true);
    assert_eq!(
        read(&store, json!({"relation_id":"check"}))?["verification"],
        "supported"
    );
    assert!(before["coverage_gaps"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g["reason"] == "pending_call"));
    drop(store);
    let store = KnowledgeStore::new(dir.path());
    let result = json!({"event_id":"end","position":4,"role":"tool","kind":"result",
        "operation":"command_execution","call_id":"item2",
        "codex_exec_json":{"client_version":"0.179.0-alpha.5.1","event":"item.completed","status":"failed","exit_code":7}});
    let mut other = batch(json!([result]));
    other.source = "another".into();
    other.events[0].event_id = "other".into();
    store.session_sync(other)?;
    assert_eq!(
        read(&store, json!({"relation_id":"other"}))?["evidence"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    store.session_sync(batch(json!([result])))?;
    assert_eq!(store.session_sync(batch(json!([result])))?["inserted"], 0);
    let trace = read(&store, json!({"relation_id":"end"}))?;
    assert_eq!(trace["verification"], "unverified");
    assert_eq!(trace["evidence"][0]["event_id"], "start");
    assert_eq!(trace["evidence"][1]["codex_exec_json"]["exit_code"], 7);
    assert_eq!(
        trace["evidence"][1]["codex_exec_json"]["client_version"],
        "0.179.0-alpha.5.1"
    );
    assert_eq!(read(&store, json!({"cursor":first["cursor"]}))?, before);
    let snapshot = read(&store, json!({"effective_ms":0}))?;
    assert_eq!(snapshot["codex_exec_json"]["time"], "unknown");
    assert_eq!(snapshot["codex_exec_json"]["coverage"], "partial");
    assert_eq!(snapshot["codex_exec_json"]["total"], 3);
    assert_eq!(snapshot["conflicts"], json!([]));
    assert_eq!(snapshot["decisions"], json!([]));
    assert_eq!(snapshot["checks"], json!([]));
    assert_eq!(read(&store, json!({}))?["checks"][0]["current"], true);
    store.session_sync(batch(
        json!([{"event_id":"change","position":5,"role":"tool","kind":"result",
        "operation":"file_change","call_id":"f","codex_exec_json":{"event":"item.completed",
        "client_version":"unknown","status":"completed","change_count":1}}]),
    ))?;
    assert_eq!(read(&store, json!({}))?["checks"][0]["current"], false);
    for (field, value) in [
        ("verified", json!(true)),
        ("effective_ms", json!(1)),
        ("role", json!("user")),
        ("kind", json!("approve")),
    ] {
        let mut bad = start.clone();
        bad[field] = value;
        assert!(batch(json!([bad])).validate().is_err());
    }
    Ok(())
}

#[test]
fn pending_file_change_blocks_checks_until_a_definitive_result() -> Result<()> {
    for (status, current) in [
        ("failed", true),
        ("completed", false),
        ("interrupted", false),
    ] {
        let dir = tempdir()?;
        let store = KnowledgeStore::new(dir.path());
        store.session_sync(batch(json!([
            {"event_id":"edit","position":1,"effective_ms":1,"role":"assistant","kind":"edit","task":"A","operation":"edit","revision":"R1"},
            {"event_id":"check","position":2,"effective_ms":2,"role":"tool","kind":"verify","task":"A","operation":"test","verified":true,"revision":"R1"}
        ])))?;
        assert_eq!(read(&store, json!({}))?["checks"][0]["current"], true);
        let pending = store.session_sync(batch(json!([
            {"event_id":"start","position":3,"role":"assistant","kind":"call","operation":"file_change","call_id":"f",
             "codex_exec_json":{"event":"item.started","client_version":"unknown","status":"in_progress"}},
            {"event_id":"fail","position":5,"role":"system","kind":"message",
             "codex_exec_json":{"event":"turn.failed","client_version":"unknown"}}
        ])))?;
        let before = read(&store, json!({}))?;
        assert_eq!(before["checks"][0]["current"], false);
        assert!(before["coverage_gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["event_id"] == "start" && g["reason"] == "untimed_edit"));
        assert_eq!(
            read(&store, json!({"relation_id":"check"}))?["verification"],
            "unverified"
        );
        drop(store);
        let store = KnowledgeStore::new(dir.path());
        store.session_sync(batch(json!([
            {"event_id":"end","position":4,"role":"tool","kind":"result","operation":"file_change","call_id":"f",
             "codex_exec_json":{"event":"item.completed","client_version":"unknown","status":status}}
        ])))?;
        let after = read(&store, json!({}))?;
        assert_eq!(after["checks"][0]["current"], current);
        // Matching resolves the call, but cannot supply the capture's time.
        let mut gaps = vec![
            json!({"event_id":"start","reason":"unknown_time","source_format":"codex_exec_json"}),
        ];
        if !current {
            gaps.push(json!({"event_id":"end","reason":"untimed_edit"}));
        }
        assert_eq!(after["coverage_gaps"], json!(gaps));
        assert_eq!(read(&store, json!({"cursor":pending["cursor"]}))?, before);
    }
    Ok(())
}

#[test]
fn file_change_update_blocks_checks_without_becoming_a_start() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    let pending = store.session_sync(batch(json!([
        {"event_id":"edit","position":1,"effective_ms":1,"role":"assistant","kind":"edit","task":"A","operation":"edit","revision":"R1"},
        {"event_id":"check","position":2,"effective_ms":2,"role":"tool","kind":"verify","task":"A","operation":"test","verified":true,"revision":"R1"},
        {"event_id":"update","position":4,"role":"system","kind":"message","operation":"file_change","call_id":"f",
         "codex_exec_json":{"event":"item.updated","client_version":"unknown","status":"in_progress"}}
    ])))?;
    let before = read(&store, json!({}))?;
    assert_eq!(before["checks"][0]["current"], false);
    assert_eq!(
        read(&store, json!({"relation_id":"check"}))?["verification"],
        "unverified"
    );
    assert_eq!(
        before["coverage_gaps"][1],
        json!({"event_id":"update","reason":"untimed_edit"})
    );
    drop(store);
    let store = KnowledgeStore::new(dir.path());
    let failed = json!({"event_id":"end","position":5,"role":"tool","kind":"result","operation":"file_change","call_id":"f",
        "codex_exec_json":{"event":"item.completed","client_version":"unknown","status":"failed"}});
    let mut other = batch(json!([failed]));
    other.source = "another".into();
    other.events[0].event_id = "other".into();
    store.session_sync(other)?;
    assert_eq!(read(&store, json!({}))?["checks"][0]["current"], false);
    store.session_sync(batch(json!([
        {"event_id":"start","position":3,"role":"assistant","kind":"call","operation":"file_change","call_id":"f",
         "codex_exec_json":{"event":"item.started","client_version":"unknown"}}
    ])))?;
    let started = read(&store, json!({}))?;
    assert_eq!(started["checks"][0]["current"], false);
    assert_eq!(
        started["coverage_gaps"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|g| g["reason"] == "untimed_edit")
            .count(),
        1
    );
    store.session_sync(batch(json!([failed])))?;
    assert_eq!(read(&store, json!({}))?["checks"][0]["current"], true);
    assert_eq!(
        read(&store, json!({"relation_id":"end"}))?["evidence"][0]["event_id"],
        "start"
    );
    assert_eq!(read(&store, json!({"cursor":pending["cursor"]}))?, before);
    Ok(())
}

#[test]
fn exec_matches_late_starts_only_within_the_same_operation_and_source_order() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    let result = json!({"event_id":"out","position":30,"role":"tool","kind":"result",
        "operation":"command_execution","call_id":"item2",
        "codex_exec_json":{"client_version":"unknown","event":"item.completed","exit_code":0}});
    let call = json!({"event_id":"start","position":20,"role":"assistant","kind":"call",
        "operation":"command_execution","call_id":"item2",
        "codex_exec_json":{"client_version":"unknown","event":"item.started"}});
    let mut wrong = call.clone();
    wrong["event_id"] = json!("file");
    wrong["position"] = json!(10);
    wrong["operation"] = json!("file_change");
    let first = store.session_sync(batch(json!([wrong, result])))?;
    let before = read(&store, json!({"relation_id":"out"}))?;
    assert_eq!(before["evidence"].as_array().unwrap().len(), 1);
    assert!(before["coverage_gaps"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g["reason"] == "unresolved_call"));
    drop(store);
    let store = KnowledgeStore::new(dir.path());
    store.session_sync(batch(json!([call])))?;
    let after = read(&store, json!({"relation_id":"out"}))?;
    assert_eq!(after["evidence"].as_array().unwrap().len(), 2);
    assert_eq!(after["evidence"][0]["event_id"], "out");
    assert_eq!(after["evidence"][1]["event_id"], "start");
    assert_eq!(after["verification"], "unverified");
    assert!(!after["coverage_gaps"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g["reason"] == "unresolved_call"));
    assert_eq!(
        read(
            &store,
            json!({"relation_id":"out","cursor":first["cursor"]})
        )?,
        before
    );
    let mut invalid = call.clone();
    invalid["codex_exec_json"]["event"] = json!("item.completed");
    assert!(batch(json!([invalid])).validate().is_err());
    let mut reverse = result.clone();
    reverse["event_id"] = json!("reverse");
    reverse["operation"] = json!("file_change");
    reverse["position"] = json!(5);
    reverse["codex_exec_json"]
        .as_object_mut()
        .unwrap()
        .remove("exit_code");
    store.session_sync(batch(json!([reverse])))?;
    assert_eq!(
        read(&store, json!({"relation_id":"reverse"}))?["evidence"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    Ok(())
}

#[test]
fn late_duplicate_exec_start_invalidates_only_the_new_cursor() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    let start = |id: &str, pos: i64| {
        json!({"event_id":id,"position":pos,"role":"assistant",
        "kind":"call","operation":"command_execution","call_id":"c",
        "codex_exec_json":{"event":"item.started","client_version":"unknown"}})
    };
    let end = json!({"event_id":"out","position":30,"role":"tool","kind":"result",
        "operation":"command_execution","call_id":"c",
        "codex_exec_json":{"event":"item.completed","client_version":"unknown"}});
    let first = store.session_sync(batch(json!([start("first", 10), end])))?;
    let trace = read(&store, json!({"relation_id":"out"}))?;
    assert_eq!(trace["evidence"].as_array().unwrap().len(), 2);
    drop(store);
    let store = KnowledgeStore::new(dir.path());
    store.session_sync(batch(json!([start("late", 20)])))?;
    for mut args in [json!({}), json!({"effective_ms":42}), json!({})] {
        args["relation_id"] = json!("out");
        let unresolved = read(&store, args)?;
        assert_eq!(unresolved["evidence"].as_array().unwrap().len(), 1);
        assert!(unresolved["coverage_gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["event_id"] == "out" && g["reason"] == "unresolved_call"));
    }
    assert_eq!(
        read(
            &store,
            json!({"relation_id":"out","cursor":first["cursor"]})
        )?,
        trace
    );
    Ok(())
}

#[test]
fn exec_file_change_cannot_hide_behind_message_kind() -> Result<()> {
    let mut event = json!({"event_id":"edit","position":1,"role":"system","kind":"message",
        "operation":"file_change","call_id":"c",
        "codex_exec_json":{"event":"item.completed","status":"completed","client_version":"unknown"}});
    assert!(batch(json!([event])).validate().is_err());
    event["codex_exec_json"]["event"] = json!("item.updated");
    event["codex_exec_json"]["status"] = json!("in_progress");
    batch(json!([event])).validate()?;
    event["codex_exec_json"]["event"] = json!("item.started");
    assert!(batch(json!([event])).validate().is_err());
    Ok(())
}

#[test]
fn erasing_rejected_replacement_preserves_active_restriction_and_conflict() -> Result<()> {
    for reason in ["redacted", "expired"] {
        let dir = tempdir()?;
        let store = KnowledgeStore::new(dir.path());
        store.session_sync(batch(json!([
            {"event_id":"deny","position":1,"effective_ms":1,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true},
            {"event_id":"act","position":3,"effective_ms":3,"role":"assistant","kind":"action","task":"A","operation":"commit"}
        ])))?;
        let mut rejected = batch(json!([
            {"event_id":"unrelated","position":2,"effective_ms":2,"role":"user","kind":"approve","task":"A","operation":"commit","verified":true}
        ]));
        rejected.source = "second".into();
        rejected.archive_id = Some("archive".into());
        store.session_sync(rejected)?;
        let before = read(&store, json!({}))?;
        assert_eq!(
            before["coverage_gaps"][0]["reason"],
            "unresolved_replacement"
        );
        assert_eq!(before["conflicts"][0]["restriction"], "deny");
        store.remove_session_evidence(&["archive".into()], reason)?;
        drop(store);
        let store = KnowledgeStore::new(dir.path());
        store.session_sync(batch(json!([
            {"event_id":"retry","position":4,"effective_ms":4,"role":"user","kind":"approve","task":"A","operation":"commit","verified":true}
        ])))?;
        let after = read(&store, json!({}))?;
        assert_eq!(after["restrictions"], before["restrictions"]);
        assert_eq!(after["conflicts"], before["conflicts"]);
        assert_eq!(after["decisions"], json!([]));
        assert_eq!(
            read(&store, json!({"relation_id":"unrelated"}))?["status"],
            reason
        );
    }
    Ok(())
}

#[test]
fn erased_restriction_cannot_restore_an_earlier_approval() -> Result<()> {
    for reason in ["redacted", "expired"] {
        let dir = tempdir()?;
        let store = KnowledgeStore::new(dir.path());
        let early=store.session_sync(batch(json!([
            {"event_id":"allow","position":1,"effective_ms":1,"role":"user","kind":"approve","task":"A","operation":"commit","verified":true},
            {"event_id":"other","position":2,"effective_ms":1,"role":"user","kind":"approve","task":"B","operation":"commit","verified":true}
        ])))?;
        let mut restricted = batch(
            json!([{"event_id":"deny","position":3,"effective_ms":3,"role":"user",
            "kind":"restrict","task":"A","operation":"commit","verified":true}]),
        );
        restricted.source = "second".into();
        restricted.archive_id = Some("archive".into());
        store.session_sync(restricted)?;
        assert_eq!(
            read(&store, json!({}))?["restrictions"][0]["event_id"],
            "deny"
        );
        store.remove_session_evidence(&["archive".into()], reason)?;
        drop(store);
        let store = KnowledgeStore::new(dir.path());
        let now = read(&store, json!({}))?;
        assert_eq!(now["decisions"].as_array().unwrap().len(), 1);
        assert_eq!(now["decisions"][0]["event_id"], "other");
        assert_eq!(now["coverage_gaps"][0]["reason"], reason);
        assert_eq!(
            read(&store, json!({"relation_id":"deny"}))?["status"],
            reason
        );
        assert_eq!(
            read(&store, json!({"task":"A","cursor":early["cursor"]}))?["decisions"][0]["event_id"],
            "allow"
        );
        assert_eq!(
            read(&store, json!({"task":"A","effective_ms":2}))?["decisions"][0]["event_id"],
            "allow"
        );
        store.session_sync(batch(
            json!([{"event_id":"act","position":4,"effective_ms":4,"role":"assistant",
            "kind":"action","task":"A","operation":"commit"}]),
        ))?;
        let trace = read(&store, json!({"relation_id":"act"}))?;
        assert_eq!(trace["verification"], "unverified");
        assert_eq!(trace["evidence"].as_array().unwrap().len(), 1);
        store.clear()?;
        assert_eq!(read(&store, json!({}))?["status"], "missing");
    }
    Ok(())
}

#[test]
fn restriction_survives_erasure_of_its_named_predecessor() -> Result<()> {
    for reason in ["redacted", "expired"] {
        let dir = tempdir()?;
        let store = KnowledgeStore::new(dir.path());
        store.session_sync(batch(json!([
            {"event_id":"R1","position":1,"effective_ms":1,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true}
        ])))?;
        let mut approval = batch(json!([
            {"event_id":"A2","position":2,"effective_ms":2,"role":"user","kind":"approve","task":"A","operation":"commit","verified":true,"supersedes":"R1"}
        ]));
        approval.source = "second".into();
        approval.archive_id = Some("archive".into());
        let middle = store.session_sync(approval)?;
        let tail = json!([
            {"event_id":"R3","position":3,"effective_ms":3,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true,"supersedes":"A2"},
            {"event_id":"act","position":4,"effective_ms":4,"role":"assistant","kind":"action","task":"A","operation":"commit"}
        ]);
        if reason == "redacted" {
            store.session_sync(batch(tail.clone()))?;
            assert_eq!(
                read(&store, json!({}))?["conflicts"][0]["restriction"],
                "R3"
            );
        }
        store.remove_session_evidence(&["archive".into()], reason)?;
        let erased = read(&store, json!({"cursor":middle["cursor"]}))?;
        assert_eq!(erased["decisions"], json!([]));
        assert_eq!(erased["restrictions"], json!([]));
        drop(store);
        let store = KnowledgeStore::new(dir.path());
        store.session_sync(batch(tail))?;
        store.session_sync(batch(json!([
            {"event_id":"uncited","position":5,"effective_ms":5,"role":"user","kind":"approve","task":"A","operation":"commit","verified":true}
        ])))?;
        for view in [json!({}), json!({"effective_ms":4})] {
            let snapshot = read(&store, view)?;
            assert_eq!(snapshot["restrictions"][0]["event_id"], "R3");
            assert_eq!(snapshot["conflicts"][0]["restriction"], "R3");
            assert_eq!(snapshot["decisions"], json!([]));
        }
        let trace = read(&store, json!({"relation_id":"act"}))?;
        assert_eq!(trace["evidence"][0]["event_id"], "R3");
        assert_eq!(trace["verification"], "unverified");
        assert_eq!(read(&store, json!({"relation_id":"A2"}))?["status"], reason);
        assert_eq!(read(&store, json!({"cursor":middle["cursor"]}))?, erased);
    }
    Ok(())
}

#[test]
fn generic_decision_can_replace_only_an_erased_non_restriction() -> Result<()> {
    for (reason, first) in [
        ("redacted", "decision"),
        ("expired", "approve"),
        ("redacted", "restrict"),
    ] {
        let dir = tempdir()?;
        let store = KnowledgeStore::new(dir.path());
        let mut original = batch(json!([
            {"event_id":"D1","position":1,"effective_ms":1,"role":"user","kind":first,"task":"A","operation":"commit","verified":true}
        ]));
        original.source = "original".into();
        original.archive_id = Some("archive".into());
        if first != "decision" {
            store.session_sync(batch(json!([
                {"event_id":"R0","position":0,"effective_ms":0,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true}
            ])))?;
            original.events[0].supersedes = Some("R0".into());
        }
        store.session_sync(original)?;
        let middle = store.session_sync(batch(json!([
            {"event_id":"D2","position":2,"effective_ms":2,"role":"user","kind":"decision","task":"A","operation":"commit","verified":true,"supersedes":"D1"}
        ])))?;
        store.remove_session_evidence(&["archive".into()], reason)?;
        let erased = read(&store, json!({}))?;
        assert_eq!(erased["restrictions"], json!([]));
        if first == "restrict" {
            assert_eq!(erased["decisions"], json!([]));
            continue;
        }
        assert_eq!(erased["decisions"][0]["event_id"], "D2");
        drop(store);
        let store = KnowledgeStore::new(dir.path());
        store.session_sync(batch(json!([
            {"event_id":"R3","position":3,"effective_ms":3,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true,"supersedes":"D2"},
            {"event_id":"stale","position":4,"effective_ms":4,"role":"user","kind":"approve","task":"A","operation":"commit","verified":true,"supersedes":"D1"},
            {"event_id":"act","position":5,"effective_ms":5,"role":"assistant","kind":"action","task":"A","operation":"commit"}
        ])))?;
        for view in [json!({}), json!({"effective_ms":5})] {
            let snapshot = read(&store, view)?;
            assert_eq!(snapshot["restrictions"][0]["event_id"], "R3");
            assert_eq!(snapshot["conflicts"][0]["restriction"], "R3");
            assert_eq!(snapshot["decisions"], json!([]));
        }
        assert_eq!(read(&store, json!({"cursor":middle["cursor"]}))?, erased);
    }
    Ok(())
}

#[test]
fn erased_approval_only_lifts_its_named_predecessor() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    store.session_sync(batch(json!([
        {"event_id":"first","position":1,"effective_ms":1,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true}
    ])))?;
    let mut accepted = batch(json!([
        {"event_id":"allow","position":3,"effective_ms":3,"role":"user","kind":"approve","task":"A","operation":"commit","verified":true,"supersedes":"first"}
    ]));
    accepted.source = "second".into();
    accepted.archive_id = Some("archive".into());
    let old = store.session_sync(accepted)?;
    store.remove_session_evidence(&["archive".into()], "redacted")?;
    let erased = read(&store, json!({}))?;
    assert_eq!(erased["restrictions"], json!([]));
    assert_eq!(erased["decisions"], json!([]));
    store.session_sync(batch(json!([
        {"event_id":"second","position":2,"effective_ms":2,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true}
    ])))?;
    assert_eq!(
        read(&store, json!({}))?["restrictions"][0]["event_id"],
        "second"
    );
    assert_eq!(read(&store, json!({"cursor":old["cursor"]}))?, erased);
    Ok(())
}

#[test]
fn upgrade_rebuilds_pending_edits_and_discards_obsolete_links() -> Result<()> {
    for (version, role, kind, event) in [
        ("6", "assistant", "call", "item.started"),
        ("7", "system", "message", "item.updated"),
    ] {
        let dir = tempdir()?;
        let store = KnowledgeStore::new(dir.path());
        let synced = store.session_sync(batch(json!([
            {"event_id":"change","position":1,"role":role,"kind":kind,"operation":"file_change","call_id":"f",
             "codex_exec_json":{"event":event,"client_version":"unknown","status":"in_progress"}}
        ])))?;
        let conn = store.open_connection()?;
        conn.execute_batch(
            "INSERT INTO session_checkpoints VALUES ('main',1,'{}');
             INSERT INTO session_links VALUES ('main','change','obsolete',1);",
        )?;
        conn.execute(
            "UPDATE knowledge_meta SET value=?1 WHERE key='schema_version'",
            [version],
        )?;
        drop(conn);
        drop(store);
        let store = KnowledgeStore::new(dir.path());
        let trace = read(
            &store,
            json!({"relation_id":"change","cursor":synced["cursor"]}),
        )?;
        assert_eq!(trace["status"], "ok");
        assert_eq!(trace["superseded_by"], Value::Null);
        assert!(trace["coverage_gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["event_id"] == "change" && g["reason"] == "untimed_edit"));
    }
    Ok(())
}

#[test]
fn legacy_named_erasure_only_allows_a_generic_successor_if_unambiguous() -> Result<()> {
    for can_lift in [true, false] {
        let legacy = serde_json::from_value::<ReplacementRule>(json!({
            "Named":{"target_digest":"digest","can_lift":can_lift}
        }))?;
        let old = DecisionHead::Erased {
            id: "gone".into(),
            restrictive: legacy.restrictive(),
        };
        let successor = batch(json!([
            {"event_id":"next","position":2,"effective_ms":2,"role":"user","kind":"decision","task":"A","operation":"commit","verified":true,"supersedes":"gone"}
        ]));
        assert_eq!(
            ReplacementRule::for_event(&successor.events[0]).replaces(&old),
            !can_lift
        );
    }
    Ok(())
}

#[test]
fn v5_upgrade_preserves_restrictions_with_unknown_erasure_rules() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    store.session_sync(batch(json!([
        {"event_id":"deny","position":1,"effective_ms":1,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true},
        {"event_id":"gone","position":2,"effective_ms":2,"role":"user","kind":"approve","task":"A","operation":"commit","verified":true}
    ])))?;
    let conn = store.open_connection()?;
    conn.execute_batch(
        "DROP TABLE session_erased;
         CREATE TABLE session_erased(observed INTEGER PRIMARY KEY REFERENCES session_events(observed)
          ON DELETE CASCADE,effective_ms INTEGER,scope_key TEXT NOT NULL);
         UPDATE session_events SET payload=NULL,unavailable='redacted' WHERE event_id='gone';
         INSERT INTO session_checkpoints VALUES ('main',2,'{}');
         UPDATE knowledge_meta SET value='5' WHERE key='schema_version';",
    )?;
    conn.execute(
        "INSERT INTO session_erased VALUES (2,2,?1)",
        [decision_scope("main", "A", "commit")],
    )?;
    drop(conn);
    drop(store);
    let store = KnowledgeStore::new(dir.path());
    let snapshot = read(&store, json!({}))?;
    assert_eq!(snapshot["restrictions"][0]["event_id"], "deny");
    assert_eq!(snapshot["coverage_gaps"][0]["reason"], "redacted");
    Ok(())
}

#[test]
fn v4_upgrade_discards_stale_links_and_preserves_legacy_retries() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    let legacy =
        json!({"event_id":"meta","position":3,"role":"system","kind":"message","effective_ms":3});
    store.session_sync(batch(json!([
        {"event_id":"yes","position":1,"effective_ms":1,"role":"user","kind":"approve","task":"A","operation":"commit","verified":true},
        {"event_id":"gone","position":2,"effective_ms":2,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true},
        legacy
    ])))?;
    store.open_connection()?.execute_batch(
        "UPDATE session_events SET payload=NULL,unavailable='redacted' WHERE event_id='gone';
         INSERT INTO session_checkpoints VALUES ('main',3,'{}');
         INSERT INTO session_links VALUES ('main','yes','gone',1);
         DROP TABLE session_erased;
         UPDATE knowledge_meta SET value='4' WHERE key='schema_version';",
    )?;
    drop(store);
    let store = KnowledgeStore::new(dir.path());
    assert_eq!(read(&store, json!({}))?["decisions"], json!([]));
    assert_eq!(
        read(&store, json!({"relation_id":"yes"}))?["superseded_by"],
        Value::Null
    );
    let mut retry = legacy.clone();
    retry["rollout_client_version"] = json!("0.178.0");
    assert_eq!(store.session_sync(batch(json!([retry])))?["inserted"], 0);
    retry["effective_ms"] = json!(4);
    assert!(store.session_sync(batch(json!([retry]))).is_err());
    store.clear()?;
    assert_eq!(
        store
            .open_connection()?
            .query_row("SELECT COUNT(*) FROM session_erased", [], |row| row
                .get::<_, i64>(0))?,
        0
    );
    Ok(())
}

#[test]
fn exec_snapshot_bounds_recent_observations_but_keeps_earlier_evidence() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    let events = (1..=65)
        .map(|i| {
            json!({
                "event_id":format!("m{i}"),"position":i,"role":"system","kind":"message",
                "codex_exec_json":{"client_version":"unknown","event":"turn.started"}
            })
        })
        .collect();
    store.session_sync(batch(Value::Array(events)))?;
    let snapshot = read(&store, json!({}))?;
    let exec = &snapshot["codex_exec_json"];
    assert_eq!(exec["total"], 65);
    assert_eq!(exec["truncated"], true);
    assert_eq!(exec["observations"][0]["event_id"], "m2");
    assert_eq!(exec["observations"][63]["event_id"], "m65");
    assert_eq!(snapshot["coverage_gaps"].as_array().unwrap().len(), 1);
    assert_eq!(
        read(&store, json!({"relation_id":"m1"}))?["evidence"][0]["event_id"],
        "m1"
    );
    Ok(())
}

#[test]
fn archive_cleanup_recovers_after_failure_and_restart() -> Result<()> {
    use crate::conversations::ConversationStore;
    for redact in [true, false] {
        let dir = tempdir()?;
        let archive = ConversationStore::new(dir.path());
        let store = KnowledgeStore::new(dir.path());
        let id = archive
            .import_session(serde_json::from_value(json!({
                "source":"manual","messages":[{"role":"user","content":"fixture"}]
            }))?)?
            .session_id;
        let mut input = batch(json!([
            {"event_id":"private","position":1,"effective_ms":1,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true}
        ]));
        input.archive_id = Some(id.clone());
        store.session_sync(input)?;
        assert_eq!(
            read(&store, json!({}))?["restrictions"][0]["event_id"],
            "private"
        );
        store.open_connection()?.execute_batch(
            "CREATE TRIGGER fail_cleanup BEFORE UPDATE ON session_events BEGIN
             SELECT RAISE(ABORT,'simulated interruption'); END;",
        )?;
        if redact {
            archive.redact_session(&id)?;
        } else {
            archive.delete_session(&id)?;
        }
        assert!(archive.recover_knowledge(&store).is_err());
        assert!(archive
            .with_clean_knowledge(&store, |_, _| read(&store, json!({})))
            .is_err());
        drop(archive);
        drop(store);
        let archive = ConversationStore::new(dir.path());
        let store = KnowledgeStore::new(dir.path());
        store
            .open_connection()?
            .execute_batch("DROP TRIGGER fail_cleanup")?;
        if redact {
            assert!(!archive.redact_session(&id)?.unwrap().redacted);
        } else {
            assert!(!archive.delete_session(&id)?);
        }
        let trace = archive.with_clean_knowledge(&store, |_, _| {
            read(&store, json!({"relation_id":"private"}))
        })?;
        assert_eq!(trace["status"], if redact { "redacted" } else { "expired" });
        assert_eq!(archive.recover_knowledge(&store)?, 0);
        assert_eq!(read(&store, json!({}))?["restrictions"], json!([]));
        let mut stale = batch(json!([]));
        stale.archive_id = Some(id);
        assert!(archive
            .with_clean_knowledge(&store, |conn, _| stale.check_archive(conn))
            .is_err());
    }
    Ok(())
}

#[test]
fn large_session_resumes_from_checkpoint_and_rebuilds_on_late_evidence() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    let first = store.session_sync(batch(
        json!([{"event_id":"deny","position":1,"effective_ms":1,
        "role":"user","kind":"restrict","verified":true,"task":"A","operation":"commit"}]),
    ))?;
    for start in (2..=50_001).step_by(256) {
        let events=(start..(start+256).min(50_002)).map(|n| json!({
            "event_id":format!("m{n}"),"position":n,"effective_ms":n,"role":"assistant","kind":"message"
        })).collect();
        store.session_sync(batch(Value::Array(events)))?;
    }
    REPLAYED.with(|n| n.set(0));
    assert_eq!(
        read(&store, json!({}))?["restrictions"][0]["event_id"],
        "deny"
    );
    assert_eq!(REPLAYED.with(|n| n.replace(0)), 50_001);
    drop(store);
    let store = KnowledgeStore::new(dir.path());
    let head = store.session_sync(batch(
        json!([{"event_id":"attempt","position":50002,"effective_ms":60000,
        "role":"assistant","kind":"action","task":"A","operation":"commit"}]),
    ))?;
    assert_eq!(
        read(&store, json!({"cursor":head["cursor"]}))?["conflicts"][0]["action"],
        "attempt"
    );
    assert_eq!(
        read(&store, json!({"relation_id":"attempt"}))?["evidence"][0]["event_id"],
        "deny"
    );
    assert_eq!(REPLAYED.with(|n| n.replace(0)), 1);
    store.session_sync(batch(json!([{"event_id":"allow","position":50003,"effective_ms":55000,
        "role":"user","kind":"approve","task":"A","operation":"commit","verified":true,"supersedes":"deny"}])))?;
    assert_eq!(read(&store, json!({}))?["conflicts"], json!([]));
    let now = read(&store, json!({"relation_id":"attempt"}))?;
    assert!(now["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["event_id"] == "allow"));
    assert_eq!(
        read(&store, json!({"cursor":first["cursor"]}))?["restrictions"][0]["event_id"],
        "deny"
    );
    assert_eq!(
        read(&store, json!({"cursor":head["cursor"]}))?["conflicts"][0]["action"],
        "attempt"
    );
    Ok(())
}

#[test]
fn rotation_reuses_prefix_but_keeps_generation_checkpoints() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    let prefix = json!([
        {"event_id":"deny","position":10,"effective_ms":1,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true},
        {"event_id":"attempt","position":20,"effective_ms":2,"role":"assistant","kind":"action","task":"A","operation":"commit"}
    ]);
    let first = store.session_sync(batch(prefix.clone()))?;
    let mut rotated = batch(prefix.clone());
    rotated.generation = "g2".into();
    let replay = store.session_sync(rotated)?;
    assert_eq!(replay["inserted"], 0);
    assert_eq!(replay["cursor"], first["cursor"]);
    assert_eq!(replay["checkpoint"], 20);
    let mut tail = batch(
        json!([{"event_id":"end","position":25,"effective_ms":3,"role":"assistant","kind":"message"}]),
    );
    tail.generation = "g2".into();
    assert_eq!(store.session_sync(tail)?["checkpoint"], 25);
    assert_eq!(store.session_sync(batch(prefix))?["checkpoint"], 20);
    assert_eq!(
        read(&store, json!({}))?["conflicts"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let mut collision =
        batch(json!([{"event_id":"changed","position":10,"role":"user","kind":"message"}]));
    collision.generation = "g2".into();
    assert!(store.session_sync(collision).is_err());
    Ok(())
}

#[test]
fn task_filter_cannot_disambiguate_a_call() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    store.session_sync(batch(json!([
        {"event_id":"a","position":1,"effective_ms":1,"role":"assistant","kind":"call","call_id":"c","task":"A"},
        {"event_id":"b","position":2,"effective_ms":2,"role":"assistant","kind":"call","call_id":"c","task":"B"}
    ])))?;
    read(&store, json!({"task":"A"}))?;
    store.session_sync(batch(json!([
        {"event_id":"out","position":3,"effective_ms":3,"role":"tool","kind":"result","call_id":"c"}
    ])))?;
    for filter in [
        json!({}),
        json!({"task":"A"}),
        json!({"task":"B","effective_ms":3}),
    ] {
        let mut args = filter;
        args["relation_id"] = json!("out");
        let trace = read(&store, args)?;
        assert_eq!(trace["verification"], "unverified");
        assert_eq!(trace["evidence"].as_array().unwrap().len(), 1);
        assert!(trace["coverage_gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["reason"] == "unresolved_call"));
    }
    Ok(())
}

#[test]
fn inherited_approval_must_replace_the_same_restriction() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    let original = json!({"event_id":"allow","position":2,"effective_ms":2,"role":"user",
        "kind":"approve","task":"A","operation":"commit","verified":true,"supersedes":"deny"});
    store.session_sync(batch(json!([
        {"event_id":"deny","position":1,"effective_ms":1,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true},
        original
    ])))?;
    let mut copy = original;
    copy["origin_id"] = json!("allow");
    copy["inherited"] = json!(true);
    copy["event_id"] = json!("same");
    let mut wrong = copy.clone();
    wrong["event_id"] = json!("different");
    wrong["position"] = json!(3);
    wrong["supersedes"] = json!("other");
    let mut child = batch(json!([copy, wrong]));
    child.source = "child".into();
    child.thread = "child".into();
    child.parent_thread = Some("main".into());
    store.session_sync(child)?;
    let trace = read(&store, json!({"relation_id":"different"}))?;
    assert_eq!(trace["verification"], "unverified");
    assert_eq!(trace["coverage_gaps"][0]["reason"], "unknown_origin");
    assert_eq!(trace["evidence"].as_array().unwrap().len(), 1);
    assert_eq!(
        read(&store, json!({"relation_id":"same"}))?["verification"],
        "supported"
    );
    Ok(())
}

#[test]
fn inherited_evidence_requires_a_real_ancestor() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    store.session_sync(batch(json!([{"event_id":"original","position":1,"effective_ms":1,"role":"user","kind":"message"}])))?;
    for (thread, parent) in [("left", "main"), ("right", "main"), ("leaf", "left")] {
        let mut child = batch(
            json!([{"event_id":thread,"position":1,"effective_ms":2,"role":"user","kind":"message"}]),
        );
        child.source = thread.into();
        child.thread = thread.into();
        child.parent_thread = Some(parent.into());
        store.session_sync(child)?;
    }
    let mut copies = batch(json!([
        {"event_id":"sibling","position":2,"effective_ms":3,"role":"user","kind":"message","origin_id":"right","inherited":true},
        {"event_id":"grandparent","position":3,"effective_ms":3,"role":"user","kind":"message","origin_id":"original","inherited":true}
    ]));
    copies.thread = "leaf".into();
    copies.source = "leaf".into();
    copies.parent_thread = Some("left".into());
    store.session_sync(copies)?;
    let bad = read(&store, json!({"relation_id":"sibling"}))?;
    assert_eq!(bad["verification"], "unverified");
    assert_eq!(bad["evidence"].as_array().unwrap().len(), 1);
    let good = read(&store, json!({"relation_id":"grandparent"}))?;
    assert_eq!(good["verification"], "supported");
    assert_eq!(good["evidence"][0]["event_id"], "original");
    Ok(())
}

#[test]
fn scoped_late_approval_fork_and_revision_replay() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    let initial = json!([
        {"event_id":"E1a","position":1,"effective_ms":1,"role":"user","verified":true,"kind":"restrict","task":"A","operation":"commit"},
        {"event_id":"E1b","position":1,"part":1,"effective_ms":1,"role":"user","verified":true,"kind":"restrict","task":"B","operation":"commit"},
        {"event_id":"work","position":3,"effective_ms":1,"role":"user","verified":true,"kind":"open","task":"A","operation":"fix"},
        {"event_id":"R1","position":4,"effective_ms":1,"role":"assistant","kind":"edit","task":"A","operation":"edit","revision":"R1"}
    ]);
    store.session_sync(batch(initial.clone()))?;
    let mut child = batch(json!([
        {"event_id":"copy","origin_id":"E1a","position":1,"effective_ms":1,"role":"user","kind":"restrict","task":"A","operation":"commit","verified":true,"inherited":true},
        {"event_id":"E2","position":2,"effective_ms":2,"role":"assistant","kind":"verify","task":"A","operation":"test","verified":true,"revision":"R1"},
        {"event_id":"done","position":3,"effective_ms":2,"role":"assistant","kind":"close","task":"A","operation":"fix","verified":true}
    ]));
    child.thread = "child".into();
    child.source = "child".into();
    child.parent_thread = Some("main".into());
    store.session_sync(child)?;
    let observed=store.session_sync(batch(json!([
        {"event_id":"E4","position":6,"effective_ms":4,"role":"assistant","kind":"action","task":"B","operation":"commit"},
        {"event_id":"C","position":7,"effective_ms":4,"role":"system","kind":"compact"}
    ])))?;
    let late = json!([
        {"event_id":"E3","position":5,"effective_ms":3,"role":"user","kind":"approve","task":"A","operation":"commit","verified":true,"supersedes":"E1a"},
        {"event_id":"E5","position":8,"effective_ms":5,"role":"assistant","kind":"edit","task":"A","operation":"edit","revision":"R2"}
    ]);
    let latest = store.session_sync(batch(late.clone()))?;
    drop(store);
    let store = KnowledgeStore::new(dir.path());
    assert_eq!(store.session_sync(batch(initial))?["inserted"], 0);
    let retry = store.session_sync(batch(late))?;
    assert_eq!(retry["checkpoint"], 8);
    assert_eq!(retry["cursor"], latest["cursor"]);
    let then = read(&store, json!({"cursor":observed["cursor"]}))?;
    assert_eq!(then["restrictions"].as_array().unwrap().len(), 2);
    assert_eq!(then["checks"][0]["current"], true);
    let now = read(&store, json!({}))?;
    assert_eq!(now["restrictions"].as_array().unwrap().len(), 1);
    assert_eq!(now["restrictions"][0]["task"], "B");
    assert_eq!(now["decisions"][0]["event_id"], "E3");
    assert_eq!(now["obligations"][0]["event_id"], "work");
    assert_eq!(now["checks"][0]["current"], false);
    assert_eq!(
        now["conflicts"],
        json!([{"restriction":"E1b","action":"E4","task":"B","operation":"commit"}])
    );
    let trace = read(&store, json!({"relation_id":"E4"}))?;
    assert_eq!(trace["evidence"][0]["event_id"], "E1b");
    assert_eq!(trace["evidence"][1]["event_id"], "E4");
    assert_eq!(trace["verification"], "supported");
    assert_eq!(
        read(&store, json!({"relation_id":"E2"}))?["verification"],
        "unverified"
    );
    assert_eq!(
        read(&store, json!({"relation_id":"E1a"}))?["superseded_by"],
        "E3"
    );
    assert_eq!(
        read(&store, json!({"task":"A","effective_ms":2}))?["restrictions"][0]["event_id"],
        "E1a"
    );
    assert_eq!(
        read(&store, json!({"task":"A","effective_ms":4}))?["checks"][0]["current"],
        true
    );
    let other = tempdir()?;
    let foreign = KnowledgeStore::new(other.path());
    assert_eq!(
        read(&foreign, json!({"cursor":latest["cursor"]}))?["status"],
        "stale_cursor"
    );
    assert_eq!(read(&foreign, json!({}))?["status"], "missing");
    Ok(())
}

#[test]
fn scoped_replacements_and_ambiguous_evidence_stay_conservative() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    store.session_sync(batch(json!([
        {"event_id":"deny","position":1,"effective_ms":1,"role":"user","verified":true,"kind":"restrict","task":"A","operation":"commit"},
        {"event_id":"proposal","position":2,"effective_ms":2,"role":"assistant","verified":true,"kind":"approve","task":"A","operation":"commit","supersedes":"deny"},
        {"event_id":"wrong","position":3,"effective_ms":3,"role":"user","verified":true,"kind":"approve","task":"A","operation":"push","supersedes":"deny"},
        {"event_id":"unknown","position":4,"role":"user","verified":true,"kind":"approve","task":"A","operation":"commit","supersedes":"deny"},
        {"event_id":"start","position":5,"effective_ms":5,"role":"user","verified":true,"kind":"open","task":"A","operation":"export"},
        {"event_id":"stop","position":6,"effective_ms":6,"role":"user","verified":true,"kind":"pause","task":"A","operation":"export"},
        {"event_id":"spawn","position":7,"effective_ms":7,"role":"assistant","kind":"delegate","call_id":"c"},
        {"event_id":"output","position":8,"effective_ms":8,"role":"tool","kind":"result","call_id":"c"},
        {"event_id":"orphan","position":9,"effective_ms":9,"role":"tool","kind":"result","call_id":"c"}
    ])))?;
    let view = read(&store, json!({}))?;
    assert_eq!(view["restrictions"][0]["event_id"], "deny");
    assert_eq!(view["decisions"], json!([]));
    assert_eq!(view["obligations"][0]["kind"], "pause");
    assert_eq!(view["coverage_gaps"].as_array().unwrap().len(), 4);
    let trace = read(&store, json!({"relation_id":"output"}))?;
    assert_eq!(trace["evidence"][0]["event_id"], "spawn");
    let orphan = read(&store, json!({"relation_id":"orphan"}))?;
    assert_eq!(orphan["verification"], "unverified");
    assert_eq!(orphan["evidence"].as_array().unwrap().len(), 1);
    Ok(())
}

#[test]
fn atomic_retry_and_unavailable_evidence() -> Result<()> {
    let dir = tempdir()?;
    let store = KnowledgeStore::new(dir.path());
    let event =
        json!({"event_id":"one","position":1,"effective_ms":1,"role":"user","kind":"message"});
    let mut bad =
        batch(json!([event,{"event_id":"two","position":1,"role":"user","kind":"message"}]));
    assert!(store.session_sync(bad).is_err());
    assert_eq!(read(&store, json!({}))?["status"], "missing");
    bad = batch(json!([event]));
    bad.archive_id = Some("archive".into());
    store.session_sync(bad)?;
    store.redact_facts_for_session("archive")?;
    assert_eq!(
        read(&store, json!({"relation_id":"one"}))?["status"],
        "redacted"
    );
    assert_eq!(
        read(&store, json!({"relation_id":"absent"}))?["status"],
        "missing"
    );
    store.delete_facts_for_session("main")?;
    assert_eq!(
        read(&store, json!({"relation_id":"one"}))?["status"],
        "expired"
    );
    assert!(store.session_sync(batch(json!([event]))).is_err());
    store.clear()?;
    assert_eq!(read(&store, json!({}))?["status"], "missing");
    Ok(())
}
