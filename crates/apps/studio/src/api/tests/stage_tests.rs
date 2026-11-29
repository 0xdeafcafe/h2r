//! `stage.*` (docs/editor/agent-api-workspace.md, "The content stage"):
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
