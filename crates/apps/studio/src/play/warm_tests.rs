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
    // Studio's own game: the link's session is one it launched, so it may
    // stop it (`session::Resolver::may_stop`).
    app.pairing.resolver.end();
    app.pairing.resolver.begin(session::Origin::Launched, Endpoint::Unix(game.path.clone()), None).unwrap();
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

#[cfg(unix)]
#[test]
fn an_owned_level_spawn_launch_survives_an_early_socket_loss_and_becomes_playing() {
    let (_t, game, mut app, mut play) = paired("owned-level-spawn-retry", "example", SessionKind::Local);
    let endpoint = Endpoint::Unix(game.path.clone());
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    play.child_endpoint = Some(endpoint.clone());
    play.own_game = Some(("example".into(), true));
    play.own_document = Some("example".into());
    app.pairing.resolver.end();
    app.pairing.resolver.begin(session::Origin::Launched, endpoint, None).unwrap();
    app.pairing.play_state = PlayState::Booting;
    play.waiting = Waiting::Launch;
    play.pending_spawn = None;
    play.on_event(&mut app, Event::Lost("initial socket has not opened yet".into()));
    assert_eq!(play.waiting, Waiting::Launch, "level-spawn readiness survives independently of editor placement");
    assert!(play.methods.is_none() && play.status.is_none());
    assert!(play.pending_spawn.is_none());
    play.continue_playtest(&mut app);
    assert_eq!(app.pairing.play_state, PlayState::Booting, "a dropped link does not fabricate readiness");
    until(&mut play, &mut app, "the owned game answered capabilities/status and finished launch", |p, a| {
        p.is_paired() && p.methods.is_some() && p.status.is_some() && a.pairing.play_state == PlayState::Playing
    });
    assert!(play.own_game());
    assert_eq!(app.pairing.resolver.current().unwrap().origin, session::Origin::Launched);
    assert_eq!(play.waiting, Waiting::Idle);
    assert!(game.calls("sim.state.set").is_empty(), "the level's spawn was not replaced or replayed");
    play.stop_world(&mut app);
}

#[cfg(unix)]
#[test]
fn unrelated_launches_and_dispatched_spawns_are_not_replayed_after_a_drop() {
    for dispatched in [false, true] {
        let tag = if dispatched { "owned-dispatched-spawn-loss" } else { "unrelated-launch-loss" };
        let (t, game, mut app, mut play) = paired(tag, "example", SessionKind::Local);
        play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
        play.child_endpoint = Some(Endpoint::Unix(game.path.clone()));
        play.own_game = Some(("example".into(), true));
        app.pairing.play_state = PlayState::Booting;
        if dispatched {
            play.waiting = Waiting::Spawn(Instant::now());
            play.pending_spawn = Some(Destination::Position([1.0, 2.0, 3.0]));
        } else {
            play.waiting = Waiting::Launch;
            play.pending_spawn = None;
            // A non-owned endpoint gains no launch wait merely because
            // some child is tracked by this editor.
            play.child_endpoint = Some(Endpoint::Unix(t.0.join("another-child.sock")));
        }
        play.on_event(&mut app, Event::Lost("the transport failed".into()));
        assert_eq!(play.waiting, Waiting::Idle);
        assert!(play.pending_spawn.is_none());
        assert!(game.calls("sim.state.set").is_empty());
        play.stop_game(&mut app);
    }
}

/// A level that finishes reading as the player is moved to his place does not
/// drop the start, and a move that comes to nothing does not leave the game
/// that is up "starting".
#[cfg(unix)]
#[test]
fn a_start_is_over_once_the_game_is_up_and_nothing_is_waited_for() {
    let (_t, game, mut app, mut play) = paired("start-over", "example", SessionKind::Local);
    until(&mut play, &mut app, "the level's gameplay", |p, a| {
        p.status.as_ref().is_some_and(|s| s.at.phase == Phase::Gameplay) && p.map_match(a) == MapMatch::Same
    });
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    play.child_endpoint = Some(Endpoint::Unix(game.path.clone()));
    play.own_game = Some(("example".into(), true));
    app.pairing.play_state = PlayState::Booting;
    let ticket = Instant::now();
    play.waiting = Waiting::Spawn(ticket);
    play.pending_spawn = Some(Destination::Position([1.0, 2.0, 3.0]));
    play.play_world = app.session.world_rev().wrapping_add(1);
    play.update(&mut app);
    assert_eq!(play.waiting, Waiting::Spawn(ticket), "the move is still waited for");
    assert_eq!(app.pairing.play_state, PlayState::Booting);

    play.waiting = Waiting::Idle;
    play.pending_spawn = None;
    play.continue_playtest(&mut app);
    assert_eq!(app.pairing.play_state, PlayState::Playing);
    play.stop_game(&mut app);
}

#[test]
fn stop_keeps_a_game_without_mount_paused_and_returns_the_preview() {
    let (_t, game, mut app, mut play) = playing_without_mount("warm-stop");
    app.pairing.input.request_capture();
    play.request(Request::Stop);
    until(&mut play, &mut app, "the game paused", |p, _| p.paused);
    assert_eq!(app.pairing.play_state, PlayState::Warm);
    assert_eq!(app.frame.world.asked, crate::app::world::Source::Game, "the World stays the game's picture");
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
        assert_eq!(app.frame.world.asked, crate::app::world::Source::Game, "{tag}: the World still asks for the game");
        assert!(game.calls(SIM_MOUNT).is_empty(), "{tag}: ended, not unmounted");
    }
}

#[test]
fn stop_does_not_keep_an_accelerated_game_for_normal_play() {
    let (_t, game, mut app, mut play) = playing("warm-accelerated");
    play.rest_tried = Some("example".into());
    app.pairing.sim_speed = 4;
    app.pairing.bots_seated = true;
    play.request(Request::Stop);
    play.update(&mut app);
    assert_eq!(app.pairing.play_state, PlayState::Idle);
    assert!(game.calls(SIM_MOUNT).is_empty());
    // The invented game has no child process to reap.
    play.child_gone(&mut app);
    assert_eq!(app.pairing.sim_speed, 1);
    assert!(!app.pairing.bots_seated);
    app.pairing.live_world = true;
    play.drive_rest(&mut app, Instant::now());
    assert_eq!(app.pairing.requests, [Request::StartAtRest]);
}

#[test]
fn the_next_play_unpauses_the_warm_game_at_the_camera() {
    let (_t, game, mut app, mut play) = warm_paused("warm-play");
    // A quick Stop can freeze the session before the startup tick threshold.
    // Even a pause renewal falling due during placement must let it advance.
    play.status.as_mut().unwrap().at.map_ticks = 1;
    play.warm_pause_at = None;
    app.session.camera_mut().target = [3.0, 4.0, 5.0];
    play.request(Request::Play);
    until(&mut play, &mut app, "playing again", |_, a| a.pairing.play_state == PlayState::Playing);
    until(&mut play, &mut app, "the game running", |p, _| !p.paused);
    assert!(game.edits.lock().unwrap().teleport_map_ticks >= SPAWN_AFTER_TICKS);
    let moved = game.calls("sim.state.set");
    assert_eq!(moved.len(), 1, "the player is put at the editor camera once");
    assert_eq!(moved[0]["pos"], json!([3.0, 4.0, 5.0 + f64::from(LIFT)]));
    assert!(play.child.is_none() && play.is_paired(), "no second boot");
}

#[test]
fn stop_keeps_live_edits_flowing_without_mounting_the_simulation() {
    let (_t, game, mut app, mut play) = warm("warm-live-edits");
    play.live_edits = true;
    move_flag(&mut app, [5.0, 6.0, 7.0]);
    until(&mut play, &mut app, "the edit acknowledged at rest", |p, _| {
        !game.calls("edit.batch").is_empty() && !p.edit_in_flight()
    });
    assert_eq!(game.calls("edit.batch").len(), 1);
    assert!(game.agent.is_unmounted());
    assert_eq!(app.pairing.play_state, PlayState::Warm);
    assert!(game.calls("map.reload").is_empty());
    assert_eq!(game.calls(SIM_MOUNT), [json!({"mounted": false})]);
}

#[test]
fn the_background_launch_holds_until_an_explicit_play_releases_it() {
    let (_t, game, mut app, mut play) = playing("first-held-play");
    app.pairing.held = true;
    app.pairing.play_state = PlayState::Booting;
    play.waiting = Waiting::Launch;
    play.continue_playtest(&mut app);
    assert!(app.pairing.held && game.calls(SIM_MOUNT).is_empty());
    let state = crate::api::Api::new().call(&mut app, "play.state", json!({})).unwrap();
    assert_eq!(state["state"], "warm");
    play.request(Request::Play);
    until(&mut play, &mut app, "Play mounted the held start", |_, _| !game.calls(SIM_MOUNT).is_empty());
    assert_eq!(game.calls(SIM_MOUNT), [json!({"mounted":true})]);
    assert!(play.is_playing(&app));
    assert_eq!(app.pairing.view.mode(), camera::Mode::Player);
}

