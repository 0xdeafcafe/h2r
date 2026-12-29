//! `structure.import`, `.get` and `.export` (docs/apps/studio/structure-import.md): the
//! methods listed and the refusals that need no Halo 2 base map, and those of
//! `.pack`, `.placed` and `.place` (docs/apps/studio/structure-pack.md). The import's
//! build is `starter-map`'s and `structure-import`'s tests; reading a level
//! from a disc is a game's (not run here).

use super::*;

#[test]
fn the_structure_methods_are_listed() {
    let t = Temp::new("structure-list");
    let mut app = app(&t);
    let mut api = Api::new();
    let list = call(&mut api, &mut app, m::METHODS, Value::Null);
    let names: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["name"].as_str())
        .collect();
    for name in [
        m::STRUCTURE_IMPORT,
        m::STRUCTURE_GET,
        m::STRUCTURE_EXPORT,
        m::STRUCTURE_PACK,
        m::STRUCTURE_PLACED,
        m::STRUCTURE_PLACE,
        m::STRUCTURE_LEVELS,
        m::STRUCTURE_SLICE,
        m::STRUCTURE_EDGES,
        m::STRUCTURE_JOIN,
        m::STRUCTURE_LIMITS,
    ] {
        assert!(names.contains(&name), "{name} is in session.methods");
    }
}

#[test]
fn an_import_names_what_is_wrong_with_its_params() {
    let t = Temp::new("structure-import");
    let mut app = app(&t);
    let mut api = Api::new();
    let file = t.path("level.txt").display().to_string();
    for (params, want) in [
        (json!({}), code::INVALID_PARAMS),
        // The extension is not one a reader takes.
        (json!({"file": file}), code::INVALID_PARAMS),
        (json!({"file": t.path("missing.glb").display().to_string()}), code::INVALID_PARAMS),
        (json!({"file": file, "up": "w"}), code::INVALID_PARAMS),
        (json!({"file": file, "scale": 0}), code::INVALID_PARAMS),
        (json!({"file": file, "max_picture": 100}), code::INVALID_PARAMS),
        (json!({"file": file, "template": "palace"}), code::INVALID_PARAMS),
        (json!({"file": file, "base_environment": "yes"}), code::INVALID_PARAMS),
        (json!({"file": file, "map": "yard", "base_environment": true}), code::INVALID_PARAMS),
        // A package with no report.json was not made by map.new.
        (json!({"file": file, "map": "yard"}), code::REFUSED),
        (json!({"file": file, "map": "../yard"}), code::INVALID_PARAMS),
        // Placements are a choice only when a package is rebuilt.
        (json!({"file": file, "placements": "keep"}), code::INVALID_PARAMS),
        (json!({"file": file, "map": "yard", "placements": "sideways"}), code::INVALID_PARAMS),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::STRUCTURE_IMPORT, params.clone())), want, "{params}");
    }
    assert!(app.new_map_running().is_none());
}

