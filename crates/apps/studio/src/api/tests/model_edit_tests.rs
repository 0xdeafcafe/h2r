//! A render model's mesh methods (docs/apps/studio/model-editor.md) on the
//! invented textured map's floor cluster (four verts, two triangles, from
//! the origin to `(4, 4, 0)`): selection by mode, box and grow, each named
//! op as one undo step, the live counts, and a save into the edit target
//! that reads back as the map with the edit. The invented map has no
//! render model: `mesh.open` names the refusal, and the section codec's
//! model round trips are `geometry_edit`'s (`write_tests.rs`,
//! `grow_tests.rs`).

use super::*;

/// The floor vertex at `at`, by its id.
fn vert_at(api: &mut Api, app: &mut App, at: [f32; 2]) -> u64 {
    let read = call(api, app, m::GEOMETRY_READ, Value::Null);
    read["verts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| {
            let p = &v["position"];
            (p[0].as_f64().unwrap() - f64::from(at[0])).abs() < 1e-4 && (p[1].as_f64().unwrap() - f64::from(at[1])).abs() < 1e-4
        })
        .unwrap_or_else(|| panic!("no vertex at {at:?}: {read}"))["id"]
        .as_u64()
        .unwrap()
}

fn position(api: &mut Api, app: &mut App, id: u64) -> [f64; 3] {
    let read = call(api, app, m::GEOMETRY_READ, Value::Null);
    let v = read["verts"].as_array().unwrap().iter().find(|v| v["id"] == json!(id)).unwrap();
    [0, 1, 2].map(|k| v["position"][k].as_f64().unwrap())
}

fn counts(api: &mut Api, app: &mut App) -> (u64, u64, u64) {
    let s = call(api, app, m::MESH_STATS, Value::Null);
    (s["verts"].as_u64().unwrap(), s["faces"].as_u64().unwrap(), s["triangles"].as_u64().unwrap())
}

fn last_op(api: &mut Api, app: &mut App) -> Value {
    let ops = call(api, app, m::MESH_OPS, Value::Null);
    ops["ops"].as_array().unwrap().last().cloned().unwrap_or(Value::Null)
}

