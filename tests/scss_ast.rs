use anyhow::Result;
use docdexd::index::{IndexConfig, Indexer};
use docdexd::symbols::{
    build_ast_payload, extract_ast_nodes_best_effort, extract_symbols_best_effort,
    language_for_path, AstQuery, AstSearchMode, SourceLanguage, SymbolOutcome, SymbolOutcomeStatus,
    SymbolsStore,
};
use std::collections::BTreeSet;

const SCSS: &str = r#"@use "sass:map" as maps;
@forward "tokens" show $accent;
$accent: #056ef0;
$theme: (primary: $accent, spacing: (small: 2px));
@mixin themed($color: $accent) { color: $color; &:hover { color: $color; } }
@function double($value) { @return $value * 2; }
.shared { @include themed($accent); .child { margin: double(2px); } }
@each $name in primary, secondary { .button-#{$name} { color: $accent; } }
.text { content: "literal { --fake: red; } #{$accent}"; }
"#;

#[test]
fn scss_language_and_empty_files_have_an_ast() -> Result<()> {
    assert_eq!(language_for_path("theme.SCSS"), Some(SourceLanguage::Scss));
    assert_eq!(language_for_path("theme.css"), Some(SourceLanguage::Css));
    for source in ["", " \r\n\t", "// .fake {}\r\n/* .other {} */"] {
        let ast = extract_ast_nodes_best_effort("theme.scss", source, SourceLanguage::Scss)?;
        assert_eq!(ast.nodes[0].kind, "stylesheet");
        assert!(!ast.nodes.iter().any(|node| node.kind == "ERROR"));
        assert!(
            extract_symbols_best_effort("repo", "theme.scss", source, SourceLanguage::Scss)?
                .is_empty()
        );
    }
    Ok(())
}

#[test]
fn sass_constructs_and_names_preserve_literal_class_symbols() -> Result<()> {
    let ast = extract_ast_nodes_best_effort("theme.scss", SCSS, SourceLanguage::Scss)?;
    assert!(!ast.nodes.iter().any(|node| node.kind == "ERROR"));
    for kind in [
        "use_statement",
        "forward_statement",
        "map_value",
        "variable",
        "mixin_statement",
        "include_statement",
        "function_statement",
        "return_statement",
        "each_statement",
        "interpolation",
        "nesting_selector",
    ] {
        assert!(ast.nodes.iter().any(|node| node.kind == kind), "{kind}");
    }
    for (kind, name) in [
        ("mixin_statement", "themed"),
        ("include_statement", "themed"),
        ("function_statement", "double"),
        ("declaration", "$accent"),
        ("variable", "$accent"),
        ("rule_set", ".button-#{$name}"),
    ] {
        assert!(
            ast.nodes
                .iter()
                .any(|node| node.kind == kind && node.name.as_deref() == Some(name)),
            "{kind} {name}"
        );
    }
    let symbols = extract_symbols_best_effort("repo", "theme.scss", SCSS, SourceLanguage::Scss)?;
    assert!(symbols.iter().any(|item| item.name == "shared"));
    assert!(symbols
        .iter()
        .all(|item| item.kind == "scss_class_selector"));
    assert!(!symbols.iter().any(|item| matches!(
        item.name.as_str(),
        "button-" | "$accent" | "themed" | "double"
    )));
    let css = extract_ast_nodes_best_effort("theme.css", SCSS, SourceLanguage::Css)?;
    assert!(!css.nodes.iter().any(|node| matches!(
        node.kind.as_str(),
        "variable" | "mixin_statement" | "interpolation"
    )));
    Ok(())
}

#[test]
fn utf8_crlf_ranges_ids_parents_and_fields_remain_original() -> Result<()> {
    let source = "/* é😀 */ $accent: blue;\r\n@mixin themed($x) { color: $x; }\r\n.shared { @include themed($accent); }\r\n";
    let ast = extract_ast_nodes_best_effort("theme.scss", source, SourceLanguage::Scss)?;
    let declaration = ast
        .nodes
        .iter()
        .find(|node| node.kind == "declaration" && node.name.as_deref() == Some("$accent"))
        .unwrap();
    assert_eq!(
        (declaration.range.start_line, declaration.range.start_col),
        (1, source.find("$accent:").unwrap() as u32 + 1)
    );
    let mixin = ast
        .nodes
        .iter()
        .find(|node| node.kind == "mixin_statement")
        .unwrap();
    assert_eq!((mixin.range.start_line, mixin.range.start_col), (2, 1));
    assert!(ast.nodes.iter().any(|node| node.parent_id == Some(mixin.id)
        && node.field.as_deref() == Some("name")
        && node.name.as_deref() == Some("themed")));
    let ids: BTreeSet<_> = ast.nodes.iter().map(|node| node.id).collect();
    assert_eq!(ids.len(), ast.nodes.len());
    assert_eq!(ast.total_nodes, ast.nodes.len());
    assert!(!ast.truncated);
    assert_eq!(
        ast.nodes
            .iter()
            .filter(|node| node.parent_id.is_none())
            .count(),
        1
    );
    for node in &ast.nodes {
        if let Some(parent) = node.parent_id {
            assert!(ids.contains(&parent) && parent < node.id);
        }
    }
    Ok(())
}

#[test]
fn malformed_scss_keeps_errors_and_following_rules() -> Result<()> {
    let ast = extract_ast_nodes_best_effort(
        "theme.scss",
        ".good { color: red; }\n}\n.after { color: blue; }",
        SourceLanguage::Scss,
    )?;
    assert!(ast.nodes.iter().any(|node| node.kind == "ERROR"));
    assert!(ast
        .nodes
        .iter()
        .any(|node| node.kind == "rule_set" && node.name.as_deref() == Some(".after")));
    Ok(())
}

#[test]
fn large_scss_ast_is_bounded_with_valid_retained_parents() -> Result<()> {
    let source = ".shared { color: red; }\n".repeat(9000);
    let ast = extract_ast_nodes_best_effort("theme.scss", &source, SourceLanguage::Scss)?;
    assert!(ast.truncated);
    assert_eq!(ast.nodes.len(), 50_000);
    assert!(ast.total_nodes > ast.nodes.len());
    let ids: BTreeSet<_> = ast.nodes.iter().map(|node| node.id).collect();
    assert!(ast
        .nodes
        .iter()
        .all(|node| node.parent_id.is_none_or(|parent| ids.contains(&parent))));
    Ok(())
}

fn mixin_query() -> AstQuery {
    AstQuery {
        kinds: vec!["mixin_statement".to_string()],
        name: Some("themed".to_string()),
        field: None,
        path_prefix: Some("theme.scss".to_string()),
        mode: AstSearchMode::Any,
        limit: 10,
        sample_limit: 10,
    }
}

#[tokio::test]
async fn mixed_index_persists_queries_updates_and_deletes_scss_independently() -> Result<()> {
    let repo = tempfile::TempDir::new()?;
    let state = tempfile::TempDir::new()?;
    let scss_path = repo.path().join("theme.scss");
    std::fs::write(&scss_path, SCSS)?;
    std::fs::write(repo.path().join("theme.css"), ".shared { --accent: red; }")?;
    let config = IndexConfig::with_overrides(
        repo.path(),
        Some(state.path().to_path_buf()),
        Vec::new(),
        Vec::new(),
        true,
    )?;
    let indexer = Indexer::with_config(repo.path().to_path_buf(), config)?;
    indexer.reindex_all().await?;
    let ast = indexer
        .read_ast("theme.scss", 1000)?
        .expect("SCSS AST indexed by default");
    assert_eq!(ast.language.as_deref(), Some("scss"));
    assert!(matches!(
        ast.outcome.as_ref().unwrap().status,
        SymbolOutcomeStatus::Ok
    ));
    assert!(ast.nodes.iter().any(|node| node.kind == "mixin_statement"));
    assert_eq!(indexer.query_ast(&mixin_query())?.len(), 1);
    let limited = indexer.read_ast("theme.scss", 2)?.unwrap();
    assert!(limited.truncated && limited.total_nodes > 2);
    assert_eq!(limited.nodes.len(), 2);
    let css_before = serde_json::to_value(indexer.read_ast("theme.css", 1000)?.unwrap())?;
    assert_eq!(css_before["language"], "css");
    let css_symbols = indexer.read_symbols("theme.css")?.unwrap();
    let scss_symbols = indexer.read_symbols("theme.scss")?.unwrap();
    assert!(css_symbols
        .symbols
        .iter()
        .any(|item| item.name == ".shared" && item.kind == "selector"));
    assert!(scss_symbols
        .symbols
        .iter()
        .any(|item| item.name == "shared" && item.kind == "scss_class_selector"));
    let shared = indexer.search_symbols("shared", 10, 10)?;
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0].file, "theme.css");

    std::fs::write(&scss_path, "$spacing: 2px; .changed { margin: $spacing; }")?;
    indexer.ingest_file(scss_path.clone()).await?;
    assert!(indexer.query_ast(&mixin_query())?.is_empty());
    assert!(indexer
        .read_ast("theme.scss", 1000)?
        .unwrap()
        .nodes
        .iter()
        .any(|node| node.kind == "declaration" && node.name.as_deref() == Some("$spacing")));
    let updated = indexer.read_symbols("theme.scss")?.unwrap();
    assert!(updated.symbols.iter().any(|item| item.name == "changed"));
    assert!(!updated.symbols.iter().any(|item| item.name == "shared"));
    assert_eq!(
        serde_json::to_value(indexer.read_ast("theme.css", 1000)?.unwrap())?,
        css_before
    );
    std::fs::remove_file(&scss_path)?;
    indexer.delete_file(scss_path).await?;
    assert!(indexer.read_ast("theme.scss", 1000)?.is_none());
    assert!(indexer.read_symbols("theme.scss")?.is_none());
    assert_eq!(
        serde_json::to_value(indexer.read_ast("theme.css", 1000)?.unwrap())?,
        css_before
    );
    Ok(())
}

#[test]
fn new_scss_parser_invalidates_old_text_only_ast_records() -> Result<()> {
    let repo = tempfile::TempDir::new()?;
    let state = tempfile::TempDir::new()?;
    let store = SymbolsStore::new(repo.path(), state.path())?;
    let status = store.parser_status()?;
    let mut previous = status.current_parser_versions;
    assert_eq!(previous["tree_sitter_scss_modern"], "0.4.0-abi14");
    previous
        .as_object_mut()
        .unwrap()
        .remove("tree_sitter_scss_modern");
    previous
        .as_object_mut()
        .unwrap()
        .remove("scss_ast_extractor");
    store.upsert_ast(
        "legacy.scss",
        &build_ast_payload(
            &status.repo_id,
            "legacy.scss",
            Some("scss".to_string()),
            Vec::new(),
            0,
            false,
            SymbolOutcome {
                status: SymbolOutcomeStatus::Skipped,
                reason: Some("text_only".to_string()),
                error_summary: None,
            },
        ),
    )?;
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
    assert!(store.read_ast("legacy.scss", 1000)?.is_none());
    Ok(())
}
