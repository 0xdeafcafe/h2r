//! The shared Save action and the socket write the same package items.

use super::*;
use crate::app::{Doc, EditChoice, ToolKind};
use content::package::Kind;

#[test]
fn variant_rules_and_playlist_save_only_in_the_chosen_package() {
    let t = Temp::new("one-save");
    let mut app = app(&t);
    let mut api = Api::new();
    app.edits_to_target();
    call(&mut api, &mut app, m::DOC_OPEN, json!({"variant": {"new": "slayer"}}));
    let script = t.path("invented.rules");
    let script_text = "rules \"Invented\" 1\ntype slayer\nuses slayer\n";
    std::fs::write(&script, script_text).unwrap();
    call(&mut api, &mut app, m::RULES_OPEN, json!({"path": script}));
    let playlist = t.path("multiplayer_hopper.dat");
    let playlist_before = std::fs::read(&playlist).unwrap();
    call(&mut api, &mut app, m::DOC_OPEN, json!({"playlists": playlist}));

    for (doc, word) in [(Doc::Variant, "variant"), (Doc::Rules, "rules"), (Doc::Playlists, "playlists")] {
        assert_eq!(code_of(api.call(&mut app, m::DOC_SAVE, json!({"doc": word}))), code::NO_TARGET);
        app.dispatch(app.doc_save_action(doc).unwrap());
        assert!(app.edits.picker.is_some(), "{word}");
        app.dispatch(Action::ChooseEditTarget(EditChoice::Cancel));
        assert!(app.edits.picker.is_none(), "{word}");
    }

    app.dispatch(app.doc_save_action(Doc::Variant).unwrap());
    app.dispatch(Action::ChooseEditTarget(EditChoice::New("Save Here".into())));
    let dir = t.path("data/packages/save-here");
    assert_eq!(::workspace::Loaded::from_dir(&dir).unwrap().package.manifest.items.len(), 1);
    for word in ["variant", "rules", "playlists"] {
        let params = json!({"doc": word});
        let first = call(&mut api, &mut app, m::DOC_SAVE, params.clone());
        let second = call(&mut api, &mut app, m::DOC_SAVE, params);
        assert_eq!(first["path"], second["path"], "{word}");
        assert!(Path::new(first["path"].as_str().unwrap()).starts_with(&dir));
    }

    let loaded = ::workspace::Loaded::from_dir(&dir).unwrap();
    let kinds: Vec<_> = loaded.package.manifest.items.iter().map(|item| item.kind).collect();
    assert_eq!(kinds, [Kind::Variant, Kind::Rules, Kind::Playlist]);
    assert_eq!(::workspace::read_lock(&dir).unwrap().unwrap(), loaded.package.lock);
    assert_eq!(std::fs::read_to_string(script).unwrap(), script_text);
    assert_eq!(std::fs::read(playlist).unwrap(), playlist_before);
    assert!(!t.path("saves").exists());
    assert!(!app.rules.dirty());
    assert!(!app.tool_dirty(ToolKind::Variants));
    assert!(!app.tool_dirty(ToolKind::Playlists));
}

#[test]
fn the_unsaved_prompt_resumes_after_choosing_a_target_and_saving() {
    let t = Temp::new("save-prompt-target");
    let mut app = app(&t);
    app.edits_to_target();
    app.dispatch(Action::NewVariant(::variants::GameType::Slayer));
    app.dispatch(Action::NewVariant(::variants::GameType::Ctf));
    app.resolve(crate::app::Answer::Save);
    assert!(app.pending().is_some());
    assert!(app.edits.picker.is_some());
    app.dispatch(Action::ChooseEditTarget(EditChoice::New("Prompt Target".into())));
    assert!(app.pending().is_none());
    let loaded = ::workspace::Loaded::from_dir(&t.path("data/packages/prompt-target")).unwrap();
    assert_eq!(loaded.package.manifest.items.len(), 1);
    let editor = app.variants.as_ref().unwrap();
    assert_eq!(editor.current().unwrap().game_type(), ::variants::GameType::Ctf);
    assert!(editor.is_dirty());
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

    app.dispatch(app.doc_save_action(doc).unwrap());
    app.dispatch(Action::ChooseEditTarget(EditChoice::New("Pose Work".into())));
    let id = app.doc_id(doc);
    assert_eq!(id, "item:pose-work:0");
    assert!(!app.doc_dirty(doc));

    let dir = t.path("data/packages/pose-work");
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
fn the_grip_tools_draft_is_a_png_with_no_game_and_an_edit_changes_it() {
    let t = Temp::new("vr-grip-draft");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    let id = "item:vr:7";
    // No grip open: the Draft says so.
    assert_eq!(
        code_of(api.call(&mut app, m::BENCH_STAGE, json!({"view": "draft", "tool": "vr_grip"}))),
        code::NO_DOCUMENT
    );
    app.dispatch(Action::OpenAsset { asset: id.into(), map: None });
    let doc = app.front_doc().unwrap();

    let draw = |api: &mut Api, app: &mut App, name: &str| -> Vec<u8> {
        let out = t.path(name);
        let r = call(api, app, m::BENCH_STAGE, json!({"view": "draft", "tool": "vr_grip", "out": out}));
        assert_eq!(r["view"], "draft");
        assert_eq!(r["started"], false);
        assert!(r["draft"]["covered"].as_u64().unwrap() > 500);
        std::fs::read(r["draft"]["path"].as_str().unwrap()).unwrap()
    };
    let before = draw(&mut api, &mut app, "before.png");
    assert_eq!(&before[1..4], b"PNG");
    assert_eq!(draw(&mut api, &mut app, "again.png"), before);

    let mut draft = app.vr_grip(doc).unwrap().draft.clone();
    draft.grip.p[0] += 0.03;
    app.vr_grip_mut(doc).unwrap().edit(draft, false);
    assert_ne!(draw(&mut api, &mut app, "after.png"), before);
}
