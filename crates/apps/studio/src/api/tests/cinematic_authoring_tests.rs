//! Package cinematics through the agent API and the page's commands
//! (docs/apps/studio/cinematics.md, "Package cinematics"): the invented
//! cutscene map, a local package as the edit target and an invented JMA.
//! Each action once, with its undo; a save read back by a fresh window.

use super::*;
use crate::app::CinematicAction;
use crate::app::cinematics::authored::{Edit, Pick};
use crate::app::pending_edits::{Draft, Item, PendingEdit, Scope};

const PACKAGE: &str = "cine-test";

/// The cutscene map open and `cine-test` the edit target: the map's path.
fn author(api: &mut Api, app: &mut App, t: &Temp) -> PathBuf {
    let dir = t.path("cinematics");
    std::fs::create_dir_all(&dir).unwrap();
    let map = crate::app::cinematics::tests::cutscene_source(&dir, true);
    call(api, app, m::PACKAGE_NEW, json!({"id": PACKAGE, "name": "Cine test"}));
    call(api, app, m::PACKAGE_TARGET, json!({"id": PACKAGE}));
    call(api, app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    map
}

/// What a method's example needs: the map and the target, and but for
/// `cine.new` the two-shot `the_arrival`, with a free point `close`, a
/// flag `mark`, a title, or an invented JMA at `$OUT/dolly.jma`.
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp, name: &str) {
    author(api, app, t);
    if name == m::CINE_NEW {
        return;
    }
    call(api, app, m::CINE_NEW, json!({"title": "The arrival", "template": "two-shot"}));
    match name {
        m::CINEMATIC_POINT_REMOVE => {
            call(api, app, m::CINEMATIC_POINT_ADD, json!({"name": "close", "position": [1, 2, 3], "orientation": [0, 0, 0]}));
        }
        m::CINEMATIC_FLAG_SET | m::CINEMATIC_FLAG_REMOVE => {
            call(api, app, m::CINEMATIC_FLAG_ADD, json!({"name": "mark", "position": [4, 0, 0], "facing": [0, 0]}));
        }
        m::CINEMATIC_TITLE_REMOVE => {
            call(api, app, m::CINEMATIC_TITLE_SET, json!({"text": "Chapter one"}));
        }
        m::CINE_SHOT_IMPORT => super::camera_track_tests::jma_file(&t.path("out/dolly.jma"), 31),
        _ => {}
    }
}

/// A test's window: the cutscene map, the target and the two-shot
/// `the_arrival` shown.
fn arrival(tag: &str) -> (Temp, App, Api, PathBuf) {
    let t = Temp::new(tag);
    let mut app = app(&t);
    let mut api = Api::new();
    let map = author(&mut api, &mut app, &t);
    call(&mut api, &mut app, m::CINE_NEW, json!({"title": "The arrival", "template": "two-shot"}));
    (t, app, api, map)
}

fn ticks(api: &mut Api, app: &mut App, name: &str) -> Option<u64> {
    let l = call(api, app, m::CINEMATIC_LIST, json!({}));
    l["cinematics"].as_array()?.iter().find(|r| r["name"] == name)?["ticks"].as_u64()
}

fn authored_rows(app: &App) -> Vec<String> {
    app.pending_edits(Scope::Map)
        .into_iter()
        .filter_map(|r| match r {
            PendingEdit::Draft(Draft { item: Item::Authored { name, .. }, .. }) => Some(name),
            _ => None,
        })
        .collect()
}

fn undo(app: &mut App, redo: bool) {
    app.dispatch(Action::Cinematic(CinematicAction::Undo { redo }));
}

