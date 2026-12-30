//! Opt-in, read-only projection of explicitly curated session data.
//! Client-supplied manifests are comparison inputs only, never persisted or executed.
use crate::config::MemoryConversationConfig;
use crate::conversations::ConversationStore;
use crate::index::Indexer;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Export { session_id: String },
    Import { manifest: Value },
    Summary { manifest: Value },
    Timeline { manifest: Value },
    Details { manifest: Value, ids: Vec<String> },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Handoff {
    task: String,
    #[serde(default)]
    events: Vec<Event>,
    #[serde(default)]
    evidence_refs: BTreeMap<String, String>,
    patch_digest: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Event {
    at_ms: i64,
    #[serde(flatten)]
    entry: Entry,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Entry {
    Decision {
        text: String,
    },
    Rejected {
        text: String,
    },
    Unknown {
        text: String,
    },
    Verification {
        command: String,
        build: String,
        scope: String,
        result: Outcome,
        duration_ms: u64,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Planned,
    Passed,
    Failed,
    Skipped,
}

fn digest(v: &Value) -> String {
    hex::encode(Sha256::digest(v.to_string().as_bytes()))
}
fn safe(text: &str) -> bool {
    static PRIVATE: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| {
        regex::Regex::new(r"(?i)(secret|password|passwd|credential|bearer|token|api[_ -]?key|gh[pousr]_|github_pat_|authorization|approved|approval|autorizat|aprobat|private key|://|[a-z]:\\|(?:^|\s)/)").unwrap()
    });
    !text.is_empty()
        && text.len() <= 256
        && !text.chars().any(char::is_control)
        && !PRIVATE.is_match(text)
        && !crate::personal_preferences::TRANSCRIPT_SECRET_PATTERNS
            .iter()
            .any(|re| re.is_match(text))
}

fn redact(event: &mut Event) {
    let scrub = |text: &mut String| {
        if !safe(text) {
            *text = "[redacted]".into()
        }
    };
    match &mut event.entry {
        Entry::Decision { text } | Entry::Rejected { text } | Entry::Unknown { text } => {
            scrub(text)
        }
        Entry::Verification {
            command,
            build,
            scope,
            ..
        } => {
            scrub(command);
            scrub(build);
            scrub(scope);
        }
    }
}

pub(crate) fn project(
    store: &ConversationStore,
    config: &MemoryConversationConfig,
    index: &Indexer,
    raw: Value,
    now: i64,
) -> Result<Value> {
    let request: Request = serde_json::from_value(raw)?;
    let (id, prior) = match &request {
        Request::Export { session_id } => (session_id.as_str(), None),
        Request::Import { manifest }
        | Request::Summary { manifest }
        | Request::Timeline { manifest }
        | Request::Details { manifest, .. } => (
            manifest["session_id"].as_str().context("missing session")?,
            Some(manifest),
        ),
    };
    ensure!(
        config.enabled && uuid::Uuid::parse_str(id).is_ok(),
        "invalid scope"
    );
    let session = store.capsule_source(id)?.context("missing session")?;
    let (source, imported, raw) = &session;
    ensure!(config.allows_source(source), "unavailable source");
    let expires = imported.saturating_add(7 * 86_400_000);
    ensure!(now >= *imported && now < expires, "expired session");
    let mut data: Handoff = serde_json::from_str(raw)?;
    ensure!(
        data.events.len() <= 32 && data.evidence_refs.len() <= 12,
        "oversized handoff"
    );
    let valid_digest = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    ensure!(
        data.patch_digest.as_deref().is_none_or(valid_digest),
        "invalid patch digest"
    );
    let generation = index.generation();
    let mut changed =
        generation.partial || generation.encrypted || !index.capsule_head_matches(&generation);
    for (path, expected) in &data.evidence_refs {
        ensure!(safe(path) && valid_digest(expected), "invalid reference");
        changed |= !matches!(index.read_verified_source(path,2*1024*1024)?,Some((_,actual,g)) if actual==*expected && g==generation);
    }
    if !safe(&data.task) {
        data.task = "[redacted]".into();
    }
    data.events.sort_by_key(|e| e.at_ms);
    let mut timeline = Vec::new();
    let mut details = BTreeMap::new();
    for (n, event) in data.events.iter_mut().enumerate() {
        redact(event);
        let value = serde_json::to_value(event)?;
        let key = digest(&json!([id, n, value]));
        timeline.push(json!({"id":key,"at_ms":value["at_ms"],"kind":value["kind"],"result":value["result"],
            "estimated_tokens":super::estimate_tokens(&value.to_string()).max(value.to_string().len().div_ceil(4))}));
        details.insert(key, value);
    }
    let mut manifest = json!({
        "schema":"docdex.capsule.v1","repo":generation.repository,"revision":generation.revision,
        "overlay":generation.worktree,"generation":generation.id,"dirty":generation.dirty,
        "session_id":id,"created_at_ms":*imported,"expires_at_ms":expires,
        "source":"conversation","source_id":digest(&json!(source)),"task":data.task,"evidence_refs":data.evidence_refs,
        "patch_digest":data.patch_digest,"events":timeline,"authority":"none"
    });
    let capsule_id = digest(&manifest);
    manifest["id"] = json!(capsule_id);
    ensure!(
        index.generation() == generation && store.capsule_source(id)?.as_ref() == Some(&session),
        "source changed"
    );
    if let Some(input) = prior {
        ensure!(
            input["schema"] == manifest["schema"] && input["repo"] == manifest["repo"],
            "invalid capsule"
        );
        if changed || *input != manifest {
            ensure!(matches!(request, Request::Import { .. }), "stale capsule");
            return Ok(json!({"status":"incomplete","refresh_required":true,
                "generation_changed":input["generation"]!=manifest["generation"],
                "revision_changed":input["revision"]!=manifest["revision"],
                "overlay_changed":input["overlay"]!=manifest["overlay"],"unverified":changed}));
        }
    }
    ensure!(!changed, "unverified session evidence");
    Ok(match request {
        Request::Export { .. } => json!({"manifest":manifest}),
        Request::Import { .. } | Request::Summary { .. } => {
            json!({"status":"current","id":manifest["id"],
            "session_id":id,"source":manifest["source"],"created_at_ms":*imported,"expires_at_ms":expires,
            "task":manifest["task"],"events":details.len(),"evidence_refs":manifest["evidence_refs"],
            "estimated_tokens":manifest.to_string().len().div_ceil(4)})
        }
        Request::Timeline { .. } => json!({"events":timeline}),
        Request::Details { ids, .. } => {
            ensure!(
                !ids.is_empty() && ids.len() <= details.len(),
                "invalid selection"
            );
            let mut selected = BTreeMap::new();
            for key in ids {
                let item = details.remove(&key).context("unknown event")?;
                selected.insert(key, item);
            }
            json!({"details":selected,"authority":"none"})
        }
    })
}

#[test]
fn scoped_capsule_rechecks_evidence_time_and_source() -> Result<()> {
    use crate::conversations::{ConversationImport, ConversationMessage, ConversationRole};
    use crate::index::IndexConfig;
    let repo = tempfile::tempdir()?;
    let root = repo.path().canonicalize()?;
    let state = tempfile::tempdir()?;
    let source = "fn run(){}";
    std::fs::write(root.join("test.rs"), source)?;
    let config =
        IndexConfig::with_overrides(&root, Some(state.path().to_owned()), vec![], vec![], true)?;
    let index = Indexer::with_config(root.clone(), config)?;
    index.reindex_all_blocking()?;
    let store = ConversationStore::new(state.path());
    let saved=store.import_session(ConversationImport{
        source:"manual".into(),source_session_id:None,title:None,agent_id:None,transport:None,
        started_at_ms:None,ended_at_ms:None,
        messages:vec![ConversationMessage{role:ConversationRole::User,content:"private transcript".into(),author:None,created_at_ms:None,metadata:json!({})}],
        metadata:json!({"handoff":{"task":"Review tests","evidence_refs":{"test.rs":hex::encode(Sha256::digest(source.as_bytes()))},
            "events":[{"kind":"verification","at_ms":2,"command":"cargo test","result":"passed","duration_ms":9,"scope":"unit","build":"debug"},
            {"kind":"unknown","at_ms":1,"text":"token=SECRET123"}]}})
    })?;
    let now = crate::memory::evidence_now_ms();
    let config = MemoryConversationConfig::default();
    let run = |request| project(&store, &config, &index, request, now);
    let export = json!({"operation":"export","session_id":saved.session_id});
    let manifest = run(export.clone())?["manifest"].clone();
    assert!(!manifest.to_string().contains("SECRET123"));
    let import = json!({"operation":"import","manifest":manifest});
    assert_eq!(run(import.clone())?["status"], "current");
    let ids = &manifest["events"];
    let details = json!({"operation":"details","manifest":manifest,"ids":[ids[0]["id"]]});
    let response = run(details.clone())?.to_string();
    assert!(
        response.contains("[redacted]")
            && !response.contains("SECRET123")
            && !response.contains("passed")
    );
    let mut other = import.clone();
    other["manifest"]["repo"] = json!("other");
    assert!(run(other).is_err());
    assert!(project(
        &store,
        &config,
        &index,
        import.clone(),
        now + 8 * 86_400_000
    )
    .is_err());
    let mut revoked = config.clone();
    revoked.enabled = false;
    assert!(project(&store, &revoked, &index, details.clone(), now).is_err());
    std::fs::write(root.join("test.rs"), "fn changed(){}")?;
    let stale = run(import.clone())?;
    assert_eq!(stale["status"], "incomplete");
    assert!(!stale.to_string().contains("passed"));
    assert!(run(details.clone()).is_err());
    std::fs::rename(root.join("test.rs"), root.join("renamed.rs"))?;
    assert!(run(export).is_err());
    Ok(())
}
