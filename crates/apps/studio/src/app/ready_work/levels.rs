//! One level's building pieces and structures, made ready. All but
//! [`is_ready`] have the names and the signatures of `level_read::ready`,
//! which reads a level by itself. With that in the tree this file is
//!
//! ```text
//! pub(super) use level_read::ready::{Prepared, levels, prepare, prepare_pack};
//!
//! pub(super) fn is_ready(source: &MapSource, level: &str, dir: &Path) -> bool {
//!     level_read::ready::Shelf::new(source, &[level.to_owned()], dir).has(level)
//! }
//! ```
//!
//! and [`super::units`] stays as it is.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use building_kit::Style;
use editor_core::MapSource;
use level_read::{chunks, pack};
use structure_pack::Recipes;

/// What came of preparing a level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Prepared {
    /// It was there already.
    AsKept,
    Made,
    /// It was told to stop. What it had not finished is not there.
    Stopped,
}

/// Says whether to stop.
type Stop<'a> = &'a (dyn Fn() -> bool + Sync);

/// The levels whose pieces are read: the first of each style's, since the
/// Building tool keeps a style's levels in one file.
pub(super) fn levels(source: &MapSource) -> Result<Vec<String>> {
    Ok(chunks::styles(source)?.into_iter().filter_map(|style| style.levels.into_iter().next()).collect())
}

/// What says that `level` was made ready: named by the level's own map and
/// the rules it is cut by. It stands beside what was made and goes with it.
fn mark(source: &MapSource, level: &str, dir: &Path) -> Result<PathBuf> {
    Ok(dir.join(chunks::cut_key(source, level)? + ".style"))
}

/// Whether `level` is ready in `dir`.
pub(super) fn is_ready(source: &MapSource, level: &str, dir: &Path) -> bool {
    mark(source, level, dir).is_ok_and(|mark| mark.is_file())
}

/// Reads the style of `level` for the Building tool, and keeps it in
/// `out_dir`, which is [`chunks::FOLDER`] of the cache folder.
pub(super) fn prepare(source: &MapSource, level: &str, out_dir: &Path, stop: Stop<'_>) -> Result<Prepared> {
    if stop() {
        return Ok(Prepared::Stopped);
    }
    let cache = out_dir.parent().context("no cache folder")?;
    let style = chunks::styles(source)?.into_iter().find(|style| style.has_level(level)).unwrap_or_else(|| Style::of_level(level));
    chunks::Ready::open(cache, source, &style, false)?;
    let mark = mark(source, level, out_dir)?;
    std::fs::write(&mark, []).with_context(|| mark.display().to_string())?;
    Ok(Prepared::Made)
}

/// Cuts the structures of `level` into the pack of the data directory
/// `data`.
pub(super) fn prepare_pack(source: &MapSource, level: &str, data: &Path, stop: Stop<'_>) -> Result<Prepared> {
    if stop() {
        return Ok(Prepared::Stopped);
    }
    let mut recipes = Recipes::built_in().map_err(anyhow::Error::msg)?.structures;
    recipes.retain(|recipe| recipe.level == level);
    Ok(if pack::add(source, data, &recipes)? == 0 { Prepared::AsKept } else { Prepared::Made })
}
