//! Every number and colour of a sky by name, for a panel to show and set.
//!
//! A name is the part and the field: `sun.strength`, `sky.top`, `sky.stop1`
//! and `sky.stop1_up` for the first colour on the way up,
//! `clouds.cover` for the layer called `clouds`, `mist.starts` for the fog
//! called `mist`.

use key_curves::Keyed;
use serde::Serialize;

use crate::air::Tint;
use crate::doc::{Backdrop, Kind, Op, Place, Sky};
use crate::gradient::STOP_UP;
use crate::{Colour, Number, Result, bad, day, within};

/// A number or a colour in the document.
pub(crate) enum Slot<'a> {
    Number { value: &'a mut Number, range: [f32; 2], unit: &'static str },
    Colour(&'a mut Colour),
}

/// What a dial stands at.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Worth {
    Number { value: f32, range: [f32; 2], unit: &'static str },
    Colour([f32; 3]),
}

/// One row of a panel.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Dial {
    pub name: String,
    pub worth: Worth,
    /// The hours of its keys; none when it is the same all day.
    pub keys: Vec<f32>,
}

/// The brightest a strength may be.
const BRIGHT: f32 = 64.0;

/// All of them, in the order a panel shows them.
fn all(sky: &mut Sky) -> Vec<(String, Slot<'_>)> {
    let mut out: Vec<(String, Slot<'_>)> = Vec::new();
    let number =
        |of: &str, name: &str, value, range, unit| Some((format!("{of}.{name}"), Slot::Number { value, range, unit }));
    let colour = |of: &str, name: &str, value| Some((format!("{of}.{name}"), Slot::Colour(value)));
    let share = [0.0, 1.0];
    let bright = [0.0, BRIGHT];

    let sun = &mut sky.sun;
    out.extend(number("sun", "strength", &mut sun.strength, bright, ""));
    out.extend(colour("sun", "colour", &mut sun.colour));
    out.extend(number("sun", "size", &mut sun.size, [0.0, 60.0], "degrees"));
    out.extend(number("sun", "glow", &mut sun.glow, share, ""));
    out.extend(number("sun", "redden", &mut sun.redden, share, ""));
    match &mut sky.backdrop {
        Backdrop::Gradient(g) => {
            out.extend(colour("sky", "top", &mut g.top));
            for (i, stop) in g.stops.iter_mut().enumerate() {
                out.extend(colour("sky", &format!("stop{}", i + 1), &mut stop.colour));
                out.extend(number("sky", &format!("stop{}_up", i + 1), &mut stop.up, STOP_UP, "degrees"));
            }
            out.extend(colour("sky", "horizon", &mut g.horizon));
            out.extend(colour("sky", "below", &mut g.below));
            out.extend(number("sky", "strength", &mut g.strength, bright, ""));
            out.extend(number("sky", "darkens", &mut g.darkens, share, ""));
        }
        Backdrop::Picture(p) => {
            out.extend(number("sky", "turn", &mut p.turn, [-360.0, 360.0], "degrees"));
            out.extend(number("sky", "strength", &mut p.strength, bright, ""));
            out.extend(colour("sky", "tint", &mut p.tint));
        }
        Backdrop::Plain(value) => out.extend(colour("sky", "colour", value)),
    }
    for layer in &mut sky.layers {
        let id = &*layer.id;
        out.extend(number(id, "strength", &mut layer.strength, bright, ""));
        out.extend(colour(id, "tint", &mut layer.tint));
        let moon = matches!(layer.kind, Kind::Moon(_));
        match &mut layer.kind {
            Kind::Stars(stars) => out.extend(number(id, "size", &mut stars.size, [0.01, 5.0], "degrees")),
            Kind::Moon(orb) | Kind::Planet(orb) => {
                if let Place::At { azimuth, up } = &mut orb.place {
                    out.extend(number(id, "azimuth", azimuth, [-360.0, 360.0], "degrees"));
                    out.extend(number(id, "up", up, [-90.0, 90.0], "degrees"));
                }
                out.extend(number(id, "size", &mut orb.size, [0.01, 170.0], "degrees"));
                out.extend(number(id, "roll", &mut orb.roll, [-360.0, 360.0], "degrees"));
                out.extend(orb.phase.as_mut().and_then(|n| number(id, "phase", n, share, "")));
                out.extend(number(id, "edge", &mut orb.edge, [0.0, 60.0], "degrees"));
                out.extend(orb.dark.as_mut().and_then(|c| colour(id, "dark", c)));
                if moon {
                    out.extend(number(id, "on_ground", &mut orb.lights.ground, [0.0, 4.0], ""));
                    out.extend(number(id, "on_clouds", &mut orb.lights.clouds, [0.0, 4.0], ""));
                }
                out.extend(number(id, "glow", &mut orb.halo.strength, [0.0, 4.0], ""));
                out.extend(number(id, "glow_reach", &mut orb.halo.reach, [0.5, 180.0], "degrees"));
                out.extend(orb.halo.colour.as_mut().and_then(|c| colour(id, "glow_colour", c)));
            }
            Kind::Clouds(clouds) => {
                out.extend(number(id, "cover", &mut clouds.cover, share, ""));
                out.extend(number(id, "height", &mut clouds.height, [1.0, 100_000.0], "units"));
                out.extend(number(id, "drift", &mut clouds.drift, [0.0, 1_000.0], "units a second"));
                out.extend(number(id, "moonlit", &mut clouds.moonlit, [0.0, 4.0], ""));
            }
            Kind::Far(far) => {
                out.extend(number(id, "high", &mut far.high, [0.0, 60.0], "degrees"));
                out.extend(number(id, "haze", &mut far.haze, share, ""));
            }
            Kind::Piece(piece) => {
                for (name, value, range, unit) in piece.dials() {
                    out.extend(number(id, name, value, range, unit));
                }
            }
            Kind::Ring(_) => {}
        }
    }
    let light = &mut sky.light;
    out.extend(number("light", "strength", &mut light.strength, bright, ""));
    out.extend(light.above.as_mut().and_then(|c| colour("light", "above", c)));
    out.extend(light.below.as_mut().and_then(|c| colour("light", "below", c)));
    out.extend(number("light", "moon", &mut light.moon, share, ""));
    out.extend(light.moon_colour.as_mut().and_then(|c| colour("light", "moon_colour", c)));
    for fog in &mut sky.fog {
        let id = &*fog.id;
        out.extend(number(id, "starts", &mut fog.starts, [0.0, 100_000.0], "units"));
        out.extend(number(id, "full", &mut fog.full, [0.01, 100_000.0], "units"));
        out.extend(number(id, "thickest", &mut fog.thickest, share, ""));
        if let Tint::Own(value) = &mut fog.colour {
            out.extend(colour(id, "colour", value));
        }
    }
    let weather = &mut sky.weather;
    for (id, fall) in [("rain", &mut weather.rain), ("snow", &mut weather.snow)] {
        out.extend(number(id, "amount", &mut fall.amount, share, ""));
        out.extend(number(id, "speed", &mut fall.speed, [0.01, 1_000.0], "units a second"));
    }
    out.extend(number("lightning", "often", &mut weather.lightning.often, [0.0, 60.0], "a minute"));
    out.extend(number("lightning", "strength", &mut weather.lightning.strength, bright, ""));
    out.extend(number("wind", "towards", &mut sky.wind.towards, [-360.0, 360.0], "degrees"));
    out.extend(number("wind", "speed", &mut sky.wind.speed, [0.0, 1_000.0], "units a second"));
    out.extend(number("wind", "gusts", &mut sky.wind.gusts, share, ""));
    out
}

pub(crate) fn find<'a>(sky: &'a mut Sky, name: &str) -> Result<Slot<'a>> {
    all(sky)
        .into_iter()
        .find(|d| d.0 == name)
        .map(|d| d.1)
        .ok_or_else(|| bad(name, "the sky has no such number or colour"))
}

