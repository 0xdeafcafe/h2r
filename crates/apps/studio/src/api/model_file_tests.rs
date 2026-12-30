//! A mesh file as a model (`model.file.read`, `model.file.take`,
//! `app/mesh_model.rs`): an invented crate, for a copy of the invented
//! map's pistol (`content_kit::fixture`, no game data).
use std::path::{Path, PathBuf};

use geometry_edit::Target;
use geometry_edit::mesh_edit::MeshOp;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::Api;
use crate::app::modeling::ModelAction;
use crate::app::{Action, ToolKind, package_doc, tag_api};

const PISTOL: &str = r"weap:mine\pistol";
const MODEL: &str = r"hlmt:halo2\user\mine-00000001\mine\pistol";

/// A crate a unit each way, but two along Y.
const CRATE: &str = "o crate
v 0 0 0
v 1 0 0
v 1 2 0
v 0 2 0
v 0 0 1
v 1 0 1
v 1 2 1
v 0 2 1
f 4 3 2 1
f 5 6 7 8
f 1 2 6 5
f 2 3 7 6
f 3 4 8 7
f 4 1 5 8
";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-mesh-{tag}-{}", std::process::id()));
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

/// The invented map in `dir`, saved to the package `mine`, with a pistol of
/// the package's own, and the crate as `out/crate.obj`.
pub(super) fn ready(app: &mut App, dir: &Path) {
    let map = dir.join("court.map");
    std::fs::write(&map, content_kit::fixture::fixture(0)).unwrap();
    std::fs::create_dir_all(dir.join("out")).unwrap();
    std::fs::write(dir.join("out/crate.obj"), CRATE).unwrap();
    app.edits_to_target();
    let data = app.data_root();
    package_doc::new(&data, "mine", "Mine").unwrap();
    package_doc::edit_target(&data, Some("mine"), false).unwrap();
    app.packages_changed();
    app.dispatch(Action::OpenSource(map));
    app.dispatch(Action::SetTool(ToolKind::Tags));
    app.sync_tags();
    let like = tag_api::lookup(&app.tags, &json!(r"weap:invented\pistol")).unwrap();
    let id = app.tags.copy_id();
    app.tags.copy_tag(like, id, r"mine\pistol", false).unwrap();
}

