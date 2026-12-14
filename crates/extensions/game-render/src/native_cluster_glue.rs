//! Lighting Dynamic's per-cluster constants for a loaded level
//! (docs/engine/native-render/lighting/dynamic-cluster-light.md): the world
//! load reads the level's clusters, authored sky and placed lights into
//! game-neutral facts, the registered game source builds the inputs
//! (`native_render::cluster_light::ClusterSource`; Halo 1's and Halo 3's
//! are in their render crates), and the set is installed into the program
//! set and published for tooling ([`crate::render_cluster_glue`]).
//!
//! Halo 2's source is the engine's default build: the level's own tags
//! (cluster bounds and sky selectors, the scenario sky, the baked light
//! placements) are what the facts hold.

use native_render::cluster_light::{
    self, ClusterSet, ClusterSource, LevelFacts, SharedClusters,
};
use std::io::{Read, Seek};
use std::sync::{Arc, Mutex};

/// The word Halo 3's source claims its levels by: the glue gives it to a BSP
/// that has a Halo 3 import bundle.
pub use h3_render::MARKER as HALO3_MARKER;

/// Halo 2's source: every level no other game's source claims.
pub struct Halo2Source;

impl ClusterSource for Halo2Source {
    fn name(&self) -> &'static str {
        "halo 2"
    }
    fn claims(&self, facts: &LevelFacts<'_>) -> bool {
        facts.marker.is_none()
    }
}

/// Registers Halo 2's source. The app calls it at startup; a later call
/// registers nothing more.
pub fn register() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| cluster_light::register(Box::new(Halo2Source)));
}

pub use native_render::level_world::clusters::{authored_sky, placed_lights};

/// What the world load gives [`install`].
pub struct Level<'a, R: Read + Seek> {
    pub map: &'a mut map::Map<R>,
    /// The BSP's drawn world: its geometry measures the clusters' sky view.
    pub world: &'a native_render::world::World,
    /// Retail pages decoded for this BSP.
    pub pages: &'a std::collections::HashMap<native_render::world::LightmapKey, native_render::gpu::Image>,
    /// The map's name.
    pub name: &'a str,
    pub bsp_tag: map::TagId,
    /// The BSP's lightmap tag, which carries a converter's marker.
    pub lightmap: Option<map::TagId>,
    /// The BSP's index among the scenario's.
    pub index: usize,
    /// A Halo 3 import bundle is bound.
    pub halo3: bool,
    /// The bundle's sun `k` (page units), else the sky's sun at the no-bake
    /// dial.
    pub sun: [f32; 3],
}

/// Builds the level's cluster set, installs it in `set` and publishes it
/// for tooling. Returns the source that built it, or why nothing was
/// installed (a BSP whose clusters do not read).
pub fn install<R: Read + Seek>(set: &mut native_render::program::ProgramSet, device: &wgpu::Device, level: Level<'_, R>) -> Result<(&'static str, SharedClusters), String> {
    let Level { map, world, pages, name, bsp_tag, lightmap, index, halo3, sun } = level;
    // A converter's marker: the word at the lightmap root's `+0x38`.
    let marker = if halo3 {
        Some(HALO3_MARKER)
    } else {
        lightmap
            .and_then(|id| map.read_tag_bytes(id).ok())
            .and_then(|b| b.get(0x38..0x3c).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])))
            .filter(|w| *w == engine::render::object_lighting::light::HALO1_MARKER)
    };
    let (source, inputs) = native_render::level_world::clusters::read(map, world, name, bsp_tag, index, marker, sun)?;
    let mut records = ClusterSet::from_inputs(&inputs);
    native_render::level_world::wall_light::install(&mut records, world, pages);
    let shared: SharedClusters = Arc::new(Mutex::new(records));
    set.install_clusters(device, Arc::clone(&shared), inputs.day);
    crate::render_cluster_glue::publish(name, Arc::clone(&shared));
    Ok((source, shared))
}
