//! Package writes through anim.save on the animation editor's invented graph.

use super::*;
use anim_edit::{ClipKind, Operation, Source};
use ::content::package::{Kind as ItemKind, Maps};
use ::tags::anim_keys::Kind;

const TAG: &str = r"jmad:invented\stickman";

fn open(test: &str) -> (Temp, App, Api) {
    let t = Temp::new(test);
    let mut app = app(&t);
    let map = t.path("timeline.map");
    std::fs::write(&map, crate::api::anim::read_tests::read_map()).unwrap();
    app.dispatch(Action::OpenSource(map));
    import_tests::package(&t.path("data/packages/mine"), "mine");
    (t, app, Api::new())
}

/// Check the actual dock rectangles, including the tag header and sidebar.
/// The invented graph has no model, so the empty view must reserve its space too.
#[test]
fn motion_keeps_the_canvas_and_tracks_visible_at_both_window_sizes() {
    let (t, mut app, mut api) = open("motion-layout");
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"tag": TAG}));
    for [width, height] in [[1600, 1000], [1024, 700]] {
        let out = t.path(&format!("motion-{width}.png"));
        let params = json!({"size": [width, height], "out": out.display().to_string()});
        let got = match api.call(&mut app, m::SHELL_CAPTURE, params) {
            Ok(got) => got,
            Err(e) if e.code == code::NO_GPU => return,
            Err(e) => panic!("{e}"),
        };
        let windows = got["windows"].as_array().unwrap();
        let pane = |id: &str| -> [f32; 4] {
            let w = windows.iter().find(|w| w["name"].as_str().is_some_and(|s| s.ends_with(id)))
                .unwrap_or_else(|| panic!("missing {id} at {width}: {windows:?}"));
            serde_json::from_value(w["rect"].clone()).unwrap()
        };
        let view = pane("###screen-clip");
        let tracks = pane("###pane-clip-timeline");
        assert!(view[2] - view[0] >= 300.0 && view[3] - view[1] >= 140.0, "{view:?}");
        assert!(tracks[1] >= view[3] && tracks[3] <= height as f32, "{view:?} {tracks:?}");
        assert!(tracks[3] - tracks[1] >= 95.0 && tracks[0] <= view[0] && tracks[2] >= view[2], "{tracks:?}");
        if width == 1600 {
            let tree = pane("###pane-clip-bones");
            let side = pane("###pane-clip-properties");
            assert!(tree[2] <= view[0] && view[2] <= side[0] && side[2] <= width as f32, "{windows:?}");
        }
    }
}

