//! `game.status` and `game.snapshot` over an invented picture ring
//! (docs/apps/studio/agent-api/agent-api.md, "Game picture").
#![cfg(unix)]

use std::time::Instant;

use agent_proto::picture::{Opened, Ring, SlotMeta, Transport};

use super::*;
use crate::play::picture::Picture;

/// A game's ring with one 4x2 frame in it, and the editor's picture of it.
fn fake(t: &Temp, frames: u64) -> (Ring, Picture) {
    let path = t.path("picture.ring");
    let game = Ring::create(&path, (8, 8)).unwrap();
    for n in 1..=frames {
        game.publish(
            SlotMeta {
                camera: None,
                frame: n,
                tick: Some(100 + n),
                present: n,
                time_us: n * 16_000,
                width: 4,
                height: 2,
            },
            &[n as u8 * 40; 32],
        );
    }
    let opened = Opened {
        id: 1,
        transport: Transport::Ring,
        path: Some(path.clone()),
        size: [8, 8],
        format: "rgba8".into(),
        fps: 60,
    };
    let picture = Picture::with_ring(Ring::open(&path).unwrap(), opened, Instant::now());
    (game, picture)
}

#[test]
fn status_with_no_game_has_no_picture() {
    let t = Temp::new("game-status-none");
    let mut app = app(&t);
    let mut api = Api::new();
    let s = call(&mut api, &mut app, m::GAME_STATUS, Value::Null);
    assert_eq!(s["launched"]["state"], "none");
    assert!(s["picture"].is_null());
    assert!(s["session"].is_null());
    assert!(s.get("mode").is_none() && s.get("own").is_none() && s.get("attached").is_none());
}

/// `game.status` reports the World's recovery screen (`play::recovery`).
#[test]
fn status_reports_the_worlds_recovery_screen() {
    let t = Temp::new("game-status-recovery");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(call(&mut api, &mut app, m::GAME_STATUS, Value::Null)["recovery"], json!({"state": "none"}));
    app.pairing.recovery = crate::play::recovery::Recovery::Lost { why: "Broken pipe".into() };
    let s = call(&mut api, &mut app, m::GAME_STATUS, Value::Null);
    assert_eq!(s["recovery"], json!({"state": "lost", "why": "Broken pipe"}));
}

/// Opening a map asks for the game: the World is the game's picture
/// (docs/apps/studio/frame.md, "One World"), and Play boots the level's
/// game at rest (`Play::drive_rest`) on its next update. Until then nothing
/// is launched.
#[test]
fn opening_a_map_asks_for_the_game_at_rest() {
    let t = Temp::new("game-status-open");
    let mut app = app(&t);
    let mut api = Api::new();
    assert!(app.session.is_open());
    assert_eq!(app.frame.world.asked, crate::app::world::Source::Game);
    let s = call(&mut api, &mut app, m::GAME_STATUS, Value::Null);
    assert_eq!(s["launched"]["state"], "none");
    app.pairing.live_world = true;
    let mut play = crate::play::Play::default();
    play.update(&mut app);
    assert_eq!(app.pairing.requests, [crate::play::pair::Request::StartAtRest], "the game boots at rest");
}

#[test]
fn status_reads_the_newest_frame_and_its_lag() {
    let t = Temp::new("game-status-picture");
    let mut app = app(&t);
    let mut api = Api::new();
    let (_game, picture) = fake(&t, 2);
    app.pairing.picture = Some(picture);
    app.pairing.published = Some(json!({"state": "connected", "map": "example", "phase": "gameplay", "tick": 110}));
    let s = call(&mut api, &mut app, m::GAME_STATUS, Value::Null);
    let p = &s["picture"];
    assert_eq!(p["state"], "open");
    assert_eq!(p["size"], json!([4, 2]));
    assert_eq!(p["frames"], 1, "the status took the newest frame once");
    assert_eq!(p["tick"], 102);
    assert_eq!(p["tick_lag"], 8);
    assert_eq!(p["asked_fps"], 60);
    assert_eq!(s["map"], "example");
}

