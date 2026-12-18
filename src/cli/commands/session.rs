use crate::cli::SessionCommand;
use crate::conversations::session::{replay, ReplayOptions};
use anyhow::{bail, Result};
use std::io::Write;

pub(crate) fn run(command: SessionCommand) -> Result<()> {
    let SessionCommand::Replay {
        input,
        include_guardian,
        include_inherited,
        stats_only,
        format: _,
        strict,
    } = command;
    let report = replay(
        &input,
        ReplayOptions {
            include_guardian,
            include_inherited,
            stats_only,
        },
    )?;
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    serde_json::to_writer_pretty(&mut output, &report)?;
    writeln!(output)?;
    if strict && report.has_errors() {
        bail!("session replay reported structural errors; see diagnostic codes");
    }
    Ok(())
}
