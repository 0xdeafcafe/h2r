//! The flocks of an invented level: put down, changed, kept in the package
//! and put into a play copy. No game data.
use ::content::creatures_doc::{self, CreaturesDoc};
use scenario_edit::fixture;

use super::super::Action;
use super::super::changes_rows::RowKey;
use super::super::level_file::tests::{Temp, said};
use super::*;

/// The invented level's one creature.
const DEER: &str = r"crea:objects\test\kit";

fn open(name: &str) -> (Temp, App) {
    let t = Temp::with(name, &fixture::fixture_with_spare(*b"crea"));
    let mut app = t.open();
    app.dispatch(Action::SetAllowGrowth(true));
    app.sync_tags();
    (t, app)
}

/// An invented level of one creature in the layout of a retail map, which a
/// build over a play copy takes apart. The fixture's own is not that.
fn retail_map() -> Vec<u8> {
    use ::map::build::{Block, TagPayload, TagSet};
    use ::map::{CacheType, FourCC};
    let mut set = TagSet::new(CacheType::Multiplayer, "example", r"levels\test\example\example");
    // The first string of a map is the empty one.
    set.strings.push(Some(String::new()));
    let mut add = |group: &[u8; 4], name: &str, size: usize| {
        set.add_group(FourCC(*group), None, None);
        set.add_tag(FourCC(*group), name, TagPayload::Built(Block::zeroed(size))).unwrap()
    };
    let globals = add(b"matg", r"globals\globals", 0x40);
    let scenario = add(b"scnr", r"levels\test\example\example", 0x3e0);
    add(b"crea", r"objects\test\kit", 0x180);
    set.globals = globals;
    set.scenario = scenario;
    set.build().unwrap().0
}

fn ground(x: f32) -> Frame {
    Frame { origin: [x, 0.0, 0.0], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], size: [12.0, 10.0, 2.0] }
}

fn put(app: &mut App, x: f32) -> usize {
    match app.creature_apply(CreatureAction::Add { name: None, area: ground(x) }) {
        Ok(Some(Pick::Flock(n))) => n,
        other => panic!("{other:?}"),
    }
}

fn change(app: &mut App, change: Change) {
    app.creature_apply(CreatureAction::Change { flock: 0, change, drag: false }).unwrap();
}

#[test]
fn a_flock_is_put_down_with_its_area_and_undone_whole() {
    let (_t, mut app) = open("creatures-put");
    let volumes = |app: &App| app.session.volumes().unwrap().triggers.len();
    let before = volumes(&app);
    app.creature_apply(CreatureAction::Hold { creature: None, manner: Manner::from_id("birds") }).unwrap();
    assert_eq!(put(&mut app, 0.0), 0);
    let f = app.session.flocks()[0].clone();
    assert_eq!((f.creature.as_str(), f.name.as_str()), (DEER, "kit_0"));
    assert_eq!(f.manner().map(|m| m.id), Some("birds"));
    assert_eq!(volumes(&app), before + 1);
    let area = flock_frame(&app.session, 0).unwrap();
    assert_eq!(area.size[..2], [12.0, 10.0]);
    assert!(area.size[2] >= TALL[1], "it has room above the ground");
    let s = f.sources[0];
    assert!((0..2).all(|k| s.at[k] - s.radius >= area.origin[k] && s.at[k] + s.radius <= area.origin[k] + area.size[k]), "{s:?}");
    assert_eq!(app.desk().creature_selected(), Some(Pick::Flock(0)));
    assert!(f.faults(volumes(&app)).is_empty(), "{:?}", f.faults(volumes(&app)));

    app.dispatch(Action::Undo);
    assert!(app.session.flocks().is_empty());
    assert_eq!(volumes(&app), before);
    assert_eq!(app.desk().creature_selected(), None);
}

#[test]
fn what_passes_through_is_given_an_end() {
    let (_t, mut app) = open("creatures-passing");
    app.creature_apply(CreatureAction::Hold { creature: None, manner: Manner::from_id("passing") }).unwrap();
    put(&mut app, 0.0);
    let f = &app.session.flocks()[0];
    assert_eq!((f.sources.len(), f.sinks.len()), (1, 1));
    assert!(f.sinks[0].at[0] > f.sources[0].at[0] && f.sources[0].yaw == 0.0, "it faces its end");
}

