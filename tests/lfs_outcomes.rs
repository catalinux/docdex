use anyhow::Result;
use docdexd::index::{IndexConfig, Indexer, StatsOptions};
use docdexd::symbols::{SymbolOutcomeStatus, SymbolsStore};
use std::fs;
use tempfile::TempDir;

fn pointer() -> String {
    format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 1250\n",
        "ab".repeat(32)
    )
}

fn fixture() -> Result<(TempDir, Indexer)> {
    let directory = TempDir::new()?;
    let repo = directory.path().join("repo");
    fs::create_dir_all(&repo)?;
    let config = IndexConfig::with_overrides(
        &repo,
        Some(directory.path().join("state")),
        vec![],
        vec![],
        true,
    )?;
    Ok((directory, Indexer::with_config(repo, config)?))
}

fn assert_pointer(indexer: &Indexer, path: &str, extension: &str) -> Result<()> {
    let report = indexer.stats_with_options(StatsOptions {
        check_worktree: true,
        ..StatsOptions::default()
    })?;
    assert_eq!(report.structural_status, "available");
    assert!(!report.generation.partial);
    assert_eq!(report.freshness.requires_reindex_files, 0);
    assert_eq!(report.freshness.source_matching_files, 1);
    assert_eq!(report.diagnostics.total_files, Some(0));
    let coverage = &report.by_extension[extension];
    assert_eq!(coverage.ast.skipped, 1);
    assert_eq!(coverage.symbols.skipped, 1);
    assert_eq!(coverage.ast.skipped_reasons["lfs_pointer"], 1);
    assert_eq!(coverage.symbols.skipped_reasons["lfs_pointer"], 1);
    assert_eq!(coverage.ast.missing, 0);
    assert_eq!(coverage.symbols.missing, 0);
    assert_eq!(coverage.ast.with_data, 0);
    assert_eq!(coverage.symbols.with_data, 0);
    let ast = indexer
        .read_ast(path, 1000)?
        .expect("explicit skipped AST outcome");
    assert!(ast.nodes.is_empty());
    assert!(matches!(
        ast.outcome.as_ref().map(|o| &o.status),
        Some(SymbolOutcomeStatus::Skipped)
    ));
    assert_eq!(ast.outcome.unwrap().reason.as_deref(), Some("lfs_pointer"));
    let symbols = indexer
        .read_symbols(path)?
        .expect("explicit skipped symbols outcome");
    assert!(symbols.symbols.is_empty());
    assert!(matches!(
        symbols.outcome.as_ref().map(|o| &o.status),
        Some(SymbolOutcomeStatus::Skipped)
    ));
    assert_eq!(
        symbols.outcome.unwrap().reason.as_deref(),
        Some("lfs_pointer")
    );
    Ok(())
}

#[tokio::test]
async fn unchanged_lfs_pointer_does_not_request_repeated_reindexing() -> Result<()> {
    let (directory, indexer) = fixture()?;
    let path = directory.path().join("repo/pointer.md");
    fs::write(&path, pointer())?;
    for _ in 0..2 {
        indexer.reindex_all().await?;
        assert_pointer(&indexer, "pointer.md", ".md")?;
    }
    indexer.ingest_file(path.clone()).await?;
    assert_pointer(&indexer, "pointer.md", ".md")?;
    let canonical = path.canonicalize()?;
    fs::remove_file(path)?;
    indexer.delete_file(canonical).await?;
    assert_eq!(indexer.stats_with_extensions()?.stats.num_docs, 0);
    let store = SymbolsStore::new(indexer.repo_root(), indexer.state_dir())?;
    assert!(store.read_ast("pointer.md", 1000)?.is_none());
    assert!(store.read_symbols("pointer.md")?.is_none());
    Ok(())
}

#[tokio::test]
async fn incremental_pointer_and_hydration_transitions_replace_structural_records() -> Result<()> {
    let (directory, indexer) = fixture()?;
    let path = directory.path().join("repo/example.ts");
    fs::write(&path, "export function original() {}")?;
    indexer.reindex_all().await?;
    assert!(!indexer.search_symbols("original", 10, 10)?.is_empty());
    assert!(!indexer
        .read_ast("example.ts", 1000)?
        .unwrap()
        .nodes
        .is_empty());
    fs::write(&path, pointer())?;
    indexer.ingest_file(path.clone()).await?;
    assert_pointer(&indexer, "example.ts", ".ts")?;
    assert!(indexer.search_symbols("original", 10, 10)?.is_empty());
    fs::write(&path, "export function hydrated() {}")?;
    indexer.ingest_file(path).await?;
    let report = indexer.stats_with_options(StatsOptions {
        check_worktree: true,
        ..StatsOptions::default()
    })?;
    assert_eq!(report.freshness.requires_reindex_files, 0);
    assert_eq!(report.freshness.current_ast_files, 1);
    assert_eq!(report.freshness.current_symbol_files, 1);
    assert_eq!(report.by_extension[".ts"].ast.ok, 1);
    assert_eq!(report.by_extension[".ts"].symbols.ok, 1);
    assert!(report.by_extension[".ts"].ast.skipped_reasons.is_empty());
    assert!(report.by_extension[".ts"]
        .symbols
        .skipped_reasons
        .is_empty());
    assert!(!indexer.search_symbols("hydrated", 10, 10)?.is_empty());
    Ok(())
}

#[test]
fn old_pointer_outcome_metadata_requires_one_rebuild() -> Result<()> {
    let repo = TempDir::new()?;
    let state = TempDir::new()?;
    let store = SymbolsStore::new(repo.path(), state.path())?;
    let mut previous = store.parser_status()?.current_parser_versions;
    assert!(previous
        .as_object_mut()
        .unwrap()
        .remove("lfs_pointer_outcome_extractor")
        .is_some());
    let conn = rusqlite::Connection::open(state.path().join("symbols.db"))?;
    conn.execute(
        "UPDATE symbols_meta SET value=?1 WHERE key='parser_versions'",
        [previous.to_string()],
    )?;
    drop(conn);
    drop(store);
    assert!(SymbolsStore::new(repo.path(), state.path())?.requires_reindex()?);
    Ok(())
}
