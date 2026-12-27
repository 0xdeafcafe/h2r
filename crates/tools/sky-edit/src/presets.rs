//! Skies to start from. Their numbers are chosen; every one of them is a
//! document like any other.

use key_curves::{Curve, Key};

use crate::doc::{Backdrop, Clouds, Far, Halo, Kind, Layer, Lit, Orb, Place, Ring, Sky, Stars, Sun};
use crate::gradient::{Gradient, Stop};
use crate::{Clock, Colour, Day, Fog, Number, Path, Wind};

/// Every preset by the name a panel shows, a clear day first.
pub fn all() -> Vec<(&'static str, Sky)> {
    vec![
        ("clear day", clear()),
        ("golden evening", evening()),
        ("night under the ring", night()),
        ("harvest moon", harvest()),
        ("storm", storm()),
        ("snowfall", snowfall()),
        ("a day that runs", running()),
        ("space", space()),
    ]
}

pub fn named(name: &str) -> Option<Sky> {
    all().into_iter().find(|(n, _)| *n == name).map(|(_, sky)| sky)
}

fn still(hour: f32) -> Day {
    Day { clock: Clock::Still { hour }, ..Day::default() }
}

/// `middle` is 30 degrees up.
fn gradient(top: [f32; 3], middle: [f32; 3], horizon: [f32; 3]) -> Gradient {
    let stops = vec![Stop::new(30.0, middle)];
    Gradient { top: top.into(), stops, horizon: horizon.into(), ..Gradient::default() }
}

fn clouds(cover: f32, height: f32, size: f32, ragged: f32) -> Layer {
    let kind = Clouds { cover: cover.into(), height: height.into(), size, ragged, ..Clouds::default() };
    Layer::new("clouds", Kind::Clouds(kind))
}

fn stars() -> Layer {
    Layer::new("stars", Kind::Stars(Stars::default()))
}

fn moon(on: f32) -> Layer {
    let orb = Orb::new(Place::AcrossSun { on }, 2.6);
    Layer { tint: [0.9, 0.92, 1.0].into(), ..Layer::new("moon", Kind::Moon(orb)) }
}

fn ring() -> Layer {
    let ring = Ring { azimuth: 60.0, tilt: 14.0, width: 1.6, art: None };
    Layer { strength: 0.6.into(), tint: [0.62, 0.74, 0.86].into(), ..Layer::new("ring", Kind::Ring(ring)) }
}

fn hills(haze: f32) -> Layer {
    Layer::new("hills", Kind::Far(Far { haze: haze.into(), ..Far::default() }))
}

fn clear() -> Sky {
    Sky { layers: vec![stars(), hills(0.65), clouds(0.3, 240.0, 260.0, 0.6)], ..Sky::default() }
}

fn evening() -> Sky {
    Sky {
        day: still(17.55),
        sun: Sun { glow: 0.7.into(), size: 1.8.into(), ..Sun::default() },
        backdrop: Backdrop::Gradient(gradient([0.06, 0.12, 0.34], [0.3, 0.27, 0.42], [0.95, 0.5, 0.24])),
        layers: vec![stars(), moon(24.0), hills(0.7), clouds(0.42, 260.0, 320.0, 0.75)],
        fog: vec![Fog::everywhere("haze", 40.0, 700.0, 0.55)],
        ..Sky::default()
    }
}

fn night() -> Sky {
    Sky {
        day: still(23.0),
        backdrop: Backdrop::Gradient(Gradient {
            darkens: 0.0.into(),
            ..gradient([0.002, 0.004, 0.012], [0.004, 0.009, 0.024], [0.012, 0.022, 0.045])
        }),
        layers: vec![stars(), ring(), moon(38.0), hills(0.5), clouds(0.16, 260.0, 280.0, 0.7)],
        fog: vec![Fog::everywhere("haze", 30.0, 500.0, 0.5)],
        ..Sky::default()
    }
}

/// Violet overhead and burnt orange low down, with one huge moon over the
/// hills that everything takes its light from.
/// The sky of the moonlit graveyard. The fog preset "graveyard" and Studio's
/// clouds "moonlit" are made to lie under it.
fn harvest() -> Sky {
    let moon = Orb {
        lit: false,
        halo: Halo { strength: 0.3.into(), reach: 30.0.into(), colour: Some([1.0, 0.3, 0.18].into()) },
        ..Orb::new(Place::At { azimuth: 20.0.into(), up: 17.0.into() }, 24.0)
    };
    let clouds = Clouds {
        cover: 0.4.into(),
        drift: 0.8.into(),
        size: 150.0,
        ragged: 0.9,
        stretch: 4.5,
        along: 78.0,
        wisps: 0.75,
        moonlit: 0.55.into(),
        ..Clouds::default()
    };
    let stars = Stars { count: 2_400, size: 0.22.into(), ..Stars::default() };
    Sky {
        day: still(23.0),
        backdrop: Backdrop::Gradient(Gradient {
            top: [0.028, 0.009, 0.085].into(),
            stops: vec![Stop::new(24.0, [0.05, 0.015, 0.1])],
            horizon: [0.19, 0.068, 0.052].into(),
            below: [0.03, 0.014, 0.018].into(),
            darkens: 0.0.into(),
            ..Gradient::default()
        }),
        layers: vec![
            Layer { strength: 0.8.into(), ..Layer::new("stars", Kind::Stars(stars)) },
            Layer { tint: [0.66, 0.3, 0.02].into(), ..Layer::new("moon", Kind::Moon(moon)) },
            Layer { tint: [1.0, 0.86, 0.9].into(), ..Layer::new("clouds", Kind::Clouds(clouds)) },
            Layer {
                tint: [1.0, 0.62, 0.72].into(),
                ..Layer::new("hills", Kind::Far(Far { high: 6.0.into(), haze: 0.55.into(), ..Far::default() }))
            },
        ],
        light: Lit { moon: 0.4.into(), ..Lit::default() },
        fog: vec![Fog::everywhere("haze", 20.0, 420.0, 0.5)],
        ..Sky::default()
    }
}

