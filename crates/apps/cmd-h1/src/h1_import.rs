//! The automatic Halo 1 import: `h2 play`, `h2 run`, `h2 serve` and
//! `h2 play --follow` run the tag store import ([`crate::h1_store_import`],
//! the same as `h2 import halo1` with no arguments) before booting when a
//! Halo 1 disc is next to the Halo 2 disc: the `halo1` package's `convert`
//! item, through [`package::Halo1`] and `crate::package_prepare`
//! (docs/games/h1/asset-store.md, "Import CLI").
//!
//! A source the store has recorded under the current converters is
//! skipped, so a warm boot converts nothing. `--no-halo1` or `H2_HALO1=0`
//! skips the import.

use std::fs::File;
use std::io::BufReader;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use h1_map::disc::Disc;
use xiso::Xiso;

/// The Halo 1 disc's name beside the Halo 2 disc.
pub const AUTO_NAME: &str = "halo1.iso";

/// `<data>/campaigns/halo1`.
pub fn campaign_dir(data: &Path) -> PathBuf {
    data.join("campaigns").join(h1_campaign::manifest::KEY)
}

/// A disc's size and modification time.
fn size_mtime(iso: &Path) -> Result<(u64, u64)> {
    let m = std::fs::metadata(iso).with_context(|| format!("reading {}", iso.display()))?;
    let mtime = m
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    Ok((m.len(), mtime))
}

fn panic_text(p: &Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(no message)".into())
}

/// Whether the automatic import runs: not with `--no-halo1`, and not with
/// `H2_HALO1` set to `0`, `false`, `no` or `off`.
pub fn auto_enabled(no_flag: bool) -> bool {
    auto_enabled_with(no_flag, std::env::var("H2_HALO1").ok().as_deref())
}

fn auto_enabled_with(no_flag: bool, env: Option<&str>) -> bool {
    let off = env.is_some_and(|v| {
        ["0", "false", "no", "off"].contains(&v.trim().to_ascii_lowercase().as_str())
    });
    !no_flag && !off
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// Whether `path` is a Halo 1 disc: reads its directory and XBE header.
fn is_halo1(path: &Path) -> bool {
    let Ok(f) = File::open(path) else {
        return false;
    };
    let Ok(mut iso) = Xiso::open(BufReader::new(f)) else {
        return false;
    };
    Disc::open(&mut iso).is_ok()
}

/// The Halo 1 disc beside the game disc: `halo1.iso` (any case), else the
/// first other `.iso` (by name) that is a Halo 1 disc. The map pack's
/// `mappack.iso` is never opened.
pub fn discover(game_disc: &Path) -> Option<PathBuf> {
    let dir = match game_disc.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let mut isos: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("iso")))
        .filter(|p| p.is_file() && !same_file(p, game_disc))
        .collect();
    isos.sort();
    let named = |p: &PathBuf, n: &str| p.file_name().is_some_and(|f| f.eq_ignore_ascii_case(n));
    if let Some(i) = isos.iter().position(|p| named(p, AUTO_NAME)) {
        return Some(isos.swap_remove(i));
    }
    isos.into_iter()
        .filter(|p| !named(p, "mappack.iso"))
        .find(|p| is_halo1(p))
}

#[path = "h1_import_package.rs"]
pub mod package;

#[cfg(test)]
#[path = "h1_import_tests.rs"]
mod tests;
