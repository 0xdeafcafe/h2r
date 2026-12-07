//! Local, display-only lightmaps (`level_light::relight`): the game's
//! calls into it, which add the runtime data directory and the rebake's hold,
//! and the object light's `PageLight` for the engine's sample.
use std::collections::HashMap;
use std::sync::Arc;

use content_hash::Sha256;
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

/// `level_light::relight::load_bundle` over the game's data root and the
/// rebake's hold (`rebake_job::holds_retail`): a BSP whose rebake runs
/// beside the game draws retail until the bake ends, under every Lighting
/// value (gpu-lightmaps.md, "Rebake from the game").
pub(crate) fn load_bundle(
    map: &str,
    index: u16,
    checksum: u32,
    map_checksum: u32,
    expected: &Result<Sha256, String>,
) -> Chosen {
    let root = crate::native_map::data_root();
    let held = crate::rebake_job::holds_retail(map, index);
    level_light::relight::load_bundle(root.as_deref(), held, map, index, checksum, map_checksum, expected)
}

/// The object lighting query's light from our bundle, as the engine's
/// sample asks it (`engine::sim_lightmap::bundle`).
pub(crate) struct ObjectLight(level_light::relight::ObjectLight);

impl ObjectLight {
    pub(crate) fn new(bundle: Arc<Bundle>) -> Self {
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

/// The light on a BSP with no bundle of ours under Lighting Dynamic
/// (`level_light::relight::SkyLight`: the sky term and, where the level's
/// sky names one, the live sun), as the engine's sample asks it.
pub(crate) struct SkyLight(pub(crate) level_light::relight::SkyLight);

impl engine::sim_lightmap::bundle::PageLight for SkyLight {
    fn light(&self, page: i32, u: f32, v: f32, point: Option<[f32; 3]>) -> Option<[f32; 3]> {
        self.0.light(page, u, v, point)
    }

    fn answers(&self) -> bool {
        self.0.answers()
    }
}
