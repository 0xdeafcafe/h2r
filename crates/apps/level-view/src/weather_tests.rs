//! Ours under Evolve is the document Studio writes, read as the game reads it.
use sky_edit::Sky;

use super::*;

/// A sky with something of every kind of weather that has a number of its own.
fn stormy() -> Sky {
    let mut sky = Sky::default();
    sky.weather.rain.amount = 0.7.into();
    sky.weather.snow.amount = 0.2.into();
    sky.weather.lightning.often = 30.0.into();
    sky.weather.lightning.seed = 41;
    sky.wind.towards = 90.0.into();
    sky.wind.speed = 2.0.into();
    sky
}

fn worn(sky: Sky) -> InTheAir {
    let mut air = InTheAir::default();
    air.wear(Some(&Falls { sky, tags: "no tags".into() }), None);
    air
}

#[test]
fn the_document_goes_over_with_its_own_numbers() {
    let sky = stormy();
    let air = worn(sky.clone());
    assert!(air.gaps().is_none() && air.moves());
    let hour = sky.day.hour(0.0);
    let weather = air.at(3.0).unwrap().weather;
    for (drawn, of) in [(weather.rain, &sky.weather.rain), (weather.snow, &sky.weather.snow)] {
        let want = [sky_edit::day::at(&of.amount, hour), sky_edit::day::at(&of.speed, hour), of.size, of.taken];
        assert_eq!([drawn.amount, drawn.speed, drawn.size, drawn.taken], want);
    }
    assert!(weather.wind.blows[0].abs() < 1e-5 && (weather.wind.blows[1] - 2.0).abs() < 1e-5);
    // A sky that says nothing has the numbers the game takes for it.
    let bare = LevelAir::read(&serde_json::to_vec(&Sky::default()).unwrap()).unwrap();
    let none = LevelAir::default();
    assert_eq!((&bare.doc().weather, &bare.doc().wind), (&none.doc().weather, &none.doc().wind));
}

#[test]
fn it_strikes_when_and_where_the_document_says() {
    let sky = stormy();
    let storm = worn(sky.clone()).at(0.0).unwrap().weather.storm.expect("a storm");
    let (want, drawn) = (sky.strikes(0.0, 600.0), storm.between(0.0, 600.0).collect::<Vec<_>>());
    assert!(want.len() > 100 && want.len() == drawn.len(), "{} and {}", want.len(), drawn.len());
    for (want, drawn) in want.iter().zip(&drawn) {
        assert!((want.at - drawn.at).abs() < 1e-6, "{want:?}, not {drawn:?}");
        let turn = (drawn.azimuth.to_degrees() - want.azimuth).rem_euclid(360.0);
        assert!(turn.min(360.0 - turn) < 0.01, "{want:?}, not {drawn:?}");
        assert!((want.far - drawn.distance).abs() < 0.01 && (want.strength - drawn.strength).abs() < 1e-5, "{want:?}, not {drawn:?}");
    }
}

#[test]
fn a_sky_with_none_and_one_taken_off_leave_nothing() {
    let mut air = worn(Sky::default());
    assert!(!air.moves());
    air.wear(Some(&Falls { sky: stormy(), tags: "no tags".into() }), None);
    assert!(air.moves());
    air.wear(None, None);
    assert!(air.at(0.0).is_none() && !air.moves());
}