#[test]
fn play_during_the_opening_journal_read_waits_and_rechecks_access() {
    for clean in [true, false] {
        let (_t, game, mut app, mut play) = playing(if clean { "opening-clean" } else { "opening-edited" });
        play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
        app.pairing.held = true;
        app.pairing.play_state = PlayState::Warm;
        app.pairing.shown = None;
        play.status.as_mut().unwrap().at.map_ticks = 0;
        play.edits.own_start = true;
        play.edits.journal_requested = true;
        play.edits.journal_ready = false;
        play.live_edits = false;
        let epoch = play.edits.epoch.unwrap();
        let pos = [3., 4., 5.];
        play.walk_here(&mut app, Some(pos));
        assert_eq!(play.edits.opening_walk, Some(pos));
        assert!(app.pairing.held && game.calls(SIM_MOUNT).is_empty());
        // A busy load can outlast the link timeout. Play must keep the
        // user's request while the same epoch's journal is fetched again.
        let mut timeout = agent_proto::RpcError::new(agent_proto::code::UNAVAILABLE, "busy");
        timeout.data = Some(json!({"timeout": true}));
        play.edit_journal(&mut app, epoch, Err(timeout));
        assert!(play.edits.journal_requested);
        assert_eq!(play.edits.opening_walk, Some(pos));
        assert!(app.pairing.held && game.calls(SIM_MOUNT).is_empty());
        let changes = if clean { json!([]) } else { json!([{"stale":false}]) };
        play.edit_journal(&mut app, epoch, Ok(json!({"changes": changes})));
        play.take_requests(&mut app, Instant::now());
        assert_eq!(play.edits.opening_walk, None);
        assert_eq!(play.pending_spawn.is_some(), clean);
        assert_eq!(app.pairing.held, !clean);
        if !clean {
            assert!(!play.live_edits);
            assert!(game.calls(SIM_MOUNT).is_empty());
        }
    }
}

#[test]
fn a_tick_zero_walk_waits_for_the_first_local_player_after_mounting() {
    let (_t, game, mut app, mut play, views) = at_rest_with_views("tick-zero-walk");
    app.pairing.play_state = PlayState::Warm;
    moves_the_game(&mut play, &mut app, &views, [1., 2., 3.]);
    app.pairing.shown = None;
    play.status.as_mut().unwrap().at.map_ticks = 0;
    play.walk_here(&mut app, Some([3., 4., 5.]));
    assert!(play.pending_spawn.is_some());
    assert!(!app.pairing.held);
    play.drive_camera(&mut app);
    assert_eq!(app.pairing.view.mode(), camera::Mode::Player);
    until(&mut play, &mut app, "camera handed to the placed player", |p, _| {
        let reset = views.lock().unwrap().iter().any(|v| v["reset"] == true);
        assert!(!reset || p.pending_spawn.is_none(), "the editor eye stays until placement");
        reset
    });
    assert_eq!(game.calls(SIM_MOUNT), [json!({"mounted":true})]);
    let moves = game.calls("sim.state.set");
    assert_eq!(moves[0]["pos"], json!([3.0, 4.0, 5.0]));
    assert!(moves[0]["yaw"].is_number() && moves[0]["pitch"].is_number());
}

