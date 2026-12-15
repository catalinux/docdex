use anyhow::Result;
use docdexd::index::{IndexConfig, Indexer};
use docdexd::symbols::{
    extract_ast_nodes_best_effort, extract_symbols_best_effort, language_for_path, AstQuery,
    AstSearchMode, SourceLanguage, SymbolItem, SymbolsStore,
};
use std::collections::BTreeSet;

fn symbols(source: &str) -> Result<Vec<SymbolItem>> {
    extract_symbols_best_effort("repo", "styles.css", source, SourceLanguage::Css)
}

fn symbol<'a>(items: &'a [SymbolItem], name: &str) -> &'a SymbolItem {
    items.iter().find(|item| item.name == name).expect(name)
}

#[test]
fn css_language_and_empty_files() -> Result<()> {
    assert_eq!(language_for_path("styles.CSS"), Some(SourceLanguage::Css));
    assert_eq!(SourceLanguage::Css.as_str(), "css");
    assert_eq!(language_for_path("styles.scss"), Some(SourceLanguage::Scss));
    for source in ["", " \r\n\t", "/* .fake { --fake: red; } */"] {
        assert!(symbols(source)?.is_empty());
        let ast = extract_ast_nodes_best_effort("styles.css", source, SourceLanguage::Css)?;
        assert_eq!(ast.nodes[0].kind, "stylesheet");
        assert!(!ast.nodes.iter().any(|node| node.kind == "ERROR"));
    }
    Ok(())
}

#[test]
fn selector_lists_keep_compounds_and_internal_commas() -> Result<()> {
    let source = r##"/* .fake {} */
button.primary:hover, #app > .card:is(.active, .selected), [data-label="a,b"]::before {
    color: red;
    content: ".not-a-selector {}";
    background: url("#not-an-id");
}
"##;
    let items = symbols(source)?;
    let names: BTreeSet<_> = items.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(
        names,
        BTreeSet::from([
            "button.primary:hover",
            "#app > .card:is(.active, .selected)",
            "[data-label=\"a,b\"]::before",
        ])
    );
    assert!(items.iter().all(|item| item.kind == "selector"));
    let ast = extract_ast_nodes_best_effort("styles.css", source, SourceLanguage::Css)?;
    assert!(!ast.nodes.iter().any(|node| node.kind == "ERROR"));
    assert_eq!(
        items
            .iter()
            .map(|item| &item.symbol_id)
            .collect::<BTreeSet<_>>()
            .len(),
        items.len()
    );
    Ok(())
}

#[test]
fn quoted_and_commented_braces_do_not_invent_definitions() -> Result<()> {
    let source = ".real { content: \"x { --phantom: red; } @keyframes fake { from { opacity: 0; } }\"; --actual: red; }\r\n.single { content: 'é \\\' { .fake {} }'; color: /* } { */ red; }";
    let items = symbols(source)?;
    assert_eq!(items.len(), 3, "{items:#?}");
    for (name, kind) in [
        (".real", "selector"),
        (".single", "selector"),
        ("--actual", "variable"),
    ] {
        assert_eq!(symbol(&items, name).kind, kind);
    }
    let ast = extract_ast_nodes_best_effort("styles.css", source, SourceLanguage::Css)?;
    assert!(
        !ast.nodes.iter().any(|node| node.kind == "ERROR"),
        "{:#?}",
        ast.nodes
    );
    let string = ast
        .nodes
        .iter()
        .find(|node| node.kind == "string_value")
        .unwrap();
    assert_eq!(
        (string.range.start_line, string.range.start_col),
        (1, source.find('"').unwrap() as u32 + 1)
    );
    Ok(())
}