#[test]
fn a_drag_of_a_number_is_one_step() {
    let (_t, mut app) = open("creatures-drag");
    put(&mut app, 0.0);
    let was = app.session.flocks().to_vec();
    for v in [0.2, 0.4, 0.6] {
        app.creature_apply(CreatureAction::Change { flock: 0, change: Change::Number(N::Wander, v), drag: true }).unwrap();
    }
    assert!(app.creatures.in_gesture());
    app.creature_apply(CreatureAction::EndGesture).unwrap();
    assert_eq!(app.session.flocks()[0].numbers[N::Wander], 0.6);
    app.dispatch(Action::Undo);
    assert_eq!(app.session.flocks(), was);
}

#[test]
fn places_come_and_go_and_a_copy_stands_beside() {
    let (_t, mut app) = open("creatures-places");
    put(&mut app, 0.0);
    let made = app.creature_apply(CreatureAction::AddSink { flock: 0, sink: Sink { at: [3.0; 3], radius: 1.0 } });
    assert_eq!(made, Ok(Some(Pick::Sink(0, 0))));
    assert!(app.session.flocks()[0].has(Rule::Sink), "an end is made for");
    app.creature_apply(CreatureAction::Remove(Pick::Sink(0, 0))).unwrap();
    assert_eq!(app.creatures.selected, Some(Pick::Flock(0)));
    assert!(app.session.flocks()[0].sinks.is_empty());

    assert_eq!(app.creature_apply(CreatureAction::Copy(0)), Ok(Some(Pick::Flock(1))));
    let [a, b] = app.session.flocks() else { panic!("two flocks") };
    assert!(b.area != a.area && b.name != a.name && b.numbers == a.numbers);
    let [a, b] = [0, 1].map(|n| flock_frame(&app.session, n).unwrap());
    assert!(b.origin[0] > a.origin[0] + a.size[0], "it stands clear of the first");
    let no = app.creature_apply(CreatureAction::Remove(Pick::Flock(7)));
    assert!(matches!(no, Err(Refusal::Params(_))), "{no:?}");
}

#[test]
fn flocks_are_saved_in_the_package_and_open_again() {
    let (t, mut app) = open("creatures-round");
    put(&mut app, 0.0);
    change(&mut app, Change::Name("herd".into()));
    app.dispatch(Action::Save);
    assert!(said(&app).contains("1 flock in mine"), "{}", said(&app));
    assert!(!app.is_dirty());
    let file = t.package("mine").join(creatures_doc::file("example"));
    let doc = CreaturesDoc::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(doc.flocks, app.session.flocks());

    let mut again = t.open();
    assert_eq!(again.session.flocks(), app.session.flocks());
    assert_eq!(flock_frame(&again.session, 0), flock_frame(&app.session, 0), "its area is the level's");
    assert_eq!(again.level_file.creatures.package.as_deref(), Some("mine"));
    assert!(!again.is_dirty(), "what was opened is saved");

    // With its own flocks again there is no document.
    again.creature_apply(CreatureAction::Remove(Pick::Flock(0))).unwrap();
    again.dispatch(Action::Save);
    assert!(!again.is_dirty(), "{}", said(&again));
    assert!(!file.exists());
}

#[test]
fn flocks_are_saved_in_the_package_they_were_moved_to() {
    let (t, mut app) = open("creatures-moved");
    t.package("other");
    app.packages_changed();
    put(&mut app, 0.0);
    app.dispatch(Action::Save);
    let row = RowKey::Item(creatures_doc::file("example"));
    let moved = app.move_rows("mine", "other", std::slice::from_ref(&row)).unwrap();
    assert_eq!((moved.rows, moved.left.len()), (1, 0), "{moved:?}");
    change(&mut app, Change::Name("herd".into()));
    app.dispatch(Action::Save);
    assert!(said(&app).contains("1 flock in other"), "{}", said(&app));
    assert!(!app.package_rows("mine").items.iter().any(|i| i.key == row), "they have one home");
    assert_eq!(t.open().session.flocks(), app.session.flocks());

    assert_eq!(app.revert_rows("other", &[row]).unwrap(), 1);
    assert!(t.open().session.flocks().is_empty());
}