/// Checks every value and every key of them all.
pub(crate) fn check(sky: &Sky) -> Result<()> {
    fn hours<V: key_curves::Value>(name: &str, value: &Keyed<V>) -> Result<Vec<V>> {
        let Keyed::Curve(curve) = value else { return Ok(vec![value.at(0.0)]) };
        for key in curve.keys() {
            within(&format!("a key of {name}"), key.at as f32, 0.0, day::HOURS)?;
        }
        Ok(curve.keys().iter().map(|k| k.value).collect())
    }
    for (name, slot) in all(&mut sky.clone()) {
        match slot {
            Slot::Number { value, range: [lo, hi], .. } => {
                hours(&name, value)?.into_iter().try_for_each(|v| within(&name, v, lo, hi))?;
            }
            Slot::Colour(value) => {
                hours(&name, value)?.into_iter().flatten().try_for_each(|v| within(&name, v, 0.0, BRIGHT))?;
            }
        }
    }
    Ok(())
}

/// A key this near to an hour is the one of that hour.
const NEAR: f64 = 0.02;

/// The hour of the key `value` has at `hour`, or `hour`.
fn key_at<V: key_curves::Value>(value: &Keyed<V>, hour: f32) -> f64 {
    let hour = f64::from(hour);
    let near = |c: &key_curves::Curve<V>| c.keys().iter().map(|k| k.at).find(|at| (at - hour).abs() < NEAR);
    value.curve().and_then(near).unwrap_or(hour)
}

