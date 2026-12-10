//! `play::camera` over the invented game (`play::testing::StageGame`).

use serde_json::json;

use super::*;
use crate::play::testing::{StageGame, Temp};

fn at(x: f32) -> Option<Pose> {
    Some(Pose { eye: [x, 2.0, 3.0], yaw: 0.5, pitch: -0.25, fov: 70.0 })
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
    // The first send places the view; the move after it is live: answered
    // at once and drawn on the display frames.
    assert_eq!(game.names(), ["render.view", "render.view.live"]);
    assert_eq!(game.params("render.view")[0]["eye"], json!([1.0, 2.0, 3.0]));
    let moved = game.params("render.view.live");
    assert_eq!(moved[0]["eye"], json!([2.0, 2.0, 3.0]));
    assert_eq!(moved[0]["yaw"], 0.5);
    assert_eq!(moved[0]["pitch"], -0.25);
    assert_eq!(moved[0]["fov"], 70.0);
}

#[test]
fn every_move_after_the_placement_is_live_until_the_game_is_new() {
    let t = Temp::new("camera-live");
    let mut game = StageGame::new(&t.0);
    let mut cam = Sync::default();
    for x in [1.0, 2.0, 3.0, 4.0] {
        assert_eq!(cam.step(&mut game, at(x)), Ok(true));
    }
    assert_eq!(game.names(), ["render.view", "render.view.live", "render.view.live", "render.view.live"]);
    // A refused live move (the game has no view to move) forgets the
    // placement: the next send places the view again.
    cam.forget();
    assert_eq!(cam.step(&mut game, at(5.0)), Ok(true));
    assert_eq!(game.names().last().copied(), Some("render.view"));
    assert_eq!(cam.step(&mut game, at(6.0)), Ok(true));
    assert_eq!(game.names().last().copied(), Some("render.view.live"));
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

/// A Free view stays where it was placed but takes the editor's lens when
/// it changes; Editor is the default and needs no choosing.
#[test]
fn free_takes_the_editors_lens_and_editor_is_the_default() {
    let t = Temp::new("camera-free-lens");
    let mut game = StageGame::new(&t.0);
    let mut cam = Sync::default();
    assert_eq!(cam.mode(), Mode::Editor);
    assert_eq!(cam.step(&mut game, at(1.0)), Ok(true), "the default follows the viewport");
    cam.choose(Mode::Free, at(9.0));
    cam.step(&mut game, at(1.0)).unwrap();
    let wider = at(2.0).map(|p| Pose { fov: 90.0, ..p });
    assert_eq!(cam.step(&mut game, wider), Ok(true));
    let last = game.params("render.view").last().cloned().unwrap();
    assert_eq!((last["eye"].clone(), last["fov"].clone()), (json!([9.0, 2.0, 3.0]), json!(90.0)));
    assert_eq!(cam.step(&mut game, wider), Ok(false), "once");
    // At rest the Spartan's view gives way to the editor's; while playing
    // it stays.
    cam.choose(Mode::Player, None);
    cam.editor_at_rest(crate::play::warm::PlayState::Playing);
    assert_eq!(cam.mode(), Mode::Player);
    cam.editor_at_rest(crate::play::warm::PlayState::Warm);
    assert_eq!(cam.mode(), Mode::Editor);
}

/// Outside Play there is one camera, the editor's: a Free view left from
/// an earlier choice gives way to it, so moving the editor camera moves the
/// game's picture. A Free view placed at a pose (a cinematic,
/// `game.camera` with an `eye`) stays. Play offers Spartan and Free cam.
#[test]
fn outside_play_the_editor_camera_is_the_only_camera() {
    use crate::play::warm::PlayState;
    let t = Temp::new("camera-one-at-rest");
    let mut game = StageGame::new(&t.0);
    let mut cam = Sync::default();
    cam.choose(Mode::Free, None);
    cam.editor_at_rest(PlayState::Idle);
    assert_eq!(cam.mode(), Mode::Editor);
    assert_eq!(cam.step(&mut game, at(1.0)), Ok(true));
    assert_eq!(cam.step(&mut game, at(2.0)), Ok(true), "the moved camera reaches the game");
    assert_eq!(game.params("render.view.live").last().unwrap()["eye"], json!([2.0, 2.0, 3.0]));

    cam.choose(Mode::Free, at(9.0));
    cam.editor_at_rest(PlayState::Idle);
    assert_eq!(cam.mode(), Mode::Free, "a placed view stays");

    assert_eq!(Mode::PLAY.map(Mode::label), ["Spartan", "Free cam"]);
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
    let pose = Pose::of(&camera, 1.0).unwrap();
    assert!((pose.eye[0] - 6.0).abs() < 1e-4 && (pose.eye[2] - 5.0).abs() < 1e-4);
    assert!(pose.yaw.abs() < 1e-4 && pose.pitch.abs() < 1e-4);
    // Looking down from above is a negative (downward) pitch.
    camera.pitch = 0.5;
    assert!(Pose::of(&camera, 1.0).unwrap().pitch < 0.0);
    camera.target = [f32::NAN; 3];
    assert!(Pose::of(&camera, 1.0).is_none());
}

#[test]
fn modes_parse_by_name() {
    for mode in Mode::ALL {
        assert_eq!(Mode::parse(mode.name()), Some(mode));
    }
    assert_eq!(Mode::parse("orbit"), None);
}

#[test]
fn the_lens_sent_is_the_viewports_in_the_games_measure_at_any_aspect() {
    // The game's own lens: 70 across 4:3 is 55.7 degrees vertical.
    let camera = Camera { fov_y: crate::camera::vertical_of(70.0), ..Camera::default() };
    for aspect in [4.0 / 3.0, 16.0 / 9.0, 2.4, 1920.0 / 800.0] {
        let pose = Pose::of(&camera, aspect).unwrap();
        assert!((pose.fov - 70.0).abs() < 1e-3, "{aspect}: {}", pose.fov);
        // A picture as wide as 4:3 or wider keeps the vertical field: the
        // panel's camera for the pose has the viewport's vertical lens back.
        let back = pose.camera(aspect);
        assert!((back.fov_y - camera.fov_y).abs() < 1e-4);
    }
    // A narrower picture keeps the 4:3 horizontal lens and grows the
    // vertical one (`canvas_fit::Lens::for_window`), so the lens sent is
    // the smaller one whose drawn vertical field is the viewport's, and
    // the pose's camera draws that field back.
    for (w, h) in [(1218.0f32, 1202.0f32), (1.0, 1.0), (3.0, 4.0)] {
        let aspect = w / h;
        let pose = Pose::of(&camera, aspect).unwrap();
        assert!(pose.fov < 70.0, "{aspect}: {}", pose.fov);
        let drawn = pose.camera(aspect).fov_y;
        assert!((drawn - camera.fov_y).abs() < 1e-4, "{aspect}");
        // The game's horizontal field there is the lens's 4:3 one.
        let across = (drawn * 0.5).tan() * aspect;
        let lens = (crate::camera::vertical_of(pose.fov) * 0.5).tan() * (4.0 / 3.0);
        assert!((across - lens).abs() < 1e-3, "{aspect}: {across} {lens}");
    }
    // As the game turns it into its view record
    // (`spectator_view::vertical_fov`).
    let want = 2.0 * (35f32.to_radians().tan() * 0.75).atan();
    assert!((crate::camera::vertical_of(70.0) - want).abs() < 1e-6);
    assert!((crate::camera::lens_of(want) - 70.0).abs() < 1e-3);
}

/// The World camera takes the editor's lens setting, except the game's
/// exact view and an orthographic one.
#[test]
fn the_world_camera_takes_the_lens_setting() {
    let mut camera = Camera::default();
    crate::camera::apply_lens(&mut camera, crate::camera::DEFAULT_FOV);
    assert!((camera.fov_y - crate::camera::vertical_of(70.0)).abs() < 1e-6);
    assert!(camera.fov_y.to_degrees() < 56.0, "narrower than the old 60 degrees vertical");
    let exact = scenario_edit::geometry::Exact { eye: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], near: 0.1, far: 100.0 };
    let mut kept = Camera { exact: Some(exact), fov_y: 1.2, ..Camera::default() };
    crate::camera::apply_lens(&mut kept, 90.0);
    assert_eq!(kept.fov_y, 1.2, "the game's view keeps the game's lens");
}

