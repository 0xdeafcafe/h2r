//! What the air holds: fog, rain, snow and wind.

use forge_shapes::noise::{hash, unit as part, value};
use ground_edit::{outline::Outline, stamp::turned};
use key_curves::{Curve, Key, Keyed};
use serde::{Deserialize, Serialize};

use crate::{Colour, Now, Number, Result, Sky, Vec3, bad, day, mix, mix3, plus, scaled, smooth, way, within};

/// The most places rain and snow are kept out of.
pub const MAX_DRY: usize = 256;
/// Sound goes so many world units a second: 343 metres.
const SOUND: f32 = 112.5;
/// The distances fog may start and be full at.
pub(crate) const STARTS: [f32; 2] = [0.0, 100_000.0];
pub(crate) const FULL: [f32; 2] = [0.01, 100_000.0];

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
    /// A round, as long and as wide as its size says.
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

/// More fog, further off, over a [`Fog`]'s first ramp.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Beyond {
    pub colour: Tint,
    pub starts: Number,
    pub full: Number,
    pub thickest: Number,
}

fn all_of_it() -> Number {
    1.0.into()
}

fn is_all_of_it(takes: &Number) -> bool {
    *takes == all_of_it()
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
    /// How much of the light that falls on it it gives back, of what its
    /// colour does: 0 to 1, over both its ramps.
    #[serde(default = "all_of_it", skip_serializing_if = "is_all_of_it")]
    pub takes: Number,
    /// More of it, further off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beyond: Option<Beyond>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low: Option<Low>,
    /// Colours by height in world units. The fourth number is how much of
    /// the fog's colour each takes over, 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heights: Option<Keyed<[f32; 4]>>,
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
            takes: all_of_it(),
            beyond: None,
            low: None,
            heights: None,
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
        for key in self.heights.iter().flat_map(stops) {
            part("height of a colour", key.0, -1e5, 1e5)?;
            key.1[..3].iter().try_for_each(|&v| part("colour by height", v, 0.0, 64.0))?;
            part("share of a colour by height", key.1[3], 0.0, 1.0)?;
        }
        Ok(())
    }
}

/// Rain, snow or ash.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fall {
    /// 0 is none and 1 as heavy as it gets.
    pub amount: Number,
    /// How fast it comes down, in world units a second.
    pub speed: Number,
    /// How long a drop is drawn, or how wide a flake of snow or ash, in
    /// world units.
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
    /// Flakes of ash: slower than snow, and the wind has nearly all of them.
    pub ash: Fall,
    /// None of them falls here: under a roof, in a cave.
    pub dry: Vec<Volume>,
    /// The colour drops and flakes are lit; none is the sky's own light.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tint: Option<Colour>,
    pub lightning: Lightning,
    /// A looping sound that is heard everywhere with it, by the name of its
    /// tag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
}

