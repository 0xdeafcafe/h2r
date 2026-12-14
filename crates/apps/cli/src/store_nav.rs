//! The imported levels the bots' nav is built for (docs/live/bots/bots.md,
//! `h2 bots nav`): every multiplayer level in `<data>/tags/halo1` and
//! `halo3`, as the Halo 2 map the game opens it from, named as the game names
//! it (`halo1_a10`, `halo3_guardian`). `cmd_drive::bots_nav` has no game of
//! its own to read the store with, so this is registered with it.
use std::path::Path;

use bots::autonav::Source;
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

/// Use the game's seekable store image for every movement profile. The
/// store supplies collision without staging a duplicate map on disk.
fn build_level(data: &Path, _scratch: &Path, level: &StoreLevel) -> Result<Box<dyn Source>, String> {
    crate::bots_nav_store::source(None, data, &level.map)
        .map_err(|error| format!("{error:#}"))?
        .ok_or_else(|| format!("{} is missing from the store", level.map))
}
