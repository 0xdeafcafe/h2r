//! Halo 3's water preset for placed water (docs/engine/native-render/water.md,
//! "Presets"): a look on the shared water shader that uses what makes Halo
//! 3's water its own — waves that displace the surface through an animated
//! displacement array, the matching slope array for the main, aux and
//! detail slopes, foam on the crests, the scene behind bent and lost with
//! depth, and the cube's sky and sun spot by Fresnel. Every map is made
//! here from code, so no donor bitmap is needed.
//!
//! The waves are a sum of sines whose wave vectors are whole numbers of
//! cycles across a tile and whose phases turn a whole number of times over
//! the array's slices ([`WAVES`]), so every map tiles and every animation
//! loops without a seam. Each sine is read from one table of [`TABLE`]
//! steps by whole-number indices, so a map is the same bytes on every run.
//!
//! [`make`] answers the look, its maps as slices (the caller stacks them
//! into texture pack entries) and the nine water values every vertex of a
//! placed surface takes.

use level_packs::texture_pack::Curve;
use level_packs::water_pack::{self, Layout, Look, MapRef, Options, param as q};

/// The sine table's steps: one turn. The slope array's side; every other
/// side divides it, so each texel reads the table at a whole index.
pub const TABLE: usize = 128;
/// The displacement array's side: read in the vertex stage, smooth waves.
pub const DISPLACEMENT_SIDE: u32 = 32;
/// The slope array's side.
pub const SLOPE_SIDE: u32 = TABLE as u32;
/// The slices both arrays take: one loop of the animation.
pub const SLICES: u32 = 16;
/// The foam map's and its detail map's sides.
pub const FOAM_SIDE: u32 = 128;
pub const FOAM_DETAIL_SIDE: u32 = 64;
/// The environment cube's face side.
pub const CUBE_SIDE: u32 = 64;

/// The main wave's transform scale: one tile every 16 world units at the
/// placed surface's `UV_PER_UNIT` of 0.5 (**S**).
pub const DISPLACEMENT_SCALE: f32 = 0.125;
/// The vertex amplitude (water value 0): with [`WAVE_HEIGHT`] and
/// [`WAVE_HEIGHT_AUX`] the crests rise at most about 0.12 world units.
// With equal UV scales, the shader divides by DISPLACEMENT_SCALE.
// The preset's normalized amplitude is sqrt(2) / 10.
pub const AMPLITUDE: f32 = std::f32::consts::SQRT_2 * 0.1 * DISPLACEMENT_SCALE;
/// The depth below the surface every vertex takes (water value 1).
pub const DEPTH: f32 = 4.0;
pub const WAVE_HEIGHT: f32 = 0.6;
pub const WAVE_HEIGHT_AUX: f32 = 0.25;
/// Seconds the main and aux waves take through the arrays' slices.
pub const PERIOD: f32 = 8.0;
pub const PERIOD_AUX: f32 = 5.3;
/// The pull towards the crests, as a fraction of the height.
pub const PULL: f32 = 0.6;
/// Where foam starts, as a fraction of the highest the crests can rise.
pub const FOAM_START: f32 = 0.55;

/// One wave: its wave vector in cycles a tile (u, v), the whole turns its
/// phase makes over the [`SLICES`] (positive: the crest moves along the
/// vector), its height, and its phase in table steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wave {
    pub k: [i32; 2],
    pub turns: i32,
    pub height: f32,
    pub phase: usize,
}

/// The waves (**S**: a wind sea along +u with some spread, longer waves
/// faster, `turns` near the deep-water `sqrt(|k|)`). Every `k` stays under
/// the displacement array's half side, so its waves do not alias.
pub const WAVES: [Wave; 9] = [
    Wave { k: [1, 0], turns: 1, height: 1.0, phase: 0 },
    Wave { k: [2, 1], turns: 2, height: 0.55, phase: 37 },
    Wave { k: [2, -1], turns: 2, height: 0.5, phase: 91 },
    Wave { k: [3, 0], turns: 2, height: 0.32, phase: 14 },
    Wave { k: [3, 2], turns: 2, height: 0.24, phase: 66 },
    Wave { k: [4, -3], turns: 2, height: 0.18, phase: 120 },
    Wave { k: [5, 1], turns: 3, height: 0.14, phase: 52 },
    Wave { k: [6, -2], turns: 3, height: 0.11, phase: 8 },
    Wave { k: [7, 4], turns: 3, height: 0.08, phase: 101 },
];

