//! The imported levels the bots' nav is built for (docs/live/bots/bots.md,
//! `h2 bots nav`): every multiplayer level in `<data>/tags/halo1` and
//! `halo3`, as the Halo 2 map the game opens it from, named as the game names
//! it (`halo1_a10`, `halo3_guardian`). `cmd_drive::bots_nav` has no game of
//! its own to read the store with, so this is registered with it.
use std::path::Path;

use bots::autonav::{Region, Source};

/// Registers the store's levels with `h2 bots nav` and `h2 sim`.
pub fn register() {
    cmd_drive::bots_nav::set_store_maps(store_maps);
}

/// Each multiplayer store level, built as the game builds it and written to
/// `scratch/<name>.map`. A level that will not build is told on stderr and
/// left out; the nav worker then names nothing for it.
fn store_maps(data: &Path, scratch: &Path) -> Vec<Box<dyn Source>> {
    let (packages, _) = boot::packages::baked();
    let mut out: Vec<Box<dyn Source>> = Vec::new();
    for level in boot::sandbox::store_levels(data) {
        if level.kind != boot::level_boot::Kind::Multiplayer {
            continue;
        }
        let name = level.map().to_owned();
        match boot::store_status::level_map_bytes(data, &packages, &name) {
            Ok(bytes) => {
                let path = scratch.join(format!("{name}.map"));
                match std::fs::write(&path, bytes) {
                    Ok(()) => out.push(Box::new(Region::file(path))),
                    Err(e) => eprintln!("h2 bots nav: {name}: {}: {e}", path.display()),
                }
            }
            Err(e) => eprintln!("h2 bots nav: {name}: {e}"),
        }
    }
    out
}
