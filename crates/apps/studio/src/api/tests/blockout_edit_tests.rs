//! `blockout.mode`, `.add`, `.set` and `.remove` (docs/apps/studio/blockout.md,
//! slice 3): the courtyard template's brushes laid by socket calls give the
//! template's document and its build, every edit is one step of the window's
//! Undo and Redo, and the Draft preview is rebuilt after each. No game, no
//! disc: the gauges are read from the base, which the invented source lacks,
//! and the mode says so.

use blockout_build::{Document, Starter};

use super::*;

/// The courtyard template's document, and a package of it with no brushes.
fn courtyard(t: &Temp) -> (Document, PathBuf) {
    let template = starter_map::Template::named("courtyard")
        .expect("the courtyard template")
        .structure
        .expect("the courtyard has a structure");
    let mut empty = template.clone();
    empty.brushes.clear();
    let dir = t.path("data").join("maps").join("yard").join("sources").join("yard");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("blockout.yaml");
    std::fs::write(&file, empty.to_yaml().unwrap()).unwrap();
    (template, file)
}

fn on_disk(file: &Path) -> Document {
    Document::parse(&std::fs::read_to_string(file).unwrap()).unwrap()
}

fn lay(api: &mut Api, app: &mut App, template: &Document) {
    for b in &template.brushes {
        let r = api
            .call(
                app,
                m::BLOCKOUT_ADD,
                json!({"id": b.id, "kind": b.kind, "shape": b.shape.name(), "size": b.size, "at": b.at}),
            )
            .unwrap_or_else(|e| panic!("{}: {e}", b.id));
        assert_eq!(r["id"], json!(b.id));
        assert_eq!(r["name"], json!(b.def().name()));
        assert_eq!(r["waits"], json!(["blockout.build"]));
        // The invented source has no base map, so no gauge gives a verdict.
        assert_eq!(r["verdicts"], json!([]));
    }
}

#[test]
fn the_courtyard_laid_by_socket_calls_is_the_templates_document_and_build() {
    let t = Temp::new("blockout-edit-courtyard");
    let mut app = app(&t);
    let mut api = Api::new();
    let (template, file) = courtyard(&t);

    let mode = api.call(&mut app, m::BLOCKOUT_MODE, json!({"on": true, "map": "yard"})).expect("mode on");
    assert_eq!((mode["on"].clone(), mode["map"].clone(), mode["brushes"].clone()), (json!(true), json!("yard"), json!(0)));
    assert_eq!(mode["gauges"], json!(false));
    assert!(mode["gauges_error"].is_string(), "{mode}");
    assert_eq!(mode["preview"]["ok"], json!(false), "a document of no brush builds nothing");

    lay(&mut api, &mut app, &template);
    assert_eq!(on_disk(&file), template, "the document is written by each edit");
    let want = blockout_build::build(&template, &Starter::builtin().unwrap()).expect("the template builds");
    let got = blockout_build::build(&on_disk(&file), &Starter::builtin().unwrap()).expect("the socket's document builds");
    assert_eq!(got, want, "the same brushes build to the same structure and collision");
    // The Draft preview in the World is that build.
    assert_eq!(app.blockout.preview.built.as_ref(), Some(&want));
    let mode = api.call(&mut app, m::BLOCKOUT_MODE, json!({})).unwrap();
    assert!(mode["preview"]["error"].is_null(), "{mode}");
    assert!(mode["preview"]["faces"].as_u64().is_some_and(|n| n > 0), "{mode}");
    assert_eq!(mode["brushes"], json!(template.brushes.len()));
    // blockout.get reads what the edits wrote.
    let get = api.call(&mut app, m::BLOCKOUT_GET, json!({"map": "yard"})).unwrap();
    assert_eq!(get["document"]["brushes"].as_array().map(Vec::len), Some(template.brushes.len()));
}

#[test]
fn each_edit_is_one_undo_step_and_undo_and_redo_round_trip() {
    let t = Temp::new("blockout-edit-undo");
    let mut app = app(&t);
    let mut api = Api::new();
    let (template, file) = courtyard(&t);
    api.call(&mut app, m::BLOCKOUT_MODE, json!({"on": true, "map": "yard"})).unwrap();
    assert!(app.blockout.takes_undo() && !app.can_undo());
    lay(&mut api, &mut app, &template);
    let n = template.brushes.len();
    assert!(app.can_undo() && !app.can_redo());

    // One add, one step: n undos empty the document.
    for left in (0..n).rev() {
        app.dispatch(Action::Undo);
        assert_eq!(on_disk(&file).brushes.len(), left);
    }
    assert!(!app.can_undo() && app.can_redo());
    for done in 1..=n {
        app.dispatch(Action::Redo);
        assert_eq!(on_disk(&file).brushes.len(), done);
    }
    assert_eq!(on_disk(&file), template, "redo gives the document back, in order");
    assert!(!app.can_redo());

    // A set is one step, and says what waits.
    let r = api.call(&mut app, m::BLOCKOUT_SET, json!({"id": "ramp", "size": [512, 256, 64], "form": "cut"})).unwrap();
    assert_eq!(r["brush"]["size"], json!([512, 256, 64]));
    assert_eq!(r["brush"]["form"], json!("cut"));
    assert_eq!(r["waits"], json!(["blockout.build"]));
    assert_eq!(on_disk(&file).brush("ramp").unwrap().size, [512, 256, 64]);
    app.dispatch(Action::Undo);
    assert_eq!(on_disk(&file), template);

    // A remove by id is one step and keeps the others' order.
    let r = api.call(&mut app, m::BLOCKOUT_REMOVE, json!({"id": "platform"})).unwrap();
    assert_eq!(r["removed"], json!(["platform"]));
    assert!(on_disk(&file).brush("platform").is_none());
    app.dispatch(Action::Undo);
    assert_eq!(on_disk(&file), template);

    // A remove by group takes the whole group in one step.
    for (id, x) in [("pair-a", 5.0), ("pair-b", 8.0)] {
        api.call(
            &mut app,
            m::BLOCKOUT_ADD,
            json!({"id": id, "kind": "cover", "at": [x, -3.0, 0.0], "group": "pair"}),
        )
        .unwrap();
    }
    let r = api.call(&mut app, m::BLOCKOUT_REMOVE, json!({"group": "pair"})).unwrap();
    assert_eq!(r["removed"], json!(["pair-a", "pair-b"]));
    assert_eq!(on_disk(&file).brushes.len(), n);
    app.dispatch(Action::Undo);
    assert_eq!(on_disk(&file).brushes.len(), n + 2);

    // Off, the window's Undo is the level's again.
    api.call(&mut app, m::BLOCKOUT_MODE, json!({"on": false})).unwrap();
    assert!(!app.blockout.takes_undo());
    app.dispatch(Action::Undo);
    assert_eq!(on_disk(&file).brushes.len(), n + 2, "block-out's steps are not taken while it is off");
}

