//! A water pack's waves for the simulation (docs/engine/native-render/water.md,
//! "Waves as simulation state"): the pack's surfaces and the look's
//! displacement array, read on the CPU into a [`sim_core::water::WaveBody`]
//! that answers the height and normal of the surface at a point and a game
//! tick, and the water's clock ([`time_at`]).
//!
//! Nothing here names a game: a game's loader hands over the pack and
//! texture pack it already read for drawing, and registers the body.

use std::collections::HashMap;
use std::sync::Arc;

use level_packs::{
    texture_pack::{Pack as Textures, Texture},
    water_pack::{Look, Pack, map, param},
};
use sim_core::water::{Corner, Shape, Texels, WaveBody, WaveLook, WaveSurface};

pub use sim_core::water::{TICKS_PER_SECOND, bodies, game_seconds};

/// The water's animation clock at game tick `tick`, in seconds: what the
/// look block steps its slices and scrolls to. A function of the tick
/// alone, so a paused game holds its water, a replay replays it and every
/// peer reads the same time.
pub fn time_at(tick: u32) -> f32 {
    game_seconds(tick)
}

/// A stacked texture's RGBA8 level 0 as slices: `layers` of 0 means an
/// array whose slices are its height over its width.
fn texels(t: &Texture, layers: u8, wrap: bool) -> Option<Texels> {
    let rgba = t.rgba_levels().into_iter().next()?;
    let n = if layers == 0 { (t.height / t.width.max(1)).max(1) } else { u32::from(layers) };
    Texels::new(t.width, t.height / n, n, rgba, wrap)
}

/// The wave values of `look`, from its pack values.
pub fn wave_look(look: &Look) -> WaveLook {
    let p = &look.params;
    let at = |i: usize, n: usize| -> Vec<f32> { p[i..i + n].to_vec() };
    let four = |i: usize| -> [f32; 4] { at(i, 4).try_into().expect("4") };
    WaveLook {
        displ_xform: four(param::DISPLACEMENT_XFORM),
        displ_scroll: [p[param::DISPLACEMENT_SCROLL], p[param::DISPLACEMENT_SCROLL + 1]],
        slope_xform: four(param::SLOPE_XFORM),
        slope_scroll: [p[param::SLOPE_SCROLL], p[param::SLOPE_SCROLL + 1]],
        range: [p[param::DISPLACEMENT_RANGE], p[param::DISPLACEMENT_RANGE + 1], p[param::DISPLACEMENT_RANGE + 2]],
        heights: [p[param::WAVE_HEIGHT], p[param::WAVE_HEIGHT_AUX]],
        chop: [p[param::CHOPPINESS], p[param::CHOPPINESS + 1], p[param::CHOPPINESS + 2]],
        periods: [p[param::TIME_WARP_PERIOD], p[param::TIME_WARP_AUX_PERIOD]],
    }
}

/// The body of `pack`'s water, its looks' maps from `textures`, and the
/// surfaces left out (a look whose displacement array or painted shape map
/// the textures do not hold).
pub fn body(pack: &Pack, textures: &Textures) -> (WaveBody, usize) {
    // One look's maps, read once for every surface that draws with it.
    let mut looks: HashMap<u16, Option<(WaveLook, Arc<Texels>, Shape)>> = HashMap::new();
    let mut skipped = 0;
    let mut surfaces = Vec::new();
    for s in &pack.surfaces {
        let read = looks.entry(s.look).or_insert_with(|| {
            let look = pack.looks.get(usize::from(s.look))?;
            let m = look.maps[map::DISPLACEMENT];
            let array = texels(textures.get(m.key)?, m.layers, !m.clamp)?;
            let shape = match look.options.global_shape {
                1 => {
                    let sm = look.maps[map::SHAPE];
                    Shape::Painted(texels(textures.get(sm.key)?, 1, !sm.clamp)?)
                }
                2 => Shape::Depth(look.params[param::GLOBALSHAPE_INFLUENCE_DEPTH]),
                _ => Shape::None,
            };
            Some((wave_look(look), Arc::new(array), shape))
        });
        let Some((look, array, shape)) = read.clone() else {
            skipped += 1;
            continue;
        };
        surfaces.push(WaveSurface {
            look,
            array,
            shape,
            corners: s
                .vertices
                .iter()
                .map(|v| Corner { position: v.position, normal: v.normal, uv: v.uv, amplitude: v.water[0], depth: v.water[1], shape_uv: [v.water[6], v.water[7]] })
                .collect(),
            triangles: s.triangles.clone(),
        });
    }
    (WaveBody { surfaces }, skipped)
}

/// Registers `pack`'s waves in the simulation's bodies of water
/// ([`bodies`]) and returns how many surfaces were left out. A level with
/// no water registers nothing.
pub fn register(pack: &Pack, textures: &Textures) -> usize {
    let (body, skipped) = body(pack, textures);
    if !body.surfaces.is_empty() {
        bodies().register(Arc::new(body.indexed()));
    }
    skipped
}

#[cfg(test)]
mod tests {
    use level_packs::texture_pack::{Curve, Format};
    use level_packs::water_pack::{MAPS, MapRef, Options, Surface, Vertex};
    use sim_core::water::WaveSurfaces;

    use super::super::reference::{Wave, displace, displacement_texel};
    use super::*;

    const KEY: u64 = 0xd15b;

