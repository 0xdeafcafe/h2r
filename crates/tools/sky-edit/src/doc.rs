//! What a map's sky is: the document, and the edits that change it.

use serde::{Deserialize, Serialize};

use crate::air::{Fog, Weather, Wind};
use crate::day::Day;
use crate::dial::{self, Slot};
use crate::gradient::Gradient;
use crate::piece::{MAX_PIECES, Piece};
use crate::{Colour, Number, Result, bad, within};

/// The most layers a sky has, pieces among them.
pub const MAX_LAYERS: usize = 32 + MAX_PIECES;
/// The most fog areas a map has.
pub const MAX_FOGS: usize = 64;
/// Names the parts of a sky have, so no layer and no fog may.
pub(crate) const PARTS: [&str; 10] = ["day", "sun", "sky", "light", "rain", "snow", "ash", "lightning", "wind", "weather"];

/// A map's sky and air.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Saved")]
pub struct Sky {
    pub day: Day,
    pub sun: Sun,
    pub backdrop: Backdrop,
    /// There is ground all round: the sun, stars, bodies and clouds stop at
    /// the horizon. Off for a map in space.
    pub horizon: bool,
    /// Degrees everything but the sun is turned, counter-clockwise seen from
    /// above: the picture, stars, the ring, hills, pieces, and bodies with a
    /// place of their own. The sun and what is across from it go by the day.
    pub turn: f32,
    /// How much of the eye's own movement the sky makes with it: 1 goes with
    /// the eye, so nobody comes nearer to any of it; 0 stands on the level.
    pub follows: f32,
    /// Before the backdrop and the sun, the furthest first.
    pub layers: Vec<Layer>,
    /// Changes to the light the sky gives the map.
    pub light: Lit,
    /// Where two overlap, the first leads by its share and the others fill
    /// what is left.
    pub fog: Vec<Fog>,
    pub weather: Weather,
    pub wind: Wind,
}

/// A document as a file has it. One may have its clouds twice, painted and as
/// the text of a layer with depth (`depth`), the painted ones hidden: a sky
/// has one set, so it is read as the painted ones, shown.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Saved {
    day: Day,
    sun: Sun,
    backdrop: Backdrop,
    horizon: bool,
    turn: f32,
    follows: f32,
    layers: Vec<Layer>,
    light: Lit,
    fog: Vec<Fog>,
    weather: Weather,
    wind: Wind,
    depth: String,
}

impl Default for Saved {
    fn default() -> Saved {
        let Sky { day, sun, backdrop, horizon, turn, follows, layers, light, fog, weather, wind } = Sky::default();
        Saved { day, sun, backdrop, horizon, turn, follows, layers, light, fog, weather, wind, depth: String::new() }
    }
}

impl From<Saved> for Sky {
    fn from(saved: Saved) -> Sky {
        let Saved { day, sun, backdrop, horizon, turn, follows, layers, light, fog, weather, wind, depth } = saved;
        let mut sky = Sky { day, sun, backdrop, horizon, turn, follows, layers, light, fog, weather, wind };
        if !depth.is_empty() {
            sky.take_in(&depth);
        }
        sky.make_way("ash");
        sky
    }
}

impl Sky {
    /// Gives a layer or a fog another name when it has the one of a part: a
    /// file may be from before the part was there.
    fn make_way(&mut self, part: &str) {
        let id = self.new_id(part);
        let layer = self.layers.iter_mut().map(|l| &mut l.id).find(|id| id.as_str() == part);
        let fog = self.fog.iter_mut().map(|f| &mut f.id).find(|id| id.as_str() == part);
        if let Some(had) = layer.or(fog) {
            *had = id;
        }
    }

