//! What a running game takes.

use super::keyed;
use crate::game::ROWS;
use crate::{Kind, Layer, Shows, Sky, Stars, apart, presets};

#[test]
fn every_name_is_one_the_game_has() {
    let clouds = sky_clouds::SkyClouds::default();
    for (preset, mut sky) in presets::all() {
        sky.light.above = Some([0.1; 3].into());
        sky.light.below = Some([0.1; 3].into());
        let today = sky.today();
        for name in today.clouds.keys() {
            assert!(clouds.field(name).is_some(), "{preset}: no cloud field {name}");
        }
        for (name, value) in &today.night {
            let dial = sky_light::night::dial(name).unwrap_or_else(|| panic!("{preset}: no night dial {name}"));
            assert!(*value >= dial.min && *value <= dial.max, "{preset}: {name} is {value}");
        }
        assert!(today.sun.is_some() != today.cycle.is_some(), "{preset}");
        assert!(today.strength <= sky_light::environment::STRENGTH_MAX);
    }
}

#[test]
fn a_standing_sun_is_where_the_game_puts_it() {
    let sky = Sky::default();
    let [yaw, pitch] = sky.today().sun.expect("it stands");
    let theirs = sky_light::sun::to_sun(yaw.to_radians(), pitch.to_radians());
    assert!(apart(theirs, sky.day.sun(13.0)) < 0.05);
}

#[test]
fn an_author_is_told_what_is_not_drawn() {
    let parts = |sky: &Sky| sky.shows().iter().map(|r| r.part).collect::<Vec<_>>();
    let mut sky = Sky::default();
    assert_eq!(parts(&sky), ["day", "sun", "gradient", "light", "stars", "clouds", "wind"]);
    sky.layers[0].hidden = true;
    sky.weather.snow.amount = keyed(&[(1.0, 0.0), (5.0, 0.4)]);
    assert_eq!(parts(&sky), ["day", "sun", "gradient", "light", "clouds", "snow", "wind", "keys"]);
    // A row says what is missing unless nothing is.
    assert!(ROWS.iter().all(|r| (r.shows == Shows::Yes) == r.needs.is_empty() && !r.how.is_empty()));
    let mut names: Vec<_> = ROWS.iter().map(|r| r.part).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), ROWS.len());
    let mut one = Sky { layers: vec![Layer::new("a", Kind::Stars(Stars::default()))], ..Sky::default() };
    one.weather.lightning.often = keyed(&[(1.0, 0.0), (5.0, 0.4)]);
    let shows = |part: &str| one.shows().iter().find(|r| r.part == part).map(|r| r.shows);
    assert_eq!(["stars", "lightning"].map(shows), [Some(Shows::Partly), Some(Shows::No)]);
}
