use docdexd::index::{IndexConfig, Indexer};
use std::fs;
use tempfile::TempDir;

fn fixture() -> anyhow::Result<(TempDir, Indexer)> {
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

fn assert_partitions(report: &docdexd::index::IndexExtensionStats) {
    assert_eq!(
        report.stats.num_docs,
        report
            .by_extension
            .values()
            .map(|e| e.indexed_files)
            .sum::<u64>()
    );
    for extension in report.by_extension.values() {
        for lane in [&extension.ast, &extension.symbols] {
            assert_eq!(
                extension.indexed_files,
                lane.ok + lane.failed + lane.skipped + lane.missing
            );
            assert!(lane.with_data <= extension.indexed_files);
        }
    }
}

#[tokio::test]
async fn extension_coverage_separates_css_scss_empty_failed_and_skipped() -> anyhow::Result<()> {
    let (directory, indexer) = fixture()?;
    let repo = directory.path().join("repo");
    for (name, source) in [
        ("a.ts", "export function a() {}"),
        ("empty.TS", ""),
        ("theme.css", ".button { color: red; }"),
        ("theme.scss", "$color: red; .button { color: $color; }"),
        ("README.md", "# Heading\n"),
        ("notes.txt", "plain text"),
        ("template.vue", "<template><p>Hello</p></template>"),
        ("failed.vue", "<script lang=\"coffee\">value = 1</script>"),
        ("broken.rs", "fn broken( { ???"),
    ] {
        fs::write(repo.join(name), source)?;
    }
    indexer.reindex_all().await?;
    let report = indexer.stats_with_extensions()?;
    assert_partitions(&report);
    assert_eq!(report.structural_status, "available");
    assert_eq!(report.stats.num_docs, 9);
    let ts = &report.by_extension[".ts"];
    assert_eq!(ts.indexed_files, 2);
    assert_eq!(ts.ast.ok, 2);
    assert_eq!(ts.ast.with_data, 2);
    assert_eq!(ts.symbols.ok, 2);
    assert_eq!(ts.symbols.with_data, 1);
    for ext in [".css", ".scss"] {
        let entry = &report.by_extension[ext];
        assert_eq!(entry.indexed_files, 1);
        assert_eq!(entry.ast.with_data, 1);
        assert_eq!(entry.symbols.with_data, 1);
        assert_eq!(entry.files_with_errors, 0);
    }
    let md = &report.by_extension[".md"];
    assert_eq!(md.ast.skipped, 1);
    assert_eq!(md.symbols.with_data, 1);
    assert_eq!(md.files_with_skipped_extraction, 1);
    let txt = &report.by_extension[".txt"];
    assert_eq!(txt.ast.skipped, 1);
    assert_eq!(txt.symbols.skipped, 1);
    assert_eq!(txt.files_with_skipped_extraction, 1);
    let vue = &report.by_extension[".vue"];
    assert_eq!(vue.ast.ok, 1);
    assert_eq!(vue.ast.with_data, 0);
    assert_eq!(vue.symbols.ok, 1);
    assert_eq!(vue.ast.failed, 1);
    assert_eq!(vue.symbols.failed, 1);
    assert_eq!(vue.files_with_errors, 1);
    let rust = &report.by_extension[".rs"];
    assert_eq!(rust.ast.ok, 1);
    assert_eq!(rust.ast_error_files, 1);
    assert_eq!(rust.files_with_errors, 1);
    Ok(())
}

#[tokio::test]
async fn table_rows_updates_and_deletes_count_only_live_files() -> anyhow::Result<()> {
    let (directory, indexer) = fixture()?;
    let repo = directory.path().join("repo");
    fs::write(repo.join("data.csv"), "name,value\na,1\nb,2\nc,3\n")?;
    fs::write(repo.join("data.tsv"), "name\tvalue\na\t1\nb\t2\n")?;
    fs::write(repo.join("before.ts"), "export const value = 1;")?;
    indexer.reindex_all().await?;
    let report = indexer.stats_with_extensions()?;
    assert_partitions(&report);
    assert_eq!(report.stats.num_docs, 3);
    assert_eq!(report.by_extension[".csv"].indexed_files, 1);
    assert_eq!(report.by_extension[".tsv"].indexed_files, 1);
    fs::write(repo.join("data.csv"), "name,value\na,1\n")?;
    indexer.ingest_file(repo.join("data.csv")).await?;
    let before = repo.join("before.ts").canonicalize()?;
    fs::remove_file(repo.join("before.ts"))?;
    indexer.delete_file(before).await?;
    fs::write(repo.join("after.scss"), ".after { color: red; }")?;
    indexer.ingest_file(repo.join("after.scss")).await?;
    let report = indexer.stats_with_extensions()?;
    assert_partitions(&report);
    assert_eq!(report.stats.num_docs, 3);
    assert!(!report.by_extension.contains_key(".ts"));
    assert_eq!(report.by_extension[".csv"].indexed_files, 1);
    assert_eq!(report.by_extension[".scss"].indexed_files, 1);
    Ok(())
}

#[tokio::test]
async fn missing_or_stale_metadata_is_not_reported_as_skipped_or_successful() -> anyhow::Result<()>
{
    let (directory, indexer) = fixture()?;
    let repo = directory.path().join("repo");
    fs::write(repo.join("example.ts"), "export const value = 1;")?;
    indexer.reindex_all().await?;
    let store = docdexd::symbols::SymbolsStore::new(&repo, indexer.state_dir())?;
    store.delete_symbols("example.ts")?;
    let report = indexer.stats_with_extensions()?;
    assert_partitions(&report);
    assert_eq!(report.by_extension[".ts"].ast.missing, 1);
    assert_eq!(report.by_extension[".ts"].symbols.missing, 1);
    assert_eq!(report.by_extension[".ts"].files_with_skipped_extraction, 0);
    // Orphan records cannot add files or extensions to lexical coverage.
    let payload = docdexd::symbols::build_symbols_payload(
        store.repo_id(),
        "orphan.py",
        vec![],
        docdexd::symbols::SymbolOutcome {
            status: docdexd::symbols::SymbolOutcomeStatus::Ok,
            reason: None,
            error_summary: None,
        },
    );
    store.upsert_symbols("orphan.py", &payload)?;
    assert!(!indexer
        .stats_with_extensions()?
        .by_extension
        .contains_key(".py"));
    fs::write(repo.join("example.ts"), "export const value = 2;")?;
    indexer.ingest_file(repo.join("example.ts")).await?;
    assert_eq!(
        indexer.stats_with_extensions()?.by_extension[".ts"]
            .ast
            .with_data,
        1
    );
    fs::write(indexer.state_dir().join("index.pending"), "")?;
    let partial = indexer.stats_with_extensions()?;
    assert_partitions(&partial);
    assert!(partial.generation.partial);
    assert_eq!(partial.structural_status, "partial");
    assert_eq!(partial.by_extension[".ts"].ast.with_data, 0);
    assert_eq!(partial.by_extension[".ts"].ast.missing, 1);
    fs::remove_file(indexer.state_dir().join("index.pending"))?;
    let db = indexer.state_dir().parent().unwrap().join("symbols.db");
    let conn = rusqlite::Connection::open(db)?;
    conn.execute(
        "INSERT OR REPLACE INTO symbols_meta(key,value) VALUES ('symbols_reindex_required','true')",
        [],
    )?;
    let stale = indexer.stats_with_extensions()?;
    assert_eq!(stale.structural_status, "reindex_required");
    assert_eq!(stale.by_extension[".ts"].ast.missing, 1);
    assert_eq!(stale.by_extension[".ts"].symbols.with_data, 0);
    conn.execute(
        "DELETE FROM symbols_meta WHERE key='symbols_reindex_required'",
        [],
    )?;
    conn.execute(
        "UPDATE symbols_meta SET value='{}' WHERE key='parser_versions'",
        [],
    )?;
    assert_eq!(
        indexer.stats_with_extensions()?.structural_status,
        "reindex_required"
    );
    Ok(())
}

#[tokio::test]
async fn empty_index_has_empty_coverage() -> anyhow::Result<()> {
    let (_directory, indexer) = fixture()?;
    indexer.reindex_all().await?;
    let report = indexer.stats_with_extensions()?;
    assert_partitions(&report);
    assert!(report.by_extension.is_empty());
    Ok(())
}

#[tokio::test]
async fn stats_reader_observes_a_real_concurrent_writer_and_completed_publication(
) -> anyhow::Result<()> {
    use std::time::Duration;

    let (directory, writer) = fixture()?;
    let repo = directory.path().join("repo");
    fs::write(repo.join("base.css"), ".base { color: red; }")?;
    writer.reindex_all().await?;
    // Independent reader/connection, as used when MCP shares an HTTP writer's index.
    let reader = Indexer::with_config_read_only(repo.clone(), writer.config().clone())?;
    let before = reader.stats_with_extensions()?;
    assert_partitions(&before);
    assert!(!before.generation.partial);
    assert_eq!(before.structural_status, "available");
    assert_eq!(before.stats.num_docs, 1);
    assert_eq!(before.by_extension[".css"].ast.with_data, 1);

    let path = repo.join("added.scss");
    fs::write(&path, "$color: blue; .added { color: $color; }")?;
    // Hold a real write reservation so ingestion cannot finish before the reader
    // observes it. WAL readers can still read the last committed metadata.
    let database = writer.state_dir().parent().unwrap().join("symbols.db");
    let mut blocker = rusqlite::Connection::open(database)?;
    let reservation =
        blocker.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let pending = writer.state_dir().join("index.pending");
    let publication = tokio::spawn(async move { writer.ingest_file(path).await });
    tokio::time::timeout(Duration::from_secs(2), async {
        while !pending.exists() {
            anyhow::ensure!(
                !publication.is_finished(),
                "writer finished before starting publication"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        anyhow::Ok(())
    })
    .await??;

    // The marker is created by ingest_file, never fabricated by the test.
    assert!(!publication.is_finished());
    let during = reader.stats_with_extensions()?;
    assert!(!publication.is_finished());
    assert_partitions(&during);
    assert_eq!(during.generation.id, before.generation.id);
    assert!(during.generation.partial);
    assert_eq!(during.structural_status, "partial");
    assert_eq!(during.stats.num_docs, 1);
    assert!(!during.by_extension.contains_key(".scss"));
    let css = &during.by_extension[".css"];
    assert_eq!(css.ast.missing, 1);
    assert_eq!(css.symbols.missing, 1);
    assert_eq!(css.ast.with_data, 0);
    assert_eq!(css.symbols.with_data, 0);
    assert_eq!(css.files_with_errors, 0);
    assert_eq!(css.files_with_skipped_extraction, 0);

    // Drop rolls back the reservation on failure too, so no writer is left locked.
    drop(reservation);
    let decision = tokio::time::timeout(Duration::from_secs(10), publication).await???;
    assert!(decision.should_index());
    assert!(!pending.exists());
    let after = reader.stats_with_extensions()?;
    assert_partitions(&after);
    assert_ne!(after.generation.id, before.generation.id);
    assert!(!after.generation.partial);
    assert_eq!(after.structural_status, "available");
    assert_eq!(after.stats.num_docs, 2);
    for extension in [".css", ".scss"] {
        let entry = &after.by_extension[extension];
        assert_eq!(entry.indexed_files, 1);
        assert_eq!(entry.ast.ok, 1);
        assert_eq!(entry.ast.with_data, 1);
        assert_eq!(entry.symbols.ok, 1);
        assert_eq!(entry.symbols.with_data, 1);
        assert_eq!(entry.ast.missing, 0);
        assert_eq!(entry.symbols.missing, 0);
        assert_eq!(entry.files_with_errors, 0);
    }
    Ok(())
}

#[tokio::test]
async fn unreadable_metadata_retains_lexical_counts_as_unknown() -> anyhow::Result<()> {
    let (directory, indexer) = fixture()?;
    fs::write(
        directory.path().join("repo/example.ts"),
        "export const value = 1;",
    )?;
    indexer.reindex_all().await?;
    let conn =
        rusqlite::Connection::open(indexer.state_dir().parent().unwrap().join("symbols.db"))?;
    conn.execute("DROP TABLE ast_files", [])?;
    let report = indexer.stats_with_extensions()?;
    assert_partitions(&report);
    assert_eq!(report.structural_status, "unavailable");
    assert_eq!(report.by_extension[".ts"].indexed_files, 1);
    assert_eq!(report.by_extension[".ts"].symbols.missing, 1);
    assert_eq!(report.by_extension[".ts"].symbols.with_data, 0);
    Ok(())
}

#[tokio::test]
async fn encrypted_coverage_never_opens_a_plaintext_structural_store() -> anyhow::Result<()> {
    use docdexd::repo_encryption::{RepoEncryptionConfig, RepoEncryptionMode};
    let directory = TempDir::new()?;
    let repo = directory.path().join("repo");
    fs::create_dir_all(&repo)?;
    fs::write(repo.join("example.ts"), "export const value = 1;")?;
    // A dedicated env name avoids changing the user's or other tests' encryption key.
    let key_env = "DOCDEX_STATS_TEST_ENCRYPTION_KEY";
    std::env::set_var(key_env, "01234567890123456789012345678901");
    let config = IndexConfig::with_overrides(
        &repo,
        Some(directory.path().join("state")),
        vec![],
        vec![],
        true,
    )?
    .with_repo_encryption(RepoEncryptionConfig {
        encryption_mode: RepoEncryptionMode::ApplicationManagedEncryption,
        key_env: Some(key_env.to_string()),
        ..RepoEncryptionConfig::default()
    });
    let indexer = Indexer::with_config(repo, config)?;
    indexer.reindex_all().await?;
    std::env::remove_var(key_env);
    let database = indexer.state_dir().parent().unwrap().join("symbols.db");
    assert!(!database.exists());
    let report = indexer.stats_with_extensions()?;
    assert_partitions(&report);
    assert_eq!(report.structural_status, "disabled_encrypted");
    assert_eq!(report.by_extension[".ts"].ast.missing, 1);
    assert_eq!(report.by_extension[".ts"].symbols.with_data, 0);
    assert!(!database.exists());
    Ok(())
}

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
