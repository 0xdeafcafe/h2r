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
    self, AuthoredSky, ClusterGeom, ClusterSet, ClusterSource, LevelFacts, PlacedLight, SharedClusters, SkyFollow,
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

/// How bright the authored open sky is: [`native_render::sky_visibility::OPEN_SKY`]'s
/// luminance, which the day's scale ([`native_render::sky_visibility::day_scale`])
/// is relative to.
fn open_luma() -> f32 {
    let s = native_render::sky_visibility::OPEN_SKY;
    0.2126 * s[0] + 0.7152 * s[1] + 0.0722 * s[2]
}

/// `colour`'s hue at the open sky's brightness; the open sky itself where the
/// colour is black or broken.
fn at_open_sky(colour: [f32; 3]) -> [f32; 3] {
    let l = 0.2126 * colour[0] + 0.7152 * colour[1] + 0.0722 * colour[2];
    if colour.iter().all(|v| v.is_finite() && *v >= 0.0) && l > 1e-4 {
        colour.map(|v| v * open_luma() / l)
    } else {
        native_render::sky_visibility::OPEN_SKY
    }
}

/// The authored sky from a sky tag: its fallback colour's hue is the
/// upper hemisphere's, a warm share of it the lower's, and its first fog
/// tint the fog's. `sun` is the sun's colour times power.
pub fn authored_sky(sky: Option<&map::sky::Sky>, sun: [f32; 3]) -> AuthoredSky {
    let upper = sky.map_or(native_render::sky_visibility::OPEN_SKY, |s| at_open_sky(s.fallback_rgb));
    let lum = 0.2126 * upper[0] + 0.7152 * upper[1] + 0.0722 * upper[2];
    // Sunlit ground returns a warm, restrained share of the sky's brightness.
    let lower = [1.0, 0.85, 0.65].map(|w| w * lum * 0.45);
    let fog = sky.and_then(|s| s.tints.first()).map_or(upper, |t| at_open_sky(t.color));
    AuthoredSky { hemisphere: [upper, lower], fog_tint: fog, sun }
}

/// The baked light placements of BSP `bsp` in the scenario: where each is,
/// how far it reaches and its colour times intensity, `bake_only` for a
/// placement the lightmap bake counts (the definition's or the placement's
/// lightmap setting is 1 or 2) and the live passes do not draw. A placement
/// that does not read is left out.
pub fn placed_lights<R: Read + Seek>(map: &mut map::Map<R>, bsp: usize) -> Vec<PlacedLight> {
    use tags::effects::{self, Ctx, Rec, light::Light};
    let Some(address) = map.scenario().and_then(|s| s.location).map(|l| l.address) else { return Vec::new() };
    let (rows, palette) = {
        let mut ctx = Ctx::new(map);
        let Ok(head) = ctx.mem.read(address, 0xf8) else { return Vec::new() };
        let (Ok(rows), Ok(palette)) = (ctx.block(Rec(&head).block(0xe8), 0x6c), ctx.block(Rec(&head).block(0xf0), 0x28)) else {
            return Vec::new();
        };
        (rows, palette)
    };
    let mut definitions: std::collections::HashMap<map::TagId, Option<(Light, [f32; 3])>> = Default::default();
    let mut out = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        if row.len() < 0x6c || !in_bsp(row, bsp) {
            continue;
        }
        let row = Rec(row);
        let Some(entry) = usize::try_from(row.i16(0)).ok().and_then(|i| palette.get(i)) else { continue };
        let reference = Rec(entry).tag_ref(0);
        if reference.is_null() || reference.group != map::FourCC(*b"ligh") {
            continue;
        }
        let def = definitions.entry(reference.id).or_insert_with(|| {
            let light: Light = effects::read(map, reference.id).ok()?;
            let k = light.brightness[1];
            let k = if k.is_finite() && k > 0.0 { k } else { 1.0 };
            let colour = light.colour().map(|c| c * k);
            Some((light, colour))
        });
        let Some((light, colour)) = def else { continue };
        let setting = match row.u16(0x40) {
            0 => Rec(&light.raw).u16(0xa4),
            other => other.wrapping_sub(1),
        };
        let scale = match row.f32(0x20) {
            s if s.is_finite() && s > 0.0 => s,
            _ => 1.0,
        };
        let custom = row.u16(0x3e) & 1 != 0;
        let range = if custom { row.f32(0x58 + 4 * 4) } else { light.range() } * scale;
        out.push(PlacedLight {
            id: u32::try_from(index).unwrap_or(u32::MAX),
            position: [row.f32(8), row.f32(12), row.f32(16)],
            colour: *colour,
            range,
            bake_only: matches!(setting, 1 | 2),
        });
    }
    out
}

/// A placement's BSP policy (`+0x30`): the origin BSP (`+0x2c`, none: every
/// BSP), every BSP, or the mask at `+0x26`.
fn in_bsp(row: &[u8], bsp: usize) -> bool {
    let origin = i16::from_le_bytes([row[0x2c], row[0x2d]]);
    let mask = u16::from_le_bytes([row[0x26], row[0x27]]);
    match row[0x30] {
        0 => origin < 0 || origin as usize == bsp,
        1 => true,
        2 => bsp < 16 && mask & (1 << bsp) != 0,
        _ => false,
    }
}

