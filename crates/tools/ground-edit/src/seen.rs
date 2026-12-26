//! What each place of the ground sees of the sky and of the sun, for the
//! light of a built level: hills throw their shadows and a hollow is darker
//! than open ground, whatever triangles they are made of.
//!
//! ```text
//!              sun  ·
//!                 ·          a place follows the sun's way over the heights:
//!     ▲         ·            the nearest it comes to the ground, against how
//!    ▲ ▲__    ·              far off that is, says how much of the sun shows
//!   ▲     \_·__x___
//! ```

use crate::sheet::{CELL, Ground};

/// Half the angle over which the edge of a shadow fades, as its tangent: a
/// little over the sun's own, for a hill's edge is grass and not a knife.
const EDGE: f64 = 0.02;
/// Ways round a place in which the sky is looked for.
const ROUND: usize = 12;
/// How far the sky is looked for, in world units.
const FAR: f64 = 64.0;
/// The least of the sky a place sees: light comes back off the ground round
/// it.
const LEAST: f64 = 0.25;

/// What one place sees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub z: f32,
    pub normal: [f32; 3],
    /// Of the sky over its own slope, 0 to 1.
    pub sky: f32,
    /// Of the sun, 0 to 1, wherever the place itself faces.
    pub sun: f32,
}

/// Values a sample, read between them.
struct Between<'a, T> {
    of: &'a [T],
    columns: usize,
    rows: usize,
}

impl<T: Copy + Into<f64>> Between<'_, T> {
    /// At `(x, y)` in samples, held at the edges.
    fn at(&self, x: f64, y: f64) -> f64 {
        let (x, y) = (x.clamp(0.0, (self.columns - 1) as f64), y.clamp(0.0, (self.rows - 1) as f64));
        let (c, r) = ((x as usize).min(self.columns - 2), (y as usize).min(self.rows - 2));
        let (u, v) = (x - c as f64, y - r as f64);
        let get = |c: usize, r: usize| -> f64 { self.of[r * self.columns + c].into() };
        let low = get(c, r) * (1.0 - u) + get(c + 1, r) * u;
        let high = get(c, r + 1) * (1.0 - u) + get(c + 1, r + 1) * u;
        low * (1.0 - v) + high * v
    }
}

impl Ground {
    /// What `columns` by `rows` places spread evenly over the whole sheet,
    /// its edges included, see. `to_sun` is the unit way to the sun. In rows
    /// from the corner with the least x and y, along x first.
    pub fn seen(&self, to_sun: [f32; 3], columns: usize, rows: usize) -> Vec<Seen> {
        let (w, h) = (self.columns(), self.rows());
        let z: Vec<f32> = (0..w * h).map(|i| self.z(i % w, i / w)).collect();
        let normals: Vec<[f32; 3]> = (0..w * h).map(|i| self.normal(i % w, i / w)).collect();
        let part = |k: usize| -> Vec<f32> { normals.iter().map(|n| n[k]).collect() };
        let parts = [part(0), part(1)];
        let heights = Between { of: &z, columns: w, rows: h };
        let slopes = [0, 1].map(|k| Between { of: &parts[k], columns: w, rows: h });
        let highest = f64::from(z.iter().copied().fold(f32::MIN, f32::max));
        let open = self.openness(&heights, &normals, highest);
        let open = Between { of: &open.1, columns: open.0[0], rows: open.0[1] };

        let sun = to_sun.map(f64::from);
        let flat = (sun[0] * sun[0] + sun[1] * sun[1]).sqrt();
        let step = [(w - 1) as f64 / (columns.max(2) - 1) as f64, (h - 1) as f64 / (rows.max(2) - 1) as f64];
        let mut out = Vec::with_capacity(columns * rows);
        for r in 0..rows {
            for c in 0..columns {
                let (x, y) = (c as f64 * step[0], r as f64 * step[1]);
                let from = heights.at(x, y);
                let lit = if sun[2] <= 0.0 {
                    0.0
                } else if flat < 1e-6 {
                    1.0
                } else {
                    let way = [sun[0] / flat, sun[1] / flat];
                    shone(&heights, [x, y], from, way, sun[2] / flat, highest)
                };
                let [nx, ny] = [0, 1].map(|k| slopes[k].at(x, y));
                let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
                out.push(Seen {
                    z: from as f32,
                    normal: [nx as f32, ny as f32, nz as f32],
                    sky: open.at(x / 2.0, y / 2.0) as f32,
                    sun: lit as f32,
                });
            }
        }
        out
    }

    /// The share of the sky every second sample sees over its own slope, and
    /// how many there are along x and y.
    fn openness(&self, heights: &Between<f32>, normals: &[[f32; 3]], highest: f64) -> ([usize; 2], Vec<f32>) {
        let (w, h) = (self.columns(), self.rows());
        let ways: [[f64; 2]; ROUND] = std::array::from_fn(|k| {
            let (s, c) = (std::f64::consts::TAU * k as f64 / ROUND as f64).sin_cos();
            [c, s]
        });
        let size = [w.div_ceil(2), h.div_ceil(2)];
        let mut out = Vec::with_capacity(size[0] * size[1]);
        for r in (0..h).step_by(2) {
            for c in (0..w).step_by(2) {
                let (from, n) = (f64::from(self.z(c, r)), normals[r * w + c].map(f64::from));
                let mut hidden = 0.0;
                for way in ways {
                    // Its own slope is no hill in its way: a face takes less
                    // of the sky for leaning, and that is counted by whoever
                    // lights it.
                    let own = -(n[0] * way[0] + n[1] * way[1]) / n[2].max(1e-6);
                    let mut over = own.atan();
                    let mut d = CELL * 2.0;
                    while d < FAR && highest - from > d * own {
                        let (x, y) = (c as f64 + way[0] * d / CELL, r as f64 + way[1] * d / CELL);
                        if x < 0.0 || y < 0.0 || x > (w - 1) as f64 || y > (h - 1) as f64 {
                            break;
                        }
                        over = over.max(((heights.at(x, y) - from) / d).atan());
                        d *= 1.35;
                    }
                    let s = (over - own.atan()).clamp(0.0, std::f64::consts::FRAC_PI_2).sin();
                    hidden += s * s;
                }
                out.push((1.0 - hidden / ROUND as f64).max(LEAST) as f32);
            }
        }
        (size, out)
    }
}

/// How much of the sun a place sees: `way` is the level way to it, a unit
/// long, and `climb` how much its light rises for each unit of that.
fn shone(heights: &Between<f32>, at: [f64; 2], from: f64, way: [f64; 2], climb: f64, highest: f64) -> f64 {
    let mut shows: f64 = 1.0;
    // From just off the ground, so a place is not in its own way.
    let from = from + 0.03;
    let mut d = CELL;
    loop {
        let over = from + d * climb;
        if over > highest + EDGE * d {
            return shows * shows * (3.0 - 2.0 * shows);
        }
        let (x, y) = (at[0] + way[0] * d / CELL, at[1] + way[1] * d / CELL);
        if x < 0.0 || y < 0.0 || x > (heights.columns - 1) as f64 || y > (heights.rows - 1) as f64 {
            return shows * shows * (3.0 - 2.0 * shows);
        }
        shows = shows.min(((over - heights.at(x, y)) / (EDGE * d) * 0.5 + 0.5).clamp(0.0, 1.0));
        if shows <= 0.0 {
            return 0.0;
        }
        d += (d * 0.02).max(CELL * 0.75);
    }
}
