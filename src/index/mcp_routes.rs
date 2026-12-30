//! Narrow opt-in navigation for Rust MCP servers with a static tool catalog.
//! Never derive a handler name from a public spelling.
use super::*;
use tree_sitter::{Node, Parser};

const SOURCE_LIMIT: usize = 1024 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTER: &str = r#"
impl Server {
    fn tool_defs(&self) -> Vec<ToolDefinition> {
        vec![ToolDefinition { name: "tools_read" }]
    }
    fn dispatch(&self, params: Params) {
        match params.name.as_str() {
            "tools_read" | "tools.read" => self.fetch_data(),
            _ => {}
        }
    }
}"#;

    #[test]
    fn requires_unique_static_dispatch_and_matching_owner() {
        let (_, method, _) = parse_routes(ROUTER, 3)
            .unwrap()
            .remove("tools.read")
            .unwrap()
            .unwrap();
        assert_eq!(method, "fetch_data");
        for modified in [
            ROUTER.replace("self.fetch_data()", "self.handlers[name]()"),
            ROUTER.replace("self.fetch_data()", "self.handlers[name](self.audit())"),
            ROUTER.replace("self.fetch_data()", "{ self.audit(); dynamic() }"),
            ROUTER.replace(
                "self.fetch_data()",
                "if ok { self.fetch_data() } else { other() }",
            ),
            ROUTER.replace("self.fetch_data()", "dynamic().map_err(|e| self.log(e))"),
            ROUTER.replace("self.fetch_data()", "self.pick(self.other())"),
            ROUTER.replace("_ => {}", r#""tools_read" => self.other()"#),
            ROUTER.replace(
                r#""tools_read" |"#,
                r#""tools_read" if flag => self.other(), "tools_read" |"#,
            ),
            ROUTER.replace("name: \"tools_read\"", "name: \"other\""),
        ] {
            assert!(parse_routes(&modified, 3)
                .unwrap()
                .get("tools_read")
                .is_none_or(Option::is_none));
        }
        assert!(definition(
            "impl Other { fn fetch_data() {} }",
            1,
            "Server",
            "fetch_data"
        )
        .is_none());
    }

    #[test]
    fn follows_dispatch_through_result_handling() {
        for body in [
            "{ let args = parse(); match self.fetch_data(args).await { Ok(x) => x, Err(e) => fail(e) } }",
            "{ let result = match parse() { Ok(args) => { self.fetch_data(args).await.map_err(|e| fail(e)) }, Err(e) => Err(e) }; match result { Ok(x) => x, Err(e) => fail(e) } }",
        ] {
            let code = ROUTER.replace("self.fetch_data()", body);
            let routes = parse_routes(&code, 3).unwrap();
            assert_eq!(routes["tools_read"].as_ref().unwrap().1, "fetch_data");
        }
    }

    #[test]
    fn verified_implementation_preserves_usage_queries_and_abstains_on_stale_or_duplicate_code(
    ) -> Result<()> {
        let repo = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        let root = repo.path().canonicalize()?;
        fs::write(root.join("router.rs"), ROUTER)?;
        let implementation = "impl Server {\n    fn fetch_data(&self) {}\n}";
        fs::write(root.join("data.rs"), implementation)?;
        fs::write(root.join("guide.md"), "how to use tools_read")?;
        let config = IndexConfig::with_overrides(
            &root,
            Some(state.path().to_owned()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(root.clone(), config)?;
        index.reindex_all_blocking()?;
        let query = "where is tools_read implemented";
        let linked = |query, mode| -> Result<Option<Hit>> {
            Ok(index
                .search_with_mode(query, 1, mode)?
                .0
                .into_iter()
                .find(|h| {
                    h.retrieval_explanation
                        .as_ref()
                        .is_some_and(|e| e.signals.iter().any(|s| s == "mcp_handler_definition"))
                }))
        };
        use generated::Mode::{Focused, Off};
        assert!(linked(query, Off)?.is_none());
        assert!(linked("how to use tools_read", Focused)?.is_none());
        for q in [query, "where is tools.read implemented?"] {
            let hit = linked(q, Focused)?.unwrap();
            assert_eq!(hit.path, "data.rs");
            assert_eq!(hit.line_start, Some(2));
            assert!(hit.snippet.contains("fetch_data"));
            assert!(hit.is_verified_mcp_handler(q));
            assert!(!hit.is_verified_mcp_handler("where is other_tool implemented"));
        }
        fs::write(root.join("router.rs"), "// stale")?;
        assert!(linked(query, Focused)?.is_none());
        fs::write(
            root.join("router.rs"),
            ROUTER.replace("fetch_data", "other_method"),
        )?;
        index.ingest_file_blocking(root.join("router.rs"))?;
        assert!(linked(query, Focused)?.is_none());
        fs::write(root.join("router.rs"), ROUTER)?;
        index.ingest_file_blocking(root.join("router.rs"))?;
        assert!(linked(query, Focused)?.is_some());
        fs::write(root.join("other.rs"), implementation)?;
        index.ingest_file_blocking(root.join("other.rs"))?;
        assert!(linked(query, Focused)?.is_none());
        Ok(())
    }
}

fn implementation_query(query: &str) -> Option<&str> {
    let question = query.strip_suffix('?').unwrap_or(query);
    let name = question
        .strip_prefix("where is ")
        .or_else(|| question.strip_prefix("Where is "))?
        .strip_suffix(" implemented")?;
    let name = name
        .strip_prefix('`')
        .and_then(|s| s.strip_suffix('`'))
        .unwrap_or(name);
    (name.len() <= 100
        && name.contains(['_', '.'])
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.')))
    .then_some(name)
}

fn visit<'tree>(root: Node<'tree>, mut inspect: impl FnMut(Node<'tree>)) {
    let mut cursor = root.walk();
    loop {
        inspect(cursor.node());
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

fn owner<'a>(mut node: Node<'_>, source: &'a str) -> Option<&'a str> {
    while node.kind() != "impl_item" {
        node = node.parent()?;
    }
    if node.child_by_field_name("trait").is_some() {
        return None;
    }
    let ty = node.child_by_field_name("type")?;
    if ty.kind() != "type_identifier" || ty.byte_range().len() > 128 {
        return None;
    }
    source.get(ty.byte_range())
}

fn catalog_entry(node: Node<'_>, code: &str, catalog_line: usize) -> Option<String> {
    // Inside vec! Rust exposes macro arguments as token trees. Require the
    // literal to be a direct name field, never an example nested in a schema.
    let colon = node.prev_sibling()?;
    let fields = node.parent()?;
    if colon.kind() != ":"
        || &code[colon.prev_sibling()?.byte_range()] != "name"
        || &code[fields.prev_sibling()?.byte_range()] != "ToolDefinition"
    {
        return None;
    }
    let mut function = fields;
    while function.kind() != "function_item" {
        function = function.parent()?;
    }
    if function.start_position().row + 1 != catalog_line {
        return None;
    }
    serde_json::from_str(&code[node.byte_range()]).ok()
}

type Route = (String, String, usize);
type Routes = HashMap<String, Option<Route>>;

/// One verified catalog per index. Never cache source text or target validity.
#[derive(Default)]
pub(super) struct RouteCache {
    digest: String,
    catalog_line: usize,
    routes: Routes,
}

impl RouteCache {
    fn lookup(
        &mut self,
        code: &str,
        digest: String,
        catalog_line: usize,
        tool: &str,
    ) -> Option<Route> {
        if self.digest != digest || self.catalog_line != catalog_line {
            self.routes = parse_routes(code, catalog_line)?;
            self.digest = digest;
            self.catalog_line = catalog_line;
        }
        self.routes.get(tool)?.clone()
    }
}

fn parse_routes(code: &str, catalog_line: usize) -> Option<Routes> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_rust::language()).ok()?;
    let tree = parser.parse(code, None)?;
    let mut declared = HashMap::new();
    let mut matches = Vec::new();
    visit(tree.root_node(), |node| {
        if node.kind() == "string_literal" {
            if let Some(name) = catalog_entry(node, code, catalog_line) {
                if let Some(server) = owner(node, code) {
                    *declared.entry((name, server)).or_insert(0usize) += 1;
                }
            }
        }
        if node.kind() != "match_arm" {
            return;
        }
        let Some(dispatch) = node
            .parent()
            .and_then(|body| body.parent())
            .and_then(|expr| expr.child_by_field_name("value"))
        else {
            return;
        };
        if !code[dispatch.byte_range()].ends_with(".name.as_str()") {
            return;
        }
        let Some(pattern) = node.child_by_field_name("pattern") else {
            return;
        };
        let names = code[pattern.byte_range()]
            .split('|')
            .map(|part| serde_json::from_str::<String>(part.trim()))
            .collect::<Result<Vec<_>, _>>();
        // A guarded or unsupported pattern can shadow a literal fallback.
        // Count its names as ambiguous even when it cannot supply a route.
        let (names, method) = match names {
            Ok(names) if !node.has_error() => (names, direct_method(node, code)),
            _ => {
                let mut literals = Vec::new();
                visit(pattern, |part| {
                    if part.kind() == "string_literal" {
                        if let Ok(name) = serde_json::from_str::<String>(&code[part.byte_range()]) {
                            literals.push(name);
                        }
                    }
                });
                (literals, None)
            }
        };
        matches.push((
            names,
            owner(node, code),
            method,
            node.start_position().row + 1,
        ));
    });
    let mut routes = Routes::new();
    for (names, owner, method, line) in matches {
        let route = owner.zip(method).and_then(|(server, method)| {
            let declarations: usize = names
                .iter()
                .filter_map(|name| declared.get(&(name.clone(), server)))
                .sum();
            (declarations == 1).then(|| (server.to_owned(), method.to_owned(), line))
        });
        for name in names {
            routes
                .entry(name)
                .and_modify(|r| *r = None)
                .or_insert_with(|| route.clone());
        }
    }
    Some(routes)
}

// Recognize `let r = match parse() { Ok(args) => ... }; match r { ... }`.
fn bound_result<'a>(arm: Node<'a>, code: &str) -> Option<Node<'a>> {
    let pattern = arm.child_by_field_name("pattern")?;
    let binding = arm.parent()?.parent()?.parent()?;
    if binding.kind() != "let_declaration" || !code[pattern.byte_range()].starts_with("Ok(") {
        return None;
    }
    let name = binding.child_by_field_name("pattern")?;
    let mut tail = binding.next_named_sibling()?;
    if tail.kind() == "expression_statement" {
        tail = tail.named_child(0)?;
    }
    let value = tail.child_by_field_name("value")?;
    (tail.kind() == "match_expression" && code[value.byte_range()] == code[name.byte_range()])
        .then_some(tail)
}

// A single self call can still be a logging or argument helper. Require its
// result to flow directly to the arm through the supported Result wrappers.
fn dispatch_result(mut node: Node<'_>, arm: Node<'_>, code: &str) -> bool {
    while let Some(parent) = node.parent() {
        if parent == arm {
            return arm.child_by_field_name("value") == Some(node);
        }
        match parent.kind() {
            "await_expression" | "try_expression" => {}
            "expression_statement" if !code[parent.byte_range()].ends_with(';') => {}
            "block" if node.next_named_sibling().is_none() => {}
            "match_expression" if parent.child_by_field_name("value") == Some(node) => {}
            "field_expression"
                if parent
                    .child_by_field_name("field")
                    .is_some_and(|field| &code[field.byte_range()] == "map_err") => {}
            "call_expression"
                if node.kind() == "field_expression"
                    && parent.child_by_field_name("function") == Some(node) => {}
            "match_arm" => {
                let Some(tail) = bound_result(parent, code) else {
                    return false;
                };
                node = tail;
                continue;
            }
            _ => return false,
        }
        node = parent;
    }
    false
}

fn direct_method<'a>(arm: Node<'_>, code: &'a str) -> Option<&'a str> {
    let mut methods = Vec::new();
    visit(arm, |node| {
        if node.kind() != "call_expression" {
            return;
        }
        if let Some(call) = node.child_by_field_name("function") {
            if let Some(name) = code[call.byte_range()].strip_prefix("self.") {
                if name.len() <= 128 && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                {
                    methods.push((node, name));
                }
            }
        }
    });
    let [(call, method)] = methods.as_slice() else {
        return None;
    };
    dispatch_result(*call, arm, code).then_some(*method)
}

fn definition(code: &str, line: usize, server: &str, method: &str) -> Option<String> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_rust::language()).ok()?;
    let tree = parser.parse(code, None)?;
    let mut result = None;
    visit(tree.root_node(), |node| {
        if node.kind() == "function_item"
            && node.start_position().row + 1 == line
            && !node.has_error()
            && owner(node, code) == Some(server)
            && node
                .child_by_field_name("name")
                .is_some_and(|n| &code[n.byte_range()] == method)
        {
            result = code[node.byte_range()]
                .lines()
                .next()
                .filter(|s| s.len() <= MAX_SNIPPET_CHARS)
                .map(str::to_owned);
        }
    });
    result
}