impl Default for Weather {
    fn default() -> Weather {
        Weather {
            rain: Fall { amount: 0.0.into(), speed: 3.0.into(), size: 0.12, taken: 0.35 },
            snow: Fall { amount: 0.0.into(), speed: 0.45.into(), size: 0.012, taken: 0.9 },
            ash: Fall { amount: 0.0.into(), speed: 0.25.into(), size: 0.01, taken: 0.95 },
            dry: Vec::new(),
            tint: None,
            lightning: Lightning::default(),
            sound: None,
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

/// A box seen from above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// Its middle.
    pub at: [f32; 2],
    pub size: [f32; 2],
    /// Degrees counter-clockwise.
    pub turn: f32,
}

impl Frame {
    /// Where a place of the map is in it: 0 to 1 along and across, inside.
    pub fn share(&self, at: [f32; 2]) -> [f32; 2] {
        let (c, s) = turned(f64::from(self.turn));
        let (x, y) = (f64::from(at[0] - self.at[0]), f64::from(at[1] - self.at[1]));
        [(x * c + y * s) as f32 / self.size[0] + 0.5, (y * c - x * s) as f32 / self.size[1] + 0.5]
    }

    /// The place on the map of one in it: [`Frame::share`] the other way.
    pub fn place(&self, share: [f32; 2]) -> [f32; 2] {
        let (c, s) = turned(f64::from(self.turn));
        let (x, y) = (f64::from((share[0] - 0.5) * self.size[0]), f64::from((share[1] - 0.5) * self.size[1]));
        [self.at[0] + (x * c - y * s) as f32, self.at[1] + (x * s + y * c) as f32]
    }
}

/// The corners a round is taken as.
const ROUND: usize = 48;

/// Where a gradient has its stops, and what they are; one with none is the
/// same all along.
fn stops(gradient: &Keyed<[f32; 4]>) -> Vec<(f32, [f32; 4])> {
    match gradient {
        Keyed::Fixed(v) => vec![(0.0, *v)],
        Keyed::Curve(c) => c.keys().iter().map(|k| (k.at as f32, k.value)).collect(),
    }
}

impl Shape {
    /// How far inside it a place is, in world units; below 0 outside.
    pub fn depth(&self, at: [f32; 2]) -> f32 {
        self.outline().depth(at.map(f64::from)) as f32
    }

    /// Its corners; those of a round are many.
    pub fn corners(&self) -> Vec<[f32; 2]> {
        self.outline().0.iter().map(|p| p.map(|v| v as f32)).collect()
    }

    /// The box round it, which turns with it. An outline's does not turn.
    pub fn frame(&self) -> Frame {
        match self {
            Shape::Rectangle { at, size, turn } | Shape::Round { at, size, turn } => {
                Frame { at: *at, size: *size, turn: *turn }
            }
            Shape::Outline { .. } => {
                let (lo, hi) = self.outline().bounds();
                let of = |f: fn(f64, f64) -> f64| [0, 1].map(|a| f(lo[a], hi[a]) as f32);
                Frame { at: of(|a, b| (a + b) / 2.0), size: of(|a, b| b - a), turn: 0.0 }
            }
        }
    }

    pub(crate) fn check(&self, of: &str) -> Result<()> {
        if let Shape::Rectangle { at, size, turn } | Shape::Round { at, size, turn } = self {
            at.iter().try_for_each(|&v| within(&format!("{of}'s place"), v, -1e5, 1e5))?;
            size.iter().try_for_each(|&v| within(&format!("{of}'s size"), v, 0.1, 1e5))?;
            within(&format!("{of}'s turn"), *turn, -360.0, 360.0)?;
        }
        Outline::new("area", self.outline().0).map(|_| ()).map_err(|e| bad(of, e.to_string()))
    }

    pub(crate) fn outline(&self) -> Outline {
        Outline(match self {
            Shape::Outline { points } => points.iter().map(|p| p.map(f64::from)).collect(),
            Shape::Rectangle { at, size, turn } => {
                stood([[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].into_iter(), *at, *size, *turn)
            }
            Shape::Round { at, size, turn } => {
                let on = |k: usize| std::f64::consts::TAU * k as f64 / ROUND as f64;
                stood((0..ROUND).map(|k| [on(k).cos(), on(k).sin()]), *at, *size, *turn)
            }
        })
    }
}

/// Corners of a square 2 across, made as long and wide as `size`, turned and
/// put at a place.
fn stood(corners: impl Iterator<Item = [f64; 2]>, at: [f32; 2], size: [f32; 2], turn: f32) -> Vec<[f64; 2]> {
    let (c, s) = turned(f64::from(turn));
    let half = size.map(|v| f64::from(v) / 2.0);
    corners
        .map(|[x, y]| {
            let (x, y) = (x * half[0], y * half[1]);
            [f64::from(at[0]) + x * c - y * s, f64::from(at[1]) + x * s + y * c]
        })
        .collect()
}

impl Volume {
    /// How far inside it a place is, in world units; below 0 outside.
    pub fn depth(&self, at: Vec3) -> f32 {
        let across = self.shape.depth([at[0], at[1]]);
        across.min(at[2] - self.floor).min(self.ceiling - at[2])
    }

    fn check(&self, of: &str) -> Result<()> {
        self.shape.check(of)?;
        within(&format!("{of}'s floor"), self.floor, -1e5, 1e5)?;
        within(&format!("{of}'s ceiling"), self.ceiling, -1e5, 1e5)?;
        if self.ceiling <= self.floor {
            return Err(bad(of, "its ceiling is not over its floor"));
        }
        Ok(())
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
        self.ash.check("ash")?;
        if self.dry.len() > MAX_DRY {
            return Err(bad("weather", format!("{} dry places; a map holds {MAX_DRY}", self.dry.len())));
        }
        self.dry.iter().try_for_each(|v| v.check("dry place"))?;
        if self.sound.as_ref().is_some_and(|name| name.trim().is_empty()) {
            return Err(bad("weather", "its sound needs a name"));
        }
        within("lightning's nearest", self.lightning.near, 0.0, 1e5)?;
        within("lightning's furthest", self.lightning.far, self.lightning.near, 1e5)
    }

    /// Whether rain, snow and ash reach a place.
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
    near: Sheet,
    beyond: Option<Sheet>,
    low: Option<Low>,
    heights: Option<Keyed<[f32; 4]>>,
}

/// One ramp of a part.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sheet {
    /// None: the sky's.
    colour: Option<Vec3>,
    /// How much of that is seen, 0 to 1.
    takes: f32,
    starts: f32,
    full: f32,
    thickest: f32,
}

impl Sheet {
    fn of(colour: &Tint, takes: &Number, [starts, full, thickest]: [&Number; 3], hour: f32) -> Sheet {
        let starts = day::at(starts, hour);
        Sheet {
            colour: match colour {
                Tint::Sky => None,
                Tint::Own(c) => Some(day::at(c, hour)),
            },
            takes: day::at(takes, hour),
            starts,
            full: day::at(full, hour).max(starts + 0.01),
            thickest: day::at(thickest, hour),
        }
    }

    /// Its colour in the light there is, under a sky that is `sky`.
    fn lit(&self, sky: Vec3) -> Vec3 {
        scaled(self.colour.unwrap_or(sky), self.takes)
    }

    fn ramp(&self, sky: Vec3) -> Ramp {
        Ramp { colour: self.lit(sky), starts: self.starts, full: self.full, thickest: self.thickest }
    }

    /// How much it hides so far off.
    fn at(&self, far: f32) -> f32 {
        self.thickest * ((far - self.starts) / (self.full - self.starts)).clamp(0.0, 1.0)
    }
}

/// Two fogs, the second over the first: the colour of both, times how much
/// they hide, and that. A game puts a sky tag's two fogs together so.
fn over(a: (Vec3, f32), b: (Vec3, f32)) -> (Vec3, f32) {
    (plus(scaled(a.0, a.1 * (1.0 - b.1)), scaled(b.0, b.1)), 1.0 - (1.0 - a.1) * (1.0 - b.1))
}

/// Fog as one ramp over distance, which is one of the two a game's view has.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ramp {
    pub colour: Vec3,
    pub starts: f32,
    pub full: f32,
    pub thickest: f32,
}

/// Fog as a game's view has it: a ramp, and one further off that lies over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Ramps {
    pub near: Option<Ramp>,
    pub beyond: Option<Ramp>,
}

