//! `play::camera` over the invented game (`play::testing::StageGame`).

use serde_json::json;

use super::*;
use crate::play::testing::{StageGame, Temp};

fn at(x: f32) -> Option<Pose> {
    Some(Pose { eye: [x, 2.0, 3.0], yaw: 0.5, pitch: -0.25 })
}

#[test]
fn the_viewports_eye_reaches_the_game_each_frame_it_changes_and_not_otherwise() {
    let t = Temp::new("camera-editor");
    let mut game = StageGame::new(&t.0);
    let mut cam = Sync::default();
    cam.choose(Mode::Editor, None);
    assert_eq!(cam.step(&mut game, at(1.0)), Ok(true));
    // The same eye on the next frames: nothing is sent.
    assert_eq!(cam.step(&mut game, at(1.0)), Ok(false));
    assert_eq!(cam.step(&mut game, at(1.0)), Ok(false));
    assert_eq!(cam.step(&mut game, at(2.0)), Ok(true));
    assert_eq!(cam.step(&mut game, None), Ok(false));
    assert_eq!(game.names(), ["render.view", "render.view"]);
    let sent = game.params("render.view");
    assert_eq!(sent[0]["eye"], json!([1.0, 2.0, 3.0]));
    assert_eq!(sent[1]["eye"], json!([2.0, 2.0, 3.0]));
    assert_eq!(sent[1]["yaw"], 0.5);
    assert_eq!(sent[1]["pitch"], -0.25);
}

#[test]
fn a_new_game_gets_the_same_eye_again() {
    let t = Temp::new("camera-forget");
    let mut game = StageGame::new(&t.0);
    let mut cam = Sync::default();
    cam.choose(Mode::Editor, None);
    cam.step(&mut game, at(1.0)).unwrap();
    cam.forget();
    assert_eq!(cam.step(&mut game, at(1.0)), Ok(true));
    assert_eq!(game.names().len(), 2);
}

#[test]
fn switching_to_player_resets_the_view_once() {
    let t = Temp::new("camera-player");
    let mut game = StageGame::new(&t.0);
    let mut cam = Sync::default();
    cam.choose(Mode::Editor, None);
    cam.step(&mut game, at(1.0)).unwrap();
    cam.choose(Mode::Player, None);
    assert_eq!(cam.step(&mut game, at(2.0)), Ok(true));
    assert_eq!(game.params("render.view")[1], &json!({"reset": true}));
    // The viewport moves on; the player's view is left alone.
    assert_eq!(cam.step(&mut game, at(3.0)), Ok(false));
    assert_eq!(game.names().len(), 2);
    assert_eq!(cam.mode(), Mode::Player);
}

#[test]
fn free_places_the_view_once_and_leaves_it() {
    let t = Temp::new("camera-free");
    let mut game = StageGame::new(&t.0);
    let mut cam = Sync::default();
    cam.choose(Mode::Free, at(9.0));
    assert_eq!(cam.step(&mut game, at(1.0)), Ok(true));
    assert_eq!(cam.step(&mut game, at(2.0)), Ok(false));
    assert_eq!(game.params("render.view")[0]["eye"], json!([9.0, 2.0, 3.0]));

    // With no eye given, a Free view starts at the viewport's.
    cam.choose(Mode::Free, None);
    assert_eq!(cam.step(&mut game, at(4.0)), Ok(true));
    assert_eq!(game.params("render.view")[1]["eye"], json!([4.0, 2.0, 3.0]));
}

#[test]
fn a_refused_call_is_tried_again_and_names_the_game() {
    let t = Temp::new("camera-refused");
    let mut game = StageGame::new(&t.0);
    game.fail = Some("render.view");
    let mut cam = Sync::default();
    cam.choose(Mode::Editor, None);
    let why = cam.step(&mut game, at(1.0)).unwrap_err();
    assert!(why.contains("render.view"), "{why}");
    game.fail = None;
    assert_eq!(cam.step(&mut game, at(1.0)), Ok(true));
}

#[test]
fn the_viewports_camera_is_a_pose_in_render_views_conventions() {
    let mut camera = Camera::default();
    // Looking down +x: forward is [-cos yaw cos pitch, ...] so yaw pi.
    camera.yaw = std::f32::consts::PI;
    camera.pitch = 0.0;
    camera.target = [10.0, 0.0, 5.0];
    camera.distance = 4.0;
    let pose = Pose::of(&camera).unwrap();
    assert!((pose.eye[0] - 6.0).abs() < 1e-4 && (pose.eye[2] - 5.0).abs() < 1e-4);
    assert!(pose.yaw.abs() < 1e-4 && pose.pitch.abs() < 1e-4);
    // Looking down from above is a negative (downward) pitch.
    camera.pitch = 0.5;
    assert!(Pose::of(&camera).unwrap().pitch < 0.0);
    camera.target = [f32::NAN; 3];
    assert!(Pose::of(&camera).is_none());
}

#[test]
fn modes_parse_by_name() {
    for mode in Mode::ALL {
        assert_eq!(Mode::parse(mode.name()), Some(mode));
    }
    assert_eq!(Mode::parse("orbit"), None);
}
