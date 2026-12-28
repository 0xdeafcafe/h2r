//! Fog, rain, snow, lightning and wind.

use super::{near, plain};
use crate::{Area, Fog, Low, Op, Shape, Sky, Tint, Volume, Wind};

fn inside(id: &str, at: [f32; 2], size: f32, soft: f32, colour: [f32; 3]) -> Fog {
    let shape = Shape::Rectangle { at, size: [size; 2], turn: 0.0 };
    Fog {
        area: Area::Inside(Volume { shape, floor: -10.0, ceiling: 10.0 }),
        soft,
        colour: Tint::Own(colour.into()),
        ..Fog::everywhere(id, 0.0, 10.0, 1.0)
    }
}

fn foggy(fog: Vec<Fog>) -> Sky {
    let sky = Sky { fog, ..plain([0.5; 3]) };
    sky.check().expect("sound");
    sky
}

#[test]
fn the_first_fog_leads_and_the_rest_fill_what_is_left() {
    let (red, blue) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let sky = foggy(vec![
        inside("cave", [0.0, 0.0], 20.0, 4.0, red),
        Fog { colour: Tint::Own(blue.into()), ..Fog::everywhere("all", 0.0, 10.0, 0.5) },
    ]);
    let now = sky.at(12.0, 0.0, None).expect("a sky");
    let seen = |x: f32| sky.air(12.0, [x, 0.0, 0.0]).between([x, 0.0, 0.0], [x, 50.0, 0.0], &now);
    assert_eq!(seen(0.0), (red, 1.0));
    assert_eq!(seen(30.0), (blue, 0.5));
    // On the edge, half of each.
    let (colour, hides) = seen(10.0);
    assert!((hides - 0.75).abs() < 1e-4 && near(colour, [2.0 / 3.0, 0.0, 1.0 / 3.0], 1e-3), "{colour:?} {hides}");
    // Over its ceiling it is not there.
    assert_eq!(sky.air(12.0, [0.0, 0.0, 14.0]).between([0.0, 0.0, 14.0], [0.0, 50.0, 14.0], &now), (blue, 0.5));
}

#[test]
fn fog_begins_and_is_full_where_it_says() {
    let sky = foggy(vec![Fog::everywhere("haze", 20.0, 60.0, 0.8)]);
    let now = sky.at(12.0, 0.0, None).expect("a sky");
    let air = sky.air(12.0, [0.0; 3]);
    let hides = |far: f32| air.between([0.0; 3], [far, 0.0, 0.0], &now).1;
    assert_eq!(hides(20.0), 0.0);
    assert!((hides(40.0) - 0.4).abs() < 1e-4 && (hides(500.0) - 0.8).abs() < 1e-4);
    // It has the sky's colour, so what it hides goes into the sky.
    assert!(near(now.through(&air, [0.0; 3], [500.0, 0.0, 0.0], [0.0; 3]), [0.4; 3], 1e-3));
    let ramp = air.ramps([0.0; 3], &now).near.expect("fog");
    assert_eq!((ramp.starts, ramp.full, ramp.thickest), (20.0, 60.0, 0.8));
    assert!(near(ramp.colour, [0.5; 3], 1e-3));
    assert!(foggy(Vec::new()).air(12.0, [0.0; 3]).ramps([0.0; 3], &now).near.is_none());
}

#[test]
fn low_fog_is_thick_in_a_valley_and_thin_on_a_hill() {
    let low = Some(Low { base: 2.0, fall: 3.0 });
    let sky = foggy(vec![Fog { low, ..Fog::everywhere("mist", 0.0, 1.0, 1.0) }]);
    let now = sky.at(12.0, 0.0, None).expect("a sky");
    let air = sky.air(12.0, [0.0; 3]);
    let hides = |a: f32, b: f32| air.between([0.0, 0.0, a], [100.0, 0.0, b], &now).1;
    assert_eq!(hides(0.0, 1.0), 1.0);
    assert!(hides(20.0, 21.0) < 0.01);
    // Down from a hill: the share of the way that is in it, as a sum of
    // many short steps has it.
    let steps = 10_000;
    let sum: f32 =
        (0..steps).map(|k| (-(20.0 * (k as f32 + 0.5) / steps as f32 - 2.0).max(0.0) / 3.0).exp()).sum::<f32>()
            / steps as f32;
    assert!((hides(20.0, 0.0) - sum).abs() < 1e-3 && (hides(0.0, 20.0) - sum).abs() < 1e-3, "{sum}");
}