#[test]
fn a_package_with_no_structure_has_no_document() {
    let t = Temp::new("structure-get");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    // No package is open.
    assert_eq!(code_of(api.call(&mut app, m::STRUCTURE_GET, json!({}))), code::NO_DOCUMENT);
    assert_eq!(code_of(api.call(&mut app, m::STRUCTURE_GET, json!({"map": "yard"}))), code::NO_DOCUMENT);
    assert_eq!(code_of(api.call(&mut app, m::STRUCTURE_GET, json!({"map": "../yard"}))), code::INVALID_PARAMS);

    let dir = t.path("data").join("maps").join("yard");
    std::fs::create_dir_all(dir.join("sources").join("yard")).unwrap();
    std::fs::write(dir.join("report.json"), r#"{"imported":{"problems":[]}}"#).unwrap();
    std::fs::write(dir.join("sources").join("yard").join("structure.yaml"), "origin: level.glb\n").unwrap();
    let r = call(&mut api, &mut app, m::STRUCTURE_GET, json!({"map": "yard"}));
    assert_eq!(r["map"], "yard");
    assert_eq!(r["document"]["origin"], "level.glb");
    assert_eq!(r["imported"]["problems"], json!([]));
}

/// A map made by New map with a tower of the pack standing in it.
const PLACED: &str = "format = 1\n\n[[placed]]\nid = 1\nkey = \"tower\"\nat = [1.0, 2.0, 0.5]\nturn = 90.0\n\n\
    [[structure]]\nkey = \"tower\"\nname = \"Tower\"\nlevel = \"invented\"\nstyle = \"human\"\nkind = \"tower\"\n\
    ground = 0.0\ncut = [{ rooms = [3] }]\n";

#[test]
fn the_structures_of_a_map_are_listed_without_a_pack_or_a_disc() {
    let t = Temp::new("structure-placed");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    assert_eq!(code_of(api.call(&mut app, m::STRUCTURE_PLACED, json!({}))), code::NO_DOCUMENT);
    assert_eq!(code_of(api.call(&mut app, m::STRUCTURE_PLACED, json!({"map": "../yard"}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::STRUCTURE_PACK, json!({}))), code::NO_DOCUMENT);

    let sources = t.path("data").join("maps").join("yard").join("sources").join("yard");
    std::fs::create_dir_all(&sources).unwrap();
    let r = call(&mut api, &mut app, m::STRUCTURE_PLACED, json!({"map": "yard"}));
    assert_eq!((&r["structures"], &r["built"]), (&json!([]), &Value::Null));
    std::fs::write(sources.join("placed.toml"), PLACED).unwrap();
    let r = call(&mut api, &mut app, m::STRUCTURE_PLACED, json!({"map": "yard"}));
    assert_eq!(
        r["structures"],
        json!([{"id": 1, "key": "tower", "name": "Tower", "file": null, "at": [1.0, 2.0, 0.5], "turn": 90.0, "things": 0, "cuts": [], "ground": null, "played": false}])
    );
    assert_eq!(r["waiting"], Value::Null);
    std::fs::write(sources.join("placing.toml"), PLACED.replace("90.0", "45.0")).unwrap();
    let r = call(&mut api, &mut app, m::STRUCTURE_PLACED, json!({"map": "yard"}));
    assert_eq!((&r["structures"][0]["turn"], &r["waiting"][0]["turn"]), (&json!(90.0), &json!(45.0)));
    std::fs::write(sources.join("placed.toml"), "format = 1\nfaces = []\n").unwrap();
    assert_eq!(code_of(api.call(&mut app, m::STRUCTURE_PLACED, json!({"map": "yard"}))), code::FAILED);
}

#[test]
fn a_placing_names_what_is_wrong_before_it_builds() {
    let t = Temp::new("structure-place");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    let dir = t.path("data").join("maps").join("yard");
    let sources = dir.join("sources").join("yard");
    std::fs::create_dir_all(&sources).unwrap();
    std::fs::write(sources.join("placed.toml"), PLACED).unwrap();
    let add = json!({"map": "yard", "add": [{"key": "gate", "at": [0, 0, 0]}]});
    // A package with no report.json was not made by map.new.
    assert_eq!(code_of(api.call(&mut app, m::STRUCTURE_PLACE, add.clone())), code::REFUSED);

    std::fs::write(dir.join("report.json"), r#"{"kind":"multiplayer"}"#).unwrap();
    for (params, want) in [
        (json!({"map": "yard"}), code::INVALID_PARAMS),
        (json!({"map": "yard", "add": [{"at": [0, 0, 0]}]}), code::INVALID_PARAMS),
        (json!({"map": "yard", "add": [{"key": "gate", "at": [0, 0]}]}), code::INVALID_PARAMS),
        (json!({"map": "yard", "move": [{"id": 1, "to": [0, 0, 0]}]}), code::INVALID_PARAMS),
        (json!({"map": "yard", "remove": 1}), code::INVALID_PARAMS),
        (json!({"map": "yard", "renew": "yes"}), code::INVALID_PARAMS),
        // No structure 9 stands there.
        (json!({"map": "yard", "remove": [9]}), code::INVALID_PARAMS),
        // There is no pack to take one from, or to build the map with.
        (add, code::NO_DOCUMENT),
        (json!({"map": "yard", "move": [{"id": 1, "turn": 45}]}), code::REFUSED),
        // The last one can go without a pack, but the build needs the disc.
        (json!({"map": "yard", "remove": [1]}), code::REFUSED),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::STRUCTURE_PLACE, params.clone())), want, "{params}");
    }
    assert!(app.new_map_running().is_none());
    // What stands there is as it was.
    assert_eq!(std::fs::read_to_string(sources.join("placed.toml")).unwrap(), PLACED);
}

