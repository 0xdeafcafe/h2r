//! Weather in one pick (docs/apps/studio/sky-weather.md). A [`Pick`] is a
//! weather, how much of it there is, and what else was asked for. It is made
//! by hand from a card or read from plain words ([`read`]). [`change`] turns it
//! into the edits of a sky document that set everything the weather is made
//! of, and [`now`] says which weather a document has.

mod change;
mod kinds;
mod now;
mod words;

pub use change::{Change, change};
pub use now::{Now, now};
pub use words::{Said, read};

#[cfg(test)]
mod tests;

/// The weathers there are, in the order their cards stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weather {
    Clear,
    Fair,
    Cloudy,
    Overcast,
    Rain,
    Storm,
    Snow,
    Ash,
    Mist,
}

/// How much of a weather there is when nobody says.
pub const USUAL: f32 = 0.7;

impl Weather {
    pub const ALL: [Weather; 9] = [
        Weather::Clear,
        Weather::Fair,
        Weather::Cloudy,
        Weather::Overcast,
        Weather::Rain,
        Weather::Storm,
        Weather::Snow,
        Weather::Ash,
        Weather::Mist,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Weather::Clear => "Clear",
            Weather::Fair => "Fair",
            Weather::Cloudy => "Cloudy",
            Weather::Overcast => "Overcast",
            Weather::Rain => "Rain",
            Weather::Storm => "Storm",
            Weather::Snow => "Snow",
            Weather::Ash => "Ash",
            Weather::Mist => "Mist",
        }
    }

    /// What it sets, in a line.
    pub fn about(self) -> &'static str {
        match self {
            Weather::Clear => "Blue sky with hardly a cloud, and the full sun",
            Weather::Fair => "Heaps of white cloud with blue between them",
            Weather::Cloudy => "More cloud than sky, and a softer sun",
            Weather::Overcast => "One grey deck over all of the sky, and flat light",
            Weather::Rain => "Dark cloud, rain, haze and a wind",
            Weather::Storm => "Black cloud, heavy rain, lightning and a gale",
            Weather::Snow => "White cloud, falling snow and a pale haze",
            Weather::Ash => "Slow flakes of ash in a brown haze, and a dim, warm light",
            Weather::Mist => "Thick mist on the ground, and a weak sun",
        }
    }

    /// The weather `name` names, in any case.
    pub fn named(name: &str) -> Option<Weather> {
        Weather::ALL.into_iter().find(|w| w.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// What a pick sets, each of which can be locked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Row {
    Hour,
    Clouds,
    Sun,
    /// The colours of the sky and the light it gives.
    Light,
    Fog,
    Wind,
    /// Rain, snow and ash.
    Falls,
    Lightning,
    Sound,
}

impl Row {
    pub const ALL: [Row; 9] = [
        Row::Hour,
        Row::Clouds,
        Row::Sun,
        Row::Light,
        Row::Fog,
        Row::Wind,
        Row::Falls,
        Row::Lightning,
        Row::Sound,
    ];

    /// What a pane calls it.
    pub fn label(self) -> &'static str {
        match self {
            Row::Hour => "Hour",
            Row::Clouds => "Clouds",
            Row::Sun => "Sun",
            Row::Light => "Sky light",
            Row::Fog => "Fog",
            Row::Wind => "Wind",
            Row::Falls => "Rain, snow and ash",
            Row::Lightning => "Lightning",
            Row::Sound => "Sound",
        }
    }

    /// What the agent API calls it.
    pub fn key(self) -> &'static str {
        match self {
            Row::Hour => "hour",
            Row::Clouds => "clouds",
            Row::Sun => "sun",
            Row::Light => "light",
            Row::Fog => "fog",
            Row::Wind => "wind",
            Row::Falls => "falls",
            Row::Lightning => "lightning",
            Row::Sound => "sound",
        }
    }

    pub fn named(key: &str) -> Option<Row> {
        Row::ALL.into_iter().find(|row| row.key().eq_ignore_ascii_case(key.trim()))
    }
}

/// An hour as words give it. A time of day goes by when the level's own sun
/// rises and sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum When {
    At(f32),
    /// Before the sun is up.
    Dawn,
    Sunrise,
    Morning,
    Noon,
    Afternoon,
    /// The sun is low and warm.
    Evening,
    Sunset,
    /// After the sun is down.
    Dusk,
    Night,
    Midnight,
}

/// How much of a weather is asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Amount {
    /// As much as there is of the same weather, and [`USUAL`] of a new one.
    #[default]
    Kept,
    /// 0 to 1.
    Of(f32),
    /// So much more than there is, or less.
    By(f32),
}

/// Everything one pick asks for. What is not asked for stays as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick {
    pub weather: Option<Weather>,
    pub amount: Amount,
    pub hour: Option<When>,
    /// Another fog than the weather's: 0 a haze, 1 so thick that little shows.
    pub fog: Option<f32>,
    /// Another wind than the weather's, in world units a second.
    pub wind: Option<f32>,
    /// Another lightning than the weather's, in strikes a minute.
    pub lightning: Option<f32>,
    /// What there is to be none of.
    pub without: Vec<Row>,
}

impl Pick {
    pub fn of(weather: Weather, amount: f32) -> Pick {
        Pick { weather: Some(weather), amount: Amount::Of(amount), ..Pick::default() }
    }

    /// It asks for nothing.
    pub fn is_empty(&self) -> bool {
        *self == Pick::default()
    }
}
