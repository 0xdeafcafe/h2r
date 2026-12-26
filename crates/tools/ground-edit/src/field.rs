//! A part of the sheet on its own, for work that goes over it many times:
//! heights between the sheet's whole ones, and how freely each may move.

use crate::area::Area;
use crate::join::keeper;
use crate::rain::Rock;
use crate::sheet::{CELL, Draft, Ground, Z_UNITS};
use crate::swath::steps;
use crate::{Error, Result, bad};

/// Height units a cell's side is long.
const RUN: f64 = CELL * Z_UNITS;
/// Samples round the area that are read and never moved.
const ROUND: usize = 2;

/// [`nearest`] when there is nothing to be near to.
pub(crate) const NONE: i64 = i64::MAX;

/// For each point of a grid, row by row, the square of the distance to the
/// nearest that is `hit`, in points; 0 at one, [`NONE`] when there is none.
pub(crate) fn nearest(size: [usize; 2], hit: impl Fn([usize; 2]) -> bool) -> Vec<i64> {
    // Further than any sheet is wide.
    const FAR: i64 = 1 << 16;
    let [w, h] = size;
    // Up and down each column first, then along each row the lowest of the
    // parabolas the columns give (Meijster's distance transform).
    let mut up = vec![FAR; w * h];
    for r in 0..h {
        for c in 0..w {
            up[r * w + c] = if hit([c, r]) {
                0
            } else if r > 0 {
                (up[(r - 1) * w + c] + 1).min(FAR)
            } else {
                FAR
            };
        }
    }
    for i in (0..w * (h - 1)).rev() {
        up[i] = up[i].min(up[i + w] + 1);
    }
    let mut out = vec![0; w * h];
    // Each parabola on the lower edge, and the first point it is lowest at.
    let mut edge: Vec<(usize, usize)> = Vec::with_capacity(w);
    for r in 0..h {
        let row = &up[r * w..(r + 1) * w];
        let of = |x: usize, i: usize| (x as i64 - i as i64).pow(2) + row[i] * row[i];
        edge.clear();
        for u in 0..w {
            while edge.last().is_some_and(|&(i, from)| of(from, i) > of(from, u)) {
                edge.pop();
            }
            match edge.last() {
                None => edge.push((u, 0)),
                Some(&(i, _)) => {
                    let (a, b) = (i as i64, u as i64);
                    let meet = (b * b - a * a + row[u] * row[u] - row[i] * row[i]).div_euclid(2 * (b - a)) + 1;
                    if meet < w as i64 {
                        edge.push((u, meet as usize));
                    }
                }
            }
        }
        for x in (0..w).rev() {
            let Some(&(i, from)) = edge.last() else { break };
            let d = of(x, i);
            out[r * w + x] = if d >= FAR * FAR { NONE } else { d };
            if x == from {
                edge.pop();
            }
        }
    }
    out
}

/// 0 at 0 and below, 1 at 1 and above, and level at both.
pub(crate) fn smooth(t: f64) -> f64 {
    let t = t.max(0.0).min(1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A box of samples round an area.
#[derive(Clone, Debug)]
pub(crate) struct Field {
    /// The sheet's sample at the box's south-west corner.
    first: [usize; 2],
    pub size: [usize; 2],
    /// Heights, in cells: 1 is as high as a cell is wide, so the difference
    /// of two neighbours is the slope between them.
    pub at: Vec<f64>,
    /// The heights weather begins from.
    from: Vec<f64>,
    /// How much of the way from `from` to `at` the ground goes, 0 to 1: it
    /// eases to 0 at the area's edge, at locked ground and at joins. Easing
    /// each move instead would only slow them: over many steps they add up to
    /// the whole way, and leave a ledge at the edge.
    pub gives: Vec<f64>,
    /// Those that move at all.
    pub moving: Vec<u32>,
    /// What the ground was last given, in height units.
    given: Vec<i32>,
    /// What rain finds at each sample, worked out by the first that falls.
    pub rock: Vec<Rock>,
}

impl Field {
    /// The part of `base` in `area`, moving fully from `soft` world units in
    /// from its edge, and from as far off anything that is kept.
    pub fn new(base: &Ground, area: &Area, soft: f64) -> Result<Field> {
        let shape = area.shape()?;
        let (lo, hi) = shape.bounds(base);
        let (origin, whole) = (base.origin(), [base.columns(), base.rows()]);
        let span = |a: usize| steps(lo[a], hi[a], origin[a], CELL, whole[a]);
        let (Some(across), Some(up)) = (span(0), span(1)) else {
            return Err(bad("area", "it is off the ground"));
        };
        let first = [across.0.saturating_sub(ROUND), up.0.saturating_sub(ROUND)];
        let size = [
            (across.1 + ROUND).min(whole[0] - 1) + 1 - first[0],
            (up.1 + ROUND).min(whole[1] - 1) + 1 - first[1],
        ];
        let kept = keeper(base);
        let off = nearest(size, |[c, r]| {
            let (c, r) = (first[0] + c, first[1] + r);
            base.locked(c, r) || kept(base.place(c, r))
        });
        let mut out =
            Field { first, size, at: vec![], from: vec![], gives: vec![], moving: vec![], given: vec![], rock: vec![] };
        for (i, &off) in off.iter().enumerate() {
            let [c, r] = out.sample(i);
            let clear = match off {
                0 => 0.0,
                NONE => 1.0,
                d if soft > 0.0 => smooth((d as f64).sqrt() * CELL / soft),
                _ => 1.0,
            };
            let gives = shape.weight(base.place(c, r), soft) * clear;
            if gives > 0.0 {
                out.moving.push(i as u32);
            }
            out.gives.push(gives);
            out.given.push(base.height(c, r));
            out.at.push(f64::from(base.height(c, r)) / RUN);
        }
        if out.moving.is_empty() {
            return Err(bad("area", "there is no ground in it that may move"));
        }
        out.from.clone_from(&out.at);
        Ok(out)
    }

    /// The sheet's sample at place `i` of the box.
    pub fn sample(&self, i: usize) -> [usize; 2] {
        [self.first[0] + i % self.size[0], self.first[1] + i / self.size[0]]
    }

    /// The heights as they are now, for the sheet; `Stale` when it is not as
    /// this field left it.
    pub fn draft(&self, ground: &Ground) -> Result<Draft> {
        let mut out = Draft { visited: self.moving.len(), ..Draft::default() };
        for &i in &self.moving {
            let [c, r] = self.sample(i as usize);
            if ground.height(c, r) != self.given[i as usize] {
                return Err(Error::Stale);
            }
            let h = self.units(i as usize);
            if h != self.given[i as usize] {
                out.heights.push((ground.sample_index(c, r) as u32, h));
            }
        }
        Ok(out)
    }

    /// Remembers that the ground has taken [`Field::draft`].
    pub fn taken(&mut self) {
        for k in 0..self.moving.len() {
            let i = self.moving[k] as usize;
            self.given[i] = self.units(i);
        }
    }

    /// Puts sample `i` at a height, for weather to begin from.
    pub fn put(&mut self, i: usize, height: f64) {
        self.at[i] = height;
        self.from[i] = height;
    }

    /// Whether sample `i` moves at all.
    pub fn moves(&self, i: usize) -> bool {
        self.gives[i] > 0.0
    }

    fn units(&self, i: usize) -> i32 {
        ((self.from[i] + (self.at[i] - self.from[i]) * self.gives[i]) * RUN).round() as i32
    }
}
