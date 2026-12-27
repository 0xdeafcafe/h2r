//! `play::input` over a recording link: captured keys make the window's pad,
//! release makes a neutral one, and nothing is sent while released.

use serde_json::json;

use super::*;

/// A game that records what it was sent.
#[derive(Default)]
struct Rec {
    calls: Vec<(String, Value)>,
    fail: bool,
}

impl Link for Rec {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        if self.fail {
            return Err("refused".into());
        }
        self.calls.push((method.to_owned(), params));
        Ok(Value::Null)
    }
}

impl Rec {
    /// The one step of the newest `input.pad`.
    fn last_step(&self) -> Value {
        let (method, params) = self.calls.last().expect("a call");
        assert_eq!(method, "input.pad");
        assert_eq!(params["steps"].as_array().map(Vec::len), Some(1));
        params["steps"][0].clone()
    }
}

fn keys(names: &[&'static str]) -> Frame {
    Frame { keys: names.iter().copied().collect(), ..Default::default() }
}

/// A captured panel: capture asked for and decided, the neutral pad sent.
fn captured(game: &mut Rec, view: &mut camera::Sync, t0: Instant) -> Capture {
    let mut c = Capture::default();
    c.request_capture();
    assert_eq!(c.drive(Some(game), view, t0), Ok(true));
    assert!(c.captured());
    c
}

#[test]
fn captured_keys_make_the_pad_the_game_window_makes() {
    let (mut game, mut view, t0) = (Rec::default(), camera::Sync::default(), Instant::now());
    let mut c = captured(&mut game, &mut view, t0);
    // The capture's first pad is neutral: the game's own pad is taken over.
    assert_eq!(game.last_step(), json!({}));
    // W walks, Space jumps, Shift is bound to nothing.
    c.feed(&keys(&["KeyW", "Space", "ShiftLeft"]));
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK), Ok(true));
    let step = game.last_step();
    assert_eq!(step["buttons"], json!(["a"]));
    assert_eq!(step["left"], json!([0.0, 1.0]));
    // E is X, left ctrl the left thumb, D strafes right.
    c.feed(&keys(&["KeyE", "ControlLeft", "KeyD"]));
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK * 2), Ok(true));
    let step = game.last_step();
    assert_eq!(step["buttons"], json!(["x", "ls"]));
    assert_eq!(step["left"], json!([1.0, 0.0]));
}

#[test]
fn the_mouse_fires_and_looks_and_the_capturing_click_is_not_a_shot() {
    let (mut game, mut view, t0) = (Rec::default(), camera::Sync::default(), Instant::now());
    let mut c = captured(&mut game, &mut view, t0);
    // The click that captured is still down.
    let held = Frame { mouse: vec![MouseButton::Left], ..Default::default() };
    c.feed(&held);
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK), Ok(false));
    // Up, then a shot.
    c.feed(&Frame::default());
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK * 2), Ok(false));
    c.feed(&held);
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK * 3), Ok(true));
    assert_eq!(game.last_step()["rt"], json!(1.0));
    // Moving the mouse right turns the right stick right.
    c.feed(&Frame { look: (12.0, 0.0), ..Default::default() });
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK * 4), Ok(true));
    let right = game.last_step()["right"][0].as_f64().unwrap();
    assert!(right > 0.0 && right <= 1.0, "{right}");
}

#[test]
fn a_physical_gamepad_adds_to_the_keyboard() {
    let (mut game, mut view, t0) = (Rec::default(), camera::Sync::default(), Instant::now());
    let mut c = captured(&mut game, &mut view, t0);
    let mut held = HostPadState { right_stick: (0.0, -0.5), right_trigger: 0.25, ..Default::default() };
    held.buttons.set(HostButton::South, true);
    held.buttons.set(HostButton::East, true);
    c.feed(&Frame { pad: PadSample::of(&held), ..keys(&["Space"]) });
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK), Ok(true));
    let step = game.last_step();
    assert_eq!(step["buttons"], json!(["a", "b"]));
    assert_eq!(step["right"], json!([0.0, -0.5]), "as far over as it is held");
    assert_eq!(step["rt"], json!(0.25));
}

/// A button held is pressed once, and one of a controller nobody plays with
/// is none.
#[test]
fn a_button_is_pressed_in_the_frame_it_goes_down() {
    let (mut game, mut view, t0) = (Rec::default(), camera::Sync::default(), Instant::now());
    let start = Frame { pad: PadSample { buttons: vec!["start"], ..Default::default() }, ..Default::default() };
    assert!(!Capture::default().presses(&start, "start"));
    let mut c = captured(&mut game, &mut view, t0);
    assert!(c.presses(&start, "start") && !c.presses(&start, "a"));
    c.feed(&start);
    assert!(!c.presses(&start, "start"), "it is held");
    c.feed(&Frame::default());
    assert!(c.presses(&start, "start"));
}