fn open(t: &Temp) -> (App, Api) {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    ready(&mut app, &t.0);
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn file(t: &Temp) -> String {
    t.0.join("out/crate.obj").display().to_string()
}

fn take(api: &mut Api, app: &mut App, t: &Temp) -> Value {
    call(api, app, m::MODEL_FILE_TAKE, json!({ "tag": PISTOL, "file": file(t), "up": "z", "metres": 1 }))
}

fn blank(api: &mut Api, app: &mut App) -> bool {
    call(api, app, m::MODEL_NEEDS, json!({ "tag": PISTOL }))["blank"].as_bool().unwrap()
}

fn near(said: &Value, want: [f64; 3]) -> bool {
    said.as_array().unwrap().iter().zip(want).all(|(a, b)| (a.as_f64().unwrap() - b).abs() < 0.001)
}

#[test]
fn a_file_says_its_size_before_it_is_taken() {
    let t = Temp::new("read");
    let (mut app, mut api) = open(&t);
    let was = app.tags.rev();
    let as_given = call(&mut api, &mut app, m::MODEL_FILE_READ, json!({ "file": file(&t), "up": "z", "metres": 1 }));
    assert_eq!((&as_given["up"], &as_given["refused"], &as_given["bones"]), (&json!("z"), &Value::Null, &json!(0)));
    assert_eq!(as_given["triangles"], 12);
    assert!(near(&as_given["size"], [1.0, 2.0, 1.0]), "{}", as_given["size"]);
    // On its side, what was across is up, and half as big.
    let turned = call(&mut api, &mut app, m::MODEL_FILE_READ, json!({ "file": file(&t), "up": "y", "metres": 0.5 }));
    let up = turned["size"][2].as_f64().unwrap();
    assert!((up - 1.0).abs() < 0.001, "{}", turned["size"]);
    assert!(!as_given["changes"].as_array().unwrap().is_empty(), "it has no picture, and says so");
    assert_eq!(app.tags.rev(), was, "reading a file changes nothing");
    assert!(blank(&mut api, &mut app));
}

#[test]
fn a_file_taken_is_the_model_in_one_step() {
    let t = Temp::new("take");
    let (mut app, mut api) = open(&t);
    let made = take(&mut api, &mut app, &t);
    assert_eq!(made["hlmt"], MODEL);
    let needs = call(&mut api, &mut app, m::MODEL_NEEDS, json!({ "tag": PISTOL }));
    assert_eq!(needs["blank"], false);
    for n in needs["needs"].as_array().unwrap().iter().filter(|n| ["shape", "shots", "moves"].contains(&n["what"].as_str().unwrap())) {
        assert!(!n["has"].is_null(), "{n}");
    }
    let setup = call(&mut api, &mut app, m::MODEL_SETUP_READ, json!({ "tag": PISTOL }));
    assert_eq!(setup["hlmt"], MODEL);

    let undo = json!({ "doc": "tags" });
    call(&mut api, &mut app, m::DOC_UNDO, undo.clone());
    assert!(blank(&mut api, &mut app));
    assert!(tag_api::lookup(&app.tags, &json!(MODEL)).is_err());
    call(&mut api, &mut app, m::DOC_REDO, undo);
    assert!(!blank(&mut api, &mut app));
}

#[test]
fn one_brought_in_after_an_undo_has_a_place_of_its_own() {
    let t = Temp::new("again");
    let (mut app, mut api) = open(&t);
    take(&mut api, &mut app, &t);
    call(&mut api, &mut app, m::DOC_UNDO, json!({ "doc": "tags" }));
    assert_eq!(take(&mut api, &mut app, &t)["hlmt"], MODEL, "the path is free again");
    assert_eq!(take(&mut api, &mut app, &t)["hlmt"], r"hlmt:halo2\user\mine-00000001\mine\pistol_2", "and now it is not");
    let setup = call(&mut api, &mut app, m::MODEL_SETUP_READ, json!({ "tag": PISTOL }));
    assert_eq!(setup["hlmt"], r"hlmt:halo2\user\mine-00000001\mine\pistol_2");
}

#[test]
fn a_mesh_drop_opens_the_blank_models_file_preview() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("drop-preview");
    let (mut app, mut api) = open(&t);
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"tag": PISTOL}));
    call(&mut api, &mut app, m::TAG_VIEW, json!({"tab":"weapon"}));
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    h.frames(&mut app, 4).unwrap();
    let before = app.shown_tags().rev();
    let drop = json!({"payload":{"files":[file(&t)]},"target":{"window":{}}});
    let check = call(&mut api, &mut app, m::DROP_CHECK, drop.clone());
    assert_eq!(check["ok"], true, "{check}");
    assert!(check["does"].as_str().unwrap().starts_with("look at crate.obj as the model"));
    call(&mut api, &mut app, m::DROP_APPLY, drop);
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.shown_tags().rev(), before);
    assert!(blank(&mut api, &mut app));

    h.step(&mut app, &Step::Click("###bring-take".into(), Button::Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(!blank(&mut api, &mut app));
    app.dispatch(Action::Undo);
    assert!(blank(&mut api, &mut app));
    app.dispatch(Action::Redo);
    assert!(!blank(&mut api, &mut app));
    app.dispatch(Action::Save);
    app.tags.for_rev = None;
    app.sync_tags();
    assert!(!blank(&mut api, &mut app));
}

#[test]
fn a_model_brought_in_is_saved_with_its_file_and_opens_again() {
    let t = Temp::new("save");
    let (mut app, mut api) = open(&t);
    take(&mut api, &mut app, &t);
    app.dispatch(Action::Save);
    let package = app.data_root().join("packages/mine");
    let patches = std::fs::read_to_string(package.join("patches.yaml")).unwrap_or_default();
    assert!(patches.contains("models/pistol.glb"), "{patches}");
    assert!(package.join("models/pistol.glb").is_file());

    app.tags.for_rev = None;
    app.sync_tags();
    assert!(!blank(&mut api, &mut app));
    let model = tag_api::lookup(&app.tags, &json!(MODEL)).unwrap();
    assert!(app.tags.brought_as(model).is_some(), "it is the file's again");
}

/// The one part of the pistol's model, opened on Shape, and how tall it is.
fn part(app: &mut App) -> (Target, f32) {
    let mode = tag_api::lookup(&app.tags, &json!(r"mode:halo2\user\mine-00000001\mine\pistol")).unwrap();
    let parts = app.modeling_targets(Some(mode)).unwrap();
    assert!(parts.len() == 1 && parts[0].local, "it is read from the map with the model in it");
    let part = parts[0].target;
    app.dispatch(Action::Model(ModelAction::Open(part)));
    (part, tall(app, part))
}

fn tall(app: &App, part: Target) -> f32 {
    let mesh = app.modeling.session.mesh(part).expect("the part is open").export();
    mesh.positions.iter().fold(0.0, |a, p| a.max(p[2]))
}

/// Pulls all of `part` to twice as tall.
fn stretch(app: &mut App, part: Target) {
    let matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 2.0, 0.0]];
    let ops = vec![MeshOp::SelectAll, MeshOp::Transform { matrix, pivot: Some([0.0; 3]) }];
    app.dispatch(Action::Model(ModelAction::Apply { target: part, ops, merge: None }));
}

