//! The sheet: heights at the corners of a grid, a hole bit a cell and a lock
//! bit a sample. The paint on it is in [`crate::paint`].
//!
//! The sizes are the game's live patch
//! (docs/engine/sim-collision/terrain-patches.md), so a block goes to the
//! running game as it is. Heights are whole counts of 1/512 of a world unit
//! from zero, in one array for the whole sheet: a sample on the edge between
//! two blocks is one sample, read by both.

use crate::edit::{Change, Edit, Was, Work};
use crate::cave::Dug;
use crate::join::{self, Join};
use crate::paint::{Coat, Paint, Weights};
use crate::rules::Stale;
use crate::swath::steps;
use crate::{Error, Result};

/// A block's side, in world units.
pub const SIZE: f64 = 32.0;
/// Cells along a block's side.
pub const CELLS: usize = 64;
/// Samples along a block's side; the last row and column are the next
/// block's first.
pub const SAMPLES: usize = CELLS + 1;
/// A cell's side, in world units.
pub const CELL: f64 = 0.5;
/// Height units in a world unit.
pub const Z_UNITS: f64 = 512.0;
/// The most a block may rise from its lowest sample to its highest, in height
/// units: a patch holds each height as 16 bits above its lowest.
pub const MAX_RISE: i32 = 65_535;
/// The most blocks a sheet holds: the patches the game keeps live.
pub const MAX_BLOCKS: usize = 256;
/// How far from the origin a block may be, in blocks.
pub const LATTICE: i32 = 3_125;
/// The highest and lowest a sample may be, in height units (4,096 units).
pub const MAX_HEIGHT: i32 = 4_096 * 512;

/// A block of a sheet: column and row, counted from its south-west one.
pub type BlockId = [usize; 2];

/// A world height as height units, rounded to the nearest.
pub(crate) fn units(z: f64) -> i32 {
    (z * Z_UNITS).round() as i32
}

/// Height units as a world height.
pub(crate) fn world(h: i32) -> f32 {
    (f64::from(h) / Z_UNITS) as f32
}

/// A fixed row of bits.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct Bits(Vec<u64>);

impl Bits {
    pub fn new(len: usize) -> Bits {
        Bits(vec![0; len.div_ceil(64)])
    }

    pub fn get(&self, i: usize) -> bool {
        (self.0[i / 64] >> (i % 64)) & 1 == 1
    }

    pub fn set(&mut self, i: usize, on: bool) {
        let bit = 1u64 << (i % 64);
        if on {
            self.0[i / 64] |= bit;
        } else {
            self.0[i / 64] &= !bit;
        }
    }
}

/// New values for part of a ground, not yet on it. An op writes each sample
/// and each cell at most once.
#[derive(Default)]
pub(crate) struct Draft {
    pub heights: Vec<(u32, i32)>,
    pub holes: Vec<(u32, bool)>,
    pub locks: Vec<(u32, bool)>,
    /// Every join after the op, when it changes them.
    pub joins: Option<Vec<Join>>,
    /// Every cave after the op, when it changes them.
    pub caves: Option<Vec<Dug>>,
    /// The water level after the op, when it changes it.
    pub water: Option<Option<i32>>,
    /// Cells' hand paint.
    pub hand: Vec<(u32, Weights)>,
    /// The materials and rules after the op, when it changes them. `hand` is
    /// then in the new order, and goes on locked cells too.
    pub paint: Option<Paint>,
    /// Samples and cells the op looked at to decide.
    pub visited: usize,
}

/// The ground of a level.
#[derive(Clone, Debug, PartialEq)]
pub struct Ground {
    at: [i32; 2],
    blocks: [usize; 2],
    /// `r * columns + c`, `c` along +x and `r` along +y.
    heights: Vec<i32>,
    /// A bit a cell: no ground there.
    holes: Bits,
    /// A bit a sample: no op moves it.
    locked: Bits,
    joins: Vec<Join>,
    /// What is dug under it. Their mouths are among the joins.
    caves: Vec<Dug>,
    /// A bit a cell: a join takes its ground. Follows `joins`.
    covered: Bits,
    /// The water level, in height units.
    water: Option<i32>,
    /// The height of the level's pools over each cell ([`crate::pools`]);
    /// empty without any.
    pub(crate) pools: Vec<i32>,
    coat: Coat,
}

