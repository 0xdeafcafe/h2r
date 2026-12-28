//! What a level's sky document says of its air (docs/engine/native-render/post/weather.md,
//! "From the sky document"): what falls, the lightning, the wind and how far
//! one sees. The document is Studio's (`sky_edit::Sky`), a file `sky.json`
//! among a map's own sources or a `skybox` item of a package; the rest of it,
//! the sky itself, is not read here.
//!
//! ```json
//! {
//!   "weather": {
//!     "rain": { "amount": 0.8, "speed": 3.0, "size": 0.12, "taken": 0.35 },
//!     "lightning": { "often": 4.0, "strength": 0.6 },
//!     "sound": "sound\\ambience\\example\\storm"
//!   },
//!   "wind": { "towards": 40.0, "speed": 1.5, "gusts": 0.4 }
//! }
//! ```
//!
//! A number may have keys over the day, by the hour ([`key_curves::Keyed`]).
use std::io::ErrorKind;
use std::path::Path;

use key_curves::{Keyed, Value};
use serde::Deserialize;

use crate::map_recipe::MapRecipe;

/// What the document of a map made here is called.
pub const MADE_FILE: &str = "sky.json";
/// The hours of a day.
const HOURS: f64 = 24.0;

pub type Number = Keyed<f32>;

/// The air of a level.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AirDoc {
    /// The hour the map stands at, which only a map's own copy says ([`Self::GROUP`]).
    pub hour: Option<f32>,
    pub weather: Weather,
    pub wind: Wind,
    pub fog: Vec<Fog>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct Weather {
    pub rain: Fall,
    pub snow: Fall,
    pub ash: Fall,
    /// Nothing falls here.
    pub dry: Vec<Dry>,
    /// The colour what falls is lit, linear.
    pub tint: Option<Keyed<[f32; 3]>>,
    pub lightning: Lightning,
    /// The looping sound heard everywhere with it, by the name of its tag.
    pub sound: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Fall {
    /// 0 is none and 1 as heavy as it gets.
    pub amount: Number,
    /// World units a second.
    pub speed: Number,
    /// How long a drop is, or how wide a flake or an ash.
    pub size: f32,
    /// How much of the wind's speed it takes.
    pub taken: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct Lightning {
    /// Strikes a minute.
    pub often: Number,
    /// How bright one is, of full daylight.
    pub strength: Number,
    /// How far off they are.
    pub near: f32,
    pub far: f32,
    /// Whether it is heard.
    pub thunder: bool,
    pub seed: u32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct Wind {
    /// The azimuth it blows towards, in degrees.
    pub towards: Number,
    /// World units a second.
    pub speed: Number,
    /// How uneven it is, 0 to 1.
    pub gusts: Number,
}

/// A place that is kept dry.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Dry {
    pub shape: Shape,
    pub floor: f32,
    pub ceiling: f32,
}

/// A shape seen from above. A turn is in degrees counter-clockwise.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Rectangle {
        at: [f32; 2],
        size: [f32; 2],
        #[serde(default)]
        turn: f32,
    },
    Round {
        at: [f32; 2],
        size: [f32; 2],
        #[serde(default)]
        turn: f32,
    },
    Outline {
        points: Vec<[f32; 2]>,
    },
}

/// Fog by distance.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Fog {
    #[serde(default)]
    pub hidden: bool,
    pub area: Area,
    pub starts: Number,
    pub full: Number,
    /// How much it hides there, 0 to 1.
    pub thickest: Number,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Everywhere,
    Inside(serde::de::IgnoredAny),
}

impl Default for Weather {
    fn default() -> Self {
        let none = |speed: f32, size: f32, taken: f32| Fall { amount: 0.0.into(), speed: speed.into(), size, taken };
        Self {
            rain: none(3.0, 0.12, 0.35),
            snow: none(0.45, 0.012, 0.9),
            ash: none(0.25, 0.01, 0.95),
            dry: Vec::new(),
            tint: None,
            lightning: Lightning::default(),
            sound: None,
        }
    }
}

impl Default for Lightning {
    fn default() -> Self {
        Self { often: 0.0.into(), strength: 0.6.into(), near: 150.0, far: 900.0, thunder: true, seed: 0 }
    }
}

impl Default for Wind {
    fn default() -> Self {
        Self { towards: 0.0.into(), speed: 1.0.into(), gusts: 0.3.into() }
    }
}

/// A keyed value at an hour. After the day's last key it goes on to the first
/// of the next.
pub fn at<V: Value>(keyed: &Keyed<V>, hour: f32) -> V {
    keyed.at_round(f64::from(hour), HOURS)
}

/// Whether a number is 0 at every hour.
fn never(number: &Number) -> bool {
    match number {
        Keyed::Fixed(v) => *v <= 0.0,
        Keyed::Curve(c) => c.bounds().1 <= 0.0,
    }
}

impl Shape {
    /// The corners a round is taken as.
    const ROUND: usize = 32;

    /// Its corners in the world, in order.
    pub fn corners(&self) -> Vec<[f32; 2]> {
        let stood = |corners: &mut dyn Iterator<Item = [f32; 2]>, at: &[f32; 2], size: &[f32; 2], turn: f32| {
            let (s, c) = turn.to_radians().sin_cos();
            corners
                .map(|[x, y]| {
                    let (x, y) = (x * size[0] * 0.5, y * size[1] * 0.5);
                    [at[0] + x * c - y * s, at[1] + x * s + y * c]
                })
                .collect()
        };
        match self {
            Shape::Outline { points } => points.clone(),
            Shape::Rectangle { at, size, turn } => {
                stood(&mut [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].into_iter(), at, size, *turn)
            }
            Shape::Round { at, size, turn } => {
                let on = |k: usize| std::f32::consts::TAU * k as f32 / Self::ROUND as f32;
                stood(&mut (0..Self::ROUND).map(|k| [on(k).cos(), on(k).sin()]), at, size, *turn)
            }
        }
    }
}

