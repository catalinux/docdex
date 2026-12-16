use anyhow::Result;
use docdexd::index::{IndexConfig, Indexer};
use docdexd::symbols::{
    build_ast_payload, extract_ast_nodes_best_effort, AstQuery, AstSearchMode, SourceLanguage,
    SymbolOutcome, SymbolOutcomeStatus, SymbolsStore,
};
use std::fs;
use tempfile::TempDir;

const MISSING_BRACE: &str = "export class Example {\r\n  value = 'été';\r\n";

#[test]
fn missing_tokens_are_explicit_with_expected_kind_and_zero_width_range() -> Result<()> {
    let ast =
        extract_ast_nodes_best_effort("missing.ts", MISSING_BRACE, SourceLanguage::TypeScript)?;
    assert!(!ast.truncated);
    assert!(!ast.nodes.iter().any(|node| node.kind == "ERROR"));
    let missing: Vec<_> = ast
        .nodes
        .iter()
        .filter(|node| node.kind == "MISSING")
        .collect();
    assert_eq!(missing.len(), 1);
    let token = missing[0];
    assert_eq!(token.name.as_deref(), Some("}"));
    assert_eq!(token.range.start_line, token.range.end_line);
    assert_eq!(token.range.start_col, token.range.end_col);
    assert!(ast
        .nodes
        .iter()
        .any(|node| Some(node.id) == token.parent_id));
    for source in ["".to_string(), format!("{MISSING_BRACE}}}")] {
        let valid = extract_ast_nodes_best_effort("valid.ts", &source, SourceLanguage::TypeScript)?;
        assert!(!valid
            .nodes
            .iter()
            .any(|node| matches!(node.kind.as_str(), "ERROR" | "MISSING")));
    }
    Ok(())
}

#[tokio::test]
async fn missing_tokens_persist_query_and_count_as_file_errors_until_fixed() -> Result<()> {
    let directory = TempDir::new()?;
    let repo = directory.path().join("repo");
    fs::create_dir_all(&repo)?;
    let path = repo.join("missing.ts");
    fs::write(&path, MISSING_BRACE)?;
    let config = IndexConfig::with_overrides(
        &repo,
        Some(directory.path().join("state")),
        vec![],
        vec![],
        true,
    )?;
    let indexer = Indexer::with_config(repo, config)?;
    indexer.reindex_all().await?;
    let ast = indexer.read_ast("missing.ts", 1000)?.unwrap();
    assert!(ast
        .nodes
        .iter()
        .any(|node| node.kind == "MISSING" && node.name.as_deref() == Some("}")));
    let report = indexer.stats_with_extensions()?;
    assert_eq!(report.structural_status, "available");
    let entry = &report.by_extension[".ts"];
    assert_eq!(entry.indexed_files, 1);
    assert_eq!(entry.ast.ok, 1);
    assert_eq!(entry.ast.with_data, 1);
    assert_eq!(entry.ast_error_files, 0);
    assert_eq!(entry.ast_missing_files, 1);
    assert_eq!(entry.files_with_errors, 1);

    let store = SymbolsStore::new(indexer.repo_root(), indexer.state_dir())?;
    let result = store.query_ast(&AstQuery {
        kinds: vec!["MISSING".to_string()],
        name: None,
        field: None,
        path_prefix: None,
        mode: AstSearchMode::Any,
        limit: 10,
        sample_limit: 10,
    })?;
    assert_eq!(result.len(), 1);
    // Seed both stored diagnostic kinds to test the per-file union without
    // depending on a particular grammar's recovery choice for a second error.
    let mut both = ast.clone();
    let mut error = both
        .nodes
        .iter()
        .find(|node| node.kind == "MISSING")
        .unwrap()
        .clone();
    error.id = both.nodes.iter().map(|node| node.id).max().unwrap() + 1;
    error.kind = "ERROR".to_string();
    error.name = None;
    both.nodes.push(error);
    both.total_nodes += 1;
    store.upsert_ast("missing.ts", &both)?;
    let combined = indexer.stats_with_extensions()?;
    assert_eq!(combined.by_extension[".ts"].ast_error_files, 1);
    assert_eq!(combined.by_extension[".ts"].ast_missing_files, 1);
    assert_eq!(combined.by_extension[".ts"].files_with_errors, 1);
    fs::write(&path, format!("{MISSING_BRACE}}}"))?;
    indexer.ingest_file(path).await?;
    let fixed = indexer.stats_with_extensions()?;
    assert_eq!(fixed.by_extension[".ts"].ast_missing_files, 0);
    assert_eq!(fixed.by_extension[".ts"].files_with_errors, 0);
    Ok(())
}

#[test]
fn pre_missing_extractor_metadata_requires_reindexing() -> Result<()> {
    let repo = TempDir::new()?;
    let state = TempDir::new()?;
    let store = SymbolsStore::new(repo.path(), state.path())?;
    let ast =
        extract_ast_nodes_best_effort("missing.ts", MISSING_BRACE, SourceLanguage::TypeScript)?;
    let payload = build_ast_payload(
        store.repo_id(),
        "missing.ts",
        Some("typescript".to_string()),
        ast.nodes,
        ast.total_nodes,
        ast.truncated,
        SymbolOutcome {
            status: SymbolOutcomeStatus::Ok,
            reason: None,
            error_summary: None,
        },
    );
    store.upsert_ast("missing.ts", &payload)?;
    let mut previous = store.parser_status()?.current_parser_versions;
    assert!(previous
        .as_object_mut()
        .unwrap()
        .remove("ast_missing_node_extractor")
        .is_some());
    let conn = rusqlite::Connection::open(state.path().join("symbols.db"))?;
    conn.execute(
        "UPDATE symbols_meta SET value=?1 WHERE key='parser_versions'",
        [previous.to_string()],
    )?;
    drop(conn);
    drop(store);
    let reopened = SymbolsStore::new(repo.path(), state.path())?;
    assert!(reopened.requires_reindex()?);
    assert!(reopened.read_ast("missing.ts", 1000)?.is_none());
    Ok(())
}