    /// Takes in the clouds a file has beside the painted ones.
    fn take_in(&mut self, depth: &str) {
        let hidden: Vec<bool> = self.layers.iter().filter(|l| matches!(l.kind, Kind::Clouds(_))).map(|l| l.hidden).collect();
        if hidden.is_empty() {
            let Ok((had, _)) = sky_clouds::tag::read_source(depth) else { return };
            let clouds = Clouds { cover: had.coverage.into(), height: had.altitude.max(1.0).into(), ..Clouds::default() };
            self.layers.push(Layer::new(self.new_id("clouds"), Kind::Clouds(clouds)));
        } else if hidden.iter().all(|hidden| *hidden) {
            for layer in self.layers.iter_mut().filter(|l| matches!(l.kind, Kind::Clouds(_))) {
                layer.hidden = false;
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sun {
    /// 1 is full daylight.
    pub strength: Number,
    /// Its colour overhead.
    pub colour: Colour,
    /// How far across its disc is, in degrees; 0 shows none.
    pub size: Number,
    /// How bright the sky round it is, 0 to 1.
    pub glow: Number,
    /// How much air reddens and dims it when it is low, 0 to 1.
    pub redden: Number,
}

impl Default for Sun {
    fn default() -> Sun {
        Sun {
            strength: 1.0.into(),
            colour: [1.0, 0.94, 0.84].into(),
            size: 1.2.into(),
            glow: 0.35.into(),
            redden: 1.0.into(),
        }
    }
}

/// What is behind everything.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    Gradient(Gradient),
    /// One picture all round.
    Picture(Picture),
    /// One colour, for a sky whose dome is a piece of it, or a map in space.
    Plain(Colour),
}

/// A panorama, twice as wide as high ([`crate::Panorama`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    /// The map's own name for it.
    pub name: String,
    /// Degrees it is turned, counter-clockwise seen from above.
    #[serde(default)]
    pub turn: Number,
    #[serde(default = "one")]
    pub strength: Number,
    #[serde(default = "white")]
    pub tint: Colour,
    /// The sun is painted on it, so none is drawn over it.
    #[serde(default)]
    pub has_sun: bool,
}

impl Picture {
    pub fn new(name: impl Into<String>) -> Picture {
        Picture { name: name.into(), turn: 0.0.into(), strength: one(), tint: white(), has_sun: false }
    }
}

pub(crate) fn one() -> Number {
    1.0.into()
}

pub(crate) fn none() -> Number {
    0.0.into()
}

pub(crate) fn white() -> Colour {
    [1.0; 3].into()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    /// Names it: letters, digits, `-` and `_`.
    pub id: String,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default = "one")]
    pub strength: Number,
    #[serde(default = "white")]
    pub tint: Colour,
    pub kind: Kind,
}

impl Layer {
    pub fn new(id: impl Into<String>, kind: Kind) -> Layer {
        Layer { id: id.into(), hidden: false, strength: one(), tint: white(), kind }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Stars(Stars),
    /// Lights the night when it is up.
    Moon(Orb),
    Planet(Orb),
    Ring(Ring),
    Clouds(Clouds),
    /// Hills or a skyline far off.
    Far(Far),
    /// Scenery that is a shape, as a sky of the game's is made of.
    Piece(Piece),
}

/// Stars come out as the sun goes down.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Stars {
    /// How many there are all round.
    pub count: u32,
    pub seed: u32,
    /// How far across the largest is, in degrees.
    pub size: Number,
}

impl Default for Stars {
    fn default() -> Stars {
        Stars { count: 3_000, seed: 0, size: 0.18.into() }
    }
}

/// Where a moon or a planet stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    At {
        azimuth: Number,
        up: Number,
    },
    /// Across the sky from the sun, and so many degrees on from there along
    /// its path: 0 is a full moon.
    AcrossSun {
        #[serde(default)]
        on: f32,
    },
}

