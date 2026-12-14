//! Halo 1's side of the engine's render seams (docs/dev/multi-game.md).
//!
//! The shader family a converted Halo 1 level draws through
//! (docs/engine/native-render/h1-shaders.md): [`look`] turns a shader tag's
//! group into an [`look::H1Look`], [`pipeline`] caches the wgpu pipeline of
//! its key, [`world::H1World`] binds a level's looks to the world pass as a
//! `native_render::family::ShaderFamily`, and [`objects`] draws an object
//! model's parts. Halo 1's maths is hand-written Rust and WGSL; a Halo 2
//! material never comes here.
//!
//! Its live-cube claim: a converted Halo 1 level's models read the view's
//! live probe where their layer-3 pass fetches a cube (`tex_bump_env`'s and
//! the other stems' environment), at Reflections Planar and Full
//! (docs/engine/native-render/h1-live-reflections.md, "Stems"). The level
//! is known by the marker the converter writes into its lightmap
//! (`engine::render::object_lighting::light::halo1_level`).

pub mod blend;
pub mod look;
pub mod object;
pub mod objects;
pub mod pipeline;
pub mod plasma;
pub mod reference;
pub mod world;

/// The ripple vectors of a converted Halo 1 water shader
/// (`h1_contract::shaders::water`), for the water the game-neutral renderer
/// draws (docs/engine/native-render/water.md, "Halo 1").
pub use h1_contract::shaders::water as water_ripples;

/// The ripples of Studio's Halo 1 water preset
/// (docs/engine/native-render/water.md, "Presets"): what a converted `swat`
/// carries, chosen rather than read (**S**: in the range of the disc's
/// lakes and streams, not one shader's values).
#[derive(Clone, Debug, PartialEq)]
pub struct PresetRipples {
    /// The root ripple: angle (radians), velocity (tiles a second), scale
    /// (the ripple map's tile on both axes).
    pub root: [f32; 3],
    /// The ripples block, at most [`water_ripples::MAX_RIPPLES`]: each
    /// scrolls the ripple map again at its own angle, speed and repeats.
    pub ripples: Vec<water_ripples::Ripple>,
}

/// [`PresetRipples`]: a slow root drift and four ripples whose angles fan
/// round the compass and whose repeats climb, so the layers cross and
/// never scroll as one sheet, the look Halo 1's four-layer water has.
pub fn preset_water_ripples() -> PresetRipples {
    let ripple = |contribution, angle, velocity, repeats| water_ripples::Ripple {
        contribution,
        angle,
        velocity,
        repeats,
        offset: [0.0; 2],
    };
    PresetRipples {
        root: [0.35, 0.03, 2.0],
        ripples: vec![ripple(0.6, 1.9, 0.035, 1), ripple(0.45, 3.6, 0.05, 2), ripple(0.3, 5.1, 0.07, 3), ripple(0.2, 0.8, 0.11, 5)],
    }
}

/// WGSL shared by every Halo 1 family program.
pub const COMMON: &str = include_str!("common.wgsl");
/// The placeholder program every group draws with until its family is built.
pub const PLACEHOLDER: &str = include_str!("placeholder.wgsl");

/// A family's WGSL: [`COMMON`] and the engine's view block
/// (`native_render::family::VIEW`) ahead of its `body`.
pub fn source(body: &str) -> String {
    format!("{COMMON}\n{}\n{body}", native_render::family::VIEW)
}

use engine::render::live_cubes::{self, LiveCubeLevel};
use guest_layout::memory::GuestMemory;

/// A converted Halo 1 level: its `ltmp` root holds `h1lm`.
struct ConvertedLevel;

impl LiveCubeLevel for ConvertedLevel {
    fn name(&self) -> &'static str {
        "h1-render: a converted Halo 1 level"
    }

    fn claims(&self, mem: &dyn GuestMemory) -> bool {
        engine::render::object_lighting::light::halo1_level(mem)
    }
}

