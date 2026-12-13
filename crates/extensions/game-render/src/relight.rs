//! Local, display-only lightmaps (`level_light::relight`): the game's
//! calls into it, which add the runtime data directory, and the object
//! light's `PageLight` for the engine's sample.
use std::collections::HashMap;

use level_packs::lightmap_bundle::Bundle;
use native_render::{gpu::Image, world::LightmapKey};

pub use level_light::relight::Source;
pub(crate) use level_light::relight::Chosen;

type Pages = HashMap<LightmapKey, Image>;

pub(crate) fn load(
    map: &str,
    index: u16,
    checksum: u32,
    map_checksum: u32,
    retail: &Pages,
) -> Result<Option<[Pages; 2]>, String> {
    let root = crate::native_map::data_root().ok_or("no runtime data directory")?;
    level_light::relight::load(&root, map, index, checksum, map_checksum, retail)
}

/// `level_light::relight::level_bake` over the game's checkout and its data
/// root: a retail BSP draws the lightmap it ships and loads no bundle; a
/// custom BSP takes its bundle.
pub(crate) fn level_bake<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    origin: level_light::relight::MapOrigin,
    index: u16,
    checksum: u32,
) -> level_light::relight::LevelBake {
    let root = crate::native_map::data_root();
    level_light::relight::level_bake(map, origin, index, checksum, &game_core::native_map::checkout(), root.as_deref())
}

/// The object lighting query's light from our bundle, as the engine's
/// sample asks it (`engine::sim_lightmap::bundle`).
pub(crate) struct ObjectLight(level_light::relight::ObjectLight);

impl ObjectLight {
    pub(crate) fn new(bundle: &Bundle) -> Self {
        Self(level_light::relight::ObjectLight::new(bundle))
    }
}

impl engine::sim_lightmap::bundle::PageLight for ObjectLight {
    fn light(&self, page: i32, u: f32, v: f32, point: Option<[f32; 3]>) -> Option<[f32; 3]> {
        self.0.light(page, u, v, point)
    }

    fn answers(&self) -> bool {
        self.0.answers()
    }

    fn variant(&self) -> u8 {
        self.0.variant()
    }
}
