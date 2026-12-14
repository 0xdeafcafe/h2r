//! The imported levels the bots' nav is built for (docs/live/bots/bots.md,
//! `h2 bots nav`): every multiplayer level in `<data>/tags/halo1` and
//! `halo3`, as the Halo 2 map the game opens it from, named as the game names
//! it (`halo1_a10`, `halo3_guardian`). `cmd_drive::bots_nav` has no game of
//! its own to read the store with, so this is registered with it.
use std::path::Path;

use bots::autonav::{Region, Source};
use cmd_drive::bots_nav::{StoreApi, StoreLevel};

/// Registers the store's levels with `h2 bots nav` and `h2 sim`.
pub fn register() {
    cmd_drive::bots_nav::set_store(StoreApi { list: store_levels, build: build_level });
}

/// The store's multiplayer levels: listed, nothing built.
fn store_levels(data: &Path) -> Vec<StoreLevel> {
    boot::sandbox::store_levels(data)
        .into_iter()
        .filter(|l| l.kind == boot::level_boot::Kind::Multiplayer)
        .map(|l| StoreLevel { folder: l.folder.to_owned(), stem: l.stem.clone(), map: l.map().to_owned() })
        .collect()
}

/// One store level, built as the game builds it and written to
/// `scratch/<name>.map`. A level that will not build is the error, named by
/// the caller, who counts it a failure.
fn build_level(data: &Path, scratch: &Path, level: &StoreLevel) -> Result<Box<dyn Source>, String> {
    let (packages, _) = boot::packages::baked();
    let bytes = boot::store_status::level_map_bytes(data, &packages, &level.map).map_err(|e| e.to_string())?;
    let path = scratch.join(format!("{}.map", level.map));
    std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Box::new(Region::file(path)))
}
