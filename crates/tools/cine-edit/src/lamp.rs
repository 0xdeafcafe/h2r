//! The lights a timeline's Lights tracks need in the game.
//!
//! The game has no script call that makes a light. A light on an object
//! shines for as long as the object lives, so the build places an object
//! without a model for each look a light has ([`Lamp`]), and the script makes
//! it, moves it, ties it to an actor and takes it away.

use crate::compile::tick;
use crate::doc::SAMPLE;
use crate::play::Flat;
use crate::timeline::{Light, Vec3};

/// The steps a light's brightness and its reach change in, of its most.
const STEPS: f64 = 16.0;
/// The steps a part of its colour changes in.
const SHADES: f64 = 32.0;

/// An object the build places in the scenario for the light on it, which the
/// script makes. It shines the same every way for as long as it is there.
#[derive(Clone, Debug, PartialEq)]
pub struct Lamp {
    /// The scenario object it is.
    pub object: String,
    /// The path of its `scen` and of its `ligh`.
    pub tag: String,
    pub look: Look,
    pub position: Vec3,
}

/// How a light looks for a while.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Red, green and blue, 0 to 1.
    pub colour: Vec3,
    pub brightness: f64,
    /// World units.
    pub reach: f64,
}

/// The looks of a light over its clip, each with the ticks it is for. It is
/// dark in between.
pub(crate) fn looks(light: &Light, f: &Flat) -> Vec<(u32, u32, Look)> {
    let (from, to) = (tick(f.start), tick(f.end));
    let step = |t: u32| (t, (t + SAMPLE).min(to));
    // As it is in the middle of a step.
    let raw: Vec<(u32, u32, Look)> = (from..to)
        .step_by(SAMPLE as usize)
        .map(step)
        .map(|(a, b)| {
            let t = f64::from(a + b) / 2.0;
            let time = f.content(t);
            let look = Look {
                colour: light.colour.at(time),
                brightness: light.brightness.at(time) * f.weight(t),
                reach: light.reach.at(time),
            };
            (a, b, look)
        })
        .collect();
    let most = |of: fn(&Look) -> f64| raw.iter().map(|(.., l)| of(l)).fold(0.0, f64::max);
    let (brightest, farthest) = (most(|l| l.brightness), most(|l| l.reach));
    let mut found: Vec<(u32, u32, Look)> = Vec::new();
    for (a, b, look) in &raw {
        let look = Look {
            colour: look.colour.map(|c| stepped(c.clamp(0.0, 1.0), 1.0, SHADES)),
            brightness: stepped(look.brightness, brightest, STEPS),
            reach: stepped(look.reach, farthest, STEPS),
        };
        if look.brightness <= 0.0 || look.reach <= 0.0 || look.colour == [0.0; 3] {
            continue;
        }
        match found.last_mut() {
            Some((_, end, last)) if *end == *a && *last == look => *end = *b,
            _ => found.push((*a, *b, look)),
        }
    }
    found
}

/// `v` to the nearest of `steps` parts of `most`.
fn stepped(v: f64, most: f64, steps: f64) -> f64 {
    if most <= 0.0 {
        return 0.0;
    }
    (v / most * steps).round() / steps * most
}
