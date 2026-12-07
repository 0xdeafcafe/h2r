//! Play, Stop and the warm game against the invented game: the state machine
//! on the real link (`play::warm`).

use super::testing::fake::{Game, until};
use super::tests::{move_flag, paired};
use super::warm::PlayState;
use super::*;

/// The paired invented game, taken to be Studio's own and playing.
fn playing(tag: &str) -> (super::testing::Temp, Game, App, Play) {
    let (t, game, mut app, mut play) = paired(tag, "example", SessionKind::Local);
    play.child_endpoint = Some(Endpoint::Unix(game.path.clone()));
    play.own_game = Some(("example".into(), true));
    app.pairing.play_state = PlayState::Playing;
    app.frame.world.asked = crate::app::world::Source::Game;
    (t, game, app, play)
}

/// [`playing`], with a game that does not offer `sim.mount`: Stop pauses it.
fn playing_without_mount(tag: &str) -> (super::testing::Temp, Game, App, Play) {
    let (t, game, app, mut play) = playing(tag);
    play.methods.as_mut().expect("the method list").remove(SIM_MOUNT);
    assert!(!play.rests());
    (t, game, app, play)
}

/// A game that rests, stopped: its simulation unmounted, the state warm.
fn warm(tag: &str) -> (super::testing::Temp, Game, App, Play) {
    let (t, game, mut app, mut play) = playing(tag);
    play.request(Request::Stop);
    until(&mut play, &mut app, "the simulation unmounted", |_, _| game.agent.is_unmounted());
    assert_eq!(app.pairing.play_state, PlayState::Warm);
    (t, game, app, play)
}

/// A game without `sim.mount`, stopped: paused, the state warm.
fn warm_paused(tag: &str) -> (super::testing::Temp, Game, App, Play) {
    let (t, game, mut app, mut play) = playing_without_mount(tag);
    play.request(Request::Stop);
    until(&mut play, &mut app, "the pause", |p, _| p.paused);
    assert_eq!(app.pairing.play_state, PlayState::Warm);
    (t, game, app, play)
}

#[test]
fn a_first_start_that_reaches_its_level_is_playing() {
    let (_t, _game, mut app, mut play) = paired("warm-ready", "example", SessionKind::Local);
    play.child_endpoint = Some(Endpoint::Unix(_game.path.clone()));
    app.pairing.play_state = PlayState::Booting;
    play.finish_playtest(&mut app);
    assert_eq!(app.pairing.play_state, PlayState::Playing);
}

#[test]
fn stop_keeps_a_game_without_mount_paused_and_returns_the_preview() {
    let (_t, game, mut app, mut play) = playing_without_mount("warm-stop");
    app.pairing.input.request_capture();
    play.request(Request::Stop);
    until(&mut play, &mut app, "the game paused", |p, _| p.paused);
    assert_eq!(app.pairing.play_state, PlayState::Warm);
    assert_eq!(app.frame.world.asked, crate::app::world::Source::Draft, "the World is the preview");
    assert!(!app.pairing.input.captured());
    assert!(play.is_paired(), "the game stays loaded");
    assert!(game.agent.is_paused());
}

#[test]
fn stop_with_the_setting_off_ends_the_game() {
    // A game that rests ends too: the setting is the owner's say on Stop.
    for (tag, mount) in [("warm-off", true), ("warm-off-paused", false)] {
        let (_t, game, mut app, mut play) = if mount { playing(tag) } else { playing_without_mount(tag) };
        app.pairing.keep_game_loaded = false;
        play.request(Request::Stop);
        play.update(&mut app);
        assert_eq!(app.pairing.play_state, PlayState::Idle, "{tag}");
        assert_eq!(app.frame.world.asked, crate::app::world::Source::Draft, "{tag}");
        assert!(game.calls(SIM_MOUNT).is_empty(), "{tag}: ended, not unmounted");
    }
}

#[test]
fn the_next_play_unpauses_the_warm_game_at_the_camera() {
    let (_t, game, mut app, mut play) = warm_paused("warm-play");
    app.session.camera_mut().target = [3.0, 4.0, 5.0];
    play.request(Request::Play);
    until(&mut play, &mut app, "playing again", |_, a| a.pairing.play_state == PlayState::Playing);
    until(&mut play, &mut app, "the game running", |p, _| !p.paused);
    let moved = game.calls("sim.state.set");
    assert_eq!(moved.len(), 1, "the player is put at the editor camera once");
    assert_eq!(moved[0]["pos"], json!([3.0, 4.0, 5.0 + f64::from(LIFT)]));
    assert!(play.child.is_none() && play.is_paired(), "no second boot");
}

