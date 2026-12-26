//! Placement patches of a package read into the level, on the invented map.
//! No game data.
use ::workspace::patches::Lowered;
use scenario_edit::{Value as Field, fixture};
use serde_json::json;

use super::super::level_file::tests::{Temp, said};
use super::super::{Action, App, lighting, package_doc};
use super::*;

const LAMP: &str = r"ligh:objects\test\spare_kit";

/// The map's scenario, as a patch names it.
fn scnr(app: &App) -> String {
    let s = app.session.scenario().unwrap();
    format!("scnr:{}", s.tags[&s.tag].name.as_ref().unwrap())
}

fn patch(id: &str, tag: &str) -> Patch {
    let line = SetLine::from_json("x", &json!(0)).unwrap();
    let mut p = Patch::set(id, tag, Maps::Names(vec!["example".into()]), line);
    p.set.clear();
    p
}

fn add(id: &str, tag: &str, path: &str) -> Patch {
    let mut p = patch(id, tag);
    p.block.push(BlockLine { path: path.into(), op: RowOp::Add, like: None, index: None, to: None });
    p
}

fn set(id: &str, tag: &str, path: &str, value: Value) -> Patch {
    let mut p = patch(id, tag);
    p.set.push(SetLine::from_json(path, &value).unwrap());
    p
}

/// A light as the Lighting tool wrote one: a palette entry, a row, its
/// place and its cone in degrees.
fn a_light(tag: &str) -> Vec<Patch> {
    vec![
        add("p-0001", tag, LIGHT_PALETTE),
        set("p-0002", tag, "light_fixture_palette[0].light", json!(LAMP)),
        add("p-0003", tag, "light_fixtures"),
        set("p-0004", tag, "light_fixtures[0].palette_index", json!(0)),
        set("p-0005", tag, "light_fixtures[0].position", json!([7.0, 8.0, 9.0])),
        set("p-0006", tag, "light_fixtures[0].field_of_view", json!(45.0)),
    ]
}

/// `t` with `list` in package `id`, and the map open.
fn with_patches(t: &Temp, id: &str, list: &[Patch]) -> App {
    t.package(id);
    package_doc::put_patches(&t.data(), id, list, &Lowered::default()).unwrap();
    t.open()
}

fn a_map_with_a_light_tag(name: &str) -> (Temp, String) {
    let t = Temp::with(name, &fixture::fixture_with_spare(*b"ligh"));
    let tag = scnr(&t.open());
    (t, tag)
}

/// The patches become rows of the level in one undo step, once: Save
/// writes them with the level and takes them out of the package.
#[test]
fn a_packages_light_patches_are_read_into_the_level_once() {
    let (t, tag) = a_map_with_a_light_tag("patches-read");
    let mut app = with_patches(&t, "mine", &a_light(&tag));
    let log = said(&app);
    assert!(log.contains("read 6 placement patches of mine into the level"), "{log}");
    assert!(app.lighting_tool.said.as_deref().is_some_and(|s| s.contains("6 placement patches")));
    let rows = lighting::placed(&app);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].position, [7.0, 8.0, 9.0]);
    assert!((rows[0].cone - 45.0).abs() < 1e-3, "the row stores radians: {}", rows[0].cone);
    assert!(app.is_dirty());

    assert!(app.session.undo());
    assert!(lighting::placed(&app).is_empty());
    assert!(app.session.redo());
    app.dispatch(Action::Save);
    let log = said(&app);
    assert!(log.contains("took 6 placement patches out of mine"), "{log}");
    assert!(app.patches_read("mine").unwrap().is_empty());
    assert!(t.level("mine").exists());

    let again = t.open();
    assert!(!said(&again).contains("placement patches"), "{}", said(&again));
    assert_eq!(lighting::placed(&again), rows);
    assert!(!again.is_dirty());
}

/// A patch changed after the level read it says something the level does
/// not: Save leaves that one in the package.
#[test]
fn a_patch_changed_since_it_was_read_stays() {
    let (t, tag) = a_map_with_a_light_tag("patches-changed");
    let mut app = with_patches(&t, "mine", &a_light(&tag));
    let mut list = app.patches_read("mine").unwrap();
    let place = list.iter_mut().find(|p| p.id == "p-0005").unwrap();
    place.set[0] = SetLine::from_json("light_fixtures[0].position", &json!([1.0, 1.0, 1.0])).unwrap();
    package_doc::put_patches(&t.data(), "mine", &list, &Lowered::default()).unwrap();
    app.packages_changed();
    app.dispatch(Action::Save);
    let left: Vec<String> = app.patches_read("mine").unwrap().into_iter().map(|p| p.id).collect();
    assert_eq!(left, ["p-0005"], "{}", said(&app));
    assert!(said(&app).contains("took 5 placement patches out of mine"), "{}", said(&app));
}

/// Patches of another tag, of another map or turned off are no part of it.
/// A list with a patch that cannot be read keeps every patch, and the log
/// says why; the other lists are read.
#[test]
fn a_list_is_read_whole_or_left_with_the_reason() {
    let (t, tag) = a_map_with_a_light_tag("patches-left");
    let mut off = set("p-0007", &tag, "netgame_flags[0].position", json!([1.0, 1.0, 1.0]));
    off.on = false;
    let mut elsewhere = set("p-0008", &tag, "netgame_flags[0].position", json!([2.0, 2.0, 2.0]));
    elsewhere.maps = Maps::Names(vec!["other".into()]);
    let mut list = a_light(&tag);
    list.extend([off, elsewhere]);
    // The level has one light: this names a second.
    list.push(set("p-0009", &tag, "light_fixtures[1].position", json!([0.0, 0.0, 0.0])));
    list.push(set("p-0010", &tag, "weapons[0].placement.position", json!([5.0, 5.0, 5.0])));

    let app = t.open();
    let read = read(app.session.scenario().unwrap(), "example", &[("mine".to_owned(), list)]);
    assert_eq!(read.left.len(), 1, "{:?}", read.left);
    assert!(read.left[0].contains("p-0009 in mine"), "{:?}", read.left);
    assert_eq!(read.taken, [("mine".to_owned(), vec!["p-0010".to_owned()])]);
    assert_eq!(read.kinds, [BlockKind::Weapons]);
}

/// A patch that names the value it replaces is for a row that holds it.
#[test]
fn a_patch_for_other_content_is_left() {
    let (t, tag) = a_map_with_a_light_tag("patches-guard");
    let app = t.open();
    let s = app.session.scenario().unwrap();
    let Some(Field::Vec3(was)) = s.get(BlockKind::Weapons, 0, "position").ok() else {
        panic!("the invented map has a weapon");
    };
    let line = |from: Value| {
        let mut p = set("p-0001", &tag, "weapons[0].placement.position", json!([5.0, 6.0, 7.0]));
        p.set[0].from = Some(SetLine::from_json("from", &from).unwrap().value);
        vec![("mine".to_owned(), vec![p])]
    };
    let read_one = |from| read(s, "example", &line(from));
    let ok = read_one(json!(was));
    assert_eq!((ok.count(), ok.ops.len(), ok.left.len()), (1, 1, 0), "{:?}", ok.left);
    let other = read_one(json!([0.5, 0.5, 0.5]));
    assert_eq!((other.count(), other.ops.len()), (0, 0));
    assert!(other.left[0].contains("does not hold the value"), "{:?}", other.left);
}