/// A round body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Orb {
    pub place: Place,
    /// Degrees across.
    pub size: Number,
    /// Degrees it is rolled over, clockwise as seen.
    #[serde(default)]
    pub roll: Number,
    /// Only the side to the light is bright.
    #[serde(default = "yes")]
    pub lit: bool,
    /// How much of the side one sees is lit, 0 new to 1 full, from the side
    /// the sun is on. By where the sun is when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<Number>,
    /// Degrees over which its edge goes from all there to not there; it is
    /// never harder than a drawn one is.
    #[serde(default = "none")]
    pub edge: Number,
    /// A picture of the game's or the map's own; plain when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<String>,
    /// The colour of its picture's dark places, whose light ones have the
    /// layer's tint. The picture's own colours when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<Colour>,
    /// The light round it.
    #[serde(default)]
    pub halo: Halo,
    /// What a moon lights; a planet lights nothing.
    #[serde(default, skip_serializing_if = "Lights::is_usual")]
    pub lights: Lights,
}

/// What a moon's light falls on, each of what it would be alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Lights {
    /// The map, over [`Lit::moon`], which is for all moons.
    pub ground: Number,
    /// Clouds, over [`Clouds::moonlit`], which is a sheet's own.
    pub clouds: Number,
    /// The low air near it takes its colour, and so do fog and hills far off,
    /// which have the horizon's.
    pub haze: bool,
}

impl Default for Lights {
    fn default() -> Lights {
        Lights { ground: one(), clouds: one(), haze: false }
    }
}

impl Lights {
    fn is_usual(&self) -> bool {
        *self == Lights::default()
    }
}

impl Orb {
    /// A plain body with the sun's light on it and none round it.
    pub fn new(place: Place, size: f32) -> Orb {
        Orb {
            place,
            size: size.into(),
            roll: none(),
            lit: true,
            phase: None,
            edge: none(),
            art: None,
            dark: None,
            halo: Halo::default(),
            lights: Lights::default(),
        }
    }
}

/// Light in the air round a moon or a planet. It goes over the horizon and
/// what is hazed into it, and shows as much as the body is lit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Halo {
    /// How bright it is at the edge of the body, of the body itself.
    pub strength: Number,
    /// Degrees out from the edge at which it is all but gone.
    pub reach: Number,
    /// The body's own colour when it has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colour: Option<Colour>,
}

impl Default for Halo {
    fn default() -> Halo {
        Halo { strength: 0.0.into(), reach: 24.0.into(), colour: None }
    }
}

pub(crate) fn yes() -> bool {
    true
}

/// A Halo one stands on: a band that rises from the horizon, narrows as it
/// climbs away, and comes down on the other side.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ring {
    /// The azimuth its near end rises from.
    pub azimuth: f32,
    /// How far it leans from straight overhead, to the left as one faces its
    /// near end.
    pub tilt: f32,
    /// How wide it is at its highest, in degrees.
    pub width: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<String>,
}

