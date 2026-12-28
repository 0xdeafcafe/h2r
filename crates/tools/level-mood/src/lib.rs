//! Moods (docs/apps/studio/level-mood.md): one pick for the whole look of a
//! level. A [`Mood`] is light, sky, fog, weather, wind, water and how the
//! picture is drawn. [`change`] gives a [`Level`] so much of one, from how the
//! level was before any; what was locked stays. [`changed`] names what was
//! changed by hand since, and [`read`] takes plain words. A look a level has
//! can be kept as a mood of a person's own ([`Own`]).
//!
//! The level's own sky is kept: its pieces are tinted and lost in the haze a
//! little, and none is taken away.
//!
//! The crate opens no file and knows no window.

mod change;
mod kinds;
pub mod lamp;
mod own;
mod picture;
mod tide;
mod words;

pub use change::{Change, change, changed, left};
pub use lamp::Lamp;
pub use own::{Own, Which};
pub use picture::{card, graded};
pub use tide::watered;
pub use words::{Said, read};

use serde::{Deserialize, Serialize};
use sky_edit::{Sky, Wash};
use water_edit::Waters;

#[cfg(test)]
mod tests;

/// The moods there are, in the order their cards stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mood {
    BrightDay,
    GoldenHour,
    ColdMorning,
    Moody,
    MoonlitNight,
    BigStorm,
    DeepFog,
    Dust,
    AshFall,
    Winter,
    Tropical,
    AfterTheRain,
}

/// How strong a mood is when nobody says.
pub const USUAL: f32 = 0.85;
/// The share of a second mood when nobody says.
pub const USUAL_SHARE: f32 = 0.3;

impl Mood {
    pub const ALL: [Mood; 12] = [
        Mood::BrightDay,
        Mood::GoldenHour,
        Mood::ColdMorning,
        Mood::Moody,
        Mood::MoonlitNight,
        Mood::BigStorm,
        Mood::DeepFog,
        Mood::Dust,
        Mood::AshFall,
        Mood::Winter,
        Mood::Tropical,
        Mood::AfterTheRain,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Mood::BrightDay => "Bright day",
            Mood::GoldenHour => "Golden hour",
            Mood::ColdMorning => "Cold morning",
            Mood::Moody => "Moody",
            Mood::MoonlitNight => "Moonlit night",
            Mood::BigStorm => "Big storm",
            Mood::DeepFog => "Deep fog",
            Mood::Dust => "Dust",
            Mood::AshFall => "Ash fall",
            Mood::Winter => "Winter",
            Mood::Tropical => "Tropical",
            Mood::AfterTheRain => "After the rain",
        }
    }

    /// What the agent API and a file call it.
    pub fn key(self) -> &'static str {
        match self {
            Mood::BrightDay => "bright-day",
            Mood::GoldenHour => "golden-hour",
            Mood::ColdMorning => "cold-morning",
            Mood::Moody => "moody",
            Mood::MoonlitNight => "moonlit-night",
            Mood::BigStorm => "big-storm",
            Mood::DeepFog => "deep-fog",
            Mood::Dust => "dust",
            Mood::AshFall => "ash-fall",
            Mood::Winter => "winter",
            Mood::Tropical => "tropical",
            Mood::AfterTheRain => "after-the-rain",
        }
    }

    /// What it looks like, in a line.
    pub fn about(self) -> &'static str {
        match self {
            Mood::BrightDay => "A high white sun, a blue sky and short shadows",
            Mood::GoldenHour => "A low amber sun on what faces it, blue shade on what does not",
            Mood::ColdMorning => "A weak sun just up, blue shade and mist on the ground",
            Mood::Moody => "Heavy cloud with a break at the horizon, and quiet colours",
            Mood::MoonlitNight => "A full moon and stars, bright enough to play by",
            Mood::BigStorm => "Black cloud, heavy rain, lightning and a gale",
            Mood::DeepFog => "Thick pale fog that hides all but what is near",
            Mood::Dust => "Tan haze under a pale sky, and a veiled sun",
            Mood::AshFall => "Slow ash out of a brown sky, and a dim light",
            Mood::Winter => "White cloud, falling snow and a soft cold light. The ground stays as it is",
            Mood::Tropical => "A sun nearly overhead, a deep blue sky and clear shallow water",
            Mood::AfterTheRain => "Sun under breaking cloud, long shadows and clean air",
        }
    }

    /// The mood `name` names, by its name or its key, in any case.
    pub fn named(name: &str) -> Option<Mood> {
        let name = name.trim();
        Mood::ALL.into_iter().find(|m| m.name().eq_ignore_ascii_case(name) || m.key().eq_ignore_ascii_case(name))
    }
}

/// What a mood sets, each of which can be locked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Row {
    Hour,
    Tint,
    Temperature,
    Brightness,
    Clouds,
    Sun,
    Light,
    Fog,
    Falls,
    Wind,
    Water,
    Lamps,
    Sound,
    Picture,
    Contrast,
    Colour,
}