#[test]
fn a_creatures_document_that_does_not_open_is_left_alone() {
    let (t, mut app) = open("creatures-unread");
    put(&mut app, 0.0);
    app.dispatch(Action::Save);
    let file = t.package("mine").join(creatures_doc::file("example"));
    let newer = std::fs::read_to_string(&file).unwrap().replacen("version = 1", "version = 99", 1);
    std::fs::write(&file, &newer).unwrap();

    let mut again = t.open();
    assert!(again.session.flocks().is_empty());
    again.dispatch(Action::SetAllowGrowth(true));
    let no = again.creature_apply(CreatureAction::Add { name: None, area: ground(0.0) }).unwrap_err();
    assert!(no.message().contains("did not open"), "{no:?}");
    again.dispatch(Action::Save);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), newer);
}

#[test]
fn a_play_copy_has_the_flocks() {
    let t = Temp::with("creatures-play", &retail_map());
    let mut app = t.open();
    app.dispatch(Action::SetAllowGrowth(true));
    app.sync_tags();
    app.creatures_copied();
    assert!(!app.play_creatures_changed());
    put(&mut app, 0.0);
    assert!(app.play_creatures_changed());

    let copy = t.data().join("example.map");
    let scenario = app.session.scenario().unwrap();
    scenario_edit::save::PreviewSnapshot::new(scenario).write_like(app.session.source().unwrap(), &copy, None).unwrap();
    let said = app.brought_into(&copy, "example").unwrap();
    assert_eq!(said.as_deref(), Some("1 flock is in the play copy"));
    let mut map = map::Map::open(&copy).unwrap();
    let there = scenario_edit::Scenario::read(&mut map).unwrap();
    let [flock] = there.flocks() else { panic!("one flock") };
    assert_eq!((&flock.creature, &flock.sources, flock.area), {
        let own = &app.session.flocks()[0];
        (&own.creature, &own.sources, own.area)
    });
    app.creatures_copied();
    assert!(!app.play_creatures_changed());
}

#[test]
fn the_preview_stands_still_until_the_tool_is_in_hand() {
    use std::time::{Duration, Instant};
    let (_t, mut app) = open("creatures-preview");
    put(&mut app, 0.0);
    let start = Instant::now();
    let at = |s: f32| start + Duration::from_secs_f32(s);
    assert!(!app.creatures_go(at(0.0)), "nothing moves");
    let stood = app.creatures.life.shown().clone();
    assert!(!stood.is_empty() && stood.iter().all(|s| s.flock == 0 && s.tag.is_some()));
    let serial = app.creatures.life.serial();
    app.creatures_go(at(1.0));
    assert_eq!((app.creatures.life.shown(), app.creatures.life.serial()), (&stood, serial));

    app.creatures.on = true;
    app.creatures_go(at(1.1));
    assert!(app.creatures_go(at(1.2)));
    assert_ne!(app.creatures.life.shown(), &stood);
    assert!(app.creatures.life.serial() > serial);

    // A flock that changes goes on from where it was.
    let count = app.creatures.life.count(0);
    change(&mut app, Change::Number(N::Wander, 1.0));
    app.creatures_go(at(1.2));
    assert_eq!(app.creatures.life.count(0), count);
    app.creature_apply(CreatureAction::Remove(Pick::Flock(0))).unwrap();
    app.creatures_go(at(1.3));
    assert!(app.creatures.life.shown().is_empty());
}

#[test]
fn a_creature_of_no_map_is_refused() {
    let (_t, mut app) = open("creatures-refused");
    for id in ["deer", "weap:objects\\test\\kit", "crea:"] {
        let no = app.creature_apply(CreatureAction::Hold { creature: Some(id.into()), manner: None });
        assert!(matches!(no, Err(Refusal::Params(_))), "{id}: {no:?}");
    }
    let no = app.creature_apply(CreatureAction::Hold { creature: Some(r"crea:a\b".into()), manner: None });
    let Err(Refusal::Refused(why)) = no else { panic!("{no:?}") };
    // With no tag library it may be in another level: the way there is said.
    assert!(why.contains("set up the tag library"), "{why}");
    assert_eq!(plain(r"objects\red_deer"), "Red deer");
}