impl Default for Ring {
    fn default() -> Ring {
        Ring { azimuth: 0.0, tilt: 0.0, width: 2.0, art: None }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Clouds {
    /// The share of the sky they cover, 0 to 1.
    pub cover: Number,
    /// How high their base is over the map's origin, in world units.
    pub height: Number,
    /// How fast they go, in world units a second. The wind's way.
    pub drift: Number,
    /// How far across a large one is, in world units.
    pub size: f32,
    /// How ragged they are, 0 to 1.
    pub ragged: f32,
    /// How many times longer than wide they are drawn out: 1 is heaps, 6
    /// long streaks.
    pub stretch: f32,
    /// The azimuth streaks lie along. It is no matter which way the wind is.
    pub along: f32,
    /// How torn and curled, 0 to 1.
    pub wisps: f32,
    /// How much of a moon's light they take on the side to it, of what the
    /// moon itself has.
    pub moonlit: Number,
    pub seed: u32,
}

impl Default for Clouds {
    fn default() -> Clouds {
        Clouds {
            cover: 0.35.into(),
            height: 240.0.into(),
            drift: 1.2.into(),
            size: 260.0,
            ragged: 0.6,
            stretch: 1.0,
            along: 0.0,
            wisps: 0.0,
            moonlit: 0.2.into(),
            seed: 0,
        }
    }
}

/// A skyline of hills all round, coloured into the horizon.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Far {
    /// How high the highest stands over the horizon, in degrees.
    pub high: Number,
    /// How far across a hill is, in degrees.
    pub wide: f32,
    /// How much the air takes of it, 0 to 1: more is further off.
    pub haze: Number,
    pub seed: u32,
}

impl Default for Far {
    fn default() -> Far {
        Far { high: 7.0.into(), wide: 34.0, haze: 0.6.into(), seed: 0 }
    }
}

/// What the author changes in the light the sky gives ([`crate::light`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Lit {
    /// How much light the sky gives beside the sun, over its own.
    pub strength: Number,
    /// The light from above and from below, in place of the sky's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub above: Option<Colour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub below: Option<Colour>,
    /// How strong moonlight is, of full daylight, with a full moon.
    pub moon: Number,
    /// The colour of moonlight, in place of the moon's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moon_colour: Option<Colour>,
    /// A level of the disc keeps the light it was made with under this sky,
    /// and does not take this one's.
    pub keeps_level: bool,
}

impl Default for Lit {
    fn default() -> Lit {
        Lit { strength: one(), above: None, below: None, moon: 0.04.into(), moon_colour: None, keeps_level: false }
    }
}

impl Default for Backdrop {
    fn default() -> Backdrop {
        Backdrop::Gradient(Gradient::default())
    }
}

impl Default for Sky {
    /// A clear day with some cloud.
    fn default() -> Sky {
        Sky {
            day: Day::default(),
            sun: Sun::default(),
            backdrop: Backdrop::default(),
            horizon: true,
            turn: 0.0,
            follows: 1.0,
            layers: vec![
                Layer::new("stars", Kind::Stars(Stars::default())),
                Layer::new("clouds", Kind::Clouds(Clouds::default())),
            ],
            light: Lit::default(),
            fog: Vec::new(),
            weather: Weather::default(),
            wind: Wind::default(),
        }
    }
}

/// Everything that changes a sky.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    Day {
        day: Day,
    },
    Sun {
        sun: Sun,
    },
    Backdrop {
        backdrop: Backdrop,
    },
    Horizon {
        on: bool,
    },
    Turn {
        degrees: f32,
    },
    Follows {
        by: f32,
    },
    Light {
        light: Lit,
    },
    Weather {
        weather: Weather,
    },
    Wind {
        wind: Wind,
    },
    /// Adds a layer, or puts it in the place of the one with its id.
    PutLayer {
        layer: Layer,
        /// Where a new one goes; before all others when not given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<usize>,
    },
    PutFog {
        fog: Fog,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<usize>,
    },
    /// Takes a layer or a fog away.
    Remove {
        id: String,
    },
    /// Moves a layer or a fog to a place in its list.
    Order {
        id: String,
        to: usize,
    },
    /// One number by its name ([`Sky::dials`]).
    Number {
        name: String,
        value: Number,
    },
    /// One colour by its name.
    Colour {
        name: String,
        value: Colour,
    },
}

fn put<T>(all: &mut Vec<T>, new: T, at: Option<usize>, same: impl Fn(&T) -> bool) -> (usize, Option<T>) {
    match all.iter().position(same) {
        Some(i) => (i, Some(std::mem::replace(&mut all[i], new))),
        None => {
            let i = at.unwrap_or(all.len()).min(all.len());
            all.insert(i, new);
            (i, None)
        }
    }
}

fn order<T>(all: &mut Vec<T>, from: usize, to: usize) {
    let one = all.remove(from);
    all.insert(to.min(all.len()), one);
}

