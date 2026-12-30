//! Which of the polygons kept so far come near a new one, by the boxes
//! round them. Two whose boxes lie apart are never in conflict, and a whole
//! level is tens of thousands of polygons.

use std::collections::HashMap;

use crate::geom::V3;

/// How much a box is widened on every side (world units): more than any
/// slack a pair is judged with.
const SLACK: f64 = 0.01;
/// A box over more cells than this is not put in them.
const CELLS: i64 = 512;

pub(crate) struct Near {
    /// How wide a cell is.
    cell: f64,
    cells: HashMap<[i64; 3], Vec<u32>>,
    /// Those over too many cells: near everything.
    wide: Vec<u32>,
    count: u32,
}

impl Near {
    /// For polygons of about these sizes: `spans` is how far each reaches
    /// along its longest side.
    pub(crate) fn new(spans: impl Iterator<Item = f64>) -> Near {
        let (sum, count) = spans.fold((0.0, 0u32), |(sum, n), s| (sum + s, n + 1));
        let cell = (2.0 * sum / f64::from(count.max(1))).max(0.05);
        Near { cell, cells: HashMap::new(), wide: Vec::new(), count: 0 }
    }

    /// The next polygon, which gets the next number.
    pub(crate) fn add(&mut self, points: &[V3]) {
        let n = self.count;
        self.count += 1;
        let Some(cells) = self.cells_of(points) else { return self.wide.push(n) };
        for cell in cells {
            self.cells.entry(cell).or_default().push(n);
        }
    }

    /// The numbers of those that may touch `points`, lowest first.
    pub(crate) fn of(&self, points: &[V3]) -> Vec<u32> {
        let Some(cells) = self.cells_of(points) else { return (0..self.count).collect() };
        let mut out = self.wide.clone();
        for cell in cells {
            out.extend(self.cells.get(&cell).into_iter().flatten());
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The cells of the box round `points`. `None` for too many.
    fn cells_of(&self, points: &[V3]) -> Option<impl Iterator<Item = [i64; 3]> + use<>> {
        let side = |axis: usize| {
            let (lo, hi) = points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p[axis]), hi.max(p[axis])));
            [((lo - SLACK) / self.cell).floor() as i64, ((hi + SLACK) / self.cell).floor() as i64]
        };
        let [x, y, z] = [side(0), side(1), side(2)];
        let many = [x, y, z].iter().try_fold(1i64, |n, [lo, hi]| n.checked_mul(hi.checked_sub(*lo)?.checked_add(1)?))?;
        (many <= CELLS).then(|| (x[0]..=x[1]).flat_map(move |i| (y[0]..=y[1]).flat_map(move |j| (z[0]..=z[1]).map(move |k| [i, j, k]))))
    }
}
