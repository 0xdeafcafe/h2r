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
    if name == m::CINE_NEW || name == m::CINE_MINE {
        return;
    }
    if name == m::CINE_MOUTH {
        assert_eq!(saying(api, app, t, "Open up"), 4, "the example's clip");
        return;
    }
    if name == m::CINE_FILL {
        call(api, app, m::CINE_NEW, json!({"title": "The arrival", "template": "empty"}));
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

/// `the_arrival`, empty but for miranda, who says the invented sound (52
/// ticks) from tick 30 with the subtitle `words`: the line's id.
fn saying(api: &mut Api, app: &mut App, t: &Temp, words: &str) -> u64 {
    let map = t.path("mouth.map");
    std::fs::write(&map, crate::api::sound::tests::mouth_map()).unwrap();
    call(api, app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    call(api, app, m::CINE_NEW, json!({"title": "The arrival", "template": "empty"}));
    let who = json!({"name": "miranda", "object": "miranda", "position": [0, 0, 0]});
    let what = json!({"kind": "dialogue", "sound": r"objects\test\blaster", "speaker": "miranda", "subtitle": words});
    let changes = json!([{"do": "add_actor", "actor": who}, {"do": "add_clip", "actor": "miranda", "at": 30, "len": 52, "what": what}]);
    let v = call(api, app, m::CINE_EDIT, json!({"changes": changes}));
    v["made"].as_array().unwrap().last().unwrap().as_u64().unwrap()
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

    // Opened again with still no target, it is read from Unsorted.
    let mut third = App::new();
    third.set_data_root(t.path("data"));
    let mut api3 = Api::new();
    call(&mut api3, &mut third, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    let l = call(&mut api3, &mut third, m::CINEMATIC_LIST, json!({}));
    assert_eq!((&l["authored"][0]["name"], &l["authored"][0]["package"]), (&json!("the_arrival"), &json!("scratch")), "{l}");

    // Saving to another package hides none of them.
    call(&mut api3, &mut third, m::PACKAGE_NEW, json!({"id": "cine-other", "name": "Other"}));
    call(&mut api3, &mut third, m::PACKAGE_TARGET, json!({"id": "cine-other"}));
    call(&mut api3, &mut third, m::CINE_NEW, json!({"title": "The return", "template": "two-shot"}));
    call(&mut api3, &mut third, m::CINE_SAVE, json!({"name": "the_return"}));
    call(&mut api3, &mut third, m::PACKAGE_TARGET, json!({"clear": true}));
    let mut fourth = App::new();
    fourth.set_data_root(t.path("data"));
    let mut api4 = Api::new();
    call(&mut api4, &mut fourth, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    let l = call(&mut api4, &mut fourth, m::CINEMATIC_LIST, json!({}));
    let mut held: Vec<_> = l["authored"].as_array().unwrap().iter().map(|a| (a["name"].clone(), a["package"].clone())).collect();
    held.sort_by_key(|(name, _)| name.to_string());
    assert_eq!(held, [(json!("the_arrival"), json!("scratch")), (json!("the_return"), json!("cine-other"))], "{l}");
}

#[test]
fn a_timeline_is_read_and_changed_in_one_undo_step() {
    let (_t, mut app, mut api, _) = arrival("cine-edit");
    let v = call(&mut api, &mut app, m::CINE_TIMELINE, json!({}));
    assert_eq!((v["name"].as_str(), v["ticks"].as_u64()), (Some("the_arrival"), Some(150)));
    let shots = v["timeline"]["main"]["tracks"][0]["clips"].as_array().unwrap().clone();
    assert_eq!(shots.len(), 2, "{v}");
    // Two changes, one step: the line between the shots, and a title.
    let v = call(
        &mut api,
        &mut app,
        m::CINE_EDIT,
        json!({"cinematic": "the_arrival", "changes": [
            {"do": "roll", "left": shots[0]["id"], "right": shots[1]["id"], "to": 90},
            {"do": "add_clip", "name": "lake", "at": 0, "len": 45, "what": {"kind": "title", "title": "lake", "text": "The lake"}},
        ]}),
    );
    // A track for the title and the title.
    assert_eq!(v["made"].as_array().unwrap().len(), 2, "{v}");
    let v = call(&mut api, &mut app, m::CINE_TIMELINE, json!({}));
    let clips = &v["timeline"]["main"]["tracks"][0]["clips"];
    assert_eq!((clips[0]["len"].as_u64(), clips[1]["at"].as_u64(), clips[1]["len"].as_u64()), (Some(90), Some(90), Some(60)));
    // One that can't be made leaves the others out too.
    let e = api.call(
        &mut app,
        m::CINE_EDIT,
        json!({"changes": [{"do": "length", "ticks": 400}, {"do": "split", "clip": 9999, "at": 4}]}),
    );
    assert_eq!(code_of(e), code::INVALID_PARAMS);
    let e = api.call(&mut app, m::CINE_EDIT, json!({"changes": [{"do": "sing"}]}));
    assert_eq!(code_of(e), code::INVALID_PARAMS);
    assert_eq!(call(&mut api, &mut app, m::CINE_TIMELINE, json!({}))["ticks"], 150);
    undo(&mut app, false);
    let v = call(&mut api, &mut app, m::CINE_TIMELINE, json!({}));
    let tracks = v["timeline"]["main"]["tracks"].as_array().unwrap();
    assert_eq!((tracks.len(), tracks[0]["clips"][0]["len"].as_u64()), (1, Some(75)));
}

#[test]
fn what_starts_it_and_who_watches_is_set_and_said() {
    let (_t, mut app, mut api, _) = arrival("cine-about");
    let v = call(&mut api, &mut app, m::CINE_TIMELINE, json!({}));
    assert_eq!(v["world"], json!([]), "a new cinematic leaves a match as it was");
    let v = call(&mut api, &mut app, m::CINE_ABOUT, json!({"title": "By the lake", "start": {"on": "level"}, "player": "hidden"}));
    let c = &v["cinematic"];
    assert_eq!((c["title"].as_str(), c["start"]["on"].as_str()), (Some("By the lake"), Some("level")));
    assert_eq!((c["watching"]["player"].as_str(), c["watching"]["bars"].as_bool()), (Some("hidden"), Some(true)));
    let v = call(&mut api, &mut app, m::CINE_TIMELINE, json!({}));
    assert_ne!(v["world"], json!([]), "hiding the player changes the level");
    let e = api.call(&mut app, m::CINE_ABOUT, json!({"player": "asleep"}));
    assert_eq!(code_of(e), code::INVALID_PARAMS);
}

#[test]
fn a_shot_from_here_is_picked_and_the_gizmo_takes_its_point() {
    let (_t, mut app, mut api, _) = arrival("cine-here");
    let v = call(&mut api, &mut app, m::CINE_SHOT_HERE, json!({"tick": 30}));
    let clip = v["clip"].as_u64().unwrap();
    assert_eq!(app.cinematics.authored.picked, Some(Pick::Clip(clip)));
    let doc = app.cinematics.authored.doc("the_arrival").unwrap();
    let stood = crate::app::cinematics::authored::standing(doc, Pick::Clip(clip));
    assert!(matches!(stood, Pick::Point(i) if i == doc.points.len() - 1), "{stood:?}");
    let v = call(&mut api, &mut app, m::CINE_PICK, json!({"point": 0}));
    assert_eq!(v["picked"], json!({"point": 0}));
    let v = call(&mut api, &mut app, m::CINE_PICK, json!({}));
    assert_eq!(v["picked"], Value::Null);
    let e = api.call(&mut app, m::CINE_PICK, json!({"clip": 9999}));
    assert_eq!(code_of(e), code::INVALID_PARAMS);
}

#[test]
fn an_empty_one_fills_and_a_levels_own_becomes_the_packages() {
    let t = Temp::new("cine-fill");
    let mut app = app(&t);
    let mut api = Api::new();
    author(&mut api, &mut app, &t);
    call(&mut api, &mut app, m::CINE_NEW, json!({"title": "Round it", "template": "empty"}));
    let v = call(&mut api, &mut app, m::CINE_FILL, json!({"template": "orbit"}));
    assert_eq!(v["cinematic"]["points"].as_array().unwrap().len(), 4);
    let e = api.call(&mut app, m::CINE_FILL, json!({"template": "orbit"}));
    assert_eq!(code_of(e), code::REFUSED);
    let v = call(&mut api, &mut app, m::CINE_MINE, json!({"name": "intro"}));
    let mine = v["name"].as_str().unwrap().to_owned();
    assert_ne!(mine, "intro", "the level's own stays");
    assert_eq!(app.cinematics.selected.as_deref(), Some(mine.as_str()));
    assert!(!v["cinematic"]["points"].as_array().unwrap().is_empty(), "{v}");
    undo(&mut app, false);
    assert!(app.cinematics.authored.doc(&mine).is_none());
}

/// The clip `id` of `the_arrival`, and how much of each shape its mouth
/// makes at a tick.
fn face(app: &App, id: u64) -> (::workspace::cinematic::timeline::Clip, ::workspace::cinematic::Player) {
    let doc = app.cinematics.authored.doc("the_arrival").unwrap();
    (doc.to_timeline().main.clip(id).unwrap().clone(), ::workspace::cinematic::Player::new(doc).unwrap())
}

/// A line gives the face of whoever says it a mouth, on a clip of its own;
/// a second go changes that clip; and one step takes it away.
#[test]
fn a_line_shapes_the_mouth_of_whoever_says_it() {
    use ::workspace::cinematic::key_curves::mouth::Shape;
    let t = Temp::new("cine-mouth");
    let mut app = app(&t);
    let mut api = Api::new();
    author(&mut api, &mut app, &t);
    let line = saying(&mut api, &mut app, &t, "Open up");
    let v = call(&mut api, &mut app, m::CINE_MOUTH, json!({"clip": line}));
    assert_eq!((v["actor"].as_str(), v["by_sound"].clone()), (Some("miranda"), json!([])));
    let id = v["clip"].as_u64().unwrap();
    assert_eq!(app.cinematics.authored.picked, Some(Pick::Clip(id)));
    let (clip, player) = face(&app, id);
    assert_eq!((clip.at, clip.len), (30, 52), "as long as the line");
    let most = |shape: Shape| (30..82).filter_map(|t| player.mouth_of("miranda", f64::from(t))).map(|a| a.get(shape)).fold(0.0, f64::max);
    // "o" and "u" are said with round lips and "p" with shut ones.
    for shape in [Shape::Round, Shape::Closed] {
        assert!(most(shape) > 0.5, "{}: {} at most, in \"Open up\"", shape.name(), most(shape));
    }
    assert_eq!(player.mouth_of("miranda", 29.0), None, "her own before it");

    // Nobody has written what is said: the sound decides, and it says so.
    let what = json!({"kind": "dialogue", "sound": r"objects\test\blaster", "speaker": "miranda"});
    call(&mut api, &mut app, m::CINE_EDIT, json!({"changes": [{"do": "set_clip", "clip": line, "what": what}]}));
    let v = call(&mut api, &mut app, m::CINE_MOUTH, json!({"clip": id}));
    assert_eq!((v["clip"].as_u64(), v["by_sound"].clone()), (Some(id), json!(["blaster"])));
    undo(&mut app, false);
    undo(&mut app, false);
    assert_eq!(face(&app, id).0, clip, "as the words had it");
    undo(&mut app, false);
    let doc = app.cinematics.authored.doc("the_arrival").unwrap();
    assert!(doc.to_timeline().main.clip(id).is_err(), "one step took the bar away");
}

#[test]
fn a_mouth_with_nothing_said_is_refused_by_name() {
    let t = Temp::new("cine-mouth-no");
    let mut app = app(&t);
    let mut api = Api::new();
    author(&mut api, &mut app, &t);
    let line = saying(&mut api, &mut app, &t, "Open up");
    let mut why = |app: &mut App, params: Value| {
        let e = api.call(app, m::CINE_MOUTH, params).unwrap_err();
        (e.code, e.message)
    };
    assert_eq!(why(&mut app, json!({})).0, code::INVALID_PARAMS);
    assert_eq!(why(&mut app, json!({"clip": 9999})).0, code::INVALID_PARAMS);
    let edit = |app: &mut App, change: Value| call(&mut Api::new(), app, m::CINE_EDIT, json!({"changes": [change]}));
    let v = edit(&mut app, json!({"do": "add_clip", "actor": "miranda", "at": 100, "len": 10, "what": {"kind": "face"}}));
    let quiet = v["made"].as_array().unwrap().last().unwrap().clone();
    let (code, says) = why(&mut app, json!({"clip": quiet}));
    assert_eq!(code, code::REFUSED);
    assert!(says.contains("miranda says nothing while it lasts"), "{says}");
    edit(&mut app, json!({"do": "set_clip", "clip": line, "what": {"kind": "dialogue", "sound": r"sound\gone", "speaker": "miranda"}}));
    let (code, says) = why(&mut app, json!({"clip": line}));
    assert_eq!(code, code::REFUSED);
    assert!(says.contains("gone: the level does not have the sound"), "{says}");
}

/// Taking a saved change back takes it off the page too, or the next save
/// would write it again.
#[test]
fn a_reverted_save_is_gone_from_the_open_cinematic() {
    let (_t, mut app, mut api, _) = arrival("cine-revert");
    let title = |api: &mut Api, app: &mut App, text: &str| {
        call(api, app, m::CINEMATIC_TITLE_SET, json!({"text": text}));
        call(api, app, m::CINE_SAVE, json!({}));
    };
    title(&mut api, &mut app, "Chapter one");
    let kept = app.cinematics.authored.doc("the_arrival").unwrap().clone();
    title(&mut api, &mut app, "Chapter two");
    assert_ne!(app.cinematics.authored.doc("the_arrival"), Some(&kept));
    let list = call(&mut api, &mut app, m::CHANGE_LIST, json!({"package": PACKAGE}));
    let last = list["changes"][0]["id"].clone();
    call(&mut api, &mut app, m::CHANGE_REVERT, json!({"package": PACKAGE, "id": last}));
    assert_eq!(app.cinematics.authored.doc("the_arrival"), Some(&kept));
    assert!(authored_rows(&app).is_empty(), "nothing is left to save");
}
