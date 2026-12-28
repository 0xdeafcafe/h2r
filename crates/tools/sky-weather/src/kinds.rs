//! What each weather is made of, from a little of it to all of it. The numbers
//! are chosen.

use key_curves::{Curve, Key};
use sky_edit::{Backdrop, Clouds, Colour, Gradient, Number, Path, Sky, Stop};

use crate::Weather;

type Rgb = [f32; 3];

/// From a little to all of it.
#[derive(Clone, Copy)]
struct Span(f32, f32);

impl Span {
    fn at(self, amount: f32) -> f32 {
        self.0 + (self.1 - self.0) * amount.clamp(0.0, 1.0)
    }

    /// How much of it gives `value`.
    fn of(self, value: f32) -> f32 {
        ((value - self.0) / (self.1 - self.0)).clamp(0.0, 1.0)
    }
}

const fn all(value: f32) -> Span {
    Span(value, value)
}

/// Fog all round: where it begins, where it is thickest, and how much it hides
/// there.
struct Air {
    starts: Span,
    full: Span,
    thickest: Span,
}

struct Kind {
    cover: Span,
    height: f32,
    size: f32,
    ragged: f32,
    sun: Span,
    glow: f32,
    /// Straight up, 30 degrees up and at the horizon.
    colours: [Rgb; 3],
    /// How much of the horizon a low sun warms.
    warm: f32,
    air: Air,
    wind: Span,
    gusts: f32,
    rain: Span,
    snow: Span,
    ash: Span,
    lightning: Span,
}

const BLUE: [Rgb; 3] = [[0.05, 0.14, 0.4], [0.16, 0.32, 0.62], [0.5, 0.6, 0.72]];
const PALE: [Rgb; 3] = [[0.12, 0.19, 0.36], [0.24, 0.33, 0.5], [0.48, 0.54, 0.62]];
const GREY: [Rgb; 3] = [[0.23, 0.26, 0.3], [0.3, 0.33, 0.37], [0.4, 0.43, 0.46]];
const WET: [Rgb; 3] = [[0.16, 0.18, 0.21], [0.22, 0.24, 0.27], [0.3, 0.32, 0.35]];
const DARK: [Rgb; 3] = [[0.1, 0.12, 0.15], [0.14, 0.16, 0.19], [0.2, 0.22, 0.24]];
const WHITE: [Rgb; 3] = [[0.34, 0.4, 0.48], [0.44, 0.5, 0.57], [0.6, 0.65, 0.7]];
const MILKY: [Rgb; 3] = [[0.3, 0.36, 0.44], [0.42, 0.47, 0.53], [0.56, 0.59, 0.62]];
/// What a fire far off puts in the air. Fog has the sky's colour, so its haze
/// is brown too.
const BROWN: [Rgb; 3] = [[0.13, 0.095, 0.07], [0.2, 0.145, 0.1], [0.33, 0.235, 0.15]];
/// The horizon under a low sun.
const LOW_SUN: Rgb = [0.95, 0.5, 0.24];

const NONE: Span = all(0.0);
const USUAL_AIR: Air = Air { starts: Span(100.0, 60.0), full: Span(1_500.0, 1_100.0), thickest: Span(0.3, 0.4) };
const MIST: Air = Air { starts: Span(10.0, 1.0), full: Span(260.0, 60.0), thickest: Span(0.8, 0.98) };

const CLEAR: Kind = Kind {
    cover: Span(0.12, 0.0),
    height: 260.0,
    size: 260.0,
    ragged: 0.6,
    sun: all(1.0),
    glow: 0.35,
    colours: BLUE,
    warm: 1.0,
    air: USUAL_AIR,
    wind: Span(0.6, 1.0),
    gusts: 0.2,
    rain: NONE,
    snow: NONE,
    ash: NONE,
    lightning: NONE,
};