#[test]
fn cine_new_makes_an_unsaved_package_cinematic_and_undoes() {
    let t = Temp::new("cine-new");
    let mut app = app(&t);
    let mut api = Api::new();
    author(&mut api, &mut app, &t);
    let v = call(&mut api, &mut app, m::CINE_NEW, json!({"title": "The arrival", "template": "two-shot"}));
    assert_eq!(v["name"], "the_arrival");
    assert_eq!(v["cinematic"]["saved"], false);
    assert_eq!(v["cinematic"]["shots"].as_array().unwrap().len(), 2);
    // Listed with the map's cutscenes at its length, and shown.
    assert_eq!(ticks(&mut api, &mut app, "the_arrival"), Some(150));
    assert_eq!(app.cinematics.selected.as_deref(), Some("the_arrival"));
    assert!(ticks(&mut api, &mut app, "intro").is_some(), "the map's own stay");
    // The same title again is numbered.
    let again = call(&mut api, &mut app, m::CINE_NEW, json!({"title": "The arrival", "template": "empty"}));
    assert_eq!(again["name"], "the_arrival_2");
    // Each is a row of the one unsaved-edits list.
    assert_eq!(authored_rows(&app), ["the_arrival", "the_arrival_2"]);
    // One undo step each, the page's Undo.
    undo(&mut app, false);
    assert!(app.cinematics.authored.doc("the_arrival_2").is_none());
    undo(&mut app, false);
    assert_eq!(ticks(&mut api, &mut app, "the_arrival"), None);
    assert!(authored_rows(&app).is_empty());
    undo(&mut app, true);
    assert_eq!(ticks(&mut api, &mut app, "the_arrival"), Some(150));
    // A template not offered, and a map not open, are refused.
    let bad = api.call(&mut app, m::CINE_NEW, json!({"title": "x", "template": "zoom"}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
    let elsewhere = api.call(&mut app, m::CINE_NEW, json!({"title": "x", "map": "elsewhere"}));
    assert_eq!(code_of(elsewhere), code::REFUSED);
}

#[test]
fn camera_points_are_added_and_removed_one_undo_step_each() {
    let (_t, mut app, mut api, _) = arrival("cine-points");
    let v = call(&mut api, &mut app, m::CINEMATIC_POINT_ADD, json!({"name": "close", "position": [1, 2, 3], "orientation": [0.5, 0, 0]}));
    assert_eq!(v["index"], 2);
    // At the World view when no place is given.
    let eye = app.session.camera().eye();
    let v = call(&mut api, &mut app, m::CINEMATIC_POINT_ADD, json!({}));
    assert_eq!(v["cinematic"]["points"][3]["name"], "cam_0");
    assert_eq!(v["cinematic"]["points"][3]["position"], json!(eye));
    // A point a shot cuts to stays.
    let named = api.call(&mut app, m::CINEMATIC_POINT_REMOVE, json!({"name": "a"}));
    assert_eq!(code_of(named), code::REFUSED);
    let v = call(&mut api, &mut app, m::CINEMATIC_POINT_REMOVE, json!({"name": "close"}));
    assert_eq!(v["cinematic"]["points"].as_array().unwrap().len(), 3);
    // cinematic.point.set moves the shown package cinematic's point.
    call(&mut api, &mut app, m::CINEMATIC_POINT_SET, json!({"name": "cam_0", "position": [9, 9, 9]}));
    // cinematic.undo takes back the move, then the removal.
    for _ in 0..2 {
        assert_eq!(call(&mut api, &mut app, m::CINEMATIC_UNDO, json!({}))["changed"], true);
    }
    let doc = app.cinematics.authored.doc("the_arrival").unwrap();
    assert_eq!((doc.points.len(), doc.points[2].name.as_str(), doc.points[3].position), (4, "close", eye));

    // From the page: an add, picked; in World: a drag, one step however
    // many frames it moves.
    let add = Edit::PointAdd { name: Some("page".into()), position: [0.0; 3], orientation: [0.0; 3] };
    app.dispatch(Action::Cinematic(CinematicAction::Author { name: None, edit: add }));
    assert_eq!(app.cinematics.authored.picked, Some(Pick::Point(4)));
    for x in [1.0, 2.0, 3.0] {
        let edit = Edit::PointSet { index: 4, position: Some([x, 0.0, 0.0]), orientation: None };
        app.dispatch(Action::Cinematic(CinematicAction::AuthorDrag(edit)));
    }
    app.dispatch(Action::Cinematic(CinematicAction::AuthorEnd));
    assert_eq!(app.cinematics.authored.doc("the_arrival").unwrap().points[4].position, [3.0, 0.0, 0.0]);
    undo(&mut app, false);
    assert_eq!(app.cinematics.authored.doc("the_arrival").unwrap().points[4].position, [0.0; 3]);
    undo(&mut app, false);
    assert_eq!(app.cinematics.authored.doc("the_arrival").unwrap().points.len(), 4);
}

#[test]
fn cutscene_flags_are_added_moved_and_removed_one_undo_step_each() {
    let (_t, mut app, mut api, _) = arrival("cine-flags");
    let v = call(&mut api, &mut app, m::CINEMATIC_FLAG_ADD, json!({"name": "mark", "position": [4, 0, 0], "facing": [0.5, 0]}));
    assert_eq!(v["index"], 0);
    let v = call(&mut api, &mut app, m::CINEMATIC_FLAG_SET, json!({"name": "mark", "position": [5, 0, 0]}));
    assert_eq!(v["cinematic"]["flags"][0]["position"], json!([5.0, 0.0, 0.0]));
    let l = call(&mut api, &mut app, m::CINEMATIC_LIST, json!({}));
    let row = l["cinematics"].as_array().unwrap().iter().find(|r| r["name"] == "the_arrival").unwrap().clone();
    assert_eq!(row["flags"], json!(["mark"]));
    let v = call(&mut api, &mut app, m::CINEMATIC_FLAG_REMOVE, json!({"name": "mark"}));
    assert!(v["cinematic"]["flags"].as_array().is_none_or(Vec::is_empty));
    let gone = api.call(&mut app, m::CINEMATIC_FLAG_REMOVE, json!({"name": "mark"}));
    assert_eq!(code_of(gone), code::INVALID_PARAMS);
    undo(&mut app, false);
    assert_eq!(app.cinematics.authored.doc("the_arrival").unwrap().flags[0].position, [5.0, 0.0, 0.0]);
    undo(&mut app, false);
    assert_eq!(app.cinematics.authored.doc("the_arrival").unwrap().flags[0].position, [4.0, 0.0, 0.0]);
}

#[test]
fn a_title_is_added_edited_and_removed_one_undo_step_each() {
    let (_t, mut app, mut api, _) = arrival("cine-titles");
    let v = call(&mut api, &mut app, m::CINEMATIC_TITLE_SET, json!({"text": "Chapter one", "tick": 30}));
    assert_eq!((v["index"].clone(), v["cinematic"]["titles"][0]["name"].clone()), (json!(0), json!("title_0")));
    call(&mut api, &mut app, m::CINEMATIC_TITLE_SET, json!({"index": 0, "text": "Chapter 1", "seconds": [1, 3, 1]}));
    let source = app.cinematic_source("the_arrival").unwrap();
    assert!(source.contains("(sleep 30)\n    (cinematic_set_title title_0)"), "{source}");
    let late = api.call(&mut app, m::CINEMATIC_TITLE_SET, json!({"index": 0, "tick": 500}));
    assert_eq!(code_of(late), code::INVALID_PARAMS, "past the cinematic's end");
    call(&mut api, &mut app, m::CINEMATIC_TITLE_REMOVE, json!({"index": 0}));
    assert!(app.cinematics.authored.doc("the_arrival").unwrap().titles.is_empty());
    undo(&mut app, false);
    let title = &app.cinematics.authored.doc("the_arrival").unwrap().titles[0];
    assert_eq!((title.text.as_str(), title.seconds), ("Chapter 1", [1.0, 3.0, 1.0]));
    undo(&mut app, false);
    assert_eq!(app.cinematics.authored.doc("the_arrival").unwrap().titles[0].text, "Chapter one");
}

#[test]
fn a_jma_becomes_a_camera_animation_shot() {
    let (t, mut app, mut api, _) = arrival("cine-jma");
    let file = t.path("out/dolly.jma");
    super::camera_track_tests::jma_file(&file, 31);
    call(&mut api, &mut app, m::CINEMATIC_FLAG_ADD, json!({"name": "mark", "position": [10, 0, 0], "facing": [0, 0]}));
    let v = call(&mut api, &mut app, m::CINE_SHOT_IMPORT, json!({"file": file.display().to_string(), "anchor": "mark"}));
    assert_eq!((v["shot"].clone(), v["ticks"].clone(), v["node"].clone()), (json!(2), json!(31), json!("camera")));
    assert_eq!(v["cinematic"]["shots"][2]["kind"], "animation");
    assert_eq!(ticks(&mut api, &mut app, "the_arrival"), Some(181));
    // The first key (the camera four units straight up) stands on the flag.
    let doc = app.cinematics.authored.doc("the_arrival").unwrap();
    let Some(::workspace::cinematic::Shot::Animation { keys, .. }) = doc.shots.get(2) else { panic!("{:?}", doc.shots) };
    let first = doc.key_placed(&keys[0], Some("mark")).position;
    assert!((first[0] - 10.0).abs() < 1e-3 && (first[2] - 4.0).abs() < 1e-3, "{first:?}");
    // The flag it is anchored at stays.
    let anchored = api.call(&mut app, m::CINEMATIC_FLAG_REMOVE, json!({"name": "mark"}));
    assert_eq!(code_of(anchored), code::REFUSED);
    undo(&mut app, false);
    assert_eq!(ticks(&mut api, &mut app, "the_arrival"), Some(150));
}

#[test]
fn cine_set_retimes_and_adds_shots_in_the_document() {
    let (_t, mut app, mut api, _) = arrival("cine-shots");
    let v = call(&mut api, &mut app, m::CINE_SET, json!({"shot": 1, "ticks": 30}));
    assert_eq!(v["landed"], "document");
    assert_eq!(ticks(&mut api, &mut app, "the_arrival"), Some(105));
    let v = call(&mut api, &mut app, m::CINE_SET, json!({"add_shot": {"after": 1, "point": "a", "ticks": 45}}));
    assert_eq!(v["landed"], "document");
    assert_eq!(ticks(&mut api, &mut app, "the_arrival"), Some(150));
    let v = call(&mut api, &mut app, m::CINE_SET, json!({"travel": {"shot": 2, "ticks": 10}}));
    assert_eq!(v["landed"], "document");
    let doc = app.cinematics.authored.doc("the_arrival").unwrap();
    assert!(matches!(&doc.shots[2], ::workspace::cinematic::Shot::Cut { travel: 10, .. }), "{:?}", doc.shots);
    // A cut style is the shot's travel in the document: ease is half the
    // shot's 30 ticks.
    let v = call(&mut api, &mut app, m::CINE_SET, json!({"style": {"shot": 1, "style": "ease"}}));
    assert_eq!(v["landed"], "document");
    let doc = app.cinematics.authored.doc("the_arrival").unwrap();
    assert!(matches!(&doc.shots[1], ::workspace::cinematic::Shot::Cut { travel: 15, .. }), "{:?}", doc.shots);
    // An edit only a map script has is refused: the document is the source.
    let moved = api.call(&mut app, m::CINE_SET, json!({"move": {"span": [0, 1], "tick": 3}}));
    assert_eq!(code_of(moved), code::REFUSED);
    for _ in 0..4 {
        undo(&mut app, false);
    }
    assert_eq!(ticks(&mut api, &mut app, "the_arrival"), Some(150));
    assert_eq!(app.cinematics.authored.doc("the_arrival").unwrap().shots.len(), 2);
}

#[test]
fn a_saved_cinematic_is_package_source_a_fresh_window_lists() {
    let (t, mut app, mut api, map) = arrival("cine-save");
    call(&mut api, &mut app, m::CINEMATIC_TITLE_SET, json!({"text": "Chapter one"}));
    let v = call(&mut api, &mut app, m::CINE_SAVE, json!({}));
    assert_eq!((v["package"].clone(), v["saved"].clone()), (json!(PACKAGE), json!(true)));
    let source = v["source"].as_str().unwrap().to_owned();
    assert!(source.starts_with("cinematics/") && source.ends_with("/the_arrival.cine.yaml"), "{source}");
    let text = std::fs::read_to_string(t.path(&format!("data/packages/{PACKAGE}/{source}"))).unwrap();
    assert!(text.contains("script: the_arrival") && text.contains("Chapter one"), "{text}");
    let manifest = std::fs::read_to_string(t.path(&format!("data/packages/{PACKAGE}/package.toml"))).unwrap();
    assert!(manifest.contains("kind = \"cinematic\""), "{manifest}");
    assert!(authored_rows(&app).is_empty(), "saved: no row");
    let check = call(&mut api, &mut app, m::PACKAGE_CHECK, json!({"id": PACKAGE}));
    assert!(!check["findings"].to_string().contains(".cine.yaml"), "{check}");

    // A fresh window reads it from the package, at its authored length.
    let mut fresh = App::new();
    fresh.set_data_root(t.path("data"));
    let mut api2 = Api::new();
    call(&mut api2, &mut fresh, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    let l = call(&mut api2, &mut fresh, m::CINEMATIC_LIST, json!({}));
    assert_eq!(l["authored"][0]["saved"], true, "{l}");
    assert_eq!(ticks(&mut api2, &mut fresh, "the_arrival"), Some(150));
    let read = call(&mut api2, &mut fresh, m::CINE_READ, json!({"name": "the_arrival"}));
    assert_eq!(read["authored"]["titles"][0]["text"], "Chapter one");

    // An edit there is a row again, which the list's Save writes.
    call(&mut api2, &mut fresh, m::CINEMATIC_POINT_ADD, json!({"cinematic": "the_arrival", "name": "late"}));
    let rows = fresh.pending_edits(Scope::Map);
    let row = rows
        .iter()
        .find(|r| matches!(r, PendingEdit::Draft(Draft { item: Item::Authored { .. }, .. })))
        .unwrap_or_else(|| panic!("no row in {rows:?}"))
        .clone();
    assert!(row.saves_here());
    assert!(fresh.save_pending(&[row]).is_empty());
    assert!(authored_rows(&fresh).is_empty());
    let text = std::fs::read_to_string(t.path(&format!("data/packages/{PACKAGE}/{source}"))).unwrap();
    assert!(text.contains("name: late"), "{text}");

    // Without an edit target the save goes to Unsorted (`scratch`); nothing asks.
    call(&mut api2, &mut fresh, m::CINEMATIC_POINT_ADD, json!({"cinematic": "the_arrival", "name": "later"}));
    call(&mut api2, &mut fresh, m::PACKAGE_TARGET, json!({"clear": true}));
    let unsorted = call(&mut api2, &mut fresh, m::CINE_SAVE, json!({"name": "the_arrival"}));
    assert_eq!(unsorted["package"], "scratch", "{unsorted}");
    let text = std::fs::read_to_string(t.path(&format!("data/packages/scratch/{source}"))).unwrap();
    assert!(text.contains("name: later"), "{text}");
}
