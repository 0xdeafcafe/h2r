//! What a running game takes of a sky today, in the game's own names, and
//! what it draws of it: so an author is told where the two differ.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::doc::{Backdrop, Kind, Place, Sky};
use crate::{Area, Clock, Path, angles, day};

/// Whether the game draws something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shows {
    Yes,
    /// Some of it, or only on some levels.
    Partly,
    No,
}

/// One line of the list Studio shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    /// What it is about: a kind of layer, or a part of the document.
    pub part: &'static str,
    pub shows: Shows,
    /// What a game does with it today.
    pub how: &'static str,
    /// What is missing; empty when nothing is.
    pub needs: &'static str,
}

const fn row(part: &'static str, shows: Shows, how: &'static str, needs: &'static str) -> Row {
    Row { part, shows, how, needs }
}

/// Whether the game draws [`crate::Veils`]: mist with sides, air by height,
/// air inside an area and either by the hour. Until it does, the Fog tool
/// offers none of them.
pub const DRAWS_VEILS: bool = false;

/// Every part of a sky and what the game does with it.
pub const ROWS: [Row; 20] = [
    row(
        "day",
        Shows::Partly,
        "a map made here is built at one hour; Evolve can run a day over it",
        "the painted sky and its sun going with the day, and the sun's own path: the game walks its own",
    ),
    row(
        "sun",
        Shows::Partly,
        "painted in the sky, and in the light and shadow, of a map made here; its place, and its strength up to 2, on any level in Evolve",
        "its colour, size and glow on a level of the disc",
    ),
    row("gradient", Shows::Partly, "painted on the sky of a map made here", "a level of the disc wearing it"),
    row("picture", Shows::Partly, "painted on the sky of a map made here", "a level of the disc wearing it"),
    row(
        "light",
        Shows::Partly,
        "built into a map made here; on any level, the sky's light at night and how strong moonlight is",
        "the light from above and below by day on a level of the disc",
    ),
    row(
        "stars",
        Shows::Partly,
        "painted on the sky of a map made here",
        "a level of the disc wearing them, and twinkling",
    ),
    row(
        "moon",
        Shows::Partly,
        "painted on the sky of a map made here; its light, and its way when it is across from the sun, on any level",
        "its disc on a level of the disc, and one that moves",
    ),
    row("planet", Shows::Partly, "painted on the sky of a map made here", "a level of the disc wearing it"),
    row("ring", Shows::Partly, "painted on the sky of a map made here", "a level of the disc wearing it"),
    row(
        "clouds",
        Shows::Partly,
        "painted, and still, on the sky of a map made here",
        "clouds that drift, and a level of the disc wearing them",
    ),
    row("far", Shows::Partly, "painted on the sky of a map made here", "a level of the disc wearing them"),
    row("plain", Shows::Yes, "what the view is cleared to, or the painted sky's colour when anything is painted", ""),
    row(
        "piece",
        Shows::Partly,
        "a part of the sky's own model, on a level of the disc and on a map made here, where it stands at the hour the map is built at",
        "a place, a tint and a strength for each part of a sky, taken every frame",
    ),
    row(
        "fog",
        Shows::Partly,
        "the air at a player's start, both of its ramps, over all of a map made here",
        "the view's fog set each frame from where the eye is, how high it is and the hour (Now::veils)",
    ),
    row(
        "mist",
        Shows::No,
        "none with sides. The level mist is its own document, and is drawn",
        "a pass that draws each mist in its shape, after the sky and the water (Now::veils)",
    ),
    row(
        "rain",
        Shows::No,
        "the level's own weather only",
        "the same plates from this document, and the places kept dry",
    ),
    row(
        "snow",
        Shows::No,
        "the level's own weather only",
        "the same plates from this document, and the places kept dry",
    ),
    row("lightning", Shows::No, "nothing", "a flash on the sun's light, and thunder"),
    row("wind", Shows::No, "nothing", "one wind that clouds, waves, fog, rain and snow read"),
    row(
        "keys",
        Shows::No,
        "each number as it is at the hour the map stands at",
        "the game reading a number at its own hour",
    ),
];

/// A sky as the game's own settings (`sky_light::environment::EnvDoc`): the
/// fields there have these names.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Today {
    /// A sun that stands: its yaw and pitch in degrees.
    pub sun: Option<[f32; 2]>,
    /// A day that runs: the hour it starts and how many minutes it takes.
    pub cycle: Option<[f32; 2]>,
    pub strength: f32,
    /// By `sky_clouds::FIELDS` name.
    pub clouds: BTreeMap<String, f32>,
    /// By `sky_light::night::DIALS` name.
    pub night: BTreeMap<String, f32>,
}

