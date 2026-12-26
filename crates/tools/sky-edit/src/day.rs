//! The day: the hour it is, and where that puts the sun.

use key_curves::{Curve, Key, Keyed, Value};
use serde::{Deserialize, Serialize};

use crate::{Result, Vec3, angles, apart, bad, cross, plus, scaled, unit, way, within};

/// Hours in a day.
pub const HOURS: f32 = 24.0;

/// What the hour does.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Clock {
    /// It is this hour for good.
    Still { hour: f32 },
    /// A day takes so many minutes, from this hour on.
    Runs { from: f32, minutes: f32 },
}

/// The way the sun goes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Path {
    /// Up in the morning, round, and down in the evening as long after noon.
    Arc {
        /// The azimuth it stands at when it is highest.
        noon: f32,
        /// How far up that is.
        high: f32,
        /// The hour it rises.
        rise: f32,
    },
    /// It stands still, whatever the hour.
    Fixed { azimuth: f32, up: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Day {
    pub clock: Clock,
    pub path: Path,
}

impl Default for Day {
    fn default() -> Day {
        Day { clock: Clock::Still { hour: 13.0 }, path: Path::Arc { noon: 180.0, high: 58.0, rise: 6.0 } }
    }
}

/// An arc as a circle on the sky: how far up it is at an hour is
/// `lean + swing * cos(hours from noon)`.
struct Circle {
    /// Azimuth of noon, in radians.
    noon: f64,
    lean: f64,
    swing: f64,
}

impl Circle {
    /// `None` for an arc no sun makes: a short day with the sun high would
    /// put it further down at midnight than straight down.
    fn new(noon: f32, high: f32, rise: f32) -> Option<Circle> {
        let top = f64::from(high).to_radians().sin();
        let side = (f64::from(12.0 - rise) * 15.0).to_radians().cos();
        let swing = top / (1.0 - side);
        let lean = -swing * side;
        (swing - lean <= 1.0 + 1e-9).then_some(Circle { noon: f64::from(noon).to_radians(), lean, swing })
    }

    fn at(&self, hour: f32) -> Vec3 {
        // As the sun goes over a place at a latitude, at a time of year.
        let sum = (self.swing - self.lean).clamp(-1.0, 1.0).acos();
        let less = (self.swing + self.lean).clamp(-1.0, 1.0).acos();
        let (latitude, tilt) = ((sum + less) / 2.0, (sum - less) / 2.0);
        let turn = (f64::from(hour - 12.0) * 15.0).to_radians();
        let ahead = tilt.cos() * turn.cos() * latitude.sin() - tilt.sin() * latitude.cos();
        // Afternoons are to the right of noon, seen from under it.
        let right = tilt.cos() * turn.sin();
        let up = self.lean + self.swing * turn.cos();
        let (s, c) = self.noon.sin_cos();
        [ahead * c + right * s, ahead * s - right * c, up].map(|v| v as f32)
    }
}

impl Day {
    /// The hour after so many seconds of play, from 0 to 24.
    pub fn hour(&self, seconds: f64) -> f32 {
        match self.clock {
            Clock::Still { hour } => hour,
            Clock::Runs { from, minutes } => {
                (f64::from(from) + seconds / (f64::from(minutes) * 60.0) * 24.0).rem_euclid(24.0) as f32
            }
        }
    }

    /// The way to the sun at an hour. It may be under the horizon.
    pub fn sun(&self, hour: f32) -> Vec3 {
        match self.path {
            Path::Fixed { azimuth, up } => way(azimuth, up),
            Path::Arc { noon, high, rise } => {
                Circle::new(noon, high, rise).map_or_else(|| way(noon, high), |c| c.at(hour))
            }
        }
    }

    /// Straight across the sky from the sun, `on` degrees further along its
    /// path.
    pub(crate) fn across(&self, hour: f32, on: f32) -> Vec3 {
        let from = self.sun(hour).map(|v| -v);
        let later = match self.path {
            Path::Arc { .. } => self.sun((hour + 1.0).rem_euclid(HOURS)).map(|v| -v),
            Path::Fixed { azimuth, .. } => way(azimuth + 90.0, 0.0),
        };
        // Turned about the line both are at right angles to.
        let about = unit(cross(from, later));
        let side = cross(about, from);
        let (s, c) = on.to_radians().sin_cos();
        unit(plus(scaled(from, c), scaled(side, s)))
    }

    /// The hour at which the sun comes nearest to a way: what dragging it
    /// along its path sets. `None` when it stands still.
    pub fn hour_at(&self, to: Vec3) -> Option<f32> {
        let Path::Arc { .. } = self.path else { return None };
        let far = |hour: f32| apart(self.sun(hour), to);
        let mut best = (0..96).map(|k| k as f32 / 4.0).min_by(|a, b| far(*a).total_cmp(&far(*b)))?;
        let mut step = 0.125;
        while step > 1e-4 {
            for hour in [best - step, best + step] {
                if far(hour) < far(best) {
                    best = hour;
                }
            }
            step /= 2.0;
        }
        Some(best.rem_euclid(HOURS))
    }

    /// The sun's height over a day, `count` values from midnight on, in
    /// degrees: the line a day bar draws.
    pub fn heights(&self, count: usize) -> Vec<f32> {
        (0..count).map(|k| angles(self.sun(k as f32 * HOURS / count.max(1) as f32))[1]).collect()
    }

    pub(crate) fn check(&self) -> Result<()> {
        match self.clock {
            Clock::Still { hour } => within("hour", hour, 0.0, HOURS)?,
            Clock::Runs { from, minutes } => {
                within("hour", from, 0.0, HOURS)?;
                within("minutes a day takes", minutes, 0.1, 100_000.0)?;
            }
        }
        match self.path {
            Path::Fixed { azimuth, up } => {
                within("sun's azimuth", azimuth, -360.0, 360.0)?;
                within("sun's height", up, -90.0, 90.0)
            }
            Path::Arc { noon, high, rise } => {
                within("sun's azimuth at noon", noon, -360.0, 360.0)?;
                within("sun's height at noon", high, 1.0, 90.0)?;
                within("hour the sun rises", rise, 0.5, 11.5)?;
                match Circle::new(noon, high, rise) {
                    Some(_) => Ok(()),
                    None => Err(bad(
                        "sun",
                        format!(
                            "it cannot rise at {rise} and stand {high} degrees up at noon; let it rise earlier, or lower the noon"
                        ),
                    )),
                }
            }
        }
    }
}

/// A keyed value at an hour. After the day's last key it goes on to the first
/// of the next, so midnight is no jump.
pub fn at<V: Value>(keyed: &Keyed<V>, hour: f32) -> V {
    let hour = f64::from(hour);
    let Keyed::Curve(curve) = keyed else { return keyed.at(hour) };
    let day = f64::from(HOURS);
    let (first, last) = curve.span();
    if (hour >= first && hour <= last) || curve.keys().len() < 2 {
        return curve.at(hour);
    }
    let days =
        [-day, 0.0, day].into_iter().flat_map(|by| curve.keys().iter().map(move |k| Key { at: k.at + by, ..*k }));
    // Keys at 0 and at 24 are one time of the next day; the first of them is
    // dropped, so the last of a day leads into it.
    let mut keys: Vec<Key<V>> = Vec::new();
    for key in days {
        if keys.last().is_none_or(|was| key.at > was.at) {
            keys.push(key);
        }
    }
    Curve::new(keys).map_or_else(|_| curve.at(hour), |c| c.at(hour))
}