#[test]
fn mesh_open_names_a_map_without_the_model() {
    let t = Temp::new("model-edit-open");
    let (mut api, mut app, _) = textured(&t);
    let e = api.call(&mut app, m::MESH_OPEN, json!({"tag": "warthog"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
    assert!(e.message.contains("render model"), "{e}");
    // A tag id that is not a model is named too.
    let e = api.call(&mut app, m::MESH_OPEN, json!({"tag": "e1000004"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
}

#[test]
fn select_takes_a_mode_a_world_box_and_a_grow_as_one_step_each() {
    let t = Temp::new("model-edit-select");
    let (mut api, mut app, _) = textured(&t);
    // The corner at (4, 4) alone, by a box round it.
    let r = call(&mut api, &mut app, m::MESH_SELECT, json!({"mode": "vert", "box": {"min": [3, 3, -1], "max": [5, 5, 1]}}));
    assert_eq!((r["mode"].clone(), r["selected"].clone()), (json!("vert"), json!(1)), "{r}");
    assert_eq!(r["stats"]["selected_verts"], 1, "{r}");
    // Grown to its neighbours: at least the two edges' other ends.
    let r = call(&mut api, &mut app, m::MESH_SELECT, json!({"grow": "more"}));
    assert!(r["stats"]["selected_verts"].as_u64().unwrap() >= 3, "{r}");
    // Faces by a box over the whole floor, in the box's other corner order.
    let r = call(&mut api, &mut app, m::MESH_SELECT, json!({"mode": "face", "box": [[5, 5, 1], [-1, -1, -1]]}));
    assert_eq!((r["mode"].clone(), r["stats"]["selected_faces"].clone()), (json!("face"), json!(2)), "{r}");
    // Removed by the same box; then linked from one face gives both.
    let r = call(&mut api, &mut app, m::MESH_SELECT, json!({"box": {"min": [-1, -1, -1], "max": [5, 5, 1]}, "op": "remove"}));
    assert_eq!(r["stats"]["selected_faces"], 0, "{r}");
    call(&mut api, &mut app, m::MESH_SELECT, json!({"ids": [0]}));
    let r = call(&mut api, &mut app, m::MESH_SELECT, json!({"grow": "linked"}));
    assert_eq!(r["stats"]["selected_faces"], 2, "{r}");
    // Wrong shapes are named.
    for bad in [json!({"grow": "most"}), json!({"box": [1, 2]}), json!({"mode": "loop"}), json!({})] {
        let e = api.call(&mut app, m::MESH_SELECT, bad.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}: {e}");
    }
    // Six selects, six steps.
    for _ in 0..6 {
        call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "map"}));
    }
    let s = call(&mut api, &mut app, m::MESH_STATS, Value::Null);
    assert_eq!((s["mode"].clone(), s["selected_verts"].clone()), (json!("vert"), json!(0)), "{s}");
}

#[test]
fn each_named_op_is_one_undo_step() {
    let t = Temp::new("model-edit-ops");
    let (mut api, mut app, _) = textured(&t);
    assert_eq!(counts(&mut api, &mut app), (4, 2, 2));
    let corner = vert_at(&mut api, &mut app, [4.0, 4.0]);

    // Scale and rotate the corner about the origin.
    call(&mut api, &mut app, m::MESH_SELECT, json!({"ids": [corner]}));
    call(&mut api, &mut app, m::MESH_OP, json!({"op": "scale", "by": 2, "pivot": [0, 0, 0]}));
    assert_eq!(position(&mut api, &mut app, corner), [8.0, 8.0, 0.0]);
    call(&mut api, &mut app, m::MESH_OP, json!({"op": "rotate", "axis": "z", "degrees": 90, "pivot": [0, 0, 0]}));
    let p = position(&mut api, &mut app, corner);
    assert!((p[0] + 8.0).abs() < 1e-4 && (p[1] - 8.0).abs() < 1e-4, "{p:?}");
    call(&mut api, &mut app, m::MESH_OP, json!({"op": "move", "by": [0, 0, 1]}));
    assert!((position(&mut api, &mut app, corner)[2] - 1.0).abs() < 1e-6);

    // Extrude both faces by one along their normal: 4 new verts, 4 sides.
    call(&mut api, &mut app, m::MESH_SELECT, json!({"mode": "face", "all": true}));
    let r = call(&mut api, &mut app, m::MESH_OP, json!({"op": "extrude", "distance": 1.0}));
    assert_eq!((r["stats"]["verts"].clone(), r["stats"]["faces"].clone()), (json!(8), json!(6)), "{r}");
    assert_eq!(last_op(&mut api, &mut app)["op"], "extrude_faces");
    call(&mut api, &mut app, m::MESH_OP, json!({"op": "flip"}));
    assert_eq!(last_op(&mut api, &mut app)["op"], "flip");
    call(&mut api, &mut app, m::MESH_OP, json!({"op": "normals"}));
    assert_eq!(last_op(&mut api, &mut app)["op"], "recalc_normals");
    let r = call(&mut api, &mut app, m::MESH_OP, json!({"op": "delete"}));
    assert_eq!(r["stats"]["faces"], 4, "the two extruded caps go, the sides stay: {r}");

    // Seven ops and two selects since the floor: nine undos give it back,
    // the corner where it was.
    for _ in 0..9 {
        call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "map"}));
    }
    assert_eq!(counts(&mut api, &mut app), (4, 2, 2));
    assert_eq!(position(&mut api, &mut app, corner), [4.0, 4.0, 0.0]);

    // Merge two verts at their centre: one fewer vertex.
    let a = vert_at(&mut api, &mut app, [0.0, 0.0]);
    let b = vert_at(&mut api, &mut app, [4.0, 0.0]);
    call(&mut api, &mut app, m::MESH_SELECT, json!({"mode": "vert", "ids": [a, b]}));
    let r = call(&mut api, &mut app, m::MESH_OP, json!({"op": "merge"}));
    assert_eq!(r["stats"]["verts"], 3, "{r}");

    // Bad ops change nothing.
    for bad in [
        json!({"op": "bend"}),
        json!({"op": "rotate", "axis": "w", "degrees": 1}),
        json!({"op": "rotate", "axis": [0, 0, 0], "degrees": 1}),
        json!({"op": "move"}),
        json!({"op": "extrude", "distance": 1, "offset": [0, 0, 1]}),
        json!({"op": "delete", "what": "everything"}),
    ] {
        let e = api.call(&mut app, m::MESH_OP, bad.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}: {e}");
    }
    assert_eq!(counts(&mut api, &mut app).0, 3);
}

