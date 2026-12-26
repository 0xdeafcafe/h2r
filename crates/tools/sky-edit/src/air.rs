//! What the air holds: fog, rain, snow and wind.

use forge_shapes::noise::{hash, unit as part, value};
use ground_edit::{outline::Outline, stamp::turned};
use serde::{Deserialize, Serialize};

use crate::{Colour, Now, Number, Result, Sky, Vec3, bad, day, mix, mix3, plus, scaled, smooth, way, within};

/// The most places rain and snow are kept out of.
pub const MAX_DRY: usize = 256;
/// Sound goes so many world units a second: 343 metres.
const SOUND: f32 = 112.5;

/// A shape seen from above.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Rectangle {
        /// Its middle.
        at: [f32; 2],
        size: [f32; 2],
        /// Degrees counter-clockwise.
        #[serde(default)]
        turn: f32,
    },
    Outline {
        points: Vec<[f32; 2]>,
    },
}

/// Part of a map: a shape from a floor up to a ceiling.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Volume {
    pub shape: Shape,
    pub floor: f32,
    pub ceiling: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Everywhere,
    Inside(Volume),
}

/// What colour fog is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tint {
    /// The sky's own low over the horizon, that way.
    Sky,
    Own(Colour),
}

/// Fog that lies low.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Low {
    /// It is whole up to this height.
    pub base: f32,
    /// This much higher there is a third of it left.
    pub fall: f32,
}

/// One area of fog. An eye in it sees it all round.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fog {
    pub id: String,
    #[serde(default)]
    pub hidden: bool,
    pub area: Area,
    /// It comes in over this many world units, half of them either side of
    /// the area's edge.
    pub soft: f32,
    pub colour: Tint,
    /// How far off it begins, and how far off it is at its thickest.
    pub starts: Number,
    pub full: Number,
    /// How much it hides there, 0 to 1.
    pub thickest: Number,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low: Option<Low>,
}

impl Fog {
    /// Fog over the whole map, in the sky's colour.
    pub fn everywhere(id: impl Into<String>, starts: f32, full: f32, thickest: f32) -> Fog {
        Fog {
            id: id.into(),
            hidden: false,
            area: Area::Everywhere,
            soft: 0.0,
            colour: Tint::Sky,
            starts: starts.into(),
            full: full.into(),
            thickest: thickest.into(),
            low: None,
        }
    }

    pub(crate) fn check(&self) -> Result<()> {
        let part = |what: &str, v: f32, lo: f32, hi: f32| within(&format!("{}'s {what}", self.id), v, lo, hi);
        if let Area::Inside(volume) = &self.area {
            volume.check(&self.id)?;
        }
        part("soft edge", self.soft, 0.0, 10_000.0)?;
        if let Some(low) = self.low {
            part("base", low.base, -1e5, 1e5)?;
            part("fall", low.fall, 0.01, 1e5)?;
        }
        Ok(())
    }
}

/// Rain or snow.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fall {
    /// 0 is none and 1 as heavy as it gets.
    pub amount: Number,
    /// How fast it comes down, in world units a second.
    pub speed: Number,
    /// How long a drop is drawn, or how wide a flake, in world units.
    pub size: f32,
    /// How much of the wind's speed it takes, 0 to 1.
    pub taken: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Lightning {
    /// Strikes a minute.
    pub often: Number,
    /// How bright one is, of full daylight.
    pub strength: Number,
    /// How far off they are, in world units.
    pub near: f32,
    pub far: f32,
    /// Whether it is heard.
    pub thunder: bool,
    pub seed: u32,
}

