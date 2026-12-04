use docdexd::index::{IndexConfig, Indexer};
use std::fs;
use tempfile::TempDir;

#[tokio::test]
async fn shared_state_stats_include_the_index_and_symbol_database() -> anyhow::Result<()> {
    let directory = TempDir::new()?;
    let repo = directory.path().join("repo");
    fs::create_dir_all(&repo)?;
    fs::write(repo.join("example.ts"), "export function example() {}")?;
    let config = IndexConfig::with_overrides(
        &repo,
        Some(directory.path().join("state")),
        vec![],
        vec![],
        true,
    )?;
    let indexer = Indexer::with_config(repo, config)?;
    indexer.reindex_all().await?;
    let stats = indexer.stats()?;
    assert_eq!(stats.num_docs, 1);
    assert!(stats.index_size_bytes > 0);
    assert!(stats.symbols_size_bytes > 0);
    assert!(stats.repo_state_size_bytes >= stats.index_size_bytes + stats.symbols_size_bytes);
    Ok(())
}
