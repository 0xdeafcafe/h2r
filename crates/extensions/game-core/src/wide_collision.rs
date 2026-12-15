//! The loaded structure's wide collision BSPs (docs/engine/wide-geometry.md,
//! "Loading and naming"): installed from the map's `wgeo` collision block
//! before the structure's first collision query, gone with it.
//!
//! | Point | When | Does |
//! |---|---|---|
//! | `CACHE_TAGS_LOAD` | before: a map loads, the last one unloads | uninstalls |
//! | `BSP_SWITCH` | after: the structure is loaded and named | installs the new structure's |
//! | `GAME_STATE_REVERT` | after: a checkpoint may name another structure | installs it if it changed |
//! | snapshot load | the guest is restored | installs the restored structure's |
//!
//! The block, with the tag's path refs block when it has one, is read from
//! the player's map through `native_map::open` and
//! `native_render::load::wide_collision`, under the same admission as the
//! render block; the install is `sim_collision_bridge::wide_install`. A
//! map with no `wgeo` tag reads its tag index once per structure and
//! installs nothing. The headless host (no `gpu` feature) has no reader
//! for the map file, so it installs nothing; its map loader refuses a
//! `wgeo` map the same way.
use std::ops::Deref;
use std::sync::Mutex;

use guest_layout::points;
use native_render::load;
use runtime::Guest;
use sim_collision_bridge::wide_install;

/// What the installed level is for: the map, the structure's index and
/// its guest pointer. `None`: nothing is installed.
type Key = (String, u16, u32);

static INSTALLED: Mutex<Option<Key>> = Mutex::new(None);

pub struct WideCollision;

impl hooks::Feature for WideCollision {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new(
            "wide-collision",
            "The loaded structure's wide collision BSPs, from its wgeo tag",
        )
        .doc("docs/engine/wide-geometry.md")
    }

    fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
        b.raw()
            .observe_before(&points::CACHE_TAGS_LOAD, "wide collision: unload", |_| unload())
            .optional();
        for (point, label) in [
            (&points::BSP_SWITCH, "wide collision: structure switch"),
            (&points::GAME_STATE_REVERT, "wide collision: checkpoint revert"),
        ] {
            b.raw()
                .observe_after(point, label, |o| refresh(|| o.guest()))
                .optional();
        }
        // The level is derived from the map file and the loaded structure:
        // a loaded snapshot builds it again.
        b.snapshot(hooks::SnapshotPolicy::section(Vec::new, |_, rt| {
            refresh(|| rt.memory());
            Ok(())
        }));
        Ok(())
    }
}

fn unload() {
    *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    wide_install::uninstall();
}

/// Installs the loaded structure's wide BSPs unless they are installed
/// already; uninstalls when there is no structure or it has no `wgeo`
/// collision block. A block that does not load is logged and leaves
/// nothing installed. The guest is not held while the map file is read.
fn refresh<G: Deref<Target = Guest>>(guest: impl Fn() -> G) {
    let key = {
        let g = guest();
        let Some((index, structure)) = wide_install::loaded_structure(&g) else {
            drop(g);
            return unload();
        };
        let Ok(map) = crate::health::loaded_map_name(&*g) else {
            drop(g);
            return unload();
        };
        (map, index, structure)
    };
    let mut installed = INSTALLED.lock().unwrap_or_else(|e| e.into_inner());
    if installed.as_ref() == Some(&key) {
        return;
    }
    *installed = None;
    wide_install::uninstall();
    let (map, index, _) = &key;
    match read(map, *index) {
        Ok(None) => {}
        Ok(Some(c)) => match wide_install::install(&guest(), &c.block, &c.limits, c.path_refs.as_deref()) {
            Ok(n) => logging::info!(target: "wide_collision", "{map} structure {index}: {n} wide collision BSPs installed"),
            Err(e) => logging::error!(target: "wide_collision", "{map} structure {index}: the wide collision BSPs are not installed: {e}"),
        },
        Err(e) => logging::error!(target: "wide_collision", "{map} structure {index}: the wgeo collision block does not read: {e}"),
    }
    // Keyed either way: a block that failed is not read again until the
    // structure changes.
    *installed = Some(key);
}

/// The collision block of the map's structure `index`, if it has one.
fn read(map: &str, index: u16) -> Result<Option<load::WideCollision>, load::Error> {
    let (mut native, files) = crate::native_map::open(map)?;
    let bsps = load::scenario_bsps(&mut native)?;
    let Some(&(bsp, _)) = bsps.get(usize::from(index)) else {
        return Err(format!("the scenario has no structure {index}").into());
    };
    let mut raw = crate::world_read::Raw(files);
    load::wide_collision(&mut native, &mut raw, bsp)
}
