mod common;

use common::{docdex_bin, pick_free_port, wait_for_health, MockOllama};
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use tempfile::TempDir;

fn write_repo(repo_root: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(repo_root.join(".git"))?;
    fs::write(repo_root.join("README.md"), "# Repo\n")?;
    Ok(())
}

fn write_config(
    home_dir: &Path,
    global_state_dir: &Path,
    llm_base_url: &str,
) -> Result<(), Box<dyn Error>> {
    let config_dir = home_dir.join(".docdex");
    fs::create_dir_all(&config_dir)?;
    fs::write(
        config_dir.join("config.toml"),
        format!(
            "[core]\nglobal_state_dir = \"{}\"\n\n[llm]\nbase_url = \"{}\"\ndefault_model = \"fake-model\"\n\n[memory.profile]\nembedding_dim = 4\nembedding_model = \"fake-embed\"\n",
            common::toml_path(global_state_dir),
            llm_base_url
        ),
    )?;
    Ok(())
}

struct ServerHarness {
    child: Child,
}

impl ServerHarness {
    fn spawn(
        state_root: &Path,
        home_dir: &Path,
        repo_root: &Path,
        host: &str,
        port: u16,
        embedding_base_url: &str,
    ) -> Result<Self, Box<dyn Error>> {
        let repo_arg = repo_root.to_string_lossy().to_string();
        let child = Command::new(docdex_bin())
            .env("DOCDEX_WEB_ENABLED", "0")
            .env("DOCDEX_ENABLE_MEMORY", "1")
            .env("DOCDEX_ENABLE_MCP", "1")
            .env("DOCDEX_STATE_DIR", state_root)
            .env("HOME", home_dir)
            .args([
                "serve",
                "--repo",
                repo_arg.as_str(),
                "--host",
                host,
                "--port",
                &port.to_string(),
                "--log",
                "warn",
                "--secure-mode=false",
                "--embedding-base-url",
                embedding_base_url,
                "--embedding-model",
                "fake-embed",
                "--embedding-timeout-ms",
                "200",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        wait_for_health(host, port)?;
        Ok(Self { child })
    }
}

impl Drop for ServerHarness {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn parse_tool_result(body: &Value) -> Result<Value, Box<dyn Error>> {
    let text = body
        .get("result")
        .and_then(|value| value.get("content"))
        .and_then(|value| value.as_array())
        .and_then(|value| value.first())
        .and_then(|value| value.get("text"))
        .and_then(|value| value.as_str())
        .ok_or_else(|| format!("missing MCP tool response: {body}"))?;
    Ok(serde_json::from_str(text)?)
}

#[test]
fn memory_decision_replays_across_http_and_mcp() -> Result<(), Box<dyn Error>> {
    let repo = TempDir::new()?;
    let state = TempDir::new()?;
    let home = TempDir::new()?;
    let mock = MockOllama::spawn()?.ok_or("mock embedder unavailable")?;
    write_repo(repo.path())?;
    write_config(
        home.path(),
        &home.path().join(".docdex/state"),
        &mock.base_url,
    )?;
    let port = pick_free_port().ok_or("no free port")?;
    let host = "127.0.0.1";
    let _server = ServerHarness::spawn(
        state.path(),
        home.path(),
        repo.path(),
        host,
        port,
        &mock.base_url,
    )?;
    let client = Client::builder().timeout(Duration::from_secs(5)).build()?;
    let send = |path: &str, body: &Value| {
        client
            .post(format!("http://{host}:{port}/v1/{path}"))
            .json(body)
            .send()
    };
    let http = |body: &Value| {
        send("memory/store", body)?
            .error_for_status()?
            .json::<Value>()
    };
    let mcp = |body: &Value| -> Result<Value, Box<dyn Error>> {
        parse_tool_result(
            &send(
                "mcp",
                &json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"docdex_memory_save","arguments":body}}),
            )?
            .error_for_status()?
            .json()?,
        )
    };
    let old = http(&json!({"text":"first"}))?;
    let request = |key: &str, target: &Value| {
        json!({"text":key,"metadata":{"memory_decision":{
            "id":key,"author":"reviewer","reason":"verified","action":"supersede","targets":[target["id"]]
        }}})
    };
    let first = request("second", &old);
    let saved = http(&first)?;
    assert_eq!(mcp(&first)?, saved);
    let next = request("third", &saved);
    let latest = mcp(&next)?;
    assert_eq!(http(&next)?, latest);
    let mut invalid = next.clone();
    invalid["metadata"]["memory_decision"]["author"] = json!("");
    assert_eq!(
        send("memory/store", &invalid)?.status(),
        reqwest::StatusCode::BAD_REQUEST
    );
    let mut conflict = next.clone();
    conflict["text"] = json!("different");
    assert_eq!(
        send("memory/store", &conflict)?.status(),
        reqwest::StatusCode::CONFLICT
    );
    let page: Value = send(
        "memory/recall",
        &json!({"query":"third","current_only":true}),
    )?
    .error_for_status()?
    .json()?;
    assert_eq!(page["results"].as_array().unwrap().len(), 1);
    assert_eq!(page["results"][0]["content"], "third");
    Ok(())
}