/// How far one sees.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Sight {
    /// World units: where [`GONE`] of a thing is hidden, or where the fog is as
    /// thick as it gets when that is less.
    pub far: f32,
    /// How much is hidden there, 0 to 1.
    pub hides: f32,
}

/// A thing that is hidden so much is as good as gone.
pub const GONE: f32 = 0.9;

/// One area of fog at one moment, its colours worked out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Standing {
    pub area: Area,
    pub soft: f32,
    pub near: Ramp,
    pub beyond: Option<Ramp>,
    pub low: Option<Low>,
    /// By height, in linear light; the fourth number is how much it takes
    /// over.
    pub heights: Option<Keyed<[f32; 4]>>,
}

impl Standing {
    /// The two fogs of a sky tag, over all of a map.
    pub fn built(ramps: Ramps) -> Option<Standing> {
        let near = ramps.near.or(ramps.beyond.map(|b| Ramp { thickest: 0.0, ..b }))?;
        Some(Standing { area: Area::Everywhere, soft: 0.0, near, beyond: ramps.beyond, low: None, heights: None })
    }

    /// Its colours by height, read at `N` heights evenly from the first of
    /// them to the last, which are what comes first.
    pub fn by_height<const N: usize>(&self) -> Option<([f32; 2], [[f32; 4]; N])> {
        let heights = self.heights.as_ref()?;
        let stops = stops(heights);
        let (lo, hi) = (stops.first()?.0, stops.last()?.0);
        let at = |i: usize| mix(lo, hi, i as f32 / (N.max(2) - 1) as f32);
        Some(([lo, hi], std::array::from_fn(|i| heights.at(f64::from(at(i))))))
    }

