//! Explicit offline migration. Do not load default config or spawn a daemon.
use crate::state_layout::migration::{self, Phase};
use anyhow::{Context, Result};
use serde_json::json;
use std::path::Path;

pub(super) fn run(job: &Path, source: Option<&Path>, rollback: bool) -> Result<()> {
    let job = job
        .canonicalize()
        .context("open existing private migration directory")?;
    let phase = if rollback {
        migration::rollback(&job)?;
        Phase::Restored
    } else {
        let source = source.context("missing offline source")?;
        loop {
            let phase = migration::advance(source, &job)?;
            if matches!(phase, Phase::Active | Phase::Restored) {
                break phase;
            }
        }
    };
    let bundle = migration::active_bundle(&job)?;
    let home = bundle.parent().context("missing daemon home")?;
    println!(
        "{}",
        json!({
            "phase": phase,
            "journal": job.join("journal.json"),
            "daemon_env": {
                "HOME": home, "USERPROFILE": home,
                "DOCDEX_STATE_DIR": bundle.join("state"),
                "DOCDEX_CONFIG_PATH": bundle.join("config.toml")
            }
        })
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::cli::{should_ensure_daemon, Cli, Command};
    use clap::Parser;

    #[test]
    fn migrate_state_requires_explicit_inputs_and_stays_offline() {
        let args = ["docdexd", "migrate-state", "--job", "job"];
        assert!(Cli::try_parse_from(args).is_err());
        for flags in [vec!["--rollback"], vec!["--source", "frozen"]] {
            let parsed = Cli::try_parse_from(args.into_iter().chain(flags)).unwrap();
            assert!(matches!(parsed.command, Command::MigrateState { .. }));
            assert!(!should_ensure_daemon(&parsed.command));
        }
        assert!(
            Cli::try_parse_from(args.into_iter().chain(["--rollback", "--source", "frozen"]))
                .is_err()
        );
    }
}
