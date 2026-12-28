//! `play::stage_act` over the invented game: the actions' parsing and
//! refusals, the camera, and the film's calls in order.

use serde_json::json;

use super::*;
use crate::play::stage::layout;
use crate::play::testing::{StageGame, Temp};

fn parse(v: Value) -> Result<Action, String> {
    Action::parse(&v)
}

#[test]
fn every_action_parses_with_its_own_keys() {
    assert_eq!(
        parse(json!({"action": "animation", "name": "open", "loop": true})).unwrap(),
        Action::Animation { name: "open".into(), looped: true }
    );
    assert_eq!(
        parse(json!({"action": "device", "position": 0.5, "object": "machine.e1230001"})).unwrap(),
        Action::Device { position: 0.5 }
    );
    assert_eq!(parse(json!({"action": "fire", "trigger": 30})).unwrap(), Action::Fire { ticks: 30 });
    assert_eq!(
        parse(json!({"action": "function", "name": "open", "value": 1})).unwrap(),
        Action::Function { name: "open".into(), value: 1.0 }
    );
    assert_eq!(
        parse(json!({"action": "seat", "seat": "driver"})).unwrap(),
        Action::Seat { seat: "driver".into() }
    );
    assert_eq!(
        parse(json!({"action": "drive", "throttle": 1, "steer": -0.5, "ticks": 90})).unwrap(),
        Action::Drive { throttle: 1.0, steer: -0.5, ticks: 90 }
    );
    assert_eq!(parse(json!({"action": "time", "scale": 0.25})).unwrap(), Action::Time { scale: 0.25 });
}

#[test]
fn bad_actions_are_named_by_what_is_wrong() {
    let cases = [
        (json!({}), "action"),
        (json!({"action": "dance"}), "dance"),
        (json!({"action": "animation"}), "name"),
        (json!({"action": "animation", "name": "  "}), "name"),
        (json!({"action": "animation", "name": "x", "loop": "yes"}), "loop"),
        (json!({"action": "animation", "name": "x", "position": 1}), "position"),
        (json!({"action": "device", "position": 1.5}), "position"),
        (json!({"action": "fire", "trigger": 0}), "trigger"),
        (json!({"action": "fire", "trigger": 286}), "trigger"),
        (json!({"action": "function", "name": "a"}), "value"),
        (json!({"action": "seat", "seat": ""}), "seat"),
        (json!({"action": "drive", "throttle": 2, "steer": 0, "ticks": 5}), "throttle"),
        (json!({"action": "drive", "throttle": 0, "steer": 0, "ticks": 601}), "ticks"),
        (json!({"action": "time", "scale": 0.3}), "scale"),
    ];
    for (params, word) in cases {
        let why = parse(params.clone()).unwrap_err();
        assert!(why.contains(word), "{params}: {why}");
    }
}

#[test]
fn an_animation_asks_the_game_and_reports_the_clip() {
    let t = Temp::new("act-anim");
    let mut game = StageGame::new(&t.0);
    let a = Action::Animation { name: "open".into(), looped: false };
    let said = act(&mut game, "machine.e1230001", &a).unwrap();
    assert_eq!(game.names(), ["world.object.animate"]);
    assert_eq!(game.params("world.object.animate")[0]["id"], "machine.e1230001");
    assert_eq!(said["clip"], "open");
    assert_eq!(said["found"], true);
    assert_eq!(said["frames"], 30);
}