    pub(crate) fn is_sound(&self) -> bool {
        let ramp = |r: &Ramp| {
            r.colour.iter().chain([&r.starts, &r.thickest]).all(|v| v.is_finite())
                && r.full.is_finite()
                && r.full > r.starts
        };
        ramp(&self.near)
            && self.beyond.as_ref().is_none_or(ramp)
            && self.soft.is_finite()
            && self.low.is_none_or(|l| l.base.is_finite() && l.fall > 0.0)
            && self.heights.iter().flat_map(stops).all(|(at, v)| at.is_finite() && v.iter().all(|v| v.is_finite()))
    }
}

/// How much of what an eye sees is a fog's to hide, of what is `left`.
fn share(area: &Area, soft: f32, eye: Vec3, left: f32) -> f32 {
    left * match area {
        Area::Everywhere => 1.0,
        Area::Inside(volume) => {
            let depth = volume.depth(eye);
            if soft > 0.0 { smooth(depth / soft + 0.5) } else { f32::from(u8::from(depth >= 0.0)) }
        }
    }
}

impl Fog {
    /// It at an hour. What has the sky's colour gets `sky`.
    pub(crate) fn standing(&self, hour: f32, sky: Vec3) -> Standing {
        let ramp = |s: Sheet| s.ramp(sky);
        let (near, beyond) = self.sheets(hour);
        Standing {
            area: self.area.clone(),
            soft: self.soft,
            near: ramp(near),
            beyond: beyond.map(ramp),
            low: self.low,
            heights: self.heights.clone(),
        }
    }

    fn sheets(&self, hour: f32) -> (Sheet, Option<Sheet>) {
        (
            Sheet::of(&self.colour, &self.takes, [&self.starts, &self.full, &self.thickest], hour),
            self.beyond.as_ref().map(|b| Sheet::of(&b.colour, &self.takes, [&b.starts, &b.full, &b.thickest], hour)),
        )
    }
}

impl Fog {
    /// Its two ramps at an hour, for a panel. What has the sky's colour gets
    /// `sky`.
    pub fn ramps_at(&self, hour: f32, sky: Vec3) -> Ramps {
        let standing = self.standing(hour, sky);
        Ramps { near: Some(standing.near), beyond: standing.beyond }
    }