/// `like` with nothing in it a layer may not be called by, and short enough to
/// have a number after it.
pub(crate) fn plain(like: &str) -> String {
    let plain = |c: char| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' };
    like.trim().chars().map(plain).take(56).collect()
}

/// Which list an id is in, and where.
enum Found {
    Layer(usize),
    Fog(usize),
}

impl Sky {
    pub fn layer(&self, id: &str) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == id)
    }

    /// `kind-1`, `kind-2` and so on: the first that nothing has.
    pub fn new_id(&self, kind: &str) -> String {
        (1..).map(|k| format!("{kind}-{k}")).find(|id| self.find(id).is_err()).unwrap_or_default()
    }

    /// `like` as a layer may be called: itself when it is free, and with a
    /// number after it when not.
    pub fn free_id(&self, like: &str) -> String {
        let mut name = plain(like);
        if name.is_empty() {
            name = "piece".into();
        }
        if PARTS.contains(&&*name) || self.find(&name).is_ok() { self.new_id(&name) } else { name }
    }

    fn find(&self, id: &str) -> Result<Found> {
        let layer = self.layers.iter().position(|l| l.id == id).map(Found::Layer);
        let fog = || self.fog.iter().position(|f| f.id == id).map(Found::Fog);
        layer.or_else(fog).ok_or_else(|| bad("sky", format!("it has no layer or fog called {id:?}")))
    }

    /// Does `op` and gives the op that undoes it.
    pub fn apply(&mut self, op: &Op) -> Result<Op> {
        use std::mem::replace;
        let mut next = self.clone();
        let undo = match op.clone() {
            Op::Day { day } => Op::Day { day: replace(&mut next.day, day) },
            Op::Sun { sun } => Op::Sun { sun: replace(&mut next.sun, sun) },
            Op::Backdrop { backdrop } => Op::Backdrop { backdrop: replace(&mut next.backdrop, backdrop) },
            Op::Horizon { on } => Op::Horizon { on: replace(&mut next.horizon, on) },
            Op::Turn { degrees } => Op::Turn { degrees: replace(&mut next.turn, degrees) },
            Op::Follows { by } => Op::Follows { by: replace(&mut next.follows, by) },
            Op::Light { light } => Op::Light { light: replace(&mut next.light, light) },
            Op::Weather { weather } => Op::Weather { weather: replace(&mut next.weather, weather) },
            Op::Wind { wind } => Op::Wind { wind: replace(&mut next.wind, wind) },
            Op::PutLayer { layer, at } => {
                let id = layer.id.clone();
                match put(&mut next.layers, layer, at, |l| l.id == id) {
                    (i, Some(was)) => Op::PutLayer { layer: was, at: Some(i) },
                    (_, None) => Op::Remove { id },
                }
            }
            Op::PutFog { fog, at } => {
                let id = fog.id.clone();
                match put(&mut next.fog, fog, at, |f| f.id == id) {
                    (i, Some(was)) => Op::PutFog { fog: was, at: Some(i) },
                    (_, None) => Op::Remove { id },
                }
            }
            Op::Remove { id } => match next.find(&id)? {
                Found::Layer(i) => Op::PutLayer { layer: next.layers.remove(i), at: Some(i) },
                Found::Fog(i) => Op::PutFog { fog: next.fog.remove(i), at: Some(i) },
            },
            Op::Order { id, to } => {
                let from = match next.find(&id)? {
                    Found::Layer(i) => {
                        order(&mut next.layers, i, to);
                        i
                    }
                    Found::Fog(i) => {
                        order(&mut next.fog, i, to);
                        i
                    }
                };
                Op::Order { id, to: from }
            }
            Op::Number { name, value } => match dial::find(&mut next, &name)? {
                Slot::Number { value: slot, .. } => Op::Number { value: replace(slot, value), name },
                Slot::Colour(_) => return Err(bad(name, "it is a colour")),
            },
            Op::Colour { name, value } => match dial::find(&mut next, &name)? {
                Slot::Colour(slot) => Op::Colour { value: replace(slot, value), name },
                Slot::Number { .. } => return Err(bad(name, "it is a number")),
            },
        };
        next.check()?;
        *self = next;
        Ok(undo)
    }

    /// Refuses a document no op could have made: for one read from a file.
    pub fn check(&self) -> Result<()> {
        if self.layers.len() > MAX_LAYERS {
            return Err(bad("sky", format!("{} layers; it holds {MAX_LAYERS}", self.layers.len())));
        }
        let pieces = self.layers.iter().filter(|l| matches!(l.kind, Kind::Piece(_))).count();
        if pieces > MAX_PIECES {
            return Err(bad("sky", format!("{pieces} pieces; it holds {MAX_PIECES}")));
        }
        if self.fog.len() > MAX_FOGS {
            return Err(bad("fog", format!("{} areas; a map holds {MAX_FOGS}", self.fog.len())));
        }
        let layers = self.layers.iter().map(|l| &*l.id);
        let airs = self.fog.iter().map(|f| &*f.id);
        let ids: Vec<&str> = layers.chain(airs).collect();
        for (i, id) in ids.iter().enumerate() {
            let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
            if id.is_empty() || id.len() > 64 || !id.chars().all(plain) || PARTS.contains(id) {
                return Err(bad(
                    "sky",
                    format!(
                        "{id:?} cannot name a layer or a fog: 1 to 64 letters, digits, '-' and '_', and none of the sky's own parts"
                    ),
                ));
            }
            if ids[..i].contains(id) {
                return Err(bad("sky", format!("two are called {id:?}")));
            }
        }
        self.day.check()?;
        within("sky's turn", self.turn, -360.0, 360.0)?;
        within("how much the sky goes with the eye", self.follows, -1.0, 1.0)?;
        dial::check(self)?;
        match &self.backdrop {
            Backdrop::Picture(picture) => named("sky's picture", &picture.name)?,
            Backdrop::Gradient(gradient) => gradient.check()?,
            Backdrop::Plain(_) => {}
        }
        for layer in &self.layers {
            layer.check()?;
        }
        self.fog.iter().try_for_each(Fog::check)?;
        self.weather.check()
    }
}

