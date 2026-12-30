//! A look given its own health (`model.look.own_health`,
//! `app/model_view/own_health.rs`) over the Model tab's invented stickman:
//! the copies it makes, their undo, and what a package keeps of them.
use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};
use tags::registry::Registry;

use super::player_tests::random_and_breakable;
use crate::App;
use crate::api::Api;
use crate::app::tag_doc::TagDoc;
use crate::app::{Action, ToolKind, edit_lines, tag_api};

const BIPED: &str = r"bipd:invented\stickman";
const MODEL: &str = r"hlmt:invented\stickman";
const OWN: &str = r"bipd:halo2\user\unsorted-00000001\invented\stickman_default";
const OWN_MODEL: &str = r"hlmt:halo2\user\unsorted-00000001\invented\stickman_default";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-own-health-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The stickman's map, whose edits go to a package.
fn open(t: &Temp) -> (App, Api) {
    let path = t.0.join("example.map");
    std::fs::write(&path, super::tests::anim_map_shaped(true, true, &random_and_breakable)).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.edits_to_target();
    app.session.build_scenes = false;
    app.tags = TagDoc::new(Registry::builtin());
    app.dispatch(Action::OpenSource(path));
    app.dispatch(Action::SetTool(ToolKind::Tags));
    app.session.set_allow_growth(true);
    app.tags.allow_growth = true;
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn own_health(api: &mut Api, app: &mut App) -> Value {
    call(api, app, m::MODEL_LOOK_OWN_HEALTH, json!({"tag": BIPED, "look": "default"}))
}

fn health(api: &mut Api, app: &mut App, tag: &str) -> f64 {
    call(api, app, m::MODEL_DAMAGE_READ, json!({"tag": tag}))["health"]["maximum"].as_f64().unwrap()
}

fn set_health(api: &mut Api, app: &mut App, tag: &str, to: f64) {
    call(api, app, m::MODEL_DAMAGE_SET, json!({"tag": tag, "edits": [{"do": "whole", "health": to}]}));
}

#[test]
fn a_look_with_its_own_health_leaves_the_others_theirs() {
    let t = Temp::new("make");
    let (mut app, mut api) = open(&t);
    let own = own_health(&mut api, &mut app);
    assert_eq!((&own["tag"], &own["hlmt"], &own["made"]), (&json!(OWN), &json!(OWN_MODEL), &json!(true)));
    let setup = call(&mut api, &mut app, m::MODEL_SETUP_READ, json!({"tag": OWN}));
    assert_eq!(setup["variants"][0]["name"], "default", "it has the model's looks");
    assert_eq!(health(&mut api, &mut app, OWN), 200.0, "and its health to start with");
    set_health(&mut api, &mut app, OWN, 50.0);
    assert_eq!(health(&mut api, &mut app, OWN), 50.0);
    assert_eq!(health(&mut api, &mut app, BIPED), 200.0);
    let again = own_health(&mut api, &mut app);
    assert_eq!((&again["tag"], &again["made"]), (&json!(OWN), &json!(false)), "one is enough");
}

#[test]
fn what_the_model_has_unsaved_goes_along() {
    let t = Temp::new("unsaved");
    let (mut app, mut api) = open(&t);
    set_health(&mut api, &mut app, BIPED, 80.0);
    own_health(&mut api, &mut app);
    assert_eq!(health(&mut api, &mut app, OWN), 80.0);
    set_health(&mut api, &mut app, BIPED, 90.0);
    assert_eq!(health(&mut api, &mut app, OWN), 80.0, "it is its own from then on");
}

#[test]
fn giving_a_look_its_own_health_is_one_step_of_undo() {
    let t = Temp::new("undo");
    let (mut app, mut api) = open(&t);
    own_health(&mut api, &mut app);
    assert_eq!(app.tags.copies().len(), 2);
    let undo = json!({"doc": "tags"});
    call(&mut api, &mut app, m::DOC_UNDO, undo.clone());
    assert!(app.tags.copies().is_empty() && tag_api::lookup(&app.tags, &json!(OWN)).is_err());
    call(&mut api, &mut app, m::DOC_REDO, undo);
    assert_eq!(app.tags.copies().len(), 2);
    assert_eq!(health(&mut api, &mut app, OWN), 200.0);
}

#[test]
fn a_tag_of_the_map_cannot_name_a_copy() {
    let t = Temp::new("naming");
    let (mut app, mut api) = open(&t);
    own_health(&mut api, &mut app);
    let e = api.call(&mut app, m::TAG_SET, json!({"tag": BIPED, "path": "model", "value": OWN_MODEL})).unwrap_err();
    assert!(e.message.contains("made by the package"), "{}", e.message);
    // The copy may go back to the map's own.
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": OWN, "path": "model", "value": MODEL}));
}

#[test]
fn a_look_says_what_uses_it() {
    let t = Temp::new("users");
    let (mut app, mut api) = open(&t);
    let ask = json!({"tag": MODEL, "look": "default"});
    let starts = json!([{"name": BIPED, "how": "starts with it", "times": 1}]);
    let users = call(&mut api, &mut app, m::MODEL_LOOK_USERS, ask.clone());
    assert_eq!(users["uses"], starts, "it names no look, so it starts with the first");
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": BIPED, "path": "default_variant", "value": "default"}));
    assert_eq!(call(&mut api, &mut app, m::MODEL_LOOK_USERS, ask.clone())["uses"], starts);
    // The copy wears a look of its own model.
    own_health(&mut api, &mut app);
    assert_eq!(call(&mut api, &mut app, m::MODEL_LOOK_USERS, ask)["uses"], starts);
    let own = call(&mut api, &mut app, m::MODEL_LOOK_USERS, json!({"tag": OWN, "look": 0}));
    assert_eq!(own["uses"][0]["name"], OWN);
}

#[test]
fn a_package_keeps_it_and_the_map_opens_with_it() {
    let t = Temp::new("keep");
    let (mut app, mut api) = open(&t);
    own_health(&mut api, &mut app);
    set_health(&mut api, &mut app, OWN, 50.0);
    for tag in [OWN_MODEL, OWN] {
        let saved = call(&mut api, &mut app, m::TAG_SAVE, json!({"tag": tag}));
        assert_eq!(saved["skipped"], json!([]), "{saved}");
    }
    let list = app.patches_read("scratch").unwrap();
    let made: Vec<(&str, bool)> = list.iter().map(|p| (p.tag.as_str(), p.new.is_some())).collect();
    assert_eq!(made[..2], [(OWN_MODEL, true), (OWN, true)], "both are made before anything is set in them: {made:?}");
    assert!(made[2..].iter().all(|(_, new)| !new), "{made:?}");
    drop(app);

    let (mut app, mut api) = open(&t);
    assert_eq!(app.tags.copies().len(), 2);
    assert!(app.tags.copies().iter().all(|(id, _)| !app.tags.is_changed(*id)), "it is in the package already");
    assert_eq!(health(&mut api, &mut app, OWN), 50.0);
    assert_eq!(health(&mut api, &mut app, BIPED), 200.0);
    assert_eq!(own_health(&mut api, &mut app)["made"], false);
}

#[test]
fn a_play_copy_gets_the_whole_of_it_in_lines() {
    let t = Temp::new("lines");
    let (mut app, mut api) = open(&t);
    own_health(&mut api, &mut app);
    set_health(&mut api, &mut app, OWN, 50.0);
    let id = tag_api::lookup(&app.tags, &json!(OWN_MODEL)).unwrap();
    let (edit, skipped) = edit_lines::whole(&app.tags, id).unwrap();
    assert!(skipped.is_empty(), "{skipped:?}");
    let text = ::workspace::edits_text(&[edit]).unwrap();
    assert!(text.contains("maximum_vitality") && text.contains("variants"), "{text}");
    // A blank bare datum of the object (`h1_movement`) names no tag: a line
    // that said it would stop the whole build.
    let id = tag_api::lookup(&app.tags, &json!(OWN)).unwrap();
    let (edit, _) = edit_lines::whole(&app.tags, id).unwrap();
    let text = ::workspace::edits_text(&[edit]).unwrap();
    assert!(!text.contains("0x00000000"), "{text}");
}

#[test]
fn what_cannot_have_its_own_health_says_why() {
    let t = Temp::new("refused");
    let (mut app, mut api) = open(&t);
    let ask = |look: Value, tag: &str| json!({"tag": tag, "look": look});
    let e = api.call(&mut app, m::MODEL_LOOK_OWN_HEALTH, ask(json!("golden"), BIPED)).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let e = api.call(&mut app, m::MODEL_LOOK_OWN_HEALTH, ask(json!(0), MODEL)).unwrap_err();
    assert!(e.code == code::REFUSED && e.message.contains("wears the look"), "{}", e.message);
    own_health(&mut api, &mut app);
    let e = api.call(&mut app, m::MODEL_LOOK_OWN_HEALTH, ask(json!(0), OWN)).unwrap_err();
    assert!(e.message.contains("This is the one"), "{}", e.message);
}