#[test]
fn snapshot_writes_the_frame_as_a_png() {
    let t = Temp::new("game-snapshot");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(
        code_of(api.call(&mut app, m::GAME_SNAPSHOT, json!({"out": t.path("a.png")}))),
        code::REFUSED,
        "no picture"
    );
    let (game, picture) = fake(&t, 0);
    app.pairing.picture = Some(picture);
    assert_eq!(
        code_of(api.call(&mut app, m::GAME_SNAPSHOT, json!({"out": t.path("a.png")}))),
        code::REFUSED,
        "no frame yet"
    );
    game.publish(
        SlotMeta {
            camera: None,
            frame: 1,
            tick: Some(7),
            present: 1,
            time_us: 0,
            width: 4,
            height: 2,
        },
        &[200; 32],
    );
    let out = t.path("game.png");
    let r = call(&mut api, &mut app, m::GAME_SNAPSHOT, json!({"out": out}));
    assert_eq!((r["width"].as_u64(), r["height"].as_u64()), (Some(4), Some(2)));
    assert_eq!(r["tick"], 7);
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&out).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height), (4, 2));
    assert_eq!(pixels[0], 200);
}

#[test]
fn snapshot_stays_out_of_a_git_checkout() {
    let t = Temp::new("game-snapshot-git");
    let mut app = app(&t);
    let mut api = Api::new();
    let (_game, picture) = fake(&t, 1);
    app.pairing.picture = Some(picture);
    let repo = t.path("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    assert_eq!(
        code_of(api.call(&mut app, m::GAME_SNAPSHOT, json!({"out": repo.join("g.png")}))),
        code::REFUSED
    );
}

fn own(running: bool) -> crate::play::OwnGame {
    crate::play::OwnGame {
        level: "example".into(),
        socket: "/cache/editor-1-1.sock".into(),
        editor: true,
        forge: false,
        running,
    }
}

#[test]
fn status_names_the_launched_game_and_the_session() {
    let t = Temp::new("game-own-status");
    let mut app = app(&t);
    let mut api = Api::new();
    for args in [
        json!({"mode":"play", "here":true, "free_camera":true}),
        json!({"mode":"edit", "free_camera":true}),
        json!({"mode":"play", "free_camera":"yes"}),
    ] {
        assert_eq!(code_of(api.call(&mut app, "game.mode", args)), code::INVALID_PARAMS);
    }
    // The panel follows the one session: `game.mode` is the Edit/Play switch,
    // and an old panel mode is refused as a bad parameter.
    assert_eq!(
        code_of(api.call(&mut app, "game.mode", json!({"mode": "own"}))),
        code::INVALID_PARAMS
    );
    let view = {
        let mut v = crate::play::Play::new().link_view(&app);
        v.own = Some(own(false));
        v
    };
    app.pairing.published = Some(json!({"state": "connecting"}));
    app.pairing.link = Some(std::sync::Arc::new(view.clone()));
    let s = call(&mut api, &mut app, m::GAME_STATUS, Value::Null);
    assert_eq!(s["launched"]["state"], "starting");
    assert_eq!(s["launched"]["map"], "example");
    assert_eq!(s["launched"]["editor"], true);

    app.pairing.link = Some(std::sync::Arc::new(crate::play::LinkView { own: Some(own(true)), ..view }));
    assert_eq!(call(&mut api, &mut app, m::GAME_STATUS, Value::Null)["launched"]["state"], "running");
}

#[test]
fn status_gives_one_session_with_origin_and_rights() {
    use crate::play::session::Origin;
    let t = Temp::new("game-session-status");
    let mut app = app(&t);
    let mut api = Api::new();
    let sock = agent_proto::Endpoint::Unix("/cache/other.sock".into());
    let (session, _) = app.pairing.resolver.begin(Origin::Connected, sock, Some(7)).unwrap();
    app.pairing.published = Some(json!({
        "state": "connected",
        "session": {"instance": session.nonce, "origin": "connected", "rights": {"stop": false}},
    }));
    app.pairing.link = Some(std::sync::Arc::new(crate::play::Play::new().link_view(&app)));
    let s = call(&mut api, &mut app, m::GAME_STATUS, Value::Null);
    assert_eq!(s["session"]["origin"], "connected");
    assert_eq!(s["session"]["rights"]["stop"], false);
    assert!(s["link"]["state"].is_string(), "the link rides the same answer: {s}");
}