#[test]
fn an_export_needs_an_open_map_and_a_glb_path() {
    let t = Temp::new("structure-export");
    let mut api = Api::new();
    let mut none = App::new();
    none.set_data_root(t.path("data"));
    let glb = t.path("level.glb").display().to_string();
    assert_eq!(code_of(api.call(&mut none, m::STRUCTURE_EXPORT, json!({"file": glb}))), code::NO_DOCUMENT);

    let mut app = app(&t);
    for params in [
        json!({}),
        json!({"file": t.path("level.obj").display().to_string()}),
        json!({"file": t.path("nowhere").join("level.glb").display().to_string()}),
        json!({"file": glb, "collision": "no"}),
        json!({"file": glb, "portals": 1}),
    ] {
        assert_eq!(
            code_of(api.call(&mut app, m::STRUCTURE_EXPORT, params.clone())),
            code::INVALID_PARAMS,
            "{params}"
        );
    }
}

#[test]
fn the_file_menu_lists_the_three_mesh_items_off_without_a_window() {
    let t = Temp::new("structure-menu");
    let mut app = app(&t);
    let mut api = Api::new();
    let file = call(&mut api, &mut app, m::SHELL_MENUS, json!({"menu": "file"}));
    let file = file["items"].as_array().unwrap();
    for (id, label) in [
        ("import-mesh", "New level from mesh..."),
        ("replace-structure", "Replace structure from mesh..."),
        ("export-structure", "Export structure as GLB..."),
    ] {
        let row = file.iter().find(|r| r["id"] == id).unwrap_or_else(|| panic!("{id} is in the File menu"));
        assert_eq!(row["label"], label);
        assert_eq!(row["enabled"], false, "{id}");
        assert!(row["why"].as_str().is_some_and(|w| !w.is_empty()), "{id} says why it is off");
    }
    // No window, so no file dialog: each is off whatever the app says. With
    // the fixture map open a new map can be made; it is no New map package,
    // so its structure cannot be replaced.
    assert_eq!(app.import_mesh_off(), None);
    assert!(app.replace_structure_off().is_some());
    assert_eq!(app.share_map_off(), Some("Open a map made by New map first"));
    assert!(file.iter().any(|r| r["id"] == "share-map" && r["label"] == "Share map"));
}

#[test]
fn an_answer_carries_its_seconds_and_a_row_a_stage() {
    use content_kit::stage::timing::{self, Timing};
    let mut rows = vec![
        Timing { stage: "gather", seconds: 0.25, count: 1 },
        Timing { stage: "compile", seconds: 0.5, count: 3 },
        Timing { stage: "total", seconds: 1.0, count: 1 },
    ];
    timing::with_read(&mut rows, 0.5);
    let a = super::structure::timed(json!({"map": "yard"}), &rows);
    assert_eq!(a["map"], "yard");
    assert_eq!(a["seconds"], 1.5);
    let stages: Vec<&str> = a["timings"].as_array().unwrap().iter().map(|r| r["stage"].as_str().unwrap()).collect();
    assert_eq!(stages, ["read", "gather", "compile", "total"]);
    let compile = &a["timings"][2];
    assert_eq!((compile["seconds"].as_f64(), compile["count"].as_u64()), (Some(0.5), Some(3)));
}

#[test]
fn an_import_bake_is_skipped_when_not_asked_or_the_gate_refuses() {
    let t = Temp::new("structure-bake");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    // A package with no Studio manifest: the gate refuses its map.
    let dir = ::content::store::maps_dir(&t.path("data")).join("yard");
    std::fs::create_dir_all(&dir).unwrap();
    let w = crate::app::new_map::Written {
        name: "yard".into(),
        kind: starter_map::Kind::Multiplayer,
        dir,
        map_id: "yard".into(),
        scenario: r"levels\yard\yard".into(),
        replaced: None,
        before: None,
        timings: Vec::new(),
    };
    let not_asked = crate::api::structure::import_bake(&mut app, &w, false);
    assert_eq!(not_asked, json!({"skipped": "not asked (bake: false)"}));
    let refused = crate::api::structure::import_bake(&mut app, &w, true);
    let why = refused["skipped"].as_str().unwrap_or_else(|| panic!("{refused}"));
    assert!(why.contains("not a level made in ick"), "{why}");
    assert!(refused.get("job").is_none());
    // Neither started a bake.
    assert!(app.light_bake.last().is_none());
}

