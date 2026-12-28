//! What stands on the model and makes it work: wheels, seats, weight,
//! lights, muzzles. Places are in the model's space: `+X` ahead, `+Y` left,
//! `+Z` up, world units, the ground at `z = 0`.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::doc::{Way, is_name};

/// How it moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drive {
    /// Wheels on the ground, as a Warthog.
    #[default]
    Wheels,
    /// Tracks, turning by the difference, as a Scorpion.
    Tracks,
    /// Held off the ground, as a Ghost.
    Hover,
    /// Flies, as a Banshee.
    Fly,
    /// Nobody drives it: a turret, a wreck, a parked car.
    Still,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Physics {
    #[serde(default)]
    pub way: Way,
    /// Vehicle whose marks were copied, even after the marks are edited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied_from: Option<String>,
    #[serde(default)]
    pub drive: Drive,
    /// Kilograms; by its size when none.
    #[serde(default)]
    pub weight: Option<f32>,
    /// Top speed ahead, world units a second; the lender's when none.
    #[serde(default)]
    pub speed: Option<f32>,
    #[serde(default)]
    pub marks: Vec<Mark>,
}

impl Default for Physics {
    fn default() -> Self {
        Self { way: Way::None, copied_from: None, drive: Drive::default(), weight: None, speed: None, marks: Vec::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    /// Its marker's name in the model.
    pub name: String,
    pub at: [f32; 3],
    /// Which way it faces, turned left of ahead, in degrees.
    #[serde(default)]
    pub facing: f32,
    /// The part it moves with; the body when none.
    #[serde(default)]
    pub on: Option<String>,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Wheel(Wheel),
    /// Where a hovering or flying one is pushed up from.
    Lift { radius: f32 },
    Seat(Seat),
    /// Where the weight balances.
    Balance,
    Lamp,
    Exhaust,
    Muzzle,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wheel {
    pub radius: f32,
    pub width: f32,
    pub driven: bool,
    /// How far it turns to steer, in degrees; 0 for one that does not.
    pub steers: f32,
    /// How far it can move up and down.
    pub spring: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
    Back,
    Front,
    Top,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seat {
    pub role: Sits,
    /// Where on the ground a person gets in; none has no way in yet.
    #[serde(default)]
    pub enter: Option<[f32; 3]>,
    #[serde(default)]
    pub from: Option<Side>,
    /// How near they must stand.
    pub reach: f32,
    /// The seat of the game's own whose animations they use
    /// (`warthog_d`, `warthog_p`, `ghost_d`).
    #[serde(default)]
    pub moves_like: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sits {
    Driver,
    Gunner,
    Passenger,
}

impl Physics {
    pub fn wheels(&self) -> impl Iterator<Item = (&Mark, &Wheel)> {
        self.marks.iter().filter_map(|m| if let What::Wheel(w) = &m.what { Some((m, w)) } else { None })
    }

    pub fn seats(&self) -> impl Iterator<Item = (&Mark, &Seat)> {
        self.marks.iter().filter_map(|m| if let What::Seat(s) = &m.what { Some((m, s)) } else { None })
    }

    pub fn lifts(&self) -> usize {
        self.marks.iter().filter(|m| matches!(m.what, What::Lift { .. })).count()
    }

    pub(crate) fn check(&self) -> Result<(), Error> {
        let mut seen = BTreeSet::new();
        for mark in &self.marks {
            if !is_name(&mark.name) {
                return Err(Error::Name(mark.name.clone()));
            }
            if !seen.insert(&mark.name) {
                return Err(Error::Mark(mark.name.clone()));
            }
            let sizes: Vec<f32> = match &mark.what {
                What::Wheel(w) => vec![w.radius, w.width, w.steers, w.spring],
                What::Lift { radius } => vec![*radius],
                What::Seat(s) => vec![s.reach],
                _ => Vec::new(),
            };
            let bad = |v: &f32| !v.is_finite();
            if mark.at.iter().any(bad) || bad(&mark.facing) || sizes.iter().any(|v| bad(v) || *v < 0.0) {
                return Err(Error::Number(mark.name.clone()));
            }
        }
        if [self.weight, self.speed].into_iter().flatten().any(|v| !(v.is_finite() && v > 0.0)) {
            return Err(Error::Number("the weight or the speed".into()));
        }
        Ok(())
    }
}
