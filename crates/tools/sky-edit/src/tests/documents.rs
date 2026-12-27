//! The document and its edits.

use super::keyed;
use crate::{
    Backdrop, Clock, Clouds, Cut, Day, Dial, Fog, Kind, Layer, Lit, Op, Path, Picture, Piece, Sky, Stars, Sun,
    Weather, Wind, Worth, presets,
};

fn dial(sky: &Sky, name: &str, hour: f32) -> Dial {
    sky.dials(hour).into_iter().find(|d| d.name == name).unwrap_or_else(|| panic!("no dial {name}"))
}

#[test]
fn every_edit_is_undone_by_what_it_gives() {
    let ship = Piece::new(Cut::Own { mesh: "ship".into() }, [400.0, 0.0, 90.0]);
    let ops = [
        Op::Day { day: Day { clock: Clock::Still { hour: 6.5 }, path: Path::Fixed { azimuth: 20.0, up: 10.0 } } },
        Op::Sun { sun: Sun { strength: 1.4.into(), ..Sun::default() } },
        Op::Backdrop { backdrop: Backdrop::Picture(Picture::new("mine")) },
        Op::Horizon { on: false },
        Op::Turn { degrees: 70.0 },
        Op::Follows { by: 0.98 },
        Op::Light { light: Lit { above: Some([0.2; 3].into()), ..Lit::default() } },
        Op::Weather { weather: Weather::default() },
        Op::Wind { wind: Wind { speed: 4.0.into(), ..Wind::default() } },
        Op::PutLayer { layer: Layer::new("ship", Kind::Piece(ship)), at: Some(0) },
        Op::Number { name: "ship.heading".into(), value: keyed(&[(6.0, 10.0), (12.0, 40.0)]) },
        Op::PutLayer {
            layer: Layer::new("clouds", Kind::Clouds(Clouds { size: 90.0, ..Clouds::default() })),
            at: None,
        },
        Op::PutFog { fog: Fog::everywhere("mist", 5.0, 60.0, 0.8), at: None },
        Op::Order { id: "clouds".into(), to: 0 },
        Op::Number { name: "mist.starts".into(), value: keyed(&[(6.0, 5.0), (12.0, 40.0)]) },
        Op::Colour { name: "clouds.tint".into(), value: [1.0, 0.8, 0.7].into() },
        Op::Remove { id: "stars".into() },
        Op::Remove { id: "mist".into() },
    ];
    let mut sky = Sky::default();
    let start = sky.clone();
    let mut undo = Vec::new();
    for op in &ops {
        let (before, text) = (sky.clone(), serde_json::to_string(op).expect("json"));
        assert_eq!(&serde_json::from_str::<Op>(&text).expect("read"), op, "{text}");
        let back = sky.apply(op).unwrap_or_else(|e| panic!("{op:?}: {e}"));
        let after = sky.clone();
        let again = sky.apply(&back).expect("undo");
        assert_eq!(sky, before, "undoing {op:?}");
        sky.apply(&again).expect("redo");
        assert_eq!(sky, after, "redoing {op:?}");
        undo.push(back);
    }
    for op in undo.iter().rev() {
        sky.apply(op).expect("undo");
    }
    assert_eq!(sky, start);
}

#[test]
fn a_refused_edit_changes_nothing() {
    let mut sky = Sky::default();
    let start = sky.clone();
    let stars = |id: &str| Layer::new(id, Kind::Stars(Stars::default()));
    for op in [
        Op::PutLayer { layer: stars("sun"), at: None },
        Op::PutLayer { layer: stars("no spaces"), at: None },
        Op::PutFog { fog: Fog::everywhere("clouds", 1.0, 2.0, 0.5), at: None },
        Op::Remove { id: "nothing".into() },
        Op::Number { name: "clouds.cover".into(), value: 1.2.into() },
        Op::Number { name: "clouds.cover".into(), value: keyed(&[(6.0, 0.5), (30.0, 0.6)]) },
        Op::Number { name: "clouds.colour".into(), value: 1.0.into() },
        Op::Number { name: "sun.colour".into(), value: 1.0.into() },
        Op::Number { name: "sun.strength".into(), value: f32::NAN.into() },
        Op::Backdrop { backdrop: Backdrop::Picture(Picture::new(" ")) },
        Op::Day { day: Day { path: Path::Arc { noon: 0.0, high: 85.0, rise: 11.0 }, ..Day::default() } },
    ] {
        assert!(sky.apply(&op).is_err(), "{op:?}");
        assert_eq!(sky, start, "{op:?}");
    }
}

