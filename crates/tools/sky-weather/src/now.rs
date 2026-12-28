//! The weather a sky document has, read from what is in it.

use sky_edit::{Area, Fog, Kind, Sky, day};

use crate::{Weather, kinds};

/// A sky's weather and how much of it there is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Now {
    pub weather: Weather,
    /// 0 to 1.
    pub amount: f32,
}

/// The least of rain, snow or ash that counts.
const ANY: f32 = 0.01;

/// What falls says it first, then mist, then the clouds.
pub fn now(sky: &Sky, hour: f32) -> Now {
    let falls = [&sky.weather.rain, &sky.weather.snow, &sky.weather.ash];
    let [rain, snow, ash] = falls.map(|fall| day::at(&fall.amount, hour));
    let of = |weather, value| Now { weather, amount: kinds::amount_of(weather, value) };
    if ash > ANY && ash > rain.max(snow) {
        return of(Weather::Ash, ash);
    }
    if snow > ANY && snow >= rain {
        return of(Weather::Snow, snow);
    }
    if rain > ANY {
        let strikes = day::at(&sky.weather.lightning.often, hour) > ANY;
        return of(if strikes { Weather::Storm } else { Weather::Rain }, rain);
    }
    let mist = around(sky).and_then(|fog| kinds::mist_of(day::at(&fog.full, hour), day::at(&fog.thickest, hour)));
    if let Some(amount) = mist {
        return Now { weather: Weather::Mist, amount };
    }
    let cover = cover(sky, hour);
    let weather = match cover {
        c if c < 0.15 => Weather::Clear,
        c if c < 0.49 => Weather::Fair,
        c if c < 0.83 => Weather::Cloudy,
        _ => Weather::Overcast,
    };
    of(weather, cover)
}

/// The fog that is everywhere.
pub(crate) fn around(sky: &Sky) -> Option<&Fog> {
    sky.fog.iter().find(|fog| !fog.hidden && matches!(fog.area, Area::Everywhere))
}

/// The most of the sky any of its clouds cover.
fn cover(sky: &Sky, hour: f32) -> f32 {
    let shown = sky.layers.iter().filter(|layer| !layer.hidden);
    let covers = shown.filter_map(|layer| match &layer.kind {
        Kind::Clouds(clouds) => Some(day::at(&clouds.cover, hour)),
        _ => None,
    });
    covers.fold(0.0, f32::max)
}
