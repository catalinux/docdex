mod common;

use common::{pick_free_port, wait_for_health, TestServerHarness};
use docdexd::memory::MemoryStore;
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::Duration;
use tempfile::TempDir;

fn write_repo(repo_root: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(repo_root.join(".git"))?;
    fs::write(repo_root.join("README.md"), "# Repo\n")?;
    Ok(())
}

#[test]
fn temporal_memory_http_requires_time_bounds_and_reports_scope() -> Result<(), Box<dyn Error>> {
    let repo = TempDir::new()?;
    let state_root = TempDir::new()?;
    let home_dir = TempDir::new()?;
    write_repo(repo.path())?;
    let key = docdexd::repo_manager::repo_fingerprint_sha256(repo.path())?;
    let state_dir = state_root.path().join("repos").join(key).join("index");
    let store = MemoryStore::new(&state_dir);
    let old = store.store_with_validity(
        "old endpoint",
        &[1.0, 0.0, 0.0, 0.0],
        json!({}),
        10,
        Some(10),
        None,
    )?;
    store.store_with_validity(
        "new endpoint",
        &[1.0, 0.0, 0.0, 0.0],
        json!({"supersedes": [old.0.to_string()]}),
        20,
        Some(10),
        None,
    )?;
    let port = pick_free_port().ok_or("no local port for temporal memory test")?;
    let _server = TestServerHarness::spawn_with_env(
        state_root.path(),
        home_dir.path(),
        repo.path(),
        "127.0.0.1",
        port,
        false,
        &[("DOCDEX_ENABLE_MEMORY", "1")],
    )?;
    wait_for_health("127.0.0.1", port)?;
    let client = Client::builder().timeout(Duration::from_secs(5)).build()?;
    let url = format!("http://127.0.0.1:{port}/v1/memory/temporal");

    for invalid in [
        json!({"known_at_ms": 10}),
        json!({"valid_at_ms": 10}),
        json!({"valid_at_ms": 10, "known_at_ms": 10, "query": " "}),
        json!({"valid_at_ms": 10, "known_at_ms": 10, "relation": "located_in"}),
    ] {
        let response = client.post(&url).json(&invalid).send()?;
        assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
    }
    let other = client
        .post(&url)
        .json(&json!({"repo_id": "unrelated", "valid_at_ms": 10, "known_at_ms": 20}))
        .send()?;
    assert!(other.status().is_client_error());
    assert!(!other.text()?.contains("new endpoint"));

    let body: Value = client
        .post(&url)
        .json(&json!({
            "valid_at_ms": 10,
            "known_at_ms": 10,
            "query": "endpoint",
            "limit": 4
        }))
        .send()?
        .error_for_status()?
        .json()?;
    assert_eq!(body["valid_at_ms"], 10);
    assert_eq!(body["known_at_ms"], 10);
    assert_eq!(body["limit"], 4);
    assert_eq!(body["memory_available"], true);
    let memories = body["memories"].as_array().ok_or("missing memories")?;
    assert_eq!(memories.len(), 1);
    assert_eq!(memories[0]["content"], "old endpoint");
    assert!(body["facts"].is_array());

    let later: Value = client
        .post(&url)
        .json(&json!({"valid_at_ms": 10, "known_at_ms": 20}))
        .send()?
        .error_for_status()?
        .json()?;
    assert_eq!(later["memories"].as_array().map(Vec::len), Some(1));
    assert_eq!(later["memories"][0]["content"], "new endpoint");
    Ok(())
}

#[test]
fn temporal_memory_http_keeps_disabled_memory_explicit() -> Result<(), Box<dyn Error>> {
    let repo = TempDir::new()?;
    let state_root = TempDir::new()?;
    let home_dir = TempDir::new()?;
    write_repo(repo.path())?;
    let port = pick_free_port().ok_or("no local port for disabled memory test")?;
    let _server = TestServerHarness::spawn_basic(
        state_root.path(),
        home_dir.path(),
        repo.path(),
        "127.0.0.1",
        port,
        false,
    )?;
    wait_for_health("127.0.0.1", port)?;
    let response = Client::new()
        .post(format!("http://127.0.0.1:{port}/v1/memory/temporal"))
        .json(&json!({"valid_at_ms": 10, "known_at_ms": 20}))
        .send()?;
    assert_eq!(response.status(), reqwest::StatusCode::CONFLICT);
    let body: Value = response.json()?;
    assert_eq!(body["error"]["code"], "memory_disabled");
    Ok(())
}
