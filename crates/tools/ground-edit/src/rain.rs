//! Rain over a field: where it runs, what it cuts and where it lays it down.
//!
//! All of a step's water is worked out at once. It floods in from the edge,
//! so every place has a way out and pools spill; then what falls on each
//! sample runs down to its lower neighbours, most to the steepest, and adds
//! up on the way. How much ground drains through a place, and how steep it is
//! there, say how hard the water cuts: hillsides shed theirs unmarked, and
//! where enough of it meets a gully starts, which grows downhill as others
//! join it. Cuts are as wide as the water is strong and always wider than a
//! sample. Where the water is slow it lays down what it carries, as fans at
//! the foot of a slope.
//!
//! Rock is not even, and water does not run quite straight down: a pattern
//! from the seed makes some ground harder and leads the water a little, or
//! gullies would lie side by side like the furrows of a field.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::brush::rough;
use crate::field::{Field, smooth};
use crate::sheet::CELL;

/// How much higher water stands than on the sample it leaves by, in cells.
const LEANS: f64 = 1e-4;
/// The samples that drain through a place where water cuts at its plain rate.
const STREAM: f64 = 200.0;
/// How hard water cuts at that rate, a step.
const CUTS: f64 = 2.4;
/// How strong a stream is before it cuts at all: the root of its samples over
/// [`STREAM`]'s, times its slope. Less in stronger rain.
const NEEDS: f64 = 0.15;
/// The share of what it carries that still water lays down on a sample.
const LAYS: f64 = 0.3;
/// The most it lays on one, a step, in cells.
const MOST_LAID: f64 = 0.1;
/// How far the ground seems to rise and fall to the water, in cells, and over
/// what distance, in world units.
const LEADS: (f64, f32) = (1.6, 9.0);
/// How far apart hard and soft rock are, in world units.
const ROCK: f32 = 13.0;

/// What rain finds at a sample, whatever its height.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rock {
    /// How readily it is cut; 1 is plain.
    soft: f64,
    /// How much higher it seems to the water, in cells.
    leads: f64,
}

/// A place the flood has come to. The lowest goes on first, and of two as low
/// the first in the box.
struct Shore {
    water: f64,
    i: u32,
}

impl Ord for Shore {
    fn cmp(&self, other: &Shore) -> Ordering {
        other.water.total_cmp(&self.water).then(other.i.cmp(&self.i))
    }
}