#[test]
fn anim_save_updates_the_same_map_scoped_item_and_round_trips_keys() {
    let (t, mut app, mut api) = open("anim-save-update");
    let made = call(
        &mut api,
        &mut app,
        m::ANIM_NEW,
        json!({"tag": TAG, "name": "wave", "frames": 6}),
    );
    let doc = made["doc"].as_u64().unwrap();
    let status = |api: &mut Api, app: &mut App| {
        call(api, app, m::ANIM_READ, json!({"doc": doc, "keys": false}))["status"].clone()
    };
    assert_eq!(status(&mut api, &mut app)["state"], "new");
    let params = json!({"doc": doc, "action": "wave"});
    // No edit target: the save goes to Unsorted (`scratch`), and the
    // window's Save does too, without asking.
    let unsorted = call(&mut api, &mut app, m::ANIM_SAVE, params.clone());
    assert_eq!(unsorted["package"], "scratch", "{unsorted}");
    let scratch = t.path("data/packages/scratch");
    assert!(scratch.join(unsorted["source"].as_str().unwrap()).is_file());
    let action = Action::SaveAnimation {
        doc,
        placement: Some(crate::app::anim::DraftPlacement {
            action: "wave".into(),
            ..Default::default()
        }),
    };
    app.dispatch(action);
    assert!(app.edits.picker.is_none(), "nothing asks");
    app.dispatch(Action::ChooseEditTarget(crate::app::EditChoice::Existing("mine".into())));
    assert!(app.edits.picker.is_none());
    let dir = t.path("data/packages/mine");
    let saved = call(&mut api, &mut app, m::ANIM_SAVE, params.clone());
    let path = saved["source"].as_str().unwrap().to_owned();
    let before = std::fs::read(dir.join(&path)).unwrap();
    assert_eq!(saved["tag"], format!("tag:{TAG}"));
    assert_eq!(saved["item"], 0);
    assert!(path.ends_with(".anim.yaml"));
    // Saved while the keys are the saved ones; an edit after says so.
    let after_save = status(&mut api, &mut app);
    assert_eq!(after_save["state"], "saved");
    assert_eq!(after_save["in_package"], true);
    assert_eq!(after_save["saved"]["source"], saved["source"]);
    call(
        &mut api,
        &mut app,
        m::ANIM_KEY,
        json!({
            "doc": doc, "node": "arm", "channel": "translation", "frame": 3,
            "value": [0.25, 0.0, 1.5], "interp": "smooth"
        }),
    );
    assert_eq!(status(&mut api, &mut app)["state"], "edited_since_save");
    assert_eq!(call(&mut api, &mut app, m::ANIM_SAVE, params), saved);
    assert_eq!(status(&mut api, &mut app)["state"], "saved");
    let loaded = ::workspace::Loaded::from_dir(&dir).unwrap();
    assert_eq!(loaded.package.manifest.items.len(), 1);
    assert_eq!(loaded.package.manifest.items[0].kind, ItemKind::Animation);
    assert_eq!(
        loaded.package.manifest.items[0].maps,
        Maps::Names(vec![saved["map"].as_str().unwrap().to_owned()])
    );
    let bytes = loaded.files.get(&path).unwrap();
    assert_ne!(bytes, &before);
    let source = Source::parse(bytes).unwrap();
    assert!(matches!(
        &source.operation,
        Operation::Add { mode, class, weapon_type, action, kind: ClipKind::Base }
            if mode == "any" && class == "any" && weapon_type == "any" && action == "wave"
    ));
    let saved_doc = source.doc().unwrap();
    assert_eq!(
        saved_doc.key(1, Kind::Translation, 3),
        app.anim_doc(doc).unwrap().key(1, Kind::Translation, 3)
    );
    let lock = ::workspace::read_lock(&dir).unwrap().unwrap();
    assert_eq!(lock, loaded.package.lock);
    assert!(::workspace::check_package(&loaded).is_empty());
}

#[test]
fn anim_save_replaces_a_source_clip_and_refusals_leave_the_package_alone() {
    let (t, mut app, mut api) = open("anim-save-replace");
    let read = call(
        &mut api,
        &mut app,
        m::ANIM_READ,
        json!({"tag": TAG, "animation": "combat:idle"}),
    );
    let doc = read["doc"].as_u64().unwrap();
    let state = |api: &mut Api, app: &mut App| {
        call(api, app, m::ANIM_READ, json!({"doc": doc, "keys": false}))["status"]["state"].clone()
    };
    assert_eq!(state(&mut api, &mut app), "source");
    let params = json!({"doc": doc, "package": "mine"});
    let saved = call(&mut api, &mut app, m::ANIM_SAVE, params.clone());
    let dir = t.path("data/packages/mine");
    let source = dir.join(saved["source"].as_str().unwrap());
    let before = std::fs::read(&source).unwrap();
    assert!(matches!(
        Source::parse(&before).unwrap().operation,
        Operation::Replace { animation } if animation == "combat:idle"
    ));
    let changed_action = json!({"doc": doc, "package": "mine", "action": "other"});
    assert_eq!(
        code_of(api.call(&mut app, m::ANIM_SAVE, changed_action)),
        code::INVALID_PARAMS
    );
    assert_eq!(std::fs::read(&source).unwrap(), before);

    // The editor won't overwrite a file no item names that is not this clip.
    let items = || ::workspace::Loaded::from_dir(&dir).unwrap().package.manifest.items.len();
    import_tests::package(&dir, "mine");
    let theirs = String::from_utf8(before.clone()).unwrap().replace("combat:idle", "combat:other");
    for other in [theirs.as_str(), "somebody's notes"] {
        assert_ne!(other.as_bytes(), before);
        std::fs::write(&source, other).unwrap();
        assert_eq!(
            code_of(api.call(&mut app, m::ANIM_SAVE, params.clone())),
            code::REFUSED
        );
        assert_eq!(std::fs::read(&source).unwrap(), other.as_bytes());
        assert_eq!(items(), 0);
    }
    // The clip itself, left behind when its item was taken out, is taken up
    // again.
    std::fs::write(&source, &before).unwrap();
    assert_eq!(call(&mut api, &mut app, m::ANIM_SAVE, params), saved);
    assert_eq!(std::fs::read(&source).unwrap(), before);
    assert_eq!(items(), 1);
}