    /// A 2x2-texel, two-slice array: slice 0 blue 0, slice 1 blue 255.
    fn array() -> Texture {
        let mut levels = Vec::new();
        let mut level0 = Vec::new();
        for slice in 0..2u8 {
            for _ in 0..4 {
                level0.extend_from_slice(&[0, 0, if slice == 0 { 0 } else { 255 }, 255]);
            }
        }
        levels.push(level0);
        Texture { key: KEY, width: 2, height: 4, format: Format::Rgba8, curve: Curve::Linear, levels }
    }

    fn pack() -> (Pack, Textures) {
        let mut params = [0.0; param::COUNT];
        params[param::DISPLACEMENT_XFORM..param::DISPLACEMENT_XFORM + 4].copy_from_slice(&[4.0, 4.0, 0.0, 0.0]);
        params[param::SLOPE_XFORM..param::SLOPE_XFORM + 4].copy_from_slice(&[2.0, 2.0, 0.25, 0.5]);
        params[param::SLOPE_SCROLL..param::SLOPE_SCROLL + 2].copy_from_slice(&[0.1, -0.2]);
        params[param::DISPLACEMENT_RANGE..param::DISPLACEMENT_RANGE + 3].copy_from_slice(&[1.0, 1.0, 2.0]);
        params[param::WAVE_HEIGHT] = 1.0;
        params[param::WAVE_HEIGHT_AUX] = 0.5;
        params[param::CHOPPINESS..param::CHOPPINESS + 3].copy_from_slice(&[1.0, 1.0, 1.0]);
        params[param::TIME_WARP_PERIOD] = 4.0;
        params[param::TIME_WARP_AUX_PERIOD] = 5.0;
        let mut maps = [MapRef::default(); MAPS];
        maps[map::DISPLACEMENT] = MapRef { key: KEY, layers: 0, ..Default::default() };
        let look = Look { name: "w".into(), options: Options::default(), params, maps };
        let vertex = |x: f32, y: f32| Vertex { position: [x, y, 10.0], uv: [x, y], normal: [0.0, 0.0, 1.0], water: [3.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], ..Default::default() };
        let surface = Surface {
            look: 0,
            page: -1,
            cluster: 0,
            vertices: vec![vertex(0.0, 0.0), vertex(8.0, 0.0), vertex(0.0, 8.0), vertex(8.0, 8.0)],
            triangles: vec![[0, 1, 2], [3, 2, 1]],
        };
        (Pack { structure_checksum: 1, looks: vec![look], surfaces: vec![surface], ..Default::default() }, Textures { structure_checksum: 1, textures: vec![array()] })
    }

    /// The slice position `t` of a cycle `period` seconds long: the blue
    /// of the two-slice array there, 0 at slice 0 and 1 at slice 1, the
    /// slices mixed and wrapped.
    fn blue(position: f32) -> f32 {
        let s = position.fract() * 2.0;
        let (lo, f) = (s.floor() as usize % 2, s.fract());
        let v = |k: usize| if k == 0 { 0.0 } else { 1.0 };
        v(lo) + (v((lo + 1) % 2) - v(lo)) * f
    }

    /// The query against the CPU reference at fixed ticks: the surface's
    /// z plus the reference's displacement of the two fetches the slices
    /// of that time pick.
    #[test]
    fn the_height_query_follows_the_reference_at_fixed_ticks() {
        let (water, textures) = pack();
        let (body, skipped) = body(&water, &textures);
        assert_eq!(skipped, 0);
        for tick in [0u32, 30, 75, 120, 301] {
            let seconds = game_seconds(tick);
            let up = |period: f32| displacement_texel([0.0, 0.0, blue((seconds / period).fract())], [1.0, 1.0, 2.0])[2];
            let want = 10.0 + displace(&Wave { main: [0.0, 0.0, up(4.0)], aux: [0.0, 0.0, up(5.0)], heights: [1.0, 0.5], scale: [4.0, 4.0], amplitude: 3.0, shape: [1.0, 1.0], chop: [1.0; 3] })[2];
            let got = body.sample([3.0, 2.0, 10.0], tick).unwrap();
            assert!((got.height - want).abs() < 1e-4, "tick {tick}: {} against {want}", got.height);
        }
    }

    /// The clock is the tick: one tick, one time; a pause (the same tick)
    /// is the same time; 30 ticks are a second.
    #[test]
    fn the_water_clock_is_the_game_tick() {
        assert_eq!(time_at(90).to_bits(), time_at(90).to_bits());
        assert_eq!(time_at(0), 0.0);
        assert_eq!(time_at(TICKS_PER_SECOND), 1.0);
        assert!(time_at(91) > time_at(90));
    }

    /// A look the textures do not hold leaves its surfaces out, counted.
    #[test]
    fn a_surface_with_no_displacement_map_is_left_out() {
        let (water, mut textures) = pack();
        textures.textures.clear();
        let (body, skipped) = body(&water, &textures);
        assert_eq!((body.surfaces.len(), skipped), (0, 1));
    }

    /// Registering makes the level's waves answer the simulation's depth
    /// test, and a map change clears them.
    #[test]
    fn registered_waves_answer_the_depth_test() {
        let (water, textures) = pack();
        let set = sim_core::water::Bodies::default();
        let (b, _) = body(&water, &textures);
        set.register(Arc::new(b));
        // At tick 0 both slices give -1. With UV scales (4, 4), the
        // rise is -1.5 * 3 / 4 = -1.125 above the surface at ten.
        let below = set.depth([3.0, 2.0, 5.0], 0).unwrap();
        assert!((below - 3.875).abs() < 1e-4, "{below}");
        set.clear();
        assert_eq!(set.depth([3.0, 2.0, 5.0], 0), None);
    }
}