#[test]
fn stop_is_refused_for_a_game_studio_did_not_start() {
    use crate::play::session::Origin;
    let t = Temp::new("game-stop-not-owned");
    let mut app = app(&t);
    let mut api = Api::new();
    app.pairing.published = Some(json!({"state": "connected"}));
    let mut view = crate::play::Play::new().link_view(&app);
    view.can_stop = true;
    app.pairing.link = Some(std::sync::Arc::new(view));
    let sock = agent_proto::Endpoint::Unix("/cache/other.sock".into());
    app.pairing.resolver.begin(Origin::Connected, sock, Some(7)).unwrap();
    let e = api.call(&mut app, m::GAME_STOP, Value::Null).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("did not start"), "{}", e.message);
    assert!(app.pairing.requests.is_empty());
    // Starting a game is refused too while the connection is live.
    let e = api.call(&mut app, m::GAME_START, Value::Null).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("game.disconnect"), "{}", e.message);
}

#[test]
fn stop_accepts_a_tracked_owned_child_before_a_session_connects() {
    for state in ["connecting", "lost"] {
        let t = Temp::new(&format!("game-stop-owned-{state}"));
        let mut app = app(&t);
        let mut api = Api::new();
        app.pairing.published = Some(json!({"state":state}));
        let mut view = crate::play::Play::new().link_view(&app);
        view.can_stop = true;
        app.pairing.link = Some(std::sync::Arc::new(view));
        assert!(app.pairing.resolver.current().is_none());
        assert_eq!(call(&mut api, &mut app, m::GAME_STOP, Value::Null)["requested"], true);
        assert_eq!(app.pairing.requests, [crate::play::pair::Request::EndGame]);
    }
}

#[test]
fn start_and_stop_leave_requests_for_the_window() {
    use crate::play::pair::Request;
    let t = Temp::new("game-start-stop");
    let mut app = app(&t);
    let mut api = Api::new();
    // No window has published a link yet.
    assert_eq!(code_of(api.call(&mut app, m::GAME_START, Value::Null)), code::REFUSED);

    app.pairing.published = Some(json!({"state": "none"}));
    let mut view = crate::play::Play::new().link_view(&app);
    view.can_play = false;
    view.can_stop = false;
    app.pairing.link = Some(std::sync::Arc::new(view.clone()));
    // No map to play, and no game of its own to stop.
    assert_eq!(code_of(api.call(&mut app, m::GAME_START, Value::Null)), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::GAME_STOP, Value::Null)), code::REFUSED);
    assert!(app.pairing.requests.is_empty());

    view.can_play = true;
    view.can_stop = true;
    app.pairing.link = Some(std::sync::Arc::new(view));
    let mine = agent_proto::Endpoint::Unix("/cache/editor-1-1.sock".into());
    app.pairing.resolver.begin(crate::play::session::Origin::Launched, mine, Some(5)).unwrap();
    assert_eq!(call(&mut api, &mut app, m::GAME_START, Value::Null)["requested"], true);
    assert_eq!(call(&mut api, &mut app, m::GAME_STOP, Value::Null)["requested"], true);
    assert_eq!(app.pairing.requests, [Request::StartOwn, Request::EndGame]);
}

