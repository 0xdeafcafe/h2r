//! `stage.*` (docs/apps/studio/agent-api/agent-api-workspace.md, "The content stage"):
//! the answers that need no game and no disc. The calls the stage makes of
//! a game, both lightings and the game half of the refusals are
//! `play::stage`'s tests over the invented game.

use super::*;
use crate::play::pair::Request;

fn with_window(app: &mut App, own: Option<crate::play::OwnGame>) {
    app.pairing.published = Some(json!({"state": "none"}));
    let mut view = crate::play::Play::new().link_view(app);
    view.own = own;
    app.pairing.link = Some(std::sync::Arc::new(view));
}

fn own(running: bool) -> crate::play::OwnGame {
    crate::play::OwnGame {
        level: "stage".into(),
        socket: "/tmp/h2-stage-test.sock".into(),
        editor: true,
        forge: false,
        running,
    }
}

#[test]
fn status_of_a_fresh_editor_has_no_package_and_no_game() {
    let t = Temp::new("stage-status");
    let mut app = app(&t);
    let mut api = Api::new();
    let s = call(&mut api, &mut app, m::STAGE_STATUS, Value::Null);
    assert_eq!(s["built"], false);
    assert_eq!(s["package"]["state"], "absent");
    assert_eq!(s["game"]["state"], "none");
    assert!(s["loaded"].is_null());
    assert!(s["map"].is_null());
}

#[test]
fn status_reads_the_built_packages_key() {
    let t = Temp::new("stage-status-built");
    let mut app = app(&t);
    let mut api = Api::new();
    let dir = t.path("data").join("maps").join("stage");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("receipt.json"), r#"{"key":"abc123"}"#).unwrap();
    let s = call(&mut api, &mut app, m::STAGE_STATUS, Value::Null);
    assert_eq!(s["built"], true);
    assert_eq!(s["package"]["state"], "ready");
    assert_eq!(s["package"]["key"], "abc123");
}

#[test]
fn status_names_the_own_game_that_is_starting() {
    let t = Temp::new("stage-status-own");
    let mut app = app(&t);
    let mut api = Api::new();
    with_window(&mut app, Some(own(false)));
    let s = call(&mut api, &mut app, m::STAGE_STATUS, Value::Null);
    assert_eq!(s["game"]["state"], "starting");
    assert_eq!(s["game"]["socket"], "/tmp/h2-stage-test.sock");
    assert!(s["loaded"].is_null(), "a game that is not up is not asked");
}

#[test]
fn the_own_game_is_started_once_when_absent() {
    let t = Temp::new("stage-ensure");
    let mut app = app(&t);
    // No window yet: nothing can start the game.
    assert_eq!(stage::ensure_game(&mut app).unwrap_err().code, code::REFUSED);
    assert!(app.pairing.requests.is_empty());

    with_window(&mut app, None);
    assert!(stage::ensure_game(&mut app).unwrap().is_none());
    assert_eq!(app.pairing.requests, [Request::StartStage]);

    // It is starting: wait for it, ask for nothing more.
    with_window(&mut app, Some(own(false)));
    assert!(stage::ensure_game(&mut app).unwrap().is_none());
    assert_eq!(app.pairing.requests, [Request::StartStage]);

    // It is up: its socket.
    with_window(&mut app, Some(own(true)));
    let endpoint = stage::ensure_game(&mut app).unwrap().expect("running");
    assert_eq!(endpoint.to_string(), "/tmp/h2-stage-test.sock");
    assert_eq!(app.pairing.requests.len(), 1);
}

#[test]
fn the_stage_game_start_needs_no_open_map() {
    let t = Temp::new("stage-start-no-map");
    let mut app = app(&t);
    app.pairing.published = Some(json!({"state": "none"}));
    let mut view = crate::play::Play::new().link_view(&app);
    view.can_play = false;
    app.pairing.link = Some(std::sync::Arc::new(view));
    assert!(stage::ensure_game(&mut app).unwrap().is_none());
    assert_eq!(app.pairing.requests, [Request::StartStage]);
}

