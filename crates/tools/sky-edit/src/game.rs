//! What a running game takes of a sky today, in the game's own names, and
//! what it draws of it: so an author is told where the two differ.

use std::collections::BTreeMap;

use serde::Serialize;
use sky_clouds::SkyClouds;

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

/// Every part of a sky and what the game does with it.
pub const ROWS: [Row; 21] = [
    row(
        "day",
        Shows::Partly,
        "a level's sky is built at one hour; Evolve can run a day over it",
        "the painted sky and its sun going with the day, and the sun's own path: the game walks its own",
    ),
    row(
        "sun",
        Shows::Partly,
        "painted in the sky, and in the light of the level; its place, and its strength up to 2, as the game runs in Evolve",
        "the shadows baked for a level of the disc, which stay where they lie",
    ),
    row("gradient", Shows::Yes, "painted on the level's sky", ""),
    row("picture", Shows::Yes, "painted on the level's sky", ""),
    row(
        "light",
        Shows::Partly,
        "built into a map made here; a level of the disc has its baked light taken to its colour and strength",
        "the light from above and from below told apart on a level of the disc",
    ),
    row("stars", Shows::Partly, "painted on the level's sky", "twinkling"),
    row("moon", Shows::Partly, "painted on the level's sky, and in the light of the level", "one that moves"),
    row("planet", Shows::Yes, "painted on the level's sky", ""),
    row("ring", Shows::Yes, "painted on the level's sky", ""),
    row(
        "clouds",
        Shows::Partly,
        "painted on the level's sky, and with depth in their place under Evolve",
        "painted ones that drift",
    ),
    row("far", Shows::Yes, "painted on the level's sky", ""),
    row(
        "plain",
        Shows::Yes,
        "what the view is cleared to, or the painted sky's colour when anything is painted",
        "",
    ),
    row(
        "piece",
        Shows::Partly,
        "a part of the sky's own model, where it stands at the hour the sky is built at",
        "a place, a tint and a strength for each part of a sky, taken every frame",
    ),
    row(
        "fog",
        Shows::Partly,
        "the air at a player's start, both of its ramps, over all of a map made here",
        "the view's fog set each frame from where the eye is, how high it is and the hour",
    ),
    row(
        "rain",
        Shows::Yes,
        "Evolve has it in the air, lit by all there is; Retail and an original Xbox have Halo 2's own flat sheets of it",
        "",
    ),
    row(
        "snow",
        Shows::Yes,
        "Evolve has it in the air, lit by all there is; Retail and an original Xbox have Halo 2's own flat sheets of it",
        "",
    ),
    row(
        "ash",
        Shows::Yes,
        "Evolve has it in the air, lit by all there is; Retail and an original Xbox have Halo 2's own sheets of blown specks, in its colour",
        "",
    ),
    row(
        "lightning",
        Shows::Partly,
        "Evolve has the flash on the clouds, the mist and the ground, and the thunder after it",
        "Retail and an original Xbox drawing it: Halo 2 has no lightning of its own",
    ),
    row(
        "sound",
        Shows::Partly,
        "Evolve plays it all over the level",
        "Retail and an original Xbox playing it: a part of a level has one sound behind it there, its own",
    ),
    row(
        "wind",
        Shows::Partly,
        "leans the level's rain, snow and ash, and is the way its clouds with depth go",
        "one wind that painted clouds, waves and fog read too",
    ),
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
    /// By `sky_light::night::DIALS` name.
    pub night: BTreeMap<String, f32>,
}

/// The strongest sun the game takes.
const STRONGEST: f32 = 2.0;
/// The lowest the light on clouds with depth stands, in degrees.
const LOWEST: f32 = 2.0;
/// The heights a layer of them has: nearer it is on the ground, and further
/// off its depth is not seen.
const HEIGHTS: [f32; 2] = [60.0, 6_000.0];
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

    /// Whether it has clouds to see at `hour`.
    pub fn has_clouds(&self, hour: f32) -> bool {
        self.clouds(hour).is_some()
    }

    /// Its clouds, the nearest of them where it has several.
    fn clouds(&self, hour: f32) -> Option<&crate::Clouds> {
        let seen = |l: &&crate::Layer| !l.hidden && day::at(&l.strength, hour) > 0.0;
        self.layers.iter().rev().filter(seen).find_map(|l| match &l.kind {
            Kind::Clouds(clouds) if day::at(&clouds.cover, hour) > 0.0 => Some(clouds),
            _ => None,
        })
    }

    /// What its clouds are where they have depth, at `hour`: a layer of air at
    /// their height that goes with their wind
    /// (docs/engine/native-render/post/clouds.md, "In the painting's place").
    /// Where they are, how much of the sky they cover and their colour are the
    /// painted ones', which it stands in for. `None` with none to see.
    pub fn depth(&self, hour: f32) -> Option<SkyClouds> {
        let clouds = self.clouds(hour)?;
        let [x, y, _] = crate::way(day::at(&self.wind.towards, hour), 0.0);
        let by = day::at(&clouds.drift, hour);
        let up = |way: crate::Vec3| angles(way)[1] > 0.0;
        // At night they are lit by the moon.
        let moons = self.layers.iter().filter(|l| !l.hidden).filter_map(|l| match &l.kind {
            Kind::Moon(orb) => Some(self.disc(orb, hour).way),
            _ => None,
        });
        let light = std::iter::once(self.day.sun(hour)).chain(moons).find(|way| up(*way));
        let [azimuth, high] = light.map_or([0.0, LOWEST], angles);
        let layer = SkyClouds {
            wind: [x * by, y * by],
            sun_azimuth_deg: azimuth,
            sun_elevation_deg: high.clamp(LOWEST, 90.0),
            ..SkyClouds::sheet(day::at(&clouds.height, hour).clamp(HEIGHTS[0], HEIGHTS[1]))
        };
        layer.check().is_ok().then_some(layer)
    }

    /// The source of the `clds` tag [`Sky::depth`] is in a build whose clouds
    /// are painted with the shaders `painted`, by their tags' paths. `None`
    /// with no clouds to see, or with none painted for it to stand in for.
    pub fn depth_source(&self, hour: f32, painted: &[String]) -> Option<String> {
        let layer = self.depth(hour).filter(|_| !painted.is_empty())?;
        Some(sky_clouds::tag::write_source(&layer, painted))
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
            "rain" => falls(&self.weather.rain.amount),
            "snow" => falls(&self.weather.snow.amount),
            "ash" => falls(&self.weather.ash.amount),
            "lightning" => falls(&self.weather.lightning.often),
            "sound" => self.weather.sound.is_some(),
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