#[test]
fn start_takes_a_mode_and_the_document_keeps_it() {
    use crate::play::mode::Mode;
    use crate::play::pair::Request;
    let t = Temp::new("game-start-mode");
    let mut app = app(&t);
    let mut api = Api::new();
    app.pairing.published = Some(json!({"state": "none"}));
    let mut view = crate::play::Play::new().link_view(&app);
    view.can_play = true;
    app.pairing.link = Some(std::sync::Arc::new(view));
    let document = app.session.map_name().expect("the test app has a map open").to_owned();

    let listed = api.methods();
    let def = listed.iter().find(|d| d.name == m::GAME_START).expect("game.start is listed");
    assert_eq!(serde_json::from_str::<Value>(def.example).unwrap(), json!({"script": "siege"}));

    // What the call does not know is refused, and leaves nothing queued.
    for params in [
        json!({"flavour": "siege"}),
        json!({"script": "no-such-script"}),
        json!({"mode": "campaign"}),
        json!({"script": "siege", "mode": "firefight"}),
        json!({"variant": "a.h2variant", "script": "siege"}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::GAME_START, params)), code::INVALID_PARAMS);
    }
    // A missing file is refused.
    let missing = t.path("missing.h2variant").display().to_string();
    assert_eq!(code_of(api.call(&mut app, m::GAME_START, json!({"variant": missing}))), code::REFUSED);
    assert!(app.pairing.requests.is_empty());
    assert_eq!(app.pairing.modes.get(&document), Mode::Default);

    // A script starts on its record, and the document keeps the choice.
    assert_eq!(call(&mut api, &mut app, m::GAME_START, json!({"script": "siege"}))["requested"], true);
    let [Request::StartOwnVariant(text)] = app.pairing.requests.as_slice() else {
        panic!("{:?}", app.pairing.requests);
    };
    assert_eq!(Mode::Script("siege".into()).variant_text().unwrap().as_deref(), Some(text.as_str()));
    assert_eq!(app.pairing.modes.get(&document), Mode::Script("siege".into()));

    // With no params, the window starts the kept mode; the default clears it.
    app.pairing.requests.clear();
    assert_eq!(call(&mut api, &mut app, m::GAME_START, Value::Null)["requested"], true);
    assert_eq!(app.pairing.requests, [Request::StartOwn]);
    assert_eq!(app.pairing.modes.get(&document), Mode::Script("siege".into()));
    app.pairing.requests.clear();
    call(&mut api, &mut app, m::GAME_START, json!({"mode": "default"}));
    assert_eq!(app.pairing.requests, [Request::StartOwn]);
    assert_eq!(app.pairing.modes.get(&document), Mode::Default);
}

#[test]
fn start_seats_bots_and_opens_forge_and_refuses_what_neither_takes() {
    use crate::play::mode::Mode;
    use crate::play::pair::Request;
    use boot::editor_bots::{Difficulty, Request as Bots};
    let t = Temp::new("game-start-bots");
    let mut app = app(&t);
    let mut api = Api::new();
    app.pairing.published = Some(json!({"state": "none"}));
    let mut view = crate::play::Play::new().link_view(&app);
    view.can_play = false;
    app.pairing.link = Some(std::sync::Arc::new(view.clone()));

    // A refused start leaves the bots as they were.
    assert_eq!(code_of(api.call(&mut app, m::GAME_START, json!({"bots": 3}))), code::REFUSED);
    assert!(app.pairing.requests.is_empty());
    view.can_play = true;
    app.pairing.link = Some(std::sync::Arc::new(view));
    for params in [
        json!({"bots": 16}),
        json!({"bots": -1}),
        json!({"bots": 3, "bot_difficulty": "nightmare"}),
        json!({"bot_difficulty": "easy"}),
        json!({"walkthrough": true, "bots": 3}),
        json!({"forge": true, "script": "siege"}),
        json!({"mode": "bots"}),
        json!({"mode": "forge"}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::GAME_START, params.clone())), code::INVALID_PARAMS, "{params}");
    }
    assert!(app.pairing.requests.is_empty());

    // The bots are chosen before the start that seats them.
    let four = Request::Bots(Some(Bots { count: 4, difficulty: Difficulty::Heroic }));
    call(&mut api, &mut app, m::GAME_START, json!({"script": "siege", "bots": 4, "bot_difficulty": "heroic"}));
    let siege = Mode::Script("siege".into()).variant_text().unwrap().unwrap();
    assert_eq!(app.pairing.requests, [four.clone(), Request::StartOwnVariant(siege)]);
    app.pairing.requests.clear();
    call(&mut api, &mut app, m::GAME_START, json!({"forge": true, "bots": 4, "bot_difficulty": "heroic"}));
    assert_eq!(app.pairing.requests, [four, Request::StartOwnForge]);
    app.pairing.requests.clear();

    // With no count the choice stays; 0 clears it.
    call(&mut api, &mut app, m::GAME_START, json!({"forge": true}));
    assert_eq!(app.pairing.requests, [Request::StartOwnForge]);
    app.pairing.requests.clear();
    call(&mut api, &mut app, m::GAME_START, json!({"mode": "default", "bots": 0}));
    assert_eq!(app.pairing.requests, [Request::Bots(None), Request::StartOwn]);
}