impl Default for Lightning {
    fn default() -> Lightning {
        Lightning { often: 0.0.into(), strength: 0.6.into(), near: 150.0, far: 900.0, thunder: true, seed: 0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Weather {
    pub rain: Fall,
    pub snow: Fall,
    /// Neither falls here: under a roof, in a cave.
    pub dry: Vec<Volume>,
    pub lightning: Lightning,
}

impl Default for Weather {
    fn default() -> Weather {
        Weather {
            rain: Fall { amount: 0.0.into(), speed: 3.0.into(), size: 0.12, taken: 0.35 },
            snow: Fall { amount: 0.0.into(), speed: 0.45.into(), size: 0.012, taken: 0.9 },
            dry: Vec::new(),
            lightning: Lightning::default(),
        }
    }
}

/// One wind for the map. Clouds go its way at a speed of their own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wind {
    /// The azimuth it blows towards.
    pub towards: Number,
    /// World units a second.
    pub speed: Number,
    /// How uneven it is, 0 to 1.
    pub gusts: Number,
}

impl Default for Wind {
    fn default() -> Wind {
        Wind { towards: 0.0.into(), speed: 1.0.into(), gusts: 0.3.into() }
    }
}

impl Shape {
    fn outline(&self) -> Outline {
        Outline(match self {
            Shape::Outline { points } => points.iter().map(|p| p.map(f64::from)).collect(),
            Shape::Rectangle { at, size, turn } => {
                let (c, s) = turned(f64::from(*turn));
                let half = size.map(|v| f64::from(v) / 2.0);
                [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
                    .map(|[x, y]: [f64; 2]| {
                        let (x, y) = (x * half[0], y * half[1]);
                        [f64::from(at[0]) + x * c - y * s, f64::from(at[1]) + x * s + y * c]
                    })
                    .to_vec()
            }
        })
    }
}

impl Volume {
    /// How far inside it a place is, in world units; below 0 outside.
    pub fn depth(&self, at: Vec3) -> f32 {
        let across = self.shape.outline().depth([at[0], at[1]].map(f64::from)) as f32;
        across.min(at[2] - self.floor).min(self.ceiling - at[2])
    }

    fn check(&self, of: &str) -> Result<()> {
        if let Shape::Rectangle { at, size, turn } = &self.shape {
            at.iter().try_for_each(|&v| within(&format!("{of}'s place"), v, -1e5, 1e5))?;
            size.iter().try_for_each(|&v| within(&format!("{of}'s size"), v, 0.1, 1e5))?;
            within(&format!("{of}'s turn"), *turn, -360.0, 360.0)?;
        }
        within(&format!("{of}'s floor"), self.floor, -1e5, 1e5)?;
        within(&format!("{of}'s ceiling"), self.ceiling, -1e5, 1e5)?;
        if self.ceiling <= self.floor {
            return Err(bad(of, "its ceiling is not over its floor"));
        }
        Outline::new("area", self.shape.outline().0).map(|_| ()).map_err(|e| bad(of, e.to_string()))
    }
}

impl Fall {
    fn check(&self, of: &str) -> Result<()> {
        within(&format!("{of}'s size"), self.size, 1e-4, 10.0)?;
        within(&format!("{of}'s share of the wind"), self.taken, 0.0, 1.0)
    }
}

impl Weather {
    pub(crate) fn check(&self) -> Result<()> {
        self.rain.check("rain")?;
        self.snow.check("snow")?;
        if self.dry.len() > MAX_DRY {
            return Err(bad("weather", format!("{} dry places; a map holds {MAX_DRY}", self.dry.len())));
        }
        self.dry.iter().try_for_each(|v| v.check("dry place"))?;
        within("lightning's nearest", self.lightning.near, 0.0, 1e5)?;
        within("lightning's furthest", self.lightning.far, self.lightning.near, 1e5)
    }

    /// Whether rain and snow reach a place.
    pub fn falls_at(&self, at: Vec3) -> bool {
        !self.dry.iter().any(|v| v.depth(at) > 0.0)
    }
}

impl Wind {
    /// The wind at a moment, in world units a second north and west.
    pub fn at(&self, hour: f32, seconds: f64) -> [f32; 2] {
        let gusts = day::at(&self.gusts, hour);
        // Noise repeats nothing over an hour of play, and f32 still tells
        // moments apart there.
        let t = seconds.rem_euclid(65_536.0) as f32;
        let speed = 1.0 + gusts * (0.7 * value(11, [t / 4.0, 0.5, 0.5]) + 0.3 * value(12, [t, 0.5, 0.5]));
        let turn = gusts * 25.0 * value(13, [t / 7.0, 0.5, 0.5]);
        let [x, y, _] = way(day::at(&self.towards, hour) + turn, 0.0);
        [x, y].map(|v| v * speed * day::at(&self.speed, hour))
    }
}

/// The fog an eye is in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Air {
    parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq)]
struct Part {
    /// How much of what one sees is this fog's to hide.
    share: f32,
    /// None: the sky's.
    colour: Option<Vec3>,
    starts: f32,
    full: f32,
    thickest: f32,
    low: Option<Low>,
}

/// Fog as one ramp over distance, which is what a game's view has.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Ramp {
    pub colour: Vec3,
    pub starts: f32,
    pub full: f32,
    pub thickest: f32,
}