fn kind(weather: Weather) -> Kind {
    match weather {
        Weather::Clear => CLEAR,
        Weather::Fair => Kind { cover: Span(0.18, 0.46), height: 240.0, wind: Span(1.0, 1.8), ..CLEAR },
        Weather::Cloudy => Kind {
            cover: Span(0.52, 0.8),
            height: 220.0,
            size: 300.0,
            sun: Span(0.95, 0.75),
            glow: 0.2,
            colours: PALE,
            warm: 0.6,
            air: Air { starts: Span(70.0, 50.0), full: Span(1_200.0, 900.0), thickest: Span(0.4, 0.5) },
            wind: Span(1.5, 3.0),
            gusts: 0.3,
            ..CLEAR
        },
        Weather::Overcast => Kind {
            cover: Span(0.86, 1.0),
            height: 200.0,
            size: 320.0,
            ragged: 0.4,
            sun: Span(0.7, 0.45),
            glow: 0.05,
            colours: GREY,
            warm: 0.0,
            air: Air { starts: Span(50.0, 35.0), full: Span(900.0, 700.0), thickest: Span(0.55, 0.65) },
            wind: Span(1.0, 2.5),
            gusts: 0.3,
            ..CLEAR
        },
        Weather::Rain => Kind {
            cover: Span(0.85, 0.95),
            height: 170.0,
            size: 240.0,
            ragged: 0.8,
            sun: Span(0.56, 0.26),
            glow: 0.0,
            colours: WET,
            warm: 0.0,
            air: Air { starts: Span(61.0, 31.0), full: Span(700.0, 320.0), thickest: Span(0.6, 0.85) },
            wind: Span(2.5, 7.5),
            gusts: 0.5,
            rain: Span(0.12, 1.0),
            ..CLEAR
        },
        Weather::Storm => Kind {
            cover: Span(0.92, 1.0),
            height: 150.0,
            size: 220.0,
            ragged: 0.9,
            sun: Span(0.3, 0.12),
            glow: 0.0,
            colours: DARK,
            warm: 0.0,
            air: Air { starts: Span(30.0, 8.0), full: Span(420.0, 220.0), thickest: Span(0.75, 0.9) },
            wind: Span(6.0, 14.0),
            gusts: 0.8,
            rain: Span(0.5, 1.0),
            lightning: Span(1.0, 9.0),
            ..CLEAR
        },
        Weather::Snow => Kind {
            cover: Span(0.8, 0.95),
            height: 190.0,
            size: 300.0,
            ragged: 0.4,
            sun: Span(0.7, 0.4),
            glow: 0.05,
            colours: WHITE,
            warm: 0.0,
            air: Air { starts: Span(40.0, 6.0), full: Span(700.0, 180.0), thickest: Span(0.7, 0.95) },
            wind: Span(0.6, 3.5),
            gusts: 0.3,
            snow: Span(0.12, 1.0),
            ..CLEAR
        },
        Weather::Ash => Kind {
            cover: Span(0.8, 1.0),
            height: 180.0,
            size: 280.0,
            ragged: 0.5,
            sun: Span(0.5, 0.2),
            glow: 0.15,
            colours: BROWN,
            warm: 0.5,
            air: Air { starts: Span(35.0, 6.0), full: Span(600.0, 200.0), thickest: Span(0.7, 0.92) },
            wind: Span(0.4, 2.0),
            gusts: 0.2,
            ash: Span(0.12, 1.0),
            ..CLEAR
        },
        Weather::Mist => Kind {
            cover: Span(0.3, 0.6),
            height: 220.0,
            ragged: 0.3,
            sun: Span(0.8, 0.45),
            glow: 0.25,
            colours: MILKY,
            warm: 0.35,
            air: MIST,
            wind: Span(0.6, 0.2),
            gusts: 0.0,
            ..CLEAR
        },
    }
}

/// One weather, so much of it, as numbers.
pub(crate) struct Made {
    pub cover: f32,
    pub height: f32,
    pub size: f32,
    pub ragged: f32,
    pub sun: f32,
    pub glow: f32,
    colours: [Rgb; 3],
    warm: f32,
    /// Where the fog begins, where it is thickest and how much it hides.
    pub fog: [f32; 3],
    pub wind: f32,
    pub gusts: f32,
    pub rain: f32,
    pub snow: f32,
    pub ash: f32,
    pub lightning: f32,
}

