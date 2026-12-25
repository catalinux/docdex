use super::*;
use crate::impact::{ImpactContextAssembly, ImpactContextPruneTrace};
use crate::index::{DocumentKind, Hit};
use crate::memory::{MemoryContextItem, MemoryContextPruneTrace};
use crate::orchestrator::MemoryContextAssembly;
use crate::orchestrator::ProfileContextAssembly;
use crate::personal_preferences::{
    PersonalPreferenceCloneApprovalGate, PersonalPreferenceCloneContextPack,
    PersonalPreferenceCloneDirective, PersonalPreferenceCloneDirectiveRoutine,
    PersonalPreferenceCloneDirectiveStep,
};
use crate::profiles::{PreferenceCategory, ProfileContextItem, ProfileContextPruneTrace};
use serde_json::json;

#[tokio::test]
async fn impossible_bpe_budgets_are_explicit() -> Result<(), Box<dyn std::error::Error>> {
    for counter in ["cl100k_base", "o200k_base"] {
        for limit in [0, 1] {
            let (status, body) = budgeted_chat(json!({
                "compress_results":true,"max_web_results":0,"counter":counter,
                "strict":true,"token_budget":limit
            }))
            .await?;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(body["error"]["code"], "budget_too_small");
        }
    }
    Ok(())
}

#[tokio::test]
async fn long_stream_requires_measuring_its_frames() -> Result<(), Box<dyn std::error::Error>> {
    use http_body_util::BodyExt;
    for limit in [800, 2000, 8000] {
        let hits = [window("z.rs", 1, &"let x = \"🌱\";\n".repeat(1000))];
        let content = crate::orchestrator::pack_context(
            &hits,
            limit,
            crate::orchestrator::Counter::Utf8Bytes,
        )
        .unwrap();
        let mut response = ChatCompletionResponse {
            id: "fixed".into(),
            object: "chat.completion",
            created: 0,
            model: "test".into(),
            choices: vec![ChatChoice {
                index: 0,
                message: ChatMessageResponse {
                    role: "assistant",
                    content,
                },
                finish_reason: "stop",
            }],
            usage: Usage {
                prompt_tokens: 0,
                completion_tokens: 0,
                total_tokens: 0,
            },
            reasoning_trace: None,
        };
        assert!(
            fit_chat_response(
                &mut response,
                limit,
                crate::orchestrator::Counter::Utf8Bytes,
                true,
            ),
            "fixture must fit at {limit}"
        );
        let delivered = deliver_chat_response(None, &response, true, async {}).await;
        let bytes = delivered.into_body().collect().await?.to_bytes();
        assert!(bytes.len() <= limit, "SSE {}/{limit}", bytes.len());
    }
    Ok(())
}

#[tokio::test]
async fn sse_frame_metadata_is_inside_the_budget() -> Result<(), Box<dyn std::error::Error>> {
    let (status, bytes) = budgeted_chat_bytes(json!({
        "compress_results":true,"max_web_results":0,"stream":true,
        "fixture_many":true,"limit":8,"token_budget":800,"counter":"utf8_bytes","strict":true
    }))
    .await?;
    if status == StatusCode::OK {
        assert!(bytes.len() <= 800, "SSE bytes {}/800", bytes.len());
    } else {
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes)?["error"]["code"],
            "budget_too_small"
        );
    }
    Ok(())
}

#[tokio::test]
async fn streaming_counts_all_serialized_frames() -> Result<(), Box<dyn std::error::Error>> {
    for (name, bpe) in [
        ("cl100k_base", tiktoken_rs::cl100k_base()?),
        ("o200k_base", tiktoken_rs::o200k_base()?),
    ] {
        for limit in [256, 2000, 8000] {
            let (status, bytes) = budgeted_chat_bytes(json!({
                "compress_results":true,"max_web_results":0,"stream":true,"fixture_many":true,"limit":8,
                "token_budget":limit,"counter":name,"strict":true
            })).await?;
            if status == StatusCode::BAD_REQUEST {
                let error: Value = serde_json::from_slice(&bytes)?;
                assert_eq!(error["error"]["code"], "budget_too_small");
                assert_eq!(limit, 256);
                continue;
            }
            assert_eq!(status, StatusCode::OK);
            let raw = std::str::from_utf8(&bytes)?;
            let used = bpe.encode_ordinary(raw).len();
            eprintln!("{name} SSE {used}/{limit}");
            assert!(used <= limit);
            let mut content = String::new();
            for frame in raw.split("\n\n") {
                let Some(data) = frame.strip_prefix("data: ") else {
                    continue;
                };
                if data == "[DONE]" {
                    continue;
                }
                let chunk: Value = serde_json::from_str(data)?;
                if let Some(text) = chunk["choices"][0]["delta"]["content"].as_str() {
                    content.push_str(text);
                }
            }
            let packet: Value = serde_json::from_str(&content)?;
            assert!(!packet["evidence"].as_array().unwrap().is_empty());
        }
    }
    Ok(())
}

#[tokio::test]
async fn final_envelope_is_included_in_budget() -> Result<(), Box<dyn std::error::Error>> {
    let (status, body) = budgeted_chat(json!({
        "compress_results":true,"max_web_results":0,"token_budget":256,
        "counter":"utf8_bytes","strict":true
    }))
    .await?;
    if status == StatusCode::OK {
        assert!(serde_json::to_vec(&body)?.len() <= 256, "{body}");
    } else {
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "budget_too_small");
    }
    Ok(())
}