impl Hit {
    // The target snippet need not mention the public name. Preserve the
    // verified link only for the precise request which established it.
    pub(crate) fn is_verified_mcp_handler(&self, query: &str) -> bool {
        self.content_verification == ContentVerification::Verified
            && self.kind == DocumentKind::Code
            && matches!(self.snippet_origin, Some(SearchSnippetOrigin::Query))
            && implementation_query(query.trim()).is_some_and(|name| {
                self.retrieval_explanation.as_ref().is_some_and(|e| {
                    e.signals.iter().any(|s| s == "mcp_handler_definition")
                        && e.signals
                            .iter()
                            .any(|s| s.strip_prefix("mcp_tool:") == Some(name))
                })
            })
    }
}

impl Indexer {
    pub(super) fn mcp_handler_hit(
        &self,
        searcher: &tantivy::Searcher,
        query: &str,
        hits: &[Hit],
    ) -> Option<Hit> {
        let name = implementation_query(query)?;
        // Isolate this lookup in paired evaluations without changing focused ranking.
        if std::env::var_os("DOCDEX_DISABLE_MCP_ROUTES").is_some() {
            return None;
        }
        let store = self.symbols_store.as_ref()?;
        if store.requires_reindex().ok()? {
            return None;
        }
        let generation = self.generation();
        if generation.partial {
            return None;
        }
        let (catalog, catalog_line) = store.unique_rust_function("tool_defs").ok()??;
        let (code, digest, origin) = self.read_verified_source(&catalog, SOURCE_LIMIT).ok()??;
        if origin != generation {
            return None;
        }
        let (server, method, route_line) =
            self.mcp_routes
                .lock()
                .lookup(&code, digest, catalog_line, name)?;
        let (path, line) = store.unique_rust_function(&method).ok()??;
        let (source, _, target) = self.read_verified_source(&path, SOURCE_LIMIT).ok()??;
        if target != generation {
            return None;
        }
        let snippet = definition(&source, line, &server, &method)?;
        let doc = self.fetch_document_in(searcher, &path).ok()??;
        let info = self.snapshot_from_document(&path, &doc).ok()?;
        if info.rel_path != path
            || !self.evidence_current(&catalog)
            || !self.evidence_current(&path)
            || generation != self.generation()
        {
            return None;
        }
        let score = hits.first().map_or(1.0, |h| h.score + 1.0);
        Some(Hit {
            content_verification: ContentVerification::Verified,
            provenance: Some(build_hit_provenance(
                &path,
                &path,
                &path,
                Some(line),
                Some(line),
            )),
            doc_id: info.doc_id,
            rel_path: info.rel_path,
            path,
            kind: info.kind,
            doc_type: info.doc_type,
            score,
            summary: info.summary,
            snippet,
            token_estimate: info.token_estimate,
            snippet_origin: Some(SearchSnippetOrigin::Query),
            snippet_truncated: Some(false),
            line_start: Some(line),
            line_end: Some(line),
            score_breakdown: Some(build_hit_score_breakdown(0.0, score, 0.0)),
            retrieval_explanation: Some(build_retrieval_explanation(
                format!("Tool {name} dispatches to {server}::{method} at {catalog}:{route_line}."),
                vec![
                    "mcp_handler_definition".into(),
                    format!("mcp_tool:{name}"),
                    "query_snippet".into(),
                ],
            )),
        })
    }
}
