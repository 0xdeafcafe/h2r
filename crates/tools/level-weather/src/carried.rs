//! The weather of a document as a map carries it for this build of the game
//! (docs/apps/studio/weather.md, "Two kinds of weather"): the document's own
//! text, in a tag of a group retail has not. The atmosphere of Evolve is made
//! from it. An original Xbox and Retail have the `weat` tag beside it, and an
//! export for the original Xbox leaves this one out and says with it what does
//! not go across.
//!
//! The root is a data reference: how many bytes, and where they are. They are
//! JSON.

use serde::{Deserialize, Serialize};
use sky_edit::{Number, Sky, Weather, Wind};

/// The tag's group, and its name in every map.
pub const GROUP: [u8; 4] = *b"wthr";
pub const PATH: &str = r"sky\weather";
/// The size of its root.
pub const ROOT: usize = 8;

/// A map's weather.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Carried {
    /// The hour the map stands at, for the numbers with keys.
    pub hour: f32,
    pub weather: Weather,
    pub wind: Wind,
    #[serde(default)]
    pub legacy: Legacy,
}

/// What the map has of it in Halo 2's own terms.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Legacy {
    /// What of the document falls: "rain", "snow" or "ash". None when nothing
    /// does at the hour.
    pub falls: Option<String>,
    /// Why the map has none of it all the same.
    pub why: Option<String>,
    /// What falls in the document and is lighter than that.
    pub left_out: Vec<String>,
    /// The dry places the level has, and how many they were joined into.
    pub dry: [usize; 2],
}

/// Whether `sky` has any weather, at any hour: something that falls, lightning
/// or a sound.
pub fn goes(sky: &Sky) -> bool {
    let weather = &sky.weather;
    let amounts = [&weather.rain.amount, &weather.snow.amount, &weather.ash.amount, &weather.lightning.often];
    amounts.into_iter().any(some) || weather.sound.is_some()
}

/// Whether a number is over 0 at any hour.
pub fn some(number: &Number) -> bool {
    match number.curve() {
        Some(curve) => curve.keys().iter().any(|key| key.value > 0.0),
        None => number.at(0.0) > 0.0,
    }
}

impl Carried {
    pub fn of(sky: &Sky, legacy: Legacy) -> Carried {
        Carried { hour: sky.day.hour(0.0), weather: sky.weather.clone(), wind: sky.wind.clone(), legacy }
    }

    /// The bytes the tag's root names.
    pub fn write(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(self).map_err(|e| e.to_string())
    }

    pub fn read(text: &[u8]) -> Result<Carried, String> {
        serde_json::from_slice(text).map_err(|e| format!("the weather of this map does not read: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sky_with_any_weather_goes_across_whole() {
        let mut sky = Sky::default();
        assert!(!goes(&sky), "wind alone is no weather");
        sky.weather.lightning.often = 3.0.into();
        assert!(goes(&sky), "lightning with nothing falling is");
        sky.weather.ash.amount = 0.4.into();
        let legacy = Legacy { falls: Some("ash".into()), dry: [40, 32], ..Legacy::default() };
        let is = Carried::of(&sky, legacy);
        assert_eq!(Carried::read(&is.write().unwrap()).unwrap(), is);
        assert_eq!((is.hour, &is.weather, &is.wind), (sky.day.hour(0.0), &sky.weather, &sky.wind));
        assert!(Carried::read(b"rain").unwrap_err().contains("does not read"));
    }
}
