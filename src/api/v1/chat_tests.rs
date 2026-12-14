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
                allowed_operations: vec!["chat_context".into()],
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
            let response = chat_completions_handler(
                State(fixture.state.clone()),
                headers.clone(),
                Query(RepoIdQuery {
                    repo_id: Some(id.clone()),
                }),
                Json(serde_json::from_value(json!({
                    "messages": [{"role":"user","content":"orchard"}],
                    "stream": i == 1,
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
