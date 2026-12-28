//! A mood a person kept: the look a level has, as the numbers a mood is made
//! of, so that it can be given to any level by a share and mixed like the
//! twelve.

use serde::{Deserialize, Serialize};
use sky_edit::{Backdrop, Colour, Kind as Of, Layer, Number, Place, Sky, Sun, day, way};
use water_edit::Look;

use crate::change::{lead_fog, up_at};
use crate::kinds::{self, Kind, Rgb};
use crate::{Level, Mood, USUAL, lamp};

/// A mood of a person's own. What it is made of never changes once it is kept;
/// its name does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Own {
    /// What the agent API calls it. No other one the person kept has it.
    pub key: String,
    pub name: String,
    kind: Kind,
    /// None of a level with no water of its own: it leaves water as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    water: Option<Look>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sound: Option<String>,
    /// None of a level with no lamps: it leaves lamps as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lamps: Option<Rgb>,
}

/// The mood a level is given: one of the twelve, or one a person kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Which {
    Of(Mood),
    Own(Box<Own>),
}

impl From<Mood> for Which {
    fn from(mood: Mood) -> Which {
        Which::Of(mood)
    }
}

impl From<Own> for Which {
    fn from(own: Own) -> Which {
        Which::Own(Box::new(own))
    }
}

impl Which {
    /// What the agent API and a file call it.
    pub fn key(&self) -> &str {
        match self {
            Which::Of(mood) => mood.key(),
            Which::Own(own) => &own.key,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Which::Of(mood) => mood.name(),
            Which::Own(own) => &own.name,
        }
    }

    /// How strong it is when nobody says. One that was kept is how a level
    /// looked, so it is all of it.
    pub fn usual(&self) -> f32 {
        match self {
            Which::Of(_) => USUAL,
            Which::Own(_) => 1.0,
        }
    }

    /// Whether `other` is the same one, by whatever name.
    pub fn is(&self, other: &Which) -> bool {
        match (self, other) {
            (Which::Of(a), Which::Of(b)) => a == b,
            (Which::Own(a), Which::Own(b)) => a.is(b),
            _ => false,
        }
    }

    pub(crate) fn kind(&self) -> &Kind {
        match self {
            Which::Of(mood) => kinds::kind(*mood),
            Which::Own(own) => &own.kind,
        }
    }

    /// The look its water has.
    pub(crate) fn water(&self) -> Option<Look> {
        match self {
            Which::Of(mood) => Look::preset(kinds::water(*mood)),
            Which::Own(own) => own.water.clone(),
        }
    }

    pub(crate) fn water_name(&self) -> Option<&str> {
        match self {
            Which::Of(mood) => Some(kinds::water(*mood)),
            Which::Own(own) => own.water.as_ref().map(|look| &*look.name),
        }
    }

    pub(crate) fn lamps(&self) -> Option<Rgb> {
        match self {
            Which::Of(mood) => Some(kinds::lamps(*mood)),
            Which::Own(own) => own.lamps,
        }
    }

    pub(crate) fn sound(&self) -> Option<&str> {
        match self {
            Which::Of(mood) => kinds::sound(*mood),
            Which::Own(own) => own.sound.as_deref(),
        }
    }
}

impl Own {
    /// The look `level` has, called `name`.
    pub fn of(key: String, name: String, level: &Level) -> Own {
        let kind = kind(level);
        Own { key, name, kind, water: water(level), sound: level.sky.weather.sound.clone(), lamps: lamp::hue(&level.lamps) }
    }

    /// Whether `other` is this one, by whatever name.
    pub fn is(&self, other: &Own) -> bool {
        let made = |own: &Own| (own.kind, own.lamps);
        self.key == other.key && made(self) == made(other) && self.water == other.water && self.sound == other.sound
    }
}

/// The look most of the level's own water has.
fn water(level: &Level) -> Option<Look> {
    let waters = level.water.as_ref()?;
    let of = |name: &str| waters.bodies.iter().filter(|body| body.look == name).count();
    let most = waters.bodies.iter().map(|body| &*body.look).max_by_key(|name| of(name));
    waters.look(most.unwrap_or(&waters.level.look))
}

fn most(colour: Rgb) -> f32 {
    colour.into_iter().fold(0.0, f32::max)
}