#[test]
fn camera_is_refused_with_no_game_and_follows_the_choice_with_one() {
    use crate::play::camera::Mode;
    let t = Temp::new("game-camera");
    let mut app = app(&t);
    let mut api = Api::new();
    let listed = api.methods();
    let def = listed.iter().find(|d| d.name == m::GAME_CAMERA).expect("game.camera is listed");
    let example: Value = serde_json::from_str(def.example).unwrap();
    assert_eq!(example, json!({"mode": "player"}));
    // No game of its own: nothing to aim a camera at.
    assert_eq!(code_of(api.call(&mut app, m::GAME_CAMERA, example.clone())), code::REFUSED);
    // The refusal leaves the default: the editor camera, the only one outside Play.
    assert_eq!(app.pairing.view.mode(), Mode::Editor);

    let mut view = crate::play::Play::new().link_view(&app);
    view.own = Some(own(true));
    app.pairing.link = Some(std::sync::Arc::new(view));
    assert_eq!(code_of(api.call(&mut app, m::GAME_CAMERA, json!({"mode": "orbit"}))), code::INVALID_PARAMS);
    // An eye places a free view only.
    assert_eq!(
        code_of(api.call(&mut app, m::GAME_CAMERA, json!({"mode": "editor", "eye": [1, 2, 3]}))),
        code::INVALID_PARAMS
    );
    assert_eq!(
        code_of(api.call(&mut app, m::GAME_CAMERA, json!({"mode": "free", "eye": [1, 2, 3], "pitch": 3}))),
        code::INVALID_PARAMS
    );
    assert_eq!(call(&mut api, &mut app, m::GAME_CAMERA, json!({"mode": "editor"}))["mode"], "editor");
    assert_eq!(call(&mut api, &mut app, m::GAME_STATUS, Value::Null)["camera"], "editor");
    call(&mut api, &mut app, m::GAME_CAMERA, json!({"mode": "free", "eye": [1, 2, 3]}));
    assert_eq!(call(&mut api, &mut app, m::GAME_STATUS, Value::Null)["camera"], "free");
    call(&mut api, &mut app, m::GAME_CAMERA, example);
    assert_eq!(call(&mut api, &mut app, m::GAME_STATUS, Value::Null)["camera"], "player");
}

