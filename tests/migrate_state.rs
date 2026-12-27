//! Exercise the real CLI and an isolated daemon against a frozen v0.2.103 store.
#![cfg(not(target_env = "musl"))]
mod common;

use common::{docdex_bin, pick_free_port, wait_for_health, MockOllama};
use reqwest::blocking::Client;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use tempfile::tempdir;
use url::Url;

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn offline_cli_supplies_an_isolated_daemon_home() -> Result<(), Box<dyn Error>> {
    let source = tempdir()?;
    let job = tempdir()?;
    let repo = tempdir()?;
    let sandbox = tempdir()?;
    common::write_basic_repo(repo.path())?;
    let key = docdexd::repo_manager::repo_fingerprint_sha256(repo.path())?;
    let stores = source.path().join("state/repos").join(&key);
    fs::create_dir_all(&stores)?;
    for (name, ddl) in [
        (
            "memory.db",
            include_str!("../src/state_layout/fixtures/memory-v1.sql"),
        ),
        (
            "knowledge.db",
            include_str!("../src/state_layout/fixtures/knowledge-v8.sql"),
        ),
    ] {
        let db = Connection::open(stores.join(name))?;
        db.execute_batch(
            "CREATE TABLE facts(body TEXT); INSERT INTO facts VALUES('prior șț 東京');",
        )?;
        db.execute_batch(ddl)?;
    }
    let before = fs::read(stores.join("memory.db"))?;
    let offline = || {
        let mut cmd = Command::new(docdex_bin());
        cmd.env("HOME", sandbox.path())
            .env("USERPROFILE", sandbox.path())
            .env("DOCDEX_CONFIG_PATH", sandbox.path().join("invalid.toml"))
            .arg("migrate-state")
            .arg("--job")
            .arg(job.path());
        cmd
    };
    fs::write(sandbox.path().join("invalid.toml"), "invalid = [")?;
    let output = offline().arg("--source").arg(source.path()).output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(report["phase"], "Active");
    let env = report["daemon_env"].as_object().unwrap();
    let home = Path::new(env["HOME"].as_str().unwrap());
    assert!(home.starts_with(job.path().canonicalize()?));
    let state = home.join(".docdex/state");
    assert_eq!(Path::new(env["DOCDEX_STATE_DIR"].as_str().unwrap()), state);
    let daemon_cmd = || {
        let mut cmd = Command::new(docdex_bin());
        for (k, v) in env {
            cmd.env(k, v.as_str().unwrap());
        }
        cmd.env("DOCDEX_ENABLE_MCP", "0")
            .env("DOCDEX_DAEMON_LOCK_PATH", home.join("daemon.lock"))
            .env_remove("DOCDEX_HTTP_BASE_URL");
        cmd
    };
    let index = daemon_cmd()
        .arg("index")
        .arg("--repo")
        .arg(repo.path())
        .output()?;
    assert!(
        index.status.success(),
        "{}",
        String::from_utf8_lossy(&index.stderr)
    );
    let port = pick_free_port().ok_or("no loopback port available")?;
    let mock = MockOllama::spawn_with_embedding(vec![1., 0.])?.ok_or("cannot start mock")?;
    let server = Daemon(
        daemon_cmd()
            .arg("daemon")
            .arg("--repo")
            .arg(repo.path())
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--log",
                "warn",
                "--secure-mode=false",
                "--enable-memory=true",
                "--ollama-base-url",
                &mock.base_url,
                "--embedding-model",
                "fake-embed",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()?,
    );
    wait_for_health("127.0.0.1", port)?;
    let http = Client::builder().timeout(Duration::from_secs(10)).build()?;
    let base = format!("http://127.0.0.1:{port}");
    let init: Value = http
        .post(format!("{base}/v1/initialize"))
        .json(&json!({"rootUri":Url::from_directory_path(repo.path()).unwrap().to_string()}))
        .send()?
        .error_for_status()?
        .json()?;
    let id = init["repo_id"].as_str().ok_or("missing repo ID")?;
    let recalled: Value = http
        .post(format!("{base}/v1/memory/recall"))
        .header("x-docdex-repo-id", id)
        .json(&json!({"query":"prior","top_k":1}))
        .send()?
        .error_for_status()?
        .json()?;
    assert_eq!(
        recalled["results"][0]["content"], "prior șț 東京",
        "{recalled}"
    );
    http.post(format!("{base}/v1/memory/store"))
        .header("x-docdex-repo-id", id)
        .json(&json!({"text":"post upgrade"}))
        .send()?
        .error_for_status()?;
    drop(server);
    assert!(!offline().arg("--rollback").output()?.status.success());
    assert_eq!(before, fs::read(stores.join("memory.db"))?);
    let db = Connection::open(state.join("repos").join(key).join("memory.db"))?;
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM memories WHERE content='post upgrade'",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        1
    );
    Ok(())
}

