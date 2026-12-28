//! A thing with no model yet (`model.needs`, `model.start`,
//! `app/model_view/blank.rs`): a biped that names none beside the invented
//! stickman.
use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::Api;
use crate::app::Action;

const BLANK: &str = r"bipd:invented\blank";
const BIPED: &str = r"bipd:invented\stickman";
const MODEL: &str = r"hlmt:invented\stickman";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-start-{tag}-{}", std::process::id()));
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

fn open(t: &Temp) -> (App, Api) {
    let path = t.0.join("example.map");
    std::fs::write(&path, super::tests::anim_map_solid()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.edits_to_target();
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(path));
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

#[test]
fn unavailable_model_generation_leaves_the_start_list_and_tag_alone() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("blank-start");
    let (mut app, mut api) = open(&t);
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"tag": BLANK}));
    call(&mut api, &mut app, m::TAG_VIEW, json!({"tab":"biped"}));
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    h.frames(&mut app, 4).unwrap();
    let before = app.shown_tags().rev();
    let id = "screen-model>###model-start-words";
    assert!(h.scene.find(id).is_ok());
    h.step(&mut app, &Step::Click(id.into(), Button::Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(before, app.shown_tags().rev());
    assert_eq!(call(&mut api, &mut app, m::MODEL_NEEDS, json!({"tag":BLANK}))["blank"], true);
    assert!(h.scene.find("screen-model>###model-start-file").is_ok());
}

#[test]
fn a_thing_says_what_it_still_needs() {
    let t = Temp::new("needs");
    let (mut app, mut api) = open(&t);
    let whole = call(&mut api, &mut app, m::MODEL_NEEDS, json!({ "tag": BIPED }));
    assert_eq!((&whole["blank"], &whole["off"]), (&json!(false), &Value::Null));
    let has: Vec<_> = whole["needs"].as_array().unwrap().iter().map(|n| (n["what"].as_str().unwrap(), n["has"].is_null())).collect();
    assert_eq!(has, [("shape", false), ("shots", false), ("moves", false), ("clips", false)]);

    let blank = call(&mut api, &mut app, m::MODEL_NEEDS, json!({ "tag": BLANK }));
    assert_eq!(blank["blank"], true);
    assert!(blank["needs"].as_array().unwrap().iter().all(|n| n["has"].is_null()));

    let page = call(&mut api, &mut app, m::MODEL_VIEW, json!({ "tag": BLANK }));
    assert_eq!((&page["blank"], &page["benches"]), (&json!(true), &json!([])));
    let e = api.call(&mut app, m::MODEL_VIEW, json!({ "tag": BLANK, "bench": "shape" })).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
    // It has no picture to read, and says so.
    let e = api.call(&mut app, m::MODEL_SETUP_READ, json!({ "tag": BLANK })).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
}

#[test]
fn a_thing_of_the_level_starts_from_anothers_model_in_one_step() {
    let t = Temp::new("start");
    let (mut app, mut api) = open(&t);
    let made = call(&mut api, &mut app, m::MODEL_START, json!({ "tag": BLANK, "from": BIPED }));
    assert_eq!(made, json!({ "hlmt": MODEL, "copied": false }));
    let setup = call(&mut api, &mut app, m::MODEL_SETUP_READ, json!({ "tag": BLANK }));
    assert_eq!(setup["hlmt"], MODEL);
    assert_eq!(setup["regions"][0]["name"], "one");
    let needs = call(&mut api, &mut app, m::MODEL_NEEDS, json!({ "tag": BLANK }));
    assert_eq!(needs["blank"], false);

    app.dispatch(Action::SetTool(crate::app::ToolKind::Tags));
    app.dispatch(Action::Undo);
    assert_eq!(call(&mut api, &mut app, m::MODEL_NEEDS, json!({ "tag": BLANK }))["blank"], true);
}

#[test]
fn what_has_no_model_is_nothing_to_start_from() {
    let t = Temp::new("refused");
    let (mut app, mut api) = open(&t);
    let refused = |api: &mut Api, app: &mut App, tag: &str, from: &str| api.call(app, m::MODEL_START, json!({ "tag": tag, "from": from })).unwrap_err().code;
    assert_eq!(refused(&mut api, &mut app, BIPED, BLANK), code::REFUSED);
    assert_eq!(refused(&mut api, &mut app, MODEL, BIPED), code::REFUSED);
    app.forge_mode.on = true;
    assert!(api.call(&mut app, m::MODEL_START, json!({ "tag": BLANK, "from": BIPED })).is_err());
}