#[test]
fn placement_is_refused_without_a_window() {
    let t = Temp::new("game-placement-headless");
    let mut app = app(&t);
    let mut api = Api::new();
    // `--serve` and the headless frames host no Game window.
    assert_eq!(code_of(api.call(&mut app, m::GAME_PLACEMENT, json!({"to": "window"}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::GAME_PLACEMENT, json!({"to": "sideways"}))), code::INVALID_PARAMS);
    // Snapping back where it already is answers, and changes nothing.
    let r = call(&mut api, &mut app, m::GAME_PLACEMENT, json!({"to": "docked"}));
    assert_eq!((r["placement"].as_str(), r["requested"].as_str()), (Some("docked"), Some("docked")));
    assert_eq!(call(&mut api, &mut app, m::GAME_STATUS, Value::Null)["placement"], "docked");
}

#[test]
fn placement_moves_the_picture_and_keeps_its_one_subscription() {
    use crate::app::game_window::Placement;
    let t = Temp::new("game-placement");
    let mut app = app(&t);
    let mut api = Api::new();
    app.game_window.set_hosted(true);
    let (_game, picture) = fake(&t, 1);
    app.pairing.picture = Some(picture);
    let stream = call(&mut api, &mut app, m::GAME_STATUS, Value::Null)["picture"]["stream"].clone();
    assert_eq!(stream, 1);

    let r = call(&mut api, &mut app, m::GAME_PLACEMENT, json!({"to": "window"}));
    assert_eq!((r["placement"].as_str(), r["requested"].as_str()), (Some("docked"), Some("window")));
    // The window's next frame opens it (main.rs, `GameWin`).
    assert_eq!(app.game_window.take_request(), Some(Placement::Window));
    app.game_window.opened();
    let s = call(&mut api, &mut app, m::GAME_STATUS, Value::Null);
    assert_eq!(s["placement"], "window");
    assert_eq!(s["picture"]["stream"], stream, "the move opened no second subscription");
    assert!(app.pairing.requests.is_empty(), "nothing asked of the game");

    call(&mut api, &mut app, m::GAME_PLACEMENT, json!({"to": "docked"}));
    assert_eq!(app.game_window.take_request(), Some(Placement::Docked));
    app.game_window.closed(None);
    let s = call(&mut api, &mut app, m::GAME_STATUS, Value::Null);
    assert_eq!(s["placement"], "docked");
    assert_eq!(s["picture"]["stream"], stream);
    assert!(app.pairing.requests.is_empty());
}

#[test]
fn pogo_preview_requires_the_game_that_studio_launched() {
    use crate::play::session::Origin;
    let t = Temp::new("game-pogo-preview");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(code_of(api.call(&mut app, m::GAME_POGO, json!({}))), code::REFUSED);
    assert_eq!(
        code_of(api.call(&mut app, m::GAME_POGO, json!({"trick": 4}))),
        code::INVALID_PARAMS
    );
    let other = agent_proto::Endpoint::Unix(t.path("remote.sock"));
    app.pairing.resolver.begin(Origin::Connected, other.clone(), Some(7)).unwrap();
    app.pairing.published = Some(json!({"state":"connected", "socket":other.to_string()}));
    let e = api.call(&mut app, m::GAME_POGO, json!({"trick":"flair"})).unwrap_err();
    assert!(e.message.contains("ick started"), "{e:?}");
    app.pairing.resolver.end();
    app.pairing.resolver.begin(Origin::Launched, agent_proto::Endpoint::Unix(t.path("own.sock")), None).unwrap();
    let e = api.call(&mut app, m::GAME_POGO, json!({"trick":"flair"})).unwrap_err();
    assert!(e.message.contains("ick started"), "{e:?}");
    let own = app.pairing.resolver.current().unwrap().endpoint.to_string();
    app.pairing.published = Some(json!({"state":"connected", "socket":own, "paused":true}));
    let e = api.call(&mut app, m::GAME_POGO, json!({"trick":"flair"})).unwrap_err();
    assert!(e.message.contains("resume"), "{e:?}");
}

#[test]
fn a_bad_play_setup_keeps_the_current_game_and_settings() {
    let t = Temp::new("game-setup-atomic");
    let mut app = app(&t);
    let mut api = Api::new();
    let original = call(&mut api, &mut app, m::GAME_SETTINGS, json!({}));
    for bad in [
        json!({"sandbox":"other","game_audio":true}),
        json!({"sandbox":"halo3","loadout":{"grenades":"invalid"}}),
        json!({"loadout":{"unknown":"off"}}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::GAME_SETTINGS, bad)), code::INVALID_PARAMS);
        assert_eq!(call(&mut api, &mut app, m::GAME_SETTINGS, json!({})), original);
    }
    assert_eq!(call(&mut api, &mut app, m::GAME_SETTINGS, json!({"sandbox":"native","loadout":null})), original);
    assert!(app.pairing.requests.is_empty());
}

#[test]
fn a_null_loadout_alone_restores_the_default_for_the_next_read() {
    let t = Temp::new("game-loadout-reset");
    let mut app = app(&t);
    let mut api = Api::new();
    let original = call(&mut api, &mut app, m::GAME_SETTINGS, json!({}));
    let changed = call(
        &mut api,
        &mut app,
        m::GAME_SETTINGS,
        json!({"loadout":{"grenades":"off"}}),
    );
    assert_eq!(changed["loadout"]["grenades"], "off");

    call(
        &mut api,
        &mut app,
        m::GAME_SETTINGS,
        json!({"loadout":null}),
    );
    let reset = call(&mut api, &mut app, m::GAME_SETTINGS, json!({}));
    assert_eq!(reset, original, "null resets loadout after a nondefault value");
    assert_eq!(app.pairing.requests.len(), 2, "setting then resetting setup notifies Play");
}

#[test]
fn changing_setup_through_the_api_requires_an_open_level_and_stopped_play() {
    let mut api = Api::new();
    let mut empty = App::new();
    let settings = json!({"loadout":{"grenades":"off"}});
    assert_eq!(code_of(api.call(&mut empty, m::GAME_SETTINGS, settings.clone())), code::REFUSED);
    let t = Temp::new("game-setup-playing");
    let mut app = app(&t);
    app.pairing.play_state = crate::play::warm::PlayState::Playing;
    assert_eq!(code_of(api.call(&mut app, m::GAME_SETTINGS, settings)), code::REFUSED);
    assert!(app.pairing.requests.is_empty());
    assert_eq!(crate::play::setup::current(&app), Default::default());
}

