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

#[test]
fn every_brush_tool_makes_its_brush_through_the_socket_as_one_undo_step() {
    let t = Temp::new("blockout-edit-tools");
    let mut app = app(&t);
    let mut api = Api::new();
    let (_, file) = courtyard(&t);
    let mode = api.call(&mut app, m::BLOCKOUT_MODE, json!({"on": true, "map": "yard"})).unwrap();
    assert_eq!(
        (mode["tool"].clone(), mode["cut"].clone(), mode["snap"].clone()),
        (json!("box"), json!(false), json!({"face": true, "gauge": true}))
    );
    // The invented source has no base map, so no gauge gives a size: the tools' own sizes.
    let cases = [
        // tool, from, to, the first brush's shape, size and param
        ("box", json!([0.0, 0.0]), json!([1.28, 0.64]), "block", json!([128, 64, 128]), 0),
        ("floor", json!([0.0, 0.0]), json!([5.12, 5.12]), "floor_plate", json!([512, 512, 16]), 0),
        ("platform", json!([6.0, 0.0]), json!([8.56, 2.56]), "block", json!([256, 256, 128]), 0),
        ("wall", json!([0.0, 8.0]), json!([5.12, 8.0]), "wall", json!([512, 32, 256]), 0),
        ("ramp", json!([0.0, 10.0]), json!([5.12, 10.0]), "ramp", json!([512, 256, 128]), 0),
        ("wedge", json!([0.0, 14.0]), json!([2.56, 14.0]), "wedge", json!([256, 256, 128]), 0),
        ("stairs", json!([0.0, 18.0]), json!([5.12, 18.0]), "stairs", json!([512, 256, 128]), 8),
        ("cover", json!([12.0, 0.0]), json!([12.0, 0.0]), "block", json!([192, 64, 72]), 0),
        ("pillar", json!([12.0, 4.0]), json!([12.0, 4.0]), "cylinder", json!([128, 128, 256]), 12),
        ("arch", json!([12.0, 8.0]), json!([12.0, 8.0]), "arch", json!([256, 64, 256]), 8),
        ("rock", json!([12.0, 12.0]), json!([12.0, 12.0]), "boulder", json!([200, 200, 150]), 11),
        ("water", json!([0.0, 40.0]), json!([5.12, 45.12]), "block", json!([512, 512, 8]), 0),
    ];
    let mut count = 0;
    for (tool, from, to, shape, size, param) in cases {
        let r = api
            .call(&mut app, m::BLOCKOUT_PLACE, json!({"tool": tool, "from": from, "to": to}))
            .unwrap_or_else(|e| panic!("{tool}: {e}"));
        count += 1;
        assert_eq!(r["ids"], json!([format!("{tool}-1")]), "{tool}");
        assert_eq!(r["brushes"][0]["shape"], json!(shape), "{tool}");
        assert_eq!(r["brushes"][0]["size"], size, "{tool}");
        assert_eq!(r["brushes"][0]["param"].as_u64().unwrap_or(0), param, "{tool}");
        assert_eq!(r["brushes"][0]["kind"], json!(tool), "{tool}");
        assert_eq!(r["waits"], json!(["blockout.build"]));
        assert_eq!(on_disk(&file).brushes.len(), count, "{tool} is one add");
        assert_eq!(app.blockout.selected.as_deref(), Some(format!("{tool}-1").as_str()), "the new brush is picked");
    }
    // The line tools turn to the drag: a wall up the y axis is a quarter turn.
    let r = api
        .call(&mut app, m::BLOCKOUT_PLACE, json!({"tool": "wall", "from": [20.0, 0.0], "to": [20.0, 5.12]}))
        .unwrap();
    assert_eq!(r["brushes"][0]["yaw"], json!(90.0));
    assert_eq!(r["ids"], json!(["wall-2"]));
    // A bridge is a deck and two rails in one group and one step.
    let before = on_disk(&file).brushes.len();
    let r = api
        .call(&mut app, m::BLOCKOUT_PLACE, json!({"tool": "bridge", "from": [0.0, 30.0], "to": [5.12, 30.0]}))
        .unwrap();
    assert_eq!(r["ids"], json!(["floor-2", "wall-3", "wall-4"]), "a deck and two rails, named by their kinds");
    assert_eq!(r["brushes"][0]["size"], json!([512, 288, 16]));
    assert!(r["brushes"].as_array().unwrap().iter().all(|b| b["group"] == json!("bridge-1")));
    assert_eq!(on_disk(&file).brushes.len(), before + 3);
    app.dispatch(Action::Undo);
    assert_eq!(on_disk(&file).brushes.len(), before, "the whole bridge is one step");
    // Cut makes cuts; the tool name is kept by the mode.
    let mode = api.call(&mut app, m::BLOCKOUT_MODE, json!({"tool": "wedge", "cut": true})).unwrap();
    assert_eq!((mode["tool"].clone(), mode["cut"].clone()), (json!("wedge"), json!(true)));
    let r = api
        .call(&mut app, m::BLOCKOUT_PLACE, json!({"tool": "wedge", "from": [30.0, 0.0], "to": [32.56, 0.0]}))
        .unwrap();
    assert_eq!(r["brushes"][0]["form"], json!("cut"));
    // Refusals name the tool and change nothing.
    let n = on_disk(&file).brushes.len();
    for params in [
        json!({"tool": "palace", "from": [0, 0]}),
        json!({"tool": "box"}),
        json!({"tool": "box", "from": [0, 0, 0]}),
        json!({"tool": "box", "from": ["a", "b"]}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::BLOCKOUT_PLACE, params.clone())), code::INVALID_PARAMS, "{params}");
    }
    assert_eq!(code_of(api.call(&mut app, m::BLOCKOUT_MODE, json!({"tool": "palace"}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::BLOCKOUT_MODE, json!({"snap": {"face": "yes"}}))), code::INVALID_PARAMS);
    assert_eq!(on_disk(&file).brushes.len(), n);
}

