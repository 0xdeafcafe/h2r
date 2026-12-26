//! Lockout's Master Chief standing in a level (docs/apps/studio/
//! pose-studio.md, "Level"): `pose.render` over the Level background by
//! the game's renderer from every view at lockout's first starting
//! location (`chief-bg-level-lockout-<view>.png`), at another spot turned
//! (`chief-bg-level-lockout-spot.png`), on the World view's target
//! (`chief-bg-level-lockout-world.png`) and in Coagulation
//! (`chief-bg-level-coagulation.png`); `pose.spots`, `pose.background`'s
//! level, spot and facing, and `pose.spot.save`; the Light and background pane's Level rows
//! at 1440 and 1100 wide (`pose-look-background-level-<width>.png`) and
//! its map picker (`pose-look-background-levels-1440.png`). Every picture
//! is written before any check.
use super::*;
use crate::app::pose_background::Kind;

const VIEWS: [&str; 4] = ["front", "side", "three_quarter", "back"];

fn render(app: &mut App, api: &mut crate::api::Api, name: &str, view: &str) -> serde_json::Value {
    let path = super::super::frame_shots::out_dir().join("pose").join(format!("{name}.png"));
    let params = serde_json::json!({"path": path.display().to_string(), "size": [640, 640], "view": view, "background": "level"});
    let got = api.call(app, studio_proto::method::POSE_RENDER, params).expect("pose.render");
    eprintln!("pose.render {name}: level {} gaps {} notes {}", got["level"], got["gaps"], got["notes"]);
    got
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_pose_level_behind_master_chief() {
    let turn_lock = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("pose-level");
    let Some(mut h) = super::super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let mut app = on_lockout(&t, &mut h, true);
    let app = &mut app;
    until(&mut h, app, "the first open's pick", |a| a.pose.character.is_some());
    app.pose_reset(None).unwrap();
    until_game(&mut h, app, "Master Chief");

    let mut api = crate::api::Api::new();
    let call = |api: &mut crate::api::Api, app: &mut App, method: &str, params: serde_json::Value| api.call(app, method, params);
    let spots = call(&mut api, app, studio_proto::method::POSE_SPOTS, serde_json::json!({}));
    let level = call(&mut api, app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"kind": "level"}));
    let views: Vec<(&str, serde_json::Value)> = VIEWS.iter().map(|v| (*v, render(app, &mut api, &format!("chief-bg-level-lockout-{v}"), v))).collect();
    // Another spot, turned: the last of the scenario's spots.
    let other = spots.as_ref().ok().and_then(|s| s["spots"].as_array().and_then(|a| a.last()).and_then(|s| s["name"].as_str()).map(str::to_owned));
    let moved = other.as_ref().map(|name| call(&mut api, app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"spot": name, "facing": 45.0})));
    let spot = render(app, &mut api, "chief-bg-level-lockout-spot", "three_quarter");
    let saved = call(&mut api, app, studio_proto::method::POSE_SPOT_SAVE, serde_json::json!({"name": "Test spot"}));
    let listed = call(&mut api, app, studio_proto::method::POSE_SPOTS, serde_json::json!({}));
    let world = call(&mut api, app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"spot": "world"}));
    let on_world = render(app, &mut api, "chief-bg-level-lockout-world", "three_quarter");
    let bad_spot = call(&mut api, app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"spot": "nowhere"}));
    let coagulation = call(&mut api, app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"level": "coagulation"}));
    let coag = render(app, &mut api, "chief-bg-level-coagulation", "three_quarter");
    let read = |v: &serde_json::Value| crate::play::vr::read_png(v["png"].as_str().unwrap_or_default()).ok();

    // The card on the page, back on lockout's first spot.
    call(&mut api, app, studio_proto::method::POSE_BACKGROUND, serde_json::json!({"level": null, "spot": null})).expect("back to lockout");
    drop(h);
    let mut lines = Vec::new();
    for size in [[1440.0, 900.0], [1100.0, 760.0]] {
        let Some(mut h) = super::super::gate::renderer(size, 1.0) else {
            return;
        };
        app.pose.asked = Some(RigPane::Setting);
        app.pose.background.kind = Kind::Level;
        app.pose.shown = Default::default();
        until_game(&mut h, app, "the card's shot");
        for _ in 0..6000 {
            if h.studio.pose_level_line().is_none() {
                break;
            }
            h.frames(app, 1).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        h.frames(app, 6).unwrap();
        let name = format!("pose-look-background-level-{}", size[0] as u32);
        shot(&mut h, app, &name);
        if size[0] > 1400.0 {
            app.pose.levels.open = true;
            h.frames(app, 3).unwrap();
            shot(&mut h, app, "pose-look-background-levels-1440");
            app.pose.levels.open = false;
        }
        let rows = h.scene.items.iter().filter(|i| i.label.contains("pose-spot-")).count();
        lines.push((name, h.studio.pose_level_line().map(str::to_owned), rows));
    }

    // The checks.
    let spots = spots.expect("pose.spots");
    eprintln!("lockout's spots: {spots}");
    let kinds: Vec<&str> = spots["spots"].as_array().into_iter().flatten().filter_map(|s| s["kind"].as_str()).collect();
    assert!(kinds.contains(&"start"), "lockout lists its starting locations: {spots}");
    assert_eq!(spots["map"], "lockout", "{spots}");
    let level = level.expect("kind level");
    assert_eq!((level["kind"].as_str(), level["level"].as_str(), level["level_picked"].as_bool()), (Some("level"), Some("lockout"), Some(false)), "{level}");
    // From every view: Chief by the game's renderer, the level all round
    // him (its own frame drawn whole, no hole), Chief on
    // the floor of the first starting location, lit by its lightmap.
    let mut pictures = Vec::new();
    for (view, got) in &views {
        assert_eq!(got["quality"], "game", "{view}: {got}");
        let l = &got["level"];
        assert!(l.is_object(), "{view}: the level drew: {got}");
        assert_eq!(l["spot"]["name"], "Start 1", "{view}: {l}");
        let (drawn, pixels) = (l["drawn"].as_u64().unwrap_or(0), l["pixels"].as_u64().unwrap_or(1));
        assert!(got["covered"].as_u64().unwrap_or(0) > 2000, "{view}: Chief draws: {got}");
        assert!(l["light"].is_array() && l["lit_by_level"] == true, "{view}: the floor's light lights Chief: {l}");
        let ([w, hh], rgba) = read(got).expect("the level picture");
        let (black, spread) = cells(&rgba, w, hh);
        let holes = l["black_cells"].as_u64();
        eprintln!("lockout's level from the {view}: {black} black cells in the picture, {holes:?} in the level's own frame, {spread:.2} off the clear");
        // Measured on the level's own frame, which holds no Chief: what it
        // drew (every pixel off its clear; `level.drawn`, more than 95%) and
        // its holes (`level.black_cells`). The picture's colours are no
        // measure: Chief's black undersuit is black, and dark wall and floor
        // lie near the stage's dark clear.
        assert!(holes == Some(0) && drawn * 100 > pixels * 95, "lockout's level from the {view}: {holes:?} black cells in the level's frame, {drawn} of {pixels} pixels drawn");
        pictures.push(rgba);
    }
    assert!(differing(&pictures[0], &pictures[3]) > 640 * 640 / 4, "the front and the back see different parts of the level");
    if let Some(moved) = moved {
        let moved = moved.expect("another spot");
        assert_eq!(moved["level_facing"], 45.0, "{moved}");
        assert_eq!(spot["level"]["facing"], 45.0, "{}", spot["level"]);
        let (_, there) = read(&spot).expect("the other spot's picture");
        assert!(differing(&there, &pictures[2]) > 640 * 640 / 4, "another spot shows another part of the level");
    }
    let saved = saved.expect("pose.spot.save");
    assert!(saved["saved"].as_str().is_some_and(|p| p.ends_with("pose-spots.json")), "{saved}");
    let listed = listed.expect("pose.spots after the save");
    assert!(listed["spots"].as_array().into_iter().flatten().any(|s| s["name"] == "Test spot" && s["kind"] == "saved"), "the saved spot is listed: {listed}");
    assert_eq!(listed["current"]["name"], "Test spot", "the page stands on the saved spot: {listed}");
    let world = world.expect("the World view's spot");
    assert_eq!(world["spot"]["kind"], "world", "{world}");
    assert!(on_world["level"].is_object(), "{on_world}");
    assert!(bad_spot.is_err(), "an unknown spot is refused: {bad_spot:?}");
    let coagulation = coagulation.expect("coagulation");
    assert_eq!((coagulation["level"].as_str(), coagulation["spot"].is_null()), (Some("coagulation"), true), "another map forgets the spot: {coagulation}");
    assert_eq!(coag["quality"], "game", "{coag}");
    let ([w, hh], rgba) = read(&coag).expect("the coagulation picture");
    let (black, spread) = cells(&rgba, w, hh);
    let l = &coag["level"];
    let (holes, drawn, pixels) = (l["black_cells"].as_u64(), l["drawn"].as_u64().unwrap_or(0), l["pixels"].as_u64().unwrap_or(1));
    eprintln!("coagulation's level: {black} black cells in the picture, {spread:.2} off the clear; {holes:?} in the level's frame, {drawn} of {pixels} drawn");
    assert!(holes == Some(0) && drawn * 100 > pixels * 95, "coagulation's level: {holes:?} black cells in the level's frame, {drawn} of {pixels} pixels drawn");
    assert!(differing(&rgba, &pictures[2]) > 640 * 640 / 4, "coagulation is not lockout");
    for (name, line, rows) in &lines {
        assert_eq!(*line, None, "{name}: the level loaded");
        assert!(*rows > 1, "{name}: the card lists the spots ({rows} rows)");
    }
    drop(turn_lock);
}

/// The frame (`w` by `h` RGBA) in 16 by 16 cells: how many are black (nine
/// in ten of their pixels no channel over 24), and what share have a mean
/// colour off the stage's clear by more than 20 in a channel
/// (`background::sky_cells`).
fn cells(rgba: &[u8], w: u32, h: u32) -> (usize, f32) {
    super::background::sky_cells(rgba, w, h)
}
