//! The paint of the built level's ground. Halo 2 draws a ground from two
//! pictures and one more, laid once over the level, whose alpha says where
//! each of the two shows. A ground here has up to four materials, so each
//! triangle is given the two that matter on it, and each two get a picture
//! that says which shows:
//!
//! ```text
//! weights, 4 a cell ──► a triangle's two ──► [grass, rock] [grass, dirt] ...
//!                                                  │
//!                       over([grass, rock]) ◄──────┘  colour: twice it is
//!                         the ground's own unevenness; alpha: how much rock
//! ```
//!
//! Where three meet, small triangles keep what is left out small
//! ([`Ground::meetings`]).

use forge_shapes::noise::fbm;

use crate::paint::{FULL, MAX_MATERIALS, Weights};
use crate::sheet::{CELL, Ground, SIZE};
use crate::triangles::BlockMesh;

/// Two materials by their places in the paint, the lower first. A place where
/// only one matters has it twice.
pub type Pair = [usize; 2];

/// Under this share a third material is left out of a triangle.
const LITTLE: u32 = FULL as u32 / 12;
/// Texels to the world unit of [`Ground::over`], and its least and most.
const FINE: f64 = 8.0;
const SIDES: [u32; 2] = [256, 2048];
/// How far the edge between two materials wanders, as a share of how mixed a
/// place is, and the size of its bays and of its tufts in world units.
const WANDER: f32 = 1.5;
const BAY: f32 = 2.2;
/// How uneven the ground's colour is, either way, over [`WIDE`] units.
const UNEVEN: f32 = 0.09;
const WIDE: f32 = 18.0;
/// How dark ground under water and just over it is, and how far over it.
const WET: f32 = 0.72;
const SOAKS: f64 = 0.35;
/// The byte that leaves a picture's colour as it is.
const PLAIN: f32 = 128.0;

/// A picture for a [`Pair`], laid once over the sheet: rows from the corner
/// with the least x and y, along x first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Over {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn two_of(sums: [u32; MAX_MATERIALS]) -> Pair {
    let most = |not: Option<usize>| {
        let from = (0..MAX_MATERIALS).filter(|k| Some(*k) != not);
        from.max_by_key(|&k| (sums[k], MAX_MATERIALS - k)).unwrap_or(0)
    };
    let first = most(None);
    let second = most(Some(first));
    if sums[second] == 0 { [first; 2] } else { [first.min(second), first.max(second)] }
}

impl Ground {
    /// The samples to keep so that triangles are small where three materials
    /// meet, as places in the sheet's rows: for
    /// [`Ground::triangles_keeping`]. Every sample is looked at, since hard
    /// paint meets at a single one, and one in each square of four is kept.
    pub fn meetings(&self) -> Vec<usize> {
        let [w, h] = self.cells();
        // Whether three matter on the cells round a sample.
        let three = |[x, y]: [usize; 2]| {
            let mut sums = [0u32; MAX_MATERIALS];
            for [c, r] in [[x - 1, y - 1], [x, y - 1], [x - 1, y], [x, y]] {
                for (s, v) in sums.iter_mut().zip(self.weights(c, r)) {
                    *s += u32::from(v);
                }
            }
            sums.iter().filter(|&&s| s > 4 * LITTLE).count() > 2
        };
        let mut out = Vec::new();
        for y in (1..h).step_by(2) {
            for x in (1..w).step_by(2) {
                let four = [[x, y], [x + 1, y], [x, y + 1], [x + 1, y + 1]];
                let met = four.into_iter().filter(|[x, y]| *x < w && *y < h).find(|&s| three(s));
                out.extend(met.map(|[x, y]| y * self.columns() + x));
            }
        }
        out
    }

    /// The two materials that matter most on each triangle of `mesh`. One that
    /// matters alone goes with a pair another triangle of the ground has:
    /// [`settle`].
    pub fn pairs(&self, mesh: &BlockMesh) -> Vec<Pair> {
        mesh.triangles.iter().map(|t| two_of(self.sums(t.map(|v| mesh.samples[usize::from(v)])))).collect()
    }

