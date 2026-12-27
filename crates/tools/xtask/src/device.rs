//! `cargo xtask device`: hands over to `h2-device`
//! (`crates/apps/device-play/src/bin/h2-device.rs`). It has the game's own
//! readers behind it, which the test runner would otherwise wait for.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};

pub fn run(root: &Path, args: &[String]) -> Result<i32> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .args(["run", "-q", "-p", "device-play", "--bin", "h2-device", "--"])
        .args(args)
        .current_dir(root)
        .status()
        .context("starting cargo")?;
    // Ended by a signal: Ctrl-C while it follows a game.
    Ok(status.code().unwrap_or(130))
}