impl Ground {
    /// Level ground at height `z`: `blocks` blocks east and north from
    /// lattice cell `at`, whose south-west corner is world `at * 32`.
    pub fn flat(at: [i32; 2], blocks: [usize; 2], z: f32) -> Result<Ground> {
        check_place(at, blocks)?;
        let n = (blocks[0] * CELLS + 1) * (blocks[1] * CELLS + 1);
        Self::from_samples(at, blocks, &vec![z; n])
    }

    /// Ground from world heights, one a sample, row by row from the
    /// south-west corner.
    pub fn from_samples(at: [i32; 2], blocks: [usize; 2], z: &[f32]) -> Result<Ground> {
        check_place(at, blocks)?;
        let (cols, rows) = (blocks[0] * CELLS + 1, blocks[1] * CELLS + 1);
        if z.len() != cols * rows {
            return Err(Error::Sheet(format!("{} heights, but {cols} x {rows} samples", z.len())));
        }
        let limit = world(MAX_HEIGHT);
        if let Some(v) = z.iter().find(|v| !(v.abs() <= limit)) {
            return Err(Error::Sheet(format!("a height of {v} is past the limit of {limit}")));
        }
        let g = Ground {
            at,
            blocks,
            heights: z.iter().map(|&v| units(f64::from(v))).collect(),
            holes: Bits::new((cols - 1) * (rows - 1)),
            locked: Bits::new(cols * rows),
            joins: Vec::new(),
            caves: Vec::new(),
            covered: Bits::new((cols - 1) * (rows - 1)),
            water: None,
            pools: Vec::new(),
            coat: Coat::new((cols - 1) * (rows - 1)),
        };
        for b in g.block_ids() {
            g.check_rise(b)?;
        }
        Ok(g)
    }

    /// The lattice cell of the south-west block.
    pub fn at(&self) -> [i32; 2] {
        self.at
    }

    /// Blocks east and north.
    pub fn blocks(&self) -> [usize; 2] {
        self.blocks
    }

    /// Every block, row by row from the south-west.
    pub fn block_ids(&self) -> impl Iterator<Item = BlockId> + use<> {
        let [w, h] = self.blocks;
        (0..h).flat_map(move |j| (0..w).map(move |i| [i, j]))
    }

    /// The sheet's size, in world units.
    pub fn size(&self) -> [f32; 2] {
        self.blocks.map(|n| n as f32 * SIZE as f32)
    }

    /// Samples along x: one more than the cells.
    pub fn columns(&self) -> usize {
        self.blocks[0] * CELLS + 1
    }

    /// Samples along y.
    pub fn rows(&self) -> usize {
        self.blocks[1] * CELLS + 1
    }

    /// Cells along x and y.
    pub(crate) fn cells(&self) -> [usize; 2] {
        self.blocks.map(|n| n * CELLS)
    }

    /// The world place of sample `(0, 0)`.
    pub(crate) fn origin(&self) -> [f64; 2] {
        self.at.map(|v| f64::from(v) * SIZE)
    }

    pub(crate) fn sample_index(&self, c: usize, r: usize) -> usize {
        r * self.columns() + c
    }

    pub(crate) fn cell_index(&self, c: usize, r: usize) -> usize {
        r * self.cells()[0] + c
    }

    /// The world x and y of sample `(c, r)`.
    pub fn place(&self, c: usize, r: usize) -> [f64; 2] {
        let o = self.origin();
        [o[0] + c as f64 * CELL, o[1] + r as f64 * CELL]
    }