    /// The weights of the cells under a triangle of samples, added up.
    fn sums(&self, t: [[usize; 2]; 3]) -> [u32; MAX_MATERIALS] {
        let mut sums = [0u32; MAX_MATERIALS];
        let mut add = |w: Weights| {
            for (s, v) in sums.iter_mut().zip(w) {
                *s += u32::from(v);
            }
        };
        let [w, h] = self.cells();
        let low = [0, 1].map(|k| t.iter().map(|p| p[k]).min().unwrap_or(0));
        let high = [0, 1].map(|k| t.iter().map(|p| p[k]).max().unwrap_or(0));
        // Doubled, so a cell's middle is a whole number.
        let p = t.map(|v| v.map(|k| 2 * k as i64));
        let turn =
            |a: [i64; 2], b: [i64; 2], q: [i64; 2]| (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]);
        for r in low[1]..high[1].min(h) {
            for c in low[0]..high[0].min(w) {
                let q = [2 * c as i64 + 1, 2 * r as i64 + 1];
                if (0..3).all(|k| turn(p[k], p[(k + 1) % 3], q) >= 0) {
                    add(self.weights(c, r));
                }
            }
        }
        sums
    }

    /// The picture that lays `pair` over the whole sheet: alpha is how much of
    /// the second shows, and the colour, doubled, how the ground's own changes
    /// from place to place. The edge between the two wanders in bays and
    /// tufts, as grown ground's does; a place that is all one stays so.
    pub fn over(&self, pair: Pair) -> Over {
        let [w, h] = self.cells();
        let side = |cells: usize| ((cells as f64 * CELL * FINE) as u32).next_power_of_two().clamp(SIDES[0], SIDES[1]);
        let (width, height) = (side(w), side(h));
        let share = |c: usize, r: usize| -> Option<f32> {
            let v = self.weights(c, r);
            let (a, b) = (f32::from(v[pair[0]]), f32::from(v[pair[1]]));
            (a + b > 0.0).then(|| if pair[0] == pair[1] { 0.0 } else { b / (a + b) })
        };
        let shares: Vec<Option<f32>> = (0..w * h).map(|i| share(i % w, i / w)).collect();
        let corner = self.place(0, 0);
        let water = self.water().map(f64::from);
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            // In cells, from the middle of the first.
            let v = (f64::from(y) + 0.5) / f64::from(height) * h as f64 - 0.5;
            for x in 0..width {
                let u = (f64::from(x) + 0.5) / f64::from(width) * w as f64 - 0.5;
                let at = [corner[0] + (u + 0.5) * CELL, corner[1] + (v + 0.5) * CELL].map(|v| v as f32);
                let mixed = between(&shares, [w, h], [u, v]);
                // 0 where the place is all one, most where it is half of each.
                let room = 2.0 * mixed.min(1.0 - mixed);
                let edge = if room > 0.0 { fbm(0x6564_6765, [at[0] / BAY, at[1] / BAY, 0.0], 4) } else { 0.0 };
                let alpha = (mixed + edge * WANDER * 0.5 * room).clamp(0.0, 1.0);
                let uneven = fbm(0x7769_6465, [at[0] / WIDE, at[1] / WIDE, 0.0], 3).clamp(-1.0, 1.0);
                let warm = fbm(0x7761_726d, [at[0] / WIDE / 1.7, at[1] / WIDE / 1.7, 0.0], 2).clamp(-1.0, 1.0);
                let mut level = PLAIN * (1.0 + UNEVEN * uneven);
                if let Some(water) = water {
                    let z = self.z((u + 1.0).max(0.0) as usize, (v + 1.0).max(0.0) as usize);
                    let dry = ((f64::from(z) - water) / SOAKS).clamp(0.0, 1.0) as f32;
                    level *= WET + (1.0 - WET) * dry;
                }
                let tint = [1.0 + 0.03 * warm, 1.0, 1.0 - 0.03 * warm];
                rgba.extend(tint.map(|t| (level * t).round().clamp(0.0, 255.0) as u8));
                rgba.push((alpha * 255.0).round() as u8);
            }
        }
        Over { width, height, rgba }
    }

    /// How often a picture `across` world units wide repeats over the sheet
    /// along x and y.
    pub fn repeats(&self, across: f32) -> [u32; 2] {
        self.blocks().map(|n| ((n as f64 * SIZE / f64::from(across)).round() as u32).max(1))
    }
}

/// Between the cells round `at`; one that has neither of the two is not asked.
fn between(shares: &[Option<f32>], [w, h]: [usize; 2], at: [f64; 2]) -> f32 {
    let (c, r) = (at[0].floor(), at[1].floor());
    let (u, v) = ((at[0] - c) as f32, (at[1] - r) as f32);
    let (mut sum, mut all) = (0.0, 0.0);
    for (dc, dr, part) in
        [(0.0, 0.0, (1.0 - u) * (1.0 - v)), (1.0, 0.0, u * (1.0 - v)), (0.0, 1.0, (1.0 - u) * v), (1.0, 1.0, u * v)]
    {
        let (c, r) = ((c + dc).max(0.0) as usize, (r + dr).max(0.0) as usize);
        if let Some(s) = shares[r.min(h - 1) * w + c.min(w - 1)] {
            sum += s * part;
            all += part;
        }
    }
    if all > 0.0 { sum / all } else { 0.0 }
}

/// The pairs a ground is drawn with, and for each of `pairs` which: one
/// material alone goes with any pair it is part of, so there are as few as
/// there can be.
pub fn settle(pairs: &[Pair]) -> (Vec<Pair>, Vec<u16>) {
    let mut used: Vec<Pair> = pairs.iter().copied().filter(|p| p[0] != p[1]).collect();
    used.sort_unstable();
    used.dedup();
    let mut alone: Vec<Pair> =
        pairs.iter().copied().filter(|p| p[0] == p[1] && !used.iter().any(|u| u.contains(&p[0]))).collect();
    alone.sort_unstable();
    alone.dedup();
    used.extend(alone);
    let of = |p: &Pair| {
        let at = used.iter().position(|u| u == p).or_else(|| used.iter().position(|u| u.contains(&p[0])));
        at.unwrap_or(0) as u16
    };
    let of = pairs.iter().map(of).collect();
    (used, of)
}