#[test]
fn a_picture_pixel_unprojects_to_the_world_point_it_shows() {
    use scenario_edit::geometry::{dot, scale, sub};
    let pose = Pose { eye: [10.0, -4.0, 3.0], yaw: 0.7, pitch: -0.3, fov: 78.0 };
    let aspect = 16.0 / 9.0;
    let camera = pose.camera(aspect);
    // The panel's camera looks the way the pose says.
    let f = camera.forward();
    let want = [0.7f32.cos() * 0.3f32.cos(), 0.7f32.sin() * 0.3f32.cos(), -(0.3f32.sin())];
    assert!((0..3).all(|i| (f[i] - want[i]).abs() < 1e-5), "{f:?}");
    assert_eq!(camera.eye(), pose.eye);
    // And reads back as the same pose, lens and all.
    let again = Pose::of(&camera, aspect).unwrap();
    assert!((again.yaw - pose.yaw).abs() < 1e-4 && (again.pitch - pose.pitch).abs() < 1e-4);
    assert!((again.fov - pose.fov).abs() < 1e-3);
    // Project a world point to its pixel, unproject the pixel: the ray
    // passes through the point.
    for p in [[20.0, 4.0, 0.0], [14.0, -2.0, 2.5], [30.0, 10.0, -6.0]] {
        let uv = camera.project(p, aspect).expect("in front");
        assert!((0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1]), "{uv:?}");
        let ray = camera.ray(uv[0], uv[1], aspect);
        let to = sub(p, ray.origin);
        let along = dot(to, ray.dir);
        let off = sub(to, scale(ray.dir, along));
        let miss = dot(off, off).sqrt();
        assert!(along > 0.0 && miss < 1e-3, "{p:?} missed by {miss}");
    }
}

#[test]
fn the_picture_is_drawn_from_the_pose_last_sent() {
    let t = Temp::new("camera-drawn");
    let mut game = StageGame::new(&t.0);
    let mut cam = Sync::default();
    assert_eq!(cam.drawn(), None);
    cam.choose(Mode::Editor, None);
    cam.step(&mut game, at(1.0)).unwrap();
    assert_eq!(cam.drawn(), at(1.0));
    cam.choose(Mode::Player, None);
    cam.step(&mut game, at(2.0)).unwrap();
    assert_eq!(cam.drawn(), None);
}
