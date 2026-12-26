//! `play::overlays` over the invented game (`play::testing::StageGame`).

use serde_json::json;

use super::*;
use crate::play::testing::{StageGame, Temp};

/// The views the tests turn on.
const SHOWN: [View; 2] = [View::KillVolumes, View::Nav];

fn shown() -> Sync {
    let mut overlays = Sync::default();
    for view in SHOWN {
        overlays.set(view, true);
    }
    overlays
}

/// The game's picture starts clean: a new game is told how far its lines
/// reach, and none is on.
#[test]
fn a_new_editor_game_starts_with_no_overlay() {
    let t = Temp::new("overlays-start");
    let mut game = StageGame::new(&t.0);
    let mut overlays = Sync::default();
    assert!(overlays.selection());
    assert_eq!(overlays.on().count(), 0);
    assert_eq!(overlays.step(&mut game, 1), Ok(1));
    assert_eq!(game.params("debug.view"), [&json!({"range": RANGE})]);
    // Nothing changed: nothing more is sent.
    assert_eq!(overlays.step(&mut game, 1), Ok(0));
}

#[test]
fn a_new_game_is_sent_the_range_and_the_views_that_are_on() {
    let t = Temp::new("overlays-views");
    let mut game = StageGame::new(&t.0);
    let mut overlays = shown();
    assert_eq!(overlays.step(&mut game, 1), Ok(1 + SHOWN.len()));
    let sent = game.params("debug.view");
    assert_eq!(game.names().len(), sent.len());
    assert_eq!(sent[0], &json!({"range": RANGE}));
    let mut names: Vec<_> = sent[1..].iter().map(|p| p["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    let mut want = SHOWN.map(View::name);
    want.sort_unstable();
    assert_eq!(names, want);
    assert!(sent[1..].iter().all(|p| p["on"] == true));
}

#[test]
fn a_toggle_sends_one_call() {
    let t = Temp::new("overlays-toggle");
    let mut game = StageGame::new(&t.0);
    let mut overlays = shown();
    overlays.step(&mut game, 1).unwrap();
    let before = game.names().len();
    overlays.set(View::Nav, false);
    // Setting what it already is changes nothing.
    overlays.set(View::KillVolumes, true);
    assert_eq!(overlays.step(&mut game, 1), Ok(1));
    assert_eq!(game.names().len(), before + 1);
    assert_eq!(game.calls.last().unwrap().1, json!({"name": "nav", "on": false}));
    overlays.set(View::Hitboxes, true);
    assert_eq!(overlays.step(&mut game, 1), Ok(1));
    assert_eq!(game.calls.last().unwrap().1, json!({"name": "hitboxes", "on": true}));
    // The selection is `editor.marks`' (play::presence): no debug.view.
    overlays.set_selection(false);
    assert_eq!(overlays.step(&mut game, 1), Ok(0));
    assert!(!overlays.selection());
}

#[test]
fn a_new_game_gets_the_set_again() {
    let t = Temp::new("overlays-again");
    let mut game = StageGame::new(&t.0);
    let mut overlays = shown();
    overlays.step(&mut game, 1).unwrap();
    overlays.set(View::Nav, false);
    overlays.set(View::Traces, true);
    // The next pairing: the whole set as it stands, not the toggles.
    let first = game.names().len();
    let on: Vec<_> = overlays.on().map(View::name).collect();
    assert_eq!(overlays.step(&mut game, 2), Ok(1 + on.len()));
    let again: Vec<_> = game.params("debug.view")[first + 1..]
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(again, on);
    assert!(again.contains(&"traces") && !again.contains(&"nav"));
    // The game gone for a frame, then back on the same pairing.
    overlays.forget();
    assert_eq!(overlays.step(&mut game, 2), Ok(1 + on.len()));
}

#[test]
fn a_refused_call_sends_the_set_again_next_frame() {
    let t = Temp::new("overlays-refused");
    let mut game = StageGame::new(&t.0);
    game.fail = Some("debug.view");
    let mut overlays = shown();
    let why = overlays.step(&mut game, 1).unwrap_err();
    assert!(why.contains("debug.view"), "{why}");
    game.fail = None;
    assert_eq!(overlays.step(&mut game, 1), Ok(1 + SHOWN.len()));
}