/// Halo 1's source of Dynamic's cluster constants
/// (`native_render::cluster_light`): a converted level is claimed by the
/// marker its lightmap carries ([`engine::render::object_lighting::light::HALO1_MARKER`]).
/// A Halo 1 sky is one colour with no ground gradient, so the lower
/// hemisphere is half the upper; every light placement was baked.
pub struct ConvertedClusters;

/// The converter's `h1_assets::bitmaps::atlas::to_halo2_light` stores
/// full illumination as half a page unit. Give the sun the remaining
/// luminance after the open hemisphere, preserving its hue. Apply this
/// before the live dials so a player can still change the balance.
fn page_sun(sun: [f32; 3], sky: [f32; 3]) -> [f32; 3] {
    let luma = |[r, g, b]: [f32; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let room = (0.5 - luma(sky) * native_render::cluster_light::dials::AMBIENT).max(0.0);
    let direct = luma(sun);
    if direct > room {
        sun.map(|c| c * (room / direct))
    } else {
        sun
    }
}

impl native_render::cluster_light::ClusterSource for ConvertedClusters {
    fn name(&self) -> &'static str {
        "halo 1"
    }

    fn claims(&self, facts: &native_render::cluster_light::LevelFacts<'_>) -> bool {
        facts.marker == Some(engine::render::object_lighting::light::HALO1_MARKER)
    }

    fn lights(&self, facts: &native_render::cluster_light::LevelFacts<'_>) -> Vec<native_render::cluster_light::PlacedLight> {
        facts.lights.iter().map(|l| native_render::cluster_light::PlacedLight { bake_only: true, ..*l }).collect()
    }

    fn day(&self, facts: &native_render::cluster_light::LevelFacts<'_>) -> native_render::cluster_light::SkyFollow {
        let mut day = native_render::cluster_light::SkyFollow {
            light: page_sun(facts.sky.sun, facts.sky.hemisphere[0]),
            hemisphere: facts.sky.hemisphere,
            fog_tint: facts.sky.fog_tint,
            exposure: 1.0,
        };
        day.hemisphere[1] = day.hemisphere[0].map(|c| c * 0.5);
        day
    }
}

/// Halo 1 0x93420 samples the centre and the four corners of
/// the inscribed horizontal square. The refresh requests these extra points only for roots that
/// keep their sample. Kind 6 is scenery in the assembled level.
fn scenery_footprint(mem: &dyn GuestMemory, kind: u16) -> &'static [[f32; 3]] {
    const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
    if kind == 6 && ConvertedLevel.claims(mem) {
        &[[-D, -D, 0.], [D, -D, 0.], [-D, D, 0.], [D, D, 0.]]
    } else {
        &[]
    }
}

