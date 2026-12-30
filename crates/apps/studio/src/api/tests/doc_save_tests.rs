//! The shared Save action and the socket write the same package items.

use super::*;
use crate::app::{Doc, EditChoice, ToolKind};
use ::content::package::Kind;

#[test]
fn rules_and_playlist_save_to_unsorted_then_only_in_the_chosen_package() {
    let t = Temp::new("one-save");
    let mut app = app(&t);
    let mut api = Api::new();
    app.edits_to_target();
    let script = t.path("invented.rules");
    let script_text = "rules \"Invented\" 1\ntype slayer\nuses slayer\n";
    std::fs::write(&script, script_text).unwrap();
    call(&mut api, &mut app, m::RULES_OPEN, json!({"path": script}));
    let playlist = t.path("multiplayer_hopper.dat");
    let playlist_before = std::fs::read(&playlist).unwrap();
    // Playlists are a Live admin's.
    app.live_account = crate::app::live_account::tests::admin();
    call(&mut api, &mut app, m::DOC_OPEN, json!({"playlists": playlist}));

    // No package chosen: each save goes to Unsorted (`scratch`), from the
    // socket and from the window alike, and nothing asks.
    let unsorted = t.path("data/packages/scratch");
    for (doc, word) in [(Doc::Rules, "rules"), (Doc::Playlists, "playlists")] {
        let v = call(&mut api, &mut app, m::DOC_SAVE, json!({"doc": word}));
        assert_eq!(v["package"], "scratch", "{word}: {v}");
        assert!(Path::new(v["path"].as_str().unwrap()).starts_with(&unsorted), "{word}: {v}");
        app.dispatch(app.doc_save_action(doc).unwrap());
        assert!(app.edits.picker.is_none(), "{word}");
    }
    let kinds: Vec<_> = ::workspace::Loaded::from_dir(&unsorted).unwrap().package.manifest.items.iter().map(|i| i.kind).collect();
    assert_eq!(kinds, [Kind::Rules, Kind::Playlist], "each save updates its own item");

    app.dispatch(Action::ChooseEditTarget(EditChoice::New("Save Here".into())));
    app.dispatch(app.doc_save_action(Doc::Rules).unwrap());
    let dir = t.path("data/packages/save-here");
    assert_eq!(::workspace::Loaded::from_dir(&dir).unwrap().package.manifest.items.len(), 1);
    for word in ["rules", "playlists"] {
        let params = json!({"doc": word});
        let first = call(&mut api, &mut app, m::DOC_SAVE, params.clone());
        let second = call(&mut api, &mut app, m::DOC_SAVE, params);
        assert_eq!(first["path"], second["path"], "{word}");
        assert!(Path::new(first["path"].as_str().unwrap()).starts_with(&dir));
    }

    let loaded = ::workspace::Loaded::from_dir(&dir).unwrap();
    let kinds: Vec<_> = loaded.package.manifest.items.iter().map(|item| item.kind).collect();
    assert_eq!(kinds, [Kind::Rules, Kind::Playlist]);
    assert_eq!(::workspace::read_lock(&dir).unwrap().unwrap(), loaded.package.lock);
    assert_eq!(std::fs::read_to_string(script).unwrap(), script_text);
    assert_eq!(std::fs::read(playlist).unwrap(), playlist_before);
    assert!(!t.path("saves").exists());
    assert!(!app.rules.dirty());
    assert!(!app.tool_dirty(ToolKind::Playlists));
}

#[test]
fn a_save_that_names_nothing_is_of_the_document_in_front() {
    let t = Temp::new("front-save");
    let mut app = app(&t);
    let mut api = Api::new();
    asset_flow_tests::setup(&mut api, &mut app, &t);
    let unsaved = |api: &mut Api, app: &mut App| call(api, app, "asset.state", json!({}))["unsaved"].clone();
    assert_eq!(unsaved(&mut api, &mut app), true);

    // The level, by its name, leaves the asset as it is.
    let _ = api.call(&mut app, m::DOC_SAVE, json!({"doc": "map"}));
    assert_eq!(unsaved(&mut api, &mut app), true);

    let doc = app.front_doc().unwrap();
    let saved = call(&mut api, &mut app, m::DOC_SAVE, json!({}));
    assert_eq!((&saved["saved"], &saved["doc"]), (&json!(true), &json!(app.doc_id(doc))), "{saved}");
    assert_eq!(unsaved(&mut api, &mut app), false);
    let text = std::fs::read_to_string(t.path("data/packages/mine/assets/farm_truck/asset.yaml")).unwrap();
    assert!(text.contains("a farm truck"));
}