#[test]
fn nested_rules_custom_properties_and_keyframes_are_definitions() -> Result<()> {
    let source = r#":root { --accent: red; color: var(--reference-only); }
@media (min-width: 20px) {
    .card { --accent: blue; &:hover { color: red; } }
}
@supports (display: grid) { #layout { display: grid; } }
@keyframes fade { from { opacity: 0; } to { opacity: 1; } }
@-webkit-keyframes spin { 0% { opacity: 0; } 100% { opacity: 1; } }
"#;
    let items = symbols(source)?;
    for name in [":root", ".card", "&:hover", "#layout"] {
        assert_eq!(symbol(&items, name).kind, "selector");
    }
    assert_eq!(
        items.iter().filter(|item| item.name == "--accent").count(),
        2
    );
    assert_eq!(symbol(&items, "--accent").kind, "variable");
    for name in ["fade", "spin"] {
        assert_eq!(symbol(&items, name).kind, "keyframes");
    }
    assert!(!items.iter().any(|item| matches!(
        item.name.as_str(),
        "--reference-only" | "opacity" | "from" | "to"
    )));
    let ast = extract_ast_nodes_best_effort("styles.css", source, SourceLanguage::Css)?;
    assert!(!ast.nodes.iter().any(|node| node.kind == "ERROR"));
    for kind in [
        "media_statement",
        "supports_statement",
        "keyframes_statement",
        "declaration",
    ] {
        assert!(ast.nodes.iter().any(|node| node.kind == kind), "{kind}");
    }
    Ok(())
}

#[test]
fn ast_and_symbols_preserve_utf8_crlf_ranges_and_parents() -> Result<()> {
    let source = "/* é😀 */ .café,\r\n#main { --accent: blue; }\r\n";
    let items = symbols(source)?;
    let selector = symbol(&items, ".café");
    let offset = source.find(".café").unwrap();
    assert_eq!(
        (selector.range.start_line, selector.range.start_col),
        (1, offset as u32 + 1)
    );
    assert_eq!(selector.range.end_col, (offset + ".café".len()) as u32 + 1);
    assert!(selector
        .symbol_id
        .starts_with(&format!("repo:styles.css#1:{}-", offset + 1)));
    assert_eq!(
        (
            symbol(&items, "#main").range.start_line,
            symbol(&items, "#main").range.start_col
        ),
        (2, 1)
    );
    let ast = extract_ast_nodes_best_effort("styles.css", source, SourceLanguage::Css)?;
    let class = ast
        .nodes
        .iter()
        .find(|node| node.kind == "class_selector")
        .unwrap();
    assert_eq!(
        (
            class.range.start_line,
            class.range.start_col,
            class.range.end_line,
            class.range.end_col
        ),
        (
            selector.range.start_line,
            selector.range.start_col,
            selector.range.end_line,
            selector.range.end_col
        )
    );
    assert!(!ast.truncated);
    assert_eq!(ast.total_nodes, ast.nodes.len());
    let ids: BTreeSet<_> = ast.nodes.iter().map(|node| node.id).collect();
    assert_eq!(ids.len(), ast.nodes.len());
    for node in &ast.nodes {
        if let Some(parent) = node.parent_id {
            assert!(ids.contains(&parent));
            assert!(parent < node.id);
        }
    }
    Ok(())
}

#[test]
fn malformed_css_retains_error_nodes_and_later_definitions() -> Result<()> {
    let source = ".valid { color: red; }\n}\n.after { --accent: blue; }";
    let ast = extract_ast_nodes_best_effort("styles.css", source, SourceLanguage::Css)?;
    assert!(ast.nodes.iter().any(|node| node.kind == "ERROR"));
    let items = symbols(source)?;
    assert_eq!(symbol(&items, ".valid").kind, "selector");
    assert_eq!(symbol(&items, ".after").kind, "selector");
    assert_eq!(symbol(&items, "--accent").kind, "variable");
    Ok(())
}

#[tokio::test]
async fn default_index_persists_searches_updates_and_deletes_css() -> Result<()> {
    let repo = tempfile::TempDir::new()?;
    let state = tempfile::TempDir::new()?;
    let path = repo.path().join("styles.css");
    std::fs::write(&path, ".initial { --accent: red; }")?;
    let config = IndexConfig::with_overrides(
        repo.path(),
        Some(state.path().to_path_buf()),
        Vec::new(),
        Vec::new(),
        true,
    )?;
    let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;
    indexer.reindex_all().await?;
    let stored = indexer
        .read_symbols("styles.css")?
        .expect("CSS indexed by default");
    assert_eq!(serde_json::to_value(&stored)?["outcome"]["status"], "ok");
    assert_eq!(symbol(&stored.symbols, ".initial").kind, "selector");
    let ast = indexer.read_ast("styles.css", 1000)?.expect("stored AST");
    assert_eq!(ast.language.as_deref(), Some("css"));
    assert_eq!(serde_json::to_value(&ast)?["outcome"]["status"], "ok");
    assert!(ast.nodes.iter().any(|node| node.kind == "declaration"));
    assert!(indexer
        .search_symbols("initial", 10, 10)?
        .iter()
        .any(|hit| hit.file == "styles.css"));
    assert!(indexer
        .search_ast_kinds(&["rule_set".to_string()], 10)?
        .iter()
        .any(|hit| hit.file == "styles.css"));
    let matches = indexer.query_ast(&AstQuery {
        kinds: vec!["declaration".to_string()],
        name: Some("--accent".to_string()),
        field: None,
        path_prefix: Some("styles.css".to_string()),
        mode: AstSearchMode::Any,
        limit: 10,
        sample_limit: 10,
    })?;
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].samples[0].name.as_deref(), Some("--accent"));
    let limited = indexer.read_ast("styles.css", 2)?.unwrap();
    assert_eq!(limited.nodes.len(), 2);
    assert!(limited.truncated);
    assert!(limited.total_nodes > 2);

    std::fs::write(&path, "#updated { color: blue; }")?;
    indexer.ingest_file(path.clone()).await?;
    let stored = indexer.read_symbols("styles.css")?.unwrap();
    assert_eq!(symbol(&stored.symbols, "#updated").kind, "selector");
    assert!(!stored
        .symbols
        .iter()
        .any(|item| item.name == ".initial" || item.name == "--accent"));
    assert!(indexer.search_symbols("initial", 10, 10)?.is_empty());
    assert!(!indexer
        .read_ast("styles.css", 1000)?
        .unwrap()
        .nodes
        .iter()
        .any(|node| node.kind == "class_selector"));
    std::fs::remove_file(&path)?;
    indexer.delete_file(path).await?;
    assert!(indexer.read_symbols("styles.css")?.is_none());
    assert!(indexer.read_ast("styles.css", 1000)?.is_none());
    Ok(())
}

#[test]
fn adding_css_parser_invalidates_pre_css_stores() -> Result<()> {
    let repo = tempfile::TempDir::new()?;
    let state = tempfile::TempDir::new()?;
    let store = SymbolsStore::new(repo.path(), state.path())?;
    let mut previous = store.parser_status()?.current_parser_versions;
    assert_eq!(previous["tree_sitter_css"], "0.23.2");
    previous.as_object_mut().unwrap().remove("tree_sitter_css");
    previous
        .as_object_mut()
        .unwrap()
        .remove("css_symbol_extractor");
    drop(store);
    let db = rusqlite::Connection::open(state.path().join("symbols.db"))?;
    db.execute(
        "UPDATE symbols_meta SET value = ?1 WHERE key = 'parser_versions'",
        [previous.to_string()],
    )?;
    drop(db);
    let store = SymbolsStore::new(repo.path(), state.path())?;
    let status = store.parser_status()?;
    assert!(status.requires_reindex);
    assert_eq!(
        status.symbols_invalidation_reason.as_deref(),
        Some("parser_versions_changed")
    );
    Ok(())
}
