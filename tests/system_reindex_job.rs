use docdexd::index::{IndexConfig, Indexer};
use std::{fs, time::Duration};
use tempfile::TempDir;

#[tokio::test]
async fn reindex_jobs_coalesce_report_progress_and_can_be_restarted() -> anyhow::Result<()> {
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
    let first = indexer.start_reindex_job()?;
    let repeated = indexer.start_reindex_job()?;
    assert_eq!(first.operation_id, repeated.operation_id);
    assert_eq!(first.status, "queued");
    for expected in [first.operation_id.clone(), String::new()] {
        let operation = if expected.is_empty() {
            let next = indexer.start_reindex_job()?;
            assert_ne!(next.operation_id, first.operation_id);
            next.operation_id
        } else {
            expected
        };
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                let job = indexer.reindex_job_status().unwrap();
                assert_eq!(job.operation_id, operation);
                assert_ne!(job.status, "failed", "{:?}", job.error);
                if job.status == "completed" {
                    assert_eq!(job.processed_files, 1);
                    assert!(job.finished_at_epoch_ms.is_some());
                    assert!(job.error.is_none());
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await?;
    }
    assert_eq!(indexer.stats()?.num_docs, 1);
    Ok(())
}