/// Publishes frame `n` on the game's ring, drawn at tick `100 + n`.
fn publish(game: &Ring, n: u64) {
    game.publish(
        SlotMeta {
            camera: None,
            frame: n,
            tick: Some(100 + n),
            present: n,
            time_us: n * 16_000,
            width: 4,
            height: 2,
        },
        &[n as u8 * 40; 32],
    );
}

/// A direct `game.wait_frame` polls the picture once and answers what it
/// holds; it never waits.
#[test]
fn wait_frame_called_directly_answers_the_picture_now() {
    let t = Temp::new("game-wait-direct");
    let mut app = app(&t);
    let mut api = Api::new();
    let none = call(&mut api, &mut app, m::GAME_WAIT_FRAME, json!({"timeout_ms": 60_000}));
    assert_eq!(none["ready"], false);
    assert_eq!(none["frames"], 0);
    assert!(none["frame"].is_null() && none["present"].is_null());
    assert_eq!(none["state"], "none");
    assert!(none["tick"].is_null());
    assert_eq!(api.frame_waiting(), 0, "a direct call is not parked");
    let (_game, picture) = fake(&t, 2);
    app.pairing.picture = Some(picture);
    let first = call(&mut api, &mut app, m::GAME_WAIT_FRAME, json!({"timeout_ms": 0}));
    assert_eq!(first["ready"], true, "{first}");
    assert_eq!(first["frames"], 1);
    assert_eq!(first["frame"], 2, "one frame taken even though the game published two");
    assert_eq!(first["present"], 2);
    let snap = call(&mut api, &mut app, m::GAME_SNAPSHOT, json!({"out": t.path("first.png")}));
    assert_eq!(first["frame"], snap["frame"]);
    assert_eq!(first["tick"], 102);
    assert_eq!(first["state"], "open");
    let loading = call(&mut api, &mut app, m::GAME_WAIT_FRAME, json!({"timeout_ms": 0, "level": true}));
    assert_eq!(loading["ready"], false, "a transport frame is not yet the open level");
    // No new frame after the one taken, and none at a later tick.
    let after = call(&mut api, &mut app, m::GAME_WAIT_FRAME, json!({"timeout_ms": 0, "after_frames": 1}));
    assert_eq!(after["ready"], false, "{after}");
    let later = call(&mut api, &mut app, m::GAME_WAIT_FRAME, json!({"timeout_ms": 0, "min_tick": 200}));
    assert_eq!(later["ready"], false, "{later}");
    for params in [json!({}), json!({"timeout_ms": -1}), json!({"timeout_ms": 0, "after_frames": "1"})] {
        assert_eq!(
            code_of(api.call(&mut app, m::GAME_WAIT_FRAME, params.clone())),
            code::INVALID_PARAMS,
            "{params}"
        );
    }
}

#[test]
fn renamed_loose_map_cache_identity_allows_level_frames_and_play_controls() {
    let t = Temp::new("game-renamed-cache-ready");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(app.loaded_map(), Some("example"));
    assert_eq!(app.session.source_identity().unwrap().0, "fixture");
    let (_game, picture) = fake(&t, 2);
    app.pairing.picture = Some(picture);
    app.pairing.published = Some(json!({"state":"connected","map":"fixture","stance":"edit"}));
    let mut view = crate::play::Play::new().link_view(&app);
    view.paired = true;
    view.own = Some(crate::play::OwnGame {
        level: "fixture".into(), socket: t.path("own.sock").display().to_string(),
        editor: true, forge: false, running: true,
    });
    app.pairing.link = Some(std::sync::Arc::new(view));
    let at = agent_proto::At {
        tick: Some(100), ticks: 100, activation: 1, map_ticks: 100, present: 1,
        map: Some("fixture".into()), mode: Some("multiplayer".into()), bsp: Some(0),
        phase: agent_proto::Phase::Gameplay, paused: false, boundary: agent_proto::Boundary::Tick,
    };
    app.pairing.cut.observe(&at, false);
    let ready = call(&mut api, &mut app, m::GAME_WAIT_FRAME, json!({"timeout_ms":0,"level":true}));
    assert_eq!(ready["ready"], true, "the frame is on the source cache's native level");
    assert_eq!(app.world_json()["here"], "example", "document/edit identities keep the file name");
    assert_eq!(app.world_json()["game"]["map"], "fixture", "the game keeps its reported native identity");
    assert_eq!(call(&mut api, &mut app, m::GAME_MODE, json!({"mode":"play"}))["requested"], true);
    app.pairing.requests.clear();

    app.pairing.published.as_mut().unwrap()["map"] = json!("ascension");
    let other = call(&mut api, &mut app, m::GAME_WAIT_FRAME, json!({"timeout_ms":0,"level":true}));
    assert_eq!(other["ready"], false, "a different native map is not accepted");
    assert_eq!(code_of(api.call(&mut app, m::GAME_MODE, json!({"mode":"play"}))), code::REFUSED);
    assert!(app.pairing.requests.is_empty());
}