    /// The height of sample `(c, r)`, in height units.
    pub fn height(&self, c: usize, r: usize) -> i32 {
        self.heights[self.sample_index(c, r)]
    }

    pub(crate) fn height_of(&self, sample: u32) -> i32 {
        self.heights[sample as usize]
    }

    /// The height of sample `(c, r)`, in world units.
    pub fn z(&self, c: usize, r: usize) -> f32 {
        world(self.height(c, r))
    }

    /// The height everything under is water, in world units.
    pub fn water(&self) -> Option<f32> {
        self.water.map(world)
    }

    pub(crate) fn water_units(&self) -> Option<i32> {
        self.water
    }

    pub(crate) fn coat(&self) -> &Coat {
        &self.coat
    }

    /// The joins to mesh pieces, in the order they were made.
    pub fn joins(&self) -> &[Join] {
        &self.joins
    }

    /// The caves in it, in the order they were dug.
    pub fn caves(&self) -> &[Dug] {
        &self.caves
    }

    /// Whether cell `(c, r)` has no ground: a hole, or taken by a join.
    pub fn bare(&self, c: usize, r: usize) -> bool {
        let i = self.cell_index(c, r);
        self.holes.get(i) || self.covered.get(i)
    }

    /// Whether cell `(c, r)` was made a hole.
    pub fn hole(&self, c: usize, r: usize) -> bool {
        self.holes.get(self.cell_index(c, r))
    }

    /// Whether sample `(c, r)` is locked.
    pub fn locked(&self, c: usize, r: usize) -> bool {
        self.locked.get(self.sample_index(c, r))
    }

    /// Whether any corner of cell `(c, r)` is locked, which locks its hole and
    /// its hand paint.
    fn cell_locked(&self, c: usize, r: usize) -> bool {
        self.locked(c, r) || self.locked(c + 1, r) || self.locked(c, r + 1) || self.locked(c + 1, r + 1)
    }

    /// The height at a world point between the samples, in height units,
    /// weighed from the four round it; `None` off the sheet.
    pub(crate) fn blend_at(&self, p: [f64; 2]) -> Option<f64> {
        let ([fx, fy], [c, r]) = self.cell_and_part(p)?;
        let h = |c: usize, r: usize| f64::from(self.height(c, r));
        let south = h(c, r) + (h(c + 1, r) - h(c, r)) * fx;
        let north = h(c, r + 1) + (h(c + 1, r + 1) - h(c, r + 1)) * fx;
        Some(south + (north - south) * fy)
    }

    /// The cell a world point is in, and how far across it, 0 to 1. A point
    /// on the sheet's far edge is in the last cell; `None` off the sheet.
    pub(crate) fn cell_and_part(&self, p: [f64; 2]) -> Option<([f64; 2], [usize; 2])> {
        let (o, n) = (self.origin(), self.cells());
        let mut part = [0.0; 2];
        let mut cell = [0; 2];
        for a in 0..2 {
            let v = (p[a] - o[a]) / CELL;
            if !(v >= 0.0 && v <= n[a] as f64) {
                return None;
            }
            cell[a] = (v.floor() as usize).min(n[a] - 1);
            part[a] = v - cell[a] as f64;
        }
        Some((part, cell))
    }

    /// The samples in a box of the world, row by row.
    pub(crate) fn samples_in(&self, lo: [f64; 2], hi: [f64; 2]) -> impl Iterator<Item = [usize; 2]> + use<> {
        grid_in(self.origin(), [self.columns(), self.rows()], lo, hi)
    }

    /// The cells whose middles are in a box of the world, row by row.
    pub(crate) fn cells_in(&self, lo: [f64; 2], hi: [f64; 2]) -> impl Iterator<Item = [usize; 2]> + use<> {
        grid_in(self.origin().map(|v| v + CELL / 2.0), self.cells(), lo, hi)
    }