/// One map the look names, as square slices of RGBA8 (the slices of an
/// array, the six faces of a cube, the one image of a flat map).
#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    /// Its slot in [`Look::maps`] (`water_pack::map`).
    pub slot: usize,
    pub side: u32,
    pub slices: Vec<Vec<u8>>,
    pub curve: Curve,
}

/// The preset: the look (its maps keyed `first_key + slot`), the maps, and
/// the nine water values of every vertex.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub look: Look,
    pub maps: Vec<Map>,
    pub water: [f32; 9],
}

fn sines() -> [f32; TABLE] {
    std::array::from_fn(|i| (i as f32 * std::f32::consts::TAU / TABLE as f32).sin())
}

/// The wave's table index at texel `(x, y)` of a map of `side`, slice `s`.
fn index(w: &Wave, x: u32, y: u32, side: u32, s: u32) -> usize {
    let step = (TABLE as u32 / side) as i64;
    let along = (i64::from(w.k[0]) * i64::from(x) + i64::from(w.k[1]) * i64::from(y)) * step;
    let time = i64::from(w.turns) * i64::from(s) * (TABLE as i64 / i64::from(SLICES));
    (along - time + w.phase as i64).rem_euclid(TABLE as i64) as usize
}

/// The field at a texel: the height, then its gradient per tile along u
/// and v, and the Gerstner pull along u and v (towards the crests).
fn field(sin: &[f32; TABLE], x: u32, y: u32, side: u32, s: u32) -> [f32; 5] {
    let mut f = [0.0f32; 5];
    for w in &WAVES {
        let i = index(w, x, y, side, s);
        let (sn, cs) = (sin[i], sin[(i + TABLE / 4) % TABLE]);
        let k = [w.k[0] as f32, w.k[1] as f32];
        let len = (k[0] * k[0] + k[1] * k[1]).sqrt().max(1.0);
        f[0] += w.height * sn;
        f[1] += w.height * std::f32::consts::TAU * k[0] * cs;
        f[2] += w.height * std::f32::consts::TAU * k[1] * cs;
        f[3] -= w.height * k[0] / len * cs;
        f[4] -= w.height * k[1] / len * cs;
    }
    f
}

/// The largest the height can be: the sum of the waves' heights.
fn height_bound() -> f32 {
    WAVES.iter().map(|w| w.height).sum()
}

/// A value in `-1..=1` as the byte of a `0..1` texel.
fn unorm(v: f32) -> u8 {
    ((v.clamp(-1.0, 1.0) * 0.5 + 0.5) * 255.0).round() as u8
}

/// A signed slope in `-1..=1` as the slope array stores it (biased: byte
/// `b` decodes to `(b - 128) / 127`, then the range less half of it, so
/// `d` here is a slope of `d * range / 2`).
fn slope_byte(d: f32) -> u8 {
    (128.0 + 127.0 * (0.5 + d.clamp(-1.0, 1.0) / 2.0)).round() as u8
}

/// The displacement array's slices: green the pull along u (forward), red
/// along v (across), blue the height, each over the bound of its channel,
/// and the three ranges (`param::DISPLACEMENT_RANGE`) that decode them.
fn displacement(sin: &[f32; TABLE]) -> (Vec<Vec<u8>>, [f32; 3]) {
    let side = DISPLACEMENT_SIDE;
    // The pull of every wave is at most its height, so both channels and
    // the height share the bound.
    let h = height_bound();
    let slices = (0..SLICES)
        .map(|s| {
            let mut out = Vec::with_capacity((side * side * 4) as usize);
            for y in 0..side {
                for x in 0..side {
                    let f = field(sin, x, y, side, s);
                    out.extend([unorm(f[4] / h), unorm(f[3] / h), unorm(f[0] / h), 255]);
                }
            }
            out
        })
        .collect();
    // Heights decode to -1..1, the pull to 0.6 of that (the Gerstner
    // steepness, **S**: enough to sharpen the crests, never to loop them).
    (slices, [2.0 * PULL, 2.0 * PULL, 2.0])
}

/// The slope array's slices: minus the gradient (the normal leans away
/// from the rise), over the gradient's bound.
fn slopes(sin: &[f32; TABLE]) -> Vec<Vec<u8>> {
    let side = SLOPE_SIDE;
    let bound: f32 = WAVES.iter().map(|w| w.height * std::f32::consts::TAU * (w.k[0].abs().max(w.k[1].abs())) as f32).sum::<f32>() * 0.5;
    (0..SLICES)
        .map(|s| {
            let mut out = Vec::with_capacity((side * side * 4) as usize);
            for y in 0..side {
                for x in 0..side {
                    let f = field(sin, x, y, side, s);
                    out.extend([slope_byte(-f[1] / bound), slope_byte(-f[2] / bound), 128, 255]);
                }
            }
            out
        })
        .collect()
}