#[test]
fn cli_rolls_back_only_an_unchanged_candidate() -> Result<(), Box<dyn Error>> {
    let source = tempdir()?;
    let file = Path::new("state/repos/fixture/memory.db");
    let original = source.path().join(file);
    fs::create_dir_all(original.parent().unwrap())?;
    {
        let db = Connection::open(&original)?;
        db.execute_batch("CREATE TABLE facts(body TEXT); INSERT INTO facts VALUES('prior');")?;
        db.execute_batch(include_str!("../src/state_layout/fixtures/memory-v1.sql"))?;
    }
    let before = fs::read(&original)?;
    for changed in [false, true] {
        let job = tempdir()?;
        let run = || {
            let mut cmd = Command::new(docdex_bin());
            cmd.env("HOME", job.path())
                .env("USERPROFILE", job.path())
                .arg("migrate-state")
                .arg("--job")
                .arg(job.path());
            cmd
        };
        let output = run().arg("--source").arg(source.path()).output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let active: Value = serde_json::from_slice(&output.stdout)?;
        let database = |report: &Value| {
            Path::new(report["daemon_env"]["HOME"].as_str().unwrap())
                .join(".docdex")
                .join(file)
        };
        let candidate = database(&active);
        if changed {
            Connection::open(&candidate)?.execute("UPDATE memories SET content='new'", [])?;
        }
        let result = run().arg("--rollback").output()?;
        if changed {
            assert!(!result.status.success());
            assert!(String::from_utf8_lossy(&result.stderr).contains("generation changed"));
            assert_eq!(
                Connection::open(&candidate)?.query_row(
                    "SELECT content FROM memories",
                    [],
                    |r| r.get::<_, String>(0)
                )?,
                "new"
            );
        } else {
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let restored: Value = serde_json::from_slice(&result.stdout)?;
            assert_eq!(restored["phase"], "Restored");
            assert_ne!(candidate, database(&restored));
            assert_eq!(fs::read(database(&restored))?, before);
        }
        assert_eq!(fs::read(&original)?, before);
    }
    Ok(())
}