#[test]
fn an_edit_the_document_refuses_is_named_and_changes_nothing() {
    let t = Temp::new("blockout-edit-refusals");
    let mut app = app(&t);
    let mut api = Api::new();
    // No package: nothing to edit.
    for (method, params) in [
        (m::BLOCKOUT_ADD, json!({"kind": "cover", "at": [0, 0, 0]})),
        (m::BLOCKOUT_SET, json!({"id": "ramp", "yaw": 90})),
        (m::BLOCKOUT_REMOVE, json!({"id": "ramp"})),
        (m::BLOCKOUT_MODE, json!({"on": true})),
    ] {
        assert_eq!(code_of(api.call(&mut app, method, params.clone())), code::NO_DOCUMENT, "{method} {params}");
    }
    let off = api.call(&mut app, m::BLOCKOUT_MODE, json!({})).unwrap();
    assert_eq!(off["on"], json!(false));

    let (template, file) = courtyard(&t);
    api.call(&mut app, m::BLOCKOUT_MODE, json!({"on": true, "map": "yard"})).unwrap();
    lay(&mut api, &mut app, &template);
    for (method, params) in [
        (m::BLOCKOUT_ADD, json!({"at": [0, 0, 0]})),
        (m::BLOCKOUT_ADD, json!({"kind": "palace", "at": [0, 0, 0]})),
        (m::BLOCKOUT_ADD, json!({"shape": "sphere", "size": [64, 64, 64], "at": [0, 0, 0]})),
        (m::BLOCKOUT_ADD, json!({"shape": "block", "size": [64, 64], "at": [0, 0, 0]})),
        (m::BLOCKOUT_ADD, json!({"shape": "block", "size": [9000, 64, 64], "at": [0, 0, 0]})),
        (m::BLOCKOUT_ADD, json!({"kind": "cover", "at": [0, 0, 0], "form": "carve"})),
        (m::BLOCKOUT_ADD, json!({"kind": "cover", "at": [0, 0, 0], "id": "ramp"})),
        (m::BLOCKOUT_ADD, json!({"kind": "cover", "at": [0, 0, 0], "faces": {"roof": "dev"}})),
        (m::BLOCKOUT_SET, json!({"id": "nope", "yaw": 90})),
        (m::BLOCKOUT_SET, json!({"id": "ramp", "size": [1, 1, 1]})),
        (m::BLOCKOUT_SET, json!({"id": "ramp", "shape": "stairs"})),
        (m::BLOCKOUT_REMOVE, json!({})),
        (m::BLOCKOUT_REMOVE, json!({"id": "ramp", "group": "red"})),
        (m::BLOCKOUT_REMOVE, json!({"id": "nope"})),
        (m::BLOCKOUT_REMOVE, json!({"group": "nobody"})),
    ] {
        assert_eq!(code_of(api.call(&mut app, method, params.clone())), code::INVALID_PARAMS, "{method} {params}");
    }
    assert_eq!(on_disk(&file), template, "a refused edit writes nothing");
    app.dispatch(Action::Undo);
    assert_eq!(on_disk(&file).brushes.len(), template.brushes.len() - 1, "and takes no step: Undo takes back the last add only");
}

#[test]
fn a_picked_brush_is_named_by_the_mode() {
    let t = Temp::new("blockout-edit-select");
    let mut app = app(&t);
    let mut api = Api::new();
    let (template, _) = courtyard(&t);
    api.call(&mut app, m::BLOCKOUT_MODE, json!({"on": true, "map": "yard"})).unwrap();
    lay(&mut api, &mut app, &template);
    let r = api.call(&mut app, m::BLOCKOUT_MODE, json!({"select": "ramp"})).unwrap();
    assert_eq!(r["selected"], json!("ramp"));
    assert_eq!(code_of(api.call(&mut app, m::BLOCKOUT_MODE, json!({"select": "nope"}))), code::INVALID_PARAMS);
    // Removing the picked brush lets go of it.
    api.call(&mut app, m::BLOCKOUT_REMOVE, json!({"id": "ramp"})).unwrap();
    assert_eq!(app.blockout.selected, None);
    let r = api.call(&mut app, m::BLOCKOUT_MODE, json!({"select": ""})).unwrap();
    assert_eq!(r["selected"], Value::Null);
}