#[test]
fn edits_made_while_warm_wait_and_are_sent_on_play() {
    let (_t, game, mut app, mut play) = warm_paused("warm-edits");
    move_flag(&mut app, [5.0, 6.0, 7.0]);
    for _ in 0..20 {
        play.update(&mut app);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(game.calls("edit.batch").is_empty(), "a warm game is sent nothing");
    assert_eq!(app.pairing.play_state, PlayState::Warm);
    play.request(Request::Play);
    until(&mut play, &mut app, "playing again", |_, a| a.pairing.play_state == PlayState::Playing);
    assert!(!game.calls("edit.batch").is_empty(), "the queued edit went on Play");
}

#[test]
fn a_map_switch_ends_the_warm_game() {
    let (t, _game, mut app, mut play) = warm("warm-switch");
    app.dispatch(Action::OpenSource(t.map("elsewhere")));
    play.update(&mut app);
    assert_eq!(app.pairing.play_state, PlayState::Idle);
}

#[test]
fn the_game_exiting_ends_every_state() {
    let (_t, _game, mut app, mut play) = warm("warm-crash");
    play.child_gone(&mut app);
    assert_eq!(app.pairing.play_state, PlayState::Idle);
    // The next Play has no warm game to unpause: it boots fresh.
    assert_eq!(app.pairing.play_state.next(warm::Event::Launched), PlayState::Booting);
}

#[test]
fn the_setting_turned_off_ends_a_warm_game() {
    let (_t, _game, mut app, mut play) = warm("warm-setting");
    app.pairing.keep_game_loaded = false;
    play.update(&mut app);
    assert_eq!(app.pairing.play_state, PlayState::Idle);
}

#[test]
fn game_stop_ends_even_a_playing_game() {
    let (_t, _game, mut app, mut play) = playing("warm-end");
    play.request(Request::EndGame);
    play.update(&mut app);
    assert_eq!(app.pairing.play_state, PlayState::Idle);
}

/// A game that rests (`sim.mount`): Stop unmounts its simulation in place.
/// Nothing is paused or ended, the picture goes on drawing the Editor
/// camera, and the World stays on the game in the Render view.
#[test]
fn stop_unmounts_the_simulation_in_place() {
    let (_t, game, mut app, mut play) = playing("rest-stop");
    app.pairing.live_world = true;
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.request(Request::Stop);
    until(&mut play, &mut app, "the simulation unmounted", |_, _| !game.calls(SIM_MOUNT).is_empty());
    assert_eq!(game.calls(SIM_MOUNT), [json!({"mounted": false})]);
    assert!(game.agent.is_unmounted());
    assert!(!game.agent.is_paused(), "drawn every frame, not paused");
    assert!(app.pairing.held, "at rest");
    assert_eq!(app.pairing.play_state, PlayState::Warm);
    assert_eq!(app.pairing.view.mode(), camera::Mode::Editor, "the Editor camera again");
    assert_eq!(app.frame.world.asked, crate::app::world::Source::Game, "Render stays on the game");
    assert!(play.is_paired() && play.own_game(), "the same game");
    // Play from rest mounts it in the same game.
    app.world_release();
    until(&mut play, &mut app, "mounted again", |_, _| game.calls(SIM_MOUNT).len() >= 2);
    assert_eq!(game.calls(SIM_MOUNT).last(), Some(&json!({"mounted": true})));
    assert!(!game.agent.is_unmounted());
    assert!(play.child.is_none() && play.is_paired(), "no second boot");
}

/// The open map's game boots at rest once per map, in the background,
/// when `live_world` is on; off (tests, `game.settings`), nothing starts.
#[test]
fn opening_a_map_boots_its_game_at_rest_once() {
    let mut app = App::new();
    let mut play = Play::default();
    play.drive_rest(&mut app);
    assert!(app.pairing.requests.is_empty(), "no map open, live_world off");
    app.pairing.live_world = true;
    play.drive_rest(&mut app);
    assert!(app.pairing.requests.is_empty(), "no map open");
}