fn storm() -> Sky {
    let mut sky = Sky {
        backdrop: Backdrop::Gradient(gradient([0.1, 0.12, 0.15], [0.14, 0.16, 0.19], [0.2, 0.22, 0.24])),
        layers: vec![hills(0.85), clouds(0.97, 160.0, 220.0, 0.9)],
        fog: vec![Fog::everywhere("murk", 10.0, 260.0, 0.85)],
        wind: Wind { speed: 6.0.into(), gusts: 0.8.into(), ..Wind::default() },
        ..Sky::default()
    };
    sky.weather.rain.amount = 0.85.into();
    sky.weather.lightning.often = 5.0.into();
    sky
}

fn snowfall() -> Sky {
    let mut sky = Sky {
        day: still(10.5),
        backdrop: Backdrop::Gradient(gradient([0.34, 0.4, 0.48], [0.44, 0.5, 0.57], [0.6, 0.65, 0.7])),
        layers: vec![hills(0.88), clouds(0.9, 190.0, 300.0, 0.4)],
        fog: vec![Fog::everywhere("white", 12.0, 320.0, 0.9)],
        ..Sky::default()
    };
    sky.weather.snow.amount = 0.6.into();
    sky
}

/// A number keyed by the hour. The hours of a preset are in order.
pub(crate) fn keyed(keys: &[(f64, f32)]) -> Number {
    let made = Curve::new(keys.iter().map(|&(at, v)| Key::new(at, v)).collect());
    made.map_or_else(|_| keys[0].1.into(), Number::Curve)
}

pub(crate) fn coloured(keys: &[(f64, [f32; 3])]) -> Colour {
    let made = Curve::new(keys.iter().map(|&(at, v)| Key::new(at, v)).collect());
    made.map_or_else(|_| keys[0].1.into(), Colour::Curve)
}

fn running() -> Sky {
    let sky = clear();
    Sky {
        day: Day {
            clock: Clock::Runs { from: 7.0, minutes: 24.0 },
            path: Path::Arc { noon: 180.0, high: 52.0, rise: 6.0 },
        },
        backdrop: Backdrop::Gradient(Gradient {
            horizon: coloured(&[
                (5.0, [0.2, 0.24, 0.36]),
                (6.4, [0.95, 0.52, 0.3]),
                (8.5, [0.5, 0.6, 0.72]),
                (15.5, [0.5, 0.6, 0.72]),
                (17.6, [0.98, 0.46, 0.2]),
                (19.0, [0.2, 0.22, 0.36]),
            ]),
            ..Gradient::default()
        }),
        sun: Sun { glow: keyed(&[(6.0, 0.8), (9.0, 0.35), (15.0, 0.35), (18.0, 0.8)]), ..Sun::default() },
        layers: vec![stars(), ring(), moon(20.0), hills(0.65), clouds(0.3, 240.0, 260.0, 0.6)],
        fog: vec![Fog::everywhere("haze", 50.0, 900.0, 0.4)],
        ..sky
    }
}

fn space() -> Sky {
    let planet = Orb::new(Place::At { azimuth: 70.0.into(), up: 18.0.into() }, 46.0);
    Sky {
        day: Day { path: Path::Fixed { azimuth: 150.0, up: 32.0 }, ..Day::default() },
        sun: Sun { colour: [1.0, 0.98, 0.95].into(), redden: 0.0.into(), glow: 0.12.into(), ..Sun::default() },
        backdrop: Backdrop::Gradient(Gradient {
            below: [0.001, 0.001, 0.003].into(),
            darkens: 0.0.into(),
            ..gradient([0.001, 0.001, 0.003], [0.001, 0.002, 0.004], [0.002, 0.002, 0.005])
        }),
        horizon: false,
        layers: vec![stars(), Layer { tint: [0.35, 0.45, 0.62].into(), ..Layer::new("planet", Kind::Planet(planet)) }],
        ..Sky::default()
    }
}