impl Sky {
    /// The fog at a place, which is what an eye there sees through.
    pub fn air(&self, hour: f32, eye: Vec3) -> Air {
        let mut left = 1.0;
        let mut parts = Vec::new();
        for fog in self.fog.iter().filter(|f| !f.hidden) {
            let inside = match &fog.area {
                Area::Everywhere => 1.0,
                Area::Inside(volume) => {
                    let depth = volume.depth(eye);
                    if fog.soft > 0.0 { smooth(depth / fog.soft + 0.5) } else { f32::from(u8::from(depth >= 0.0)) }
                }
            };
            let share = left * inside;
            if share <= 0.0 {
                continue;
            }
            left -= share;
            let starts = day::at(&fog.starts, hour);
            parts.push(Part {
                share,
                colour: match &fog.colour {
                    Tint::Sky => None,
                    Tint::Own(c) => Some(day::at(c, hour)),
                },
                starts,
                full: day::at(&fog.full, hour).max(starts + 0.01),
                thickest: day::at(&fog.thickest, hour),
                low: fog.low,
            });
        }
        Air { parts }
    }
}

impl Low {
    /// How thick it is at a height, 0 to 1.
    fn at(self, z: f32) -> f32 {
        (-(z - self.base).max(0.0) / self.fall).exp()
    }

    /// The mean of that from one height to another.
    fn between(self, a: f32, b: f32) -> f32 {
        if (a - b).abs() < self.fall * 1e-2 {
            return self.at((a + b) / 2.0);
        }
        let under = |z: f32| if z <= self.base { z - self.base } else { self.fall * (1.0 - self.at(z)) };
        ((under(a) - under(b)) / (a - b)).clamp(0.0, 1.0)
    }
}

impl Air {
    pub fn is_clear(&self) -> bool {
        self.parts.is_empty()
    }

    /// What fog there is between an eye and a place: its colour, and how
    /// much of the place it hides, 0 to 1.
    pub fn between(&self, eye: Vec3, place: Vec3, now: &Now<'_>) -> (Vec3, f32) {
        let to = [0, 1, 2].map(|a| place[a] - eye[a]);
        let far = crate::dot(to, to).sqrt();
        let (mut colour, mut hides) = ([0.0; 3], 0.0);
        for part in &self.parts {
            let ramp = ((far - part.starts) / (part.full - part.starts)).clamp(0.0, 1.0);
            let low = part.low.map_or(1.0, |low| low.between(eye[2], place[2]));
            let on = part.share * part.thickest * ramp * low;
            colour = plus(colour, scaled(part.colour.unwrap_or_else(|| now.haze(to)), on));
            hides += on;
        }
        if hides > 0.0 { (scaled(colour, 1.0 / hides), hides) } else { ([0.0; 3], 0.0) }
    }

