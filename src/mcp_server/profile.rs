use super::*;

impl McpServer {
    pub(super) async fn handle_profile_save_preference(
        &self,
        args: ProfileSaveArgs,
    ) -> Result<serde_json::Value> {
        let agent_id = args
            .agent_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or_else(|| self.default_agent_id.as_deref());
        let content = args.content.trim();
        let category = args.category.trim().to_ascii_lowercase();
        if agent_id.is_none() || content.is_empty() || category.is_empty() {
            return Err(AppError::new(
                ERR_INVALID_ARGUMENT,
                "agent_id, content, and category are required",
            )
            .into());
        }
        if !matches!(
            category.as_str(),
            "style" | "tooling" | "constraint" | "workflow"
        ) {
            return Err(AppError::new(
                ERR_INVALID_ARGUMENT,
                "category must be one of: style, tooling, constraint, workflow",
            )
            .into());
        }
        let agent_id = agent_id.ok_or_else(|| {
            AppError::new(
                ERR_INVALID_ARGUMENT,
                "agent_id, content, and category are required",
            )
        })?;
        let payload = json!({
            "agent_id": agent_id,
            "content": content,
            "category": category,
            "role": args.role,
        });
        self.call_profile_endpoint(Method::POST, "/v1/profile/save", None, Some(payload))
            .await
    }

    pub(super) async fn handle_profile_get_profile(
        &self,
        args: ProfileGetArgs,
    ) -> Result<serde_json::Value> {
        let agent_id = args
            .agent_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or_else(|| self.default_agent_id.as_deref());
        let query = agent_id.map(|value| vec![("agent_id", value.to_string())]);
        if args.max_tokens == Some(0)
            || args.max_items == Some(0)
            || (args.full && args.query.is_some())
        {
            return Err(AppError::new(
                ERR_INVALID_ARGUMENT,
                "invalid profile budget or full/query combination",
            )
            .into());
        }
        let mut profile = self
            .call_profile_endpoint(Method::GET, "/v1/profile/list", query, None)
            .await?;
        if args.full {
            return Ok(profile);
        }
        let max_items = args.max_items.unwrap_or(32).min(128);
        if let Some(search) = args.query.as_deref() {
            let agent_id = agent_id.ok_or_else(|| {
                AppError::new(
                    ERR_INVALID_ARGUMENT,
                    "agent_id is required for profile query",
                )
            })?;
            if search.trim().is_empty() {
                return Err(
                    AppError::new(ERR_INVALID_ARGUMENT, "profile query must not be empty").into(),
                );
            }
            let matches = self
                .call_profile_endpoint(
                    Method::POST,
                    "/v1/profile/search",
                    None,
                    Some(json!({"agent_id":agent_id,"query":search,"top_k":max_items})),
                )
                .await?;
            profile["preferences"] = matches["results"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|hit| hit.get("preference").cloned())
                .collect::<Vec<_>>()
                .into();
            profile["query"] = search.into();
        }
        Ok(budget_profile(
            profile,
            args.max_tokens.unwrap_or(2048).clamp(256, 16384),
            max_items,
        ))
    }

    pub(super) async fn call_profile_endpoint(
        &self,
        method: Method,
        path: &str,
        query: Option<Vec<(&str, String)>>,
        body: Option<Value>,
    ) -> Result<Value> {
        let base_url = resolve_docdexd_base_url(self.docdex_http_base_url.as_deref())?;
        let client = docdexd_http_client()?;
        let url = format!(
            "{}/{}",
            base_url.trim_end_matches('/'),
            path.trim_start_matches('/')
        );
        let mut req = client.request(method, url);
        let token = self
            .auth_token
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.to_string())
            .or_else(|| env_non_empty("DOCDEX_AUTH_TOKEN"));
        if let Some(token) = token {
            req = req.header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"));
        }
        if let Some(query) = query.as_ref() {
            req = req.query(query);
        }
        if let Some(body) = body {
            req = req.json(&body);
        }
        let resp = req.send().await.context("profile HTTP request failed")?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(AppError::new(
                ERR_INTERNAL_ERROR,
                format!("profile request failed ({status}): {text}"),
            )
            .into());
        }
        let payload = serde_json::from_str(&text).context("parse profile response")?;
        Ok(payload)
    }

    pub(super) async fn call_index_endpoint(&self, path: &str, body: Value) -> Result<Value> {
        let base_url = resolve_docdexd_base_url(self.docdex_http_base_url.as_deref())?;
        let client = docdexd_http_client()?;
        let url = format!(
            "{}/{}",
            base_url.trim_end_matches('/'),
            path.trim_start_matches('/')
        );
        let mut req = client.request(Method::POST, url).json(&body);
        let token = self
            .auth_token
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.to_string())
            .or_else(|| env_non_empty("DOCDEX_AUTH_TOKEN"));
        if let Some(token) = token {
            req = req.header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let resp = req.send().await.context("index HTTP request failed")?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(AppError::new(
                ERR_INTERNAL_ERROR,
                format!("index request failed ({status}): {text}"),
            )
            .into());
        }
        let payload = serde_json::from_str(&text).context("parse index response")?;
        Ok(payload)
    }

    pub(super) async fn handle_resource_read(
        &self,
        params: ResourceReadParams,
    ) -> Result<serde_json::Value> {
        // Expect uri like docdex://path
        let uri = params.uri.trim();
        let prefix = "docdex://";
        if !uri.starts_with(prefix) {
            return Err(InvalidUriError.into());
        }
        let raw_path = &uri[prefix.len()..];
        let rel = if raw_path.starts_with('/') {
            &raw_path[1..]
        } else {
            raw_path
        };
        let open_args = OpenArgs {
            path: rel.to_string(),
            project_root: self.default_project_root.clone(),
            repo_path: None,
            start_line: None,
            end_line: None,
            clamp: None,
            head: None,
        };
        self.handle_open(open_args).await
    }
}

