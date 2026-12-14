//! `structure.import`, `.get` and `.export` (docs/apps/studio/structure-import.md): the
//! methods listed and the refusals that need no Halo 2 base map. The import's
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
    for name in [m::STRUCTURE_IMPORT, m::STRUCTURE_GET, m::STRUCTURE_EXPORT] {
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
    ] {
        assert_eq!(
            code_of(api.call(&mut app, m::STRUCTURE_EXPORT, params.clone())),
            code::INVALID_PARAMS,
            "{params}"
        );
    }
}
