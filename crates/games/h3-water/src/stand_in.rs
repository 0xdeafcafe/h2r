//! The maps of Halo 3's water made in code, for a player whose Halo 3 is not
//! imported. The displacement array is the one every placed water has,
//! imported or not: things float on it, so it is the same for every player
//! ([`displacement`]). The settings are Halo 3's, so each map is held to the range the
//! map it stands in for has: its mean and its spread, measured from the
//! imported ones (docs/games/h3/notes/2026-12-29-water-settings.md, "The
//! pictures"). None of a picture is here.
//!
//! The waves are a sum of sines whose wave vectors are whole numbers of
//! cycles across a tile and whose phases turn a whole number of times over
//! the array's slices ([`WAVES`]), so every map tiles and every animation
//! loops without a seam. Each sine is read from one table of [`TABLE`]
//! steps by whole-number indices, so a map is the same bytes on every run.

use level_packs::texture_pack::{Curve, Format, Texture, stacked};

/// The sine table's steps: one turn. The slope array's side; every other
/// side divides it, so each texel reads the table at a whole index.
const TABLE: usize = 128;
/// The displacement array's side: read in the vertex stage, smooth waves.
const DISPLACEMENT_SIDE: u32 = 32;
const SLOPE_SIDE: u32 = TABLE as u32;
/// The slices both arrays take, as Halo 3's: one loop of the animation.
const SLICES: u32 = 16;
const FOAM_SIDE: u32 = 128;
const CUBE_SIDE: u32 = 64;
const RIPPLE_SIDE: u32 = 64;

/// A channel's mean and its standard deviation, in bytes.
type Range = (f32, f32);

/// `wave_test1_displ_water`: across, forward and up.
const DISPLACEMENT: [Range; 3] = [(127.5, 34.78), (127.5, 42.84), (127.5, 40.39)];
/// `wave_test1_slope_water`, biased by 128 as the pack holds it.
const SLOPE: [Range; 2] = [(191.5, 16.65), (191.5, 19.62)];
/// `wave_foam`: its colour, and its alpha.
const FOAM: [Range; 4] = [(195.1, 24.7), (191.2, 26.6), (187.7, 29.3), (167.2, 41.0)];

/// One wave: its wave vector in cycles a tile (u, v), the whole turns its
/// phase makes over the [`SLICES`] (positive: the crest moves along the
/// vector), its height, and its phase in table steps.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wave {
    k: [i32; 2],
    turns: i32,
    height: f32,
    phase: usize,
}

/// The waves (**S**: a wind sea along +u with some spread, longer waves
/// faster, `turns` near the deep-water `sqrt(|k|)`). Every `k` stays under
/// the displacement array's half side, so its waves do not alias.
const WAVES: [Wave; 9] = [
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

/// A map as square slices of RGBA8: an array's slices, a cube's six faces,
/// or the one image of a flat map.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub side: u32,
    pub slices: Vec<Vec<u8>>,
    pub curve: Curve,
}

impl Made {
    fn linear(side: u32, slices: Vec<Vec<u8>>) -> Self {
        Self { side, slices, curve: Curve::Linear }
    }

    /// Stacked under `key`, with its mips.
    pub fn texture(self, key: u64) -> Texture {
        Texture {
            key,
            width: self.side,
            height: self.side * self.slices.len() as u32,
            format: Format::Rgba8,
            curve: self.curve,
            levels: stacked(self.side, &self.slices),
        }
    }
}

fn sines() -> [f32; TABLE] {
    std::array::from_fn(|i| sine(i as f64 / TABLE as f64))
}