/// The strongest sun the game takes.
const STRONGEST: f32 = 2.0;
/// The longest day it takes, in minutes.
const LONGEST: f32 = 24.0 * 60.0;

impl Sky {
    /// What a running game can be set to today. What that leaves out is in
    /// [`Sky::shows`].
    pub fn today(&self) -> Today {
        let hour = self.day.hour(0.0);
        let mut out = Today { strength: day::at(&self.sun.strength, hour).min(STRONGEST), ..Today::default() };
        match (self.day.clock, self.day.path) {
            (Clock::Runs { from, minutes }, Path::Arc { .. }) => out.cycle = Some([from, minutes.min(LONGEST)]),
            _ => out.sun = Some(angles(self.day.sun(hour))),
        }
        let seen = |l: &&crate::Layer| !l.hidden && day::at(&l.strength, hour) > 0.0;
        let clouds = self.layers.iter().filter(seen).find_map(|l| match &l.kind {
            Kind::Clouds(clouds) => Some(clouds),
            _ => None,
        });
        let mut cloud = |name: &str, value: f32| out.clouds.insert(name.to_owned(), value);
        cloud("coverage", clouds.map_or(0.0, |c| day::at(&c.cover, hour)));
        if let Some(clouds) = clouds {
            // World units a second, whatever the hour.
            let [x, y, _] = crate::way(day::at(&self.wind.towards, hour), 0.0);
            let by = day::at(&clouds.drift, hour);
            cloud("altitude", day::at(&clouds.height, hour));
            cloud("wind.x", x * by);
            cloud("wind.y", y * by);
        }
        let moon = self.layers.iter().filter(seen).find_map(|l| match &l.kind {
            Kind::Moon(orb) => Some(orb),
            _ => None,
        });
        let mut night = |name: &str, value: f32| out.night.insert(name.to_owned(), value);
        night("moon.on", f32::from(u8::from(moon.is_some())));
        if let Some(moon) = moon {
            night("moon.strength", day::at(&self.light.moon, 0.0));
            if let Place::AcrossSun { on } = moon.place {
                night("moon.offset", (on + 180.0).rem_euclid(360.0) - 180.0);
            }
        }
        // The game asks for these at night only.
        for (side, colour) in [("up", &self.light.above), ("down", &self.light.below)] {
            if let Some(colour) = colour {
                let by = day::at(&self.light.strength, 0.0);
                for (part, v) in ["r", "g", "b"].into_iter().zip(day::at(colour, 0.0)) {
                    night(&format!("night.sky.{side}.{part}"), (v * by).min(1.0));
                }
            }
        }
        out
    }

    /// The rows about what this sky has, and nothing else, in the list's
    /// order.
    pub fn shows(&self) -> Vec<Row> {
        let layer = |part: &str| {
            self.layers.iter().filter(|l| !l.hidden).any(|l| {
                part == match l.kind {
                    Kind::Stars(_) => "stars",
                    Kind::Moon(_) => "moon",
                    Kind::Planet(_) => "planet",
                    Kind::Ring(_) => "ring",
                    Kind::Clouds(_) => "clouds",
                    Kind::Far(_) => "far",
                    Kind::Piece(_) => "piece",
                }
            })
        };
        let falls = |n: &crate::Number| match n.curve() {
            Some(curve) => curve.keys().iter().any(|k| k.value > 0.0),
            None => n.at(0.0) > 0.0,
        };
        let has = |part: &str| match part {
            "gradient" => matches!(self.backdrop, Backdrop::Gradient(_)),
            "picture" => matches!(self.backdrop, Backdrop::Picture(_)),
            "plain" => matches!(self.backdrop, Backdrop::Plain(_)),
            "fog" => self.fog.iter().any(|f| !f.hidden),
            "mist" => self.mist.iter().any(|m| !m.hidden),
            "rain" => falls(&self.weather.rain.amount),
            "snow" => falls(&self.weather.snow.amount),
            "lightning" => falls(&self.weather.lightning.often),
            "wind" => falls(&self.wind.speed),
            "keys" => self.dials(0.0).iter().any(|d| !d.keys.is_empty()),
            "day" | "sun" | "light" => true,
            other => layer(other),
        };
        let one = |row: &Row| -> Row {
            // Fog over the whole map is the one fog a view has.
            let whole =
                |f: &crate::Fog| f.hidden || (f.area == Area::Everywhere && f.low.is_none() && f.heights.is_none());
            if row.part == "fog" && self.fog.iter().all(whole) {
                return Row {
                    how: "both of its ramps over all of a map made here, by distance",
                    needs: "a level of the disc wearing it",
                    ..*row
                };
            }
            *row
        };
        ROWS.iter().filter(|r| has(r.part)).map(one).collect()
    }
}
