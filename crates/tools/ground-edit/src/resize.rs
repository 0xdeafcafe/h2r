//! The sheet made larger or smaller, by whole blocks
//! (docs/apps/studio/ground.md, "Larger and smaller").
//!
//! What stays of the ground is the same to the bit: only the new land and what
//! is cut off change. New land carries the heights and the slope at the old
//! edge outwards and evens out, over a wider stretch of the edge the further
//! out it is, so a level sheet stays level and a ridge that ran off it runs
//! out. A [`crate::Regenerate`] past the old sheet ([`crate::Area::Outside`])
//! then makes it the land the rest is ([`crate::Recipe::resized`]).

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::cave::Dug;
use crate::edit::{Change, Edit, Work};
use crate::field::smooth;
use crate::join::{self, Join};
use crate::paint::{Weights, toward};
use crate::sheet::{CELL, CELLS, Ground, MAX_HEIGHT, SIZE};
use crate::{Result, bad};

/// How far past the old edge the ground goes on up or down as it did there,
/// and the paint made by hand at it fades, in world units.
const RUNS_OUT: f64 = 12.0;
/// How far in from the edge its slope is measured, in cells.
const IN: usize = 4;

/// The sheet with its south-west block at lattice cell `at`, and so many
/// `blocks` east and north. What is in both stays where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resize {
    pub at: [i32; 2],
    pub blocks: [usize; 2],
}

/// What a smaller sheet has no room for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lost {
    pub blocks: usize,
    /// Caves that were not all under what is left, by name.
    pub caves: Vec<String>,
    /// Joins to mesh pieces that were not all on it, by name.
    pub joins: Vec<String>,
}

/// One side of the old sheet: the heights along it and how steeply the ground
/// goes up outwards there, each summed from its start, in height units and
/// for each cell.
struct Side {
    height: Vec<f64>,
    slope: Vec<f64>,
}

impl Side {
    /// `at(k, d)` is the height `d` cells in from sample `k` of `n`.
    fn new(n: usize, at: impl Fn(usize, usize) -> i32) -> Side {
        let (mut height, mut slope) = (vec![0.0], vec![0.0]);
        for k in 0..n {
            let (edge, inside) = (f64::from(at(k, 0)), f64::from(at(k, IN)));
            height.push(height[k] + edge);
            slope.push(slope[k] + (edge - inside) / IN as f64);
        }
        Side { height, slope }
    }

    /// The height `out` cells past sample `k`.
    fn past(&self, k: usize, out: f64) -> f64 {
        let last = self.height.len() - 2;
        let wide = out.floor() as usize;
        let (a, b) = (k.saturating_sub(wide), (k + wide).min(last));
        let mean = |sum: &[f64]| (sum[b + 1] - sum[a]) / (b + 1 - a) as f64;
        mean(&self.height) + mean(&self.slope) * out * (1.0 - smooth(out * CELL / RUNS_OUT))
    }
}

/// How far `v` is below `lo` or past `hi`, and the nearest place between.
fn beyond(v: i64, hi: i64) -> (usize, f64) {
    let near = v.max(0).min(hi);
    (near as usize, (v - near).abs() as f64)
}

impl Resize {
    /// The sheet as it is.
    pub fn of(ground: &Ground) -> Resize {
        Resize { at: ground.at(), blocks: ground.blocks() }
    }

    /// The south-west and north-east corners, in world units.
    pub fn corners(&self) -> [[f32; 2]; 2] {
        let side = SIZE as f32;
        let to = [0, 1].map(|a| (self.at[a] + self.blocks[a] as i32) as f32 * side);
        [self.at.map(|v| v as f32 * side), to]
    }

    /// Whether there is a block of it `other` has not.
    pub fn past(&self, other: &Resize) -> bool {
        (0..2).any(|a| self.at[a] < other.at[a] || self.end(a) > other.end(a))
    }

    fn end(&self, a: usize) -> i64 {
        i64::from(self.at[a]) + self.blocks[a] as i64
    }

    /// What `ground` would lose. Refused when it cannot be this size.
    pub fn lost(&self, ground: &Ground) -> Result<Lost> {
        self.cut(ground).map(|(_, lost)| lost)
    }

