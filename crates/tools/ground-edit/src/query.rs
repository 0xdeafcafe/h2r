//! What the brush says about the ground under it.
//!
//! Heights and slopes are the running game's: each cell is two triangles, cut
//! from its south-west corner to its north-east. Who can climb is judged by a
//! [`Climber`], whose numbers come from the game's own tags and from
//! measurements (`blockout_build::Gauges::climbers`); one that is not known
//! gives no verdict, and says what is missing.

use std::collections::VecDeque;

use serde::Serialize;

use crate::sheet::{CELL, Ground, Z_UNITS, world};
use crate::swath::steps;
use crate::{Result, within};

/// The ground at one place.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Point {
    pub z: f32,
    /// Unit length, up.
    pub normal: [f32; 3],
    /// Degrees from level.
    pub slope: f32,
}

/// Someone or something that goes over the ground.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Climber {
    pub name: String,
    /// World units across: how much room it needs.
    pub width: f32,
    /// How high it is, in world units: whether it goes in a cave.
    pub tall: Option<f32>,
    /// The steepest slope it climbs, in degrees.
    pub slope: Option<f32>,
    /// The highest step it climbs, in world units.
    pub step: Option<f32>,
}

/// Whether a climber gets up, down and over the ground under a brush.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Climb {
    pub name: String,
    /// Whether it can go from the ground round the brush to the highest and
    /// the lowest place under it. `None` when that cannot be told.
    pub ok: Option<bool>,
    /// What is missing, when `ok` is `None`.
    pub needs: Option<String>,
}

/// The shape of the ground under a brush, in world units.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Relief {
    pub lowest: f32,
    pub highest: f32,
    /// The average height at the brush's edge.
    pub round: f32,
    /// The steepest slope, in degrees.
    pub steepest: f32,
}

/// The height differences of a cell's two triangles over one cell, in height
/// units: along x and along y.
type Falls = [[i32; 2]; 2];

/// Height units a cell's side is long.
const RUN: f64 = CELL * Z_UNITS;

fn degrees(squared: f64) -> f32 {
    squared.sqrt().atan().to_degrees() as f32
}

impl Ground {
    /// The south-east triangle, then the north-west one.
    fn falls(&self, c: usize, r: usize) -> Falls {
        let (sw, se) = (self.height(c, r), self.height(c + 1, r));
        let (nw, ne) = (self.height(c, r + 1), self.height(c + 1, r + 1));
        [[se - sw, ne - se], [ne - nw, nw - sw]]
    }

    /// The square of a cell's steepest slope, as rise over run.
    fn steepest(&self, c: usize, r: usize) -> f64 {
        let [a, b] = self.falls(c, r).map(|[x, y]| (f64::from(x) / RUN).powi(2) + (f64::from(y) / RUN).powi(2));
        a.max(b)
    }

    /// The ground at a world place; `None` off the sheet and where there is
    /// none.
    pub fn at_place(&self, at: [f32; 2]) -> Option<Point> {
        let (_, [c, r]) = self.cell_and_part(at.map(f64::from))?;
        if self.bare(c, r) { None } else { self.sheet_at(at) }
    }

    /// The same where the ground has a hole: how it lies when that is closed.
    pub fn sheet_at(&self, at: [f32; 2]) -> Option<Point> {
        let ([u, v], [c, r]) = self.cell_and_part(at.map(f64::from))?;
        let [x, y] = self.falls(c, r)[usize::from(u < v)].map(f64::from);
        let z = f64::from(self.height(c, r)) + u * x + v * y;
        let (dx, dy) = (x / RUN, y / RUN);
        let len = (dx * dx + dy * dy + 1.0).sqrt();
        Some(Point {
            z: (z / Z_UNITS) as f32,
            normal: [-dx / len, -dy / len, 1.0 / len].map(|v| v as f32),
            slope: degrees(dx * dx + dy * dy),
        })
    }

    /// Whether `who` can stand and move on cell `(c, r)`: it is within its
    /// slope, or no more than a step. `None` when its slope is not known.
    pub fn passable(&self, c: usize, r: usize, who: &Climber) -> Option<bool> {
        let limit = f64::from(who.slope?).to_radians().tan();
        Some(self.passes(c, r, limit * limit, who.step))
    }

    pub(crate) fn passes(&self, c: usize, r: usize, slope2: f64, step: Option<f32>) -> bool {
        if self.bare(c, r) {
            return false;
        }
        if self.steepest(c, r) <= slope2 {
            return true;
        }
        let four = [self.height(c, r), self.height(c + 1, r), self.height(c, r + 1), self.height(c + 1, r + 1)];
        let rise = four.iter().max().unwrap_or(&0) - four.iter().min().unwrap_or(&0);
        step.is_some_and(|s| world(rise) <= s)
    }