/// Registers Halo 1's render seams. The app calls it at startup; a later
/// call (a second boot in one process) registers nothing more.
pub fn register() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        live_cubes::register(Box::new(ConvertedLevel));
        engine::render::level_light::register_footprint(scenery_footprint);
        native_render::cluster_light::register(Box::new(ConvertedClusters));
        // The converter's animated Chicago stream, fall and shoreline
        // passes encode their own colour and opacity, with no lightmap.
        native_render::layers_load::register_sky_layers(&[
            r"h1\transparent\masked_stream",
            r"h1\transparent\masked_fall",
            r"h1\transparent\masked_waves",
        ]);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::render::object_lighting::light::HALO1_MARKER;
    use guest_layout::memory::FlatMemory;

    /// A guest whose active lightmap (`[0x004e0344]`) is at 0x0050_0000
    /// and holds `marker` at `+0x38`.
    fn level(marker: u32) -> FlatMemory {
        let mut mem = FlatMemory::new(0x004e_0000, 0x3_0000);
        GuestMemory::write(&mut mem, 0x004e_0344, &0x0050_0000u32.to_le_bytes()).unwrap();
        GuestMemory::write(&mut mem, 0x0050_0038, &marker.to_le_bytes()).unwrap();
        mem
    }

    #[test]
    fn scenery_footprint_samples_only_a_converted_levels_scenery() {
        let mem = level(HALO1_MARKER);
        let points = scenery_footprint(&mem, 6);
        assert_eq!(points.len(), 4);
        for point in points {
            assert!((point[0] * point[0] + point[1] * point[1] - 1.0).abs() < 1e-6);
            assert_eq!(point[0].abs(), point[1].abs());
            assert_eq!(point[2], 0.0);
            assert!(points.contains(&point.map(|x| -x)));
        }
        assert!(scenery_footprint(&mem, 0).is_empty());
        assert!(scenery_footprint(&level(0), 6).is_empty());
    }

    #[test]
    fn direct_light_fits_the_converted_page_without_lifting_a_dim_sun() {
        let sky = [0.25; 3];
        let full = page_sun([1.0; 3], sky);
        assert!((full[0] + 0.25 * native_render::cluster_light::dials::AMBIENT - 0.5).abs() < 1e-6);
        let warm = page_sun([1.0, 0.5, 0.25], sky);
        assert_eq!(warm[0], warm[1] * 2.0);
        assert_eq!(warm[1], warm[2] * 2.0);
        assert_eq!(page_sun([0.1; 3], sky), [0.1; 3]);
        assert_eq!(page_sun([0.0; 3], [1.0; 3]), [0.0; 3]);
    }

    #[test]
    fn a_converted_level_builds_its_own_cluster_inputs() {
        use native_render::cluster_light::{AuthoredSky, ClusterGeom, ClusterSource, LevelFacts, PlacedLight};
        let clusters = [ClusterGeom { bounds: Some([0.0, 10.0, 0.0, 10.0, 0.0, 4.0]), sees_sky: true, sky_view: None }];
        let live = PlacedLight { id: 1, position: [5.0, 5.0, 2.0], colour: [1.0; 3], range: 6.0, bake_only: false };
        let facts = LevelFacts {
            map: "a10",
            marker: Some(HALO1_MARKER),
            clusters: &clusters,
            portals: &[],
            lights: &[live],
            sky: AuthoredSky { hemisphere: [[0.4, 0.5, 0.6], [0.2; 3]], fog_tint: [0.5; 3], sun: [1.0; 3] },
        };
        assert!(ConvertedClusters.claims(&facts));
        assert!(!ConvertedClusters.claims(&LevelFacts { marker: None, ..facts.clone() }));
        let inputs = ConvertedClusters.build(&facts);
        assert_eq!(inputs.day.hemisphere[1], [0.2, 0.25, 0.3], "half the sky: no ground colour");
        assert_eq!(inputs.clusters[0].lights.len(), 1, "every Halo 1 placement was baked");
    }

    /// Studio's Halo 1 water ripples fill the block, weigh in, scroll
    /// apart and tile more as they go.
    #[test]
    fn the_preset_ripples_cross_and_climb() {
        let p = preset_water_ripples();
        assert_eq!(p, preset_water_ripples());
        assert_eq!(p.ripples.len(), water_ripples::MAX_RIPPLES);
        assert!(p.root.iter().all(|v| v.is_finite()) && p.root[2] > 0.0);
        assert!(p.ripples.iter().all(|r| r.contribution > 0.0 && r.velocity > 0.0 && r.repeats >= 1));
        assert!(p.ripples.windows(2).all(|w| w[1].repeats > w[0].repeats));
        for (i, a) in p.ripples.iter().enumerate() {
            for b in &p.ripples[i + 1..] {
                assert!((a.angle - b.angle).abs() > 0.5, "ripples {} and {} scroll near alike", a.angle, b.angle);
            }
        }
        // The converted shader's vectors carry them unchanged.
        let mut vectors = Vec::new();
        water_ripples::Ripple::append_layers(&p.ripples, &mut vectors);
        assert_eq!(water_ripples::Ripple::layers(p.ripples.len(), &vectors), p.ripples);
    }

    #[test]
    fn a_converted_level_is_claimed_and_a_halo2_level_is_not() {
        assert!(ConvertedLevel.claims(&level(HALO1_MARKER)));
        assert!(!ConvertedLevel.claims(&level(0)));
        assert!(!ConvertedLevel.claims(&FlatMemory::new(0, 4)), "no lightmap loaded");
    }
}