    /// It with other ramps at an hour. A number that is the same stays as it
    /// is; another gets a key there when it has keys, and is the new one all
    /// day when it has none.
    pub fn with_ramps(&self, hour: f32, sky: Vec3, to: &Ramps) -> Result<Fog> {
        let thin = to.beyond.map(|b| Ramp { thickest: 0.0, ..b });
        let near = to.near.or(thin).ok_or_else(|| bad(&self.id, "fog takes a ramp"))?;
        let was = self.ramps_at(hour, sky);
        let set = |number: &mut Number, was: f32, to: f32| -> Result<()> {
            if was != to {
                *number = crate::dial::turned(&self.id, number, hour, to)?;
            }
            Ok(())
        };
        // A ramp has its colour in the light it takes. With none any is black.
        let takes = day::at(&self.takes, hour);
        let unlit = |c: Vec3| if takes > 0.0 { scaled(c, 1.0 / takes) } else { c };
        let paint = |tint: &mut Tint, was: Vec3, to: Vec3| -> Result<()> {
            if was != to {
                let to = unlit(to);
                *tint = Tint::Own(match &*tint {
                    Tint::Own(colour) => crate::dial::turned(&self.id, colour, hour, to)?,
                    Tint::Sky => to.into(),
                });
            }
            Ok(())
        };
        let mut out = self.clone();
        let first = was.near.unwrap_or(near);
        set(&mut out.starts, first.starts, near.starts)?;
        set(&mut out.full, first.full, near.full)?;
        set(&mut out.thickest, first.thickest, near.thickest)?;
        paint(&mut out.colour, first.colour, near.colour)?;
        out.beyond = match (out.beyond.take(), to.beyond) {
            (_, None) => None,
            (None, Some(b)) => Some(Beyond {
                colour: Tint::Own(unlit(b.colour).into()),
                starts: b.starts.into(),
                full: b.full.into(),
                thickest: b.thickest.into(),
            }),
            (Some(mut held), Some(b)) => {
                let first = was.beyond.unwrap_or(b);
                set(&mut held.starts, first.starts, b.starts)?;
                set(&mut held.full, first.full, b.full)?;
                set(&mut held.thickest, first.thickest, b.thickest)?;
                paint(&mut held.colour, first.colour, b.colour)?;
                Some(held)
            }
        };
        Ok(out)
    }
}

impl From<Ramp> for Sheet {
    fn from(r: Ramp) -> Sheet {
        Sheet { colour: Some(r.colour), takes: 1.0, starts: r.starts, full: r.full, thickest: r.thickest }
    }
}

