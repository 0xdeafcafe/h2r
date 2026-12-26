//! `tag.level.*` and `tag.set`'s `for` (docs/apps/studio/editor-tags.md,
//! "Everywhere, or one level"): a value for the open level alone beside the
//! value everywhere, read, listed, moved and taken away, and what Save
//! writes for each. Over the Tags tool's invented weapon, whose speed is
//! 2.5 on the disc, open as the map `example`.
use ::content::package::{MapScope, Maps};
use ::workspace::patches::Patch;

use super::*;
use crate::app::package_doc;
use crate::app::tag_tests::{app as tags_app, weap_id};

/// The weapon open, with package `mine` the edit target.
fn open(t: &Temp) -> (App, Api) {
    let (mut app, _, _) = tags_app(&t.0);
    app.edits_to_target();
    let data = app.data_root();
    package_doc::new(&data, "mine", "Mine").unwrap();
    package_doc::edit_target(&data, Some("mine"), false).unwrap();
    (app, Api::new())
}

fn set(app: &mut App, api: &mut Api, v: f64) -> serde_json::Value {
    call(api, app, m::TAG_SET, json!({"tag": "weap", "path": "speed", "value": v}))
}

fn set_for(app: &mut App, api: &mut Api, v: f64, reach: &str) -> serde_json::Value {
    call(api, app, m::TAG_SET, json!({"tag": "weap", "path": "speed", "value": v, "for": reach}))
}

fn speed(app: &mut App, api: &mut Api) -> serde_json::Value {
    call(api, app, m::TAG_LEVEL_READ, json!({"tag": "weap", "path": "speed"}))
}

/// What the row says: here, everywhere and whose it is.
fn said(v: &serde_json::Value) -> (f64, f64, Option<&str>) {
    (v["here"].as_f64().unwrap(), v["everywhere"].as_f64().unwrap(), v["for"].as_str())
}

fn save(app: &mut App) {
    app.dispatch(Action::Save);
    let r = app.save_receipt().unwrap();
    assert!(r.clean(), "{r:?}");
}

/// The package's speeds, in the order they apply: `all`, or the map.
fn lines(app: &App) -> Vec<(String, f64)> {
    let list: Vec<Patch> = app.patches_read("mine").unwrap();
    list.iter()
        .flat_map(|p| {
            let maps = match &p.maps {
                Maps::Names(n) => n.join("+"),
                Maps::Scope(MapScope::All) => "all".to_owned(),
                Maps::Scope(s) => format!("{s:?}"),
            };
            p.set.iter().filter(|l| l.path == "speed").map(move |l| (maps.clone(), l.value.as_f64().unwrap())).collect::<Vec<_>>()
        })
        .collect()
}

fn row(maps: &str, v: f64) -> (String, f64) {
    (maps.to_owned(), v)
}

/// Both values stand: the level's own over the one everywhere, each saved
/// as its own line and read back after a fresh open.
#[test]
fn a_value_for_one_level_stands_over_the_one_everywhere() {
    let t = Temp::new("level-both");
    let (mut app, mut api) = open(&t);
    let v = speed(&mut app, &mut api);
    assert_eq!(said(&v), (2.5, 2.5, None), "the disc's: {v}");

    call(&mut api, &mut app, m::TAG_LEVEL_CHOOSE, json!({"reach": "everywhere"}));
    set(&mut app, &mut api, 7.0);
    let v = speed(&mut app, &mut api);
    assert_eq!(said(&v), (7.0, 7.0, Some("everywhere")), "{v}");
    assert_eq!(v["text"], serde_json::Value::Null);
    save(&mut app);
    assert_eq!(lines(&app), [row("all", 7.0)]);

    let r = call(&mut api, &mut app, m::TAG_LEVEL_CHOOSE, json!({"reach": "level"}));
    assert_eq!(r["label"], "Only example");
    set(&mut app, &mut api, 7.5);
    let v = speed(&mut app, &mut api);
    assert_eq!(said(&v), (7.5, 7.0, Some("level")), "{v}");
    assert_eq!((&v["text"], &v["unsaved"]), (&json!("7.0 everywhere else"), &json!(true)));
    save(&mut app);
    assert_eq!(lines(&app), [row("all", 7.0), row("example", 7.5)]);

    app.tags.for_rev = None;
    app.sync_tags();
    let v = speed(&mut app, &mut api);
    assert_eq!(said(&v), (7.5, 7.0, Some("level")), "{v}");
    assert_eq!((&v["unsaved"], &v["package"]), (&json!(false), &json!("mine")));
    assert_eq!(v["disc"], json!(2.5));

    // The form's row and the Changes account say the same.
    let rows = call(&mut api, &mut app, m::TAG_DATA, json!({"tag": "weap"}));
    let of = |name: &str| rows["fields"].as_array().unwrap().iter().find(|r| r["path"] == name).unwrap()["level"].clone();
    assert_eq!(of("speed")["text"], "7.0 everywhere else");
    assert_eq!(of("mode"), serde_json::Value::Null);
    let changes = call(&mut api, &mut app, m::TAG_CHANGES, json!({"tag": "weap"}));
    let fors: Vec<&serde_json::Value> = changes["changes"].as_array().unwrap().iter().map(|c| &c["for"]).collect();
    assert!(fors.contains(&&json!("level")) && fors.contains(&&json!("everywhere")), "{changes}");
}