/// The sine of `turns` of a whole turn, by its series: sums and products
/// alone, so it is the same bits on every machine. The waves it makes are
/// what the simulation floats things on, and every player's must agree.
fn sine(turns: f64) -> f32 {
    let t = turns - turns.round();
    let t = if t > 0.25 {
        0.5 - t
    } else if t < -0.25 {
        -0.5 - t
    } else {
        t
    };
    let x = t * std::f64::consts::TAU;
    let mut term = x;
    let mut sum = x;
    for n in 1..10u32 {
        term *= -x * x / f64::from(2 * n * (2 * n + 1));
        sum += term;
    }
    sum as f32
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

/// `texels` as bytes, each channel moved and stretched to its range.
fn ranged<const N: usize>(texels: &[[f32; N]], ranges: [Range; N]) -> Vec<[u8; N]> {
    let count = texels.len() as f64;
    let measured: [(f64, f64); N] = std::array::from_fn(|c| {
        let mean = texels.iter().map(|t| f64::from(t[c])).sum::<f64>() / count;
        let spread = texels.iter().map(|t| (f64::from(t[c]) - mean).powi(2)).sum::<f64>() / count;
        (mean, spread.sqrt().max(1e-9))
    });
    let byte = |t: &[f32; N], c: usize| {
        let of_spread = (f64::from(t[c]) - measured[c].0) / measured[c].1;
        (f64::from(ranges[c].0) + of_spread * f64::from(ranges[c].1)).round().clamp(0.0, 255.0) as u8
    };
    texels.iter().map(|t| std::array::from_fn(|c| byte(t, c))).collect()
}

/// `of` at every texel of every slice, slice after slice.
fn waves<const N: usize>(side: u32, of: impl Fn([f32; 5]) -> [f32; N]) -> Vec<[f32; N]> {
    let sin = sines();
    let at = |i: u32| of(field(&sin, i % side, i / side % side, side, i / (side * side)));
    (0..side * side * SLICES).map(at).collect()
}

fn slices(side: u32, texels: impl Iterator<Item = [u8; 4]>) -> Vec<Vec<u8>> {
    let bytes: Vec<u8> = texels.flatten().collect();
    bytes.chunks_exact((side * side * 4) as usize).map(<[u8]>::to_vec).collect()
}

/// The displacement array: red the pull across, green the pull forward, blue
/// the height. What is drawn and what the simulation floats things on.
pub fn displacement() -> Made {
    let texels = ranged(&waves(DISPLACEMENT_SIDE, |f| [f[4], f[3], f[0]]), DISPLACEMENT);
    Made::linear(DISPLACEMENT_SIDE, slices(DISPLACEMENT_SIDE, texels.into_iter().map(|[r, g, b]| [r, g, b, 255])))
}

/// The slope array: minus the gradient, for the normal leans away from the
/// rise. A byte under 128 is below what the biased slope can be.
pub fn slopes() -> Made {
    let texels = ranged(&waves(SLOPE_SIDE, |f| [-f[1], -f[2]]), SLOPE);
    Made::linear(SLOPE_SIDE, slices(SLOPE_SIDE, texels.into_iter().map(|[r, g]| [r.max(128), g.max(128), 0, 255])))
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

/// The foam, which Halo 3 uses for its detail too: off-white, its alpha the
/// streaks and cells it gathers in.
pub fn foam() -> Made {
    let texel = |i: u32| {
        let (u, v) = ((i % FOAM_SIDE) as f32 / FOAM_SIDE as f32, (i / FOAM_SIDE) as f32 / FOAM_SIDE as f32);
        let lace = fbm(u, v, 8, 4, 11);
        [lace, lace, lace, 0.6 * lace + 0.4 * fbm(u, v, 16, 3, 23)]
    };
    let texels: Vec<[f32; 4]> = (0..FOAM_SIDE * FOAM_SIDE).map(texel).collect();
    Made::linear(FOAM_SIDE, slices(FOAM_SIDE, ranged(&texels, FOAM).into_iter()))
}

/// The direction of cube face `face` (+x -x +y -y +z -z) at its texel
/// `(x, y)` of `side`, unnormalised (the cube's addressing).
fn cube_direction(face: u32, x: u32, y: u32, side: u32) -> [f32; 3] {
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

/// The sun's direction (world, z up).
const SUN: [f32; 3] = [0.62, 0.38, 0.69];
/// The sky's colours, linear: as bright as Last Resort's cube is on the whole,
/// and as its brightest twentieth. What is under the horizon is as the zenith, as there.
const ZENITH: [f32; 3] = [0.055, 0.123, 0.180];
const HORIZON: [f32; 3] = [0.203, 0.240, 0.374];
/// The cube's alpha, which over the look's `sunspot_cut` is how much of the
/// sun a texel has: hardly any off the sun, some around it, whole at it.
const SKY_ALPHA: f32 = 11.0 / 255.0;
const GLOW_ALPHA: f32 = 0.2;

/// The reflected sky. Stored as the square root of the linear colour, for the
/// shader squares a cube's texels.
pub fn sky() -> Made {
    let long = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let sun = SUN.map(|c| c / long(SUN));
    let texel = |i: u32| {
        let (face, at) = (i / (CUBE_SIDE * CUBE_SIDE), i % (CUBE_SIDE * CUBE_SIDE));
        let d = cube_direction(face, at % CUBE_SIDE, at / CUBE_SIDE, CUBE_SIDE);
        let d = d.map(|c| c / long(d));
        let band = 1.0 - smoothstep(0.0, 0.55, d[2].abs());
        let near = d[0] * sun[0] + d[1] * sun[1] + d[2] * sun[2];
        let (around, disc) = (smoothstep(0.8, 1.0, near), smoothstep(0.995, 0.9998, near));
        let colour: [f32; 3] = std::array::from_fn(|c| ZENITH[c] + (HORIZON[c] - ZENITH[c]) * band);
        let [r, g, b] = colour.map(|v| (v + 0.9 * disc).min(1.0).sqrt());
        let alpha = SKY_ALPHA + GLOW_ALPHA * around;
        [r, g, b, alpha + (1.0 - alpha) * disc].map(|v| (v * 255.0).round() as u8)
    };
    Made::linear(CUBE_SIDE, slices(CUBE_SIDE, (0..CUBE_SIDE * CUBE_SIDE * 6).map(texel)))
}

/// The three shapes a ripple goes between: rings, more of them each time,
/// still at the rim.
pub fn ripples() -> Made {
    let texel = |i: u32| {
        let side = RIPPLE_SIDE as f32;
        let (slice, at) = (i / (RIPPLE_SIDE * RIPPLE_SIDE), i % (RIPPLE_SIDE * RIPPLE_SIDE));
        let (x, y) = ((at % RIPPLE_SIDE) as f32 + 0.5, (at / RIPPLE_SIDE) as f32 + 0.5);
        let out = (((2.0 * x / side - 1.0).powi(2) + (2.0 * y / side - 1.0).powi(2)).sqrt()).min(1.0);
        let turn = out * std::f32::consts::TAU * (slice as f32 + 1.5);
        let height = -turn.cos() * (1.0 - smoothstep(0.2, 0.95, out));
        let byte = (128.0 + 98.0 * height).round() as u8;
        [byte, byte, byte, 255]
    };
    Made::linear(RIPPLE_SIDE, slices(RIPPLE_SIDE, (0..RIPPLE_SIDE * RIPPLE_SIDE * 3).map(texel)))
}

/// Open water in a shape map: whole waves and no painted foam.
pub fn open_shape() -> Made {
    Made::linear(1, vec![vec![255, 255, 0, 255]])
}

/// Open water in a colour map: `colour` (linear), or white for a look that
/// reads only the alpha, which is whole.
pub fn open_colour(colour: Option<[f32; 3]>) -> Made {
    let Some(colour) = colour else { return Made::linear(1, vec![vec![255; 4]]) };
    let [r, g, b] = colour.map(|c| (c.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8);
    Made { side: 1, slices: vec![vec![r, g, b, 255]], curve: Curve::Gamma2 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mean and standard deviation of each channel.
    fn measured(made: &Made) -> [Range; 4] {
        let texels: Vec<&[u8]> = made.slices.iter().flat_map(|s| s.chunks_exact(4)).collect();
        std::array::from_fn(|c| {
            let mean = texels.iter().map(|t| f64::from(t[c])).sum::<f64>() / texels.len() as f64;
            let spread = texels.iter().map(|t| (f64::from(t[c]) - mean).powi(2)).sum::<f64>() / texels.len() as f64;
            (mean as f32, spread.sqrt() as f32)
        })
    }

    fn near(got: Range, want: Range, by: f32) -> bool {
        (got.0 - want.0).abs() <= by && (got.1 - want.1).abs() <= by
    }

    #[test]
    fn the_sine_is_a_sine() {
        for i in 0..TABLE {
            let want = (i as f64 / TABLE as f64 * std::f64::consts::TAU).sin() as f32;
            assert!((sine(i as f64 / TABLE as f64) - want).abs() < 1e-6, "{i}");
        }
    }

    #[test]
    fn every_map_is_whole_square_slices_and_the_same_each_time() {
        for (make, count) in [(displacement as fn() -> Made, 16), (slopes, 16), (foam, 1), (sky, 6), (ripples, 3), (open_shape, 1)] {
            let made = make();
            assert_eq!(made.slices.len(), count);
            assert!(made.slices.iter().all(|s| s.len() == (made.side * made.side * 4) as usize));
            assert_eq!(made, make());
        }
    }

    /// Halo 3's settings multiply these, so a map with another range would
    /// draw another sea.
    #[test]
    fn the_waves_and_the_foam_have_the_ranges_halo_3_s_have() {
        let (waves, slope, lace) = (measured(&displacement()), measured(&slopes()), measured(&foam()));
        for c in 0..3 {
            assert!(near(waves[c], DISPLACEMENT[c], 1.0), "displacement {c}: {:?}", waves[c]);
        }
        for c in 0..2 {
            assert!(near(slope[c], SLOPE[c], 1.0), "slope {c}: {:?}", slope[c]);
        }
        for c in 0..4 {
            assert!(near(lace[c], FOAM[c], 3.0), "foam {c}: {:?}", lace[c]);
        }
    }

    /// Last Resort's cube: 73, 98, 119 and an alpha of 13, the sun's 255.
    #[test]
    fn the_sky_is_as_bright_as_last_resort_s_with_one_sun() {
        let made = sky();
        for (got, want) in measured(&made).iter().zip([73.2, 97.8, 119.1, 12.7]) {
            assert!((got.0 - want).abs() < 6.0, "{got:?} and {want}");
        }
        let alphas: Vec<u8> = made.slices.iter().flat_map(|s| s.chunks_exact(4)).map(|t| t[3]).collect();
        let whole = alphas.iter().filter(|a| **a > 200).count();
        assert!(whole > 0 && whole < alphas.len() / 500, "{whole} of {}", alphas.len());
    }

    #[test]
    fn the_ripples_are_still_at_the_rim_and_as_deep_as_halo_3_s() {
        for slice in ripples().slices {
            let row = |y: usize| slice[y * 64 * 4..(y + 1) * 64 * 4].chunks_exact(4).map(|t| t[0]).collect::<Vec<_>>();
            assert!(row(0).iter().chain(&row(63)).all(|v| *v == 128));
            let heights: Vec<u8> = slice.chunks_exact(4).map(|t| t[0]).collect();
            let (low, high) = (heights.iter().min().unwrap(), heights.iter().max().unwrap());
            assert!((20..70).contains(low) && (180..245).contains(high), "{low}..{high}");
        }
    }

    /// No wave aliases in the displacement array, and the slice after the
    /// last is the first.
    #[test]
    fn the_waves_tile_and_loop() {
        let half = DISPLACEMENT_SIDE as i32 / 2;
        assert!(WAVES.iter().all(|w| w.k[0].abs() < half && w.k[1].abs() < half));
        for w in &WAVES {
            for (x, y) in [(0, 0), (5, 9), (31, 17)] {
                assert_eq!(index(w, x, y, DISPLACEMENT_SIDE, 0), index(w, x, y, DISPLACEMENT_SIDE, SLICES));
                assert_eq!(index(w, x, y, DISPLACEMENT_SIDE, 3), index(w, x + DISPLACEMENT_SIDE, y, DISPLACEMENT_SIDE, 3));
            }
        }
        // One wave field, two resolutions.
        let sin = sines();
        let (a, b) = (field(&sin, 8, 4, DISPLACEMENT_SIDE, 5), field(&sin, 32, 16, SLOPE_SIDE, 5));
        assert!((a[0] - b[0]).abs() < 1e-5);
        assert!((noise(0.0, 0.3, 4, 1) - noise(1.0, 0.3, 4, 1)).abs() < 1e-6);
    }
}