pub(crate) fn made(weather: Weather, amount: f32) -> Made {
    let kind = kind(weather);
    Made {
        cover: kind.cover.at(amount),
        height: kind.height,
        size: kind.size,
        ragged: kind.ragged,
        sun: kind.sun.at(amount),
        glow: kind.glow,
        colours: kind.colours,
        warm: kind.warm,
        fog: air(&kind.air, amount),
        wind: kind.wind.at(amount),
        gusts: kind.gusts,
        rain: kind.rain.at(amount),
        snow: kind.snow.at(amount),
        ash: kind.ash.at(amount),
        lightning: kind.lightning.at(amount),
    }
}

fn air(air: &Air, amount: f32) -> [f32; 3] {
    [air.starts.at(amount), air.full.at(amount), air.thickest.at(amount)]
}

/// Mist, so much of it.
pub(crate) fn mist(amount: f32) -> [f32; 3] {
    air(&MIST, amount)
}

/// How much mist a fog that is thickest at `full` is; `None` for a haze.
pub(crate) fn mist_of(full: f32, thickest: f32) -> Option<f32> {
    (full <= MIST.full.0 + 1.0 && thickest >= MIST.thickest.0 - 0.01).then(|| MIST.full.of(full))
}

/// How much rain, snow, ash or cloud of `weather` a value of it is.
pub(crate) fn amount_of(weather: Weather, value: f32) -> f32 {
    let kind = kind(weather);
    match weather {
        Weather::Rain | Weather::Storm => kind.rain.of(value),
        Weather::Snow => kind.snow.of(value),
        Weather::Ash => kind.ash.of(value),
        _ => kind.cover.of(value),
    }
}

impl Made {
    /// The clouds in the place of `had`: what is no weather of them stays.
    pub fn clouds(&self, had: &Clouds) -> Clouds {
        Clouds {
            cover: self.cover.into(),
            height: self.height.into(),
            drift: drift(self.wind).into(),
            size: self.size,
            ragged: self.ragged,
            stretch: 1.0,
            wisps: 0.0,
            ..had.clone()
        }
    }

    /// The colours behind everything, over the whole day of `sky`: its horizon
    /// is warm while the sun is low.
    pub fn backdrop(&self, sky: &Sky) -> Backdrop {
        let [top, middle, horizon] = self.colours;
        let had = match &sky.backdrop {
            Backdrop::Gradient(had) => had.clone(),
            _ => Gradient::default(),
        };
        Backdrop::Gradient(Gradient {
            top: top.into(),
            stops: vec![Stop::new(30.0, middle)],
            horizon: warmed(horizon, self.warm, sky),
            strength: 1.0.into(),
            darkens: 1.0.into(),
            ..had
        })
    }

    /// What a picture all round is dimmed by and coloured with, for a sky that
    /// has one: the weather's horizon over a clear day's.
    pub fn over_picture(&self) -> (f32, Rgb) {
        let grey = |c: Rgb| (c[0] + c[1] + c[2]) / 3.0;
        let ratio: Rgb = std::array::from_fn(|n| self.colours[2][n] / BLUE[2][n]);
        let dim = grey(ratio).clamp(0.05, 1.0);
        (dim, ratio.map(|c| (c / grey(ratio)).clamp(0.0, 1.0)))
    }
}

/// How fast clouds go in a wind.
pub(crate) fn drift(wind: f32) -> f32 {
    (wind * 0.6).max(0.4)
}

fn warmed(plain: Rgb, warm: f32, sky: &Sky) -> Colour {
    let Path::Arc { rise, .. } = sky.day.path else { return plain.into() };
    if warm <= 0.0 {
        return plain.into();
    }
    let rise = f64::from(rise);
    let set = 24.0 - rise;
    let low: Rgb = std::array::from_fn(|n| plain[n] + (LOW_SUN[n] - plain[n]) * warm);
    let keys = [(rise - 1.0, plain), (rise + 0.4, low), (rise + 2.5, plain), (set - 2.5, plain), (set - 0.4, low), (set + 1.0, plain)];
    let within = keys.iter().all(|(at, _)| (0.0..=24.0).contains(at));
    let rising = keys.windows(2).all(|pair| pair[0].0 < pair[1].0);
    if !within || !rising {
        return plain.into();
    }
    Curve::new(keys.map(|(at, value)| Key::new(at, value)).to_vec()).map_or_else(|_| plain.into(), Colour::Curve)
}

/// A number that is the same at every hour.
pub(crate) fn number(value: f32) -> Number {
    value.into()
}