/// An edit of a field with a value of the level's own changes that value,
/// though the header says Everywhere, and says so; `for` overrules it.
#[test]
fn an_edit_of_a_levels_own_value_stays_the_levels() {
    let t = Temp::new("level-stays");
    let (mut app, mut api) = open(&t);
    set(&mut app, &mut api, 7.5);
    save(&mut app);
    assert_eq!(lines(&app), [row("example", 7.5)]);
    call(&mut api, &mut app, m::TAG_LEVEL_CHOOSE, json!({"reach": "everywhere"}));
    let r = set(&mut app, &mut api, 8.0);
    assert_eq!(r["for"], "level", "{r}");
    save(&mut app);
    assert_eq!(lines(&app), [row("example", 8.0)]);
    let r = set_for(&mut app, &mut api, 9.0, "everywhere");
    assert_eq!(r["for"], "everywhere", "{r}");
    save(&mut app);
    assert_eq!(lines(&app), [row("all", 9.0)]);
    let e = api
        .call(&mut app, m::TAG_SET, json!({"tag": "weap", "path": "speed", "value": 1.0, "for": "here"}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert_eq!(speed(&mut app, &mut api)["here"], json!(9.0), "a bad call changes nothing");
}

/// Taking the level's value away is an edit: the value everywhere shows at
/// once, Undo puts the level's back, and Save takes its line out.
#[test]
fn a_levels_value_is_taken_away_and_undone() {
    let t = Temp::new("level-clear");
    let (mut app, mut api) = open(&t);
    set_for(&mut app, &mut api, 7.0, "everywhere");
    save(&mut app);
    set_for(&mut app, &mut api, 7.5, "level");
    save(&mut app);
    let at = json!({"tag": "weap", "path": "speed"});
    let v = call(&mut api, &mut app, m::TAG_LEVEL_CLEAR, at.clone());
    assert_eq!(said(&v), (7.0, 7.0, Some("everywhere")), "{v}");
    app.dispatch(Action::Undo);
    let v = speed(&mut app, &mut api);
    assert_eq!(said(&v), (7.5, 7.0, Some("level")), "{v}");
    app.dispatch(Action::Redo);
    save(&mut app);
    assert_eq!(lines(&app), [row("all", 7.0)]);
    assert_eq!(code_of(api.call(&mut app, m::TAG_LEVEL_CLEAR, at)), code::REFUSED, "there is none left");
}

/// A value moves between the level and everywhere: at Save while it is
/// unsaved, in its package at once when it is saved.
#[test]
fn a_value_moves_to_everywhere_and_back() {
    let t = Temp::new("level-move");
    let (mut app, mut api) = open(&t);
    let to = |reach: &str| json!({"tag": "weap", "path": "speed", "to": reach});
    assert_eq!(code_of(api.call(&mut app, m::TAG_LEVEL_MOVE, to("everywhere"))), code::REFUSED, "the disc's value");
    set(&mut app, &mut api, 7.5);
    let v = call(&mut api, &mut app, m::TAG_LEVEL_MOVE, to("everywhere"));
    assert_eq!((&v["for"], &v["saved"], &v["change"]), (&json!("everywhere"), &json!(false), &json!(null)), "{v}");
    assert_eq!(code_of(api.call(&mut app, m::TAG_LEVEL_MOVE, to("everywhere"))), code::REFUSED);
    save(&mut app);
    assert_eq!(lines(&app), [row("all", 7.5)]);

    let v = call(&mut api, &mut app, m::TAG_LEVEL_MOVE, to("level"));
    assert_eq!(said(&v), (7.5, 2.5, Some("level")), "{v}");
    assert_eq!((&v["saved"], &v["change"]["package"]), (&json!(true), &json!("mine")));
    assert_eq!(lines(&app), [row("example", 7.5)]);
    let v = call(&mut api, &mut app, m::TAG_LEVEL_MOVE, to("everywhere"));
    assert_eq!(said(&v), (7.5, 7.5, Some("everywhere")), "{v}");
    assert_eq!(lines(&app), [row("all", 7.5)]);
    assert!(!app.tags.is_changed(weap_id()), "the level's value never changed");
}

/// Another level keeps the value of its own when everywhere's changes.
#[test]
fn another_level_keeps_its_own_value() {
    let t = Temp::new("level-other");
    let (mut app, mut api) = open(&t);
    let tag = crate::app::edit_lines::tag_ref(&app.tags, weap_id()).unwrap();
    let line = ::workspace::SetLine::from_json("speed", &json!(3.0)).unwrap();
    let theirs = Patch::set("p-0001", &tag, Maps::Names(vec!["lockout".into()]), line);
    app.patches_write("mine", &[theirs]).unwrap();
    set_for(&mut app, &mut api, 7.0, "everywhere");
    save(&mut app);
    assert_eq!(lines(&app), [row("all", 7.0), row("lockout", 3.0)], "theirs applies after");
}

/// The list names every value of the level's own, saved or not, and how
/// many each tag has.
#[test]
fn the_levels_own_values_are_listed() {
    let t = Temp::new("level-list");
    let (mut app, mut api) = open(&t);
    let v = call(&mut api, &mut app, m::TAG_LEVEL_LIST, json!({}));
    assert_eq!((&v["map"], &v["values"]), (&json!("example"), &json!([])));
    set(&mut app, &mut api, 7.5);
    save(&mut app);
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": "weap", "path": "mode", "value": "on"}));
    let v = call(&mut api, &mut app, m::TAG_LEVEL_LIST, json!({}));
    let got: Vec<(&str, bool)> = v["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["path"].as_str().unwrap(), r["unsaved"].as_bool().unwrap()))
        .collect();
    assert_eq!(got, [("mode", true), ("speed", false)], "{v}");
    let tag = crate::app::edit_lines::tag_ref(&app.tags, weap_id()).unwrap();
    assert_eq!(v["tags"][tag.as_str()], 2);
    let of = call(&mut api, &mut app, m::TAG_LEVEL_LIST, json!({"tag": "itmc"}));
    assert_eq!(of["values"], json!([]));
}

/// The recovery file says which unsaved values were for every map.
#[test]
fn a_restored_draft_knows_what_was_for_everywhere() {
    let t = Temp::new("level-recover");
    let (mut app, mut api) = open(&t);
    set_for(&mut app, &mut api, 7.0, "everywhere");
    app.tags.for_rev = None;
    app.sync_tags();
    assert_eq!(app.restore_draft().unwrap(), 1);
    let v = speed(&mut app, &mut api);
    assert_eq!(said(&v), (7.0, 7.0, Some("everywhere")), "{v}");
    save(&mut app);
    assert_eq!(lines(&app), [row("all", 7.0)]);
}

/// A folded list's bar says what it holds of the level's own.
#[test]
fn a_lists_bar_says_what_it_holds_for_this_map_only() {
    let t = Temp::new("level-form");
    let (mut app, mut api) = open(&t);
    let bar = |app: &mut App, api: &mut Api| {
        let page = call(api, app, m::TAG_FORM, json!({"tag": "weap"}));
        page["blocks"].as_array().unwrap().iter().find(|b| b["path"] == "parts").unwrap()["level"].clone()
    };
    assert_eq!(bar(&mut app, &mut api), serde_json::Value::Null);
    let set = |value: u32, reach: &str| json!({"tag": "weap", "path": "parts[1].value", "value": value, "for": reach});
    call(&mut api, &mut app, m::TAG_SET, set(3, "everywhere"));
    assert_eq!(bar(&mut app, &mut api), serde_json::Value::Null, "a value for every map");
    call(&mut api, &mut app, m::TAG_SET, set(4, "level"));
    let level = bar(&mut app, &mut api);
    assert_eq!(level, json!({"values": 1, "entries": false, "text": "1 value only in this map"}));
}