#[test]
fn shoot_is_refused_with_no_own_game_and_names_stage_open() {
    let t = Temp::new("stage-shoot-none");
    let mut app = app(&t);
    let mut api = Api::new();
    let r = api.call(&mut app, m::STAGE_SHOOT, json!({"out": t.path("shots").display().to_string()}));
    let e = r.as_ref().expect_err("refused").message.clone();
    assert_eq!(code_of(r), code::REFUSED);
    assert!(e.contains("stage.open"), "{e}");
}

#[test]
fn shoot_and_open_name_what_the_layout_lacks() {
    let t = Temp::new("stage-shoot-name");
    let mut app = app(&t);
    let mut api = Api::new();
    let r = api.call(&mut app, m::STAGE_SHOOT, json!({"shots": ["nope"]}));
    let e = r.as_ref().expect_err("refused").message.clone();
    assert_eq!(code_of(r), code::INVALID_PARAMS);
    assert!(e.contains("nope") && e.contains("ground"), "{e}");
    assert_eq!(
        code_of(api.call(&mut app, m::STAGE_SHOOT, json!({"shots": "ground"}))),
        code::INVALID_PARAMS
    );
    assert_eq!(
        code_of(api.call(&mut app, m::STAGE_OPEN, json!({"bay": "attic"}))),
        code::INVALID_PARAMS
    );
}

#[test]
fn shots_stay_out_of_a_git_checkout() {
    let t = Temp::new("stage-shoot-git");
    let mut app = app(&t);
    let mut api = Api::new();
    let inside = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("stage-shots");
    let r = api.call(&mut app, m::STAGE_SHOOT, json!({"out": inside.display().to_string()}));
    let e = r.as_ref().expect_err("refused").message.clone();
    assert_eq!(code_of(r), code::REFUSED);
    assert!(e.contains("Git checkout"), "{e}");
    assert!(!inside.exists(), "nothing written");
}

#[test]
fn listen_names_what_the_game_cannot_play() {
    let t = Temp::new("stage-listen");
    let mut app = app(&t);
    let mut api = Api::new();
    for params in [json!({"tag": r"snd!:objects\test\blaster"}), json!({"cue": "pogo/spring", "at": [5]})] {
        let r = api.call(&mut app, m::STAGE_LISTEN, params);
        let e = r.as_ref().expect_err("refused").message.clone();
        assert_eq!(code_of(r), code::REFUSED);
        assert!(e.contains("sound tag"), "{e}");
    }
    let r = api.call(&mut app, m::STAGE_LISTEN, json!({"cue": "nope/none"}));
    let e = r.as_ref().expect_err("invalid").message.clone();
    assert_eq!(code_of(r), code::INVALID_PARAMS);
    assert!(e.contains("pogo/spring"), "{e}");
    // A known cue with no own game names stage.open.
    let r = api.call(&mut app, m::STAGE_LISTEN, json!({"cue": "pogo/spring"}));
    let e = r.as_ref().expect_err("refused").message.clone();
    assert_eq!(code_of(r), code::REFUSED);
    assert!(e.contains("stage.open"), "{e}");
}

#[test]
fn run_checks_its_params_before_anything_else() {
    let t = Temp::new("stage-run-params");
    let mut app = app(&t);
    let mut api = Api::new();
    for params in [
        json!({"bays": ["attic"]}),
        json!({"bays": "flat"}),
        json!({"golden": "sometimes"}),
        json!({"content": [{"kit": "../up"}]}),
        json!({"content": 7}),
    ] {
        assert_eq!(
            code_of(api.call(&mut app, m::STAGE_RUN, params.clone())),
            code::INVALID_PARAMS,
            "{params}"
        );
    }
}

