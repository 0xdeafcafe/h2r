//! A comparison against invented pictures: no process draws and no game
//! runs.

use agent_proto_render::compare::read_png;

use super::super::tests::renderer;
use super::super::*;
use super::*;
use crate::play::stage;
use crate::play::testing::Temp;

const SIZE: [u32; 2] = [4, 2];

struct Placed;

impl stage::Link for Placed {
    fn call(&mut self, _: &str, _: Value) -> Result<Value, String> {
        Ok(Value::Null)
    }
}

fn camera(pose: &Pose) -> PictureCamera {
    let ((sy, cy), (sp, cp)) = (pose.yaw.sin_cos(), pose.pitch.sin_cos());
    PictureCamera {
        position: pose.eye,
        forward: [cy * cp, sy * cp, sp],
        up: [0.0, 0.0, 1.0],
        fov: 1.0,
        near: 0.1,
        far: 100.0,
    }
}

fn frame(shades: [u8; 8], camera: Option<PictureCamera>) -> Frame {
    Frame {
        camera,
        width: SIZE[0],
        height: SIZE[1],
        rgba: shades.into_iter().flat_map(|s| [s, s, s, 255]).collect(),
        number: 1,
        tick: Some(1),
        present: 1,
        rev: 1,
        surface: None,
        own: None,
    }
}

/// The open level at rest in a game that draws from the editor's camera,
/// and on show in the renderer's process.
fn rig(tag: &str) -> (Temp, App, Pose, Instant) {
    let t = Temp::new(tag);
    let mut app = crate::play::testing::editor(&t);
    let pose = Pose::of(app.session.camera(), 2.0).unwrap();
    app.pairing.published = Some(json!({"state": "connected", "socket": "/tmp/h2s-compare.sock", "map": "example"}));
    app.pairing.held = true;
    app.pairing.view.step(&mut Placed, Some(pose)).unwrap();
    app.pairing.picture = Some(Picture::still(frame([40; 8], None)));

    let now = Instant::now();
    let world = app.session.world_rev();
    let control = Arc::new(Control::default());
    let view = &mut app.pairing.level_view;
    view.enabled = true;
    view.compare.pictures = Some(t.0.join("pictures"));
    view.renderer = Some(renderer(&t, &control, Picture::still(frame([40; 8], None)), now));
    let status = Status { serial: 1, state: State::Ready, settled: true, gaps: vec!["the sky".into()], ..Default::default() };
    *control.said() = Said { connected: true, opened: Some((world, Ok(Opens { first: 1, last: 1 }))), status, ..Default::default() };
    turn(&mut app, now);
    (t, app, pose, now)
}

/// One of the window's frames: the process is told, then the comparison
/// looks.
fn turn(app: &mut App, now: Instant) {
    let mut view = std::mem::take(&mut app.pairing.level_view);
    view.step(app, Some([64, 64]), now);
    app.pairing.level_view = view;
    drive(app, now);
}

fn draws(app: &mut App, shades: [u8; 8], camera: PictureCamera) {
    app.pairing.level_view.renderer.as_mut().unwrap().picture = Some(Picture::still(frame(shades, Some(camera))));
}

fn state(app: &App) -> Value {
    app.pairing.level_view.compare.json()["state"].clone()
}