impl AirDoc {
    /// The tag a map has it in (`level_weather::carried`, whose text has the
    /// hour, the weather and the wind), its name, and its root: how many bytes
    /// of text there are and their address.
    pub const GROUP: [u8; 4] = *b"wthr";
    pub const PATH: &str = r"sky\weather";
    pub const ROOT: usize = 8;

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        serde_json::from_slice(bytes).map_err(|e| e.to_string())
    }

    /// Whether it says nothing of weather: nothing falls at any hour, it never
    /// strikes and nothing is heard. A level it is for keeps its own.
    pub fn says_nothing(&self) -> bool {
        let w = &self.weather;
        [&w.rain, &w.snow, &w.ash].iter().all(|f| never(&f.amount)) && never(&w.lightning.often) && w.sound.is_none()
    }

    /// The one in `sources` (`sources/<map>` of a package); `None` when the
    /// map has no sky of its own.
    pub fn made_here(sources: &Path) -> Result<Option<Self>, String> {
        let at = sources.join(MADE_FILE);
        let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", at.display());
        match hostfs::read(&at) {
            Ok(bytes) => Self::parse(&bytes).map(Some).map_err(|e| fail(&e)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(fail(&e)),
        }
    }
}

impl crate::Package {
    /// The air of a map made here, from its own sky document or from the
    /// recipe it was shared as.
    pub fn air(&self) -> Result<Option<AirDoc>, String> {
        let sources = self.dir.join("sources").join(&self.manifest.base.map);
        if let Some(doc) = AirDoc::made_here(&sources)? {
            return Ok(Some(doc));
        }
        let Some(recipe) = &self.manifest.recipe else {
            return Ok(None);
        };
        let at = self.dir.join(&recipe.file);
        let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", at.display());
        let bytes = hostfs::read(&at).map_err(|e| fail(&e))?;
        let recipe = MapRecipe::decode(&bytes).map_err(|e| fail(&e))?;
        let text = recipe.texts.get(MADE_FILE);
        text.map(|t| AirDoc::parse(t.as_bytes()).map_err(|e| fail(&e))).transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_with_keys_is_read_by_the_hour() {
        let text = br#"{
            "sun": { "anything": 1 },
            "weather": {
                "rain": { "amount": { "keys": [{ "at": 6.0, "value": 0.0 }, { "at": 12.0, "value": 1.0 }] }, "speed": 3.0, "size": 0.12, "taken": 0.35 },
                "ash": { "amount": 0.5, "speed": 0.2, "size": 0.02, "taken": 1.0 },
                "dry": [{ "shape": { "round": { "at": [1.0, 2.0], "size": [4.0, 4.0] } }, "floor": 0.0, "ceiling": 3.0 }],
                "lightning": { "often": 4.0 },
                "tint": [1.0, 0.5, 0.2]
            },
            "wind": { "towards": 90.0 },
            "fog": [{ "id": "a", "area": "everywhere", "soft": 0.0, "colour": "sky", "starts": 10.0, "full": 200.0, "thickest": 0.7 }]
        }"#;
        let doc = AirDoc::parse(text).unwrap();
        assert_eq!((at(&doc.weather.rain.amount, 6.0), at(&doc.weather.rain.amount, 12.0)), (0.0, 1.0));
        assert_eq!(at(&doc.weather.ash.amount, 0.0), 0.5);
        assert_eq!((at(&doc.weather.lightning.often, 0.0), doc.weather.lightning.far), (4.0, 900.0));
        assert_eq!((at(&doc.wind.towards, 0.0), at(&doc.wind.speed, 0.0)), (90.0, 1.0));
        assert_eq!(doc.fog[0].area, Area::Everywhere);
        assert!(!doc.says_nothing());
        let corners = doc.weather.dry[0].shape.corners();
        assert!(corners.iter().all(|c| ((c[0] - 1.0).hypot(c[1] - 2.0) - 2.0).abs() < 1e-4));
    }

    #[test]
    fn a_sky_with_no_weather_says_nothing_and_a_broken_one_is_refused() {
        assert!(AirDoc::parse(b"{}").unwrap().says_nothing());
        let carried = AirDoc::parse(br#"{ "hour": 21.5, "weather": { "lightning": { "often": 2.0 } }, "wind": {}, "legacy": { "falls": "rain" } }"#).unwrap();
        assert!(!carried.says_nothing() && carried.hour == Some(21.5));
        assert!(AirDoc::parse(br#"{ "wind": { "speed": 9.0 } }"#).unwrap().says_nothing());
        assert!(AirDoc::parse(br#"{ "weather": { "rain": { "amount": "much" } } }"#).is_err());
    }

    #[test]
    fn a_turned_rectangle_has_its_corners_turned() {
        let shape = Shape::Rectangle { at: [10.0, 0.0], size: [4.0, 2.0], turn: 90.0 };
        let corners = shape.corners();
        assert!((corners[0][0] - 11.0).abs() < 1e-5 && (corners[0][1] + 2.0).abs() < 1e-5, "{corners:?}");
    }
}