    /// The shape of the ground within `radius` of `at`; `None` off the sheet.
    pub fn relief(&self, at: [f32; 2], radius: f32) -> Option<Relief> {
        let samples = self.samples_within(at, radius + CELL as f32);
        let inside = |s: &&([usize; 2], f64)| s.1 <= f64::from(radius);
        let heights = || samples.iter().filter(inside).map(|(s, _)| self.height(s[0], s[1]));
        let edge: Vec<i32> = samples
            .iter()
            .filter(|s| s.1 > f64::from(radius) - CELL)
            .map(|(s, _)| self.height(s[0], s[1]))
            .collect();
        let round = edge.iter().map(|&h| f64::from(h)).sum::<f64>() / edge.len().max(1) as f64;
        let [w, h] = self.cells();
        let steepest = samples
            .iter()
            .filter(inside)
            .filter(|(s, _)| s[0] < w && s[1] < h && !self.bare(s[0], s[1]))
            .map(|(s, _)| self.steepest(s[0], s[1]))
            .fold(0.0, f64::max);
        Some(Relief {
            lowest: world(heights().min()?),
            highest: world(heights().max()?),
            round: (round / Z_UNITS) as f32,
            steepest: degrees(steepest),
        })
    }

    /// Each sample within `radius` of `at`, and its distance.
    fn samples_within(&self, at: [f32; 2], radius: f32) -> Vec<([usize; 2], f64)> {
        let (p, radius) = (at.map(f64::from), f64::from(radius));
        self.samples_in(p.map(|v| v - radius), p.map(|v| v + radius))
            .map(|s| (s, away(self.place(s[0], s[1]), p)))
            .filter(|s| s.1 <= radius)
            .collect()
    }

    /// Whether `who` can go from the ground round the brush to the highest
    /// and lowest places under it, with room for its width all the way.
    pub fn climb(&self, at: [f32; 2], radius: f32, who: &Climber) -> Result<Climb> {
        let radius = within("brush size", radius, 0.01, crate::brush::MAX_RADIUS)?;
        let half = within("width", who.width, 0.01, 16.0)? / 2.0;
        let not_known = |what: String| Climb { name: who.name.clone(), ok: None, needs: Some(what) };
        let Some(slope) = who.slope else {
            return Ok(not_known(format!("the steepest slope the {} climbs", who.name)));
        };
        let limit = f64::from(slope).to_radians().tan();
        let p = at.map(f64::from);
        // Room past the brush for it to start from.
        let reach = radius + 4.0 * half + 2.0;
        let (first, n) = (self.origin().map(|v| v + CELL / 2.0), self.cells());
        let span = |a: usize| steps(p[a] - reach, p[a] + reach, first[a], CELL, n[a]);
        let (Some((c0, c1)), Some((r0, r1))) = (span(0), span(1)) else {
            return Ok(not_known("ground under the brush".into()));
        };
        let (w, h) = (c1 - c0 + 1, r1 - r0 + 1);
        let middle = |i: usize| [first[0] + (c0 + i % w) as f64 * CELL, first[1] + (r0 + i / w) as f64 * CELL];

        // Blocked cells push out by half the width.
        let mut clear = vec![true; w * h];
        let k = (half / CELL).floor() as usize;
        for r in r0.saturating_sub(k)..=(r1 + k).min(n[1] - 1) {
            for c in c0.saturating_sub(k)..=(c1 + k).min(n[0] - 1) {
                if self.passes(c, r, limit * limit, who.step) {
                    continue;
                }
                for y in r.saturating_sub(k).max(r0)..=(r + k).min(r1) {
                    for x in c.saturating_sub(k).max(c0)..=(c + k).min(c1) {
                        let d2 = (x.abs_diff(c).pow(2) + y.abs_diff(r).pow(2)) as f64;
                        if d2.sqrt() * CELL <= half {
                            clear[(y - r0) * w + x - c0] = false;
                        }
                    }
                }
            }
        }

        let starts: Vec<usize> = (0..w * h).filter(|&i| away(middle(i), p) >= radius).collect();
        if starts.is_empty() {
            return Ok(not_known("ground round the brush".into()));
        }
        let mut seen = vec![false; w * h];
        let mut open: VecDeque<usize> = starts.into_iter().filter(|&i| clear[i]).collect();
        open.iter().for_each(|&i| seen[i] = true);
        while let Some(i) = open.pop_front() {
            let (x, y) = (i % w, i / w);
            let next = [(x > 0).then(|| i - 1), (x + 1 < w).then_some(i + 1), (y > 0).then(|| i - w), (y + 1 < h).then_some(i + w)];
            for j in next.into_iter().flatten() {
                if clear[j] && !seen[j] {
                    seen[j] = true;
                    open.push_back(j);
                }
            }
        }

        let samples = self.samples_within(at, radius as f32);
        let height = |s: &&([usize; 2], f64)| self.height(s.0[0], s.0[1]);
        let goals = [samples.iter().max_by_key(height), samples.iter().min_by_key(height)];
        // It gets there when it reaches the nearest cell with room for it,
        // which is short of an edge by half its width.
        let near = half + 1.5 * CELL;
        let ok = goals.into_iter().flatten().all(|&(s, _)| {
            let goal = self.place(s[0], s[1]);
            let room = (0..w * h).filter(|&i| clear[i]).map(|i| (away(middle(i), goal), i));
            room.min_by(|a, b| a.0.total_cmp(&b.0)).is_some_and(|(d, i)| d <= near && seen[i])
        });
        Ok(Climb { name: who.name.clone(), ok: Some(ok), needs: None })
    }
}

fn away(a: [f64; 2], b: [f64; 2]) -> f64 {
    let (x, y) = (a[0] - b[0], a[1] - b[1]);
    (x * x + y * y).sqrt()
}