/// The window's loop between frames, while `done` is not yet so.
fn pump_until(
    api: &mut Api,
    app: &mut App,
    rx: &std::sync::mpsc::Receiver<server::Incoming>,
    what: &str,
    done: &dyn Fn(&Api) -> bool,
) {
    let deadline = Instant::now() + std::time::Duration::from_secs(30);
    while !done(api) {
        api.pump(app, rx);
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// From the socket a wait with no frame is parked, the window stays live,
/// and it is answered between frames once the game publishes one: the
/// first picture, then a new frame after `after_frames`.
#[test]
fn wait_frame_from_the_socket_is_held_until_a_frame_comes() {
    let t = Temp::new("game-wait-park");
    let mut app = app(&t);
    let mut api = Api::new();
    api.window = true;
    let sock = t.path("w.sock");
    let (_l, rx) = server::listen(&sock).unwrap();
    let rx = &rx;
    let wait = |params: Value| {
        let sock = sock.clone();
        std::thread::spawn(move || {
            let mut c = studio_proto::cli::connect(&sock).unwrap();
            c.call(m::GAME_WAIT_FRAME, params).unwrap()
        })
    };
    // No picture yet: the first frame is waited for.
    let first = wait(json!({"timeout_ms": 60_000}));
    pump_until(&mut api, &mut app, rx, "the wait is parked", &|api| api.frame_waiting() == 1);
    let other = {
        let sock = sock.clone();
        std::thread::spawn(move || {
            let mut c = studio_proto::cli::connect(&sock).unwrap();
            c.call(m::GAME_STATUS, Value::Null).unwrap()
        })
    };
    pump_until(&mut api, &mut app, rx, "another call is answered", &|_| other.is_finished());
    assert!(!first.is_finished(), "no picture yet");
    let (game, picture) = fake(&t, 0);
    app.pairing.picture = Some(picture);
    for _ in 0..5 {
        api.pump(&mut app, rx);
    }
    assert!(!first.is_finished(), "a picture with no frame yet");
    publish(&game, 1);
    pump_until(&mut api, &mut app, rx, "the first frame answers", &|_| first.is_finished());
    let answer = first.join().unwrap();
    assert_eq!(answer["ready"], true, "{answer}");
    assert_eq!(answer["frames"], 1);
    assert_eq!(answer["tick"], 101);
    assert_eq!(api.frame_waiting(), 0);
    // A new frame past the one seen, at a tick the game has yet to reach.
    let next = wait(json!({"timeout_ms": 60_000, "after_frames": 1, "min_tick": 103}));
    pump_until(&mut api, &mut app, rx, "the next wait is parked", &|api| api.frame_waiting() == 1);
    publish(&game, 2);
    for _ in 0..5 {
        api.pump(&mut app, rx);
    }
    assert!(!next.is_finished(), "frame 2 is new but drawn before min_tick");
    publish(&game, 3);
    pump_until(&mut api, &mut app, rx, "the playing frame answers", &|_| next.is_finished());
    let answer = next.join().unwrap();
    assert_eq!(answer["ready"], true, "{answer}");
    assert_eq!(answer["frames"], 3);
    assert_eq!(answer["tick"], 103);
    // Time up with no new frame: answered not ready.
    let timed = wait(json!({"timeout_ms": 40, "after_frames": 3}));
    pump_until(&mut api, &mut app, rx, "the timed wait is answered", &|_| timed.is_finished());
    let answer = timed.join().unwrap();
    assert_eq!(answer["ready"], false, "{answer}");
    assert!(answer["elapsed_ms"].as_u64().unwrap() >= 40, "{answer}");
    assert_eq!(api.frame_waiting(), 0);
}