// Budget the complete serialized response; never truncate a preference mid-rule.
// Full export and query-based retrieval remain available without altering storage.
fn budget_profile(profile: Value, budget_tokens: usize, max_items: usize) -> Value {
    let preferences = profile["preferences"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let agents = profile["agents"].as_array().cloned().unwrap_or_default();
    let total = preferences.len();
    let mut result = json!({
        "agents":[], "preferences":[],
        "selection":{"budget_tokens":budget_tokens,"max_items":max_items,
            "total_preferences":total,"returned_preferences":0,"truncated":false,
            "omitted_agents":0,"token_estimate_basis":"serialized_utf8_bytes_divided_by_four"}
    });
    let max_bytes = budget_tokens.saturating_mul(4);
    let room = max_bytes.saturating_sub(128);
    for agent in agents {
        result["agents"].as_array_mut().unwrap().push(agent);
        if result.to_string().len() > room {
            result["agents"].as_array_mut().unwrap().pop();
            let omitted = result["selection"]["omitted_agents"].as_u64().unwrap_or(0);
            result["selection"]["omitted_agents"] = (omitted + 1).into();
        }
    }
    // Give each category a place in the core before filling by recency.
    let mut order = Vec::new();
    for category in ["constraint", "workflow", "style", "tooling"] {
        if let Some(index) = preferences
            .iter()
            .position(|item| item["category"] == category)
        {
            order.push(index);
        }
    }
    order.extend(
        (0..preferences.len())
            .filter(|index| !order.contains(index))
            .collect::<Vec<_>>(),
    );
    for index in order {
        if result["preferences"].as_array().unwrap().len() >= max_items {
            break;
        }
        result["preferences"]
            .as_array_mut()
            .unwrap()
            .push(preferences[index].clone());
        if result.to_string().len() > room {
            result["preferences"].as_array_mut().unwrap().pop();
        }
    }
    let returned = result["preferences"].as_array().unwrap().len();
    result["selection"]["returned_preferences"] = returned.into();
    result["selection"]["truncated"] = (returned < total).into();
    result
}

#[cfg(test)]
mod profile_budget_tests {
    use super::*;
    #[test]
    fn large_profiles_are_bounded_without_truncating_rules() {
        let preferences: Vec<_> = (0..930).map(|id| json!({
            "id":id.to_string(),"agent_id":"codex","category":if id == 929 {"style"}else{"constraint"},
            "content":format!("Rule {id}: preserve every condition unless the user authorizes a change.")
        })).collect();
        let profile =
            json!({"agents":[{"id":"codex","role":"developer"}],"preferences":preferences});
        let bounded = budget_profile(profile.clone(), 512, 32);
        assert!(bounded.to_string().len() <= 512 * 4);
        assert_eq!(bounded["selection"]["total_preferences"], 930);
        assert_eq!(bounded["selection"]["truncated"], true);
        let selected = bounded["preferences"].as_array().unwrap();
        assert!(selected.iter().any(|item| item["category"] == "style"));
        for item in selected {
            assert!(profile["preferences"].as_array().unwrap().contains(item));
        }
        assert_eq!(profile["preferences"].as_array().unwrap().len(), 930);
    }

    #[test]
    fn oversized_preferences_are_omitted_instead_of_rewritten() {
        let profile = json!({"agents":[],"preferences":[
            {"id":"large","category":"constraint","content":"x".repeat(20000)},
            {"id":"small","category":"style","content":"Use plain language"}
        ]});
        let bounded = budget_profile(profile, 256, 10);
        assert_eq!(bounded["preferences"].as_array().unwrap().len(), 1);
        assert_eq!(bounded["preferences"][0]["id"], "small");
        assert_eq!(bounded["selection"]["truncated"], true);
    }
}
