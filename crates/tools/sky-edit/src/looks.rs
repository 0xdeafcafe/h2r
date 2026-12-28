//! Whole looks to start from (docs/apps/studio/design/skybox.md, "Ready-made
//! looks"): a sky and mist that were made to go together. The skies are
//! [`presets`], with their clouds in them, and the mists [`fogs`].

use crate::fogs::{self, Daily, Ground};
use crate::{Backdrop, Clock, Day, Fog, Gradient, Kind, Plane, Result, Sky, Stop, Weather, presets};

/// A sky and mist by the names their own lists have them under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub name: &'static str,
    /// What it is, in a line.
    pub about: &'static str,
    /// The preset its sky begins as.
    pub sky: &'static str,
    /// The preset that gives its air and its mist. With none it has no mist,
    /// and its air is the sky's.
    pub mist: Option<&'static str>,
}

pub static LOOKS: [Look; 4] = [
    Look {
        name: "clear noon",
        about: "A high sun, blue sky and heaps of white cloud",
        sky: "clear day",
        mist: None,
    },
    Look {
        name: "golden dusk",
        about: "A low sun through torn cloud, and a warm haze",
        sky: "golden evening",
        mist: None,
    },
    Look {
        name: "overcast",
        about: "One grey deck over all of the sky, and flat light",
        sky: "clear day",
        mist: None,
    },
    Look {
        name: "storm",
        about: "Dark towers of cloud, rain and lightning",
        sky: "storm",
        mist: None,
    },
];

/// The look `name` names.
pub fn named(name: &str) -> Option<&'static Look> {
    LOOKS.iter().find(|look| look.name == name)
}

impl Look {
    /// Its sky, which has its clouds and its air too.
    pub fn sky(&self) -> Sky {
        let mut sky = presets::named(self.sky).unwrap_or_default();
        match self.name {
            "clear noon" => {
                sky.day = Day { clock: Clock::Still { hour: 12.0 }, ..sky.day };
                sky.fog = vec![Fog::everywhere("haze", 90.0, 1_400.0, 0.35)];
            }
            "overcast" => grey(&mut sky),
            _ => {}
        }
        if let Some(air) = self.mist.and_then(|name| fogs::air(name).ok()) {
            sky.fog = vec![air];
        }
        sky
    }

    /// Its mist, laid on a ground.
    pub fn mist(&self, on: &Ground) -> Result<Option<Daily>> {
        self.mist.map(|name| fogs::mist(name, on)).transpose()
    }

    /// It over a small valley, four bytes a pixel from the top left, its clouds
    /// as they are painted.
    pub fn picture(&self, width: usize, height: usize) -> Result<Vec<u8>> {
        let sky = self.sky();
        let mist: Option<Plane> = self.mist.map(|name| fogs::plane(name, &fogs::VALLEY)).transpose()?;
        fogs::shown(&sky, mist.as_ref(), sky.day.hour(0.0), width, height)
    }
}

/// Any sky over the same small valley at an hour, four bytes a pixel from the
/// top left. Rain and snow are not in it.
pub fn over_a_valley(sky: &Sky, hour: f32, width: usize, height: usize) -> Result<Vec<u8>> {
    fogs::shown(sky, None, hour, width, height)
}

/// `sky` under one grey deck, with no rain.
fn grey(sky: &mut Sky) {
    let stops = vec![Stop::new(30.0, [0.3, 0.33, 0.37])];
    sky.backdrop = Backdrop::Gradient(Gradient {
        top: [0.23, 0.26, 0.3].into(),
        stops,
        horizon: [0.4, 0.43, 0.46].into(),
        ..Gradient::default()
    });
    for layer in &mut sky.layers {
        if let Kind::Clouds(clouds) = &mut layer.kind {
            clouds.cover = 0.95.into();
        }
    }
    sky.sun.strength = 0.9.into();
    sky.sun.glow = 0.05.into();
    sky.weather = Weather::default();
    sky.fog = vec![Fog::everywhere("haze", 40.0, 800.0, 0.6)];
}
