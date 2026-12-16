use super::*;

/// Last completed full indexing attempt, including synchronous CLI rebuilds.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct IndexingRun {
    pub schema_version: u32,
    pub repository: String,
    pub status: String,
    pub started_at_epoch_ms: u128,
    pub finished_at_epoch_ms: u128,
    pub duration_ms: u128,
    pub processed_files: u64,
    pub error: Option<String>,
}

impl Indexer {
    pub(super) fn record_indexing_run(
        &self,
        started_at_epoch_ms: u128,
        duration_ms: u128,
        processed_files: u64,
        result: &Result<()>,
    ) {
        let run = IndexingRun {
            schema_version: 1,
            repository: self.generation.lock().repository.clone(),
            status: if result.is_ok() {
                "completed"
            } else {
                "failed"
            }
            .to_string(),
            started_at_epoch_ms,
            finished_at_epoch_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            duration_ms,
            processed_files,
            error: result.as_ref().err().map(|error| {
                if self.config.repo_encryption().is_enabled() {
                    "indexing failed; see local daemon logs".to_string()
                } else {
                    error.to_string().chars().take(512).collect()
                }
            }),
        };
        let persist = || -> Result<()> {
            let mut file = tempfile::NamedTempFile::new_in(self.state_dir())?;
            serde_json::to_writer(&mut file, &run)?;
            file.as_file().sync_all()?;
            file.persist(self.state_dir().join("last_indexing.json"))?;
            Ok(())
        };
        if let Err(error) = persist() {
            tracing::warn!(%error, "could not persist indexing telemetry");
        }
    }

    pub(super) fn last_indexing_run(&self) -> Option<IndexingRun> {
        let mut raw = Vec::new();
        File::open(self.state_dir().join("last_indexing.json"))
            .ok()?
            .take(4097)
            .read_to_end(&mut raw)
            .ok()?;
        if raw.len() > 4096 {
            return None;
        }
        let run: IndexingRun = serde_json::from_slice(&raw).ok()?;
        (run.schema_version == 1 && run.repository == self.generation.lock().repository)
            .then_some(run)
    }
}
