//! The ready-made looks: every part is there by its name, and each is a
//! picture of its own.

use crate::fogs::{self, Ground};
use crate::looks::{self, LOOKS};
use crate::{Kind, Layer, Sky, presets};

const GROUND: Ground = Ground { low: -2.0, high: 6.0 };

#[test]
fn every_look_is_made_of_parts_that_are_there() {
    for look in &LOOKS {
        assert!(presets::named(look.sky).is_some(), "{}: no sky {}", look.name, look.sky);
        assert!(look.mist.is_none_or(|name| fogs::NAMES.contains(&name)), "{}", look.name);
        assert_eq!(look.mist(&GROUND).expect(look.name).is_some(), look.mist.is_some(), "{}", look.name);
        let sky = look.sky();
        sky.at(sky.day.hour(0.0), 0.0, None).unwrap_or_else(|e| panic!("{}: {e}", look.name));
        assert_eq!(sky.fog.len(), 1, "{} says what its air is", look.name);
        assert!(sky.depth(sky.day.hour(0.0)).is_some(), "{} has clouds, and they have depth", look.name);
    }
    assert!(looks::named("soup").is_none());
}

#[test]
fn a_look_with_mist_uses_the_fog_presets_air_and_mist() {
    let mut look = *looks::named("golden dusk").expect("the look");
    look.mist = Some("marsh");
    let (sky, evening) = (look.sky(), presets::named("golden evening").expect("the sky"));
    assert_eq!((&sky.layers, &sky.backdrop, &sky.day), (&evening.layers, &evening.backdrop, &evening.day));
    assert_eq!(sky.fog, [fogs::air("marsh").expect("the air")]);
    assert_eq!(look.mist(&GROUND), fogs::mist("marsh", &GROUND).map(Some));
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

/// A file that has its clouds twice, painted and hidden beside the text of a
/// layer with depth, is read as one with the painted ones.
#[test]
fn a_file_with_two_sets_of_clouds_has_one() {
    const DEPTH: &str = "fields:\n  coverage: 0.5\n  altitude: 300.0\n";
    let read = |sky: &Sky| {
        let mut file = serde_json::to_value(sky).expect("JSON");
        assert!(file.get("depth").is_none(), "a sky is not written with two");
        file["depth"] = DEPTH.into();
        serde_json::from_value::<Sky>(file).expect("read")
    };
    let sky = looks::named("clear noon").expect("the look").sky();
    let clouds = |sky: &Sky, hidden: bool| {
        let mut sky = sky.clone();
        sky.layers.iter_mut().filter(|l| matches!(l.kind, Kind::Clouds(_))).for_each(|l| l.hidden = hidden);
        sky
    };
    assert_eq!(read(&clouds(&sky, true)), clouds(&sky, false), "the hidden ones are shown again");
    assert_eq!(read(&sky), sky);
    // One with none painted has them painted from here on.
    let bare = Sky { layers: sky.layers.iter().filter(|l| !matches!(l.kind, Kind::Clouds(_))).cloned().collect(), ..sky };
    let now = read(&bare);
    let Some(Layer { kind: Kind::Clouds(had), hidden: false, .. }) = now.layers.last() else { panic!("no clouds") };
    assert_eq!((had.cover.at(0.0), had.height.at(0.0)), (0.5, 300.0));
}