#[test]
fn the_baked_smg_pose_opens_offline_and_saves_as_a_package_item() {
    let t = Temp::new("vr-grip-doc");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let id = "item:vr:7";
    app.dispatch(Action::OpenAsset { asset: id.into(), map: None });
    let doc = app.front_doc().unwrap();
    assert_eq!(app.loaded_map(), None);
    assert_eq!(app.doc_id(doc), id);

    let mut draft = app.vr_grip(doc).unwrap().draft.clone();
    assert!(draft.weapon.ends_with("\\smg"));
    draft.grip.p[0] += 0.02;
    app.vr_grip_mut(doc).unwrap().edit(draft.clone(), false);
    app.dispatch(Action::OpenAsset { asset: id.into(), map: None });
    assert!(app.doc_dirty(doc));
    app.dispatch(Action::UndoDoc(doc));
    assert!(!app.doc_dirty(doc));
    app.dispatch(Action::RedoDoc(doc));

    // With no package chosen the save goes to Unsorted; nothing asks.
    app.dispatch(app.doc_save_action(doc).unwrap());
    let id = app.doc_id(doc);
    assert_eq!(id, "item:scratch:0");
    assert!(!app.doc_dirty(doc));

    let dir = t.path("data/packages/scratch");
    let loaded = ::workspace::Loaded::from_dir(&dir).unwrap();
    let item = &loaded.package.manifest.items[0];
    assert_eq!(item.kind, Kind::VrGrip);
    assert_eq!(::workspace::read_lock(&dir).unwrap().unwrap(), loaded.package.lock);
    let text = std::str::from_utf8(&loaded.files[item.source.as_ref().unwrap()]).unwrap();
    assert_eq!(::workspace::vr_grip::parse(text).unwrap(), draft);

    app.dispatch(Action::CloseDoc(doc));
    app.dispatch(Action::OpenAsset { asset: id, map: None });
    let doc = app.front_doc().unwrap();
    let mut next = draft;
    next.barrel.roll_deg += 1.0;
    app.vr_grip_mut(doc).unwrap().edit(next.clone(), false);
    app.dispatch(app.doc_save_action(doc).unwrap());
    let saved = ::workspace::Loaded::from_dir(&dir).unwrap();
    assert_eq!(saved.package.manifest.items.len(), 1);
    let text = std::str::from_utf8(&saved.files[item.source.as_ref().unwrap()]).unwrap();
    assert_eq!(::workspace::vr_grip::parse(text).unwrap(), next);
    assert_eq!(::workspace::read_lock(&dir).unwrap().unwrap(), saved.package.lock);

    let file = dir.join(item.source.as_ref().unwrap());
    let external = format!("# External edit\n{text}");
    std::fs::write(&file, &external).unwrap();
    let mut stale = next;
    stale.barrel.roll_deg += 1.0;
    app.vr_grip_mut(doc).unwrap().edit(stale, false);
    app.dispatch(app.doc_save_action(doc).unwrap());
    assert!(app.doc_dirty(doc));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), external);
}

#[test]
fn the_grip_tools_draft_says_what_it_lacks_before_it_draws() {
    let t = Temp::new("vr-grip-draft-lacks");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    let ask = json!({"view": "draft", "tool": "vr_grip"});
    // No grip open.
    assert_eq!(code_of(api.call(&mut app, m::BENCH_STAGE, ask.clone())), code::NO_DOCUMENT);
    // A grip, and no map to draw its weapon from: the weapon's model needs one.
    app.dispatch(Action::OpenAsset { asset: "item:vr:7".into(), map: None });
    assert_eq!(code_of(api.call(&mut app, m::BENCH_STAGE, ask)), code::NO_DOCUMENT);
    assert_eq!(code_of(api.call(&mut app, m::BENCH_STAGE, json!({"view": "draft", "tool": "grip"}))), code::INVALID_PARAMS);
}

/// The open level told to open again without its edits opens as it was saved,
/// and one that is not told to keeps them.
#[test]
fn the_open_level_opened_again_with_discard_has_lost_its_edits() {
    let t = Temp::new("open-again");
    let mut app = app(&t);
    let mut api = Api::new();
    let row = json!({"block": "netgame_flags", "index": 0});
    let at = |api: &mut Api, app: &mut App| call(api, app, m::SCENARIO_GET, row.clone())["fields"]["position"].clone();
    let was = at(&mut api, &mut app);
    call(&mut api, &mut app, m::SCENARIO_MOVE, json!({"block": "netgame_flags", "index": 0, "position": [1, 2, 3]}));
    let moved = at(&mut api, &mut app);
    assert_ne!(moved, was);

    call(&mut api, &mut app, m::DOC_OPEN, json!({"map": "example"}));
    assert_eq!(at(&mut api, &mut app), moved, "the open level is only shown");
    call(&mut api, &mut app, m::DOC_OPEN, json!({"map": "example", "discard": true}));
    assert_eq!(at(&mut api, &mut app), was);
    assert!(!app.tool_dirty(ToolKind::Scenario));
}