#[test]
fn water_is_a_kind_a_tool_and_a_form_and_its_surface_is_the_top_of_its_bounds() {
    let t = Temp::new("blockout-edit-water");
    let mut app = app(&t);
    let mut api = Api::new();
    let (_, file) = courtyard(&t);
    api.call(&mut app, m::BLOCKOUT_MODE, json!({"on": true, "map": "yard", "tool": "water"})).unwrap();
    assert_eq!(app.blockout.tool, "water");
    // The tool's gesture: a rectangle on the ground, a water brush.
    let r = api.call(&mut app, m::BLOCKOUT_PLACE, json!({"tool": "water", "from": [0.0, 0.0], "to": [5.12, 2.56]})).unwrap();
    assert_eq!(r["ids"], json!(["water-1"]));
    assert_eq!(r["brushes"][0]["form"], json!("water"));
    assert_eq!(r["brushes"][0]["size"], json!([512, 256, 8]));
    // `blockout.add {kind: water}` is water too, and a look rides on `faces.water`.
    let look = "shad:scenarios\\shaders\\lake";
    let r = api
        .call(&mut app, m::BLOCKOUT_ADD, json!({"kind": "water", "at": [8.0, 0.0, 0.5], "faces": {"water": look}}))
        .unwrap();
    assert_eq!(r["brush"]["form"], json!("water"));
    assert_eq!(on_disk(&file).brushes[1].faces["water"], look);
    // Raising the level is one `blockout.set` and one undo step.
    api.call(&mut app, m::BLOCKOUT_SET, json!({"id": "water-1", "at": [0.0, 0.0, 1.0]})).unwrap();
    assert_eq!(on_disk(&file).brushes[0].at[2], 1.0);
    app.dispatch(Action::Undo);
    assert_eq!(on_disk(&file).brushes[0].at[2], -0.08);
    // The menu's Water row is the same as `blockout.mode {on, tool}`.
    app.blockout.tool = "box".into();
    app.dispatch(Action::PlaceWater);
    assert!(app.blockout.on && app.blockout.tool == "water");
}

#[test]
fn the_snaps_are_modes_the_socket_turns_on_and_off() {
    let t = Temp::new("blockout-edit-snaps");
    let mut app = app(&t);
    let mut api = Api::new();
    courtyard(&t);
    api.call(&mut app, m::BLOCKOUT_MODE, json!({"on": true, "map": "yard"})).unwrap();
    let r = api.call(&mut app, m::BLOCKOUT_MODE, json!({"snap": {"gauge": false}})).unwrap();
    assert_eq!(r["snap"], json!({"face": true, "gauge": false}));
    let r = api.call(&mut app, m::BLOCKOUT_MODE, json!({"snap": {"face": false, "gauge": true}})).unwrap();
    assert_eq!(r["snap"], json!({"face": false, "gauge": true}));
    // A call without `snap` keeps them.
    let r = api.call(&mut app, m::BLOCKOUT_MODE, json!({})).unwrap();
    assert_eq!(r["snap"], json!({"face": false, "gauge": true}));
}

