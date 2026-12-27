//! The paint of the built level's ground. Halo 2 draws a ground from two
//! pictures and one more, laid once over the level, whose alpha says where
//! each of the two shows. A ground here has up to four materials, so each
//! triangle is given the two that matter on it, and each two get a picture
//! that says which shows:
//!
//! ```text
//! weights, 4 a cell ──► a triangle's two ──► [grass, rock] [grass, dirt] ...
//!        │                                         │
//!        │              overs([grass, rock]) ◄─────┘  alpha: how much is rock
//!        └────────────► the colour of all four ────►  colour, the same in each
//! ```
//!
//! The two pictures that repeat hold no colour of their own but grain, as
//! retail's do, so the colour of a place does not hang on which two its
//! triangle has. What a third material loses is its grain, and where three
//! meet small triangles keep that little ([`Ground::meetings`]).

use forge_shapes::noise::{fbm, hash, signed};

use crate::paint::{FULL, MAX_MATERIALS, Weights};
use crate::pools::{SOAKS, between};
use crate::sheet::{CELL, Ground, SIZE};
use crate::triangles::BlockMesh;

/// Two materials by their places in the paint, the lower first. A place where
/// only one matters has it twice.
pub type Pair = [usize; 2];

/// Under this share a third material is left out of a triangle.
const LITTLE: u32 = FULL as u32 / 12;
/// Texels to the world unit of [`Ground::overs`], and its least and most.
const FINE: f64 = 8.0;
const SIDES: [u32; 2] = [256, 2048];
/// How far the edge between materials wanders, as a share of how mixed a
/// place is, and the size of its bays and of its tufts in world units.
const WANDER: f32 = 1.5;
const BAY: f32 = 2.2;
/// How much less of a place than the most of it a material may be and still
/// show there: the less, the harder the edge between two.
const SOFT: f32 = 1.25;
/// The size of a material's patches of its darker and its lighter tone, and
/// how far into the two they go.
const PATCH: f32 = 11.0;
const TURNS: f32 = 0.9;
/// How uneven the ground's colour is, either way, over [`WIDE`] units, and
/// from texel to texel: a slow change of a dark colour shows as steps in a
/// packed picture when nothing breaks it up.
const UNEVEN: f32 = 0.09;
const WIDE: f32 = 18.0;
const SPECK: f32 = 0.03;
/// How dark ground under water and just over it is.
const WET: f32 = 0.72;
/// The share at which a pair stands in for the materials it has not.
const STAND_IN: f32 = 0.05;

/// How much of a place each material is, by its place in the paint.
type Shares = [f32; MAX_MATERIALS];