#[test]
fn a_clip_the_graph_lacks_is_the_games_failure_with_its_words() {
    let t = Temp::new("act-anim-missing");
    let mut game = StageGame::new(&t.0);
    let a = Action::Animation { name: "dance".into(), looped: false };
    match act(&mut game, "machine.e1230001", &a) {
        Err(ActError::Failed(why)) => assert!(why.contains("dance"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_loop_is_refused_before_any_call() {
    let t = Temp::new("act-loop");
    let mut game = StageGame::new(&t.0);
    let a = Action::Animation { name: "idle".into(), looped: true };
    assert!(
        matches!(act(&mut game, "scenery.e1230001", &a), Err(ActError::Refused(w)) if w.contains("loop"))
    );
    assert!(game.calls.is_empty());
}

#[test]
fn what_the_game_cannot_do_is_refused_naming_the_gap_without_a_call() {
    let t = Temp::new("act-gaps");
    let mut game = StageGame::new(&t.0);
    for a in [
        Action::Device { position: 1.0 },
        Action::Function { name: "open".into(), value: 1.0 },
        Action::Seat { seat: "driver".into() },
        Action::Drive { throttle: 1.0, steer: 0.0, ticks: 30 },
    ] {
        let why = match act(&mut game, "vehicle.e1230001", &a) {
            Err(ActError::Refused(why)) => why,
            other => panic!("{a:?}: {other:?}"),
        };
        assert!(why.starts_with(a.name()) && why.contains("no method"), "{why}");
        assert_eq!(unbuilt(&a), Err(ActError::Refused(why)));
    }
    assert!(game.calls.is_empty());
}

#[test]
fn fire_holds_the_trigger_of_a_weapon_only() {
    let t = Temp::new("act-fire");
    let mut game = StageGame::new(&t.0);
    let a = Action::Fire { ticks: 30 };
    assert!(
        matches!(act(&mut game, "scenery.e1230001", &a), Err(ActError::Refused(w)) if w.contains("not a weapon"))
    );
    assert!(game.calls.is_empty());
    let said = act(&mut game, "weapon.e1230001", &a).unwrap();
    let probe = game.params("probe.weapon")[0];
    assert_eq!(probe["object"], "e1230001");
    assert_eq!(probe["ticks"], 35);
    assert_eq!(probe["steps"][0], json!({"rt": 1.0, "ticks": 30}));
    assert_eq!(said["probe"]["shots"], 3);
}

#[test]
fn a_camera_is_a_preset_or_an_eye_and_a_look() {
    let layout = layout().unwrap();
    let focus = [3.0, 0.0, 0.5];
    let (name, v) = camera(&layout, "flat", &json!({"preset": "front"}), focus).unwrap();
    assert_eq!(name, "front");
    assert!(v.fov > 0.0);
    // Looking +x from the origin: no yaw, no pitch; the lens is the default.
    let (name, v) =
        camera(&layout, "flat", &json!({"at": [0, 0, 1], "look": [4, 0, 1]}), focus).unwrap();
    assert_eq!((name.as_str(), v.yaw, v.pitch, v.fov), ("at", 0.0, 0.0, DEFAULT_FOV));
    // No look: the subject; looking up is positive.
    let (_, v) = camera(&layout, "flat", &json!({"at": [0, 0, 0], "fov": 40}), focus).unwrap();
    assert!(v.pitch > 0.0 && v.fov == 40.0 && v.yaw.abs() < 1e-6);
    let (_, v) =
        camera(&layout, "flat", &json!({"at": [0, 3, 0.5], "look": [0, 0, 0.5]}), focus).unwrap();
    assert!((v.yaw + std::f32::consts::FRAC_PI_2).abs() < 1e-5);
}

#[test]
fn a_bad_camera_is_named() {
    let layout = layout().unwrap();
    let f = [3.0, 0.0, 0.5];
    let cases = [
        (json!({}), "preset"),
        (json!({"preset": "front", "at": [0, 0, 0]}), "not both"),
        (json!({"preset": "attic"}), "attic"),
        (json!({"preset": "front", "look": [0, 0, 0]}), "look"),
        (json!({"at": [0, 0]}), "at"),
        (json!({"at": [0, 0, 0], "look": [0, 0, 0]}), "look"),
        (json!({"at": [0, 0, 0], "fov": 3}), "fov"),
        (json!({"at": [0, 0, 0], "zoom": 2}), "zoom"),
    ];
    for (spec, word) in cases {
        let why = camera(&layout, "flat", &spec, f).unwrap_err();
        assert!(why.contains(word), "{spec}: {why}");
    }
    assert!(camera(&layout, "attic", &json!({"preset": "front"}), f).is_err());
}

#[test]
fn state_picks_what_the_game_gave_and_names_what_it_did_not() {
    let t = Temp::new("act-state");
    let mut game = StageGame::new(&t.0);
    let answer = game.call("world.object", json!({"id": "x"})).unwrap();
    let s = state_of(&answer, Some(1));
    assert_eq!(s["pos"][0], 3.0);
    assert_eq!(s["functions"]["open"], 0.5);
    assert_eq!(s["node"]["name"], "door");
    assert!((s["velocity"][2].as_f64().unwrap() - 0.1).abs() < 1e-9);
    assert_eq!(s["missing"], json!(["animation"]));
    let s = state_of(&json!({"object": {}}), Some(9));
    assert_eq!(s["missing"], json!(["pos", "velocity", "functions", "animation", "node"]));
}

#[test]
fn a_film_takes_a_frame_every_so_many_ticks_and_never_pauses_the_game() {
    let t = Temp::new("act-film");
    let mut game = StageGame::new(&t.0);
    game.picture = Some(Picture::filled(64, 36, [10, 120, 200, 255]));
    let view = camera(&layout().unwrap(), "flat", &json!({"preset": "front"}), [3.0, 0.0, 0.5])
        .unwrap();
    let film = Film {
        bay: "flat".into(),
        view: Some(view.clone()),
        frames: 3,
        every: 10,
        out: t.0.join("film"),
        object: Some("scenery.e1230001".into()),
        node: Some(1),
    };
    let said = super::film(&mut game, &film).unwrap();
    let names = game.names();
    let count = |m: &str| names.iter().filter(|n| **n == m).count();
    assert_eq!(count("session.pause") + count("session.step"), 0, "a held game draws no frame");
    assert_eq!(count("render.capture"), 3);
    assert_eq!(count("world.object"), 3);
    assert_eq!(count("session.wait"), 1, "ten ticks are asked for ahead, not waited out");
    let asked: Vec<&Value> = game.params("render.capture").iter().map(|p| &p["tick"]).collect();
    assert_eq!(asked, [&Value::Null, &json!(102), &json!(112)]);
    assert_eq!(names.last(), Some(&"render.view"));
    assert_eq!(game.params("render.view").last().unwrap(), &&json!({"reset": true}));
    assert_eq!(game.params("render.view")[0]["eye"], json!(view.1.eye));
    let frames = said["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0]["tick"], 92);
    assert_eq!(frames[2]["tick"], 112);
    assert_eq!(frames[1]["state"]["node"]["name"], "door");
    assert_eq!(frames[1]["state"]["tick"], 102);
    for f in frames {
        assert!(std::path::Path::new(f["path"].as_str().unwrap()).exists());
    }
    let sheet = Picture::read(std::path::Path::new(said["sheet"].as_str().unwrap())).unwrap();
    // Three 64 by 36 cells in one row, with gutters.
    assert_eq!((sheet.w, sheet.h), (3 * 66 + 2, 36 + 4));
    assert_eq!(said["camera"]["name"], "front");
}

#[test]
fn frames_close_together_are_asked_for_ahead_and_far_apart_are_waited_for() {
    let t = Temp::new("act-film-every");
    let film = |every| Film {
        bay: "flat".into(),
        view: None,
        frames: 2,
        every,
        out: t.0.join("film"),
        object: None,
        node: None,
    };
    // The next tick would have ended before the game was asked for it.
    let mut game = StageGame::new(&t.0);
    let said = super::film(&mut game, &film(1)).unwrap();
    assert_eq!(said["frames"][1]["tick"], 95);
    assert!(!game.names().contains(&"world.object"), "no object, no state read");
    // No one call lets more than STRIDE ticks pass.
    let mut game = StageGame::new(&t.0);
    let said = super::film(&mut game, &film(100)).unwrap();
    assert_eq!(said["frames"][1]["tick"], 192);
    let waits: Vec<&Value> = game.params("session.wait")[1..].iter().map(|p| &p["until"]["tick"]).collect();
    assert_eq!(waits, [&json!(122), &json!(152), &json!(182)]);
}

#[test]
fn a_refused_capture_ends_the_film_and_still_releases_the_view() {
    let t = Temp::new("act-film-fail");
    let mut game = StageGame::new(&t.0);
    game.fail = Some("render.capture");
    let film = Film {
        bay: "flat".into(),
        view: None,
        frames: 2,
        every: 5,
        out: t.0.join("film"),
        object: None,
        node: None,
    };
    let why = super::film(&mut game, &film).unwrap_err();
    assert!(why.contains("render.capture"), "{why}");
    assert_eq!(game.names().last(), Some(&"render.view"));
}

#[test]
fn a_contact_sheet_cuts_big_frames_down_and_wraps_at_four_columns() {
    let pics: Vec<Picture> =
        (0..5).map(|i| Picture::filled(960, 540, [i * 40, 0, 0, 255])).collect();
    let s = contact_sheet(&pics).unwrap();
    // 960 wide cut by 2 to 480; four columns, two rows.
    assert_eq!((s.w, s.h), (4 * 482 + 2, 2 * 272 + 2));
    assert!(contact_sheet(&[]).is_none());
}