#[test]
fn a_group_is_picked_moved_and_removed_as_one_and_each_is_one_undo_step() {
    let t = Temp::new("blockout-edit-groups");
    let mut app = app(&t);
    let mut api = Api::new();
    let (template, file) = courtyard(&t);
    api.call(&mut app, m::BLOCKOUT_MODE, json!({"on": true, "map": "yard"})).unwrap();
    lay(&mut api, &mut app, &template);
    let laid = on_disk(&file);

    // Two brushes join a group: one step.
    let r = api.call(&mut app, m::BLOCKOUT_GROUP, json!({"ids": ["ramp", "platform"], "group": "red"})).unwrap();
    assert_eq!((r["group"].clone(), r["members"].clone()), (json!("red"), json!(["ramp", "platform"])));
    assert_eq!(r["groups"], json!([{"group": "red", "members": ["ramp", "platform"]}]));
    assert_eq!(on_disk(&file).brush("platform").unwrap().group.as_deref(), Some("red"));
    // The mode lists the groups, and picking one brush picks the group.
    let mode = api.call(&mut app, m::BLOCKOUT_MODE, json!({"select": "platform"})).unwrap();
    assert_eq!(mode["groups"], r["groups"]);
    assert_eq!(app.blockout_picked(), vec!["ramp".to_owned(), "platform".to_owned()]);

    // A move of one is a move of the group, one step.
    let r = api.call(&mut app, m::BLOCKOUT_MOVE, json!({"id": "ramp", "by": [1.0, 0.5, 0.0]})).unwrap();
    assert_eq!(r["moved"], json!(["ramp", "platform"]));
    let moved = on_disk(&file);
    for id in ["ramp", "platform"] {
        let (a, b) = (laid.brush(id).unwrap().at, moved.brush(id).unwrap().at);
        assert!((b[0] - a[0] - 1.0).abs() < 1e-3 && (b[1] - a[1] - 0.5).abs() < 1e-3 && b[2] == a[2], "{id}");
    }
    for b in laid.brushes.iter().filter(|b| b.group.is_none() && b.id != "ramp" && b.id != "platform") {
        assert_eq!(moved.brush(&b.id).unwrap().at, b.at, "{} is outside the group and stays", b.id);
    }
    // `whole: false` moves the one brush alone; a group name moves its brushes.
    let r = api
        .call(&mut app, m::BLOCKOUT_MOVE, json!({"id": "ramp", "by": [0.0, 0.0, 0.16], "whole": false}))
        .unwrap();
    assert_eq!(r["moved"], json!(["ramp"]));
    let r = api.call(&mut app, m::BLOCKOUT_MOVE, json!({"group": "red", "by": [0.0, 0.0, 0.0]})).unwrap();
    assert_eq!(r["moved"], json!(["ramp", "platform"]));
    for _ in 0..3 {
        app.dispatch(Action::Undo);
    }
    let back = on_disk(&file);
    assert_eq!(back.brush("ramp").unwrap().group.as_deref(), Some("red"), "three moves undone; the group stays");
    assert_eq!(back.brush("ramp").unwrap().at, laid.brush("ramp").unwrap().at);
    assert_eq!(back.brush("platform").unwrap().at, laid.brush("platform").unwrap().at);

    // Leaving the group is one step; undo gives it back.
    api.call(&mut app, m::BLOCKOUT_GROUP, json!({"ids": ["platform"], "group": null})).unwrap();
    assert!(on_disk(&file).brush("platform").unwrap().group.is_none());
    app.dispatch(Action::Undo);
    assert_eq!(on_disk(&file).brush("platform").unwrap().group.as_deref(), Some("red"));
    // No name: a new group of the next free name.
    let r = api.call(&mut app, m::BLOCKOUT_GROUP, json!({"ids": ["ramp"]})).unwrap();
    assert_eq!(r["group"], json!("group-1"));
    app.dispatch(Action::Undo);

    // The group removes as one step, and undo brings it back.
    let n = on_disk(&file).brushes.len();
    api.call(&mut app, m::BLOCKOUT_REMOVE, json!({"group": "red"})).unwrap();
    assert_eq!(on_disk(&file).brushes.len(), n - 2);
    app.dispatch(Action::Undo);
    assert_eq!(on_disk(&file).brushes.len(), n);
    app.dispatch(Action::Undo);
    assert_eq!(on_disk(&file), laid, "the grouping itself is the last step");

    // Refusals change nothing.
    for (method, params) in [
        (m::BLOCKOUT_GROUP, json!({})),
        (m::BLOCKOUT_GROUP, json!({"ids": []})),
        (m::BLOCKOUT_GROUP, json!({"ids": ["nope"], "group": "x"})),
        (m::BLOCKOUT_GROUP, json!({"ids": ["ramp"], "group": ""})),
        (m::BLOCKOUT_MOVE, json!({"by": [1, 0, 0]})),
        (m::BLOCKOUT_MOVE, json!({"id": "ramp", "group": "red", "by": [1, 0, 0]})),
        (m::BLOCKOUT_MOVE, json!({"id": "nope", "by": [1, 0, 0]})),
        (m::BLOCKOUT_MOVE, json!({"group": "nobody", "by": [1, 0, 0]})),
    ] {
        assert_eq!(code_of(api.call(&mut app, method, params.clone())), code::INVALID_PARAMS, "{method} {params}");
    }
    assert_eq!(on_disk(&file), laid);
}
