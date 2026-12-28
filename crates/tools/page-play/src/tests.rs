use super::*;

fn level() -> Level {
    Level { stem: "lockout".into(), mission: false, forge: false }
}

fn place() -> Place {
    Place { pos: [1.0, 2.0, 3.0], yaw: 90.0, pitch: 95.0 }
}

fn eye(x: f32) -> Eye {
    Eye { eye: [x, 0.0, 0.0], yaw: 0.0, pitch: 0.0, fov: 70.0 }
}

/// A game that runs, picked as `way`.
fn running(way: Way) -> Game {
    let mut game = Game { way, ..Game::default() };
    game.heard_ready("ready", String::new(), None);
    game.play(level(), place(), 0.0);
    game.heard_started(true, 1.0);
    game.take_asks();
    game
}

fn only_call(game: &mut Game) -> (u32, &'static str, Value) {
    match game.take_asks().as_slice() {
        [Ask::Call { id, method, params }] => (*id, method, params.clone()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn play_needs_a_disc_and_a_level() {
    let mut game = Game::default();
    assert_eq!(game.play_off(Some(&level())).as_deref(), Some("Open a disc image first"));
    game.heard_ready("off", "This browser has no WebGPU".into(), None);
    assert_eq!(game.play_off(Some(&level())).as_deref(), Some("This browser has no WebGPU"));
    game.heard_ready("making", "Downloading the game".into(), Some(0.5));
    assert_eq!(game.play_off(None).as_deref(), Some("Open a level first"));
    assert_eq!(game.play_off(Some(&level())), None);
    assert_eq!(game.step(), Some(("Downloading the game", Some(0.5))));
}

#[test]
fn a_round_names_its_type_and_a_mission_none() {
    let mut game = Game { way: Way::Round, game_type: GameType::King, ..Game::default() };
    game.room([800, 600]);
    game.play(level(), place(), 0.0);
    let Some(Ask::Start(start)) = game.take_asks().pop() else { panic!() };
    assert_eq!((start.setup(), start.size), (json!({"stem": "lockout", "variant": "king"}), [800, 600]));
    game.play(Level { stem: "03a_oldmombasa".into(), mission: true, forge: false }, place(), 0.0);
    let Some(Ask::Start(start)) = game.take_asks().pop() else { panic!() };
    assert_eq!(start.setup(), json!({"stem": "03a_oldmombasa"}));
}

#[test]
fn a_forge_map_opens_in_the_games_forge_or_plays_a_round() {
    let forge = || Level { forge: true, ..level() };
    let mut game = Game { way: Way::Walk, ..Game::default() };
    game.play(forge(), place(), 0.0);
    let Some(Ask::Start(start)) = game.take_asks().pop() else { panic!() };
    assert!(start.in_forge());
    assert_eq!(start.setup(), json!({"stem": "lockout", "forge": true}));
    game.way = Way::Round;
    game.play(forge(), place(), 0.0);
    let Some(Ask::Start(start)) = game.take_asks().pop() else { panic!() };
    assert_eq!(start.setup(), json!({"stem": "lockout", "variant": "slayer"}), "a round is no Forge");
    assert_eq!((Way::Walk.forge_words(), Way::Round.forge_words()), ("Play in Forge", "Play a round"));
}

#[test]
fn a_round_starts_at_the_levels_spawn_or_where_it_is_told_to() {
    let mut game = running(Way::Round);
    game.tick(1.0);
    assert!(game.take_asks().is_empty(), "the level puts him somewhere");
    game.spawn = Spawn::Camera;
    assert_eq!(game.starts_at(true), Spawn::Camera);
    game.play(level(), place(), 2.0);
    game.take_asks();
    game.heard_started(false, 3.0);
    game.tick(3.0);
    assert_eq!(only_call(&mut game).1, "sim.state.set");
}

#[test]
fn the_spartan_is_asked_for_until_he_is_there() {
    let mut game = running(Way::Walk);
    game.tick(1.0);
    let (id, method, params) = only_call(&mut game);
    assert_eq!((method, &params["pitch"]), ("sim.state.set", &json!(89.0)));
    game.tick(1.1);
    assert!(game.take_asks().is_empty(), "one call at a time");
    game.heard_answer(id, Err("no player".into()), 1.2);
    game.tick(1.3);
    assert!(game.take_asks().is_empty(), "not at once");
    game.tick(1.8);
    let (id, ..) = only_call(&mut game);
    game.heard_answer(id, Ok(Value::Null), 1.9);
    game.tick(9.0);
    assert!(game.take_asks().is_empty() && game.take_said().is_empty());
}

#[test]
fn a_spartan_who_never_comes_is_said() {
    let mut game = running(Way::Walk);
    game.tick(40.0);
    let (id, ..) = only_call(&mut game);
    game.heard_answer(id, Err("no player".into()), 40.0);
    assert_eq!(game.take_said(), [Said::Bad("The Spartan could not be put there: no player".into())]);
}

#[test]
fn a_free_view_is_placed_and_then_moved() {
    let mut game = running(Way::Free);
    game.look(eye(1.0), 1.0);
    let (id, method, _) = only_call(&mut game);
    assert_eq!(method, "render.view");
    game.look(eye(2.0), 1.1);
    assert!(game.take_asks().is_empty(), "one at a time, and the newest goes next");
    game.heard_answer(id, Ok(Value::Null), 1.2);
    game.look(eye(3.0), 1.2);
    let (id, method, params) = only_call(&mut game);
    assert_eq!((method, &params["eye"][0]), ("render.view.live", &json!(3.0)));
    game.heard_answer(id, Err("no view".into()), 2.0);
    game.look(eye(3.0), 2.1);
    assert!(game.take_asks().is_empty());
    game.look(eye(3.0), 2.6);
    assert_eq!(only_call(&mut game).1, "render.view");
}

#[test]
fn walk_here_leaves_the_free_view() {
    let mut game = running(Way::Free);
    game.walk_here(place(), 2.0);
    assert_eq!(game.view(), View::Spartan);
    let (_, method, params) = only_call(&mut game);
    assert_eq!((method, params), ("render.view", json!({"reset": true})));
    game.tick(2.0);
    assert_eq!(only_call(&mut game).1, "sim.state.set");
}

#[test]
fn pause_is_what_the_game_says() {
    let mut game = running(Way::Round);
    game.pause(true);
    let (id, method, params) = only_call(&mut game);
    assert_eq!((method, params), ("sim.mount", json!({"mounted": false})));
    assert!(!game.paused());
    game.heard_answer(id, Ok(Value::Null), 2.0);
    assert!(game.paused());
    game.pause(false);
    let (id, ..) = only_call(&mut game);
    game.heard_answer(id, Err("busy".into()), 3.0);
    assert!(game.paused());
    assert_eq!(game.take_said(), [Said::Bad("The game would not go on: busy".into())]);
}

#[test]
fn stop_leaves_nothing_and_a_late_answer_is_nobodys() {
    let mut game = running(Way::Round);
    game.pause(true);
    let (id, ..) = only_call(&mut game);
    game.stop();
    assert_eq!(game.take_asks(), [Ask::Stop]);
    game.heard_answer(id, Ok(Value::Null), 2.0);
    assert!(!game.paused() && *game.phase() == Phase::Off);
    game.stop();
    assert!(game.take_asks().is_empty());
}

#[test]
fn the_hour_goes_once() {
    let mut game = running(Way::Round);
    game.hour(None);
    assert!(game.take_asks().is_empty(), "the map's own sun");
    game.hour(Some(18.0));
    let (id, method, params) = only_call(&mut game);
    assert_eq!((method, params), ("render.sun", json!({"time": 18.0})));
    game.heard_answer(id, Ok(Value::Null), 2.0);
    game.hour(Some(18.0));
    assert!(game.take_asks().is_empty());
}

#[test]
fn restart_is_the_same_game_at_the_size_there_is() {
    let mut game = running(Way::Round);
    game.room([640, 480]);
    assert_eq!(game.take_asks(), [Ask::Size([640, 480])]);
    game.restart(level(), place(), 5.0);
    let asks = game.take_asks();
    assert!(matches!(asks.as_slice(), [Ask::Start(Start { size: [640, 480], way: Way::Round, .. })]), "{asks:?}");
}

#[test]
fn a_level_that_runs_has_nobody_in_it() {
    let mut game = running(Way::Free);
    let place = place();
    game.tick(1.0);
    let (id, method, params) = only_call(&mut game);
    assert_eq!((method, &params["exact"]), ("sim.state.set", &json!(true)), "over the level, where no plain placement goes");
    assert!(params["pos"][2].as_f64().unwrap() > f64::from(place.pos[2]) + 100.0);
    assert!(!game.nobody());
    game.heard_answer(id, Ok(Value::Null), 1.1);
    assert!(game.nobody());
    let off = |on: bool| ["noclip", "god", "hidden", "hide_hud"].map(|name| json!({"name": name, "value": on}));
    let asked = |game: &mut Game| {
        let asks = game.take_asks();
        asks.into_iter().filter_map(|ask| if let Ask::Call { method: "cheat.set", params, .. } = ask { Some(params) } else { None }).collect::<Vec<_>>()
    };
    assert_eq!(asked(&mut game), off(true));
    game.see(View::Spartan);
    assert_eq!((game.view(), game.take_asks()), (View::Free, Vec::new()), "there are no eyes to look through");

    game.walk_here(place, 2.0);
    game.take_asks();
    game.tick(2.0);
    let (id, _, params) = only_call(&mut game);
    assert_eq!(params.get("exact"), None);
    game.heard_answer(id, Ok(Value::Null), 2.1);
    assert_eq!(asked(&mut game), off(false));
    assert!(!game.nobody());
}

#[test]
fn a_spartan_asked_for_while_he_is_on_his_way_out_comes_back() {
    let mut game = running(Way::Free);
    game.tick(1.0);
    let (out, ..) = only_call(&mut game);
    game.walk_here(place(), 1.0);
    game.take_asks();
    game.heard_answer(out, Ok(Value::Null), 1.1);
    game.take_asks();
    game.tick(1.2);
    let (back, method, _) = only_call(&mut game);
    assert_eq!(method, "sim.state.set");
    game.heard_answer(back, Ok(Value::Null), 1.3);
    assert!(!game.nobody());
}

#[test]
fn a_level_that_runs_by_itself_does_not_end() {
    let mut game = Game { way: Way::Free, ..Game::default() };
    game.play(level(), place(), 0.0);
    let Some(Ask::Start(start)) = game.take_asks().pop() else { panic!() };
    assert_eq!(start.setup(), json!({"stem": "lockout", "variant": "slayer", "timeLimit": 0, "score": 0}));
    game.play(Level { stem: "03a_oldmombasa".into(), mission: true, forge: false }, place(), 0.0);
    let Some(Ask::Start(start)) = game.take_asks().pop() else { panic!() };
    assert_eq!(start.setup(), json!({"stem": "03a_oldmombasa"}), "a mission has no score to win");
}

fn warthog() -> Trying {
    let tag = Tag { group: "vehi".into(), name: r"objects\vehicles\warthog\warthog".into() };
    Trying {
        kind: TryKind::Drive,
        makes: Some((tag.clone(), "vehicle")),
        tag,
        weapon: None,
        seats: vec!["warthog_d".into(), "warthog_g".into()],
        seat: Some("warthog_d".into()),
        colours: try_range::Colours { floor: [0.5; 3], wall: [0.0; 3] },
    }
}

/// The room with the warthog on its way to the Spartan.
fn trial() -> Game {
    let mut game = Game::default();
    game.try_it(level(), warthog(), 0.0);
    game.take_asks();
    game.heard_started(true, 1.0);
    assert!(game.take_asks().is_empty(), "the keys come with the vehicle");
    game
}

fn next(game: &mut Game, now: f64) -> (u32, &'static str, Value) {
    game.tick(now);
    only_call(game)
}

#[test]
fn a_vehicle_is_made_and_got_into() {
    let mut game = Game::default();
    game.try_it(level(), warthog(), 0.0);
    let Some(Ask::Start(start)) = game.take_asks().pop() else { panic!() };
    assert_eq!(start.setup(), json!({"stem": "ick_range", "timeLimit": 0, "score": 0}));
    assert_eq!(start.range.unwrap()["driven"], true);

    let mut game = trial();
    let (stand, method, _) = next(&mut game, 1.0);
    assert_eq!(method, "sim.state.set");
    game.heard_answer(stand, Err("no such player".into()), 1.1);
    game.tick(1.2);
    assert!(game.take_asks().is_empty(), "he is asked for again a little later");
    let (stand, ..) = next(&mut game, 2.0);
    game.heard_answer(stand, Ok(Value::Null), 2.1);
    let (made, method, params) = next(&mut game, 2.2);
    assert_eq!((method, params["tag"].as_str()), ("sim.spawn", Some(r"objects\vehicles\warthog\warthog")));
    game.heard_answer(made, Ok(json!({"object": "e1230045"})), 2.3);
    assert!(!game.trial().unwrap().live());
    let (sat, method, params) = next(&mut game, 2.4);
    assert_eq!((method, params), ("sim.unit.enter", json!({"unit": "player.0", "vehicle": "vehicle.e1230045", "seat": "warthog_d"})));
    game.heard_answer(sat, Ok(Value::Null), 2.5);
    assert!(game.trial().unwrap().live());
    assert_eq!(game.take_asks(), [Ask::Focus(true)]);
}

#[test]
fn a_trial_that_fails_says_why_and_ends() {
    let mut game = trial();
    let (stand, ..) = next(&mut game, 1.0);
    game.heard_answer(stand, Ok(Value::Null), 1.1);
    let (made, ..) = next(&mut game, 1.2);
    game.heard_answer(made, Err("not in the map".into()), 1.3);
    assert_eq!(game.take_asks(), [Ask::Stop]);
    let warthog = warthog();
    assert_eq!(game.trial_ended(TryKind::Drive, &warthog.tag), Some("not in the map"));
    assert_eq!(game.trial_ended(TryKind::Damage, &warthog.tag), None);
}

#[test]
fn a_trial_whose_pane_was_left_ends() {
    let mut game = trial();
    game.trial_seen();
    for _ in 0..40 {
        game.tick(1.0);
    }
    assert!(game.trial().is_none() && *game.phase() == Phase::Off);
    assert_eq!(game.take_asks(), [Ask::Stop], "nothing else is still to be asked");
}

#[test]
fn a_vehicle_on_its_back_is_turned_over_where_it_is() {
    let mut game = trial();
    for reply in [Value::Null, json!({"object": "e1230045"}), Value::Null] {
        let (id, ..) = next(&mut game, 1.0);
        game.heard_answer(id, Ok(reply), 1.0);
    }
    game.take_asks();
    game.trial_does(TrialOp::Upright);
    let (found, method, _) = next(&mut game, 2.0);
    assert_eq!(method, "world.object");
    game.heard_answer(found, Ok(json!({"object": {"pos": [4.0, 5.0, 1.0], "yaw": 90.0}})), 2.1);
    let (_, method, params) = next(&mut game, 2.2);
    assert_eq!((method, &params["pos"]), ("world.object.set", &json!([4.0, 5.0, 1.5])));
    assert_eq!(params["up"], json!([0.0, 0.0, 1.0]));
}

#[test]
fn a_call_apart_gives_its_answer_to_whoever_made_it() {
    let mut game = Game::default();
    assert_eq!(game.call_apart("edit.map", Value::Null), None, "no game runs");
    let mut game = running(Way::Round);
    let id = game.call_apart("edit.map", Value::Null).unwrap();
    assert_eq!(only_call(&mut game).0, id);
    game.heard_answer(id, Ok(json!({"epoch": 3})), 1.0);
    assert_eq!(game.answer(id + 1), None, "it is not another's");
    assert_eq!(game.answer(id), Some(Ok(json!({"epoch": 3}))));
    assert_eq!(game.answer(id), None);
    let id = game.call_apart("edit.map", Value::Null).unwrap();
    game.heard_answer(id, Ok(Value::Null), 1.1);
    let run = game.run();
    game.stop();
    assert_ne!(game.run(), run);
    assert_eq!(game.answer(id), None, "an answer of a game that ended is nobody's");
}

#[test]
fn a_round_with_bots_runs_once_they_have_joined_it() {
    let bots = Bots { count: 7, skill: Skill::Heroic };
    let mut game = Game { way: Way::Round, bots, ..Game::default() };
    game.play(level(), place(), 0.0);
    let Some(Ask::Start(start)) = game.take_asks().pop() else { panic!() };
    assert_eq!(start.setup(), json!({"stem": "lockout", "variant": "slayer", "bots": 7, "skill": "heroic"}));
    game.tick(0.5);
    assert!(game.take_asks().is_empty(), "nothing answers before the first picture");
    game.heard_started(true, 1.0);
    assert!(!game.running(), "the menu is what the first picture shows");
    game.tick(1.0);
    let (id, method, _) = only_call(&mut game);
    assert_eq!(method, "session.status");
    game.heard_answer(id, Ok(json!({"phase": "menu"})), 1.1);
    game.tick(1.2);
    assert!(game.take_asks().is_empty(), "not at once");
    game.tick(1.7);
    let (id, ..) = only_call(&mut game);
    game.heard_answer(id, Ok(json!({"phase": "gameplay"})), 1.8);
    assert!(game.running());
    assert!(matches!(game.take_asks()[..], [Ask::Focus(true)]));
}

#[test]
fn bots_play_rounds_alone_and_one_that_never_begins_is_said() {
    let bots = Bots { count: 3, skill: Skill::Easy };
    let mut game = Game { bots, ..Game::default() };
    game.play(level(), place(), 0.0);
    let Some(Ask::Start(start)) = game.take_asks().pop() else { panic!() };
    assert_eq!(start.bots, None, "you walk alone");
    game.stop();
    game.way = Way::Round;
    game.play(level(), place(), 0.0);
    game.heard_started(true, 1.0);
    game.take_asks();
    game.tick(1.0);
    let (id, ..) = only_call(&mut game);
    game.heard_answer(id, Err("not yet".into()), 1.0 + calls::LOBBY + 1.0);
    assert_eq!(*game.phase(), Phase::Off);
    assert!(matches!(&game.take_said()[..], [Said::Bad(why)] if why.contains("bots")));
}