#[tokio::test]
async fn real_tokenizers_bound_the_complete_response() -> Result<(), Box<dyn std::error::Error>> {
    for (name, bpe) in [
        ("cl100k_base", tiktoken_rs::cl100k_base()?),
        ("o200k_base", tiktoken_rs::o200k_base()?),
    ] {
        assert_eq!(bpe.encode_ordinary("hello world").len(), 2);
        for limit in [256, 2000, 8000] {
            let (status, bytes) = budgeted_chat_bytes(json!({
                "compress_results":true,"max_web_results":0,
                "token_budget":limit,"counter":name,"strict":true
            }))
            .await?;
            let body: Value = serde_json::from_slice(&bytes)?;
            assert_eq!(status, StatusCode::OK, "{body}");
            let raw = std::str::from_utf8(&bytes)?;
            let used = bpe.encode_ordinary(&raw).len();
            eprintln!("{name} final JSON {used}/{limit}");
            assert!(used <= limit);
            let packet: Value =
                serde_json::from_str(body["choices"][0]["message"]["content"].as_str().unwrap())?;
            assert!(!packet["evidence"].as_array().unwrap().is_empty());
        }
    }
    Ok(())
}

fn window(path: &str, first: usize, code: &str) -> Hit {
    serde_json::from_value(json!({
        "doc_id":path, "path":path, "rel_path":path, "kind":"code",
        "score":1.0, "summary":"", "snippet":code, "token_estimate":0,
        "line_start":first, "line_end":first + code.lines().count() - 1
    }))
    .unwrap()
}

#[test]
fn overlapping_windows_are_stable_before_budgeting() {
    use crate::orchestrator::{pack_context, Counter};
    let mut hits = [
        window("b.rs", 1, "b\r\n"),
        window("a.rs", 3, "c\r\nd\r\n"),
        window("a.rs", 1, "a\r\nb\r\n"),
        window("a.rs", 2, "b\r\nc\r\n"),
        window("a.rs", 2, "b\r\n"),
    ];
    let raw = pack_context(&hits, 2000, Counter::Utf8Bytes).unwrap();
    hits.reverse();
    let reversed = pack_context(&hits, 2000, Counter::Utf8Bytes).unwrap();
    let packet: Value = serde_json::from_str(&raw).unwrap();
    let evidence = packet["evidence"].as_array().unwrap();
    assert_eq!(evidence.len(), 2);
    assert_eq!(raw, reversed);
    assert_eq!(evidence[0]["text"], "a\r\nb\r\nc\r\nd\r\n");
    assert_eq!(evidence[0]["lines"], json!([1, 4]));
    assert_eq!(evidence[1]["path"], "b.rs");
}

#[test]
fn oversized_windows_keep_complete_lines_and_accurate_ranges() {
    use crate::orchestrator::{pack_context, Counter};
    let line = "let ț = \"🌱\\\\\";\r\n";
    let hits = [window("z.rs", 7, &line.repeat(600))];
    for counter in [Counter::Utf8Bytes, Counter::UnicodeScalars] {
        for limit in [256, 2000, 8000] {
            let raw = pack_context(&hits, limit, counter).unwrap();
            let count = match counter {
                Counter::Utf8Bytes => raw.len(),
                Counter::UnicodeScalars => raw.chars().count(),
                _ => unreachable!(),
            };
            let packet: Value = serde_json::from_str(&raw).unwrap();
            let item = &packet["evidence"][0];
            let text = item["text"].as_str().unwrap();
            let n = text.lines().count();
            eprintln!("{counter:?} {count}/{limit}, {n} lines");
            assert!(count <= limit && count > limit / 2);
            assert_eq!(packet["budget"]["used"], count);
            assert_eq!(text, line.repeat(n));
            assert_eq!(item["lines"], json!([7, 6 + n]));
            assert_eq!(item["truncated"], true);
        }
    }
}

#[tokio::test]
async fn strict_budget_requires_a_supported_counter() -> Result<(), Box<dyn std::error::Error>> {
    for counter in [None, Some("unknown_model")] {
        let mut options = json!({
            "compress_results":true, "max_web_results":0, "token_budget":256, "strict":true
        });
        if let Some(name) = counter {
            options["counter"] = json!(name);
        }
        let (status, body) = budgeted_chat(options).await?;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "unsupported_counter");
    }
    Ok(())
}

#[tokio::test]
async fn generation_cannot_silently_ignore_packet_budget() -> Result<(), Box<dyn std::error::Error>>
{
    let (status, body) = budgeted_chat(json!({
        "compress_results":false, "max_web_results":0, "token_budget":256
    }))
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_token_budget");
    Ok(())
}

#[tokio::test]
async fn impossible_packet_returns_an_explicit_error() -> Result<(), Box<dyn std::error::Error>> {
    let (status, body) = budgeted_chat(json!({
        "compress_results":true, "max_web_results":0, "token_budget":1
    }))
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "budget_too_small");
    Ok(())
}

async fn budgeted_chat(options: Value) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    let (status, bytes) = budgeted_chat_bytes(options).await?;
    Ok((status, serde_json::from_slice(&bytes)?))
}

async fn budgeted_chat_bytes(
    options: Value,
) -> Result<(StatusCode, Vec<u8>), Box<dyn std::error::Error>> {
    use http_body_util::BodyExt;
    let fixture = encrypted_chat()?;
    let id = &fixture.ids[0];
    let headers = &fixture.headers[0];
    let repo = resolve_repo_context(&fixture.state, headers, Some(id), None, false)
        .map_err(|err| err.message)?;
    std::fs::write(
        repo.indexer.repo_root().join("README.md"),
        "orchard Șir \"🌳\" \\\r\n".repeat(600),
    )?;
    if options["fixture_many"].as_bool().unwrap_or(false) {
        for i in 0..7 {
            std::fs::write(
                repo.indexer.repo_root().join(format!("other{i}.md")),
                "orchard Șir \"🌳\" \\\r\n".repeat(600),
            )?;
        }
    }
    repo.indexer.reindex_all().await?;
    let response = chat_completions_handler(
        State(fixture.state.clone()),
        headers.clone(),
        Query(RepoIdQuery {
            repo_id: Some(id.clone()),
        }),
        Json(serde_json::from_value(json!({
            "stream":options["stream"].as_bool().unwrap_or(false),
            "messages": [{"role":"user","content":"orchard"}],
            "docdex": options
        }))?),
    )
    .await;
    Ok((
        response.status(),
        response.into_body().collect().await?.to_bytes().to_vec(),
    ))
}