#[test]
fn edits_made_during_a_session_pause_wait_and_are_sent_on_play() {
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

/// Opening another document sends the one game to the new level, from a
/// playing game at rest with a spawn wait left over, and again for a second
/// switch: each time the old game ends, nothing of its wait is left, and
/// the next frame asks for the new level's game.
#[test]
fn opening_another_document_switches_the_game_at_rest() {
    let (t, _game, mut app, mut play) = playing("switch-rest");
    app.pairing.live_world = true;
    app.pairing.held = true;
    play.own_document = Some("example".into());
    // The state a timed-out spawn leaves must not block the switch.
    play.waiting = Waiting::Launch;
    play.pending_spawn = Some(Destination::Position([0.0, 0.0, 0.0]));
    app.dispatch(Action::OpenSource(t.map("elsewhere")));
    play.update(&mut app);
    assert_eq!(app.pairing.play_state, PlayState::Idle, "the old level's game ended");
    assert!(play.own_game.is_none() && play.own_document.is_none());
    assert!(play.waiting == Waiting::Idle && play.pending_spawn.is_none());
    assert_eq!(app.pairing.requests, [Request::StartAtRest], "the new level's game is asked for");
    // The second switch: a game started for "elsewhere" follows to "example".
    app.pairing.requests.clear();
    play.own_game = Some(("elsewhere".into(), true));
    play.own_document = Some("elsewhere".into());
    app.pairing.play_state = PlayState::Booting;
    app.dispatch(Action::OpenSource(t.map("example")));
    play.update(&mut app);
    assert_eq!(app.pairing.play_state, PlayState::Idle);
    assert_eq!(app.pairing.requests, [Request::StartAtRest]);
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

#[cfg(unix)]
#[test]
fn api_stop_reaps_a_preconnect_owned_child_and_cancels_its_restart() {
    for lost in [false, true] {
        let t = super::testing::Temp::new(if lost { "owned-child-lost-stop" } else { "owned-child-starting-stop" });
        let mut app = super::tests::editor(&t);
        let mut play = Play::default();
        play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
        play.child_endpoint = Some(Endpoint::Unix(t.0.join("never-connected.sock")));
        play.own_game = Some(("example".into(), true));
        play.own_document = Some("example".into());
        if lost { play.conn = Conn::Lost("guest failed before opening its socket".into()); }
        app.pairing.play_state = PlayState::Booting;
        app.pairing.live_world = true;
        play.update(&mut app);
        assert!(app.pairing.resolver.current().is_none());
        assert!(play.child.is_some());
        let answer = crate::api::Api::new().call(&mut app, studio_proto::method::GAME_STOP, json!({})).unwrap();
        assert_eq!(answer["requested"], true);
        play.update(&mut app);
        assert!(play.child.is_none(), "the owned child is killed and reaped without connecting");
        assert!(play.own_game.is_none());
        assert!(play.child_endpoint.is_none());
        assert!(app.pairing.run.is_stopped(Some("example")));
        for _ in 0..3 { play.update(&mut app); }
        assert!(play.child.is_none());
        assert!(app.pairing.requests.is_empty(), "a stopped failed launch is not automatically restarted");
    }
}

/// A game that rests (`sim.mount`): Stop unmounts its simulation in place.
/// Nothing is paused or ended, the picture goes on drawing the Editor
/// camera, and the World stays on the Draft.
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
    play.drive_rest(&mut app, Instant::now());
    assert!(app.pairing.requests.is_empty(), "no map open, live_world off");
    app.pairing.live_world = true;
    play.drive_rest(&mut app, Instant::now());
    assert!(app.pairing.requests.is_empty(), "no map open");
}

/// The game at rest exits on its own: the World keeps Studio's own frame
/// and says why, the Log says how it ended, and it is started again once
/// after the backoff. A second exit in a row stops with the reason and
/// **Restart**.
#[test]
fn an_exit_at_rest_keeps_the_draft_restarts_once_then_stops() {
    use crate::app::world::Source;
    let t = super::testing::Temp::new("rest-exit");
    let mut app = super::tests::editor(&t);
    let mut play = Play::default();
    app.pairing.live_world = true;
    app.frame.world.asked = Source::Game;
    app.pairing.requests.clear();
    let exit_at = |play: &mut Play, app: &mut App, now: Instant| {
        play.own_game = Some(("example".into(), true));
        app.pairing.held = true;
        let text = "loading example\nthread 'main' panicked at render.rs:12\n";
        play.child_exited(app, exit::Exited::new(None, Some(11), text, None), now);
    };
    let now = Instant::now();
    exit_at(&mut play, &mut app, now);
    assert_eq!(app.frame.world.asked, Source::Game, "the game is still asked for");
    let shown = app.world_shown();
    assert_eq!(shown.source, Source::Draft, "ick's frame stays");
    assert!(shown.why.as_deref().is_some_and(|w| w.contains("signal 11") && w.contains("panicked")), "{shown:?}");
    assert!(app.log().iter().any(|l| l.status.is_error() && l.status.text().contains("SIGSEGV")));
    assert!(app.log().iter().any(|l| l.status.text().contains("loading example")), "the log's tail");
    assert_eq!(app.pairing.restarts, 1);
    assert!(play.restarting() && app.pairing.start_failure.is_none());
    play.drive_rest(&mut app, now);
    assert!(app.pairing.requests.is_empty(), "not before the backoff");
    play.drive_rest(&mut app, now + exit::BACKOFF);
    assert_eq!(app.pairing.requests, [Request::StartAtRest], "one restart");
    assert_eq!(app.pairing.restarts, 1, "the restart keeps its count");
    app.pairing.requests.clear();

    exit_at(&mut play, &mut app, now + exit::BACKOFF * 2);
    assert!(!play.restarting(), "a second exit stops");
    assert!(app.pairing.start_failure.as_deref().is_some_and(|w| w.contains("signal 11")));
    play.drive_rest(&mut app, now + exit::BACKOFF * 10);
    assert!(app.pairing.requests.is_empty(), "nothing starts until Restart");
    assert_eq!(app.world_shown().source, Source::Draft);
    // Restart is the owner's: it starts the game again.
    play.retry_rest(&mut app);
    play.drive_rest(&mut app, now + exit::BACKOFF * 10);
    assert_eq!(app.pairing.requests, [Request::StartAtRest]);
}

/// An own game of `document`'s that ended with code 101, in `state`.
fn exits(play: &mut Play, app: &mut App, document: &str, state: PlayState, held: bool, now: Instant) {
    play.own_game = Some((document.into(), true));
    play.own_document = Some(document.into());
    app.pairing.play_state = state;
    app.pairing.held = held;
    play.child_exited(app, exit::Exited::new(Some(101), None, "", None), now);
}

/// A game that exits while it is played comes back once, at rest and not
/// in Play, with why the last one ended on the World until the new one
/// shows. A second exit in a row waits for **Restart game**.
#[test]
fn an_exit_while_playing_comes_back_at_rest_once() {
    let t = super::testing::Temp::new("play-exit");
    let mut app = super::tests::editor(&t);
    let mut play = Play::default();
    app.pairing.live_world = true;
    app.pairing.requests.clear();
    let now = Instant::now();
    play.reload_why = Some(("placements".into(), now));
    exits(&mut play, &mut app, "example", PlayState::Playing, false, now);
    assert!(play.restarting() && app.pairing.start_failure.is_none());
    assert_eq!(app.pairing.play_state, PlayState::Idle);
    assert!(play.reload_why.is_none(), "the start after it is no reload");
    play.publish(&mut app);
    assert_eq!(app.pairing.recovery.name(), "restarting");
    assert_eq!(app.pairing.recovery.reason().as_deref(), Some("The game exited with code 101"));
    play.drive_rest(&mut app, now + exit::BACKOFF);
    assert_eq!(app.pairing.requests, [Request::StartAtRest], "at rest, not Play");
    app.pairing.requests.clear();

    // On its way: the reason is still there.
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    play.publish(&mut app);
    assert_eq!(app.pairing.recovery.name(), "starting");
    assert_eq!(app.pairing.recovery.json()["after"], "The game exited with code 101");
    play.stop_game(&mut app);

    exits(&mut play, &mut app, "example", PlayState::Playing, false, now + exit::BACKOFF * 2);
    assert!(!play.restarting(), "a second exit stops");
    assert_eq!(
        app.pairing.start_failure.as_deref(),
        Some("The live view closed before it showed example. The game exited with code 101")
    );
    assert_eq!(app.pairing.exited.as_ref().and_then(|e| e.code), Some(101));
    play.drive_rest(&mut app, now + exit::BACKOFF * 10);
    assert!(app.pairing.requests.is_empty());
}

/// A game at rest whose level is up is `Playing` and held: it is at rest,
/// and its exit is one of a game at rest.
#[test]
fn a_game_at_rest_that_was_up_restarts_too() {
    let t = super::testing::Temp::new("rest-up-exit");
    let mut app = super::tests::editor(&t);
    let mut play = Play::default();
    app.pairing.live_world = true;
    exits(&mut play, &mut app, "example", PlayState::Playing, true, Instant::now());
    assert!(play.restarting());
    assert_eq!(app.pairing.restarts, 1);
}

/// A start for Play that dies before its level, and a game of no document
/// (a film, a stage), start nothing on their own: the reason stays.
#[test]
fn a_start_for_play_that_dies_on_its_way_waits_for_restart() {
    let t = super::testing::Temp::new("play-boot-exit");
    let mut app = super::tests::editor(&t);
    let mut play = Play::default();
    app.pairing.live_world = true;
    exits(&mut play, &mut app, "example", PlayState::Booting, false, Instant::now());
    assert!(!play.restarting() && app.pairing.start_failure.is_some());

    play.own_game = Some(("film".into(), true));
    app.pairing.play_state = PlayState::Playing;
    play.child_exited(&mut app, exit::Exited::new(Some(1), None, "", None), Instant::now());
    assert!(!play.restarting());
}

/// An app over a folder of `maps`, the first one open, the next ones
/// opening on the worker.
fn folder(t: &super::testing::Temp, maps: &[&str]) -> App {
    for map in maps {
        t.map(map);
    }
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.loads.background = true;
    app.dispatch(crate::app::Action::OpenSource(t.0.clone()));
    app.dispatch(crate::app::Action::SelectMap(maps[0].into()));
    app.wait_loads();
    assert_eq!(app.session.map_name(), Some(maps[0]));
    app.pairing.live_world = true;
    app.pairing.requests.clear();
    app
}

/// The old level's game exits while another level loads, and a third one is
/// opened before that landed: no game of an old level is started, and the
/// last one's starts at once, with none of the exit's wait, count or reason.
#[test]
fn an_exit_during_a_map_switch_is_not_the_next_levels() {
    let t = super::testing::Temp::new("switch-exit");
    let mut app = folder(&t, &["alpha", "beta", "gamma"]);
    let mut play = Play::default();
    let now = Instant::now();
    exits(&mut play, &mut app, "alpha", PlayState::Warm, true, now);
    app.dispatch(crate::app::Action::SelectMap("beta".into()));
    play.drive_rest(&mut app, now + exit::BACKOFF);
    assert!(app.pairing.requests.is_empty(), "alpha's game would only be ended");
    app.dispatch(crate::app::Action::SelectMap("gamma".into()));
    play.drive_rest(&mut app, now + exit::BACKOFF);
    assert!(app.pairing.requests.is_empty());

    app.wait_loads();
    assert_eq!(app.session.map_name(), Some("gamma"));
    play.drive_rest(&mut app, now);
    assert_eq!(app.pairing.requests, [Request::StartAtRest], "no backoff of alpha's");
    assert_eq!(play.rest_tried.as_deref(), Some("gamma"));
    assert!(app.pairing.exited.is_none() && app.pairing.start_failure.is_none());
    assert_eq!(app.pairing.restarts, 0, "its own restart is still owed");
}

/// A cancelled switch leaves no level, so nothing starts; the old level
/// opened again gets the restart its exited game was owed.
#[test]
fn a_switch_that_is_cancelled_gives_the_old_level_its_restart() {
    let t = super::testing::Temp::new("switch-cancel");
    let mut app = folder(&t, &["alpha", "beta"]);
    let mut play = Play::default();
    let now = Instant::now();
    exits(&mut play, &mut app, "alpha", PlayState::Warm, true, now);
    app.dispatch(crate::app::Action::SelectMap("beta".into()));
    app.cancel_load();
    app.wait_loads();
    assert_eq!(app.session.map_name(), None);
    play.drive_rest(&mut app, now + exit::BACKOFF);
    assert!(app.pairing.requests.is_empty(), "no level is open");

    app.dispatch(crate::app::Action::SelectMap("alpha".into()));
    app.wait_loads();
    assert_eq!(app.session.map_name(), Some("alpha"));
    play.drive_rest(&mut app, now);
    assert!(app.pairing.requests.is_empty(), "the exit's wait still counts");
    play.drive_rest(&mut app, now + exit::BACKOFF);
    assert_eq!(app.pairing.requests, [Request::StartAtRest]);
    assert_eq!(app.pairing.restarts, 1, "its one restart is spent");
}

/// A Stop taken in the same frame as the automatic start it is meant to
/// stop wins, in either order.
#[test]
fn a_stop_beside_an_automatic_start_wins() {
    for stop_first in [true, false] {
        let t = super::testing::Temp::new(if stop_first { "stop-start" } else { "start-stop" });
        let mut app = super::tests::editor(&t);
        let mut play = Play::default();
        app.pairing.live_world = true;
        app.pairing.requests.clear();
        play.drive_rest(&mut app, Instant::now());
        assert_eq!(app.pairing.requests, [Request::StartAtRest]);
        app.pairing.requests.insert(usize::from(!stop_first), Request::EndGame);
        play.take_requests(&mut app, Instant::now());
        assert!(app.pairing.run.is_stopped(Some("example")));
        assert!(play.rest_copy.is_none() && play.child.is_none(), "nothing is on its way");
        play.drive_rest(&mut app, Instant::now());
        assert!(app.pairing.requests.is_empty(), "stopped until Restart");
    }
}

/// `game.stop` while the level's game is only being prepared, or waits to
/// be started again after an exit: there is no process to end yet, and the
/// start is called off.
#[test]
fn game_stop_calls_off_a_start_that_has_no_process_yet() {
    for after_an_exit in [false, true] {
        let t = super::testing::Temp::new(if after_an_exit { "stop-restart-due" } else { "stop-preparing" });
        let mut app = super::tests::editor(&t);
        let mut play = Play::default();
        app.pairing.live_world = true;
        app.pairing.requests.clear();
        let now = Instant::now();
        if after_an_exit {
            exits(&mut play, &mut app, "example", PlayState::Playing, true, now);
        } else {
            play.drive_rest(&mut app, now);
            play.take_requests(&mut app, now);
            assert!(play.rest_copy.is_some(), "its play copy is being written");
        }
        play.publish(&mut app);
        let answer = crate::api::Api::new().call(&mut app, studio_proto::method::GAME_STOP, json!({})).unwrap();
        assert_eq!(answer["requested"], true);
        play.take_requests(&mut app, now);
        assert!(play.rest_copy.is_none() && !play.restarting() && play.child.is_none());
        play.drive_rest(&mut app, now + exit::BACKOFF);
        assert!(app.pairing.requests.is_empty(), "nothing starts after it");
        play.publish(&mut app);
        assert_eq!(app.pairing.recovery.name(), "stopped");
    }
}

/// A level that fell back to the game's menu leaves the game alive and
/// paired: the World says the level didn't load (not "Exited") with Stop
/// on, and Reload level ends that game and its link, so the open level
/// starts again instead of the same failure coming back. The reason stays
/// until the new start spawns a game.
#[test]
fn a_failed_level_load_is_reloaded_and_keeps_its_reason_until_the_new_start() {
    use super::recovery::Phase;
    let (_t, _game, mut app, mut play) = playing("load-failed");
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    app.pairing.play_state = PlayState::Idle;
    app.pairing.live_world = true;
    let why = "example did not open in the live view.";
    app.pairing.start_failure = Some(why.into());
    play.publish(&mut app);
    assert_eq!(app.pairing.phase, Phase::LoadFailed);
    assert_eq!(app.pairing.recovery.name(), "load_failed");

    play.reload_world(&mut app, Instant::now());
    assert!(play.child.is_none(), "the game on its menu is ended");
    assert!(!play.is_paired() && !play.link_open(), "and its link");
    play.publish(&mut app);
    assert_eq!(app.pairing.recovery.name(), "retrying");
    assert_eq!(app.pairing.recovery.reason().as_deref(), Some(why), "the reason stays");
    assert_eq!(app.pairing.phase, Phase::Starting);
    app.pairing.requests.clear();
    play.drive_rest(&mut app, Instant::now());
    assert_eq!(app.pairing.requests, [Request::StartAtRest], "the level starts again");

    // A new failure replaces the kept reason.
    app.pairing.start_failure = Some("h2 not found".into());
    play.drive_rest(&mut app, Instant::now());
    play.publish(&mut app);
    assert_eq!(app.pairing.recovery.name(), "failed");
    assert!(play.retrying.is_none());
}

/// Stop is on for a level that fell back to the menu and ends the game.
#[test]
fn stop_ends_a_game_whose_level_failed_to_load() {
    use super::recovery::Phase;
    let (_t, _game, mut app, mut play) = playing("load-failed-stop");
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    app.pairing.start_failure = Some("menu".into());
    play.publish(&mut app);
    assert_eq!(app.pairing.phase, Phase::LoadFailed);
    play.stop_world(&mut app);
    play.publish(&mut app);
    assert!(play.child.is_none());
    assert_eq!(app.pairing.phase, Phase::Stopped);
}

/// Shift+F5 is the status screen's Stop while that is up: a game that is
/// not there to play again is ended and stays off.
#[test]
fn the_stop_key_ends_a_game_that_is_lost_or_not_up() {
    use super::recovery::Phase;
    let sleep = || std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into();
    let stopped = |play: &mut Play, app: &mut App, what: &str| {
        play.publish(app);
        assert_eq!(Request::Stop.refusal(&play.link_view(app)), None, "{what}");
        play.request(Request::Stop);
        play.take_requests(app, Instant::now());
        assert!(play.child.is_none() && !play.restarting(), "{what}: ended");
        play.publish(app);
        assert_eq!(app.pairing.phase, Phase::Stopped, "{what}: and it stays off");
    };

    // The level fell back to the game's menu.
    let (_t, _game, mut app, mut play) = playing("stop-key-failed");
    play.child = Some(sleep());
    app.pairing.start_failure = Some("menu".into());
    stopped(&mut play, &mut app, "a level that did not load");

    // Its level has not shown yet, and nobody plays.
    let (_t, game, mut app, mut play) = playing("stop-key-starting");
    play.child = Some(sleep());
    app.pairing.held = true;
    stopped(&mut play, &mut app, "a game at rest on its way up");
    assert!(game.calls(SIM_MOUNT).is_empty(), "ended, not unmounted");

    // It crashed, and is about to start again.
    let t = super::testing::Temp::new("stop-key-due");
    let mut app = super::tests::editor(&t);
    let mut play = Play::default();
    app.pairing.live_world = true;
    app.pairing.requests.clear();
    exits(&mut play, &mut app, "example", PlayState::Playing, true, Instant::now());
    assert!(play.restarting());
    stopped(&mut play, &mut app, "a restart that is due");
}

/// A game being played whose level only loads again is kept by both.
#[test]
fn stop_keeps_a_played_game_whose_picture_is_moments_away() {
    let (_t, game, mut app, mut play) = playing("stop-key-reloading");
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.publish(&mut app);
    assert_eq!(app.pairing.recovery.name(), "starting", "its picture has not come");
    play.request(Request::Stop);
    until(&mut play, &mut app, "unmounted", |_, _| game.agent.is_unmounted());
    assert!(play.child.is_some(), "and kept for the next Play");
    play.stop_game(&mut app);
}

type Views = std::sync::Arc<std::sync::Mutex<Vec<Value>>>;

/// Studio's own game at rest that records every `render.view`.
fn at_rest_with_views(tag: &str) -> (super::testing::Temp, Game, App, Play, Views) {
    let views: Views = Default::default();
    let record = views.clone();
    let (t, game, mut app, mut play) = super::tests::paired_with(tag, "example", SessionKind::Local, move |g| {
        g.agent.add_method("render.view", agent::Access::Act, move |p| {
            record.lock().unwrap().push(p.clone());
            Ok(json!({}))
        });
    });
    play.child_endpoint = Some(Endpoint::Unix(game.path.clone()));
    play.own_game = Some(("example".into(), true));
    // Studio's own game starts in Edit (`edits.rs`, the `own_start` lease);
    // a player move is refused in View mode.
    play.live_edits = true;
    app.pairing.held = true;
    app.pairing.live_world = true;
    (t, game, app, play, views)
}

/// Over the Free cam the controller is Studio's until it is handed over, and
/// the game is told each time who has it.
#[test]
fn the_game_is_told_who_has_the_controller() {
    use crate::ui::kit::pad::{self, Has};
    let told: Views = Default::default();
    let record = told.clone();
    let (_t, game, mut app, mut play) = super::tests::paired_with("controller-hands", "example", SessionKind::Local, move |g| {
        g.agent.add_method("render.view", agent::Access::Act, |_| Ok(json!({})));
        g.agent.add_method("editor.controller", agent::Access::Act, move |p| {
            record.lock().unwrap().push(p.clone());
            Ok(p)
        });
    });
    let last = || told.lock().unwrap().last().cloned();
    play.update(&mut app);
    assert_eq!(app.pairing.hands.whose(), None, "a game someone else started");
    play.child_endpoint = Some(Endpoint::Unix(game.path.clone()));
    play.own_game = Some(("example".into(), true));
    app.pairing.held = true;
    app.pairing.live_world = true;
    until(&mut play, &mut app, "the Free cam over the game", |_, a| a.pairing.hands.whose() == Some(false));
    assert_eq!(last(), None, "nothing flies with it yet");

    pad::give(Has::Studio);
    app.pairing.hands.fed(false);
    until(&mut play, &mut app, "the game told to let go", |_, _| last() == Some(json!({"editor": true})));
    app.dispatch(crate::app::Action::HandOverController);
    pad::give(Has::Game);
    app.pairing.hands.fed(false);
    until(&mut play, &mut app, "the game told it has it", |_, _| last() == Some(json!({"editor": false})));
    assert_eq!(app.pairing.hands.whose(), Some(true));

    // Following a player there is nothing to fly: it is the game's. A game
    // that is held has the Free cam alone, so this one plays.
    app.pairing.held = false;
    app.pairing.camera.mode = crate::camera::CameraMode::Follow;
    play.update(&mut app);
    assert_eq!(app.pairing.hands.whose(), None);
    pad::give(Has::Nobody);
}

#[test]
fn world_camera_navigation_sends_before_the_next_update() {
    let (_t, _game, mut app, mut play, views) = at_rest_with_views("camera-submit");
    moves_the_game(&mut play, &mut app, &views, [2., 1., 0.]);
    let old = app.pairing.view.drawn().unwrap();
    crate::camera::look(app.session.camera_mut(), 0.1, 0.);
    assert_eq!(app.pairing.view.drawn(), Some(old));
    play.camera_moved(&mut app);
    let moved = app.pairing.view.drawn().unwrap();
    assert_ne!(moved.yaw, old.yaw);
    assert_eq!(moved, camera::Pose::of(app.session.camera(), camera::picture_aspect(&app)).unwrap());
    play.update(&mut app);
    assert_eq!(app.pairing.view.drawn(), Some(moved));
}

#[test]
fn a_held_camera_waits_for_activation_even_when_the_map_is_named() {
    let (_t, _game, mut app, mut play, views) = at_rest_with_views("held-eye");
    let at = play.status.as_ref().unwrap().at.clone();
    assert!(world_cut::in_level(&at));
    assert!(play.map().is_some() && play.game_load().is_none());
    play.world_cut.reset();
    app.pairing.view.choose(camera::Mode::Editor, None);
    play.drive_camera(&mut app);
    assert!(app.pairing.view.drawn().is_none());
    play.world_cut.observe(&at, false);
    moves_the_game(&mut play, &mut app, &views, [3., 2., 1.]);
    assert_eq!(views.lock().unwrap().len(), 1);
}

/// Moves the viewport's camera to `to` and waits for the game to be sent
/// the moved eye with the editor's lens.
fn moves_the_game(play: &mut Play, app: &mut App, views: &Views, to: [f32; 3]) {
    app.session.camera_mut().exact = None;
    app.session.camera_mut().target = to;
    let want = camera::Pose::of(app.session.camera(), camera::picture_aspect(app)).expect("a finite camera");
    until(play, app, "the moved eye sent", |_, _| {
        views.lock().unwrap().last().is_some_and(|v| *v == want.params())
    });
}

/// Outside Play the game's picture always moves with the World's camera,
/// however it was come to: the map's game at rest, the end of BSP editing
/// and Stop. Each leaves Player for Editor.
#[test]
fn every_way_back_to_the_game_at_rest_follows_the_camera() {
    use crate::app::bsp_areas::{AreaAction, AreaMode};
    let (_t, game, mut app, mut play, views) = at_rest_with_views("render-follows");
    // The map's game at rest, left on Player by something earlier.
    app.pairing.view.choose(camera::Mode::Player, None);
    play.update(&mut app);
    assert!(play.spartan.is_none(), "a held game never showed the player's eye");
    play.update(&mut app);
    assert!(app.pairing.flight.is_none(), "a stale selection must not start a fly-out");
    moves_the_game(&mut play, &mut app, &views, [1.0, 2.0, 3.0]);
    assert_eq!(app.pairing.view.mode(), camera::Mode::Editor);

    // BSP editing and back.
    app.dispatch(Action::Area(AreaAction::Mode(AreaMode::Geometry)));
    app.dispatch(Action::Area(AreaAction::Mode(AreaMode::Objects)));
    moves_the_game(&mut play, &mut app, &views, [7.0, 8.0, 9.0]);

    // Stop after Play: the Spartan's camera gives way to the editor's.
    app.pairing.view.choose(camera::Mode::Player, None);
    app.pairing.play_state = PlayState::Playing;
    app.pairing.held = false;
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.request(Request::Stop);
    until(&mut play, &mut app, "unmounted", |_, _| !game.calls(SIM_MOUNT).is_empty());
    assert_eq!(app.pairing.view.mode(), camera::Mode::Editor);
    moves_the_game(&mut play, &mut app, &views, [10.0, 11.0, 12.0]);
}

#[test]
fn simulate_keeps_the_free_camera_and_runs_the_held_level_in_place() {
    let (_t, game, mut app, mut play, views) = at_rest_with_views("simulate-free");
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    app.pairing.play_state = PlayState::Warm;
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.request(Request::Simulate);
    until(&mut play, &mut app, "mounted", |_, _| !game.calls(SIM_MOUNT).is_empty());
    assert_eq!(game.calls(SIM_MOUNT), [json!({"mounted": true})]);
    assert!(play.is_playing(&app));
    assert!(!app.pairing.held);
    assert_eq!(app.pairing.view.mode(), camera::Mode::Editor);
    moves_the_game(&mut play, &mut app, &views, [3.0, 4.0, 5.0]);
    play.request(Request::Mode { play: false, here: false });
    until(&mut play, &mut app, "held again", |p, _| p.sim_paused() && game.agent.is_unmounted());
    assert!(game.calls("sim.state.set").is_empty());
    assert_eq!(app.pairing.view.mode(), camera::Mode::Editor);
}

/// **Walk here** mounts the game at rest in place and stands the Spartan
/// at the point, facing the camera, on his own camera; Stop unmounts it
/// and gives the World back to the editor camera.
#[test]
fn walk_here_mounts_the_game_at_rest_and_stands_the_spartan_there() {
    let (_t, game, mut app, mut play, _views) = at_rest_with_views("walk-here");
    // Walk here needs the own game: a child process behind the link, whose
    // start reached its level.
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    app.pairing.play_state = PlayState::Playing;
    let rest_pid = play.child.as_ref().unwrap().id();
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.request(Request::WalkHere(Some([3.0, 4.0, 5.0])));
    until(&mut play, &mut app, "the Spartan moved", |_, _| !game.calls("sim.state.set").is_empty());
    assert_eq!(game.calls(SIM_MOUNT).first(), Some(&json!({"mounted": true})), "mounted in place");
    let moved = &game.calls("sim.state.set")[0];
    assert_eq!((moved["pos"][0].as_f64(), moved["pos"][1].as_f64()), (Some(3.0), Some(4.0)), "{moved}");
    assert!(!app.pairing.held);
    assert_eq!(app.pairing.view.mode(), camera::Mode::Player);
    assert_eq!(app.frame.world.asked, crate::app::world::Source::Game);
    assert_eq!(play.child.as_ref().map(|c| c.id()), Some(rest_pid), "no second boot");
    play.request(Request::Stop);
    until(&mut play, &mut app, "unmounted", |_, _| game.calls(SIM_MOUNT).last() == Some(&json!({"mounted": false})));
    assert_eq!(app.pairing.view.mode(), camera::Mode::Editor);
    assert_eq!(play.child.as_ref().map(|c| c.id()), Some(rest_pid), "kept for the next Play");
}

/// **Walk here** with Superbounce on forces the game's Superbounce mode on
/// (`superbounce.set {on: true}`), and Stop gives it back to the game type
/// (`on: null`). With the switch off a walk never touches it.
#[test]
fn walk_here_with_superbounce_forces_the_mode_on_and_stop_gives_it_back() {
    use crate::play::SUPERBOUNCE_SET;
    let (_t, game, mut app, mut play, _views) = at_rest_with_views("walk-superbounce");
    // Walk here needs the own game: a child process behind the link, whose
    // start reached its level.
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    app.pairing.play_state = PlayState::Playing;
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.request(Request::WalkHere(Some([3.0, 4.0, 5.0])));
    until(&mut play, &mut app, "the Spartan moved", |_, _| !game.calls("sim.state.set").is_empty());
    assert!(game.calls(SUPERBOUNCE_SET).is_empty(), "the switch was off");
    play.request(Request::Stop);
    until(&mut play, &mut app, "unmounted", |_, _| game.calls(SIM_MOUNT).last() == Some(&json!({"mounted": false})));
    assert!(game.calls(SUPERBOUNCE_SET).is_empty(), "nothing forced, nothing given back");

    app.pairing.superbounce = true;
    play.request(Request::WalkHere(Some([3.0, 4.0, 5.0])));
    until(&mut play, &mut app, "the mode forced on", |_, _| !game.calls(SUPERBOUNCE_SET).is_empty());
    assert_eq!(game.calls(SUPERBOUNCE_SET), [json!({"on": true})]);
    play.request(Request::Stop);
    until(&mut play, &mut app, "the mode given back", |_, _| game.calls(SUPERBOUNCE_SET).len() == 2);
    assert_eq!(game.calls(SUPERBOUNCE_SET)[1], json!({"on": null}));
}

/// The World leaves the Spartan's view at `now`: his eye at (10, -4, 2.5)
/// looking along +y with a 78 degree lens.
fn out_of_his_head(tag: &str, now: Instant) -> (super::testing::Temp, Game, App, Play) {
    let (t, game, mut app, mut play) = paired(tag, "example", SessionKind::Local);
    app.frame.world.asked = crate::app::world::Source::Game;
    app.pairing.view.choose(camera::Mode::Player, None);
    let lens = 78.0;
    let mut sample = app.pairing.shown.clone().expect("a sample");
    sample.cameras = vec![agent_proto::live::View {
        key: agent_proto::live::view_key(0, 0, 0),
        position: [10.0, -4.0, 2.5],
        forward: [0.0, 1.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fov: crate::camera::vertical_of(lens),
        ..Default::default()
    }];
    app.pairing.shown = Some(sample);
    play.drive_fly_out(&mut app, now);
    assert!(app.pairing.flight.is_none(), "still in his head");
    app.pairing.view.choose(camera::Mode::Editor, None);
    play.drive_fly_out(&mut app, now);
    (t, game, app, play)
}

/// Leaving the Spartan's view puts the editor camera in his eye
/// with his lens on that very frame, and the flight out of his head
/// starts there (`play::fly_out`).
#[test]
fn leaving_the_spartan_starts_the_editor_camera_in_his_eye() {
    let lens = 78.0;
    let (_t, _game, mut app, _play) = out_of_his_head("fly-out", Instant::now());
    let flight = app.pairing.flight.expect("the flight out");
    assert_eq!(flight.t, 0.0);
    let cam = app.session.camera();
    let eye = cam.eye();
    assert!(eye.iter().zip([10.0, -4.0, 2.5]).all(|(a, b)| (a - b).abs() < 1e-4), "{eye:?}");
    assert!((crate::camera::lens_of(cam.fov_y) - lens).abs() < 1e-3, "his lens");
    let f = cam.forward();
    assert!(f[1] > 0.999, "his heading: {f:?}");
    // The editor's lens is not put back over the flight's.
    app.apply_camera_lens();
    assert!((crate::camera::lens_of(app.session.camera().fov_y) - lens).abs() < 1e-3);
    assert_eq!(flight.to.fov, app.camera_fov(), "it ends on the editor's lens");
}

/// The game draws the frozen Spartan and his gun, so an editor camera left
/// in his head has the gun across the picture. The flight lands with no
/// viewport to step it (`h2studio --serve`), and gives the lens back.
#[test]
fn the_flight_out_of_his_head_lands_with_no_window() {
    let now = Instant::now();
    let (_t, _game, mut app, mut play) = out_of_his_head("fly-out-served", now);
    let to = app.pairing.flight.expect("the flight out").to;
    play.drive_fly_out(&mut app, now + Duration::from_secs(1));
    play.drive_fly_out(&mut app, now + Duration::from_secs(2));
    assert!(app.pairing.flight.is_none(), "landed");
    let eye = app.session.camera().eye();
    assert!(eye.iter().zip(to.eye).all(|(a, b)| (a - b).abs() < 1e-3), "{eye:?}, not {:?}", to.eye);
    app.set_camera_fov(60.0);
    assert!((crate::camera::lens_of(app.session.camera().fov_y) - 60.0).abs() < 1e-3, "the editor's lens");
}

/// `view.camera` during the flight is where the camera stays.
#[test]
fn a_camera_an_agent_places_ends_the_flight() {
    let now = Instant::now();
    let (_t, _game, mut app, mut play) = out_of_his_head("fly-out-placed", now);
    let mut api = crate::api::Api::new();
    api.call(&mut app, studio_proto::method::VIEW_CAMERA, json!({"target": [1.0, 2.0, 3.0], "distance": 4.0})).unwrap();
    assert!(app.pairing.flight.is_none());
    let placed = *app.session.camera();
    play.drive_fly_out(&mut app, now + Duration::from_secs(1));
    assert_eq!(*app.session.camera(), placed);
}

/// One editor camera: the game at rest is sent the pose Studio's own
/// frame drew from, and a move over the game's picture is where Studio's
/// frame stands after.
#[test]
fn the_draft_and_the_game_share_one_camera() {
    let (_t, _game, mut app, mut play, views) = at_rest_with_views("one-camera");
    app.session.camera_mut().exact = None;
    app.session.camera_mut().target = [2.0, -3.0, 4.0];
    app.session.camera_mut().yaw = 0.7;
    let edit = *app.session.camera();
    let want = camera::Pose::of(&edit, camera::picture_aspect(&app)).unwrap();
    until(&mut play, &mut app, "the Draft's pose sent", |_, _| {
        views.lock().unwrap().last().is_some_and(|v| *v == want.params())
    });
    assert_eq!(*app.session.camera(), edit, "sending moves nothing");
    // Flying over the game's picture moves the one camera.
    moves_the_game(&mut play, &mut app, &views, [6.0, 6.0, 1.0]);
    assert_ne!(*app.session.camera(), edit);
}

/// Stepping an animation needs the player's camera and the mounted simulation.
#[test]
fn pogo_tick_pause_keeps_the_player_camera_and_steps_the_own_game() {
    let (_t, game, mut app, mut play) = playing("pogo-ticks");
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    app.pairing.view.choose(camera::Mode::Player, None);
    play.publish(&mut app);
    let mut api = crate::api::Api::new();
    let control = studio_proto::method::GAME_CONTROL;
    api.call(&mut app, control, json!({"action":"pause"})).unwrap();
    until(&mut play, &mut app, "session pause", |p, _| p.paused);
    assert!(game.agent.is_paused());
    assert!(!game.agent.is_unmounted());
    assert_eq!(app.pairing.view.mode(), camera::Mode::Player);
    api.call(&mut app, control, json!({"action":"step","ticks":3})).unwrap();
    until(&mut play, &mut app, "step", |_, a| {
        a.log().iter().any(|line| line.status.text() == "game: step")
    });
    assert_eq!(app.pairing.view.mode(), camera::Mode::Player);
    api.call(&mut app, control, json!({"action":"resume"})).unwrap();
    until(&mut play, &mut app, "resumed", |p, _| !p.paused);
}

/// Pause freezes the simulation in place and leaves the player's view for
/// the free editor camera; Resume mounts it again. The Spartan is read
/// before the unmount and goes when the game is live again.
#[test]
fn pause_unmounts_in_place_and_resume_mounts_again() {
    let (_t, game, mut app, mut play) = playing("pause-resume");
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    assert!(play.can_pause_sim(&app));
    play.request(Request::Pause);
    until(&mut play, &mut app, "paused", |p, _| p.sim_paused());
    until(&mut play, &mut app, "unmounted", |_, _| game.agent.is_unmounted());
    assert_eq!(game.calls(SIM_MOUNT).last(), Some(&json!({"mounted": false})));
    assert!(!game.calls(figure::OBJECTS).is_empty(), "the Spartan was read before the unmount");
    assert!(app.pairing.figure.is_some());
    assert_eq!(app.pairing.view.mode(), camera::Mode::Editor, "the free camera");
    assert!(play.link_view(&app).paused, "the bar says paused");
    assert_eq!(app.pairing.play_state, PlayState::Playing, "still the game being played");
    assert!(!game.agent.is_paused(), "frozen by the mount, not the game's pause");
    play.request(Request::Resume);
    until(&mut play, &mut app, "mounted", |_, _| !game.agent.is_unmounted());
    assert!(!play.sim_paused());
    assert_eq!(app.pairing.view.mode(), camera::Mode::Player, "his view again");
    assert!(app.pairing.figure.is_none(), "live again: no figure");
    assert!(!play.link_view(&app).paused);
}

/// Stop leaves the Spartan standing in the game in his pose: his
/// transform, animation frame and weapon are recorded before the unmount.
#[test]
fn stop_leaves_a_posed_figure() {
    let (_t, game, mut app, mut play) = playing("stop-figure");
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.request(Request::Stop);
    until(&mut play, &mut app, "unmounted", |_, _| game.agent.is_unmounted());
    let figure = app.pairing.figure.clone().expect("the Spartan stays");
    assert_eq!((figure.position, figure.forward, figure.up), ([10.0, -4.0, 2.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]));
    let animation = figure.animation.expect("his animation");
    assert_eq!((animation.index, animation.frame), (14, 7.5));
    assert_eq!(figure.weapon, Some(0xe3d1_0003));
    assert!(game.calls(figure::OBJECTS)[0]["kinds"].as_array().is_some());
    // The next Play replaces him.
    app.world_release();
    assert!(app.pairing.figure.is_none());
}

/// Play pressed in the same frame as Stop, before Stop's read of the
/// Spartan is answered: the walk mounts the game, and the read's late
/// answer keeps no figure and sends no unmount under the new player.
#[test]
fn play_right_after_stop_is_not_unmounted_by_the_stops_late_read() {
    let (_t, game, mut app, mut play) = playing("stop-then-play");
    // Walk here needs the own game: a child process behind the link.
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    // A player move is refused in View mode.
    play.live_edits = true;
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.request(Request::Stop);
    play.request(Request::WalkHere(Some([3.0, 4.0, 5.0])));
    until(&mut play, &mut app, "the Spartan moved", |_, _| !game.calls("sim.state.set").is_empty());
    assert_eq!(game.calls(figure::OBJECTS).len(), 1, "Stop asked for the Spartan");
    // The link serves requests in order. Wait for a round trip queued
    // after the move so any stale unmount would have reached the game.
    play.call(figure::OBJECTS, json!({"kinds":["bipd"]}), Purpose::Control("barrier"));
    until(&mut play, &mut app, "the read after the move", |_, _| game.calls(figure::OBJECTS).len() >= 2);
    assert!(play.figure_wait.is_none());
    assert_eq!(game.calls(SIM_MOUNT), [json!({"mounted": true})], "mounted once, never unmounted after");
    assert!(!game.agent.is_unmounted(), "the player plays");
    assert!(!app.pairing.held);
    assert!(app.pairing.figure.is_none(), "Play replaced the Spartan");
    assert_eq!(app.pairing.play_state, PlayState::Playing);
}

/// A paused game stopped keeps the figure Pause read, with no second read.
#[test]
fn stop_after_pause_keeps_the_paused_figure() {
    let (_t, game, mut app, mut play) = playing("pause-stop");
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.request(Request::Pause);
    until(&mut play, &mut app, "paused", |p, _| p.sim_paused());
    play.request(Request::Stop);
    until(&mut play, &mut app, "stopped", |p, _| !p.sim_paused());
    assert_eq!(game.calls(figure::OBJECTS).len(), 1, "read once, at the pause");
    assert!(app.pairing.figure.is_some());
    assert_eq!(app.pairing.play_state, PlayState::Warm);
}

#[test]
fn changing_setup_cancels_a_pending_spawn_only_on_that_document() {
    let (_t, _game, mut app, mut play) = playing("setup-pending");
    play.own_document = Some("example".into());
    play.waiting = Waiting::Launch;
    play.pending_spawn = Some(Destination::Position([1.0, 2.0, 3.0]));
    play.spawn_deadline = Some(Instant::now());
    play.warm_placed = true;
    play.setup_changed(&mut app, "elsewhere");
    assert!(play.pending_spawn.is_some());
    play.setup_changed(&mut app, "example");
    assert_eq!(play.waiting, Waiting::Idle);
    assert!(play.pending_spawn.is_none());
    assert!(play.spawn_deadline.is_none());
    assert!(!play.warm_placed);
    assert_eq!(app.pairing.play_state, PlayState::Idle);
}

#[test]
fn a_sandbox_playtest_remounts_a_paused_simulation_without_moving_the_player() {
    let (_t, game, mut app, mut play) = playing("sandbox-pause");
    play.sandbox_preview = true;
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.request(Request::Pause);
    until(&mut play, &mut app, "paused", |p, _| p.sim_paused() && game.agent.is_unmounted());
    play.play_store(&mut app).unwrap();
    until(&mut play, &mut app, "playing", |p, _| !p.sim_paused() && !game.agent.is_unmounted());
    assert!(game.calls("sim.state.set").is_empty());
    assert!(app.pairing.figure.is_none());
    assert_eq!(app.pairing.view.mode(), camera::Mode::Player);
}

#[test]
fn a_sandbox_playtest_cannot_resume_after_a_save() {
    let (t, _game, mut app, mut play) = playing("sandbox-saved-edits");
    play.sandbox_preview = true;
    let offer = play.offer(&app, &play.link_view(&app));
    assert_eq!(offer.step, playtest::Step::Resume);
    offer.check_setup(&app).unwrap();
    move_flag(&mut app, [5.0, 6.0, 7.0]);
    assert!(offer.check_setup(&app).unwrap_err().contains("unsaved"));
    app.session.save_as(t.0.join("saved.map")).unwrap();
    assert!(!app.session.is_dirty());
    assert!(offer.check_setup(&app).unwrap_err().contains("saved from this session"));
    assert!(play.play_store(&mut app).unwrap_err().contains("saved from this session"));
}

/// A copy for the game at rest that goes unused (live_world turned off, or
/// a game attached, while it was written) leaves the map to be asked for
/// again once the World can rest.
#[test]
fn a_dropped_rest_copy_is_asked_for_again() {
    let t = super::testing::Temp::new("rest-copy-dropped");
    let mut app = super::tests::editor(&t);
    let mut play = Play::default();
    app.pairing.live_world = true;
    app.pairing.requests.clear();
    play.drive_rest(&mut app, Instant::now());
    assert_eq!(app.pairing.requests, [Request::StartAtRest]);
    app.pairing.requests.clear();
    play.begin_rest_copy(&mut app);
    assert!(play.rest_copy.is_some(), "the copy is being written");
    app.pairing.live_world = false;
    play.poll_rest_copy(&mut app);
    assert!(play.rest_copy.is_none(), "the copy goes unused");
    play.drive_rest(&mut app, Instant::now());
    assert!(app.pairing.requests.is_empty(), "live_world off");
    app.pairing.live_world = true;
    play.drive_rest(&mut app, Instant::now());
    assert_eq!(app.pairing.requests, [Request::StartAtRest], "asked for again");
}

/// A lost link keeps its endpoint for the status, but no game is behind
/// it: the open map's game boots at rest. A link being retried still holds
/// the World.
#[test]
fn a_lost_link_does_not_hold_the_game_at_rest() {
    let t = super::testing::Temp::new("rest-lost-link");
    let mut app = super::tests::editor(&t);
    let mut play = Play::default();
    app.pairing.live_world = true;
    app.pairing.requests.clear();
    play.retry = Some(Endpoint::Unix(t.0.join("gone.sock")));
    play.conn = Conn::Reconnecting {
        backoff: super::auto::Backoff::new(Instant::now()),
        why: "closed".into(),
    };
    play.drive_rest(&mut app, Instant::now());
    assert!(app.pairing.requests.is_empty(), "a link being retried");
    play.conn = Conn::Lost("closed".into());
    assert!(play.endpoint().is_some(), "the lost link keeps its endpoint");
    play.drive_rest(&mut app, Instant::now());
    assert_eq!(app.pairing.requests, [Request::StartAtRest]);
}

/// The Edit/Play switch's rule (`play::mode_switch::decide`), whole.
#[test]
fn the_switch_rule_covers_every_state() {
    use super::mode_switch::{Switch, decide};
    // (want_play, here, playing, frozen)
    assert_eq!(decide(true, false, false, false), Switch::Walk, "no Spartan yet: walk");
    assert_eq!(decide(true, false, false, true), Switch::Resume, "a frozen Spartan: resume");
    assert_eq!(decide(true, true, false, true), Switch::Walk, "to camera: walk again");
    assert_eq!(decide(true, true, true, false), Switch::Walk);
    assert_eq!(decide(true, false, true, false), Switch::Stay);
    assert_eq!(decide(false, false, true, false), Switch::Pause);
    assert_eq!(decide(false, true, true, false), Switch::Pause);
    assert_eq!(decide(false, false, false, true), Switch::Stay);
    assert_eq!(decide(false, false, false, false), Switch::Stay);
}

/// Play with no Spartan yet is Walk here: the game at rest mounts in place
/// and he stands at the camera's position.
#[test]
fn play_with_no_spartan_walks_here() {
    let (_t, game, mut app, mut play, _views) = at_rest_with_views("mode-walk");
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    assert_eq!(play.mode_name(&app), "edit");
    assert_eq!(play.mode_switch(&app, true, false), super::mode_switch::Switch::Walk);
    play.request(Request::Mode { play: true, here: false });
    until(&mut play, &mut app, "the Spartan moved", |_, _| !game.calls("sim.state.set").is_empty());
    assert_eq!(game.calls(SIM_MOUNT).first(), Some(&json!({"mounted": true})), "mounted in place");
    assert_eq!(app.pairing.view.mode(), camera::Mode::Player);
    assert!(!app.pairing.held);
}

/// Edit pauses in place: same path as Pause (the Spartan read, the
/// simulation unmounted, the free camera).
#[test]
fn edit_pauses_in_place() {
    let (_t, game, mut app, mut play) = playing("mode-edit");
    // The switch needs the own game: a child process behind the link.
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    assert_eq!(play.mode_name(&app), "play");
    play.request(Request::Mode { play: false, here: false });
    until(&mut play, &mut app, "paused", |p, _| p.sim_paused());
    until(&mut play, &mut app, "unmounted", |_, _| game.agent.is_unmounted());
    assert!(app.pairing.figure.is_some(), "the Spartan stays");
    assert_eq!(app.pairing.view.mode(), camera::Mode::Editor);
    assert_eq!(play.mode_name(&app), "edit");
}

/// Play with a frozen Spartan resumes the same tick and the same Spartan:
/// no walk, no move, no relaunch.
#[test]
fn play_with_a_paused_spartan_resumes() {
    let (_t, game, mut app, mut play) = playing("mode-resume");
    // The switch needs the own game: a child process behind the link.
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.request(Request::Mode { play: false, here: false });
    until(&mut play, &mut app, "paused", |p, _| p.sim_paused());
    until(&mut play, &mut app, "unmounted", |_, _| game.agent.is_unmounted());
    play.request(Request::Mode { play: true, here: false });
    until(&mut play, &mut app, "mounted", |_, _| !game.agent.is_unmounted());
    assert!(!play.sim_paused());
    assert_eq!(app.pairing.view.mode(), camera::Mode::Player);
    assert!(app.pairing.figure.is_none(), "live again");
    assert!(game.calls("sim.state.set").is_empty(), "he was not moved");
    assert_eq!(play.mode_name(&app), "play");
}

/// Spartan to camera while he is frozen walks again, replacing him.
#[test]
fn spartan_to_camera_walks_again() {
    let (_t, game, mut app, mut play) = playing("mode-here");
    // The switch needs the own game: a child process behind the link.
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    play.live_edits = true;
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.request(Request::Mode { play: false, here: false });
    until(&mut play, &mut app, "paused", |p, _| p.sim_paused());
    until(&mut play, &mut app, "unmounted", |_, _| game.agent.is_unmounted());
    assert_eq!(play.mode_switch(&app, true, true), super::mode_switch::Switch::Walk);
    play.request(Request::Mode { play: true, here: true });
    until(&mut play, &mut app, "the Spartan moved", |_, _| !game.calls("sim.state.set").is_empty());
    assert!(!play.sim_paused());
    assert_eq!(app.pairing.view.mode(), camera::Mode::Player);
}

/// Stop, then P, P, P: Walk finishes through the same transition to
/// Playing as any start (the bar and P follow it), the second P pauses in
/// place, the third resumes the same Spartan. No relaunch, one move.
#[test]
fn stop_then_p_p_p_walks_pauses_and_resumes() {
    let (_t, game, mut app, mut play) = playing("mode-stop-p");
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    let pid = play.child.as_ref().unwrap().id();
    play.live_edits = true;
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.request(Request::Stop);
    until(&mut play, &mut app, "unmounted", |_, _| game.agent.is_unmounted());
    assert_eq!(app.pairing.play_state, PlayState::Warm);
    assert!(app.pairing.held);
    assert_eq!(play.rest(&app), super::mode_switch::Rest::Unmounted);

    // P 1: Walk from the kept game.
    play.request(Request::Mode { play: true, here: false });
    until(&mut play, &mut app, "the Spartan moved", |_, _| !game.calls("sim.state.set").is_empty());
    assert_eq!(app.pairing.play_state, PlayState::Playing, "the walk is a transition to Playing");
    assert!(!app.pairing.held);
    assert_eq!(play.mode_name(&app), "play");
    assert_eq!(app.pairing.view.mode(), camera::Mode::Player);
    assert!(play.can_pause_sim(&app), "the bar and P can pause him");

    // P 2: pause in place.
    play.request(Request::Mode { play: false, here: false });
    until(&mut play, &mut app, "paused", |p, _| p.sim_paused());
    until(&mut play, &mut app, "unmounted", |_, _| game.agent.is_unmounted());
    assert_eq!(play.mode_name(&app), "edit");

    // P 3: the same Spartan resumes, nothing moves him.
    play.request(Request::Mode { play: true, here: false });
    until(&mut play, &mut app, "mounted", |_, _| !game.agent.is_unmounted());
    assert_eq!(play.mode_name(&app), "play");
    assert_eq!(game.calls("sim.state.set").len(), 1, "one move in all");
    assert_eq!(play.child.as_ref().map(|c| c.id()), Some(pid), "no launch, the same game");
}

/// A walk that cannot be done (View mode here) is refused whole: no mount,
/// no move, no view change, the kept game stays where it was.
#[test]
fn a_refused_walk_emits_nothing_and_changes_nothing() {
    let (_t, game, mut app, mut play) = playing("mode-refused");
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    play.live_edits = false;
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.request(Request::Stop);
    until(&mut play, &mut app, "unmounted", |_, _| game.agent.is_unmounted());
    let mounts = game.calls(SIM_MOUNT).len();
    let view = app.pairing.view.mode();
    play.request(Request::Mode { play: true, here: false });
    for _ in 0..5 {
        play.update(&mut app);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(game.calls(SIM_MOUNT).len(), mounts, "no mount call");
    assert!(game.calls("sim.state.set").is_empty(), "no move");
    assert!(game.calls(method::RESUME).is_empty(), "no resume");
    assert_eq!(app.pairing.view.mode(), view);
    assert_eq!(app.pairing.play_state, PlayState::Warm);
    assert!(app.pairing.held && game.agent.is_unmounted());
}

/// A real session pause on a mounted game resumes through the game's own
/// resume: no walk, no move.
#[test]
fn play_over_a_session_pause_resumes_it_and_moves_nothing() {
    let (_t, game, mut app, mut play) = playing("mode-session-pause");
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    play.live_edits = true;
    until(&mut play, &mut app, "the gate offered", |p, _| p.rests());
    play.pause();
    until(&mut play, &mut app, "the session paused", |p, _| p.paused);
    assert_eq!(play.rest(&app), super::mode_switch::Rest::SessionPaused);
    assert_eq!(play.mode_switch(&app, true, false), super::mode_switch::Switch::ResumeSession);
    assert!(matches!(play.stance(&app), super::mode_switch::Stance::SessionPaused));
    play.request(Request::Mode { play: true, here: false });
    // The game's own resume ran: its session is no longer paused.
    until(&mut play, &mut app, "resumed", |p, _| !p.paused && !game.agent.is_paused());
    assert!(game.calls("sim.state.set").is_empty(), "he was not moved");
}

/// The one predicate: owned, current, ready and writable come first, then
/// what the simulation is doing; a session pause is not the Edit state.
#[test]
fn the_stance_separates_edit_from_a_session_pause_and_a_foreign_game() {
    use super::mode_switch::{Rest, Stance, rest_of, stance};
    assert_eq!(rest_of(PlayState::Playing, true, false, false), Rest::Unmounted, "a held start");
    assert_eq!(rest_of(PlayState::Playing, false, true, false), Rest::Unmounted, "paused in place");
    assert_eq!(rest_of(PlayState::Warm, true, false, false), Rest::Unmounted, "stopped");
    assert_eq!(rest_of(PlayState::Playing, false, false, true), Rest::SessionPaused);
    assert_eq!(rest_of(PlayState::Playing, false, false, false), Rest::Playing);
    assert_eq!(stance(Ok(()), Rest::Unmounted, false), Stance::Edit);
    assert_eq!(stance(Ok(()), Rest::Unmounted, true), Stance::SessionPaused);
    assert_eq!(stance(Ok(()), Rest::SessionPaused, true), Stance::SessionPaused);
    assert_eq!(stance(Ok(()), Rest::Playing, false), Stance::Playing);
    assert_eq!(stance(Err("not paired"), Rest::Unmounted, false), Stance::Foreign("not paired"));
    assert!(matches!(stance(Ok(()), Rest::Gone, false), Stance::Foreign(_)));
}
