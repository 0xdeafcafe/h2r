//! `pose.*` on the invented stickman (`api::anim::tests::anim_map`: a
//! `bipd` whose model has `body` at the root and `arm` one unit along x,
//! no talk overlay, no jaw and no sound).

use super::*;

const BIPED: &str = r"bipd:invented\stickman";

fn open(test: &str) -> (Temp, App, Api) {
    let t = Temp::new(test);
    let mut app = app(&t);
    let map = t.path("pose.map");
    std::fs::write(&map, crate::api::anim::tests::anim_map(true)).unwrap();
    app.dispatch(Action::OpenSource(map));
    (t, app, Api::new())
}

fn bone<'a>(got: &'a Value, name: &str) -> &'a Value {
    got["bones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == name)
        .unwrap_or_else(|| panic!("no {name}: {got}"))
}

fn close(a: &Value, b: &[f64]) -> bool {
    let a = a.as_array().unwrap();
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.as_f64().unwrap() - y).abs() < 1e-3)
}

#[test]
fn pose_open_lists_the_characters_and_brings_the_page_forward() {
    let (_t, mut app, mut api) = open("pose-open");
    let listed = call(&mut api, &mut app, m::POSE_OPEN, json!({}));
    let characters = listed["characters"].as_array().unwrap();
    assert!(characters.iter().any(|c| c["tag"] == BIPED && c["group"] == "bipd"), "{listed}");
    assert_eq!(listed["character"], Value::Null, "nothing opened without a character");

    let opened = call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    assert_eq!(opened["character"]["tag"], BIPED, "{opened}");
    assert_eq!(opened["character"]["bones"], 2, "{opened}");
    let tabs = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
    assert_eq!(tabs["frame"]["front"], "pose", "{tabs}");

    let e = api.call(&mut app, m::POSE_OPEN, json!({"character": r"jmad:invented\stickman"})).unwrap_err();
    assert!(e.code == code::REFUSED || e.code == code::INVALID_PARAMS, "{e}");
}