#[test]
fn save_goes_to_the_edit_target_else_unsorted_and_reads_back_as_the_edited_map() {
    let t = Temp::new("model-edit-save");
    let (mut api, mut app, map) = textured(&t);
    super::import_tests::package(&t.path("data/packages/mine"), "mine");

    // Nothing edited: nothing to save.
    let e = api.call(&mut app, m::MESH_SAVE, json!({})).unwrap_err();
    assert_eq!(e.code, code::NO_DOCUMENT, "{e}");
    let corner = vert_at(&mut api, &mut app, [4.0, 4.0]);
    call(&mut api, &mut app, m::MESH_SELECT, json!({"ids": [corner]}));
    call(&mut api, &mut app, m::MESH_OP, json!({"op": "move", "by": [0, 0, 1]}));
    call(&mut api, &mut app, m::PACKAGE_TARGET, json!({"id": "mine"}));
    // The session switch is off: refused, with the reason the map's save gives.
    let e = api.call(&mut app, m::MESH_SAVE, json!({})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
    assert_eq!(e.message, crate::app::modeling::UNVERIFIED_REFUSAL);
    let s = call(&mut api, &mut app, m::MESH_STATS, Value::Null);
    assert_eq!(s["save_refusal"], json!(crate::app::modeling::UNVERIFIED_REFUSAL), "{s}");

    app.dispatch(Action::SetAllowUnverifiedGeometry(true));
    let saved = call(&mut api, &mut app, m::MESH_SAVE, json!({}));
    assert_eq!((saved["package"].clone(), saved["map"].clone(), saved["changed"].clone()), (json!("mine"), json!("textured"), json!(true)), "{saved}");
    let dir = t.path("data/packages/mine");
    let patch = std::fs::read(dir.join(saved["patch"].as_str().unwrap())).unwrap();
    assert_eq!(patch.len() as u64, saved["bytes"].as_u64().unwrap());

    // The package checks clean: the item, its base file and the lock.
    let loaded = ::workspace::Loaded::from_dir(&dir).unwrap();
    let item = &loaded.package.manifest.items[saved["item"].as_u64().unwrap() as usize];
    assert_eq!(item.kind, ::content::package::Kind::MapPatch);
    assert_eq!(item.inputs, vec![saved["base"].as_str().unwrap().to_owned()]);
    assert_eq!(::workspace::check_package(&loaded), vec![]);
    let base_file = std::fs::read(dir.join(saved["base"].as_str().unwrap())).unwrap();
    let base = ::workspace::PatchBase::parse(&base_file).unwrap();
    let disc = std::fs::read(&map).unwrap();
    assert_eq!((base.map.as_str(), base.sha256), ("textured", content_hash::Sha256::of(&disc)));

    // The patch on the disc map is a map whose floor has the lifted corner
    // and nothing else moved.
    let edited = ::content::patch::Bps::parse(&patch).unwrap().apply(&disc).unwrap();
    assert_eq!(edited.len() as u64, saved["edited_len"].as_u64().unwrap());
    let out = t.path("edited.map");
    std::fs::write(&out, &edited).unwrap();
    let mut again = super::app(&t);
    let mut api2 = Api::new();
    call(&mut api2, &mut again, m::SOURCE_OPEN, json!({"path": out.display().to_string()}));
    call(&mut api2, &mut again, m::GEOMETRY_OPEN, json!({"target": "cluster:e1000004:0"}));
    let read = call(&mut api2, &mut again, m::GEOMETRY_READ, Value::Null);
    let mut positions: Vec<[f64; 3]> = read["verts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| [0, 1, 2].map(|k| v["position"][k].as_f64().unwrap()))
        .collect();
    positions.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(positions, vec![[0.0, 0.0, 0.0], [0.0, 4.0, 0.0], [4.0, 0.0, 0.0], [4.0, 4.0, 1.0]]);

    // The same edits again write nothing new; the item stays one.
    let again = call(&mut api, &mut app, m::MESH_SAVE, json!({}));
    assert_eq!((again["item"].clone(), again["changed"].clone()), (saved["item"].clone(), json!(false)), "{again}");
    let loaded = ::workspace::Loaded::from_dir(&dir).unwrap();
    assert_eq!(loaded.package.manifest.items.len(), 1);

    // With no edit target the save goes to Unsorted (`scratch`); nothing asks.
    call(&mut api, &mut app, m::PACKAGE_TARGET, json!({"clear": true}));
    let unsorted = call(&mut api, &mut app, m::MESH_SAVE, json!({}));
    assert_eq!(unsorted["package"], "scratch", "{unsorted}");
    let scratch = t.path("data/packages/scratch");
    assert!(scratch.join(unsorted["patch"].as_str().unwrap()).is_file(), "{unsorted}");
}
