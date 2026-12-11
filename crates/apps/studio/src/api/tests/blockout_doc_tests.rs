//! `blockout.gauges`, `.measure`, `.get` and `.build` (docs/apps/studio/blockout.md): the
//! refusals and the document, with no Halo 2 base map. The gauges' arithmetic
//! and the build are `blockout-build`'s and `starter-map`'s tests; reading the
//! gauges from a disc and booting a built level are a game's (not run here).

use super::*;

const DOC: &str = "map: yard\nbase: coagulation\ngrid: 16\nbrushes:\n  - {id: floor, shape: floor_plate, size: [1000, 1000, 16], at: [-5, -5, -0.16]}\n  - {id: ramp, shape: ramp, size: [512, 256, 128], at: [0, 0, 0]}\n  - {id: crate, shape: block, size: [64, 64, 64], at: [3, 3, 0], form: piece}\n";

#[test]
fn the_gauges_name_why_they_cannot_be_read() {
    let t = Temp::new("blockout-gauges");
    let mut app = app(&t);
    let mut api = Api::new();
    // The invented source has no coagulation.
    let r = api.call(&mut app, m::BLOCKOUT_GAUGES, json!({}));
    let e = r.as_ref().expect_err("refused").message.clone();
    assert_eq!(code_of(r), code::REFUSED);
    assert!(e.contains("coagulation"), "{e}");
    // What is wrong with the params is named before the disc is asked.
    for params in [json!({"measured": {"gravity": "heavy"}}), json!({"measured": {"mass": 1}}), json!({"at": [1, 2]})] {
        assert_eq!(
            code_of(api.call(&mut app, m::BLOCKOUT_GAUGES, params.clone())),
            code::INVALID_PARAMS,
            "{params}"
        );
    }
}

#[test]
fn a_measure_needs_a_brush_or_a_shape_and_a_size() {
    let t = Temp::new("blockout-measure");
    let mut app = app(&t);
    let mut api = Api::new();
    for (params, want) in [
        (json!({}), code::INVALID_PARAMS),
        (json!({"shape": "sphere", "size": [64, 64, 64]}), code::INVALID_PARAMS),
        (json!({"shape": "ramp"}), code::INVALID_PARAMS),
        (json!({"shape": "ramp", "size": [64, 64]}), code::INVALID_PARAMS),
        (json!({"id": "ramp", "shape": "ramp"}), code::INVALID_PARAMS),
        (json!({"id": "ramp"}), code::NO_DOCUMENT),
        // The shape and size are well formed; the gauges are not readable.
        (json!({"shape": "ramp", "size": [512, 256, 128]}), code::REFUSED),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::BLOCKOUT_MEASURE, params.clone())), want, "{params}");
    }
}

#[test]
fn a_packages_document_is_read_and_counted_by_form() {
    let t = Temp::new("blockout-get");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(code_of(api.call(&mut app, m::BLOCKOUT_GET, json!({}))), code::NO_DOCUMENT);
    assert_eq!(code_of(api.call(&mut app, m::BLOCKOUT_GET, json!({"map": "yard"}))), code::NO_DOCUMENT);
    assert_eq!(code_of(api.call(&mut app, m::BLOCKOUT_GET, json!({"map": "../yard"}))), code::INVALID_PARAMS);

    let dir = t.path("data").join("maps").join("yard").join("sources").join("yard");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("blockout.yaml"), DOC).unwrap();
    let r = api.call(&mut app, m::BLOCKOUT_GET, json!({"map": "yard"})).expect("read");
    assert_eq!(r["map"], "yard");
    assert_eq!(r["counts"], json!({"structure": 2, "piece": 1, "clip": 0, "cut": 0, "water": 0}));
    assert_eq!(r["document"]["brushes"].as_array().map(Vec::len), Some(3));
    assert_eq!(r["document"]["brushes"][2]["form"], "piece");
    assert_eq!(r["document"]["grid"], 16);

    // A document the build would refuse is FAILED, naming the file.
    std::fs::write(dir.join("blockout.yaml"), "grid: 12\nbrushes: []\n").unwrap();
    let r = api.call(&mut app, m::BLOCKOUT_GET, json!({"map": "yard"}));
    let e = r.as_ref().expect_err("refused").message.clone();
    assert_eq!(code_of(r), code::FAILED);
    assert!(e.contains("blockout.yaml") && e.contains("grid"), "{e}");
}

#[test]
fn a_build_needs_the_document_and_the_report_of_a_map_new() {
    let t = Temp::new("blockout-build");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(code_of(api.call(&mut app, m::BLOCKOUT_BUILD, json!({"map": "yard"}))), code::NO_DOCUMENT);
    let dir = t.path("data").join("maps").join("yard");
    std::fs::create_dir_all(dir.join("sources").join("yard")).unwrap();
    std::fs::write(dir.join("sources").join("yard").join("blockout.yaml"), DOC).unwrap();
    // No report.json: not a map this Studio built.
    let r = api.call(&mut app, m::BLOCKOUT_BUILD, json!({"map": "yard"}));
    let e = r.as_ref().expect_err("refused").message.clone();
    assert_eq!(code_of(r), code::REFUSED);
    assert!(e.contains("report.json"), "{e}");
    // With one, the build starts and the invented source has no base.
    std::fs::write(dir.join("report.json"), r#"{"kind":"multiplayer","title":"Yard","template":"courtyard"}"#).unwrap();
    let r = api.call(&mut app, m::BLOCKOUT_BUILD, json!({"map": "yard"}));
    let e = r.as_ref().expect_err("refused").message.clone();
    assert_eq!(code_of(r), code::REFUSED);
    assert!(e.contains("coagulation"), "{e}");
    assert_eq!(
        code_of(api.call(&mut app, m::BLOCKOUT_BUILD, json!({"map": "yard", "template": "palace"}))),
        code::INVALID_PARAMS
    );
    assert!(app.new_map_running().is_none());
}

#[test]
fn map_new_takes_a_template_by_name() {
    let t = Temp::new("map-new-template");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(
        code_of(api.call(&mut app, m::MAP_NEW, json!({"name": "Yard", "template": "palace"}))),
        code::INVALID_PARAMS
    );
    for name in ["courtyard", "empty"] {
        let r = api.call(&mut app, m::MAP_NEW, json!({"name": "Yard", "template": name}));
        assert_eq!(code_of(r), code::REFUSED, "{name}: the invented source has no coagulation");
    }
}
