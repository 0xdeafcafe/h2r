//! A body as level rectangles along x and y: all that Studio's `water.add`
//! places in a running game (docs/apps/studio/water.md).
//!
//! A rectangle may run on under ground that hides it. It may not lie over
//! low ground the body does not reach, and no two lie over each other, for
//! water drawn twice is darker.

use ground_edit::Ground;
use serde::Serialize;

use crate::lay::{Laid, Region, Vec2};
use crate::{Result, bad};

/// A level rectangle, as `water.add {rect, height}` takes it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Rect {
    /// `[x0, y0, x1, y1]`, the lower corner first.
    pub rect: [f32; 4],
    pub height: f32,
}

impl Laid {
    /// The body as no more than `most` rectangles, largest water first;
    /// refused with the reason when they cannot show it.
    pub fn rects(&self, ground: &Ground, most: usize) -> Result<Vec<Rect>> {
        let Some(height) = self.z else {
            return Err(bad(&self.id, "a river runs downhill, and the game places level rectangles only"));
        };
        let rect = |lo: Vec2, hi: Vec2| Rect { rect: [lo[0], lo[1], hi[0], hi[1]].map(|v| v as f32), height };
        match &self.region {
            // What is above the level hides it, and what is below is under it.
            Region::All { lo, hi, past } => return Ok(vec![rect(lo.map(|v| v - past), hi.map(|v| v + past))]),
            Region::Outline(outline) => {
                let (lo, hi) = outline.bounds();
                let corner = |p: &Vec2| (0..2).all(|a| (p[a] - lo[a]).abs().min((p[a] - hi[a]).abs()) < 1e-4);
                if outline.0.len() == 4 && outline.0.iter().all(corner) {
                    return Ok(vec![rect(lo, hi)]);
                }
                if self.grid.size.contains(&0) {
                    return Err(bad(&self.id, "it is off the ground and no rectangle along x and y"));
                }
            }
            Region::Lake | Region::River(_) => {}
        }
        if !self.grid.wet.contains(&true) {
            return Ok(vec![]);
        }
        self.cover(ground, height, most, rect)
    }

    fn cover(&self, ground: &Ground, height: f32, most: usize, rect: impl Fn(Vec2, Vec2) -> Rect) -> Result<Vec<Rect>> {
        let [w, h] = self.grid.size.map(|n| n - 1);
        let first = self.grid.first;
        let corners =
            |c: usize, r: usize| [[c, r], [c + 1, r], [c, r + 1], [c + 1, r + 1]].map(|[c, r]| r * (w + 1) + c);
        // A cell is wanted when it holds this water, and must be left out
        // when it would show other low ground under water.
        let low = |i: usize| ground.z(first[0] + i % (w + 1), first[1] + i / (w + 1)) < height;
        let mut wanted = vec![false; w * h];
        let mut shut = vec![false; w * h];
        for i in 0..w * h {
            let four = corners(i % w, i / w);
            wanted[i] = four.iter().any(|&s| self.grid.wet[s]);
            shut[i] = !wanted[i] && four.iter().any(|&s| low(s));
        }
        // The furthest from the shore first: there the largest fit.
        let mut order: Vec<usize> = (0..w * h).filter(|&i| wanted[i]).collect();
        let shore = |i: usize| self.grid.shore[corners(i % w, i / w)[0]];
        order.sort_by(|&a, &b| shore(b).total_cmp(&shore(a)).then(a.cmp(&b)));
        let mut out = Vec::new();
        for i in order {
            if !wanted[i] {
                continue;
            }
            if out.len() == most {
                return Err(bad(&self.id, format!("it takes more than {most} rectangles to show its shape")));
            }
            let (mut lo, mut hi) = ([i % w, i / w], [i % w, i / w]);
            let free =
                |lo: [usize; 2], hi: [usize; 2]| (lo[1]..=hi[1]).all(|r| (lo[0]..=hi[0]).all(|c| !shut[r * w + c]));
            // One line of cells at a time, each way in turn.
            loop {
                let was = (lo, hi);
                for a in 0..2 {
                    if hi[a] + 1 < [w, h][a] {
                        let (mut from, mut to) = (lo, hi);
                        (from[a], to[a]) = (hi[a] + 1, hi[a] + 1);
                        if free(from, to) {
                            hi[a] += 1;
                        }
                    }
                    if lo[a] > 0 {
                        let (mut from, mut to) = (lo, hi);
                        (from[a], to[a]) = (lo[a] - 1, lo[a] - 1);
                        if free(from, to) {
                            lo[a] -= 1;
                        }
                    }
                }
                if (lo, hi) == was {
                    break;
                }
            }
            // No larger than the water it shows.
            let mut tight = ([usize::MAX; 2], [0; 2]);
            for r in lo[1]..=hi[1] {
                for c in lo[0]..=hi[0] {
                    if std::mem::take(&mut wanted[r * w + c]) {
                        tight.0 = [tight.0[0].min(c), tight.0[1].min(r)];
                        tight.1 = [tight.1[0].max(c), tight.1[1].max(r)];
                    }
                }
            }
            let (lo, hi) = tight;
            for r in lo[1]..=hi[1] {
                shut[r * w + lo[0]..=r * w + hi[0]].fill(true);
            }
            out.push(rect(
                ground.place(first[0] + lo[0], first[1] + lo[1]),
                ground.place(first[0] + hi[0] + 1, first[1] + hi[1] + 1),
            ));
        }
        Ok(out)
    }
}