    /// The world x and y of the middle of cell `(c, r)`.
    pub(crate) fn cell_middle(&self, [c, r]: [usize; 2]) -> [f64; 2] {
        self.place(c, r).map(|v| v + CELL / 2.0)
    }

    /// `p`, moved to the nearest point of the sheet.
    pub(crate) fn onto(&self, p: [f64; 2]) -> [f64; 2] {
        let (o, s) = (self.origin(), self.size());
        [0, 1].map(|a| p[a].max(o[a]).min(o[a] + f64::from(s[a])))
    }

    /// The lowest and highest height of a block, in height units.
    pub(crate) fn range(&self, [i, j]: BlockId) -> (i32, i32) {
        let (mut lo, mut hi) = (i32::MAX, i32::MIN);
        for r in j * CELLS..=(j + 1) * CELLS {
            let row = self.sample_index(i * CELLS, r);
            for &h in &self.heights[row..row + SAMPLES] {
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        (lo, hi)
    }

    /// For [`crate::Resize`]: sample `(c, r)` of a sheet being laid, and
    /// whether it is locked.
    pub(crate) fn lay(&mut self, c: usize, r: usize, height: i32, locked: bool) {
        let i = self.sample_index(c, r);
        self.heights[i] = height;
        self.locked.set(i, locked);
    }

    /// The water, the materials and the rules of `other`, and for each cell
    /// its hand paint and whether it is a hole.
    pub(crate) fn coat_as(&mut self, other: &Ground, cells: Vec<(Weights, bool)>) {
        self.water = other.water;
        self.coat.paint = other.coat.paint.clone();
        for (i, (hand, hole)) in cells.into_iter().enumerate() {
            self.coat.hand[i] = hand;
            self.holes.set(i, hole);
        }
    }

    pub(crate) fn join_as(&mut self, joins: Vec<Join>, caves: Vec<Dug>) {
        self.covered = join::covered(self, &joins);
        (self.joins, self.caves) = (joins, caves);
    }

    /// Whether every block fits the game's patch.
    pub(crate) fn check(&self) -> Result<()> {
        self.block_ids().try_for_each(|b| self.check_rise(b))
    }

    /// Whether `other` is the same but for what follows from the rest: its
    /// pools and the paint worked out from the rules.
    pub(crate) fn same(&self, other: &Ground) -> bool {
        (self.at, self.blocks, self.water) == (other.at, other.blocks, other.water)
            && self.heights == other.heights
            && self.holes == other.holes
            && self.locked == other.locked
            && self.joins == other.joins
            && self.caves == other.caves
            && self.coat.paint == other.coat.paint
            && self.coat.hand == other.coat.hand
    }

    fn check_rise(&self, block: BlockId) -> Result<()> {
        let (lo, hi) = self.range(block);
        if hi - lo > MAX_RISE {
            return Err(Error::TooTall { block, rise: world(hi - lo), max: world(MAX_RISE) });
        }
        Ok(())
    }

    /// Puts a draft on the ground: drops what is locked or already so, writes
    /// the rest, and refuses the whole of it when a block no longer fits the
    /// game's patch.
    pub(crate) fn commit(&mut self, mut draft: Draft) -> Result<Change> {
        draft.heights.sort_unstable_by_key(|h| h.0);
        draft.holes.sort_unstable_by_key(|h| h.0);
        draft.locks.sort_unstable_by_key(|h| h.0);
        draft.hand.sort_unstable_by_key(|h| h.0);
        debug_assert!(draft.heights.windows(2).all(|w| w[0].0 != w[1].0), "a sample drafted twice");
        debug_assert!(draft.holes.windows(2).all(|w| w[0].0 != w[1].0), "a cell drafted twice");
        debug_assert!(draft.hand.windows(2).all(|w| w[0].0 != w[1].0), "a cell painted twice");
        let wide = self.cells()[0];
        let mut edit = Edit::default();
        for (at, after) in draft.heights {
            let before = self.heights[at as usize];
            if before == after || self.locked.get(at as usize) {
                continue;
            }
            if after.abs() > MAX_HEIGHT {
                return Err(crate::bad("height", format!("{} is past the limit of {}", world(after), world(MAX_HEIGHT))));
            }
            edit.heights.push(Was { at, before, after });
        }
        for (at, open) in draft.holes {
            let i = at as usize;
            if self.holes.get(i) != open && !self.cell_locked(i % wide, i / wide) {
                edit.holes.push((at, open));
            }
        }
        for (at, after) in draft.hand {
            let i = at as usize;
            let before = self.coat.hand[i];
            if before != after && (draft.paint.is_some() || !self.cell_locked(i % wide, i / wide)) {
                edit.hand.push(Was { at, before, after });
            }
        }
        for (at, on) in draft.locks {
            if self.locked.get(at as usize) != on {
                edit.locks.push((at, on));
            }
        }
        edit.joins = draft.joins.filter(|after| *after != self.joins).map(|after| (self.joins.clone(), after));
        edit.caves = draft.caves.filter(|after| *after != self.caves).map(|after| (self.caves.clone(), after));
        edit.water = draft.water.filter(|after| *after != self.water).map(|after| (self.water, after));
        edit.paint = draft.paint.filter(|p| *p != self.coat.paint).map(|after| (self.coat.paint.clone(), after));
        let (blocks, painted) = self.write(&edit);
        if !edit.heights.is_empty() {
            if let Some(refused) = blocks.iter().find_map(|&b| self.check_rise(b).err()) {
                self.write(&edit.inverse());
                return Err(refused);
            }
        }
        Ok(Change { blocks, work: work(draft.visited, &edit, painted), edit })
    }

    /// Repeats an edit, or undoes one given its [`Edit::inverse`]. Refused
    /// when the ground is not in the state the edit began from.
    pub fn replay(&mut self, edit: &Edit) -> Result<Change> {
        let (samples, cells) = (self.heights.len(), self.cells()[0] * self.cells()[1]);
        let fits = edit.whole.as_ref().is_none_or(|(before, _)| self.same(before))
            && edit.heights.iter().all(|h| (h.at as usize) < samples && self.heights[h.at as usize] == h.before)
            && edit.holes.iter().all(|&(i, on)| (i as usize) < cells && self.holes.get(i as usize) != on)
            && edit.locks.iter().all(|&(i, on)| (i as usize) < samples && self.locked.get(i as usize) != on)
            && edit.joins.as_ref().is_none_or(|(before, _)| *before == self.joins)
            && edit.caves.as_ref().is_none_or(|(before, _)| *before == self.caves)
            && edit.water.is_none_or(|(before, _)| before == self.water)
            && edit.hand.iter().all(|h| (h.at as usize) < cells && self.coat.hand[h.at as usize] == h.before)
            && edit.paint.as_ref().is_none_or(|(before, _)| *before == self.coat.paint);
        if !fits {
            return Err(Error::Stale);
        }
        let (blocks, painted) = self.write(edit);
        Ok(Change { blocks, edit: edit.clone(), work: work(0, edit, painted) })
    }

    /// Writes an edit. Gives the blocks whose patch it changes, row by row,
    /// and how many cells it looked at to paint. All of them are another
    /// when the sheet has another size.
    pub(crate) fn write(&mut self, edit: &Edit) -> (Vec<BlockId>, usize) {
        if let Some((_, after)) = &edit.whole {
            let pools = self.pools_on(after);
            *self = Ground { pools, ..Ground::clone(after) };
            return self.repaint(Stale::all(), vec![true; self.blocks[0] * self.blocks[1]]);
        }
        let stale = Stale::before(self, edit);
        let [bw, bh] = self.blocks;
        let (cols, wide) = (self.columns(), self.cells()[0]);
        let mut touched = vec![false; bw * bh];
        for h in &edit.heights {
            let i = h.at as usize;
            self.heights[i] = h.after;
            // A sample on an edge belongs to the blocks on both sides of it.
            let (c, r) = (i % cols, i / cols);
            for j in sharers(r, bh) {
                for i in sharers(c, bw) {
                    touched[j * bw + i] = true;
                }
            }
        }
        for &(at, open) in &edit.holes {
            let i = at as usize;
            self.holes.set(i, open);
            // Under a join there is no ground either way.
            if !self.covered.get(i) {
                touched[(i / wide / CELLS) * bw + (i % wide) / CELLS] = true;
            }
        }
        if let Some((_, after)) = &edit.joins {
            let next = join::covered(self, after);
            for i in 0..wide * bh * CELLS {
                if next.get(i) != self.covered.get(i) && !self.holes.get(i) {
                    touched[(i / wide / CELLS) * bw + (i % wide) / CELLS] = true;
                }
            }
            self.covered = next;
            self.joins = after.clone();
        }
        if let Some((_, after)) = &edit.caves {
            self.caves = after.clone();
        }
        if let Some((_, after)) = edit.water {
            self.water = after;
        }
        for &(at, on) in &edit.locks {
            self.locked.set(at as usize, on);
        }
        for h in &edit.hand {
            self.coat.hand[h.at as usize] = h.after;
        }
        if let Some((before, after)) = &edit.paint {
            // Every patch names every material, and how it lies.
            if !before.materials.iter().map(|m| m.drawn()).eq(after.materials.iter().map(|m| m.drawn())) {
                touched.fill(true);
            }
            self.coat.paint = after.clone();
        }
        self.repaint(stale, touched)
    }

    /// Works out the paint of what is `stale` again. Gives the blocks that
    /// were `touched` or differ, and how many cells it looked at.
    pub(crate) fn repaint(&mut self, stale: Stale, mut touched: Vec<bool>) -> (Vec<BlockId>, usize) {
        let mut mix = std::mem::take(&mut self.coat.mix);
        let painted = stale.repaint(self, &mut mix, &mut touched);
        self.coat.mix = mix;
        let wide = self.blocks[0];
        (self.block_ids().filter(|[i, j]| touched[j * wide + i]).collect(), painted)
    }
}

fn work(visited: usize, edit: &Edit, painted: usize) -> Work {
    Work { visited, samples: edit.heights.len(), cells: edit.holes.len(), hand: edit.hand.len(), painted }
}

/// The points `origin + (c, r) * CELL` of a grid in a box, row by row.
fn grid_in(origin: [f64; 2], size: [usize; 2], lo: [f64; 2], hi: [f64; 2]) -> impl Iterator<Item = [usize; 2]> {
    let span = |a: usize| steps(lo[a], hi[a], origin[a], CELL, size[a]).map_or(0..0, |(first, last)| first..last + 1);
    let (across, up) = (span(0), span(1));
    up.flat_map(move |r| across.clone().map(move |c| [c, r]))
}

/// The blocks along one axis, of `n`, that hold sample `k`.
fn sharers(k: usize, n: usize) -> std::ops::RangeInclusive<usize> {
    let own = k / CELLS;
    let first = if k % CELLS == 0 && k > 0 { own - 1 } else { own };
    first..=own.min(n - 1)
}

fn check_place(at: [i32; 2], blocks: [usize; 2]) -> Result<()> {
    if blocks.contains(&0) || blocks[0].saturating_mul(blocks[1]) > MAX_BLOCKS {
        return Err(Error::Sheet(format!("{} x {} blocks; a level holds 1 to {MAX_BLOCKS}", blocks[0], blocks[1])));
    }
    let far = |a: usize| i64::from(at[a]) + blocks[a] as i64 - 1;
    if (0..2).any(|a| at[a] < -LATTICE || far(a) > i64::from(LATTICE)) {
        return Err(Error::Sheet(format!("at {at:?} the ground is further out than the game goes")));
    }
    Ok(())
}
