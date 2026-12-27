//! The ready-made looks: every part is there by its name, and each is a
//! picture of its own.

use crate::fogs::{self, Ground};
use crate::looks::{self, LOOKS};
use crate::{Kind, presets};

const GROUND: Ground = Ground { low: -2.0, high: 6.0 };

fn painted_shown(sky: &crate::Sky) -> bool {
    sky.layers.iter().any(|l| matches!(l.kind, Kind::Clouds(_)) && !l.hidden)
}

#[test]
fn every_look_is_made_of_parts_that_are_there() {
    for look in &LOOKS {
        assert!(presets::named(look.sky).is_some(), "{}: no sky {}", look.name, look.sky);
        assert!(look.mist.is_none_or(|name| fogs::NAMES.contains(&name)), "{}", look.name);
        assert_eq!(look.mist(&GROUND).expect(look.name).is_some(), look.mist.is_some(), "{}", look.name);
        for depth in [false, true] {
            let sky = look.sky(depth);
            sky.at(sky.day.hour(0.0), 0.0, None).unwrap_or_else(|e| panic!("{}: {e}", look.name));
            assert_eq!(sky.fog.len(), 1, "{} says what its air is", look.name);
        }
        assert!(painted_shown(&look.sky(false)), "{} has cloud with none of depth", look.name);
    }
    assert!(looks::named("soup").is_none());
}

#[test]
fn a_graveyard_has_the_air_and_the_mist_of_the_fogs_preset_under_a_harvest_moon() {
    let look = looks::named("moonlit graveyard").expect("the look");
    let (sky, harvest) = (look.sky(true), presets::named("harvest moon").expect("the sky"));
    assert_eq!((&sky.layers, &sky.backdrop, &sky.day), (&harvest.layers, &harvest.backdrop, &harvest.day));
    assert_eq!(sky.fog, [fogs::air("graveyard").expect("the air")]);
    assert_eq!(look.mist(&GROUND), fogs::mist("graveyard", &GROUND).map(Some));
}

#[test]
fn painted_clouds_that_stand_in_for_real_ones_are_hidden_with_them() {
    let noon = looks::named("clear noon").expect("the look");
    assert!(painted_shown(&noon.sky(false)) && !painted_shown(&noon.sky(true)));
    let storm = looks::named("storm").expect("the look");
    assert!(painted_shown(&storm.sky(true)), "the grey stays behind the towers");
}

#[test]
fn looks_have_pictures_that_differ() {
    let pictures: Vec<Vec<u8>> = LOOKS.iter().map(|look| look.picture(24, 14).expect(look.name)).collect();
    for (i, a) in pictures.iter().enumerate() {
        assert_eq!(a.len(), 24 * 14 * 4);
        for b in &pictures[..i] {
            let apart: u32 = a.iter().zip(b).map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
            assert!(apart > 24 * 14 * 9, "{} and another are the same", LOOKS[i].name);
        }
    }
}

/// The clouds with depth of a map made here are text in its sky, and a sky with
/// none is written as it was before there were any.
#[test]
fn the_clouds_a_build_lays_are_fields_and_no_more() {
    let sky = looks::named("moonlit graveyard").expect("the look").sky(true);
    let text = serde_json::to_string(&sky).expect("JSON");
    assert!(!text.contains("depth"), "none is not written");
    let with = crate::Sky { depth: "fields:\n  coverage: 0.5\n  wind: [1.0, 2.0]\n".into(), ..sky };
    with.check().expect("two fields");
    let back: crate::Sky = serde_json::from_str(&serde_json::to_string(&with).expect("JSON")).expect("read");
    assert_eq!(back, with);
    for bad in ["coverage: 0.5\n", "fields:\n  coverage: 0.5\ntake: other\n", "take: other\nfields:\n"] {
        assert!(crate::Sky { depth: bad.into(), ..with.clone() }.check().is_err(), "{bad:?}");
    }
}
