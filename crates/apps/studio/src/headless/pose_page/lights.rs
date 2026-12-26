//! The stage's light on lockout's Master Chief (docs/apps/studio/
//! pose-studio.md, "Lighting"): each fixed preset drawn by the game's
//! renderer (`chief-<preset>.png`), every two of them visibly apart, Night
//! dark but Chief's silhouette whole; `pose.light` changing, saving and
//! listing a rig; and the Light and background pane's Lighting card at 1440 wide (and on a
//! 2x screen), at 1100 and at 900 (the column a rail there):
//! `pose-look-lighting-<width>[-2x].png`. Every picture is written before
//! any check, so a failing run still leaves them all.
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

    // Each preset by the game's renderer.
    let mut api = crate::api::Api::new();
    let mut pictures = Vec::new();
    for p in &PRESETS {
        let path = super::super::frame_shots::out_dir().join("pose").join(format!("chief-{}.png", p.id));
        let params = serde_json::json!({"path": path.display().to_string(), "size": [640, 640], "view": "three_quarter", "light": p.id, "background": "colour"});
        let got = api.call(app, studio_proto::method::POSE_RENDER, params).expect("pose.render");
        eprintln!("pose shot: {} ({})", path.display(), got["quality"]);
        let (_, rgba) = crate::play::vr::read_png(&path.display().to_string()).unwrap();
        let (luma, white) = tone(&rgba);
        eprintln!("{}: luma {luma:.3} white {white:.3}", p.id);
        pictures.push((p.id, got, rgba));
    }

    // pose.light: a preset, an edit (the name says changed), a save, and
    // the saved rig listed; the answers are checked after the shots.
    let mut call = |app: &mut App, m: &str, p: serde_json::Value| api.call(app, m, p);
    let before = call(app, studio_proto::method::POSE_LIGHTS, serde_json::json!({}));
    let dusk = call(app, studio_proto::method::POSE_LIGHT, serde_json::json!({"preset": "dusk"}));
    let edited = call(app, studio_proto::method::POSE_LIGHT, serde_json::json!({"key": {"strength": 9.0}, "exposure": 0.5}));
    let saved = call(app, studio_proto::method::POSE_LIGHT, serde_json::json!({"save_as": "Hot dusk"}));
    let listed = call(app, studio_proto::method::POSE_LIGHTS, serde_json::json!({}));
    let refused = call(app, studio_proto::method::POSE_LIGHT, serde_json::json!({"save_as": "Studio"}));

    // The card with the saved rig in its grid, at each width: at 1440, on a
    // 2x screen (the tiles painted at its scale), at 1100 (the column at its
    // narrowest) and at 900 (the column a rail).
    let picked = app.pose_light_pick("studio");
    drop(h);
    let mut cards = Vec::new();
    for (size, scale) in [([1440.0, 900.0], 1.0), ([1440.0, 900.0], 2.0), ([1100.0, 760.0], 1.0), ([900.0, 640.0], 1.0)] {
        let Some(mut h) = super::super::gate::renderer(size, scale) else {
            return;
        };
        app.pose.asked = Some(RigPane::Setting);
        // The new window's stage loads Chief again.
        app.pose.shown = Default::default();
        until_game(&mut h, app, "the card's shot");
        let w = size[0] as u32;
        let name = if scale > 1.0 { format!("pose-look-lighting-{w}-2x") } else { format!("pose-look-lighting-{w}") };
        shot(&mut h, app, &name);
        let card = h.scene.items.iter().any(|i| i.label.contains("pose-light-studio"));
        cards.push((name, w, card));
    }

    // The checks, every picture written.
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
    // Night keeps its mood but not at the cost of the character. Its
    // silhouette is whole: of the pixels Chief covers under Studio (more
    // than 8 off the backdrop in a channel), nearly all differ from the
    // backdrop under Night at all (more than 1), however dark the armour.
    // And Chief reads above the backdrop: darker than Studio, not black.
    let picture = |id: &str| &pictures.iter().find(|p| p.0 == id).expect(id).2;
    let (night, studio) = (picture("night"), picture("studio"));
    let off = |rgba: &[u8], k: usize, by: u8| rgba[k * 4..k * 4 + 3].iter().zip(&rgba[..3]).any(|(a, b)| a.abs_diff(*b) > by);
    let chief: Vec<usize> = (0..studio.len() / 4).filter(|&k| off(studio, k, 8)).collect();
    let kept = chief.iter().filter(|&&k| off(night, k, 1)).count();
    let ((night_luma, _), (studio_luma, _)) = (tone(night), tone(studio));
    eprintln!("night: {kept} of Studio's {} pixels off the backdrop, luma {night_luma:.3}; studio luma {studio_luma:.3}", chief.len());
    assert!(kept * 10 >= chief.len() * 9, "Night's silhouette is whole: {kept} of Studio's {} pixels", chief.len());
    assert!(
        night_luma > 0.1 && night_luma < studio_luma,
        "Night is darker than Studio but reads: luma {night_luma:.3}, Studio {studio_luma:.3}"
    );

    let (dusk, edited, saved, listed) = (dusk.expect("dusk"), edited.expect("edit"), saved.expect("save"), listed.expect("lights"));
    assert_eq!((dusk["name"].as_str(), dusk["preset"].as_str()), (Some("Dusk"), Some("dusk")), "{dusk}");
    assert_eq!(edited["name"], "Dusk (changed)", "{edited}");
    assert_eq!(edited["rig"]["key"]["strength"], 4.0, "the strength clamps to the key's 4: {edited}");
    // The test's own data root (a temp folder): no rig of an earlier run
    // or of the user's is listed, and the save goes there.
    let before = before.expect("lights");
    assert_eq!(before["saved"], serde_json::json!([]), "the run starts with no saved rigs: {before}");
    assert_eq!(saved["name"], "Hot dusk", "{saved}");
    assert!(saved["saved"].as_str().is_some_and(|p| std::path::Path::new(p).starts_with(&t.0)), "the rig is saved under the test's data root: {saved}");
    assert!(listed["saved"].as_array().is_some_and(|s| s.iter().any(|r| r["name"] == "Hot dusk")), "{listed}");
    assert!(!listed["current"]["record"].is_null(), "{listed}");
    assert!(refused.is_err(), "a fixed preset's name is refused: {refused:?}");
    picked.expect("Studio");
    for (name, w, card) in &cards {
        assert!(*w < 1000 || *card, "{name}: the Lighting card draws its preset tiles");
    }
    drop(turn_lock);
}
