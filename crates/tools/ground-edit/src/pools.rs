//! Where the level's own lakes, rivers and pools stand on the ground. They
//! are another crate's (`water-edit`); the ground is told which of its cells
//! they are over and how high, so that a rule for water
//! ([`crate::By::Water`]) paints their shores as it does those of the
//! ground's own level, and what they wet is as dark.

use crate::field::{NONE, nearest};
use crate::rules::{Stale, four, wet};
use crate::sheet::{BlockId, CELLS, Ground, MAX_HEIGHT, Z_UNITS};
use crate::{Result, bad};

/// Cells under water of one height: the first of them, counted row by row
/// from the south-west, how many, and the height in 1/512 of a unit.
pub type Stretch = [i32; 3];

/// The height of a cell no pool is over.
const DRY: i32 = i32::MIN;
/// How far up from water the ground is wet, in world units, and how many
/// cells away.
pub(crate) const SOAKS: f64 = 0.35;
const REACH: usize = 3;

/// The stretches of a sheet whose cells, row by row, have water of these
/// heights over them.
pub fn stretches(cells: impl IntoIterator<Item = Option<i32>>) -> Vec<Stretch> {
    let mut out: Vec<Stretch> = Vec::new();
    for (i, z) in cells.into_iter().enumerate() {
        let (i, Some(z)) = (i as i32, z) else { continue };
        match out.last_mut() {
            Some([first, many, height]) if *height == z && *first + *many == i => *many += 1,
            _ => out.push([i, 1, z]),
        }
    }
    out
}

impl Ground {
    /// Says where the level's pools are, in place of where they were. Gives
    /// the blocks whose paint that changes. It is no edit: whoever moves the
    /// water says it again.
    pub fn set_pools(&mut self, pools: &[Stretch]) -> Result<Vec<BlockId>> {
        let [w, h] = self.cells();
        let mut next = if pools.is_empty() { Vec::new() } else { vec![DRY; w * h] };
        let mut from = 0;
        for &[first, many, z] in pools {
            let last = i64::from(first) + i64::from(many);
            if i64::from(first) < from || many < 1 || last > (w * h) as i64 || !(-MAX_HEIGHT..=MAX_HEIGHT).contains(&z) {
                return Err(bad("pools", format!("{many} cells from {first} at {z} are not on the sheet, in order")));
            }
            next[first as usize..last as usize].fill(z);
            from = last;
        }
        if next == self.pools {
            return Ok(Vec::new());
        }
        let had = self.watered();
        let looks = self.paint().water_reach().is_some();
        let mut stale = Stale::waters(self);
        self.pools = next;
        if had != self.watered() && looks {
            stale = Stale::all();
        }
        let [bw, bh] = self.blocks();
        Ok(self.repaint(stale, vec![false; bw * bh]).0)
    }

    /// Where the level's pools are, as [`Self::set_pools`] takes them.
    pub fn stands(&self) -> Vec<Stretch> {
        stretches(self.pools.iter().map(|z| Some(*z).filter(|z| *z != DRY)))
    }

    /// The pools over the cells of `other`, a sheet of another size.
    pub(crate) fn pools_on(&self, other: &Ground) -> Vec<i32> {
        if self.pools.is_empty() {
            return Vec::new();
        }
        let ([w, h], [wide, high]) = (self.cells(), other.cells());
        let by = [0, 1].map(|a| (i64::from(other.at()[a]) - i64::from(self.at()[a])) * CELLS as i64);
        let at = |c: usize, r: usize| {
            let (c, r) = (c as i64 + by[0], r as i64 + by[1]);
            let on = c >= 0 && r >= 0 && c < w as i64 && r < h as i64;
            if on { self.pools[self.cell_index(c as usize, r as usize)] } else { DRY }
        };
        let out: Vec<i32> = (0..high).flat_map(|r| (0..wide).map(move |c| (c, r))).map(|(c, r)| at(c, r)).collect();
        if out.iter().all(|z| *z == DRY) { Vec::new() } else { out }
    }

    /// The height of the water over cell `(c, r)`, in height units, whether
    /// or not the ground is above it.
    pub(crate) fn water_at(&self, [c, r]: [usize; 2]) -> Option<i32> {
        let pool = self.pools.get(self.cell_index(c, r)).copied().filter(|z| *z != DRY);
        self.water_units().max(pool)
    }

    /// Whether there is any water a rule could look for.
    pub(crate) fn watered(&self) -> bool {
        self.water_units().is_some() || !self.pools.is_empty()
    }

    /// How dry each cell is by the pools, 0 to 1: up out of the water, or
    /// away from it. Empty without any.
    pub(crate) fn dry(&self) -> Vec<f32> {
        if self.pools.is_empty() {
            return Vec::new();
        }
        let [w, h] = self.cells();
        let off = nearest([w, h], |cell| self.pools[self.cell_index(cell[0], cell[1])] != DRY && wet(self, cell));
        let round = |at: usize, n: usize| at.saturating_sub(REACH)..(at + REACH + 1).min(n);
        let one = |i: usize| {
            let (c, r) = (i % w, i / w);
            if off[i] == NONE || off[i] > (REACH * REACH) as i64 {
                return 1.0;
            }
            let near = round(r, h).flat_map(|r| round(c, w).map(move |c| r * w + c)).map(|i| self.pools[i]).max().unwrap_or(DRY);
            let up = (four(self, [c, r]) as f64 / 4.0 - f64::from(near)) / (SOAKS * Z_UNITS);
            let away = (off[i] as f64).sqrt() / (REACH + 1) as f64;
            up.max(away).clamp(0.0, 1.0) as f32
        };
        (0..w * h).map(one).collect()
    }
}

/// `of` a sheet's cells at a place between them, in cells from the middle of
/// the first.
pub(crate) fn between(of: &[f32], [w, h]: [usize; 2], [u, v]: [f64; 2]) -> f32 {
    let (u, v) = (u.clamp(0.0, (w - 1) as f64), v.clamp(0.0, (h - 1) as f64));
    let (c, r) = (u as usize, v as usize);
    let (x, y) = ((u - c as f64) as f32, (v - r as f64) as f32);
    let at = |c: usize, r: usize| of[r.min(h - 1) * w + c.min(w - 1)];
    let row = |r: usize| at(c, r) + (at(c + 1, r) - at(c, r)) * x;
    row(r) + (row(r + 1) - row(r)) * y
}