/// A material from far off: the darker and the lighter of its colours, 0 to 1
/// a channel, which the ground goes between. The picture that repeats over
/// it is then only its grain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tones(pub [[f32; 3]; 2]);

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

    /// A picture for each of `pairs`, laid once over the whole sheet. Its
    /// colour is the ground's own from far off: every material that
    /// lies there by its share, not just the pair's two, and so the same in
    /// every picture. Its alpha is how much of the pair's second shows. So
    /// where two triangles with other pairs meet, only the grain of the third
    /// material changes, never the colour.
    ///
    /// `tones` are the materials', by their places in the paint; one without
    /// any has no part in the ground. The edges between materials wander in
    /// bays and tufts, as grown ground's do; a place that is all one stays so.
    pub fn overs(&self, pairs: &[Pair], tones: &[Option<Tones>]) -> Vec<Over> {
        let [w, h] = self.cells();
        let side = |cells: usize| ((cells as f64 * CELL * FINE) as u32).next_power_of_two().clamp(SIDES[0], SIDES[1]);
        let (width, height) = (side(w), side(h));
        let corner = self.place(0, 0);
        let water = self.water().map(f64::from);
        let pools = self.dry();
        let texels = (width * height) as usize;
        let mut out: Vec<Vec<u8>> = pairs.iter().map(|_| Vec::with_capacity(texels * 4)).collect();
        for y in 0..height {
            // In cells, from the middle of the first.
            let v = (f64::from(y) + 0.5) / f64::from(height) * h as f64 - 0.5;
            for x in 0..width {
                let u = (f64::from(x) + 0.5) / f64::from(width) * w as f64 - 0.5;
                let at = [corner[0] + (u + 0.5) * CELL, corner[1] + (v + 0.5) * CELL].map(|v| v as f32);
                let shares = self.shares([u, v], at, tones);
                let wide = |seed, over: f32, octaves| fbm(seed, [at[0] / over, at[1] / over, 0.0], octaves);
                let between = (0.5 + TURNS * wide(0x746f_6e65, PATCH, 3)).clamp(0.0, 1.0);
                let mut colour = [0.0f32; 3];
                for (tones, share) in tones.iter().zip(shares) {
                    if let (Some(Tones([dark, light])), true) = (tones, share > 0.0) {
                        colour = std::array::from_fn(|k| colour[k] + share * (dark[k] + (light[k] - dark[k]) * between));
                    }
                }
                let speck = signed(hash(0x7370_6563, x as i32, y as i32, 0));
                let mut level = (1.0 + UNEVEN * wide(0x7769_6465, WIDE, 3)) * (1.0 + SPECK * speck);
                let mut dry = if pools.is_empty() { 1.0 } else { super::pools::between(&pools, [w, h], [u, v]) };
                if let Some(water) = water {
                    let z = self.z((u + 1.0).max(0.0) as usize, (v + 1.0).max(0.0) as usize);
                    dry = dry.min(((f64::from(z) - water) / SOAKS).clamp(0.0, 1.0) as f32);
                }
                level *= WET + (1.0 - WET) * dry;
                let warm = 0.03 * wide(0x7761_726d, WIDE * 1.7, 2);
                let tint = [1.0 + warm, 1.0, 1.0 - warm];
                let colour: [u8; 3] =
                    std::array::from_fn(|k| (colour[k] * tint[k] * level * 255.0).round().clamp(0.0, 255.0) as u8);
                for (pair, rgba) in pairs.iter().zip(&mut out) {
                    rgba.extend(colour);
                    rgba.push((second(shares, *pair) * 255.0).round() as u8);
                }
            }
        }
        out.into_iter().map(|rgba| Over { width, height, rgba }).collect()
    }

    /// How much of the ground each material is at `cell`, which is `at` in the
    /// world: they add up to 1.
    fn shares(&self, cell: [f64; 2], at: [f32; 2], tones: &[Option<Tones>]) -> Shares {
        let [w, h] = self.cells();
        let (c, r) = (cell[0].floor(), cell[1].floor());
        let (u, v) = ((cell[0] - c) as f32, (cell[1] - r) as f32);
        let mut mixed: Shares = [0.0; MAX_MATERIALS];
        for (dc, dr, part) in
            [(0.0, 0.0, (1.0 - u) * (1.0 - v)), (1.0, 0.0, u * (1.0 - v)), (0.0, 1.0, (1.0 - u) * v), (1.0, 1.0, u * v)]
        {
            let (c, r) = ((c + dc).max(0.0) as usize, (r + dr).max(0.0) as usize);
            for (k, weight) in self.weights(c.min(w - 1), r.min(h - 1)).into_iter().enumerate() {
                if matches!(tones.get(k), Some(Some(_))) {
                    mixed[k] += f32::from(weight) / f32::from(FULL) * part;
                }
            }
        }
        let first = tones.iter().position(Option::is_some).unwrap_or(0);
        let mixed = whole(mixed, first);
        if mixed.iter().any(|&share| share >= 1.0) {
            return mixed;
        }
        // Each leans into the others where it is mixed, most where it is half
        // of what is there, and nowhere that it is not.
        let leant: Shares = std::array::from_fn(|k| {
            let room = 2.0 * mixed[k].min(1.0 - mixed[k]);
            if room <= 0.0 {
                return mixed[k];
            }
            let edge = fbm(0x6564_6765 + 0x101 * k as u32, [at[0] / BAY, at[1] / BAY, 0.0], 3);
            (mixed[k] + edge * WANDER * 0.5 * room).max(0.0)
        });
        let most = leant.iter().copied().fold(0.0, f32::max);
        whole(leant.map(|share| share * (share - most + SOFT).max(0.0)), first)
    }

    /// How often a picture `across` world units wide repeats over the sheet
    /// along x and y.
    pub fn repeats(&self, across: f32) -> [u32; 2] {
        self.blocks().map(|n| ((n as f64 * SIZE / f64::from(across)).round() as u32).max(1))
    }
}

/// `shares` made to add up to 1; all of it is `first` when there is nothing.
fn whole(shares: Shares, first: usize) -> Shares {
    let sum: f32 = shares.iter().sum();
    match sum > 0.0 {
        true => shares.map(|share| share / sum),
        false => std::array::from_fn(|k| if k == first { 1.0 } else { 0.0 }),
    }
}

/// How much of what `pair` shows is its second. Where neither lies it is
/// half of each, and it comes to that without a step.
fn second(shares: Shares, [a, b]: Pair) -> f32 {
    if a == b {
        return 0.0;
    }
    let rest = STAND_IN * (1.0 - shares[a] - shares[b]).max(0.0);
    let all = shares[a] + shares[b] + rest;
    if all > 0.0 { (shares[b] + rest / 2.0) / all } else { 0.0 }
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