#[tokio::test]
async fn compressed_packet_counts_final_json() -> Result<(), Box<dyn std::error::Error>> {
    for counter in ["utf8_bytes", "unicode_scalars"] {
        for limit in [256, 2000, 8000] {
            let (status, body) = budgeted_chat(json!({
                "compress_results":true, "max_web_results":0,
                "token_budget":limit, "counter":counter, "strict":true
            }))
            .await?;
            if status == StatusCode::BAD_REQUEST && limit == 256 {
                assert_eq!(body["error"]["code"], "budget_too_small");
                continue;
            }
            assert_eq!(status, StatusCode::OK, "{body}");
            let raw = body["choices"][0]["message"]["content"].as_str().unwrap();
            let used = if counter == "utf8_bytes" {
                raw.len()
            } else {
                raw.chars().count()
            };
            eprintln!("{counter} {used}/{limit}");
            assert!(used <= limit, "{counter}: {used} > {limit}");
            let packet: Value = serde_json::from_str(raw)?;
            assert_eq!(packet["budget"]["used"], used);
            assert_eq!(packet["budget"]["limit"], limit);
            assert_eq!(packet["budget"]["counter"], counter);
            assert_eq!(packet["evidence"][0]["path"], "README.md");
            let code = packet["evidence"][0]["text"].as_str().unwrap();
            assert!(
                code.contains("🌳") && code.contains("Șir") && code.contains('"'),
                "{code}"
            );
        }
    }
    Ok(())
}

// Each fixture owns unique environment keys, so parallel tests never share credentials.
struct ChatTestKeys([String; 3]);

impl Drop for ChatTestKeys {
    fn drop(&mut self) {
        for key in &self.0 {
            std::env::remove_var(key);
        }
    }
}

struct EncryptedChat {
    state: AppState,
    ids: [String; 2],
    headers: [HeaderMap; 2],
    _temp: tempfile::TempDir,
    _keys: ChatTestKeys,
}

fn encrypted_chat() -> Result<EncryptedChat, Box<dyn std::error::Error>> {
    encrypted_chat_with_operations(&["chat_context"])
}