/// `value` with `to` at an hour: a key there when it has keys, all day when it
/// has none.
pub(crate) fn turned<V: key_curves::Value>(name: &str, value: &Keyed<V>, hour: f32, to: V) -> Result<Keyed<V>> {
    let mut value = value.clone();
    value.set(key_at(&value, hour), to).map_err(|_| bad(name, "it is not a number"))?;
    Ok(value)
}

fn flipped<V: key_curves::Value>(name: &str, value: &Keyed<V>, hour: f32) -> Result<Keyed<V>> {
    let mut next = value.clone();
    let at = key_at(&next, hour);
    if !next.unkey(at) {
        // What it is there over the whole day, past midnight too.
        let now = day::at(value, hour);
        next.key(at).and_then(|()| next.set(at, now)).map_err(|_| bad(name, "it is not a number"))?;
    }
    Ok(next)
}

impl Sky {
    /// The op that gives a dial a value at an hour, as a panel does: one with
    /// keys gets a key there, one without changes for the whole day.
    pub fn turn_dial(&self, name: &str, hour: f32, to: Worth) -> Result<Op> {
        let mut sky = self.clone();
        let named = name.to_owned();
        match (find(&mut sky, name)?, to) {
            (Slot::Number { value, .. }, Worth::Number { value: to, .. }) => {
                Ok(Op::Number { value: turned(name, value, hour, to)?, name: named })
            }
            (Slot::Colour(value), Worth::Colour(to)) => {
                Ok(Op::Colour { value: turned(name, value, hour, to)?, name: named })
            }
            (Slot::Number { .. }, _) => Err(bad(name, "it is a number")),
            (Slot::Colour(_), _) => Err(bad(name, "it is a colour")),
        }
    }

    /// The op that puts a key at an hour, or takes away the one that is
    /// there. Without its last key a dial is the same all day.
    pub fn flip_key(&self, name: &str, hour: f32) -> Result<Op> {
        let mut sky = self.clone();
        let named = name.to_owned();
        match find(&mut sky, name)? {
            Slot::Number { value, .. } => Ok(Op::Number { value: flipped(name, value, hour)?, name: named }),
            Slot::Colour(value) => Ok(Op::Colour { value: flipped(name, value, hour)?, name: named }),
        }
    }

    /// The colour a dial holds, with all its keys. `None` for a number and
    /// for a name the sky does not have.
    pub fn colour(&self, name: &str) -> Option<crate::Colour> {
        match find(&mut self.clone(), name).ok()? {
            Slot::Colour(value) => Some(value.clone()),
            Slot::Number { .. } => None,
        }
    }

    /// Every number and colour as it is at an hour.
    pub fn dials(&self, hour: f32) -> Vec<Dial> {
        fn keys<V: key_curves::Value>(value: &Keyed<V>) -> Vec<f32> {
            value.curve().map_or_else(Vec::new, |c| c.keys().iter().map(|k| k.at as f32).collect())
        }
        let mut sky = self.clone();
        let row = |(name, slot): (String, Slot<'_>)| match slot {
            Slot::Number { value, range, unit } => {
                Dial { name, worth: Worth::Number { value: day::at(value, hour), range, unit }, keys: keys(value) }
            }
            Slot::Colour(value) => Dial { name, worth: Worth::Colour(day::at(value, hour)), keys: keys(value) },
        };
        all(&mut sky).into_iter().map(row).collect()
    }
}
