//! Weather: rain that cuts channels and lays down what it carries, and loose
//! ground that slides until it rests.
//!
//! Rain is drops, one after another. Each runs downhill from a place the
//! seed picks, takes ground with it while it is fast and lightly laden, and
//! lays it down where it slows. Channels come of later drops finding the way
//! earlier ones cut. Settling lays each triangle of the ground that is
//! steeper than loose ground lies a little flatter, about its own middle.
//!
//! Weather works on the ground as if all of it moved fully; the field eases
//! what came of it into the ground round it.

use forge_shapes::noise::{hash, unit};
use serde::{Deserialize, Serialize};

use crate::area::Area;
use crate::field::Field;
use crate::stamp::turned;
use crate::{Result, bad, within};

/// The most steps an erosion takes.
pub const MAX_TIME: u32 = 400;
/// Drops a step, one to so many samples.
const SAMPLES_A_DROP: usize = 40;
/// The most samples a drop passes.
const LIFE: usize = 48;
/// How much of its way a drop keeps from one sample to the next.
const KEEPS: f64 = 0.1;
/// How much a drop of full size and speed carries for each unit it falls.
const CARRIES: f64 = 4.0;
/// How soon a drop takes up what it could carry, and lays down what it
/// cannot.
const TAKES: f64 = 0.3;
/// The share of a drop left after each sample.
const LEFT: f64 = 0.97;
/// Samples from a drop its cut reaches: a cut of one sample is a crack.
const CUT: i64 = 2;
/// Passes of settling a step.
const PASSES: usize = 6;
/// How much of what is too steep a pass takes off a triangle. Six meet at a
/// sample, so more than a third would make the ground swing about its rest.
const EASES: f64 = 0.3;

fn soft() -> f32 {
    4.0
}

fn half() -> f32 {
    0.5
}

fn time() -> u32 {
    40
}

fn rest() -> f32 {
    34.0
}

/// Weathers an area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Erode {
    pub area: Area,
    /// How far in from the area's edge, and off locked ground and joins, it
    /// comes to full strength, in world units.
    #[serde(default = "soft")]
    pub soft: f32,
    /// How hard rain cuts, 0 to 1.
    #[serde(default = "half")]
    pub rain: f32,
    /// How readily loose ground slides, 0 to 1.
    #[serde(default = "half")]
    pub settle: f32,
    /// The steepest loose ground lies, in degrees.
    #[serde(default = "rest")]
    pub rest: f32,
    /// How many steps, 1 to [`MAX_TIME`]. The first steps of a long erosion
    /// are the steps of a short one.
    #[serde(default = "time")]
    pub time: u32,
    #[serde(default)]
    pub seed: u32,
}

impl Erode {
    pub fn new(area: Area) -> Erode {
        Erode { area, soft: soft(), rain: half(), settle: half(), rest: rest(), time: time(), seed: 0 }
    }

    pub(crate) fn check(&self) -> Result<Weather> {
        within("erosion edge", self.soft, 0.0, 1_024.0)?;
        if !(1..=MAX_TIME).contains(&self.time) {
            return Err(bad("erosion time", format!("{} steps; it takes 1 to {MAX_TIME}", self.time)));
        }
        let weather = Weather {
            rain: within("rain", self.rain, 0.0, 1.0)?,
            settle: within("settling", self.settle, 0.0, 1.0)?,
            rest: steepness(within("loose slope", self.rest, 5.0, 80.0)?),
            seed: self.seed,
        };
        if weather.rain == 0.0 && weather.settle == 0.0 {
            return Err(bad("erosion", "it needs rain or settling"));
        }
        Ok(weather)
    }
}

/// Rise over run of a slope in degrees.
pub(crate) fn steepness(degrees: f64) -> f64 {
    let (cos, sin) = turned(degrees);
    sin / cos
}

/// What one step of weather does.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Weather {
    pub rain: f64,
    pub settle: f64,
    /// Rise over run loose ground lies at.
    pub rest: f64,
    pub seed: u32,
}

impl Weather {
    /// Step `step` of it.
    pub fn step(&self, field: &mut Field, step: u32) {
        if self.rain > 0.0 {
            let drops = field.moving.len() / SAMPLES_A_DROP + 1;
            for n in 0..drops {
                drop_of_rain(field, self.rain, |k| hash(self.seed, step as i32, n as i32, k));
            }
        }
        if self.settle > 0.0 {
            for _ in 0..PASSES {
                settle(field, self.settle, self.rest);
            }
        }
    }
}

/// The height at a place in the box, and the slope along x and y.
fn tilt(f: &Field, p: [f64; 2]) -> (f64, [f64; 2]) {
    let w = f.size[0];
    let cell = p.map(|v| v.floor());
    let [u, v] = [p[0] - cell[0], p[1] - cell[1]];
    let i = cell[1] as usize * w + cell[0] as usize;
    let (sw, se, nw, ne) = (f.at[i], f.at[i + 1], f.at[i + w], f.at[i + w + 1]);
    let (south, north) = (sw + (se - sw) * u, nw + (ne - nw) * u);
    (south + (north - south) * v, [(se - sw) * (1.0 - v) + (ne - nw) * v, north - south])
}