/// A whole-number hash of a lattice point and a seed.
fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65535.0
}

/// Value noise at `(u, v)` (0..1 a tile) on a lattice of `cells` that wraps,
/// so it tiles.
fn noise(u: f32, v: f32, cells: i32, seed: u32) -> f32 {
    let (fx, fy) = (u * cells as f32, v * cells as f32);
    let (x0, y0) = (fx.floor() as i32, fy.floor() as i32);
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let at = |x: i32, y: i32| hash(x.rem_euclid(cells), y.rem_euclid(cells), seed);
    let top = at(x0, y0) + (at(x0 + 1, y0) - at(x0, y0)) * sx;
    let bottom = at(x0, y0 + 1) + (at(x0 + 1, y0 + 1) - at(x0, y0 + 1)) * sx;
    top + (bottom - top) * sy
}

/// Octaves of [`noise`], each twice the cells and half the weight, 0..1.
fn fbm(u: f32, v: f32, cells: i32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut weight, mut total, mut c) = (0.0, 1.0, 0.0, cells);
    for o in 0..octaves {
        sum += noise(u, v, c, seed.wrapping_add(o)) * weight;
        total += weight;
        weight *= 0.5;
        c *= 2;
    }
    sum / total
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The foam map: off-white, its alpha the foam's lace (ridged noise, so
/// it gathers in streaks and cells, not blobs).
fn foam(side: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let (u, v) = (x as f32 / side as f32, y as f32 / side as f32);
            let n = fbm(u, v, 4, 4, 11);
            let ridge = 1.0 - (2.0 * n - 1.0).abs();
            let a = smoothstep(0.82, 0.97, ridge) * (0.55 + 0.45 * fbm(u, v, 8, 2, 23));
            let tone = 0.86 + 0.1 * n;
            out.extend([(tone * 255.0) as u8, (tone * 0.99 * 255.0) as u8, (tone * 0.97 * 255.0) as u8, (a * 255.0).round() as u8]);
        }
    }
    out
}

/// The foam detail: white, its alpha a fine broken grain that thins the
/// foam into bubbles.
fn foam_detail(side: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let (u, v) = (x as f32 / side as f32, y as f32 / side as f32);
            let a = 0.35 + 0.65 * smoothstep(0.3, 0.7, fbm(u, v, 8, 3, 41));
            out.extend([255, 255, 255, (a * 255.0).round() as u8]);
        }
    }
    out
}

/// The direction of cube face `face` (+x -x +y -y +z -z) at its texel
/// `(x, y)` of `side`, unnormalised (the cube's addressing).
pub fn cube_direction(face: usize, x: u32, y: u32, side: u32) -> [f32; 3] {
    let s = 2.0 * (x as f32 + 0.5) / side as f32 - 1.0;
    let t = 2.0 * (y as f32 + 0.5) / side as f32 - 1.0;
    match face {
        0 => [1.0, -t, -s],
        1 => [-1.0, -t, s],
        2 => [s, 1.0, t],
        3 => [s, -1.0, -t],
        4 => [s, -t, 1.0],
        _ => [-s, -t, -1.0],
    }
}

/// The sun's direction (world, z up) and the sky's colours, linear.
pub const SUN: [f32; 3] = [0.62, 0.38, 0.69];
pub const ZENITH: [f32; 3] = [0.10, 0.24, 0.55];
pub const HORIZON: [f32; 3] = [0.52, 0.66, 0.80];
pub const GROUND: [f32; 3] = [0.08, 0.10, 0.11];
/// The cube's alpha off the sun: the look's sunspot cut, so the sky is
/// all sky and only the sun's disc and glow carry a sun spot.
pub const SKY_ALPHA: f32 = 0.8;