impl PartialOrd for Shore {
    fn partial_cmp(&self, other: &Shore) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Shore {
    fn eq(&self, other: &Shore) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Shore {}

/// The samples round one, and how far each is, in cells.
fn around([w, h]: [usize; 2], i: usize) -> impl Iterator<Item = (usize, f64)> {
    let (x, y) = (i % w, i / w);
    let rows = y.saturating_sub(1)..=(y + 1).min(h - 1);
    let columns = move || x.saturating_sub(1)..=(x + 1).min(w - 1);
    rows.flat_map(move |r| {
        columns().map(move |c| (r * w + c, if r == y || c == x { 1.0 } else { std::f64::consts::SQRT_2 }))
    })
    .filter(move |n| n.0 != i)
}

/// The way water takes over a box.
struct Flow {
    size: [usize; 2],
    /// How high water stands when it runs, in cells: the ground, and in a pool
    /// the way out of it.
    water: Vec<f64>,
    /// Every sample, each after those its water can run to.
    order: Vec<u32>,
    /// Where each is in that order.
    rank: Vec<u32>,
}

/// Where a sample's water goes.
struct Ways {
    count: usize,
    /// The sample, its share of the water, and the slope to it.
    to: [(usize, f64, f64); 8],
}

impl Flow {
    fn over(size: [usize; 2], land: &[f64]) -> Flow {
        let [w, h] = size;
        let n = land.len();
        let mut flow = Flow { size, water: land.to_vec(), order: Vec::with_capacity(n), rank: vec![0; n] };
        let mut come = vec![false; n];
        let mut shores = BinaryHeap::with_capacity(n);
        for i in (0..n).filter(|i| i % w == 0 || i % w == w - 1 || i / w == 0 || i / w == h - 1) {
            come[i] = true;
            shores.push(Shore { water: land[i], i: i as u32 });
        }
        while let Some(Shore { water, i }) = shores.pop() {
            flow.rank[i as usize] = flow.order.len() as u32;
            flow.order.push(i);
            for (j, _) in around(size, i as usize) {
                if !come[j] {
                    come[j] = true;
                    flow.water[j] = land[j].max(water + LEANS);
                    shores.push(Shore { water: flow.water[j], i: j as u32 });
                }
            }
        }
        flow
    }

    fn from(&self, i: usize) -> Ways {
        let mut ways = Ways { count: 0, to: [(0, 0.0, 0.0); 8] };
        let mut whole = 0.0;
        for (j, far) in around(self.size, i) {
            let slope = (self.water[i] - self.water[j]) / far;
            if self.rank[j] < self.rank[i] && slope > 0.0 {
                let pull = slope * slope * slope;
                ways.to[ways.count] = (j, pull, slope);
                ways.count += 1;
                whole += pull;
            }
        }
        for way in &mut ways.to[..ways.count] {
            way.1 /= whole;
        }
        ways
    }
}

impl Ways {
    fn each(&self) -> &[(usize, f64, f64)] {
        &self.to[..self.count]
    }
}

/// One step of rain, `rain` of the hardest there is, 0 to 1.
pub(crate) fn fall(f: &mut Field, rain: f64, seed: u32) {
    let n = f.at.len();
    if f.rock.is_empty() {
        f.rock = (0..n)
            .map(|i| {
                let p = f.sample(i).map(|v| v as f64 * CELL);
                Rock {
                    soft: (1.0 + 1.6 * rough(seed, p, ROCK, 3, false)).max(0.15),
                    leads: LEADS.0 * rough(seed.wrapping_add(99), p, LEADS.1, 3, false),
                }
            })
            .collect();
    }
    let land: Vec<f64> = f.at.iter().zip(&f.rock).map(|(z, rock)| z + rock.leads).collect();
    let flow = Flow::over(f.size, &land);

    // From the top down, everything above a sample is done before it.
    let mut drains = vec![1.0; n];
    // What it cuts, by how wide, and what it lays down and carries.
    let mut cuts = [vec![0.0; n], vec![0.0; n], vec![0.0; n]];
    let (mut laid, mut load) = (vec![0.0; n], vec![0.0f64; n]);
    let needs = NEEDS * (1.3 - 0.75 * rain);
    for &i in flow.order.iter().rev() {
        let i = i as usize;
        let ways = flow.from(i);
        let slope: f64 = ways.each().iter().map(|w| w.1 * w.2).sum();
        let wide = f64::sqrt(drains[i]);
        let stream = wide / STREAM.sqrt();
        let deep = flow.water[i] - land[i];
        if !f.moves(i) {
            // It runs over, and leaves what it carries as it is.
        } else if deep > 10.0 * LEANS {
            // A pool fills.
            let part = load[i].min(deep * 0.3);
            laid[i] += part;
            load[i] -= part;
        } else {
            let power = stream * slope;
            if power > needs {
                let hard = rain * CUTS * f.rock[i].soft * stream.min(4.0);
                // Weak rain needs more water to begin a gully.
                let begun = smooth((wide - 4.0 - 7.0 * (1.0 - rain)) / 9.0);
                // Never below what it runs to, or it would dig a pit.
                let cut = hard / (1.0 + hard) * slope * (1.0 - needs / power) * begun;
                let class = ((wide - 8.0) / 12.0).max(0.0).min(1.0) + ((wide - 20.0) / 60.0).max(0.0).min(1.0);
                let k = usize::from(class >= 1.0);
                cuts[k][i] += cut * (1.0 + k as f64 - class);
                cuts[k + 1][i] += cut * (class - k as f64);
                load[i] += cut;
            }
            let part = (load[i] * LAYS * (1.0 - smooth(power / (2.5 * NEEDS)))).min(MOST_LAID);
            laid[i] += part;
            load[i] -= part;
        }
        // What runs off the edge of the box is gone.
        for &(j, share, _) in ways.each() {
            drains[j] += drains[i] * share;
            load[j] += load[i] * share;
        }
    }

    for (part, reach) in cuts.iter_mut().zip([1, 2, 4]) {
        spread(part, f.size, reach);
    }
    spread(&mut laid, f.size, 4);
    for i in 0..n {
        if f.moves(i) {
            f.at[i] += laid[i] - cuts[0][i] - cuts[1][i] - cuts[2][i];
        }
    }
}

/// Spreads values over the samples round them, `2 * reach` each way, most to
/// the nearest: two passes of the plain average of a line.
fn spread(v: &mut Vec<f64>, [w, h]: [usize; 2], reach: usize) {
    let mut out = vec![0.0; v.len()];
    for _ in 0..2 {
        // Along the rows, then up the columns.
        for (lines, next, len, step) in [(h, w, w, 1), (w, 1, h, w)] {
            for line in 0..lines {
                let at = |k: usize| line * next + k * step;
                let mut sum: f64 = (0..reach.min(len)).map(|k| v[at(k)]).sum();
                let mut count = reach.min(len);
                for k in 0..len {
                    if k + reach < len {
                        sum += v[at(k + reach)];
                        count += 1;
                    }
                    if k > reach {
                        sum -= v[at(k - reach - 1)];
                        count -= 1;
                    }
                    out[at(k)] = sum / count as f64;
                }
            }
            std::mem::swap(v, &mut out);
        }
    }
}