impl Row {
    pub const ALL: [Row; 16] = [
        Row::Hour,
        Row::Tint,
        Row::Temperature,
        Row::Brightness,
        Row::Clouds,
        Row::Sun,
        Row::Light,
        Row::Fog,
        Row::Falls,
        Row::Wind,
        Row::Water,
        Row::Lamps,
        Row::Sound,
        Row::Picture,
        Row::Contrast,
        Row::Colour,
    ];

    /// What a pane calls it.
    pub fn label(self) -> &'static str {
        match self {
            Row::Hour => "Hour",
            Row::Tint => "Sky tint",
            Row::Temperature => "Temperature",
            Row::Brightness => "Sky brightness",
            Row::Clouds => "Clouds",
            Row::Sun => "Sun",
            Row::Light => "Light of the sky",
            Row::Fog => "Fog from",
            Row::Falls => "Rain, snow and ash",
            Row::Wind => "Wind",
            Row::Water => "Water",
            Row::Lamps => "Lamps",
            Row::Sound => "Sound",
            Row::Picture => "Picture",
            Row::Contrast => "Contrast",
            Row::Colour => "Colour strength",
        }
    }

    /// What the agent API calls it.
    pub fn key(self) -> &'static str {
        match self {
            Row::Hour => "hour",
            Row::Tint => "tint",
            Row::Temperature => "temperature",
            Row::Brightness => "brightness",
            Row::Clouds => "clouds",
            Row::Sun => "sun",
            Row::Light => "light",
            Row::Fog => "fog",
            Row::Falls => "falls",
            Row::Wind => "wind",
            Row::Water => "water",
            Row::Lamps => "lamps",
            Row::Sound => "sound",
            Row::Picture => "picture",
            Row::Contrast => "contrast",
            Row::Colour => "colour",
        }
    }

    pub fn named(key: &str) -> Option<Row> {
        Row::ALL.into_iter().find(|row| row.key().eq_ignore_ascii_case(key.trim()))
    }

    /// What of it an original Xbox has.
    pub fn on_xbox(self) -> Xbox {
        match self {
            Row::Tint | Row::Temperature | Row::Brightness | Row::Fog | Row::Lamps => Xbox::Same,
            Row::Hour | Row::Clouds | Row::Sun | Row::Light | Row::Falls | Row::Wind => Xbox::AnotherWay,
            Row::Water | Row::Sound | Row::Picture | Row::Contrast | Row::Colour => Xbox::LeftOut,
        }
    }

    /// Only Evolve has it: a level under Retail lighting is drawn without.
    pub fn only_evolve(self) -> bool {
        matches!(self, Row::Sound | Row::Picture | Row::Contrast | Row::Colour)
    }
}

/// How an original Xbox has what a row sets (docs/apps/studio/xbox-export.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Xbox {
    Same,
    /// In the baked light, as standing clouds, or as Halo 2's own flat sheets.
    AnotherWay,
    LeftOut,
}

/// How the whole picture is drawn, under Evolve lighting only.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// Brighter or darker, in stops.
    pub stops: f32,
    /// How much of an S curve there is, 0 to 1.
    pub contrast: f32,
    /// How strong colours are: 1 is as they are.
    pub colour: f32,
}

impl Default for Picture {
    fn default() -> Picture {
        Picture { stops: 0.0, contrast: 0.0, colour: 1.0 }
    }
}

/// What of a level a mood changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Level {
    /// The level's own sky, in pieces when the level came with it, and with
    /// `wash` over it.
    pub sky: Sky,
    /// What `sky` was multiplied by since it was the level's own.
    pub wash: Wash,
    /// The water the level was given. None for one with none of its own.
    pub water: Option<Waters>,
    /// The lights placed in it whose colour can be changed, one of each tag.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lamps: Vec<Lamp>,
    pub picture: Picture,
}

/// Which mood, how strong, and the share of a second one in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    pub mood: Which,
    /// 0 is the level as it was, 1 all of the mood.
    pub strong: f32,
    pub mix: Option<(Which, f32)>,
}

impl Ask {
    pub fn of(mood: impl Into<Which>) -> Ask {
        let mood = mood.into();
        Ask { strong: mood.usual(), mood, mix: None }
    }

    /// The look its water has, by its name. None of a mood that leaves water
    /// as it is.
    pub fn water(&self) -> Option<&str> {
        self.lead().water_name()
    }

    /// The hue its lamps go to. None of a mood that leaves them as they are.
    pub fn lamps(&self) -> Option<[f32; 3]> {
        let Some((other, share)) = &self.mix else { return self.mood.lamps() };
        match (self.mood.lamps(), other.lamps()) {
            (Some(one), Some(two)) => Some(kinds::mixed(one, two, *share)),
            _ => self.lead().lamps(),
        }
    }

    /// The mood that has the larger share: what cannot be blended is its own.
    pub(crate) fn lead(&self) -> &Which {
        self.mix.as_ref().filter(|(_, share)| *share > 0.5).map_or(&self.mood, |(other, _)| other)
    }
}

impl Level {
    /// It with `wash` over its own sky in place of the one it has: the tint,
    /// temperature and brightness of it, moved by hand.
    pub fn wear(&self, wash: Wash) -> Level {
        let sky = self.sky.washed(&change::over(&self.wash, &wash));
        Level { sky, wash, ..self.clone() }
    }
}