#[test]
fn a_dropped_mesh_is_checked_by_what_is_open() {
    use crate::app::interact::{Payload, Target};
    let t = Temp::new("structure-drop");
    let window = Target::Window { package: None };
    let drop = |name: &str| Payload::Files(vec![t.path(name)]);

    // Nothing open: the reason File > New map from mesh gives.
    let mut bare = App::new();
    bare.set_data_root(t.path("data"));
    assert_eq!(bare.drop_check(&drop("Yard.GLB"), &window), Err("Open your Halo 2 disc first".into()));
    // Any other file is what it was.
    assert!(bare.drop_check(&drop("notes.txt"), &window).unwrap_err().contains("does not import .txt"));

    // A disc source open and no New map package: a new map.
    let mut app = app(&t);
    for name in ["yard.glb", "yard.gltf", "YARD.OBJ"] {
        let does = app.drop_check(&drop(name), &window).unwrap();
        assert_eq!(does, format!("start a new map from {name}"));
    }
    assert!(app.drop_check(&drop("notes.txt"), &window).unwrap_err().contains("does not import .txt"));
    assert_eq!(
        app.drop_check(&Payload::Files(vec![t.path("a.glb"), t.path("b.obj")]), &window),
        Err("a mesh is dropped on its own, one at a time".into())
    );
    assert!(app.drop_check(&Payload::Files(vec![t.path("a.glb"), t.path("boing.wav")]), &window).unwrap_err().contains("on its own"));
    assert!(app.mesh_ask.is_none());

    // A New map package open: a question, with the overwrite sentence.
    let dir = t.path("data").join("maps").join("yard");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("report.json"), r#"{"imported":{"problems":[]}}"#).unwrap();
    app.open_package_for_test("yard");
    assert_eq!(app.structure_package().as_deref(), Some("yard"));
    let does = app.drop_check(&drop("yard2.glb"), &window).unwrap();
    assert!(does.starts_with("ask: a new map from yard2.glb, or replace the structure of yard."), "{does}");
    assert!(does.contains("The level as it is now is kept"), "{does}");
    // Applying it asks; nothing is built.
    app.mesh_drop(t.path("yard2.glb"));
    assert_eq!(app.mesh_ask.as_ref().map(|a| a.new_map), Some(true));
    assert!(app.new_map_running().is_none());
    assert!(app.drop_check(&drop("notes.txt"), &window).unwrap_err().contains("does not import .txt"));
}

#[test]
fn whole_levels_are_listed_beside_the_call_and_say_why_there_are_none() {
    let t = Temp::new("structure-levels");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    let mut listed = api.call(&mut app, m::STRUCTURE_LEVELS, json!({})).unwrap();
    for _ in 0..200 {
        if listed["reading"] == false {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        listed = api.call(&mut app, m::STRUCTURE_LEVELS, json!({})).unwrap();
    }
    assert_eq!((&listed["reading"], &listed["levels"]), (&json!(false), &json!([])));
    assert!(listed["notes"][0].as_str().unwrap().contains("Halo 2 disc"), "{listed}");
}

#[test]
fn a_slice_names_what_is_wrong_and_cuts_nothing() {
    let t = Temp::new("structure-slice");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    let plane = json!({"at": [0, 0, 0], "normal": [1, 0, 0]});
    for (params, want) in [
        (json!({"plane": plane}), code::INVALID_PARAMS),
        (json!({"ids": 1, "plane": plane}), code::INVALID_PARAMS),
        (json!({"ids": [1]}), code::INVALID_PARAMS),
        (json!({"ids": [1], "plane": {"at": [0, 0, 0]}}), code::INVALID_PARAMS),
        (json!({"ids": [1], "plane": {"at": [0, 0, 0], "normal": [0, 0, 0]}}), code::INVALID_PARAMS),
        (json!({"ids": [1], "plane": plane}), code::NO_DOCUMENT),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::STRUCTURE_SLICE, params.clone())), want, "{params}");
    }
    assert_eq!(code_of(api.call(&mut app, m::STRUCTURE_LIMITS, json!({}))), code::NO_DOCUMENT);
    for (method, params, want) in [
        (m::STRUCTURE_EDGES, json!({}), code::INVALID_PARAMS),
        (m::STRUCTURE_EDGES, json!({"id": 1}), code::NO_DOCUMENT),
        (m::STRUCTURE_JOIN, json!({"id": 1}), code::INVALID_PARAMS),
        (m::STRUCTURE_JOIN, json!({"id": 1, "edge": 0}), code::NO_DOCUMENT),
    ] {
        assert_eq!(code_of(api.call(&mut app, method, params.clone())), want, "{method} {params}");
    }
}
