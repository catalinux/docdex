use super::*;
use crate::orchestrator::budget::Counter;

impl McpServer {
    pub(super) async fn handle_task_context(&self, args: TaskContextArgs) -> Result<Value> {
        let project_root = self.resolve_project_root_arg(args.project_root, args.repo_path)?;
        self.ensure_project_root(project_root.as_deref())?;
        if self.repo_encryption.is_enabled() {
            return Err(AppError::new(
                crate::error::ERR_REPO_ENCRYPTION_UNSUPPORTED,
                "task context requires verified plaintext source",
            )
            .into());
        }
        if args.task.trim().is_empty()
            || args.task.chars().nth(4096).is_some()
            || !(1..=16384).contains(&args.token_budget)
        {
            return Err(AppError::new(ERR_INVALID_ARGUMENT, "invalid task or budget").into());
        }
        let counter = match (args.counter.as_deref(), args.strict) {
            (Some("utf8_bytes"), _) | (None, false) => Counter::Utf8Bytes,
            (Some("unicode_scalars"), _) => Counter::UnicodeScalars,
            (Some("cl100k_base"), _) => Counter::Cl100kBase,
            (Some("o200k_base"), _) => Counter::O200kBase,
            _ => {
                return Err(
                    AppError::new("unsupported_counter", "unsupported or missing counter").into(),
                )
            }
        };
        self.ensure_index_ready().await?;
        let index = Arc::clone(&self.indexer);
        tokio::task::spawn_blocking(move || {
            crate::orchestrator::task_context::assemble(
                &index,
                &args.task,
                &args.changed_files,
                args.include_instructions,
                args.token_budget,
                counter,
            )
        })
        .await
        .context("task context assembly aborted")?
    }
}
