//! Where somebody gets to on foot over the whole ground, and how many places
//! of it are too steep for them.
//!
//! Up and level a [`Climber`] goes over what [`Ground::passable`] lets it;
//! down, it slides or drops over anything. A jump is not counted, and neither
//! is what stands on the ground: a wall or a rock at the edge stops nobody
//! here.

use crate::sheet::Ground;
use crate::Climber;

/// Cells that meet at one of their sides.
fn beside([c, r]: [usize; 2], [w, h]: [usize; 2]) -> impl Iterator<Item = [usize; 2]> {
    let next = [
        (c > 0).then(|| [c - 1, r]),
        (c + 1 < w).then_some([c + 1, r]),
        (r > 0).then(|| [c, r - 1]),
        (r + 1 < h).then_some([c, r + 1]),
    ];
    next.into_iter().flatten()
}

impl Ground {
    /// Where at the sheet's edge `who` gets to from any of `starts`, in world
    /// units: past it there is no ground. `Some(None)` when they are kept in,
    /// and `None` when that cannot be told: what they climb is not known, or
    /// none of `starts` is on the ground.
    pub fn way_off(&self, starts: &[[f32; 2]], who: &Climber) -> Option<Option<[f64; 2]>> {
        let limit = self.limit(who)?;
        let size @ [w, h] = self.cells();
        let on = |at: &[f32; 2]| self.cell_and_part(at.map(f64::from)).map(|(_, cell)| cell).filter(|&[c, r]| !self.bare(c, r));
        let mut open: Vec<[usize; 2]> = starts.iter().filter_map(on).collect();
        if open.is_empty() {
            return None;
        }
        // Four times a cell's middle, which is enough to tell up from down.
        let lies = |[c, r]: [usize; 2]| self.height(c, r) + self.height(c + 1, r) + self.height(c, r + 1) + self.height(c + 1, r + 1);
        let mut seen = vec![false; w * h];
        open.iter().for_each(|&[c, r]| seen[r * w + c] = true);
        while let Some(cell @ [c, r]) = open.pop() {
            if c == 0 || r == 0 || c + 1 == w || r + 1 == h {
                return Some(Some(self.place(c, r)));
            }
            for next @ [x, y] in beside(cell, size) {
                if seen[y * w + x] || self.bare(x, y) {
                    continue;
                }
                if lies(next) < lies(cell) || self.passes(x, y, limit, who.step) {
                    seen[y * w + x] = true;
                    open.push(next);
                }
            }
        }
        Some(None)
    }

    /// How many separate places of the ground `who` cannot climb; `None` when
    /// what they climb is not known.
    pub fn slopes(&self, who: &Climber) -> Option<usize> {
        let limit = self.limit(who)?;
        let size @ [w, h] = self.cells();
        let mut steep: Vec<bool> =
            (0..w * h).map(|i| !self.bare(i % w, i / w) && !self.passes(i % w, i / w, limit, who.step)).collect();
        let mut places = 0;
        let mut open = Vec::new();
        for first in 0..w * h {
            if !std::mem::take(&mut steep[first]) {
                continue;
            }
            places += 1;
            open.push([first % w, first / w]);
            while let Some(cell) = open.pop() {
                for next @ [x, y] in beside(cell, size) {
                    if std::mem::take(&mut steep[y * w + x]) {
                        open.push(next);
                    }
                }
            }
        }
        Some(places)
    }

    /// The square of the steepest rise over run `who` climbs.
    fn limit(&self, who: &Climber) -> Option<f64> {
        Some(f64::from(who.slope?).to_radians().tan().powi(2))
    }
}