#[test]
fn a_shape_changed_since_is_saved_in_the_models_file() {
    let t = Temp::new("shape");
    let (mut app, mut api) = open(&t);
    take(&mut api, &mut app, &t);
    let kept = app.data_root().join("packages/mine/models/pistol.glb");
    app.dispatch(Action::Save);
    let first = std::fs::read(&kept).unwrap();
    assert!(!app.own_shapes_unsaved());

    let (on, was) = part(&mut app);
    stretch(&mut app, on);
    let now = tall(&app, on);
    assert!((now - was * 2.0).abs() < 1e-3, "{was} to {now}");
    assert!(app.is_dirty() && app.own_shapes_unsaved());
    assert_eq!(app.geometry_save_refusal(), None, "none of it is the map's");
    assert!(app.geometry_changes().patches.is_empty() && app.geometry_changes().raw_patches.is_empty());
    app.dispatch(Action::Save);
    assert!(!app.own_shapes_unsaved(), "it is saved");
    let second = std::fs::read(&kept).unwrap();
    assert!(first != second);
    app.dispatch(Action::Save);
    assert_eq!(std::fs::read(&kept).unwrap(), second, "a second save has nothing to add");

    // Taken back, it is unsaved again, and saved it is the first file.
    app.dispatch(Action::Model(ModelAction::Undo));
    assert!(app.own_shapes_unsaved());
    app.dispatch(Action::Save);
    assert_eq!(std::fs::read(&kept).unwrap(), first);

    app.dispatch(Action::Model(ModelAction::Redo));
    app.dispatch(Action::Save);
    app.modeling.session.clear();
    app.tags.for_rev = None;
    app.sync_tags();
    let (_, again) = part(&mut app);
    assert!((again - now).abs() < 1e-3, "opened again it is {again}, and was {now}");
}

#[test]
fn a_shape_changed_before_the_first_save_goes_with_the_model() {
    let t = Temp::new("shape-first");
    let (mut app, mut api) = open(&t);
    take(&mut api, &mut app, &t);
    let (on, _) = part(&mut app);
    stretch(&mut app, on);
    let now = tall(&app, on);
    app.dispatch(Action::Save);
    assert!(!app.own_shapes_unsaved());
    app.modeling.session.clear();
    app.tags.for_rev = None;
    app.sync_tags();
    let (_, again) = part(&mut app);
    assert!((again - now).abs() < 1e-3, "opened again it is {again}, and was {now}");
}

#[test]
fn what_cannot_take_a_file_says_why() {
    let t = Temp::new("refused");
    let (mut app, mut api) = open(&t);
    let mut refused = |tag: &str, file: &str| api.call(&mut app, m::MODEL_FILE_TAKE, json!({ "tag": tag, "file": file, "up": "z", "metres": 1 })).unwrap_err();
    let own = refused(r"weap:invented\pistol", &file(&t));
    assert_eq!(own.code, code::REFUSED);
    assert!(own.message.contains("level's own"), "{}", own.message);
    assert_eq!(refused(PISTOL, &t.0.join("nothing.glb").display().to_string()).code, code::REFUSED);
    let e = api.call(&mut app, m::MODEL_FILE_READ, json!({ "file": file(&t), "metres": 0 })).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let nobody = call(&mut api, &mut app, m::MODEL_FILE_READ, json!({ "file": file(&t), "bones": r"hlmt:mine\nobody" }));
    assert!(nobody["refused"].as_str().unwrap().contains("nobody"), "{nobody}");
}