#[test]
fn the_pictures_are_compared_from_the_games_camera_and_the_pane_gets_its_own_back() {
    let (_t, mut app, pose, start_at) = rig("compare");
    let at = |ms| start_at + Duration::from_millis(ms);
    assert_eq!(app.pairing.level_view.sent.size, Some([64, 64]), "the pane's");
    start(&mut app, at(0)).unwrap();
    assert!(start(&mut app, at(0)).unwrap_err().contains("under way"));

    turn(&mut app, at(10));
    turn(&mut app, at(20));
    turn(&mut app, at(400));
    let sent = &app.pairing.level_view.sent;
    assert_eq!((sent.size, sent.pose), (Some(SIZE), Some(pose)), "it draws what the game does");

    // Its picture from before the move is not the one to compare.
    let away = PictureCamera { position: [900.0; 3], ..camera(&pose) };
    draws(&mut app, [0; 8], away);
    for ms in [500, 3000, 5000] {
        turn(&mut app, at(ms));
        assert_eq!(state(&app), "waiting");
    }
    let waits = app.pairing.level_view.compare.json()["waits_for"].clone();
    assert_eq!(waits, "the renderer to draw from the game's camera");

    draws(&mut app, [40, 40, 40, 40, 40, 40, 50, 41], camera(&pose));
    turn(&mut app, at(5100));
    turn(&mut app, at(5200));
    assert_eq!(state(&app), "waiting", "both hold still first");
    turn(&mut app, at(7000));
    let end = Instant::now() + Duration::from_secs(20);
    while state(&app) == "comparing" && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(2));
        turn(&mut app, at(7100));
    }
    let v = app.pairing.level_view.compare.json();
    let r = &v["result"];
    assert_eq!((&v["state"], &v["why"]), (&json!("done"), &Value::Null), "{v}");
    assert_eq!((&r["size"], &r["differing"], &r["max_channel"]), (&json!(SIZE), &json!(1), &json!(10)), "{v}");
    assert_eq!((&r["share"], &r["first"]), (&json!(0.125), &json!([2, 1])), "{v}");
    assert_eq!((&r["renderer"]["gaps"], &r["over_the_game"]), (&json!(["the sky"]), &json!([])), "{v}");
    let picture = |path: &Value| read_png(Path::new(path.as_str().unwrap())).unwrap();
    assert_eq!(picture(&r["game"]["path"]).pixels, frame([40; 8], None).rgba);
    assert_eq!(picture(&r["renderer"]["path"]).get(2, 1)[0], 50);
    let diff = picture(&r["diff"]);
    assert!(diff.get(2, 1)[0] > 64 && diff.get(0, 0)[0] == 10, "red where they differ");

    turn(&mut app, at(7200));
    turn(&mut app, at(7600));
    let sent = &app.pairing.level_view.sent;
    assert_eq!(sent.size, Some([64, 64]), "the pane's again");
    assert_ne!(sent.pose, Some(pose), "with the pane's lens");
}

#[test]
fn a_comparison_says_why_it_cannot_be_made() {
    let (_t, mut app, pose, now) = rig("compare-refused");
    app.pairing.held = false;
    assert!(start(&mut app, now).unwrap_err().contains("is playing"));
    app.pairing.published.as_mut().unwrap()["session_paused"] = json!(true);
    start(&mut app, now).unwrap();

    // What ends while it waits ends it.
    app.pairing.published.as_mut().unwrap()["map"] = json!("other");
    turn(&mut app, now);
    let v = app.pairing.level_view.compare.json();
    assert_eq!((&v["state"], &v["why"]), (&json!("failed"), &json!("the game is not on the open level")), "{v}");
    assert_eq!(app.pairing.level_view.compare.view(), None);

    app.pairing.published.as_mut().unwrap()["map"] = json!("example");
    draws(&mut app, [0; 8], PictureCamera { position: [900.0; 3], ..camera(&pose) });
    start(&mut app, now).unwrap();
    turn(&mut app, now);
    turn(&mut app, now + WAIT);
    let v = app.pairing.level_view.compare.json();
    assert_eq!(v["state"], "failed", "{v}");
    assert!(v["why"].as_str().unwrap().contains("after 90 s"), "{v}");

    // A game that has just come up was not sent the editor's camera yet:
    // that is waited for. The player's own view is refused.
    app.pairing.view.forget();
    start(&mut app, now).unwrap();
    turn(&mut app, now);
    let v = app.pairing.level_view.compare.json();
    assert_eq!((&v["state"], &v["waits_for"]), (&json!("waiting"), &json!("the game's camera")), "{v}");
    app.pairing.view.choose(Mode::Player, None);
    turn(&mut app, now);
    let v = app.pairing.level_view.compare.json();
    assert_eq!(v["state"], "failed", "{v}");
    assert!(v["why"].as_str().unwrap().contains("its player's view"), "{v}");

    app.pairing.published = None;
    assert!(start(&mut app, now).unwrap_err().contains("pair with a game"));
    app.pairing.level_view.stop();
    assert!(start(&mut app, now).unwrap_err().contains("is not drawn"));
}