fn named(what: &str, name: &str) -> Result<()> {
    if name.trim().is_empty() { Err(bad(what, "it needs a name")) } else { Ok(()) }
}

impl Layer {
    fn check(&self) -> Result<()> {
        let part = |what: &str, v: f32, lo: f32, hi: f32| within(&format!("{}'s {what}", self.id), v, lo, hi);
        let art = |art: &Option<String>| art.as_ref().map_or(Ok(()), |a| named(&format!("{}'s picture", self.id), a));
        match &self.kind {
            Kind::Stars(stars) => part("count", stars.count as f32, 0.0, 20_000.0),
            Kind::Moon(orb) | Kind::Planet(orb) => {
                if let Place::AcrossSun { on } = orb.place {
                    part("way from the sun", on, -360.0, 360.0)?;
                }
                art(&orb.art)
            }
            Kind::Ring(ring) => {
                part("azimuth", ring.azimuth, -360.0, 360.0)?;
                part("tilt", ring.tilt, -80.0, 80.0)?;
                part("width", ring.width, 0.05, 60.0)?;
                art(&ring.art)
            }
            Kind::Clouds(clouds) => {
                part("size", clouds.size, 1.0, 100_000.0)?;
                part("raggedness", clouds.ragged, 0.0, 1.0)?;
                part("stretch", clouds.stretch, 1.0, 20.0)?;
                part("streaks' way", clouds.along, -360.0, 360.0)?;
                part("wisps", clouds.wisps, 0.0, 1.0)
            }
            Kind::Far(far) => part("width", far.wide, 1.0, 180.0),
            Kind::Piece(piece) => piece.check(&self.id),
        }
    }
}