#[test]
fn cli_restores_two_worktree_stores_without_crossing_identity_or_permissions(
) -> Result<(), Box<dyn Error>> {
    let source = tempdir()?;
    let job = tempdir()?;
    let seed = tempdir()?;
    let parent_a = tempdir()?;
    let parent_b = tempdir()?;
    fs::write(seed.path().join("README.md"), "shared-head\n")?;
    let git = |args: &[&str]| -> Result<(), Box<dyn Error>> {
        let output = Command::new("git")
            .current_dir(seed.path())
            .args(args)
            .output()?;
        assert!(
            output.status.success(),
            "git {:?}: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    };
    git(&["init", "--initial-branch", "main"])?;
    git(&["config", "user.name", "Docdex T17"])?;
    git(&["config", "user.email", "t17@example.invalid"])?;
    git(&["add", "README.md"])?;
    git(&["commit", "-m", "shared fixture"])?;
    let path_a = parent_a.path().join("repo");
    let path_b = parent_b.path().join("repo");
    let seed_text = seed.path().to_string_lossy().to_string();
    for path in [&path_a, &path_b] {
        let output = Command::new("git")
            .current_dir(seed.path())
            .args(["worktree", "add", "--detach"])
            .arg(path)
            .arg("HEAD")
            .output()?;
        assert!(
            output.status.success(),
            "git worktree add from {}: {}",
            seed_text,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let key_a = docdexd::repo_manager::repo_fingerprint_sha256(&path_a)?;
    let key_b = docdexd::repo_manager::repo_fingerprint_sha256(&path_b)?;
    assert_ne!(key_a, key_b);
    let repos = source.path().join("state/repos");
    let registry = json!({
        "version": 1,
        "repos": {
            key_a.clone(): {
                "state_key": key_a.clone(),
                "canonical_path": docdexd::repo_manager::normalize_path(&path_a)
            },
            key_b.clone(): {
                "state_key": key_b.clone(),
                "canonical_path": docdexd::repo_manager::normalize_path(&path_b)
            }
        }
    });
    fs::create_dir_all(&repos)?;
    fs::write(
        repos.join("repo_registry.json"),
        serde_json::to_vec(&registry)?,
    )?;

    let create_store = |key: &str, label: &str| -> Result<(), Box<dyn Error>> {
        let dir = repos.join(key);
        fs::create_dir_all(&dir)?;
        fs::write(
            dir.join("repo_meta.json"),
            serde_json::to_vec(&json!({
                "version": 1,
                "fingerprint_sha256": key,
                "canonical_path": if label == "worktree-a" {
                    docdexd::repo_manager::normalize_path(&path_a)
                } else {
                    docdexd::repo_manager::normalize_path(&path_b)
                }
            }))?,
        )?;
        let db = Connection::open(dir.join("memory.db"))?;
        db.execute_batch("CREATE TABLE facts(body TEXT);")?;
        db.execute(
            "INSERT INTO facts(body) VALUES (?)",
            [format!("{label} original")],
        )?;
        db.execute_batch(include_str!("../src/state_layout/fixtures/memory-v1.sql"))?;
        Ok(())
    };
    create_store(&key_a, "worktree-a")?;
    create_store(&key_b, "worktree-b")?;
    let source_a = repos.join(&key_a).join("memory.db");
    let source_b = repos.join(&key_b).join("memory.db");
    let source_meta_a = repos.join(&key_a).join("repo_meta.json");
    let source_meta_b = repos.join(&key_b).join("repo_meta.json");
    let source_bytes = [fs::read(&source_a)?, fs::read(&source_b)?];
    let source_readonly = [
        fs::metadata(&source_meta_a)?.permissions().readonly(),
        fs::metadata(&source_meta_b)?.permissions().readonly(),
    ];

    let mut command = Command::new(docdex_bin());
    command
        .env("HOME", job.path())
        .env("USERPROFILE", job.path())
        .arg("migrate-state")
        .arg("--source")
        .arg(source.path())
        .arg("--job")
        .arg(job.path());
    let output = command.output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let active: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(active["phase"], "Active");
    let active_home = Path::new(active["daemon_env"]["HOME"].as_str().unwrap());
    let active_repos = active_home.join(".docdex/state/repos");
    let assert_layout = |root: &Path| -> Result<(), Box<dyn Error>> {
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(root.join("repo_registry.json"))?)?,
            registry
        );
        for key in [&key_a, &key_b] {
            let relative = Path::new(key).join("repo_meta.json");
            let original = repos.join(&relative);
            let copy = root.join(&relative);
            assert_eq!(fs::read(&copy)?, fs::read(&original)?);
            assert_eq!(
                fs::metadata(copy)?.permissions(),
                fs::metadata(original)?.permissions()
            );
        }
        Ok(())
    };
    assert_layout(&active_repos)?;
    for (key, label, source_meta, readonly) in [
        (&key_a, "worktree-a", &source_meta_a, source_readonly[0]),
        (&key_b, "worktree-b", &source_meta_b, source_readonly[1]),
    ] {
        let dir = active_repos.join(key);
        let db = Connection::open_with_flags(
            dir.join("memory.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        assert_eq!(
            db.query_row("SELECT content FROM memories", [], |row| row
                .get::<_, String>(0))?,
            format!("{label} original")
        );
        assert!(
            !dir.join("memory.db-wal").exists(),
            "read-only check must not create WAL"
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(dir.join("repo_meta.json"))?)?
                ["fingerprint_sha256"],
            key.as_str()
        );
        assert_eq!(
            fs::metadata(dir.join("repo_meta.json"))?
                .permissions()
                .readonly(),
            readonly
        );
        assert_eq!(
            fs::metadata(source_meta)?.permissions().readonly(),
            readonly
        );
    }

    let mut rollback = Command::new(docdex_bin());
    rollback
        .env("HOME", job.path())
        .env("USERPROFILE", job.path())
        .arg("migrate-state")
        .arg("--job")
        .arg(job.path())
        .arg("--rollback");
    let output = rollback.output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let restored: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(restored["phase"], "Restored");
    let restored_home = Path::new(restored["daemon_env"]["HOME"].as_str().unwrap());
    let restored_repos = restored_home.join(".docdex/state/repos");
    assert_layout(&restored_repos)?;
    assert_eq!(
        fs::read(restored_repos.join(&key_a).join("memory.db"))?,
        source_bytes[0]
    );
    assert_eq!(
        fs::read(restored_repos.join(&key_b).join("memory.db"))?,
        source_bytes[1]
    );
    assert_eq!(fs::read(source_a)?, source_bytes[0]);
    assert_eq!(fs::read(source_b)?, source_bytes[1]);
    Ok(())
}