impl Sky {
    /// The fog at a place, which is what an eye there sees through.
    pub fn air(&self, hour: f32, eye: Vec3) -> Air {
        let mut left = 1.0;
        let mut parts = Vec::new();
        for fog in self.fog.iter().filter(|f| !f.hidden) {
            let share = share(&fog.area, fog.soft, eye, left);
            if share > 0.0 {
                left -= share;
                let (near, beyond) = fog.sheets(hour);
                parts.push(Part { share, near, beyond, low: fog.low, heights: fog.heights.clone() });
            }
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
    /// The fog at a place, of a sky at one moment.
    pub fn of(airs: &[Standing], eye: Vec3) -> Air {
        let mut left = 1.0;
        let mut parts = Vec::new();
        for one in airs {
            let share = share(&one.area, one.soft, eye, left);
            if share > 0.0 {
                left -= share;
                let (near, beyond) = (one.near.into(), one.beyond.map(Sheet::from));
                parts.push(Part { share, near, beyond, low: one.low, heights: one.heights.clone() });
            }
        }
        Air { parts }
    }

    /// The fogs an eye is in, each with the share of what it sees that is its
    /// to hide. What has the sky's colour gets `sky`.
    pub fn parts(&self, sky: Vec3) -> Vec<(f32, Standing)> {
        let ramp = |s: Sheet| s.ramp(sky);
        let one = |p: &Part| {
            let (near, beyond) = (ramp(p.near), p.beyond.map(ramp));
            let whole =
                Standing { area: Area::Everywhere, soft: 0.0, near, beyond, low: p.low, heights: p.heights.clone() };
            (p.share, whole)
        };
        self.parts.iter().map(one).collect()
    }

    pub fn is_clear(&self) -> bool {
        self.parts.is_empty()
    }

    /// How much of a place it hides from an eye, 0 to 1.
    pub fn hides(&self, eye: Vec3, place: Vec3) -> f32 {
        self.sum(eye, place, |_| [0.0; 3]).1
    }

    /// What fog there is between an eye and a place: its colour, and how
    /// much of the place it hides, 0 to 1.
    pub fn between(&self, eye: Vec3, place: Vec3, now: &Now<'_>) -> (Vec3, f32) {
        let (colour, hides) = self.sum(eye, place, |to| now.haze(to));
        if hides > 0.0 { (scaled(colour, 1.0 / hides), hides) } else { ([0.0; 3], 0.0) }
    }

    /// The colour times how much is hidden, and that. `sky` is the sky's
    /// colour that way.
    pub(crate) fn sum(&self, eye: Vec3, place: Vec3, sky: impl Fn(Vec3) -> Vec3) -> (Vec3, f32) {
        let to = [0, 1, 2].map(|a| place[a] - eye[a]);
        let far = crate::dot(to, to).sqrt();
        let (mut colour, mut hides) = ([0.0; 3], 0.0);
        for part in &self.parts {
            let low = part.low.map_or(1.0, |low| low.between(eye[2], place[2]));
            let sheet = |s: &Sheet| (scaled(s.colour.unwrap_or_else(|| sky(to)), s.takes), s.at(far) * low);
            let beyond = part.beyond.as_ref().map_or(([0.0; 3], 0.0), sheet);
            let (mut own, hid) = over(sheet(&part.near), beyond);
            if let Some(heights) = &part.heights {
                let [r, g, b, by] = heights.at(f64::from(place[2]));
                own = mix3(own, scaled([r, g, b], hid), by);
            }
            colour = plus(colour, scaled(own, part.share));
            hides += part.share * hid;
        }
        (colour, hides)
    }

    /// All of it as the two ramps a game's view has. What lies low counts for
    /// how thick it is at the eye, and colours by height are left out.
    pub fn ramps(&self, eye: Vec3, now: &Now<'_>) -> Ramps {
        let own = |p: &Part| p.near.colour.is_some() && p.beyond.is_none_or(|b| b.colour.is_some());
        let sky = if self.parts.iter().all(own) { [0.0; 3] } else { now.light().horizon };
        let one = |of: fn(&Part) -> Option<Sheet>| {
            let parts: Vec<(Sheet, f32)> = self
                .parts
                .iter()
                .filter_map(|p| of(p).map(|s| (s, p.share * s.thickest * p.low.map_or(1.0, |l| l.at(eye[2])))))
                .collect();
            let thickest: f32 = parts.iter().map(|p| p.1).sum();
            (thickest > 0.0).then(|| {
                let mut out = Ramp { colour: [0.0; 3], starts: 0.0, full: 0.0, thickest };
                for (sheet, thick) in &parts {
                    let by = thick / thickest;
                    out.colour = plus(out.colour, scaled(sheet.lit(sky), by));
                    out.starts += sheet.starts * by;
                    out.full += sheet.full * by;
                }
                out
            })
        };
        Ramps { near: one(|p| Some(p.near)), beyond: one(|p| p.beyond) }
    }

    /// How far an eye sees over level ground; `None` in clear air.
    pub fn sight(&self, eye: Vec3) -> Option<Sight> {
        let at = |far: f32| self.hides(eye, [eye[0] + far, eye[1], eye[2]]);
        let ends = self.parts.iter().flat_map(|p| [Some(p.near.full), p.beyond.map(|b| b.full)]).flatten();
        let full = ends.fold(0.0, f32::max);
        let hides = at(full);
        if hides <= 0.0 {
            return None;
        }
        if hides < GONE {
            return Some(Sight { far: full, hides });
        }
        let (mut near, mut far) = (0.0, full);
        for _ in 0..32 {
            let middle = (near + far) / 2.0;
            if at(middle) < GONE { near = middle } else { far = middle }
        }
        Some(Sight { far, hides: GONE })
    }
}

impl Ramps {
    /// How much both hide so far off, 0 to 1.
    pub fn hides(&self, far: f32) -> f32 {
        let at = |r: Option<Ramp>| {
            r.map_or(0.0, |r| r.thickest * ((far - r.starts) / (r.full - r.starts).max(0.01)).clamp(0.0, 1.0))
        };
        1.0 - (1.0 - at(self.near)) * (1.0 - at(self.beyond))
    }

    /// How far an eye sees; `None` in clear air.
    pub fn sight(&self) -> Option<Sight> {
        let standing = Standing::built(*self)?;
        Air::of(&[standing], [0.0; 3]).sight([0.0; 3])
    }

    /// The colour they hide things in so far off; `None` where they hide
    /// nothing.
    pub fn colour(&self, far: f32) -> Option<Vec3> {
        let standing = Standing::built(*self)?;
        let (colour, hides) = Air::of(&[standing], [0.0; 3]).sum([0.0; 3], [far, 0.0, 0.0], |_| [0.0; 3]);
        (hides > 0.0).then(|| scaled(colour, 1.0 / hides))
    }

    /// Both with all their distances times `by`.
    #[must_use]
    pub fn stretched(&self, by: f32) -> Ramps {
        let by = if by.is_finite() { by.clamp(1e-3, 1e3) } else { 1.0 };
        let one = |r: Ramp| {
            let starts = (r.starts * by).clamp(STARTS[0], STARTS[1]);
            Ramp { starts, full: (r.full * by).clamp(FULL[0], FULL[1]).max(starts + 0.01), ..r }
        };
        Ramps { near: self.near.map(one), beyond: self.beyond.map(one) }
    }
}

/// `value` and every key of it times `by`, held between two ends.
fn times_all(value: &Number, by: f32, [lo, hi]: [f32; 2]) -> Number {
    let one = |v: f32| (v * by).clamp(lo, hi);
    match value {
        Keyed::Fixed(v) => one(*v).into(),
        Keyed::Curve(c) => {
            let keys = c.keys().iter().map(|k| Key { value: one(k.value), ..*k }).collect();
            Curve::new(keys).map_or_else(|_| value.clone(), Number::Curve)
        }
    }
}

impl Fog {
    /// The same fog with all its distances times `by`, at every hour: what
    /// dragging how far one sees does.
    pub fn stretched(&self, by: f32) -> Fog {
        let by = if by.is_finite() { by.clamp(1e-3, 1e3) } else { 1.0 };
        let mut out = self.clone();
        let mut ends = vec![(&mut out.starts, &mut out.full)];
        ends.extend(out.beyond.as_mut().map(|b| (&mut b.starts, &mut b.full)));
        for (starts, full) in ends {
            *starts = times_all(starts, by, STARTS);
            *full = times_all(full, by, FULL);
        }
        out
    }
}

/// Rain, snow and ash at a moment.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Falls {
    /// How much, 0 to 1.
    pub rain: f32,
    pub snow: f32,
    pub ash: f32,
    /// Where a drop, a flake of snow and one of ash go, in world units a
    /// second.
    pub drop: Vec3,
    pub flake: Vec3,
    pub fleck: Vec3,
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
        let Weather { rain, snow, ash, .. } = &self.weather;
        let [rains, snows, ashes] = [rain, snow, ash].map(|fall| day::at(&fall.amount, hour));
        Falls { rain: rains, snow: snows, ash: ashes, drop: of(rain), flake: of(snow), fleck: of(ash) }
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