/// The environment cube: a clear sky, bright at the horizon, the sun's
/// glow above [`SKY_ALPHA`] in the alpha. Stored as the square root of
/// the linear colour (the shader squares a cube's texels).
fn sky(side: u32) -> Vec<Vec<u8>> {
    let sun = {
        let l = (SUN[0] * SUN[0] + SUN[1] * SUN[1] + SUN[2] * SUN[2]).sqrt();
        SUN.map(|c| c / l)
    };
    (0..6)
        .map(|face| {
            let mut out = Vec::with_capacity((side * side * 4) as usize);
            for y in 0..side {
                for x in 0..side {
                    let d = cube_direction(face, x, y, side);
                    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    let d = d.map(|c| c / l);
                    let up = d[2];
                    let c: [f32; 3] = if up >= 0.0 {
                        let t = up.powf(0.45);
                        std::array::from_fn(|i| HORIZON[i] + (ZENITH[i] - HORIZON[i]) * t)
                    } else {
                        let t = smoothstep(0.0, 0.25, -up);
                        std::array::from_fn(|i| HORIZON[i] * 0.6 + (GROUND[i] - HORIZON[i] * 0.6) * t)
                    };
                    let cos = d[0] * sun[0] + d[1] * sun[1] + d[2] * sun[2];
                    let glow = smoothstep(0.96, 0.9995, cos);
                    let c = c.map(|v| (v + 0.9 * glow).min(1.0).sqrt());
                    let a = SKY_ALPHA + (1.0 - SKY_ALPHA) * glow;
                    out.extend([c[0], c[1], c[2], a].map(|v| (v * 255.0).round() as u8));
                }
            }
            out
        })
        .collect()
}

/// Halo 3's preset, its maps keyed `first_key + slot` (`water_pack::map`).
pub fn make(first_key: u64) -> Style {
    let sin = sines();
    let (displacement_slices, range) = displacement(&sin);
    let mut p = [0.0f32; q::COUNT];
    let mut put = |at: usize, v: &[f32]| p[at..at + v.len()].copy_from_slice(v);
    put(q::SLOPE_RANGE, &[1.0, 1.0]);
    put(q::DISPLACEMENT_XFORM, &[DISPLACEMENT_SCALE, DISPLACEMENT_SCALE, 0.0, 0.0]);
    // The aux wave reads the same arrays across another tile, stretched
    // so its crests never line up with the main's.
    put(q::SLOPE_XFORM, &[0.29, 0.23, 0.37, 0.11]);
    put(q::DETAIL_SLOPE_SCALE, &[4.3, 4.3, 2.0]);
    put(q::DETAIL_SLOPE_STEEPNESS, &[0.18]);
    put(q::DISPLACEMENT_RANGE, &range);
    put(q::WAVE_HEIGHT, &[WAVE_HEIGHT]);
    put(q::WAVE_HEIGHT_AUX, &[WAVE_HEIGHT_AUX]);
    put(q::CHOPPINESS, &[1.3, 0.7, 0.9]);
    put(q::WAVE_VISUAL_DAMPING_DISTANCE, &[60.0]);
    put(q::GLOBALSHAPE_INFLUENCE_DEPTH, &[1.0]);
    put(q::WATERCOLOR_COEFFICIENT, &[1.0]);
    put(q::REFLECTION_COEFFICIENT, &[1.0]);
    put(q::SUNSPOT_CUT, &[SKY_ALPHA]);
    put(q::SHADOW_INTENSITY_MARK, &[0.25]);
    put(q::REFRACTION_TEXCOORD_SHIFT, &[0.04]);
    put(q::WATER_MURKINESS, &[0.45]);
    put(q::REFRACTION_EXTINCT_DISTANCE, &[300.0]);
    put(q::MINIMAL_WAVE_DISTURBANCE, &[0.25]);
    put(q::REFRACTION_DEPTH_DOMINANT_RATIO, &[0.5]);
    put(q::BANKALPHA_INFLUENCE_DEPTH, &[0.6]);
    put(q::FRESNEL_COEFFICIENT, &[0.02]);
    put(q::WATER_DIFFUSE, &[0.015, 0.03, 0.03]);
    put(q::FOAM_XFORM, &[0.7, 0.7, 0.0, 0.0]);
    put(q::FOAM_DETAIL_XFORM, &[2.9, 2.9, 0.5, 0.25]);
    put(q::FOAM_HEIGHT, &[FOAM_START * crest_top_x10(&range)]);
    put(q::FOAM_POW, &[1.6]);
    put(q::TIME_WARP_PERIOD, &[PERIOD]);
    put(q::TIME_WARP_AUX_PERIOD, &[PERIOD_AUX]);
    put(q::SLOPE_SCROLL, &[0.011, -0.007]);
    put(q::FOAM_SCROLL, &[0.004, 0.002]);
    put(q::FOAM_DETAIL_SCROLL, &[-0.01, 0.006]);
    put(q::WATER_COLOR_PURE, &[0.012, 0.055, 0.065]);
    let array = |slot: usize| MapRef { key: first_key + slot as u64, layout: Layout::Array, layers: 0, clamp: false };
    let flat = |slot: usize| MapRef { key: first_key + slot as u64, layout: Layout::Flat, layers: 1, clamp: false };
    let mut maps = [MapRef::default(); water_pack::MAPS];
    maps[water_pack::map::DISPLACEMENT] = array(water_pack::map::DISPLACEMENT);
    maps[water_pack::map::SLOPE] = array(water_pack::map::SLOPE);
    maps[water_pack::map::ENVIRONMENT] = MapRef { key: first_key + water_pack::map::ENVIRONMENT as u64, layout: Layout::Cube, layers: 6, clamp: true };
    maps[water_pack::map::FOAM] = flat(water_pack::map::FOAM);
    maps[water_pack::map::FOAM_DETAIL] = flat(water_pack::map::FOAM_DETAIL);
    let options = Options { global_shape: 0, foam: 1, reflection: 1, refraction: 1, bank_alpha: 0, watercolor: 0, no_dynamic_lights: false, cube_reflection: false };
    let look = Look { name: "halo3".to_owned(), options, params: p, maps };
    let map = |slot, side, slices| Map { slot, side, slices, curve: Curve::Linear };
    let maps = vec![
        map(water_pack::map::DISPLACEMENT, DISPLACEMENT_SIDE, displacement_slices),
        map(water_pack::map::SLOPE, SLOPE_SIDE, slopes(&sin)),
        map(water_pack::map::ENVIRONMENT, CUBE_SIDE, sky(CUBE_SIDE)),
        map(water_pack::map::FOAM, FOAM_SIDE, vec![foam(FOAM_SIDE)]),
        map(water_pack::map::FOAM_DETAIL, FOAM_DETAIL_SIDE, vec![foam_detail(FOAM_DETAIL_SIDE)]),
    ];
    Style { look, maps, water: [AMPLITUDE, DEPTH, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.0] }
}

