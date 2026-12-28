//! A level made up here, with two of one base in it. No disc.

use structure_pack::{Kind as Built, State, Style, Volume};

use super::*;
use crate::template::Mode;

fn recipe() -> Recipe {
    Recipe {
        key: "base".into(),
        name: "Base".into(),
        part_of: None,
        level: "coagulation".into(),
        bsp: 0,
        style: Style::Human,
        kind: Built::Tower,
        state: State::Proposed,
        ground: 2.0,
        front: 90.0,
        keep_ground: false,
        placements: None,
        cut: vec![Volume::Rooms { rooms: vec![0] }],
        leave: Default::default(),
        tags: Vec::new(),
        capped: false,
        close: Vec::new(),
        note: String::new(),
    }
}

const HOME: Stand = Stand { at: [60.0, -40.0, 2.0], turn: 90.0 };
/// The other one, half round.
const AWAY: Stand = Stand { at: [-50.0, 45.0, 2.0], turn: 270.0 };

fn base() -> Base {
    Base { recipe: recipe(), home: HOME, bounds: [[-8.0, -6.0, 0.0], [8.0, 6.0, 5.0]], rims: Vec::new() }
}

/// What a base has in it, in its own axes.
fn furnish(source: &mut Source, stand: &Stand, team: i64) {
    let flag = |kind, at| Flag { kind, at: stand.point(at), facing: 0.0, team: Some(team), hill: None, rules: None };
    source.flags.push(flag(FlagKind::CtfFlagSpawn, [0.0, 0.0, 3.0]));
    source.flags.push(flag(FlagKind::CtfFlagReturn, [0.0, 1.0, 3.0]));
    for (tag, at) in [
        ("itmc:arms\\rifle", [4.0, 2.0, 3.0]),
        ("itmc:arms\\sword", [-5.0, 3.0, 1.0]),
        ("vehc:cars\\jeep", [6.0, -4.0, 0.2]),
    ] {
        source.items.push(Item { tag: tag.into(), at: stand.point(at), facing: 0.0, respawn: None, games: Some([2, 1, 0, 0]) });
    }
    source.spawns.push(Spawn { at: stand.point([2.0, 0.0, 1.5]), facing: 0.0, team: Some(team) });
}

fn source() -> Source {
    let mut out = Source::default();
    furnish(&mut out, &HOME, 0);
    furnish(&mut out, &AWAY, 1);
    // On a hill between them.
    out.items.push(Item { tag: "itmc:arms\\rifle".into(), at: [0.0, 0.0, 19.0], facing: 0.0, respawn: Some(60), games: None });
    out
}

fn ground() -> Template {
    let mut t = Template::named(crate::FIRST).unwrap();
    t.multiplayer.modes = vec![Mode::Slayer, Mode::Ctf];
    t
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 0.01)
}

#[test]
fn the_other_base_is_found_by_what_lies_in_it() {
    let stands = base().stands(&marks(&source()));
    assert_eq!(stands.len(), 2, "{stands:?}");
    assert_eq!(stands[0], HOME);
    assert!(near(stands[1].at, AWAY.at), "{stands:?}");
    assert_eq!(stands[1].turn, AWAY.turn);
}

#[test]
fn a_level_with_one_base_has_one() {
    let mut one = Source::default();
    furnish(&mut one, &HOME, 0);
    assert_eq!(base().stands(&marks(&one)), vec![HOME]);
}

#[test]
fn what_was_in_a_base_keeps_its_height_and_the_rest_stands_on_the_ground() {
    let out = lay(&ground(), &source(), &[base()]).unwrap();
    assert_eq!(out.structures.placed.len(), 2);
    let mp = &out.template.multiplayer;
    assert_eq!((mp.spawns.len(), mp.flags.len(), mp.items.len()), (2, 4, 7));
    // The rifle, three over the base's foot; the ground is at that height.
    assert!((mp.items[0].at[2] - 3.0).abs() < 0.05, "{:?}", mp.items[0]);
    assert_eq!(mp.items[6].at, [0.0, 0.0, OVER]);
    assert_eq!(mp.items[0].games, Some([2, 1, 0, 0]), "in the games it was in");
    assert_eq!(mp.modes, [Mode::Slayer, Mode::Ctf]);
    let sheet = &out.template.land.as_ref().unwrap().sheet;
    let made = sheet.make().unwrap();
    for stand in [HOME, AWAY] {
        assert!((height(&made, stand.at).unwrap() - 2.0).abs() < 0.05);
    }
    assert_eq!(out.notes[0], "brought 2 structures, 2 starts, 4 goals, 7 weapons and vehicles");
}

#[test]
fn a_game_type_the_level_has_nothing_for_is_dropped_and_said() {
    let mut t = ground();
    t.multiplayer.modes.push(Mode::Oddball);
    let out = lay(&t, &source(), &[base()]).unwrap();
    assert_eq!(out.template.multiplayer.modes, [Mode::Slayer, Mode::Ctf]);
    assert!(out.notes.iter().any(|n| n.contains("oddball")), "{:?}", out.notes);
}

#[test]
fn it_is_off_with_its_reason() {
    let none = Index::default();
    let why = |t: &str, kind, pack| off(&Template::named(t).unwrap(), kind, "Coagulation", pack);
    assert!(why(crate::FIRST, Kind::Campaign, Some(&none)).unwrap().contains("campaign"));
    assert!(why("courtyard", Kind::Multiplayer, Some(&none)).unwrap().contains("Start from Ground"));
    assert!(why(crate::FIRST, Kind::Multiplayer, None).unwrap().contains("no structures yet"));
    assert_eq!(why(crate::FIRST, Kind::Multiplayer, Some(&none)).unwrap(), "Your structures have none from Coagulation");
    let lacks = |t: &str, kind, pack| lacks_pack(&Template::named(t).unwrap(), kind, pack);
    assert!(lacks(crate::FIRST, Kind::Multiplayer, None) && lacks(crate::FIRST, Kind::Multiplayer, Some(&none)));
    assert!(!lacks(crate::FIRST, Kind::Campaign, None) && !lacks("courtyard", Kind::Multiplayer, None));
}

#[test]
fn a_flag_type_is_the_kind_that_has_it() {
    assert_eq!(flag_kind(0), Some((FlagKind::CtfFlagSpawn, None)));
    assert_eq!(flag_kind(10), Some((FlagKind::Territory, None)));
    assert_eq!(flag_kind(13), Some((FlagKind::HillCorner, Some(2))));
    assert_eq!([5, 7, 8, 9, 19, -1].map(flag_kind), [None; 6]);
}

#[test]
fn a_starter_without_the_new_words_reads_and_writes_as_before() {
    let t = Template::named(crate::FIRST).unwrap();
    let text = serde_json::to_string(&t.multiplayer).unwrap();
    assert!(!text.contains("games") && !text.contains("rules"));
}