/// Runs one drop. `roll` gives it its numbers.
fn drop_of_rain(f: &mut Field, strength: f64, roll: impl Fn(i32) -> u32) {
    let [w, h] = f.size;
    let on = |p: [f64; 2]| p[0] >= 0.0 && p[1] >= 0.0 && p[0] < (w - 1) as f64 && p[1] < (h - 1) as f64;
    let start = f.moving[((u64::from(roll(0)) * f.moving.len() as u64) >> 32) as usize] as usize;
    let mut p = [(start % w) as f64 + f64::from(unit(roll(1))), (start / w) as f64 + f64::from(unit(roll(2)))];
    let mut way = [0.0f64; 2];
    let (mut speed, mut size, mut load) = (1.0f64, 1.0f64, 0.0f64);
    for _ in 0..LIFE {
        if !on(p) {
            break;
        }
        let (here, slope) = tilt(f, p);
        way = [0, 1].map(|a| way[a] * KEEPS - slope[a] * (1.0 - KEEPS));
        let len = (way[0] * way[0] + way[1] * way[1]).sqrt();
        if len < 1e-9 {
            break;
        }
        let next = [0, 1].map(|a| p[a] + way[a] / len);
        way = way.map(|v| v / len);
        if !on(next) {
            break;
        }
        let falls = here - tilt(f, next).0;
        let room = falls.max(0.01) * speed * size * CARRIES;
        if falls <= 0.0 {
            // Into a dip: fill it, no higher than the way out.
            load -= lay(f, p, load.min(-falls));
        } else if load > room {
            load -= lay(f, p, (load - room) * TAKES);
        } else {
            // Never deeper than the next place, or it would dig a pit.
            load += cut(f, p, ((room - load) * TAKES * strength).min(falls));
        }
        speed = (speed * speed + falls * 4.0).max(0.0).sqrt();
        size *= LEFT;
        p = next;
    }
}

/// Lays `amount` on the four samples round a place, and gives how much
/// stayed.
fn lay(f: &mut Field, p: [f64; 2], amount: f64) -> f64 {
    let w = f.size[0];
    let cell = p.map(|v| v.floor());
    let [u, v] = [p[0] - cell[0], p[1] - cell[1]];
    let i = cell[1] as usize * w + cell[0] as usize;
    let mut laid = 0.0;
    for (i, share) in [(i, (1.0 - u) * (1.0 - v)), (i + 1, u * (1.0 - v)), (i + w, (1.0 - u) * v), (i + w + 1, u * v)] {
        if f.moves(i) {
            f.at[i] += amount * share;
            laid += amount * share;
        }
    }
    laid
}

/// Takes `amount` from the samples about a place, most from the nearest, and
/// gives how much came.
fn cut(f: &mut Field, p: [f64; 2], amount: f64) -> f64 {
    let [w, h] = f.size.map(|n| n as i64);
    let near = p.map(|v| v.round() as i64);
    let round = || (-CUT..=CUT).flat_map(|y| (-CUT..=CUT).map(move |x| [x, y]));
    let share = |[x, y]: [i64; 2]| (CUT * CUT + 1 - x * x - y * y).max(0) as f64;
    let whole: f64 = round().map(share).sum();
    let mut taken = 0.0;
    for d in round() {
        let [x, y] = [near[0] + d[0], near[1] + d[1]];
        if x >= 0 && y >= 0 && x < w && y < h && f.moves((y * w + x) as usize) {
            let part = amount * share(d) / whole;
            f.at[(y * w + x) as usize] -= part;
            taken += part;
        }
    }
    taken
}

/// One pass of settling. Every triangle is read before any sample is moved, so
/// there is no first and last. It goes by the triangles the game draws and
/// walks on: samples can all lie at rest with their neighbours while the face
/// between three of them is steeper.
fn settle(f: &mut Field, strength: f64, rest: f64) {
    let [w, h] = f.size;
    let mut moved = vec![0.0; f.at.len()];
    for r in 0..h - 1 {
        for c in 0..w - 1 {
            let sw = r * w + c;
            let ne = sw + w + 1;
            // The middle one has the right angle.
            for three in [[sw, sw + 1, ne], [sw, sw + w, ne]] {
                // One that is held would not take its share.
                if !three.iter().all(|&i| f.moves(i)) {
                    continue;
                }
                let [a, b, d] = three.map(|i| f.at[i]);
                let slope = ((b - a) * (b - a) + (d - b) * (d - b)).sqrt();
                if slope > rest {
                    let mean = (a + b + d) / 3.0;
                    let part = strength * EASES * (1.0 - rest / slope);
                    // What they move adds up to nothing, so none is lost.
                    for (i, z) in three.into_iter().zip([a, b, d]) {
                        moved[i] -= (z - mean) * part;
                    }
                }
            }
        }
    }
    for &i in &f.moving {
        f.at[i as usize] += moved[i as usize];
    }
}