#[test]
fn recall_keeps_history_optional_across_transports() -> Result<(), Box<dyn Error>> {
    let repo = TempDir::new()?;
    let state = TempDir::new()?;
    let home = TempDir::new()?;
    let mock = MockOllama::spawn()?.ok_or("mock embedder unavailable")?;
    write_repo(repo.path())?;
    write_config(
        home.path(),
        &home.path().join(".docdex/state"),
        &mock.base_url,
    )?;
    let port = pick_free_port().ok_or("no free port")?;
    let host = "127.0.0.1";
    let _server = ServerHarness::spawn(
        state.path(),
        home.path(),
        repo.path(),
        host,
        port,
        &mock.base_url,
    )?;
    let client = Client::builder().timeout(Duration::from_secs(5)).build()?;
    let post = |path: &str, body: Value| {
        client
            .post(format!("http://{host}:{port}/v1/{path}"))
            .json(&body)
            .send()?
            .error_for_status()?
            .json::<Value>()
    };
    let old = post("memory/store", json!({"text":"old rule"}))?;
    post(
        "memory/store",
        json!({
            "text": "current rule", "metadata": {"supersedes": [old["id"].as_str().ok_or("missing id")?]}
        }),
    )?;

    let mixed = post("memory/recall", json!({"query":"rule"}))?;
    assert_eq!(mixed["results"].as_array().unwrap().len(), 2);
    assert_eq!(mixed["results"][1]["metadata"]["superseded"], true);
    let args = json!({"query":"rule", "current_only":true});
    let strict = post("memory/recall", args.clone())?;
    assert_eq!(strict["partial"], false);
    assert_eq!(strict["results"].as_array().unwrap().len(), 1);
    assert_eq!(strict["results"][0]["content"], "current rule");
    let mcp = parse_tool_result(&post(
        "mcp",
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "docdex_memory_recall", "arguments": args}
        }),
    )?)?;
    assert_eq!(mcp["results"], strict["results"]);
    assert_eq!(mcp["partial"], false);

    // The first search on a fresh repository can trigger asynchronous indexing.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let search: Value = loop {
        let response = client
            .get(format!("http://{host}:{port}/search?q=rule"))
            .send()?
            .error_for_status()?;
        if response.status() != reqwest::StatusCode::ACCEPTED {
            break response.json()?;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "index did not become ready"
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    let context = &search["memoryContext"];
    assert_eq!(context["prune_trace"]["partial"], false, "{search}");
    assert_eq!(context["items"].as_array().unwrap().len(), 1);
    assert_eq!(context["items"][0]["content"], "current rule");

    for local in ["1", "0"] {
        let output = Command::new(docdex_bin())
            .env("HOME", home.path())
            .env("DOCDEX_STATE_DIR", state.path())
            .env("DOCDEX_ENABLE_MEMORY", "1")
            .env("DOCDEX_CLI_LOCAL", local)
            .env("DOCDEX_HTTP_BASE_URL", format!("http://{host}:{port}"))
            .args(["memory-recall", "--repo"])
            .arg(repo.path())
            .args([
                "--query",
                "rule",
                "--current-only",
                "--embedding-base-url",
                &mock.base_url,
                "--embedding-model",
                "fake-embed",
            ])
            .output()?;
        assert!(
            output.status.success(),
            "DOCDEX_CLI_LOCAL={local}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(serde_json::from_slice::<Value>(&output.stdout)?, strict);
    }
    Ok(())
}

#[tokio::test]
async fn cli_requires_strict_recall_acknowledgement_only_when_requested(
) -> Result<(), Box<dyn Error>> {
    use axum::{routing::post, Json, Router};
    let repo = TempDir::new()?;
    let home = TempDir::new()?;
    write_repo(repo.path())?;
    common::write_basic_config(home.path(), &home.path().join("state"))?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    // A legacy daemon accepts unknown request fields but always includes history.
    let app = Router::new()
        .route(
            "/v1/initialize",
            post(|| async { Json(json!({"status":"ok"})) }),
        )
        .route(
            "/v1/memory/recall",
            post(|| async {
                Json(json!({"results":[{
                    "content":"obsolete rule", "score":0.1, "metadata":{"superseded":true}
                }]}))
            }),
        );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut command = tokio::process::Command::new(docdex_bin());
    command
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("DOCDEX_CLI_LOCAL", "0")
        .env("DOCDEX_HTTP_BASE_URL", url)
        .args(["memory-recall", "--repo"])
        .arg(repo.path())
        .args(["--query", "rule"]);
    let mixed = command.output().await?;
    assert!(
        mixed.status.success(),
        "{}",
        String::from_utf8_lossy(&mixed.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&mixed.stdout)?["results"][0]["content"],
        "obsolete rule"
    );
    let strict = command.arg("--current-only").output().await?;
    server.abort();
    assert!(!strict.status.success());
    assert!(strict.stdout.is_empty());
    let error = String::from_utf8_lossy(&strict.stderr);
    assert!(error.contains("--current-only"), "{error}");
    assert!(!error.contains("obsolete rule"));
    Ok(())
}

#[test]
fn mcp_conversation_import_routes_durable_memories_into_repo_and_profile(
) -> Result<(), Box<dyn Error>> {
    let repo = TempDir::new()?;
    let state_root = TempDir::new()?;
    let home_dir = TempDir::new()?;
    let Some(mock) = MockOllama::spawn()? else {
        return Ok(());
    };
    write_repo(repo.path())?;
    let global_state_dir = home_dir.path().join(".docdex").join("state");
    write_config(home_dir.path(), &global_state_dir, &mock.base_url)?;

    let Some(port) = pick_free_port() else {
        return Ok(());
    };
    let host = "127.0.0.1";
    let _server = ServerHarness::spawn(
        state_root.path(),
        home_dir.path(),
        repo.path(),
        host,
        port,
        &mock.base_url,
    )?;
    assert!(
        state_root
            .path()
            .join("personal_preferences")
            .join("personal_preferences.db")
            .is_file(),
        "explicit state roots must keep personal-preferences state beneath the supplied root"
    );

    let client = Client::builder().timeout(Duration::from_secs(5)).build()?;
    let import_response: Value = client
        .post(format!("http://{host}:{port}/v1/mcp"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "docdex_conversation_import",
                "arguments": {
                    "agent_id": "codex",
                    "transcript_text": "\
        developer: repo fact: The wake-up endpoint lives in src/api/v1/wakeup.rs\n\
        user: Use Zod for validation across projects\n\
        user: Before writes across projects, confirm the applicable authorization"
                }
            }
        }))
        .send()?
        .json()?;
    let imported = parse_tool_result(&import_response)?;
    let durable = imported
        .get("durable_memories")
        .and_then(|value| value.as_array())
        .ok_or("missing durable_memories")?;
    assert_eq!(durable.len(), 3);

    let memory_response: Value = client
        .post(format!("http://{host}:{port}/v1/mcp"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "docdex_memory_recall",
                "arguments": {
                    "query": "wake-up endpoint",
                    "top_k": 5
                }
            }
        }))
        .send()?
        .json()?;
    let memory = parse_tool_result(&memory_response)?;
    assert!(memory
        .get("results")
        .and_then(|value| value.as_array())
        .map(|items| !items.is_empty())
        .unwrap_or(false));

    let profile_response: Value = client
        .post(format!("http://{host}:{port}/v1/mcp"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "docdex_get_profile",
                "arguments": {
                    "agent_id": "codex"
                }
            }
        }))
        .send()?
        .json()?;
    let profile = parse_tool_result(&profile_response)?;
    let preferences = profile
        .get("preferences")
        .and_then(|value| value.as_array())
        .ok_or("missing preferences")?;
    assert!(preferences.iter().any(|item| {
        item.get("content")
            .and_then(|value| value.as_str())
            .map(|value| value.contains("Use Zod for validation across projects"))
            .unwrap_or(false)
    }));

    Ok(())
}