    /// The sheet at its new size, without its joins and caves.
    fn laid(&self, base: &Ground) -> Result<Ground> {
        let mut next = Ground::flat(self.at, self.blocks, 0.0)?;
        // Where its first sample is, by the old sheet's count.
        let from = [0, 1].map(|a| (i64::from(self.at[a]) - i64::from(base.at()[a])) * CELLS as i64);
        let [w, h] = base.cells();
        let sides = [
            Side::new(h + 1, |k, d| base.height(d, k)),
            Side::new(h + 1, |k, d| base.height(w - d, k)),
            Side::new(w + 1, |k, d| base.height(k, d)),
            Side::new(w + 1, |k, d| base.height(k, h - d)),
        ];
        for r in 0..next.rows() {
            for c in 0..next.columns() {
                let (x, y) = (from[0] + c as i64, from[1] + r as i64);
                let ((nc, dx), (nr, dy)) = (beyond(x, w as i64), beyond(y, h as i64));
                let z = if dx == 0.0 && dy == 0.0 {
                    base.height(nc, nr)
                } else {
                    // Past a corner both sides have their say, each by how
                    // far it is past the other.
                    let (across, up) = (&sides[usize::from(x > 0)], &sides[2 + usize::from(y > 0)]);
                    let out = (dx * dx + dy * dy).sqrt();
                    let (a, b) = (dx * dx, dy * dy);
                    let z = match (a > 0.0, b > 0.0) {
                        (true, false) => across.past(nr, out),
                        (false, _) => up.past(nc, out),
                        (true, true) => (across.past(nr, out) * a + up.past(nc, out) * b) / (a + b),
                    };
                    (z.round() as i32).max(-MAX_HEIGHT).min(MAX_HEIGHT)
                };
                next.lay(c, r, z, dx == 0.0 && dy == 0.0 && base.locked(nc, nr));
            }
        }
        // Paint by hand all along the edge is what the whole sheet was
        // filled with; any other fades into what the rules lay.
        let old = base.coat();
        let hand = |c: usize, r: usize| old.hand[base.cell_index(c, r)];
        let round = (0..w).flat_map(|c| [[c, 0], [c, h - 1]]).chain((0..h).flat_map(|r| [[0, r], [w - 1, r]]));
        let first = hand(0, 0);
        let same = round.into_iter().all(|[c, r]| hand(c, r) == first);
        let rest = if same { first } else { Weights::default() };
        let mut cells = Vec::with_capacity(next.cells()[0] * next.cells()[1]);
        for r in 0..next.cells()[1] {
            for c in 0..next.cells()[0] {
                let ((nc, dx), (nr, dy)) = (beyond(from[0] + c as i64, w as i64 - 1), beyond(from[1] + r as i64, h as i64 - 1));
                let there = hand(nc, nr);
                let kept = dx == 0.0 && dy == 0.0;
                let paint = match kept || there == rest {
                    true => there,
                    false => toward(there, rest, smooth((dx * dx + dy * dy).sqrt() * CELL / RUNS_OUT)),
                };
                cells.push((paint, kept && base.hole(nc, nr)));
            }
        }
        next.coat_as(base, cells);
        Ok(next)
    }

    /// The sheet at its new size, and what went.
    fn cut(&self, base: &Ground) -> Result<(Ground, Lost)> {
        let mut next = self.laid(base)?;
        let old = Resize::of(base);
        let both: i64 = (0..2).map(|a| (self.end(a).min(old.end(a)) - i64::from(self.at[a].max(old.at[a]))).max(0)).product();
        if both == 0 {
            return Err(bad("sheet", "nothing would be left of the ground there is"));
        }
        let [lo, hi] = self.corners();
        let inside = |c: &&Dug| {
            c.lining.rings().iter().all(|r| {
                let round = r.half * 1.25 + 1.0;
                (0..2).all(|a| r.at[a] - round >= lo[a] && r.at[a] + round <= hi[a])
            })
        };
        let caves: Vec<Dug> = base.caves().iter().filter(inside).cloned().collect();
        let mut joins: Vec<Join> = Vec::new();
        let mut lost = Lost { blocks: base.blocks()[0] * base.blocks()[1] - both as usize, ..Lost::default() };
        for j in base.joins() {
            let whose = base.caves().iter().find(|c| c.owns(&j.id));
            match whose {
                Some(cave) if caves.contains(cave) => joins.push(j.clone()),
                Some(_) => {}
                None if join::meets(&next, &joins, j).is_ok() => joins.push(j.clone()),
                None => lost.joins.push(j.id.clone()),
            }
        }
        lost.caves = base.caves().iter().filter(|c| !caves.contains(c)).map(|c| c.cave.id.clone()).collect();
        next.join_as(joins, caves);
        next.check()?;
        Ok((next, lost))
    }

    /// Makes `ground` this size.
    pub(crate) fn apply(&self, ground: &mut Ground) -> Result<Change> {
        if *self == Resize::of(ground) {
            return Ok(Change { blocks: Vec::new(), edit: Edit::default(), work: Work::default() });
        }
        let (next, _) = self.cut(ground)?;
        let edit = Edit { whole: Some((Arc::new(ground.clone()), Arc::new(next))), ..Edit::default() };
        ground.replay(&edit)
    }
}