/// What the world load gives [`install`].
pub struct Level<'a, R: Read + Seek> {
    pub map: &'a mut map::Map<R>,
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
    pub bundle_k: Option<[f32; 3]>,
    pub sky_sun: Option<native_render::nobake::AuthoredSun>,
}

/// Builds the level's cluster set, installs it in `set` and publishes it
/// for tooling. Returns the source that built it, or why nothing was
/// installed (a BSP whose clusters do not read).
pub fn install<R: Read + Seek>(set: &mut native_render::program::ProgramSet, device: &wgpu::Device, level: Level<'_, R>) -> Result<(&'static str, SharedClusters), String> {
    let Level { map, name, bsp_tag, lightmap, index, halo3, bundle_k, sky_sun } = level;
    let bsp = tags::structure::StructureRender::read(map, bsp_tag).map_err(|e| format!("the BSP's clusters do not read ({e})"))?;
    let geoms: Vec<ClusterGeom> = bsp
        .clusters
        .iter()
        .map(|c| ClusterGeom { bounds: c.bounds.iter().all(|v| v.is_finite()).then_some(c.bounds), sees_sky: c.sky_index >= 0 })
        .collect();
    // A converter's marker: the word at the lightmap root's `+0x38`.
    let marker = if halo3 {
        Some(HALO3_MARKER)
    } else {
        lightmap
            .and_then(|id| map.read_tag_bytes(id).ok())
            .and_then(|b| b.get(0x38..0x3c).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])))
            .filter(|w| *w == engine::render::object_lighting::light::HALO1_MARKER)
    };
    let sun = bundle_k.or_else(|| sky_sun.map(|s| s.k(native_render::nobake::sun_strength()))).unwrap_or([0.0; 3]);
    let sky = native_render::level_world::scenario_sky(map, index);
    let lights = placed_lights(map, index);
    let facts = LevelFacts {
        map: name,
        marker,
        clusters: &geoms,
        // The portal graph reads from guest memory only; the neutral build
        // takes touching bounds for portals.
        portals: &[],
        lights: &lights,
        sky: authored_sky(sky.as_ref(), sun),
    };
    let (source, inputs) = cluster_light::inputs_for(&facts);
    let shared: SharedClusters = Arc::new(Mutex::new(ClusterSet::from_inputs(&inputs)));
    set.install_clusters(device, Arc::clone(&shared), inputs.day);
    crate::render_cluster_glue::publish(name, Arc::clone(&shared));
    Ok((source, shared))
}

#[allow(dead_code)]
fn _types(_: SkyFollow) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_authored_sky_keeps_the_skys_hue_at_the_open_skys_brightness() {
        let warm = map_sky([0.9, 0.5, 0.2]);
        let a = authored_sky(Some(&warm), [1.0; 3]);
        assert!(a.hemisphere[0][0] > a.hemisphere[0][2], "a warm sky is warm");
        let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        assert!((luma(a.hemisphere[0]) - open_luma()).abs() < 1e-4);
        assert!(luma(a.hemisphere[1]) < luma(a.hemisphere[0]), "the ground is dimmer");
        let none = authored_sky(None, [0.0; 3]);
        assert_eq!(none.hemisphere[0], native_render::sky_visibility::OPEN_SKY, "no sky: the open sky");
        let black = authored_sky(Some(&map_sky([0.0; 3])), [0.0; 3]);
        assert_eq!(black.hemisphere[0], native_render::sky_visibility::OPEN_SKY);
    }

    #[test]
    fn a_placement_is_in_its_bsp_by_policy() {
        let mut row = vec![0u8; 0x6c];
        row[0x2c..0x2e].copy_from_slice(&1i16.to_le_bytes());
        assert!(in_bsp(&row, 1) && !in_bsp(&row, 0), "the origin BSP");
        row[0x2c..0x2e].copy_from_slice(&(-1i16).to_le_bytes());
        assert!(in_bsp(&row, 5), "no origin: every BSP");
        row[0x30] = 2;
        row[0x26] = 0b100;
        assert!(in_bsp(&row, 2) && !in_bsp(&row, 1), "the mask");
    }

    fn map_sky(fallback_rgb: [f32; 3]) -> map::sky::Sky {
        map::sky::Sky {
            model: map::sky::Ref { group: 0, id: map::TagId::NULL },
            unused_ref: map::sky::Ref { group: 0, id: map::TagId::NULL },
            word_10: 0,
            model_scale: 1.0,
            camera_translation_scale: 1.0,
            bitmap_layers: Vec::new(),
            fallback_rgb,
            word_44: 0.0,
            gradients_a: Vec::new(),
            gradients_b: Vec::new(),
            tints: Vec::new(),
            lights: Vec::new(),
            rotation: 0.0,
        }
    }
}
