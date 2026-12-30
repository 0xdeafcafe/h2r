//! A model put together of pieces (`model.build.parts`, `model.build`,
//! `app/model_build.rs`): the invented crate of the mesh file tests, and
//! outlines pulled up (no game data).
use std::path::Path;

use ::structure_import::Up;
use ::structure_import::model::{self as file, Take};
use content::disc_mark;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::Api;
use crate::app::{Action, tag_api};

const BLADE: &str = r"weap:mine\blade";
const PISTOL: &str = r"weap:mine\pistol";

/// [`super::model_file_tests::ready`], with the crate as the pistol's model
/// and a blade of the package's own with none.
pub(super) fn ready(app: &mut App, dir: &Path) {
    with_crate(app, dir, false);
}

fn with_crate(app: &mut App, dir: &Path, of_the_disc: bool) {
    super::model_file_tests::ready(app, dir);
    let at = dir.join("out/crate.obj");
    if of_the_disc {
        std::fs::write(&at, disc_mark::seal_obj(&std::fs::read(&at).unwrap())).unwrap();
    }
    let like = tag_api::lookup(&app.tags, &json!(r"weap:invented\pistol")).unwrap();
    let id = app.tags.copy_id();
    app.tags.copy_tag(like, id, r"mine\blade", false).unwrap();
    let reading = app.read_model_file(&at, &Take { up: Some(Up::Z), scale: Some(file::units(1.0)), ..Take::default() }).unwrap();
    let pistol = tag_api::lookup(&app.tags, &json!(PISTOL)).unwrap();
    app.bring_model(pistol, &reading).unwrap();
}

struct Temp(std::path::PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-build-{tag}-{}", std::process::id()));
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

fn open(t: &Temp, of_the_disc: bool) -> (App, Api) {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    with_crate(&mut app, &t.0, of_the_disc);
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

/// A slab a unit across on top of the crate, and the crate turned.
fn pieces() -> Value {
    json!([
        { "from": PISTOL, "turn": 90 },
        { "outline": [[0, 0], [1, 0], [1, 1], [0, 1]], "tall": 0.25, "at": [0, 0, 1] }
    ])
}

#[test]
fn the_parts_of_a_model_are_told_before_one_is_taken() {
    let t = Temp::new("parts");
    let (mut app, mut api) = open(&t, false);
    let said = call(&mut api, &mut app, m::MODEL_BUILD_PARTS, json!({ "from": PISTOL }));
    let parts = said["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 1, "{said}");
    assert_eq!(parts[0]["triangles"], 12);
    assert_eq!(said["of_the_disc"], false, "its file is the maker's own");
}

#[test]
fn pieces_put_together_are_the_model_in_one_step() {
    let t = Temp::new("make");
    let (mut app, mut api) = open(&t, false);
    let made = call(&mut api, &mut app, m::MODEL_BUILD, json!({ "tag": BLADE, "pieces": pieces() }));
    assert_eq!((&made["hlmt"], &made["of_the_disc"]), (&json!(r"hlmt:halo2\user\mine-00000001\mine\blade"), &json!(false)));
    let blank = |api: &mut Api, app: &mut App| call(api, app, m::MODEL_NEEDS, json!({ "tag": BLADE }))["blank"].as_bool().unwrap();
    assert!(!blank(&mut api, &mut app));
    let parts = call(&mut api, &mut app, m::MODEL_BUILD_PARTS, json!({ "from": BLADE }));
    let triangles: Vec<_> = parts["parts"].as_array().unwrap().iter().map(|p| p["triangles"].as_u64().unwrap()).collect();
    assert_eq!(triangles, [12, 12], "each piece is a part: {parts}");

    call(&mut api, &mut app, m::DOC_UNDO, json!({ "doc": "tags" }));
    assert!(blank(&mut api, &mut app));
    app.dispatch(Action::Save);
}

#[test]
fn a_piece_from_the_disc_marks_the_model() {
    let t = Temp::new("mark");
    let (mut app, mut api) = open(&t, true);
    let said = call(&mut api, &mut app, m::MODEL_BUILD_PARTS, json!({ "from": PISTOL }));
    assert_eq!(said["of_the_disc"], true);
    let made = call(&mut api, &mut app, m::MODEL_BUILD, json!({ "tag": BLADE, "pieces": pieces() }));
    assert_eq!(made["of_the_disc"], true);
    let model = tag_api::lookup(&app.tags, &made["hlmt"]).unwrap();
    assert!(disc_mark::holds(&app.tags.brought_as(model).unwrap().glb));
    app.dispatch(Action::Save);
    let kept = std::fs::read(app.data_root().join("packages/mine/models/blade.glb")).unwrap();
    assert!(disc_mark::holds(&kept), "the package's file has it too");
}

#[test]
fn a_model_only_drawn_is_the_makers() {
    let t = Temp::new("drawn");
    let (mut app, mut api) = open(&t, true);
    let drawn = json!([pieces()[1].clone()]);
    let made = call(&mut api, &mut app, m::MODEL_BUILD, json!({ "tag": BLADE, "pieces": drawn }));
    assert_eq!(made["of_the_disc"], false);
    let model = tag_api::lookup(&app.tags, &made["hlmt"]).unwrap();
    assert!(!disc_mark::holds(&app.tags.brought_as(model).unwrap().glb));
}

#[test]
fn what_cannot_be_put_together_says_which_piece_and_why() {
    let t = Temp::new("refused");
    let (mut app, mut api) = open(&t, false);
    let was = app.tags.rev();
    let slab = |more: Value| {
        let mut one = json!({ "outline": [[0, 0], [1, 0], [1, 1]], "tall": 1 });
        one.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        one
    };
    for (piece, says) in [
        (json!({}), "from or outline"),
        (json!({ "from": PISTOL, "part": "wheel" }), "no part wheel"),
        (slab(json!({ "outline": [[0, 0], [1, 1]] })), "three corners"),
        (slab(json!({ "outline": [[0, 0], [2, 2], [2, 0], [0, 2]] })), "crosses itself"),
        (slab(json!({ "tall": 0 })), "tall"),
        (slab(json!({ "size": 0 })), "size"),
    ] {
        let e = api.call(&mut app, m::MODEL_BUILD, json!({ "tag": BLADE, "pieces": [piece] })).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{}", e.message);
        assert!(e.message.contains("pieces[0]") && e.message.contains(says), "{}", e.message);
    }
    assert_eq!(api.call(&mut app, m::MODEL_BUILD, json!({ "tag": BLADE, "pieces": [] })).unwrap_err().code, code::INVALID_PARAMS);
    let own = api.call(&mut app, m::MODEL_BUILD, json!({ "tag": r"weap:invented\pistol", "pieces": pieces() })).unwrap_err();
    assert!(own.code == code::REFUSED && own.message.contains("level's own"), "{}", own.message);
    assert_eq!(app.tags.rev(), was);
}
