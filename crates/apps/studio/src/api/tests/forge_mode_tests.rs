//! `forge.mode` and `forge.export` over the invented map
//! (docs/apps/studio/studio-flow.md, "Forge mode"): the mode refuses a
//! call that edits the scenario, an edit lands in the variant, and the
//! variant saves as an item and exports as a file that reads back through
//! `forge_doc`'s validator.

use super::*;

#[test]
fn the_mode_edits_the_variant_never_the_scenario_and_save_and_export_read_back() {
    let t = Temp::new("forge-mode-api");
    let mut app = app(&t);
    let mut api = Api::new();
    super::import_tests::package(&app.data_root().join("packages/mine"), "mine");

    let on = call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    assert_eq!(on["on"], true);
    assert_eq!(on["budget"]["ops"], 0);
    assert!(on["hidden"].as_array().unwrap().len() >= 5);

    // A call that edits the scenario is refused with its reason.
    for (method, params) in [
        (m::SCENARIO_DELETE, json!({ "block": "starting_locations", "index": 1 })),
        (m::TAG_SET, json!({ "tag": "weap", "path": "speed", "value": 4.0 })),
    ] {
        let e = api.call(&mut app, method, params).unwrap_err();
        assert_eq!(e.code, code::REFUSED, "{method}");
        assert!(e.message.starts_with("Forge mode: "), "{method}: {}", e.message);
    }

    // A placement lands in the variant.
    let placed = call(
        &mut api,
        &mut app,
        m::FORGE_VARIANT_PLACE,
        json!({ "block": "weapons", "item": "weap:objects\\weapons\\rifle", "at": [1, 2, 3] }),
    );
    assert_eq!(placed["things"].as_array().unwrap().len(), 1);
    assert!(!app.session.is_dirty() && !app.session.can_undo(), "the scenario is as it was");
    let state = call(&mut api, &mut app, m::FORGE_MODE, json!({}));
    assert_eq!(state["budget"]["adds"], 1);

    // Save writes the item the package checks clean, and it validates.
    let saved = call(&mut api, &mut app, m::FORGE_VARIANT_SAVE, json!({ "package": "mine" }));
    let item = std::fs::read(saved["path"].as_str().unwrap()).unwrap();
    let doc = ::workspace::read_map_variant(&item).unwrap();
    forge_doc::validate(&doc, &forge_doc::Limits::default()).unwrap();
    let loaded = ::workspace::Loaded::from_dir(&app.data_root().join("packages/mine")).unwrap();
    assert_eq!(::workspace::check_package(&loaded), vec![]);

    // Export writes the same document to a path.
    let out = t.path("out/rifle");
    let exported = call(&mut api, &mut app, m::FORGE_EXPORT, json!({ "path": out.display().to_string() }));
    let file = std::path::PathBuf::from(exported["path"].as_str().unwrap());
    assert_eq!(file.extension().and_then(|e| e.to_str()), Some("h2mapvariant"));
    let read = ::workspace::read_map_variant(&std::fs::read(&file).unwrap()).unwrap();
    forge_doc::validate(&read, &forge_doc::Limits::default()).unwrap();
    assert_eq!(read.ops, doc.ops);

    // Off, the scenario is as it was and the calls are offered again.
    let off = call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": false }));
    assert_eq!(off["on"], false);
    assert!(!app.session.is_dirty());
    call(&mut api, &mut app, m::SCENARIO_DELETE, json!({ "block": "starting_locations", "index": 1 }));
    assert!(app.session.is_dirty());
}