    /// All of it as one ramp, for a view with one fog. What lies low counts
    /// for how thick it is at the eye.
    pub fn ramp(&self, eye: Vec3, now: &Now<'_>) -> Option<Ramp> {
        let thick = |p: &Part| p.share * p.thickest * p.low.map_or(1.0, |l| l.at(eye[2]));
        let thickest: f32 = self.parts.iter().map(thick).sum();
        if thickest <= 0.0 {
            return None;
        }
        let sky = if self.parts.iter().any(|p| p.colour.is_none()) { now.light().horizon } else { [0.0; 3] };
        let mut out = Ramp { colour: [0.0; 3], starts: 0.0, full: 0.0, thickest };
        for p in &self.parts {
            let by = thick(p) / thickest;
            out.colour = plus(out.colour, scaled(p.colour.unwrap_or(sky), by));
            out.starts += p.starts * by;
            out.full += p.full * by;
        }
        Some(out)
    }
}

/// Rain and snow at a moment.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Falls {
    /// How much, 0 to 1.
    pub rain: f32,
    pub snow: f32,
    /// Where a drop and a flake go, in world units a second.
    pub drop: Vec3,
    pub flake: Vec3,
}

/// One strike of lightning.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Strike {
    /// Seconds into play.
    pub at: f64,
    /// Its azimuth, seen from anywhere on the map.
    pub azimuth: f32,
    /// How far off it is, in world units.
    pub far: f32,
    /// When it is heard; none when it is silent.
    pub heard: Option<f64>,
    /// How bright it is, of full daylight.
    pub strength: f32,
}

impl Sky {
    pub fn falls(&self, hour: f32, seconds: f64) -> Falls {
        let [x, y] = self.wind.at(hour, seconds);
        let of = |fall: &Fall| [x * fall.taken, y * fall.taken, -day::at(&fall.speed, hour)];
        let Weather { rain, snow, .. } = &self.weather;
        Falls { rain: day::at(&rain.amount, hour), snow: day::at(&snow.amount, hour), drop: of(rain), flake: of(snow) }
    }

    /// The strikes from one moment of play up to another. The same moments
    /// always give the same.
    pub fn strikes(&self, from: f64, to: f64) -> Vec<Strike> {
        let lightning = &self.weather.lightning;
        // At most one a second. No more than an hour is asked for at once.
        let first = from.max(0.0).floor() as i64;
        let last = (to.ceil() as i64).min(first + 3_600);
        (first..last)
            .filter_map(|second| {
                let of = |k: i32| part(hash(lightning.seed, second as i32, k, 3));
                let at = second as f64 + f64::from(of(0));
                let hour = self.day.hour(at);
                if at < from || at >= to || of(1) >= day::at(&lightning.often, hour) / 60.0 {
                    return None;
                }
                let far = mix(lightning.near, lightning.far, of(2));
                Some(Strike {
                    at,
                    azimuth: of(3) * 360.0 - 180.0,
                    far,
                    heard: lightning.thunder.then_some(at + f64::from(far / SOUND)),
                    strength: day::at(&lightning.strength, hour) * mix(0.5, 1.0, of(4)),
                })
            })
            .collect()
    }

    /// The light strikes give at a moment, of full daylight.
    pub fn flash(&self, seconds: f64) -> f32 {
        self.strikes(seconds - 0.6, seconds + 1e-6)
            .iter()
            .map(|s| {
                let t = (seconds - s.at) as f32;
                // It flickers twice as it goes.
                s.strength * (-t * 9.0).exp() * (0.6 + 0.4 * (t * 55.0).cos())
            })
            .sum()
    }
}

impl Now<'_> {
    /// How a place looks from an eye through the fog there, given its own
    /// colour.
    pub fn through(&self, air: &Air, eye: Vec3, place: Vec3, colour: Vec3) -> Vec3 {
        let (fog, hides) = air.between(eye, place, self);
        mix3(colour, fog, hides)
    }
}