fn encrypted_chat_with_operations(
    operations: &[&str],
) -> Result<EncryptedChat, Box<dyn std::error::Error>> {
    use crate::auth::{AuthConfig, AuthRuntime, RepoAccessBinding};
    use crate::repo_encryption::{RepoEncryptionConfig, RepoEncryptionMode};

    let keys = ChatTestKeys(std::array::from_fn(|_| {
        format!("DOCDEX_TEST_{}", Uuid::new_v4().simple())
    }));
    std::env::set_var(&keys.0[0], "0123456789abcdef0123456789abcdef");
    let encryption = RepoEncryptionConfig {
        encryption_mode: RepoEncryptionMode::ApplicationManagedEncryption,
        key_env: Some(keys.0[0].clone()),
        ..Default::default()
    };
    let (mut state, repos, temp) =
        super::super::telemetry::tests::build_test_state_with_encryption(2, encryption)?;
    let ids = [repos[0].0.clone(), repos[1].0.clone()];
    let mut config = AuthConfig::default();
    config.static_token.enabled = true;
    config.static_token.encrypted_repo_data_access = true;
    config.static_token.token_env = keys.0[1].clone();
    config.service_token.enabled = true;
    config.service_token.encrypted_repo_data_access = true;
    config.service_token.token_env = keys.0[2].clone();
    let mut headers = [HeaderMap::new(), HeaderMap::new()];
    state.auth = AuthRuntime::new_for_tests(config, temp.path());
    for (i, (issuer, principal)) in [
        ("docdex_static_token", "static_token"),
        ("docdex_service_token", "service"),
    ]
    .into_iter()
    .enumerate()
    {
        let token = Uuid::new_v4().to_string();
        std::env::set_var(&keys.0[i + 1], &token);
        headers[i].insert(
            "authorization",
            HeaderValue::from_str(&format!("Bearer {token}"))?,
        );
        state
            .auth
            .access_store()
            .upsert_binding(RepoAccessBinding {
                id: format!("binding-{i}"),
                repo_id: ids[i].clone(),
                issuer: issuer.into(),
                principal_type: "principal".into(),
                principal_id: principal.into(),
                credential_id: None,
                required_scopes: vec![],
                allowed_operations: operations.iter().map(|op| op.to_string()).collect(),
                status: "active".into(),
                expires_at_ms: None,
                metadata_json: json!({}),
            })?;
    }
    Ok(EncryptedChat {
        state,
        ids,
        headers,
        _temp: temp,
        _keys: keys,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn encrypted_chat_isolates_identical_paths_and_principals(
) -> Result<(), Box<dyn std::error::Error>> {
    use http_body_util::BodyExt;
    let fixture = encrypted_chat()?;
    let markers = ["orchardalpha", "orchardbeta"];
    for (i, id) in fixture.ids.iter().enumerate() {
        let repo = resolve_repo_context(&fixture.state, &fixture.headers[i], Some(id), None, false)
            .map_err(|err| err.message)?;
        std::fs::write(
            repo.indexer.repo_root().join("README.md"),
            format!("# orchard {}\n\norchard {}\n", markers[i], markers[i]),
        )?;
        repo.indexer.reindex_all().await?;
    }
    for (i, headers) in fixture.headers.iter().enumerate() {
        for (j, id) in fixture.ids.iter().enumerate() {
            for stream in [false, true] {
                let response = chat_completions_handler(
                    State(fixture.state.clone()),
                    headers.clone(),
                    Query(RepoIdQuery {
                        repo_id: Some(id.clone()),
                    }),
                    Json(serde_json::from_value(json!({
                        "messages": [{"role":"user","content":"orchard"}],
                        "stream": stream,
                        "docdex": {"compress_results": true, "max_web_results": 0}
                    }))?),
                )
                .await;
                let status = response.status();
                let body =
                    String::from_utf8(response.into_body().collect().await?.to_bytes().to_vec())?;
                if i == j {
                    assert_eq!(status, StatusCode::OK, "{body}");
                    assert!(body.contains("README.md"), "{body}");
                    assert!(body.contains(markers[i]), "{body}");
                    assert!(!body.contains(markers[1 - i]));
                } else {
                    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
                    assert!(!body.contains("README.md") && !body.contains("orchard"));
                }
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn encrypted_dag_exports_isolate_identical_session_ids(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::v1::dag::{dag_export_handler, DagExportQuery};
    use http_body_util::BodyExt;

    let fixture = encrypted_chat_with_operations(&["open"])?;
    let markers = ["orchardalpha", "orchardbeta"];
    for (i, id) in fixture.ids.iter().enumerate() {
        let repo = resolve_repo_context(&fixture.state, &fixture.headers[i], Some(id), None, false)
            .map_err(|err| err.message)?;
        let paths = crate::state_layout::resolve_state_paths_for_inspect(
            repo.indexer.repo_root(),
            Some(repo.indexer.state_dir().to_path_buf()),
        )?;
        crate::dag::logging::log_node(
            paths.repo_root(),
            "same-session",
            "Observation",
            &json!({"path":"README.md", "marker": markers[i]}),
        )?;
    }
    for (i, headers) in fixture.headers.iter().enumerate() {
        for (j, id) in fixture.ids.iter().enumerate() {
            let response = dag_export_handler(
                State(fixture.state.clone()),
                headers.clone(),
                Query(DagExportQuery {
                    repo_id: Some(id.clone()),
                    session_id: Some("same-session".into()),
                    format: None,
                    max_nodes: None,
                }),
            )
            .await;
            let status = response.status();
            let body =
                String::from_utf8(response.into_body().collect().await?.to_bytes().to_vec())?;
            if i == j {
                assert_eq!(status, StatusCode::OK, "{body}");
                assert!(body.contains(markers[i]), "{body}");
                assert!(!body.contains(markers[1 - i]));
            } else {
                assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
                assert!(
                    !body.contains("README.md")
                        && !body.contains("orchard")
                        && !body.contains("same-session")
                );
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn encrypted_conversation_exports_check_principal_and_both_stores(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::v1::conversations::conversation_export_handler;
    use http_body_util::BodyExt;

    let mut fixture = encrypted_chat_with_operations(&["admin"])?;
    let state_dir = fixture.state.indexer.state_dir();
    let store = crate::conversations::ConversationStore::new(state_dir);
    let imported = store.import_session(serde_json::from_value(json!({
        "source": "test", "messages": [{"role":"user", "content":"private orchard README.md"}]
    }))?)?;
    fixture.state.conversations = Some(crate::search::ConversationState {
        store,
        knowledge: crate::knowledge::KnowledgeStore::new(state_dir),
        config: Default::default(),
        max_wakeup_tokens: 256,
        max_episodic_summaries: 2,
        max_knowledge_facts: 2,
        max_transcript_snippets: 2,
    });
    let other = resolve_repo_context(
        &fixture.state,
        &fixture.headers[1],
        Some(&fixture.ids[1]),
        None,
        false,
    )
    .map_err(|err| err.message)?;
    for (principal, mixed) in [(0, false), (1, false), (0, true)] {
        let mut state = fixture.state.clone();
        if mixed {
            state.conversations.as_mut().unwrap().knowledge =
                crate::knowledge::KnowledgeStore::new(other.indexer.state_dir());
        }
        let response = conversation_export_handler(
            State(state),
            axum::extract::Extension(crate::search::RequestId("test".into())),
            fixture.headers[principal].clone(),
            Query(crate::search::RepoIdQuery {
                repo_id: Some(fixture.ids[0].clone()),
                conversation_namespace: None,
            }),
            axum::extract::Path(imported.session_id.clone()),
        )
        .await
        .into_response();
        let status = response.status();
        let body = String::from_utf8(response.into_body().collect().await?.to_bytes().to_vec())?;
        if principal == 0 && !mixed {
            assert_eq!(status, StatusCode::OK, "{body}");
            assert!(body.contains("private orchard README.md"), "{body}");
        } else {
            assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
            assert!(
                !body.contains("README.md")
                    && !body.contains("orchard")
                    && !body.contains(&imported.session_id)
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn revocation_blocks_capture_and_delivery_for_json_and_stream(
) -> Result<(), Box<dyn std::error::Error>> {
    use http_body_util::BodyExt;
    let response = ChatCompletionResponse {
        id: "answer".into(),
        object: "chat.completion",
        created: 0,
        model: "test".into(),
        choices: vec![ChatChoice {
            index: 0,
            message: ChatMessageResponse {
                role: "assistant",
                content: "private-answer".into(),
            },
            finish_reason: "stop",
        }],
        usage: Usage {
            prompt_tokens: 1,
            completion_tokens: 1,
            total_tokens: 2,
        },
        reasoning_trace: None,
    };
    for stream in [false, true] {
        for before_capture in [true, false] {
            let fixture = encrypted_chat()?;
            let auth = &fixture.state.auth;
            let id = &fixture.ids[0];
            let scope =
                RepoScope::authorize(auth, &fixture.headers[0], id, RepoOperation::ChatContext)
                    .await?;
            let revoke = || auth.access_store().delete_bindings_for_repo(id).unwrap();
            if before_capture {
                revoke();
            }
            let mut captured = false;
            let denied = deliver_chat_response(Some(&scope), &response, stream, async {
                captured = true;
                tokio::task::yield_now().await;
                revoke();
            })
            .await;
            assert_eq!(captured, !before_capture);
            assert_eq!(denied.status(), StatusCode::FORBIDDEN);
            let body = String::from_utf8(denied.into_body().collect().await?.to_bytes().to_vec())?;
            assert!(!body.contains("private-answer") && !body.contains(id));
        }
    }
    Ok(())
}

#[test]
fn diff_context_ordering_and_budgeting() {
    let hits = vec![Hit {
        content_verification: Default::default(),
        doc_id: "doc-1".to_string(),
        rel_path: "docs/readme.md".to_string(),
        path: "docs/readme.md".to_string(),
        kind: DocumentKind::Doc,
        doc_type: None,
        score: 1.0,
        summary: "Repo summary text".to_string(),
        snippet: String::new(),
        token_estimate: 12,
        snippet_origin: None,
        snippet_truncated: None,
        line_start: None,
        line_end: None,
        score_breakdown: None,
        provenance: None,
        retrieval_explanation: None,
    }];

    let memory_context = MemoryContextAssembly {
        items: vec![MemoryContextItem {
            id: "mem-1".to_string(),
            created_at_ms: 0,
            score: 0.9,
            token_estimate: 3,
            truncated: false,
            content: "remember alpha".to_string(),
            metadata: json!({ "source": "test" }),
        }],
        prune_trace: MemoryContextPruneTrace {
            partial: false,
            budget_tokens: 10,
            max_items: 5,
            candidates: 1,
            kept: 1,
            dropped: Vec::new(),
        },
    };

    let impact_context = ImpactContextAssembly {
        sources: vec!["src/a.rs".to_string(), "src/b.rs".to_string()],
        expanded_files: vec!["src/c.rs".to_string()],
        edges: Vec::new(),
        prune_trace: ImpactContextPruneTrace {
            requested_sources: 2,
            normalized_sources: 2,
            dropped_sources: 0,
            expanded_files: 1,
            max_edges: 10,
            max_depth: 1,
            edges: 1,
            truncated: false,
        },
    };

    let budgets = ChatContextBudgets {
        system_tokens: 0,
        wakeup_tokens: 0,
        profile_tokens: 0,
        map_tokens: 0,
        memory_tokens: 10,
        diff_tokens: 5,
        repo_tokens: 20,
        history_tokens: 0,
    };

    let (context, trace) = build_context_summary(
        "hello",
        None,
        None,
        WakeupContextTrace {
            available: 0,
            selected: 0,
            truncated: 0,
            budget_tokens: 0,
        },
        None,
        None,
        &hits,
        None,
        None,
        None,
        None,
        false,
        Some(&memory_context),
        Some(&impact_context),
        &budgets,
    );

    let memory_pos = context.find("Memory context:").expect("memory context");
    let diff_pos = context.find("Diff context:").expect("diff context");
    let repo_pos = context.find("Top local matches").expect("repo context");
    assert!(memory_pos < diff_pos);
    assert!(diff_pos < repo_pos);
    assert!(trace.diff.budget_exhausted);
    assert_eq!(trace.diff.selected, 1);
}

#[test]
fn profile_context_ordering_and_budgeting() {
    let hits = vec![Hit {
        content_verification: Default::default(),
        doc_id: "doc-1".to_string(),
        rel_path: "docs/readme.md".to_string(),
        path: "docs/readme.md".to_string(),
        kind: DocumentKind::Doc,
        doc_type: None,
        score: 1.0,
        summary: "Repo summary text".to_string(),
        snippet: String::new(),
        token_estimate: 12,
        snippet_origin: None,
        snippet_truncated: None,
        line_start: None,
        line_end: None,
        score_breakdown: None,
        provenance: None,
        retrieval_explanation: None,
    }];

    let profile_context = ProfileContextAssembly {
        items: vec![
            ProfileContextItem {
                id: "pref-1".to_string(),
                agent_id: "agent-1".to_string(),
                category: PreferenceCategory::Style,
                last_updated: 0,
                score: 0.9,
                token_estimate: 3,
                truncated: false,
                content: "Keep responses concise".to_string(),
            },
            ProfileContextItem {
                id: "pref-2".to_string(),
                agent_id: "agent-1".to_string(),
                category: PreferenceCategory::Tooling,
                last_updated: 0,
                score: 0.8,
                token_estimate: 3,
                truncated: false,
                content: "Prefer ripgrep for search".to_string(),
            },
        ],
        prune_trace: ProfileContextPruneTrace {
            budget_tokens: 6,
            max_items: 5,
            candidates: 2,
            kept: 2,
            dropped: Vec::new(),
        },
    };

    let memory_context = MemoryContextAssembly {
        items: vec![MemoryContextItem {
            id: "mem-1".to_string(),
            created_at_ms: 0,
            score: 0.9,
            token_estimate: 3,
            truncated: false,
            content: "remember alpha".to_string(),
            metadata: json!({ "source": "test" }),
        }],
        prune_trace: MemoryContextPruneTrace {
            partial: false,
            budget_tokens: 10,
            max_items: 5,
            candidates: 1,
            kept: 1,
            dropped: Vec::new(),
        },
    };

    let budgets = ChatContextBudgets {
        system_tokens: 0,
        wakeup_tokens: 0,
        profile_tokens: 3,
        map_tokens: 0,
        memory_tokens: 10,
        diff_tokens: 0,
        repo_tokens: 20,
        history_tokens: 0,
    };

    let (context, trace) = build_context_summary(
        "hello",
        None,
        None,
        WakeupContextTrace {
            available: 0,
            selected: 0,
            truncated: 0,
            budget_tokens: 0,
        },
        None,
        None,
        &hits,
        None,
        None,
        Some(&profile_context),
        None,
        false,
        Some(&memory_context),
        None,
        &budgets,
    );

    let profile_pos = context.find("Style preferences:").expect("profile context");
    let memory_pos = context.find("Memory context:").expect("memory context");
    let repo_pos = context.find("Top local matches").expect("repo context");
    assert!(profile_pos < memory_pos);
    assert!(memory_pos < repo_pos);
    assert_eq!(trace.profile.available, 1);
    assert_eq!(trace.profile.selected, 1);
}

#[test]
fn personal_preferences_context_precedes_profile_and_memory() {
    let hits = vec![Hit {
        content_verification: Default::default(),
        doc_id: "doc-1".to_string(),
        rel_path: "docs/readme.md".to_string(),
        path: "docs/readme.md".to_string(),
        kind: DocumentKind::Doc,
        doc_type: None,
        score: 1.0,
        summary: "Repo summary text".to_string(),
        snippet: String::new(),
        token_estimate: 12,
        snippet_origin: None,
        snippet_truncated: None,
        line_start: None,
        line_end: None,
        score_breakdown: None,
        provenance: None,
        retrieval_explanation: None,
    }];

    let personal_preferences_context =
        crate::personal_preferences::PersonalPreferencesContextAssembly {
            items: vec![
                crate::personal_preferences::PersonalPreferencesContextItem {
                    section: "stable_preferences".to_string(),
                    content: "[coding_preference] user prefers Rust".to_string(),
                    category: "coding_preference".to_string(),
                    record_type: "preference".to_string(),
                    confidence: 0.95,
                    claim_id: None,
                    claim_origin: None,
                    truth_status: None,
                    source_repo_root: None,
                    token_estimate: 5,
                },
            ],
            trace: crate::personal_preferences::PersonalPreferencesContextTrace {
                available: 1,
                selected: 1,
                truncated: 0,
                budget_tokens: 12,
            },
        };

    let profile_context = ProfileContextAssembly {
        items: vec![ProfileContextItem {
            id: "pref-1".to_string(),
            agent_id: "agent-1".to_string(),
            category: PreferenceCategory::Style,
            last_updated: 0,
            score: 0.9,
            token_estimate: 3,
            truncated: false,
            content: "Keep responses concise".to_string(),
        }],
        prune_trace: ProfileContextPruneTrace {
            budget_tokens: 3,
            max_items: 5,
            candidates: 1,
            kept: 1,
            dropped: Vec::new(),
        },
    };

    let memory_context = MemoryContextAssembly {
        items: vec![MemoryContextItem {
            id: "mem-1".to_string(),
            created_at_ms: 0,
            score: 0.9,
            token_estimate: 3,
            truncated: false,
            content: "remember alpha".to_string(),
            metadata: json!({ "source": "test" }),
        }],
        prune_trace: MemoryContextPruneTrace {
            partial: false,
            budget_tokens: 10,
            max_items: 5,
            candidates: 1,
            kept: 1,
            dropped: Vec::new(),
        },
    };

    let budgets = ChatContextBudgets {
        system_tokens: 0,
        wakeup_tokens: 0,
        profile_tokens: 3,
        map_tokens: 0,
        memory_tokens: 10,
        diff_tokens: 0,
        repo_tokens: 20,
        history_tokens: 0,
    };

    let (context, trace) = build_context_summary(
        "hello",
        None,
        None,
        WakeupContextTrace {
            available: 0,
            selected: 0,
            truncated: 0,
            budget_tokens: 0,
        },
        Some(&personal_preferences_context),
        None,
        &hits,
        None,
        None,
        Some(&profile_context),
        None,
        false,
        Some(&memory_context),
        None,
        &budgets,
    );

    let core_pos = context
        .find("Core memory (always-visible, advisory):")
        .expect("core memory");
    let profile_pos = context.find("Style preferences:").expect("profile context");
    let memory_pos = context.find("Memory context:").expect("memory context");
    assert!(core_pos < profile_pos);
    assert!(profile_pos < memory_pos);
    assert_eq!(trace.personal_preferences.selected, 1);
}

#[test]
fn history_budget_reuses_repo_unused_tokens() {
    let budgets = ChatContextBudgets {
        system_tokens: 0,
        wakeup_tokens: 0,
        profile_tokens: 0,
        map_tokens: 0,
        memory_tokens: 0,
        diff_tokens: 0,
        repo_tokens: 20,
        history_tokens: 0,
    };

    let (context, trace) = build_context_summary(
        "hello",
        None,
        None,
        WakeupContextTrace {
            available: 0,
            selected: 0,
            truncated: 0,
            budget_tokens: 0,
        },
        None,
        None,
        &[],
        None,
        None,
        None,
        None,
        false,
        None,
        None,
        &budgets,
    );

    assert!(trace.repo_unused_tokens > 0);
    let history = "user: one two three four five six seven eight nine ten";
    let history_budget = budgets
        .history_tokens
        .saturating_add(trace.repo_unused_tokens);
    let prompt = build_prompt("hello", &context, history, history_budget, &budgets);

    assert!(prompt.contains("Conversation history:"));
    assert!(prompt.contains("one"));
}

#[test]
fn automatic_memory_route_precedes_core_memory_sections() {
    let hits = vec![Hit {
        content_verification: Default::default(),
        doc_id: "doc-1".to_string(),
        rel_path: "docs/readme.md".to_string(),
        path: "docs/readme.md".to_string(),
        kind: DocumentKind::Doc,
        doc_type: None,
        score: 1.0,
        summary: "Repo summary text".to_string(),
        snippet: String::new(),
        token_estimate: 12,
        snippet_origin: None,
        snippet_truncated: None,
        line_start: None,
        line_end: None,
        score_breakdown: None,
        provenance: None,
        retrieval_explanation: None,
    }];
    let memory_route = crate::memory_layers::MemoryRouteResponse {
        scope: crate::memory_layers::MemoryLayersScopeView {
            kind: "repo".to_string(),
            scope_id: "repo-1".to_string(),
            scope_label: "/tmp/repo".to_string(),
            repo_root: Some("/tmp/repo".to_string()),
        },
        default_agent_id: Some("codex".to_string()),
        query: "where is the auth middleware".to_string(),
        intent: "read".to_string(),
        intent_source: "explicit".to_string(),
        should_start_with_core: true,
        core_memory: vec![
            crate::memory_layers::MemoryRouteRecommendation {
                layer_id: "repo_memory".to_string(),
                title: "Repo memory".to_string(),
                score: 7,
                reason: "Repo truth first".to_string(),
                manual_tools: vec![],
                automatic_read_surfaces: vec![],
                automatic_write_surfaces: vec![],
            },
            crate::memory_layers::MemoryRouteRecommendation {
                layer_id: "profile_memory".to_string(),
                title: "Profile memory".to_string(),
                score: 2,
                reason: "Style defaults".to_string(),
                manual_tools: vec![],
                automatic_read_surfaces: vec![],
                automatic_write_surfaces: vec![],
            },
        ],
        retrievable_memory: vec![crate::memory_layers::MemoryRouteRecommendation {
            layer_id: "conversation_memory".to_string(),
            title: "Conversation memory".to_string(),
            score: 6,
            reason: "Continuity follow-up".to_string(),
            manual_tools: vec![],
            automatic_read_surfaces: vec![],
            automatic_write_surfaces: vec![],
        }],
        recommended_order: vec![
            "repo_memory".to_string(),
            "profile_memory".to_string(),
            "conversation_memory".to_string(),
        ],
        notes: vec![],
    };
    let profile_context = ProfileContextAssembly {
        items: vec![ProfileContextItem {
            id: "pref-1".to_string(),
            agent_id: "agent-1".to_string(),
            category: PreferenceCategory::Style,
            last_updated: 0,
            score: 0.9,
            token_estimate: 3,
            truncated: false,
            content: "Keep responses concise".to_string(),
        }],
        prune_trace: ProfileContextPruneTrace {
            budget_tokens: 3,
            max_items: 5,
            candidates: 1,
            kept: 1,
            dropped: Vec::new(),
        },
    };
    let memory_context = MemoryContextAssembly {
        items: vec![MemoryContextItem {
            id: "mem-1".to_string(),
            created_at_ms: 0,
            score: 0.9,
            token_estimate: 3,
            truncated: false,
            content: "remember alpha".to_string(),
            metadata: json!({ "source": "test" }),
        }],
        prune_trace: MemoryContextPruneTrace {
            partial: false,
            budget_tokens: 10,
            max_items: 5,
            candidates: 1,
            kept: 1,
            dropped: Vec::new(),
        },
    };
    let budgets = ChatContextBudgets {
        system_tokens: 0,
        wakeup_tokens: 0,
        profile_tokens: 3,
        map_tokens: 0,
        memory_tokens: 10,
        diff_tokens: 0,
        repo_tokens: 20,
        history_tokens: 0,
    };

    let (context, _) = build_context_summary(
        "hello",
        Some(&memory_route),
        None,
        WakeupContextTrace {
            available: 0,
            selected: 0,
            truncated: 0,
            budget_tokens: 0,
        },
        None,
        None,
        &hits,
        None,
        None,
        Some(&profile_context),
        None,
        false,
        Some(&memory_context),
        None,
        &budgets,
    );

    let route_pos = context
        .find("Automatic memory route:")
        .expect("automatic memory route");
    let core_pos = context
        .find("Core memory (always-visible, advisory):")
        .expect("core memory");
    let memory_pos = context.find("Memory context:").expect("memory context");
    assert!(route_pos < core_pos);
    assert!(core_pos < memory_pos);
    assert!(context.contains("Start with core lanes: Repo memory, Profile memory."));
    assert!(context.contains("Escalate to retrievable lanes only if needed: Conversation memory."));
}

#[test]
fn clone_directive_context_renders_pre_task_and_pre_final_guidance() {
    let directive = PersonalPreferenceCloneDirective {
        agent_id: Some("codex".to_string()),
        mode: "project_build".to_string(),
        enforcement_level: "checklist".to_string(),
        query: "complete phase 4".to_string(),
        task_type: Some("implementation".to_string()),
        risk_level: "medium".to_string(),
        inferred_task_phase: "implementation".to_string(),
        current_repo_root: Some("/tmp/repo".to_string()),
        current_files: vec!["src/personal_preferences/mod.rs".to_string()],
        current_plan_path: Some("docs/planning/progress.md".to_string()),
        selected_routines: vec![PersonalPreferenceCloneDirectiveRoutine {
            routine_id: "routine-1".to_string(),
            routine_key: "product_development_loop".to_string(),
            title: "Product Development Loop".to_string(),
            summary: "Plan, implement, validate.".to_string(),
            purpose: "Drive product work.".to_string(),
            confidence: 0.9,
            support_count: 4,
            cross_project_support_count: 2,
            event_support_count: 3,
            risk_level: "medium".to_string(),
            autonomy_level: "assisted".to_string(),
            status: "stable".to_string(),
            version: 2,
            drift_status: "current".to_string(),
            applies_when: vec!["Implementation work".to_string()],
        }],
        required_steps: vec![PersonalPreferenceCloneDirectiveStep {
            step_order: 1,
            routine_id: "routine-1".to_string(),
            routine_key: "product_development_loop".to_string(),
            step_key: "plan_and_progress_docs".to_string(),
            title: "Plan and progress docs".to_string(),
            instruction: "Keep progress on another markdown file.".to_string(),
            required: true,
            approval_required: false,
            tool_hints: vec!["docdex_open".to_string()],
            expected_artifacts: vec!["docs/planning/progress.md".to_string()],
            success_check: "Progress doc updated.".to_string(),
            failure_recovery: "Document skipped reason.".to_string(),
            evidence_claim_ids: vec!["claim-1".to_string()],
            event_evidence_ids: vec!["event-1".to_string()],
            confidence: 0.88,
        }],
        optional_steps: Vec::new(),
        required_artifacts: vec!["docs/planning/progress.md".to_string()],
        approval_gates: vec![PersonalPreferenceCloneApprovalGate {
            gate_key: "product_development_loop:release".to_string(),
            routine_key: "product_development_loop".to_string(),
            step_key: "release".to_string(),
            title: "Release".to_string(),
            reason: "Approval required before release.".to_string(),
            risk_level: "high".to_string(),
            required: true,
        }],
        validation_plan: vec!["Run targeted tests.".to_string()],
        memory_to_load: vec!["profile_memory:codex".to_string()],
        stop_conditions: vec!["Stop before production action.".to_string()],
        avoidances: vec!["Do not skip validation.".to_string()],
        confidence: 0.77,
        evidence_summary: "Selected 1 routine.".to_string(),
        pack: PersonalPreferenceCloneContextPack {
            mode: "project_build".to_string(),
            query: "complete phase 4".to_string(),
            summary: "summary".to_string(),
            items: Vec::new(),
            trace: Vec::new(),
            excluded_by_policy: 0,
            truncated_items: 0,
            created_at_ms: 0,
        },
        generated_at_ms: 0,
        notes: Vec::new(),
    };
    let budgets = ChatContextBudgets {
        system_tokens: 0,
        wakeup_tokens: 0,
        profile_tokens: 0,
        map_tokens: 0,
        memory_tokens: 0,
        diff_tokens: 0,
        repo_tokens: 0,
        history_tokens: 0,
    };
    let (context, _) = build_context_summary(
        "complete phase 4",
        None,
        None,
        WakeupContextTrace {
            available: 0,
            selected: 0,
            truncated: 0,
            budget_tokens: 0,
        },
        None,
        Some(&directive),
        &[],
        None,
        None,
        None,
        None,
        false,
        None,
        None,
        &budgets,
    );

    assert!(context.contains("Clone directive (pre-task, advisory):"));
    assert!(context.contains("product_development_loop/plan_and_progress_docs"));
    assert!(
        context.contains("pre-final check: compare completed work against this clone directive")
    );
}

#[test]
fn wakeup_loading_requires_conversation_or_timeline_lanes() {
    let technical_route = crate::memory_layers::MemoryRouteResponse {
        scope: crate::memory_layers::MemoryLayersScopeView {
            kind: "repo".to_string(),
            scope_id: "repo-1".to_string(),
            scope_label: "/tmp/repo".to_string(),
            repo_root: Some("/tmp/repo".to_string()),
        },
        default_agent_id: None,
        query: "where is auth middleware".to_string(),
        intent: "read".to_string(),
        intent_source: "explicit".to_string(),
        should_start_with_core: true,
        core_memory: vec![],
        retrievable_memory: vec![],
        recommended_order: vec!["repo_memory".to_string(), "profile_memory".to_string()],
        notes: vec![],
    };
    let continuity_route = crate::memory_layers::MemoryRouteResponse {
        recommended_order: vec![
            "repo_memory".to_string(),
            "conversation_memory".to_string(),
            "temporal_knowledge_graph".to_string(),
        ],
        ..technical_route.clone()
    };

    assert!(!memory_route_recommends_any(
        Some(&technical_route),
        &[
            "conversation_memory",
            "diary_memory",
            "temporal_knowledge_graph",
        ],
    ));
    assert!(memory_route_recommends_any(
        Some(&continuity_route),
        &[
            "conversation_memory",
            "diary_memory",
            "temporal_knowledge_graph",
        ],
    ));
    assert!(memory_route_recommends_any(
        None,
        &[
            "conversation_memory",
            "diary_memory",
            "temporal_knowledge_graph",
        ],
    ));
}

#[test]
fn default_chat_budgets_reserve_project_map_tokens() {
    let budgets = chat_context_budgets(1024);

    assert!(budgets.wakeup_tokens > 0);
    assert!(budgets.profile_tokens > 0);
    assert!(budgets.map_tokens > 0);
    assert!(budgets.map_tokens <= PROJECT_MAP_TOKEN_CAP);
}