#[test]
fn the_stage_rows_change_the_backdrop_without_touching_the_pose() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let (_t, mut app, mut api) = open("pose-stage-rows");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    call(&mut api, &mut app, m::POSE_SELECT, json!({"node":"arm"}));
    let before = call(&mut api, &mut app, m::POSE_GET, json!({}));
    let mut h = Headless::new([1600.0, 1000.0], 1.0).unwrap();
    h.frames(&mut app, 4).unwrap();
    // The light and the background are at the foot of Properties, which is
    // longer than its pane.
    for id in ["###rig-backdrop", "###menu-rig-backdrop-5", "###rig-stage-edit"] {
        if !id.starts_with("###menu") {
            h.into_sight(&mut app, "pane-rig-properties", id);
        }
        h.step(&mut app, &Step::Click(id.into(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
    }
    assert_eq!(app.pose.background.kind, crate::app::pose_background::Kind::Transparent);
    assert!(h.scene.items.iter().any(|item| item.label.contains("pose-background-kind")));
    let after = call(&mut api, &mut app, m::POSE_GET, json!({}));
    assert_eq!(after["bones"], before["bones"]);
    assert_eq!(after["can_undo"], before["can_undo"]);
}

#[test]
fn pose_get_answers_the_stickman_at_rest_and_refuses_with_no_character() {
    let (_t, mut app, mut api) = open("pose-get");
    let e = api.call(&mut app, m::POSE_GET, json!({})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");

    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let got = call(&mut api, &mut app, m::POSE_GET, json!({}));
    let arm = bone(&got, "arm");
    assert_eq!(arm["parent"], 0, "{arm}");
    assert_eq!(arm["depth"], 1, "{arm}");
    assert_eq!(arm["opposite"], Value::Null, "the stickman has no sides");
    assert_eq!(arm["posed"], json!({"rotation": false, "translation": false}));
    assert!(close(&arm["rotation"], &[0.0, 0.0, 0.0, 1.0]), "{arm}");
    assert!(close(&arm["translation"], &[1.0, 0.0, 0.0]), "{arm}");
    assert_eq!(got["can_undo"], false, "{got}");
    assert_eq!(got["mouth"]["drive"], "none", "{got}");
}

#[test]
fn pose_set_turns_a_bone_as_one_step_and_pose_undo_takes_it_back() {
    let (_t, mut app, mut api) = open("pose-set");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    call(&mut api, &mut app, m::POSE_SET, json!({"node": "arm", "angles": [90.0, 0.0, 0.0], "select": true}));
    let got = call(&mut api, &mut app, m::POSE_GET, json!({}));
    let arm = bone(&got, "arm");
    assert_eq!(arm["posed"]["rotation"], true, "{arm}");
    assert!((arm["angles"][0].as_f64().unwrap() - 90.0).abs() < 1e-2, "{arm}");
    assert_eq!(got["selected"], 1, "{got}");
    assert_eq!(got["can_undo"], true, "{got}");

    // By index, a translation.
    call(&mut api, &mut app, m::POSE_SET, json!({"node": 1, "translation": [1.0, 0.5, 0.0]}));
    let undone = call(&mut api, &mut app, m::POSE_UNDO, json!({}));
    assert_eq!(undone["moved"], true, "{undone}");
    let got = call(&mut api, &mut app, m::POSE_GET, json!({}));
    assert_eq!(bone(&got, "arm")["posed"], json!({"rotation": true, "translation": false}));
    let redone = call(&mut api, &mut app, m::POSE_UNDO, json!({"redo": true}));
    assert_eq!((redone["moved"].clone(), redone["can_redo"].clone()), (json!(true), json!(false)));

    let e = api.call(&mut app, m::POSE_SET, json!({"node": "tail", "angles": [1.0, 0.0, 0.0]})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
    let e = api.call(&mut app, m::POSE_SET, json!({"node": "arm"})).unwrap_err();
    assert!(e.code == code::REFUSED || e.code == code::INVALID_PARAMS, "{e}");
    let e = api.call(&mut app, m::POSE_SET, json!({"node": "arm", "angles": [1.0, 2.0]})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
}

#[test]
fn pose_reset_puts_one_bone_or_the_whole_pose_back_at_rest() {
    let (_t, mut app, mut api) = open("pose-reset");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    call(&mut api, &mut app, m::POSE_SET, json!({"node": "body", "angles": [10.0, 0.0, 0.0]}));
    call(&mut api, &mut app, m::POSE_SET, json!({"node": "arm", "angles": [30.0, 0.0, 0.0]}));
    call(&mut api, &mut app, m::POSE_RESET, json!({"node": "arm"}));
    let got = call(&mut api, &mut app, m::POSE_GET, json!({}));
    assert_eq!(bone(&got, "arm")["posed"]["rotation"], false, "{got}");
    assert_eq!(bone(&got, "body")["posed"]["rotation"], true, "{got}");
    call(&mut api, &mut app, m::POSE_RESET, json!({}));
    let got = call(&mut api, &mut app, m::POSE_GET, json!({}));
    assert_eq!(bone(&got, "body")["posed"]["rotation"], false, "{got}");
}

#[test]
fn pose_mirror_refuses_a_bone_with_no_side_and_reflects_the_whole_pose() {
    let (_t, mut app, mut api) = open("pose-mirror");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    call(&mut api, &mut app, m::POSE_SET, json!({"node": "arm", "angles": [45.0, 0.0, 0.0]}));
    let e = api.call(&mut app, m::POSE_MIRROR, json!({"node": "arm"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
    assert!(e.message.contains("other side"), "{e}");
    let mirrored = call(&mut api, &mut app, m::POSE_MIRROR, json!({}));
    assert_eq!(mirrored["wrote"], json!(["body", "arm"]), "{mirrored}");
    let got = call(&mut api, &mut app, m::POSE_GET, json!({}));
    let yaw = bone(&got, "arm")["angles"][0].as_f64().unwrap();
    assert!((yaw + 45.0).abs() < 1e-2, "a turn about z reflects to its opposite: {got}");
}

#[test]
fn pose_presets_save_list_and_apply_by_bone_name() {
    let (t, mut app, mut api) = open("pose-presets");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let e = api.call(&mut app, m::POSE_PRESET_SAVE, json!({"name": "rest"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "nothing posed: {e}");
    call(&mut api, &mut app, m::POSE_SET, json!({"node": "arm", "angles": [0.0, 60.0, 0.0]}));
    let saved = call(&mut api, &mut app, m::POSE_PRESET_SAVE, json!({"name": "wave"}));
    assert_eq!(saved["bones"], 1, "{saved}");
    assert!(saved["path"].as_str().unwrap().starts_with(&t.path("data").display().to_string()), "{saved}");
    let listed = call(&mut api, &mut app, m::POSE_PRESETS, json!({}));
    assert_eq!(listed["presets"], json!([{"name": "wave", "from": r"invented\stickman", "bones": ["arm"]}]), "{listed}");

    call(&mut api, &mut app, m::POSE_RESET, json!({}));
    let applied = call(&mut api, &mut app, m::POSE_PRESET_APPLY, json!({"name": "Wave"}));
    assert_eq!(applied, json!({"bones": 1, "missing": []}));
    let got = call(&mut api, &mut app, m::POSE_GET, json!({}));
    assert!((bone(&got, "arm")["angles"][1].as_f64().unwrap() - 60.0).abs() < 1e-2, "{got}");
    let e = api.call(&mut app, m::POSE_PRESET_APPLY, json!({"name": "no such"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
    assert_eq!(call(&mut api, &mut app, m::POSE_PRESET_DELETE, json!({"name": "wave"})), json!({"deleted": "wave"}));
    assert_eq!(call(&mut api, &mut app, m::POSE_PRESETS, json!({}))["presets"], json!([]));
    let e = api.call(&mut app, m::POSE_PRESET_DELETE, json!({"name": "wave"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
}

#[test]
fn pose_panel_asks_for_a_pane_and_sets_the_tools() {
    let (_t, mut app, mut api) = open("pose-panel");
    let got = call(&mut api, &mut app, m::POSE_PANEL, json!({"show": "poses", "tool": "move", "space": "world", "bones_hidden": true}));
    assert_eq!(got, json!({"bench": "pose", "show": "poses", "picker": false, "tool": "move", "space": "world", "bones_hidden": true}));
    let e = api.call(&mut app, m::POSE_PANEL, json!({"show": "drawer"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
}

#[test]
fn a_clips_first_frame_is_a_pose() {
    let (_t, mut app, mut api) = open("pose-clips");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let clips = call(&mut api, &mut app, m::POSE_CLIPS, json!({"query": "idle"}));
    assert_eq!(clips["clips"][0]["name"], "combat:idle", "{clips}");
    let got = call(&mut api, &mut app, m::POSE_CLIP_APPLY, json!({"name": "combat:idle"}));
    assert!(got["bones"].as_u64().unwrap() > 0, "{got}");
    let e = api.call(&mut app, m::POSE_CLIP_APPLY, json!({"name": "swim"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
}

/// The `.anim.yaml` a save's reply names, in the package under `dir`.
fn clip_source(dir: &std::path::Path, saved: &Value) -> anim_edit::Source {
    let bytes = std::fs::read(dir.join(saved["source"].as_str().unwrap())).unwrap();
    anim_edit::Source::parse(&bytes).unwrap()
}

#[test]
fn pose_animation_save_holds_the_pose_in_one_package_item_per_name() {
    let (t, mut app, mut api) = open("pose-clip");
    import_tests::package(&t.path("data/packages/mine"), "mine");
    let dir = t.path("data/packages/mine");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let e = api.call(&mut app, m::POSE_ANIMATION_SAVE, json!({"name": "Big Wave", "package": "mine"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "nothing posed: {e}");

    call(&mut api, &mut app, m::POSE_SET, json!({"node": "arm", "angles": [90.0, 0.0, 0.0]}));
    let saved = call(&mut api, &mut app, m::POSE_ANIMATION_SAVE, json!({"name": "Big Wave", "frames": 45, "package": "mine"}));
    assert_eq!((saved["package"].clone(), saved["tag"].clone()), (json!("mine"), json!(r"tag:jmad:invented\stickman")), "{saved}");
    assert_eq!((saved["action"].clone(), saved["frames"].clone(), saved["bones"].clone()), (json!("big_wave"), json!(45), json!(1)), "{saved}");
    let source = clip_source(&dir, &saved);
    assert_eq!((source.name.as_str(), source.frames, source.channels.len()), ("Big Wave", 45, 1));
    let anim_edit::Operation::Add { mode, action, kind, .. } = &source.operation else { panic!("{source:?}") };
    assert_eq!((mode.as_str(), action.as_str(), *kind), ("any", "big_wave", anim_edit::ClipKind::Base));
    let keys = &source.channels[0].keys;
    assert_eq!((keys.len(), keys[0].frame), (1, 0));
    assert!((keys[0].value[2].abs() - 0.5f32.sqrt()).abs() < 1e-3, "a quarter turn about z: {keys:?}");

    // The draft is the Clip screen's, saved, and no step of the pose.
    let doc = saved["doc"].clone();
    let read = call(&mut api, &mut app, m::ANIM_READ, json!({"doc": doc, "keys": false}));
    assert_eq!(read["status"]["state"], "saved", "{read}");
    let got = call(&mut api, &mut app, m::POSE_GET, json!({}));
    assert!(got["undo_step"].as_str().unwrap().starts_with("Rotate"), "{got}");

    // The same name writes the same item; another adds one.
    call(&mut api, &mut app, m::POSE_SET, json!({"node": "body", "angles": [0.0, 20.0, 0.0]}));
    let again = call(&mut api, &mut app, m::POSE_ANIMATION_SAVE, json!({"name": "Big Wave", "package": "mine"}));
    assert_eq!((again["doc"].clone(), again["item"].clone(), again["bones"].clone()), (doc.clone(), saved["item"].clone(), json!(2)), "{again}");
    assert_eq!(clip_source(&dir, &again).frames, 30);
    let other = call(&mut api, &mut app, m::POSE_ANIMATION_SAVE, json!({"name": "bow", "action": "bow_low", "package": "mine"}));
    assert_ne!(other["item"], again["item"], "{other}");
    let items = ::workspace::Loaded::from_dir(&dir).unwrap().package.manifest.items;
    assert_eq!(items.len(), 2);

    // Undo is the pose's alone.
    call(&mut api, &mut app, m::POSE_UNDO, json!({}));
    let got = call(&mut api, &mut app, m::POSE_GET, json!({}));
    assert_eq!(bone(&got, "body")["posed"]["rotation"], false, "{got}");
    assert_eq!(bone(&got, "arm")["posed"]["rotation"], true, "{got}");
    assert_eq!(clip_source(&dir, &again).channels.len(), 2, "the saved clip stands");
}

#[test]
fn pose_animation_save_refuses_a_name_taken_and_a_clip_edited_since() {
    let (t, mut app, mut api) = open("pose-clip-refused");
    import_tests::package(&t.path("data/packages/mine"), "mine");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    call(&mut api, &mut app, m::POSE_SET, json!({"node": "arm", "angles": [45.0, 0.0, 0.0]}));
    let refused = |app: &mut App, api: &mut Api, params: Value, code: i64, why: &str| {
        let e = api.call(app, m::POSE_ANIMATION_SAVE, params.clone()).unwrap_err();
        assert_eq!(e.code, code, "{params}: {e}");
        assert!(e.message.contains(why), "{params}: {e}");
    };
    refused(&mut app, &mut api, json!({"name": "combat:idle", "action": "idle", "package": "mine"}), code::REFUSED, "an animation named");
    refused(&mut app, &mut api, json!({"name": "!?", "package": "mine"}), code::INVALID_PARAMS, "action");
    refused(&mut app, &mut api, json!({"name": "wave", "frames": 0, "package": "mine"}), code::INVALID_PARAMS, "frames");
    // A save that fails leaves no draft behind.
    refused(&mut app, &mut api, json!({"name": "wave", "package": "nowhere"}), code::INVALID_PARAMS, "nowhere");
    let graph = app.pose_character().unwrap().graph;
    assert!(app.anim_docs(graph).is_empty());

    let made = call(&mut api, &mut app, m::POSE_ANIMATION_SAVE, json!({"name": "wave", "package": "mine"}));
    call(
        &mut api,
        &mut app,
        m::ANIM_KEY,
        json!({"doc": made["doc"], "node": "arm", "channel": "translation", "frame": 3, "value": [0.25, 0.0, 1.5]}),
    );
    refused(&mut app, &mut api, json!({"name": "wave", "package": "mine"}), code::REFUSED, "was edited");
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

#[test]
fn a_strangers_clip_is_matched_and_becomes_one_of_his() {
    let (t, mut app, mut api) = open("pose-match");
    import_tests::package(&t.path("data/packages/mine"), "mine");
    let dir = t.path("data/packages/mine");
    let file = crate::api::anim::transfer_tests::gltf(&t.0, ["Body", "Arm"], 2);
    let e = api.call(&mut app, m::POSE_MATCH, json!({"file": file})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "nobody to match it to: {e}");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let e = api.call(&mut app, m::POSE_MATCH, json!({})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "no clip: {e}");

    // Only the bone that moves is asked for, and it is found by its name.
    let got = call(&mut api, &mut app, m::POSE_MATCH, json!({"file": file}));
    assert_eq!((got["clips"].clone(), got["frames"].clone(), got["name"].clone()), (json!(["wave0", "wave1"]), json!(4), json!("wave0")), "{got}");
    let row = json!({"index": 1, "from": "Arm", "to": "arm", "why": "name", "because": "Same name", "follow": null});
    assert_eq!((got["rows"].clone(), got["matched"].clone(), got["refused"].clone()), (json!([row]), json!(1), json!(null)), "{got}");
    assert_eq!(app.pose.bench.id(), "match");
    let e = api.call(&mut app, m::POSE_MATCH, json!({"select": "Body"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let got = call(&mut api, &mut app, m::POSE_MATCH, json!({"select": "Arm"}));
    assert_eq!(got["selected"], "Arm");
    assert_eq!(app.pose.matching.picked, Some(1));

    // He is drawn in it, at the frame asked for, and his pose is as it was.
    // The file's z is his x.
    let up = |app: &mut App| {
        let world = app.pose_drawn().unwrap().pose.nodes[1].world.unwrap();
        [world[2][0], world[2][1], world[2][2]]
    };
    let first = up(&mut app);
    call(&mut api, &mut app, m::POSE_MATCH, json!({"frame": 3}));
    let last = up(&mut app);
    assert!(dot(&first, &last).abs() < 1e-3 && dot(&first, &first) > 0.99, "a quarter turn: {first:?} {last:?}");
    assert_eq!(call(&mut api, &mut app, m::POSE_GET, json!({}))["can_undo"], false);

    let made = call(&mut api, &mut app, m::POSE_MATCH, json!({"name": "posing:wave", "make": true, "package": "mine"}));
    let made = &made["made"];
    assert_eq!((made["package"].clone(), made["action"].clone(), made["frames"].clone(), made["bones"].clone()), (json!("mine"), json!("wave"), json!(4), json!(1)), "{made}");
    let source = clip_source(&dir, made);
    let anim_edit::Operation::Add { mode, action, .. } = &source.operation else { panic!("{source:?}") };
    assert_eq!((source.name.as_str(), mode.as_str(), action.as_str()), ("posing:wave", "posing", "wave"));
    let keys = &source.channels[0].keys;
    let half = dot(&keys[0].value, &keys[keys.len() - 1].value).abs();
    assert!((half - 0.5f32.sqrt()).abs() < 1e-3, "a quarter turn from the first to the last: {keys:?}");

    // The same name again is the same clip.
    let again = call(&mut api, &mut app, m::POSE_MATCH, json!({"walks": false, "make": true, "package": "mine"}));
    assert_eq!((again["made"]["doc"].clone(), again["made"]["item"].clone(), again["walks"].clone()), (made["doc"].clone(), made["item"].clone(), json!(false)), "{again}");
    let e = api.call(&mut app, m::POSE_MATCH, json!({"name": "combat:idle", "make": true, "package": "mine"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
}

#[test]
fn a_bone_picked_for_a_clip_is_kept_for_the_next_one() {
    let (t, mut app, mut api) = open("pose-match-kept");
    let file = crate::api::anim::transfer_tests::gltf(&t.0, ["Body", "Arm"], 1);
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let row = |got: &Value| (got["rows"][0]["to"].clone(), got["rows"][0]["why"].clone());

    // Left out, there is nothing to make a clip of.
    let got = call(&mut api, &mut app, m::POSE_MATCH, json!({"file": file, "pairs": [{"from": "Arm", "to": null}]}));
    assert_eq!((row(&got), got["matched"].clone()), ((json!(null), json!("choice")), json!(0)), "{got}");
    assert!(got["refused"].is_string(), "{got}");
    let e = api.call(&mut app, m::POSE_MATCH, json!({"make": true})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");

    // Another Studio on the same data has the choice, and it can be taken
    // back, or every one forgotten.
    let map = t.path("pose.map");
    let mut next = super::app(&t);
    next.dispatch(Action::OpenSource(map));
    call(&mut api, &mut next, m::POSE_OPEN, json!({"character": BIPED}));
    let got = call(&mut api, &mut next, m::POSE_MATCH, json!({"file": file}));
    assert_eq!(row(&got), (json!(null), json!("choice")), "{got}");
    let got = call(&mut api, &mut next, m::POSE_MATCH, json!({"pairs": [{"from": 1}]}));
    assert_eq!(row(&got), (json!("arm"), json!("name")), "{got}");
    let got = call(&mut api, &mut next, m::POSE_MATCH, json!({"pairs": [{"from": "Arm", "to": "body"}]}));
    assert_eq!(row(&got), (json!("body"), json!("choice")), "{got}");
    let got = call(&mut api, &mut next, m::POSE_MATCH, json!({"again": true}));
    assert_eq!(row(&got), (json!("arm"), json!("name")), "{got}");

    for bad in [json!({"pairs": [{"from": "Tail"}]}), json!({"pairs": [{"from": "Body"}]}), json!({"pairs": [{"from": "Arm", "to": "tail"}]}), json!({"fits": "loosely"}), json!({"clip": 4})] {
        let e = api.call(&mut next, m::POSE_MATCH, bad.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}: {e}");
    }
}

/// Undo in Match takes no step of something behind it.
#[test]
fn undo_leaves_the_pose_alone_while_a_clip_is_matched() {
    let (_t, mut app, mut api) = open("pose-match-undo");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    call(&mut api, &mut app, m::POSE_SET, json!({"node": "arm", "angles": [90.0, 0.0, 0.0]}));
    assert!(app.can_undo());
    call(&mut api, &mut app, m::POSE_PANEL, json!({"bench": "match"}));
    assert!(!app.can_undo() && !app.pose_in_front());
    call(&mut api, &mut app, m::POSE_PANEL, json!({"bench": "pose"}));
    assert!(app.can_undo());
}

#[test]
fn pose_brow_is_refused_for_a_skeleton_without_brow_bones() {
    let (_t, mut app, mut api) = open("pose-brow");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    for params in [json!({}), json!({"weight": 0.5})] {
        let e = api.call(&mut app, m::POSE_BROW, params).unwrap_err();
        assert_eq!(e.code, code::REFUSED, "{e}");
        assert!(e.message.contains("brow"), "{e}");
    }
    for params in [json!({"weight": 1.5}), json!({"weight": 0.5, "side": "top"})] {
        let e = api.call(&mut app, m::POSE_BROW, params).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
    }
    let got = call(&mut api, &mut app, m::POSE_GET, json!({}));
    assert_eq!(got["can_undo"], false, "no step was made: {got}");
}

/// He is put in no look his model lacks, and stays on the page.
#[test]
fn pose_open_refuses_a_look_the_model_lacks() {
    let (_t, mut app, mut api) = open("pose-wears");
    let e = api.call(&mut app, m::POSE_OPEN, json!({"character": BIPED, "wears": "no such look"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
    let got = call(&mut api, &mut app, m::POSE_OPEN, json!({}));
    assert!(got["character"]["looks"].is_array(), "{got}");
    assert!(app.pose_worn().is_empty());
}

/// The same of its hands, which have no fingers, and of its eyes.
#[test]
fn pose_curl_and_blink_say_why_not() {
    let (_t, mut app, mut api) = open("pose-curl");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let got = call(&mut api, &mut app, m::POSE_CURL, json!({}));
    for (hand, side) in got["hands"].as_array().unwrap().iter().zip(["left", "right"]) {
        assert_eq!((hand["side"].as_str(), hand["amount"].is_null()), (Some(side), true), "{got}");
        assert!(hand["why"].is_string(), "{got}");
    }
    for (method, params) in [
        (m::POSE_CURL, json!({"amount": 0.5})),
        (m::POSE_CURL, json!({"grip": "none"})),
        (m::POSE_BLINK, json!({"amount": 0.5})),
        (m::POSE_BLINK, json!({})),
    ] {
        let e = api.call(&mut app, method, params).unwrap_err();
        assert_eq!(e.code, code::REFUSED, "{e}");
    }
    for (method, params) in [
        (m::POSE_CURL, json!({"amount": 1.5})),
        (m::POSE_CURL, json!({"amount": 0.5, "side": "top"})),
        (m::POSE_CURL, json!({"amount": 0.5, "grip": "Rifle"})),
        (m::POSE_BLINK, json!({"amount": -1})),
    ] {
        let e = api.call(&mut app, method, params).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
    }
    let got = call(&mut api, &mut app, m::POSE_GET, json!({}));
    assert_eq!(got["can_undo"], false, "no step was made: {got}");
}

/// The picker's picture of a character, drawn on the worker from the
/// source's map, no character opened for it.
#[test]
fn pose_thumbnail_draws_a_listed_character_or_says_why_not() {
    let (t, mut app, mut api) = open("pose-thumbnail");
    let row = loop {
        let listed = call(&mut api, &mut app, m::POSE_CHARACTERS, json!({"query": "stickman"}));
        if listed["reading"] == false {
            break listed["maps"][0].clone();
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let object = row["characters"][0]["object"].clone();
    let out = t.path("thumb.png");
    let got = call(&mut api, &mut app, m::POSE_THUMBNAIL, json!({"map": row["map"], "object": object, "path": out.display().to_string()}));
    assert_eq!(app.pose.character, None, "nothing opened");
    if got["state"] == "failed" && got["why"].as_str().unwrap().contains("no renderer") {
        return;
    }
    assert_eq!((got["state"].clone(), got["width"].clone(), got["height"].clone()), (json!("ready"), json!(88), json!(88)), "{got}");
    assert!(out.is_file());

    // A tag with no model has none, and the picker keeps its glyph.
    let none = call(&mut api, &mut app, m::POSE_THUMBNAIL, json!({"map": row["map"], "object": "0x00000001"}));
    assert_eq!((none["state"].clone(), none["png"].clone()), (json!("failed"), Value::Null), "{none}");
    let e = api.call(&mut app, m::POSE_THUMBNAIL, json!({"map": row["map"], "object": "chief"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
}

#[test]
fn pose_mouth_takes_a_weight_and_the_stickman_has_nothing_to_move() {
    let (_t, mut app, mut api) = open("pose-mouth");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let got = call(&mut api, &mut app, m::POSE_MOUTH, json!({"weight": 0.5}));
    assert_eq!(got["drive"], "none", "{got}");
    let e = api.call(&mut app, m::POSE_MOUTH, json!({"weight": 1.5})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
    // A tag that is no sound.
    let e = api.call(&mut app, m::POSE_LIPSYNC, json!({"sound": BIPED, "at_ms": 0})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
}

#[test]
fn pose_render_draws_the_stickman_or_says_why_not() {
    let (t, mut app, mut api) = open("pose-render");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let out = t.path("out/front.png");
    let got = call(
        &mut api,
        &mut app,
        m::POSE_RENDER,
        json!({"path": out.display().to_string(), "view": "front", "size": [160, 120]}),
    );
    match got["png"].as_str() {
        Some(png) => {
            assert!(std::path::Path::new(png).is_file(), "{got}");
            assert_eq!((got["width"].clone(), got["height"].clone()), (json!(160), json!(120)));
            assert!(got["covered"].as_u64().unwrap() > 0, "the stickman covers some of it: {got}");
            // The invented map has no default.xbe: the game's renderer cannot
            // load the stickman, and the preview draws it, saying why.
            assert_eq!(got["quality"], "preview", "{got}");
            assert!(got["notes"].to_string().contains("shown in preview quality"), "{got}");
        }
        None => assert!(got["notes"].to_string().contains("renderer"), "{got}"),
    }
    let e = api.call(&mut app, m::POSE_RENDER, json!({"view": "top"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
}

#[test]
fn pose_light_picks_edits_saves_and_resets_the_stage_rig() {
    let (t, mut app, mut api) = open("pose-light");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let listed = call(&mut api, &mut app, m::POSE_LIGHTS, json!({}));
    assert_eq!(listed["presets"].as_array().map(Vec::len), Some(crate::app::stage_light::PRESETS.len()), "{listed}");
    assert_eq!(listed["current"]["name"], "Studio", "the stage starts on Studio: {listed}");
    assert_eq!(listed["saved"], json!([]), "{listed}");

    let dusk = call(&mut api, &mut app, m::POSE_LIGHT, json!({"preset": "dusk"}));
    assert_eq!((dusk["name"].clone(), dusk["preset"].clone()), (json!("Dusk"), json!("dusk")), "{dusk}");
    let edited = call(&mut api, &mut app, m::POSE_LIGHT, json!({"fill": {"strength": 5.0, "colour": [0.2, 0.4, 0.6]}, "exposure": -9.0}));
    assert_eq!(edited["name"], "Dusk (changed)", "{edited}");
    assert_eq!(edited["preset"], Value::Null, "{edited}");
    assert_eq!(edited["rig"]["fill"]["strength"], 2.0, "the fill clamps to 2: {edited}");
    assert_eq!(edited["rig"]["exposure"], -3.0, "the exposure clamps to -3: {edited}");

    let saved = call(&mut api, &mut app, m::POSE_LIGHT, json!({"save_as": "Blue dusk"}));
    assert_eq!(saved["name"], "Blue dusk", "{saved}");
    let file = t.path("data").join(crate::app::stage_light::LIGHTS_FILE);
    assert_eq!(saved["saved"].as_str().map(std::path::PathBuf::from), Some(file.clone()), "the rig is saved under the test's data root: {saved}");
    assert!(file.is_file(), "{}", file.display());
    let listed = call(&mut api, &mut app, m::POSE_LIGHTS, json!({}));
    assert_eq!(listed["saved"][0]["name"], "Blue dusk", "{listed}");

    let reset = call(&mut api, &mut app, m::POSE_LIGHT, json!({"preset": "studio", "key": {"yaw": 10.0}, "reset": true}));
    assert_eq!(reset["name"], "Studio (changed)", "reset comes before the fields: {reset}");
    let back = call(&mut api, &mut app, m::POSE_LIGHT, json!({"reset": true}));
    assert_eq!(back["name"], "Studio", "{back}");
    let again = call(&mut api, &mut app, m::POSE_LIGHT, json!({"preset": "blue dusk"}));
    assert_eq!(again["name"], "Blue dusk", "a saved rig by name in any case: {again}");

    for bad in [json!({"save_as": "Flat"}), json!({"preset": "disco"}), json!({"key": {"hue": 1.0}})] {
        let e = api.call(&mut app, m::POSE_LIGHT, bad.clone()).unwrap_err();
        assert!(e.code == code::REFUSED || e.code == code::INVALID_PARAMS, "{bad}: {e}");
    }
    let e = api.call(&mut app, m::POSE_RENDER, json!({"light": "disco"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
}

#[test]
fn pose_background_sets_each_kind_and_keeps_the_others_settings() {
    let (_t, mut app, mut api) = open("pose-background");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let first = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({}));
    assert_eq!(first["kind"], "grid", "the stage starts on the shared preview grid: {first}");
    assert_eq!(first["floor_shown"], true, "{first}");
    assert_eq!(first["chip"], "stage", "the Colour starts on the stage's own: {first}");

    let green = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"kind": "colour", "colour": "green"}));
    assert_eq!((green["kind"].as_str(), green["chip"].as_str()), (Some("colour"), Some("green")), "{green}");
    let own = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"colour": [0.2, 0.3, 0.4]}));
    assert_eq!(own["chip"], Value::Null, "a colour of its own is no chip: {own}");
    let sweep = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"kind": "Studio", "shadow": 3.0, "floor_shown": false, "wall": [0.5, 0.5, 0.5]}));
    assert_eq!(sweep["kind"], "studio", "a kind by its label: {sweep}");
    assert_eq!(sweep["shadow"], 1.0, "the shadow clamps to 1: {sweep}");
    assert_eq!(sweep["floor_shown"], false, "{sweep}");
    let colour = sweep["colour"].as_array().map(|c| c.iter().filter_map(Value::as_f64).map(|v| (v * 10.0).round() / 10.0).collect::<Vec<_>>());
    assert_eq!(colour, Some(vec![0.2, 0.3, 0.4]), "the Colour kind keeps its colour while the sweep shows: {sweep}");
    let got = call(&mut api, &mut app, m::POSE_GET, json!({}));
    assert_eq!(got["view"]["background"]["kind"], "studio", "{got}");
    let back = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"reset": true}));
    assert_eq!(back, first, "reset is the stage's own");

    for bad in [json!({"kind": "space"}), json!({"colour": "teal"}), json!({"floor": [1.0]}), json!({"floor_shown": 1})] {
        let e = api.call(&mut app, m::POSE_BACKGROUND, bad.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}: {e}");
    }
    let e = api.call(&mut app, m::POSE_RENDER, json!({"background": "space"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
}

#[test]
fn pose_skies_list_the_source_s_maps_and_the_sky_is_the_character_s_until_one_is_picked() {
    let (_t, mut app, mut api) = open("pose-skies");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let skies = call(&mut api, &mut app, m::POSE_SKIES, json!({}));
    assert!(skies["groups"].is_array(), "{skies}");
    let first = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"kind": "sky"}));
    assert_eq!(first["kind"], "sky", "{first}");
    assert_eq!(first["sky_picked"], false, "the character's own map's sky: {first}");
    assert_eq!(first["sky"], skies["current"], "{first} {skies}");
    let e = api.call(&mut app, m::POSE_BACKGROUND, json!({"sky": "nowhere"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
    let e = api.call(&mut app, m::POSE_BACKGROUND, json!({"sky": 3})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
    if let Some(map) = app.maps().first().cloned() {
        let picked = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"sky": map.to_uppercase()}));
        assert_eq!((picked["sky"].as_str(), picked["sky_picked"].as_bool()), (Some(map.as_str()), Some(true)), "a map by name in any case: {picked}");
        let back = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"sky": null}));
        assert_eq!(back["sky_picked"], false, "{back}");
    }
    // The sky's turn: degrees, wrapped to -180..180; null leaves it to the sky.
    let turned = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"turn": 400.0}));
    assert_eq!(turned["sky_turn"], 40.0, "{turned}");
    let own = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"turn": null}));
    assert_eq!(own["sky_turn"], Value::Null, "{own}");
    let e = api.call(&mut app, m::POSE_BACKGROUND, json!({"turn": "left"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
    call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"turn": -90.0}));
    let reset = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"reset": true}));
    assert_eq!((reset["kind"].as_str(), reset["sky_picked"].as_bool()), (Some("grid"), Some(false)), "{reset}");
    assert_eq!(reset["sky_turn"], Value::Null, "reset leaves the turn to the sky: {reset}");
}

#[test]
fn pose_level_takes_a_map_a_spot_a_facing_and_its_light() {
    let (_t, mut app, mut api) = open("pose-level");
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let level = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"kind": "Level", "facing": 400.0, "level_light": false}));
    assert_eq!((level["kind"].as_str(), level["level_picked"].as_bool()), (Some("level"), Some(false)), "the character's own map's level: {level}");
    assert_eq!((level["level_facing"].as_f64(), level["level_light"].as_bool()), (Some(40.0), Some(false)), "{level}");
    assert_eq!(level["spot"], Value::Null, "the level's first spot until one is picked: {level}");
    for bad in [json!({"facing": "left"}), json!({"level": "nowhere"}), json!({"level": 3}), json!({"spot": 3}), json!({"level_light": 1})] {
        let e = api.call(&mut app, m::POSE_BACKGROUND, bad.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}: {e}");
    }
    let e = api.call(&mut app, m::POSE_SPOT_SAVE, json!({"name": "  "})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "a spot needs a name: {e}");
    let own = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"facing": null}));
    assert_eq!(own["level_facing"], Value::Null, "{own}");
    let reset = call(&mut api, &mut app, m::POSE_BACKGROUND, json!({"reset": true}));
    assert_eq!((reset["kind"].as_str(), reset["level_picked"].as_bool(), reset["level_light"].as_bool()), (Some("grid"), Some(false), Some(true)), "{reset}");
}