#[test]
fn roofs_keep_rain_out_and_bad_places_are_refused() {
    let mut sky = Sky::default();
    let mut weather = sky.weather.clone();
    weather.rain.amount = 0.7.into();
    let points = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
    weather.dry.push(Volume { shape: Shape::Outline { points }, floor: 0.0, ceiling: 4.0 });
    sky.apply(&Op::Weather { weather: weather.clone() }).expect("dry under the roof");
    assert!(!sky.weather.falls_at([5.0, 5.0, 1.0]));
    assert!(sky.weather.falls_at([5.0, 5.0, 5.0]) && sky.weather.falls_at([15.0, 5.0, 1.0]));
    let crossed = Shape::Outline { points: vec![[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]] };
    weather.dry[0].shape = crossed;
    assert!(sky.apply(&Op::Weather { weather: weather.clone() }).is_err());
    weather.dry[0] =
        Volume { shape: Shape::Rectangle { at: [0.0; 2], size: [4.0; 2], turn: 45.0 }, floor: 3.0, ceiling: 3.0 };
    assert!(sky.apply(&Op::Weather { weather }).is_err());
}

#[test]
fn wind_carries_snow_more_than_rain() {
    let sky = Sky { wind: Wind { towards: 90.0.into(), speed: 5.0.into(), gusts: 0.0.into() }, ..Sky::default() };
    let falls = sky.falls(12.0, 3.0);
    assert!((falls.flake[1] - 4.5).abs() < 1e-3 && (falls.drop[1] - 1.75).abs() < 1e-3, "{falls:?}");
    assert!(falls.drop[2] < falls.flake[2] && falls.flake[2] < falls.fleck[2] && falls.fleck[2] < 0.0);
    assert!(falls.fleck[1] > falls.flake[1], "ash goes with the wind most of all: {falls:?}");
    // Gusts change it, and it stays near what was asked for.
    let gusty = Wind { gusts: 1.0.into(), ..sky.wind.clone() };
    let speeds: Vec<f32> = (0..200).map(|k| gusty.at(12.0, f64::from(k))).map(|[x, y]| x.hypot(y)).collect();
    let mean = speeds.iter().sum::<f32>() / 200.0;
    assert!((3.5..6.5).contains(&mean) && speeds.iter().any(|s| (s - mean).abs() > 1.0), "{mean}");
}

/// A file from before there was ash reads as it did, and has none.
#[test]
fn an_older_file_has_no_ash() {
    let mut was = Sky::default();
    was.weather.snow.amount = 0.4.into();
    let mut file = serde_json::to_value(&was).expect("JSON");
    file["weather"].as_object_mut().expect("weather").remove("ash");
    assert_eq!(serde_json::from_value::<Sky>(file.clone()).expect("it reads"), was);
    // One may have called its fog what is now a part.
    file["fog"] = serde_json::to_value([Fog::everywhere("ash", 0.0, 10.0, 1.0)]).expect("JSON");
    let sky: Sky = serde_json::from_value(file).expect("it reads");
    sky.check().expect("sound");
    assert_eq!(sky.fog[0].id, "ash-1");
}

#[test]
fn lightning_strikes_as_often_as_it_says_and_is_heard_later() {
    let mut sky = Sky::default();
    assert!(sky.strikes(0.0, 3_000.0).is_empty());
    sky.weather.lightning.often = 6.0.into();
    let strikes = sky.strikes(0.0, 3_000.0);
    assert!((230..370).contains(&strikes.len()), "{} in 50 minutes", strikes.len());
    let halves = [sky.strikes(0.0, 777.7), sky.strikes(777.7, 3_000.0)].concat();
    assert_eq!(halves, strikes);
    let first = strikes[0];
    assert!(first.heard.expect("thunder") > first.at + 1.0);
    assert!(sky.flash(first.at + 0.001) > 0.25);
    let quiet = strikes.windows(2).find(|w| w[1].at - w[0].at > 3.0).expect("a gap");
    assert_eq!(sky.flash(quiet[0].at + 2.0), 0.0);
}
