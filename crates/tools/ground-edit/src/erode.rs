//! Weather: rain that cuts gullies and lays down what it carries, and loose
//! ground that slides until it rests.
//!
//! `rain.rs` says where water runs and what it does there.
//! Settling lays each triangle of the ground that is steeper than loose ground
//! lies a little flatter, about its own middle, and irons out the ripples that
//! leaves.
//!
//! Weather works on the ground as if all of it moved fully; the field eases
//! what came of it into the ground round it.

use serde::{Deserialize, Serialize};

use crate::area::Area;
use crate::field::Field;
use crate::rain;
use crate::stamp::turned;
use crate::{Result, bad, within};

/// The most steps an erosion takes.
pub const MAX_TIME: u32 = 400;
/// Passes of settling a step.
const PASSES: usize = 6;
/// How much of what is too steep a pass takes off a triangle. Six meet at a
/// sample, so more than a third would make the ground swing about its rest.
const EASES: f64 = 0.3;
/// How much of a ripple a step irons out. Over a thirty-second would
/// make them grow.
const IRONS: f64 = 1.0 / 40.0;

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
    /// One step of it. Each is the same: what the last left leads the next.
    pub fn step(&self, field: &mut Field) {
        if self.rain > 0.0 {
            rain::fall(field, self.rain, self.seed);
        }
        if self.settle > 0.0 {
            let before = field.at.clone();
            for _ in 0..PASSES {
                settle(field, self.settle, self.rest);
            }
            iron(field, &before);
        }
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

/// Takes the ripples a few samples long out of ground that has slid since
/// `before`: triangles that come to rest one by one leave them. Even slopes
/// have none to take, long shapes keep theirs, and what one sample gives the
/// next takes, so none is lost.
fn iron(f: &mut Field, before: &[f64]) {
    let [w, h] = f.size;
    let slid: Vec<bool> = f.at.iter().zip(before).map(|(now, was)| now != was).collect();
    // How far each is under the middle of the four round it, four times over.
    let mut bends = vec![0.0; f.at.len()];
    for r in 1..h - 1 {
        for i in r * w + 1..(r + 1) * w - 1 {
            bends[i] = f.at[i - 1] + f.at[i + 1] + f.at[i - w] + f.at[i + w] - 4.0 * f.at[i];
        }
    }
    for i in 0..bends.len() {
        for (j, inside) in [(i + 1, (i + 1) % w != 0), (i + w, i + w < bends.len())] {
            if inside && slid[i] && slid[j] {
                let part = (bends[i] - bends[j]) * IRONS;
                f.at[i] += part;
                f.at[j] -= part;
            }
        }
    }
}
