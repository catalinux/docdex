use super::*;
use crate::knowledge::session_graph::{Batch, View};
use serde_json::Value;

impl McpServer {
    pub(super) async fn handle_session_graph(&self, name: &str, mut args: Value) -> Result<Value> {
        let invalid = || AppError::new(ERR_INVALID_ARGUMENT, "invalid session graph arguments");
        let fields = args.as_object_mut().ok_or_else(invalid)?;
        let root = fields
            .remove("project_root")
            .or_else(|| fields.remove("repo_path"))
            .and_then(|v| v.as_str().map(PathBuf::from))
            .ok_or_else(invalid)?;
        let scope = self.resolve_conversation_scope(Some(root), None, None)?;
        let store = scope.conversations().knowledge.clone();
        let archive = scope.conversations().store.clone();
        if name == "docdex_session_sync" {
            let batch: Batch = serde_json::from_value(args).map_err(|_| invalid())?;
            tokio::task::spawn_blocking(move || {
                archive.with_clean_knowledge(&store, |conn, _| {
                    batch.check_archive(conn)?;
                    store.session_sync(batch)
                })
            })
            .await?
        } else {
            let view: View = serde_json::from_value(args).map_err(|_| invalid())?;
            let explain = name == "docdex_session_explain";
            tokio::task::spawn_blocking(move || {
                archive.with_clean_knowledge(&store, |_, _| store.session_view(view, explain))
            })
            .await?
        }
    }
}

pub(super) fn sync_tool() -> ToolDefinition {
    let token = json!({"type":"string","maxLength":160,"pattern":"^[a-zA-Z0-9._:/@-]+$"});
    let exec = json!({
        "type":"object","additionalProperties":false,"required":["client_version","event"],
        "description":"Structural observations only. Use unknown for an unrecorded client version. Omit effective_ms and never set verified.",
        "properties":{
            "client_version":token,"event":token,"status":token,"tool":token,
            "phase":token,"activity":token,"severity":token,
            "exit_code":{"type":["integer","null"],"minimum":-2147483648i64,"maximum":2147483647},
            "change_count":{"type":"integer","minimum":0,"maximum":4294967295u64},
            "receiver_thread_ids":{"type":"array","maxItems":256,"items":token}
        }
    });
    ToolDefinition {
        name:"docdex_session_sync",
        title:"Sync Session Evidence",
        description:"Append one explicitly selected thread's normalized complete records to its repo and root family. Use stable event IDs and positions, parent before child. Never include text or tool bodies. Only mark an instruction verified after checking its original user event.",
        annotations:None,
        input_schema:json!({
            "type":"object","additionalProperties":false,
            "required":["project_root","root_thread","thread","source","generation","events"],
            "properties":{
                "project_root":{"type":"string"},"root_thread":token,"thread":token,
                "parent_thread":token,"source":token,"generation":token,"archive_id":token,
                "events":{"type":"array","minItems":1,"maxItems":256,"items":{
                    "type":"object","additionalProperties":false,
                    "required":["event_id","position","role","kind"],
                    "properties":{
                        "event_id":token,"position":{"type":"integer","minimum":0},
                        "part":{"type":"integer","minimum":0,"maximum":65535},
                        "effective_ms":{"type":"integer"},
                        "role":{"enum":["user","assistant","tool","system"]},
                        "kind":{"enum":["restrict","approve","decision","open","pause","resume","close","action","edit","verify","delegate","call","result","compact","message","gap"]},
                        "task":token,"operation":token,"revision":token,"call_id":token,
                        "supersedes":token,"origin_id":token,"verified":{"type":"boolean"},
                        "inherited":{"type":"boolean"},"codex_exec_json":exec,
                        "rollout_client_version":token
                    }
                }}
            }
        })
    }
}

pub(super) fn view_tool(explain: bool) -> ToolDefinition {
    let mut schema = json!({"type":"object","additionalProperties":false,
        "required":["project_root","root_thread"],
        "properties":{"project_root":{"type":"string"},"root_thread":{"type":"string"},
            "task":{"type":"string"},"effective_ms":{"type":"integer"},"cursor":{"type":"string"}}});
    let (name, title, description) = if explain {
        schema["properties"]["relation_id"] = json!({"type":"string"});
        schema["required"] = json!(["project_root", "root_thread", "relation_id"]);
        ("docdex_session_explain","Explain Session Evidence","Trace a relation by event ID at the selected effective time and observation cursor. Returns source references and replacements.")
    } else {
        ("docdex_session_snapshot","Read Session Snapshot","Read decisions, restrictions, obligations, revision checks, conflicts and gaps for a root thread at a time and committed cursor. Evidence never grants permission.")
    };
    ToolDefinition {
        name,
        title,
        description,
        annotations: Some(annotations_with_priority(0.5)),
        input_schema: schema,
    }
}
