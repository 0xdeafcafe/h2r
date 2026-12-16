//! The stage's light on lockout's Master Chief (docs/apps/studio/
//! pose-studio.md, "Lighting"): each fixed preset drawn by the game's
//! renderer (`chief-<preset>.png`), every two of them visibly apart; the
//! Look tab's Lighting card (`pose-look-lighting.png`); and `pose.light`
//! changing, saving and listing a rig.
use super::*;
use crate::app::stage_light::PRESETS;

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_pose_light_presets_on_master_chief() {
    let turn_lock = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("pose-lights");
    let Some(mut h) = super::super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let mut app = on_lockout(&t, &mut h, true);
    let app = &mut app;
    until(&mut h, app, "the first open's pick", |a| a.pose.character.is_some());
    assert!(app.pose.character.as_ref().unwrap().name.contains("masterchief"));
    app.pose_reset(None).unwrap();
    until_game(&mut h, app, "Master Chief");
    app.pose.panels.right = RightTab::Look;
    h.frames(app, 2).unwrap();
    shot(&mut h, app, "pose-look-lighting");
    let card = h.scene.items.iter().any(|i| i.label.contains("pose-light-studio"));
    assert!(card, "the Lighting card draws its preset tiles");

    // Each preset by the game's renderer, the pictures first so a failing
    // run still leaves them.
    let mut api = crate::api::Api::new();
    let mut pictures = Vec::new();
    for p in &PRESETS {
        let path = super::super::frame_shots::out_dir().join("pose").join(format!("chief-{}.png", p.id));
        let params = serde_json::json!({"path": path.display().to_string(), "size": [640, 640], "view": "three_quarter", "light": p.id});
        let got = api.call(app, studio_proto::method::POSE_RENDER, params).expect("pose.render");
        eprintln!("pose shot: {} ({})", path.display(), got["quality"]);
        let (_, rgba) = crate::play::vr::read_png(&path.display().to_string()).unwrap();
        let (luma, white) = tone(&rgba);
        eprintln!("{}: luma {luma:.3} white {white:.3}", p.id);
        pictures.push((p.id, got, rgba));
    }
    for (id, got, _) in &pictures {
        assert_eq!(got["quality"], "game", "{id}: {got}");
    }
    let mut alike = Vec::new();
    for (i, (a, _, pa)) in pictures.iter().enumerate() {
        for (b, _, pb) in &pictures[i + 1..] {
            let n = differing(pa, pb);
            if n < 640 * 640 / 100 {
                alike.push(format!("{a} and {b}: {n} pixels differ"));
            }
        }
    }
    assert!(alike.is_empty(), "every preset lights Chief its own way: {alike:?}");

    // pose.light: a preset, an edit (the name says changed), a save, and
    // the saved rig listed.
    let call = |api: &mut crate::api::Api, app: &mut App, m: &str, p: serde_json::Value| api.call(app, m, p).expect(m);
    let dusk = call(&mut api, app, studio_proto::method::POSE_LIGHT, serde_json::json!({"preset": "dusk"}));
    assert_eq!((dusk["name"].as_str(), dusk["preset"].as_str()), (Some("Dusk"), Some("dusk")), "{dusk}");
    let edited = call(&mut api, app, studio_proto::method::POSE_LIGHT, serde_json::json!({"key": {"strength": 9.0}, "exposure": 0.5}));
    assert_eq!(edited["name"], "Dusk (changed)", "{edited}");
    assert_eq!(edited["rig"]["key"]["strength"], 4.0, "the strength clamps to the key's 4: {edited}");
    let saved = call(&mut api, app, studio_proto::method::POSE_LIGHT, serde_json::json!({"save_as": "Hot dusk"}));
    assert_eq!(saved["name"], "Hot dusk", "{saved}");
    let listed = call(&mut api, app, studio_proto::method::POSE_LIGHTS, serde_json::json!({}));
    assert!(listed["saved"].as_array().is_some_and(|s| s.iter().any(|r| r["name"] == "Hot dusk")), "{listed}");
    assert!(!listed["current"]["record"].is_null(), "{listed}");
    let refused = api.call(app, studio_proto::method::POSE_LIGHT, serde_json::json!({"save_as": "Studio"}));
    assert!(refused.is_err(), "a fixed preset's name is refused: {refused:?}");
    h.frames(app, 2).unwrap();
    shot(&mut h, app, "pose-look-lighting-saved");
    drop(turn_lock);
}
