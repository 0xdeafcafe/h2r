//! Read-only SQL over the graph database (`h2 graph build`) through the
//! `sqlite3` tool, as `h2 graph` does (crates/apps/cli/src/graph/model.rs):
//! no SQLite crate.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// The default database: `~/Library/Caches/h2recomp/graph/h2.db`.
pub fn default_db() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    home.join("Library/Caches/h2recomp/graph/h2.db")
}

/// Run `sql` against `db` read-only; one JSON object per row.
pub fn query(db: &Path, sql: &str) -> Result<Vec<serde_json::Map<String, Value>>> {
    let out = Command::new("sqlite3")
        .arg("-readonly")
        .arg("-json")
        .arg(db)
        .arg(sql)
        .output()
        .context("running sqlite3 (it ships with macOS; install it elsewhere)")?;
    if !out.status.success() {
        bail!("sqlite3 failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    if out.stdout.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(Vec::new());
    }
    let v: Value = serde_json::from_slice(&out.stdout).context("parsing sqlite3 -json output")?;
    Ok(v.as_array()
        .map(|a| a.iter().filter_map(|r| r.as_object().cloned()).collect())
        .unwrap_or_default())
}