/// The look of `level` as the numbers of a mood, at the hour it has.
fn kind(level: &Level) -> Kind {
    let sky = &level.sky;
    let hour = sky.day.hour(0.0);
    let at = |n: &Number| day::at(n, hour);
    let rgb = |c: &Colour| -> Rgb { day::at(c, hour) };
    let now = sky.at(hour, 0.0, None);
    // A sky whose picture is not here has the light of a plain day.
    let much = at(&sky.light.strength);
    let lit = |own: &Option<Colour>, plain: Rgb| own.as_ref().map_or(plain, |c| rgb(c).map(|v| v * much));
    let plain = (lit(&sky.light.above, [0.3; 3]), lit(&sky.light.below, [0.12; 3]));
    let (above, below) = now.as_ref().map_or(plain, |now| {
        let light = now.light();
        (light.above, light.below)
    });
    // A mood's sun has the colour air gives it already.
    let colour = rgb(&sky.sun.colour);
    let sunlight = now.as_ref().map_or([0.0; 3], |now| now.sunlight);
    let reddened = at(&sky.sun.redden) > 0.0 && most(sunlight) > 1e-4;
    let sun_colour = if reddened { sunlight.map(|v| v / most(sunlight) * most(colour)) } else { colour };
    let [top, middle, horizon] = behind(sky, hour).unwrap_or([above; 3]);
    let moon = moon(sky);
    let clouds = sky.layers.iter().rev().filter(|layer| !layer.hidden).find_map(|layer| match &layer.kind {
        Of::Clouds(clouds) => Some(clouds),
        _ => None,
    });
    let usual = sky_edit::Clouds::default();
    let (cover, shape) = clouds.map_or((0.0, &usual), |clouds| (at(&clouds.cover), clouds));
    let fog = lead_fog(sky).and_then(|id| sky.fog.iter().find(|fog| fog.id == id));
    let fall = &sky.weather;
    Kind {
        hour,
        up: up_at(&sky.day, hour),
        evening: if hour >= 12.0 { 1.0 } else { 0.0 },
        tint: level.wash.tint,
        warmth: level.wash.warmth,
        bright: level.wash.bright,
        hazed: hazed(sky, hour),
        top,
        middle,
        horizon,
        cover,
        height: at(&shape.height),
        size: shape.size,
        ragged: shape.ragged,
        sun: at(&sky.sun.strength),
        sun_colour,
        glow: at(&sky.sun.glow),
        moon: moon.map_or(0.0, |_| at(&sky.light.moon)),
        moon_colour: sky.light.moon_colour.as_ref().map_or(kinds::NO_MOON, rgb),
        moon_up: match moon {
            Some(Place::At { up, .. }) => at(up),
            _ => 40.0,
        },
        above,
        below,
        fog: fog.map_or([45.0, 1_000.0, 0.0], |fog| [at(&fog.starts), at(&fog.full), at(&fog.thickest)]),
        wind: at(&sky.wind.speed),
        gusts: at(&sky.wind.gusts),
        rain: at(&fall.rain.amount),
        snow: at(&fall.snow.amount),
        ash: at(&fall.ash.amount),
        lightning: at(&fall.lightning.often),
        stops: level.picture.stops,
        contrast: level.picture.contrast,
        colour: level.picture.colour,
    }
}

/// Overhead, 30 degrees up and at the horizon, with nothing before it. None
/// of a sky that is a picture.
fn behind(sky: &Sky, hour: f32) -> Option<[Rgb; 3]> {
    if matches!(sky.backdrop, Backdrop::Picture(_)) {
        return None;
    }
    let bare = Sky { layers: Vec::new(), sun: Sun { glow: 0.0.into(), ..sky.sun.clone() }, ..sky.clone() };
    let now = bare.at(hour, 0.0, None).ok()?;
    Some([90.0, 30.0, 0.05].map(|up| now.colour_without_sun(way(0.0, up))))
}

/// Where the moon stands, of a sky that shows one.
fn moon(sky: &Sky) -> Option<&Place> {
    sky.layers.iter().filter(|layer| !layer.hidden).find_map(|layer| match &layer.kind {
        Of::Moon(orb) => Some(&orb.place),
        _ => None,
    })
}

/// How much of every piece of the sky is lost in the air: all over, and at its
/// foot.
fn hazed(sky: &Sky, hour: f32) -> [f32; 2] {
    let lost = |layer: &Layer| match &layer.kind {
        Of::Piece(piece) if !layer.hidden => Some([&piece.haze, &piece.foot].map(|n| day::at(n, hour))),
        _ => None,
    };
    let least = |a: [f32; 2], b: [f32; 2]| [a[0].min(b[0]), a[1].min(b[1])];
    sky.layers.iter().filter_map(lost).reduce(least).unwrap_or_default()
}
