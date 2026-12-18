use serde_json::{json, Value};
use std::fs;
use std::process::Command;

#[test]
fn replay_is_offline_deterministic_and_strict_errors_keep_json_report() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("rollout.jsonl");
    fs::write(&input, format!("{}\n{}\n{}\n",
        json!({"type":"session_meta","payload":{"id":"root","session_id":"family"}}),
        json!({"type":"response_item","payload":{"type":"function_call","call_id":"a","name":"test"}}),
        json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"a"}})
    )).unwrap();
    // A replay must not contact this invalid endpoint or create a state directory.
    let run = |strict: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_docdexd"));
        cmd.args([
            "session",
            "replay",
            "--format",
            "json",
            "--stats-only",
            "--input",
        ])
        .arg(&input)
        .env("DOCDEX_HTTP_BASE_URL", "http://127.0.0.1:1")
        .env("HOME", dir.path())
        .env("USERPROFILE", dir.path());
        if strict {
            cmd.arg("--strict");
        }
        cmd.output().unwrap()
    };
    let first = run(true);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let mut one: Value = serde_json::from_slice(&first.stdout).unwrap();
    let second = run(true);
    assert!(second.status.success());
    let mut two: Value = serde_json::from_slice(&second.stdout).unwrap();
    for report in [&mut one, &mut two] {
        report.as_object_mut().unwrap().remove("elapsed_ms");
        report.as_object_mut().unwrap().remove("events_per_second");
    }
    assert_eq!(one, two);
    assert_eq!(one["totals"]["matched_calls"], 1);
    assert!(!dir.path().join(".docdex").exists());
    fs::write(&input, "{invalid PRIVATE_MARKER\n").unwrap();
    let invalid = run(true);
    assert!(!invalid.status.success());
    let report: Value = serde_json::from_slice(&invalid.stdout).unwrap();
    assert_eq!(report["totals"]["invalid_events"], 1);
    assert!(!String::from_utf8_lossy(&invalid.stdout).contains("PRIVATE_MARKER"));
    assert!(!String::from_utf8_lossy(&invalid.stderr).contains("PRIVATE_MARKER"));
    assert!(!dir.path().join(".docdex").exists());
}
