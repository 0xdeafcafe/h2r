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
//! The block, with the tag's path refs and lit blocks when it has them, is read from
//! the player's map through `native_map::open` and
//! `native_render::load::wide_collision`, under the same admission as the
//! render block; the install is `sim_collision_bridge::wide_install`. With
//! it, the structure's wide sections, each packed into the retail block it
//! encodes to, go to the lightmap store (`engine::sim_lightmap::install_wide`),
//! which the lightmap sample under a wide hit reads. A
//! map with no `wgeo` tag reads its tag index once per structure and
//! installs nothing. The headless host (no `gpu` feature) has no reader
//! for the map file, so it installs nothing; its map loader refuses a
//! `wgeo` map the same way.
use std::ops::Deref;
use std::sync::Mutex;

use guest_layout::points;
use native_render::load;
use engine::sim_lightmap::{Info, Resource, WideBlock};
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
    engine::sim_lightmap::uninstall_wide();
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
    engine::sim_lightmap::uninstall_wide();
    let (map, index, structure) = &key;
    match read(map, *index) {
        Ok(None) => {}
        Ok(Some((c, sections))) => match wide_install::install(&guest(), &c.block, &c.limits, c.path_refs.as_deref(), c.lit) {
            Ok(n) => {
                logging::info!(target: "wide_collision", "{map} structure {index}: {n} wide collision BSPs installed");
                engine::sim_lightmap::install_wide(*structure, sections);
            }
            Err(e) => logging::error!(target: "wide_collision", "{map} structure {index}: the wide collision BSPs are not installed: {e}"),
        },
        Err(e) => logging::error!(target: "wide_collision", "{map} structure {index}: the wgeo collision block does not read: {e}"),
    }
    // Keyed either way: a block that failed is not read again until the
    // structure changes.
    *installed = Some(key);
}

/// The collision block of the map's structure `index`, if it has one, and
/// its wide sections as the lightmap store takes them: one per owner of
/// the `wgeo` render block (clusters, then instanced definitions), each
/// encoded to the retail raw block it packs into
/// (`level_geo::render::WideSection::to_retail_block`); none for a section
/// with no geometry, or one past the guest's `u16` fields, which is logged
/// and gives its owner no lightmap triangle.
fn read(map: &str, index: u16) -> Result<Option<(load::WideCollision, Vec<Option<WideBlock>>)>, load::Error> {
    let (mut native, files) = crate::native_map::open(map)?;
    let bsps = load::scenario_bsps(&mut native)?;
    let Some(&(bsp, _)) = bsps.get(usize::from(index)) else {
        return Err(format!("the scenario has no structure {index}").into());
    };
    let mut raw = crate::world_read::Raw(files);
    let Some(c) = load::wide_collision(&mut native, &mut raw, bsp)? else {
        return Ok(None);
    };
    let sections = match load::wide_geometry(&mut native, &mut raw, bsp)? {
        None => Vec::new(),
        Some(geo) => geo
            .sections
            .iter()
            .enumerate()
            .map(|(i, s)| match s.to_retail_block() {
                Ok(Some(e)) => Some(WideBlock {
                    info: Info { raw: 0, size: e.block.len() as u32, section: e.section_size },
                    resources: e.resources.iter().map(|r| Resource::from_entry(&r.encode())).collect(),
                    bytes: e.block,
                }),
                Ok(None) => None,
                Err(e) => {
                    logging::error!(
                        target: "wide_collision",
                        "{map} structure {index} section {i}: not in the guest's layout ({e}); the lightmap sample finds no triangle on it"
                    );
                    None
                }
            })
            .collect(),
    };
    Ok(Some((c, sections)))
}