#[test]
fn every_dial_can_be_read_and_set_by_its_name() {
    for (preset, sky) in presets::all() {
        let dials = sky.dials(12.0);
        let mut names: Vec<_> = dials.iter().map(|d| d.name.clone()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), dials.len(), "two dials of {preset} have one name");
        for d in dials {
            let op = match d.worth {
                Worth::Number { value, range, .. } => {
                    assert!(value >= range[0] && value <= range[1], "{preset}: {} is {value}", d.name);
                    Op::Number { name: d.name.clone(), value: range[1].into() }
                }
                Worth::Colour(_) => Op::Colour { name: d.name.clone(), value: [0.25; 3].into() },
            };
            let mut changed = sky.clone();
            changed.apply(&op).unwrap_or_else(|e| panic!("{preset}: {e}"));
            match (dial(&changed, &d.name, 3.0).worth, op) {
                (Worth::Number { value, .. }, Op::Number { value: want, .. }) => assert_eq!(value, want.at(0.0)),
                (Worth::Colour(c), _) => assert_eq!(c, [0.25; 3]),
                other => panic!("{other:?}"),
            }
        }
    }
}

#[test]
fn a_keyed_number_goes_over_midnight_without_a_jump() {
    let mut sky = Sky::default();
    let cover = keyed(&[(6.0, 0.2), (18.0, 0.8)]);
    sky.apply(&Op::Number { name: "clouds.cover".into(), value: cover }).expect("keyed");
    let at = |hour: f32| match dial(&sky, "clouds.cover", hour).worth {
        Worth::Number { value, .. } => value,
        Worth::Colour(_) => panic!("a number"),
    };
    assert_eq!(dial(&sky, "clouds.cover", 0.0).keys, [6.0, 18.0]);
    assert!((at(12.0) - 0.5).abs() < 1e-3);
    // From the evening's key on to the next morning's.
    assert!((at(0.0) - 0.5).abs() < 1e-3, "{}", at(0.0));
    assert!((at(24.0) - at(0.0)).abs() < 1e-3);
    assert!((at(21.0) - 0.65).abs() < 1e-3, "{}", at(21.0));
}

#[test]
fn every_preset_is_a_sound_document_and_reads_back() {
    for (name, sky) in presets::all() {
        sky.check().unwrap_or_else(|e| panic!("{name}: {e}"));
        let text = serde_json::to_string(&sky).expect("json");
        assert_eq!(serde_json::from_str::<Sky>(&text).expect("read"), sky, "{name}");
    }
    assert!(presets::named("storm").is_some() && presets::named("nothing").is_none());
    // What is left out of a file has its own default.
    assert_eq!(serde_json::from_str::<Sky>("{}").expect("read"), Sky::default());
}

#[test]
fn a_dial_with_keys_takes_a_value_at_an_hour_and_one_without_takes_it_all_day() {
    let mut sky = Sky::default();
    let worth = |value| Worth::Number { value, range: [0.0; 2], unit: "" };
    let is = |sky: &Sky, hour| match dial(sky, "sun.strength", hour).worth {
        Worth::Number { value, .. } => value,
        Worth::Colour(_) => panic!("it is a number"),
    };
    let op = sky.turn_dial("sun.strength", 6.0, worth(0.5)).unwrap();
    sky.apply(&op).unwrap();
    assert_eq!((is(&sky, 6.0), is(&sky, 18.0)), (0.5, 0.5));
    let op = sky.flip_key("sun.strength", 6.0).unwrap();
    sky.apply(&op).unwrap();
    // The same key, though the hour is not quite its own.
    let op = sky.turn_dial("sun.strength", 6.01, worth(0.2)).unwrap();
    sky.apply(&op).unwrap();
    let op = sky.turn_dial("sun.strength", 18.0, worth(1.0)).unwrap();
    sky.apply(&op).unwrap();
    assert_eq!(dial(&sky, "sun.strength", 0.0).keys, [6.0, 18.0]);
    assert_eq!((is(&sky, 6.0), is(&sky, 18.0)), (0.2, 1.0));
    // Midnight is half way to the next day's first key, and a key there
    // changes nothing.
    let was = is(&sky, 0.0);
    let op = sky.flip_key("sun.strength", 0.0).unwrap();
    sky.apply(&op).unwrap();
    assert_eq!((dial(&sky, "sun.strength", 0.0).keys.len(), is(&sky, 0.0)), (3, was));
    for hour in [0.0, 6.0, 18.0] {
        let op = sky.flip_key("sun.strength", hour).unwrap();
        sky.apply(&op).unwrap();
    }
    assert!(dial(&sky, "sun.strength", 0.0).keys.is_empty(), "without its last it is the same all day");
    assert_eq!(is(&sky, 3.0), 1.0);
    assert!(sky.turn_dial("sun.strength", 0.0, Worth::Colour([0.0; 3])).is_err());
    assert!(sky.flip_key("sun.warmth", 0.0).is_err());
}