/// A kept last run of the Pogo with two shots under `dir`.
fn last_run(t: &Temp, key: &str) -> std::path::PathBuf {
    let dir = t.path("runs/1");
    std::fs::create_dir_all(&dir).unwrap();
    let mut shots = Vec::new();
    for name in ["flat-ground-retail", "flat-first-dynamic"] {
        let path = dir.join(format!("{name}.png"));
        crate::api::stage_checks::Picture::filled(4, 4, [9, 9, 9, 255]).write(&path).unwrap();
        shots.push(json!({"name": name, "path": path}));
    }
    let last = json!({
        "content": "pogo", "key": key, "tier": "fast", "dir": dir,
        "report": {"ok": false, "shots": shots, "checks": [
            {"name": "lit", "ok": false, "value": {"mean_luma": 0.0}, "bar": "mean luminance 0.08..0.92", "shot": "flat-ground-retail"},
            {"name": "golden", "ok": false, "advisory": true, "value": {}, "bar": "b"},
            {"name": "loud", "ok": true, "value": {}, "bar": "b"},
        ]},
    });
    let path = crate::api::stage_checks::last_run_path(&t.path("data"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, last.to_string()).unwrap();
    dir
}

#[test]
fn golden_keeps_the_last_runs_shots_under_its_key_and_tier_and_clears_them() {
    let t = Temp::new("stage-golden");
    let mut app = app(&t);
    let mut api = Api::new();
    // Nothing run yet.
    let r = api.call(&mut app, m::STAGE_GOLDEN, json!({"accept": true, "content": "pogo"}));
    assert_eq!(code_of(r), code::REFUSED);
    assert_eq!(
        code_of(api.call(&mut app, m::STAGE_GOLDEN, json!({"content": "pogo"}))),
        code::INVALID_PARAMS
    );
    assert_eq!(
        code_of(api.call(&mut app, m::STAGE_GOLDEN, json!({"accept": true, "clear": true, "content": "pogo"}))),
        code::INVALID_PARAMS
    );

    last_run(&t, "k1");
    // The last run is of other content.
    let r = api.call(&mut app, m::STAGE_GOLDEN, json!({"accept": true, "content": "hud"}));
    let e = r.as_ref().expect_err("refused").message.clone();
    assert_eq!(code_of(r), code::REFUSED);
    assert!(e.contains("pogo"), "{e}");

    let kept = call(&mut api, &mut app, m::STAGE_GOLDEN, json!({"accept": true, "content": [{"kit": "pogo"}]}));
    assert_eq!(kept["accepted"], 2);
    assert_eq!((kept["key"].as_str(), kept["tier"].as_str()), (Some("k1"), Some("fast")));
    let dir = crate::api::stage_checks::golden_dir(&t.path("data"), "pogo", "k1", "fast");
    assert_eq!(kept["dir"], json!(dir));
    assert!(dir.join("flat-ground-retail.png").is_file());
    assert!(dir.join("flat-first-dynamic.png").is_file());
    use crate::api::stage_checks::{Goldens, goldens};
    assert_eq!(goldens(&t.path("data"), "pogo", "k1", "fast"), Goldens::Here(dir.clone()));
    // Another key or tier does not compare them, and says so.
    for (key, tier) in [("k2", "fast"), ("k1", "clang")] {
        match goldens(&t.path("data"), "pogo", key, tier) {
            Goldens::Stale(why) => assert!(why.contains("k1/fast"), "{why}"),
            other => panic!("{key}/{tier}: {other:?}"),
        }
    }
    assert_eq!(goldens(&t.path("data"), "hud", "k1", "fast"), Goldens::None);

    let cleared = call(&mut api, &mut app, m::STAGE_GOLDEN, json!({"clear": true, "content": "pogo"}));
    assert_eq!(cleared["cleared"], true);
    assert!(!dir.exists());
    assert_eq!(goldens(&t.path("data"), "pogo", "k1", "fast"), Goldens::None);
    let again = call(&mut api, &mut app, m::STAGE_GOLDEN, json!({"clear": true, "content": "pogo"}));
    assert_eq!(again["cleared"], false);
}

#[test]
fn the_last_runs_failed_checks_are_findings_an_advisory_one_a_warning() {
    let t = Temp::new("stage-findings");
    last_run(&t, "k1");
    let text = std::fs::read_to_string(crate::api::stage_checks::last_run_path(&t.path("data"))).unwrap();
    let last: Value = serde_json::from_str(&text).unwrap();
    let found = crate::api::stage_checks::findings(&last, None);
    let codes: Vec<&str> = found.iter().map(|f| f.code.as_str()).collect();
    assert_eq!(codes, ["stage.lit", "stage.golden"]);
    assert_eq!(found[0].area, "stage");
    assert_eq!(found[0].severity, crate::api::checks::Severity::Error);
    assert_eq!(found[1].severity, crate::api::checks::Severity::Warning);
    assert_eq!(found[0].target, "pogo");
    assert!(found[0].message.contains("flat-ground-retail"), "{}", found[0].message);
    assert!(crate::api::stage_checks::findings(&last, Some("hud")).is_empty());
}

#[test]
fn act_refuses_by_name_what_is_wrong_before_any_game() {
    let t = Temp::new("stage-act");
    let mut app = app(&t);
    let mut api = Api::new();
    let mut code_for = |params: Value| code_of(api.call(&mut app, m::STAGE_ACT, params));
    assert_eq!(code_for(json!({})), code::INVALID_PARAMS);
    assert_eq!(code_for(json!({"action": "dance"})), code::INVALID_PARAMS);
    assert_eq!(code_for(json!({"action": "fire", "trigger": 900})), code::INVALID_PARAMS);
    assert_eq!(code_for(json!({"action": "device", "position": 2})), code::INVALID_PARAMS);
    assert_eq!(code_for(json!({"action": "time", "scale": 0.3})), code::INVALID_PARAMS);
    // Valid, but what the game lacks is refused with no game and no object.
    for a in [
        json!({"action": "device", "position": 1}),
        json!({"action": "function", "name": "open", "value": 1}),
        json!({"action": "seat", "seat": "driver"}),
        json!({"action": "drive", "throttle": 1, "steer": 0, "ticks": 30}),
    ] {
        let r = api.call(&mut app, m::STAGE_ACT, a.clone());
        let why = r.as_ref().expect_err("refused").message.clone();
        assert_eq!(code_of(r), code::REFUSED, "{a}");
        assert!(why.contains("no method"), "{why}");
    }
    // A clip with nothing standing says so, and says how to stand something.
    let r = api.call(&mut app, m::STAGE_ACT, json!({"action": "animation", "name": "idle"}));
    let why = r.as_ref().expect_err("refused").message.clone();
    assert_eq!(code_of(r), code::REFUSED);
    assert!(why.contains("tag.open"), "{why}");
    // With an object named but no game: the game is what is missing.
    let r = api.call(
        &mut app,
        m::STAGE_ACT,
        json!({"action": "animation", "name": "idle", "object": "scenery.e1230001"}),
    );
    let why = r.as_ref().expect_err("refused").message.clone();
    assert_eq!(code_of(r), code::REFUSED);
    assert!(why.contains("stage.open"), "{why}");
}

#[test]
fn camera_and_film_are_checked_before_the_game_is_asked() {
    let t = Temp::new("stage-camera");
    let mut app = app(&t);
    let mut api = Api::new();
    for bad in [
        json!({}),
        json!({"preset": "attic"}),
        json!({"preset": "front", "at": [0, 0, 1]}),
        json!({"at": [0, 0]}),
        json!({"at": [0, 0, 1], "fov": 400}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::STAGE_CAMERA, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    // A good camera with no own game: REFUSED naming stage.open.
    let r = api.call(&mut app, m::STAGE_CAMERA, json!({"preset": "orbit-2"}));
    let why = r.as_ref().expect_err("refused").message.clone();
    assert_eq!(code_of(r), code::REFUSED);
    assert!(why.contains("stage.open"), "{why}");

    let out = t.path("film").display().to_string();
    for bad in [
        json!({"frames": 0, "out": out}),
        json!({"frames": 65, "out": out}),
        json!({"frames": 3, "every": 0, "out": out}),
        json!({"frames": 3, "every": 601, "out": out}),
        json!({"frames": 3, "shots": ["ground"], "out": out}),
        json!({"frames": 3, "camera": {"preset": "attic"}, "out": out}),
        json!({"frames": 3, "camera": {"at": [0, 0, 1], "look": [0, 0, 1]}, "out": out}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::STAGE_SHOOT, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    let inside = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("film-shots");
    let r = api.call(&mut app, m::STAGE_SHOOT, json!({"frames": 3, "out": inside.display().to_string()}));
    assert_eq!(code_of(r), code::REFUSED);
    let r = api.call(&mut app, m::STAGE_SHOOT, json!({"frames": 3, "out": out}));
    let why = r.as_ref().expect_err("refused").message.clone();
    assert_eq!(code_of(r), code::REFUSED);
    assert!(why.contains("stage.open"), "{why}");
}