#[test]
fn an_unchanged_pad_is_not_sent_again_and_a_change_holds_for_the_tick() {
    let (mut game, mut view, t0) = (Rec::default(), camera::Sync::default(), Instant::now());
    let mut c = captured(&mut game, &mut view, t0);
    c.feed(&keys(&["KeyW"]));
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK), Ok(true));
    let sent = game.calls.len();
    c.feed(&keys(&["KeyW"]));
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK * 2), Ok(false));
    // A change inside the tick is held back to the next.
    c.feed(&keys(&["KeyW", "Space"]));
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK * 2 + TICK / 2), Ok(false));
    assert_eq!(game.calls.len(), sent);
    c.feed(&keys(&["KeyW", "Space"]));
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK * 3), Ok(true));
    assert_eq!(game.calls.len(), sent + 1);
}

#[test]
fn release_sends_a_neutral_pad_and_nothing_is_sent_after() {
    let (mut game, mut view, t0) = (Rec::default(), camera::Sync::default(), Instant::now());
    let mut c = captured(&mut game, &mut view, t0);
    c.feed(&keys(&["KeyW", "Space"]));
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK), Ok(true));
    assert_ne!(game.last_step(), json!({}));
    c.request_release();
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK * 2), Ok(true));
    assert!(!c.captured());
    assert_eq!(game.last_step(), json!({}));
    let sent = game.calls.len();
    // Released: keys fed, frames driven, a second release: nothing goes out.
    for i in 3..8u32 {
        c.feed(&keys(&["KeyW"]));
        c.request_release();
        assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK * i), Ok(false));
    }
    assert_eq!(game.calls.len(), sent);
}

#[test]
fn nothing_is_sent_while_released() {
    let (mut game, mut view, t0) = (Rec::default(), camera::Sync::default(), Instant::now());
    let mut c = Capture::default();
    for i in 0..5u32 {
        c.feed(&keys(&["KeyW"]));
        assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK * i), Ok(false));
    }
    assert!(game.calls.is_empty());
}

#[test]
fn capture_is_refused_with_no_own_game() {
    let (mut view, t0) = (camera::Sync::default(), Instant::now());
    let mut c = Capture::default();
    c.request_capture();
    assert_eq!(c.drive(None, &mut view, t0), Err(NO_GAME.to_owned()));
    assert!(!c.captured());
    // And it does not stay asked for.
    assert_eq!(c.drive(None, &mut view, t0 + TICK), Ok(false));
}

#[test]
fn the_camera_goes_to_player_on_capture_and_back_on_release() {
    let (mut game, mut view, t0) = (Rec::default(), camera::Sync::default(), Instant::now());
    view.choose(Mode::Editor, None);
    let mut c = captured(&mut game, &mut view, t0);
    assert_eq!(view.mode(), Mode::Player);
    c.feed(&keys(&[]));
    c.request_release();
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK), Ok(true));
    assert_eq!(view.mode(), Mode::Editor);
}

#[test]
fn a_hidden_panel_or_a_lost_game_releases() {
    let (mut game, mut view, t0) = (Rec::default(), camera::Sync::default(), Instant::now());
    // The panel stops feeding: the next frame releases, neutral.
    let mut c = captured(&mut game, &mut view, t0);
    c.feed(&keys(&["KeyW"]));
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK), Ok(true));
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK * 2), Ok(true));
    assert!(!c.captured());
    assert_eq!(game.last_step(), json!({}));
    // The game goes away: released with a message, nothing to send to.
    let mut c = captured(&mut game, &mut view, t0 + TICK * 3);
    c.feed(&keys(&["KeyW"]));
    assert!(c.drive(None, &mut view, t0 + TICK * 4).is_err());
    assert!(!c.captured());
}

#[test]
fn a_failed_send_is_reported_and_tried_again() {
    let (mut game, mut view, t0) = (Rec::default(), camera::Sync::default(), Instant::now());
    let mut c = captured(&mut game, &mut view, t0);
    game.fail = true;
    c.feed(&keys(&["KeyW"]));
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK), Err("refused".into()));
    game.fail = false;
    c.feed(&keys(&["KeyW"]));
    assert_eq!(c.drive(Some(&mut game), &mut view, t0 + TICK * 2), Ok(true));
    assert_eq!(game.last_step()["left"], json!([0.0, 1.0]));
}
