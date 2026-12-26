//! Weather: rain that cuts channels and lays down what it carries, and loose
//! ground that slides until it rests.
//!
//! Rain is drops, one after another. Each runs downhill from a place the
//! seed picks, takes ground with it while it is fast and lightly laden, and
//! lays it down where it slows. Channels come of later drops finding the way
//! earlier ones cut. What a step's drops did is then spread a little over its
//! neighbours, or the ground they come to rest on would be pitted.
//! Settling lays each triangle of the ground that is steeper than loose ground
//! lies a little flatter, about its own middle.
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
/// How far from a drop, in samples, it cuts and lays ground: a cut of one
/// sample is a crack.
const WIDE: f64 = 2.5;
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
            let before = field.at.clone();
            for n in 0..drops {
                drop_of_rain(field, self.rain, |k| hash(self.seed, step as i32, n as i32, k));
            }
            even(field, before);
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
            load -= spread(f, p, load.min(-falls));
        } else if load > room {
            load -= spread(f, p, (load - room) * TAKES);
        } else {
            // Never deeper than the next place, or it would dig a pit.
            load -= spread(f, p, -((room - load) * TAKES * strength).min(falls));
        }
        speed = (speed * speed + falls * 4.0).max(0.0).sqrt();
        size *= LEFT;
        p = next;
    }
}

/// Lays `amount` on the samples about a place, most on the nearest, or below 0
/// takes it from them, and gives how much came of it.
fn spread(f: &mut Field, p: [f64; 2], amount: f64) -> f64 {
    let size = f.size.map(|n| n as i64);
    // About the place itself: about the sample nearest it, the marks of many
    // drops would lie on the grid.
    let [[x0, x1], [y0, y1]] = p.map(|v| [(v - WIDE).ceil() as i64, (v + WIDE).floor() as i64]);
    let places = move || (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| [x, y]));
    let share = |[x, y]: [i64; 2]| {
        let (dx, dy) = (x as f64 - p[0], y as f64 - p[1]);
        (WIDE * WIDE - dx * dx - dy * dy).max(0.0)
    };
    let whole: f64 = places().map(share).sum();
    let mut moved = 0.0;
    for [x, y] in places() {
        if x < 0 || y < 0 || x >= size[0] || y >= size[1] {
            continue;
        }
        let i = (y * size[0] + x) as usize;
        if f.moves(i) {
            let part = amount * share([x, y]) / whole;
            f.at[i] += part;
            moved += part;
        }
    }
    moved
}

/// Spreads what has changed since `before` over its neighbours, along and then
/// up. What one gives the next takes, so none is lost.
fn even(f: &mut Field, before: Vec<f64>) {
    let [w, h] = f.size;
    let mut change: Vec<f64> = f.at.iter().zip(&before).map(|(now, was)| now - was).collect();
    for (step, [across, up]) in [(1, [w - 1, h]), (w, [w, h - 1])] {
        let was = change.clone();
        for i in (0..up).flat_map(|r| (0..across).map(move |c| r * w + c)) {
            if f.moves(i) && f.moves(i + step) {
                let part = (was[i] - was[i + step]) / 4.0;
                change[i] -= part;
                change[i + step] += part;
            }
        }
    }
    for ((at, was), change) in f.at.iter_mut().zip(before).zip(change) {
        *at = was + change;
    }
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