/// The most the crests rise, times 10, as `water.wgsl`'s vertex stage
/// works it out for the foam (`top`), on full shape.
fn crest_top_x10(range: &[f32; 3]) -> f32 {
    10.0 * 0.5 * AMPLITUDE * range[2] * (WAVE_HEIGHT + WAVE_HEIGHT_AUX) / DISPLACEMENT_SCALE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(s: &Style, slot: usize) -> &Map {
        s.maps.iter().find(|m| m.slot == slot).unwrap()
    }

    /// Two makes are the same bytes; the keys are the first key plus the
    /// slot, inside the 16 the caller reserves.
    #[test]
    fn the_preset_is_deterministic_and_keyed_by_slot() {
        let (a, b) = (make(1000), make(1000));
        assert_eq!(a, b);
        for (k, m) in a.look.maps.iter().enumerate() {
            if m.layout != Layout::None {
                assert_eq!(m.key, 1000 + k as u64);
                assert!(a.maps.iter().any(|x| x.slot == k), "slot {k} has its slices");
            }
        }
        assert!(a.look.maps.iter().all(|m| m.key < 1016));
        assert!(a.look.params.iter().all(|v| v.is_finite()));
    }

    /// Every map is square slices of its side; the arrays have one loop of
    /// slices and the cube six faces.
    #[test]
    fn every_map_is_whole_square_slices() {
        let s = make(0);
        for m in &s.maps {
            for sl in &m.slices {
                assert_eq!(sl.len(), (m.side * m.side * 4) as usize, "slot {}", m.slot);
            }
        }
        assert_eq!(slot(&s, water_pack::map::DISPLACEMENT).slices.len(), SLICES as usize);
        assert_eq!(slot(&s, water_pack::map::SLOPE).slices.len(), SLICES as usize);
        assert_eq!(slot(&s, water_pack::map::ENVIRONMENT).slices.len(), 6);
    }

    /// The waves fit the arrays: no wave aliases in the displacement array,
    /// and the animation loops (the slice after the last is the first).
    #[test]
    fn the_waves_tile_and_loop() {
        let half = DISPLACEMENT_SIDE as i32 / 2;
        assert!(WAVES.iter().all(|w| w.k[0].abs() < half && w.k[1].abs() < half));
        let sin = sines();
        for w in &WAVES {
            for (x, y) in [(0, 0), (5, 9), (31, 17)] {
                assert_eq!(index(w, x, y, DISPLACEMENT_SIDE, 0), index(w, x, y, DISPLACEMENT_SIDE, SLICES));
                assert_eq!(index(w, x, y, DISPLACEMENT_SIDE, 3), index(w, x + DISPLACEMENT_SIDE, y, DISPLACEMENT_SIDE, 3), "tiles along u");
            }
        }
        // The same point of the slope array and the displacement array has
        // the same height: one wave field, two resolutions.
        let a = field(&sin, 8, 4, DISPLACEMENT_SIDE, 5);
        let b = field(&sin, 32, 16, SLOPE_SIDE, 5);
        assert!((a[0] - b[0]).abs() < 1e-5);
    }

    /// The waves move: slices differ, and the height spans most of its
    /// range (the bytes are not flat).
    #[test]
    fn the_waves_move_and_fill_their_range() {
        let s = make(0);
        let d = &slot(&s, water_pack::map::DISPLACEMENT).slices;
        assert_ne!(d[0], d[4]);
        let blues: Vec<u8> = d[0].chunks_exact(4).map(|t| t[2]).collect();
        let (lo, hi) = (*blues.iter().min().unwrap(), *blues.iter().max().unwrap());
        assert!(hi - lo > 120, "height bytes span {lo}..{hi}");
        // The slope array decodes inside the range: bytes 128..=255.
        let sl = &slot(&s, water_pack::map::SLOPE).slices[0];
        assert!(sl.chunks_exact(4).all(|t| t[0] >= 128 && t[1] >= 128 && t[2] == 128));
    }

    /// The crests rise a tasteful amount, and foam starts below the top so
    /// some crests foam.
    #[test]
    fn the_crests_rise_a_little_and_foam() {
        let s = make(0);
        let p = &s.look.params;
        let scale = (p[q::DISPLACEMENT_XFORM] * p[q::DISPLACEMENT_XFORM + 1]).abs().sqrt();
        let rise = 0.5 * p[q::DISPLACEMENT_RANGE + 2] * (p[q::WAVE_HEIGHT] + p[q::WAVE_HEIGHT_AUX]) * s.water[0] / scale;
        assert!((rise - 0.120_208_15).abs() < 1e-6, "crests rise {rise} units");
        assert!((p[q::FOAM_HEIGHT] - FOAM_START * 10.0 * rise).abs() < 1e-6);
        assert!(p[q::FOAM_HEIGHT] > 0.0 && p[q::FOAM_HEIGHT] < 10.0 * rise);
        assert_eq!(s.look.options.foam, 1);
        assert_eq!(s.look.options.refraction, 1);
        assert!(!s.look.options.cube_reflection);
    }

    /// The sky is bright at the horizon, blue at the zenith, and only the
    /// sun's glow has alpha above the sunspot cut.
    #[test]
    fn the_sky_has_a_sun_spot_only_at_the_sun() {
        let s = make(0);
        let faces = &slot(&s, water_pack::map::ENVIRONMENT).slices;
        let cut = (SKY_ALPHA * 255.0).round() as u8;
        let up = &faces[4];
        let c = (CUBE_SIDE / 2 * CUBE_SIDE + CUBE_SIDE / 2) as usize * 4;
        assert!(up[c + 2] > up[c], "the zenith is blue");
        assert_eq!(up[c + 3], cut, "the zenith is sky, no sun");
        let sunny = faces.iter().flat_map(|f| f.chunks_exact(4)).filter(|t| t[3] > cut + 10).count();
        let all = faces.iter().map(|f| f.len() / 4).sum::<usize>();
        assert!(sunny > 0 && sunny < all / 20, "{sunny} sun texels of {all}");
    }

    /// The foam map has lace (some texels clear, some foamed) and the
    /// maps tile: the noise lattice wraps.
    #[test]
    fn the_foam_has_lace_and_tiles() {
        let f = foam(FOAM_SIDE);
        let a: Vec<u8> = f.chunks_exact(4).map(|t| t[3]).collect();
        assert!(a.iter().any(|&v| v < 10) && a.iter().any(|&v| v > 120));
        assert!((noise(0.0, 0.3, 4, 1) - noise(1.0, 0.3, 4, 1)).abs() < 1e-6);
        assert!((noise(0.7, 0.0, 8, 2) - noise(0.7, 1.0, 8, 2)).abs() < 1e-6);
    }
}
