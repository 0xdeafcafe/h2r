//! Studio Gate 1 as API calls: open a tool from the World, edit a string,
//! lose the game link and come back to the same scenario and draft, with
//! no lost edit, no false crash notice and no surprise relaunch; a Stop
//! stays stopped. And the safe start an agent answers with
//! `session.safe_start` (docs/apps/studio/frame.md, "The session and a
//! safe start"; docs/apps/studio/game-view.md).
#![cfg(unix)]

use std::time::{Duration, Instant};

use agent_proto::sim::SessionKind;

use super::*;
use crate::app::ToolKind;
use crate::play::Play;
use crate::play::pair::{Finder, Request};
use crate::play::testing::fake::{Game, until};

/// The one string the gate's map holds, in English.
const KEY: &str = "0x08000001";

/// The editor with the invented map open as `example` (one English string,
/// `KEY`), paired to a fake game of it that the finder lists, so a lost
/// link is retried. The World is live, as in the window: a map with no game
/// would boot one at rest.
fn paired(t: &Temp, tag: &str) -> (Game, App, Play) {
    let map = t.path("example.map");
    std::fs::write(&map, fixture::fixture_with_string(0x0800_0001, "Hello")).unwrap();
    let game = Game::start(tag, "example", SessionKind::Local);
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.dispatch(Action::OpenSource(map));
    assert_eq!(app.loaded_map(), Some("example"));
    let mut play = Play::new();
    let listed = game.path.clone();
    play.finder = Finder::with_scan(std::sync::Arc::new(move || {
        agent_proto::discover::scan_paths(std::slice::from_ref(&listed), Duration::from_secs(5), false)
    }));
    play.pair(&mut app, agent_proto::Endpoint::Unix(game.path.clone()));
    until(&mut play, &mut app, "the paired stream, its game listed", |p, a| {
        p.is_paired() && a.pairing.player().is_some() && !p.finder.running().is_empty()
    });
    app.pairing.live_world = true;
    (game, app, play)
}

/// A start of a game is queued: a relaunch.
fn relaunch(app: &App) -> bool {
    app.pairing.requests.iter().any(|r| {
        matches!(
            r,
            Request::StartAtRest | Request::StartOwn | Request::StartOwnForge | Request::StartWalkthrough | Request::StartMission(_) | Request::StartOwnVariant(_)
        )
    })
}

/// The window's frames until `done`, each checked for a relaunch (a start
/// is queued at the end of a frame and taken at the next).
fn frames_until(play: &mut Play, app: &mut App, what: &str, done: impl Fn(&Play, &App) -> bool) {
    let end = Instant::now() + Duration::from_secs(25);
    loop {
        play.update(app);
        assert!(!relaunch(app), "a start was queued while waiting for {what}: {:?}", app.pairing.requests);
        if done(play, app) {
            return;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// No line of the log says the game crashed or exited.
fn no_crash_notice(api: &mut Api, app: &mut App) {
    let log = call(api, app, m::LOG, json!({"last": 500}));
    for line in log.as_array().unwrap() {
        let text = line["text"].as_str().unwrap().to_lowercase();
        assert!(
            !["crash", "exited", "stopped by signal"].iter().any(|w| text.contains(w)),
            "a crash notice: {line}"
        );
    }
}

/// What a return must keep: the scenario, the tool, the chain and the tabs.
fn place(app: &App) -> Value {
    let s = app.restore_snapshot();
    json!([s["source"], s["map"], s["tool"], s["level_tabs"], s["home"], s["chain"]])
}

#[test]
fn gate1_a_lost_link_comes_back_to_the_same_scenario_and_draft() {
    let t = Temp::new("gate1-link");
    let (_game, mut app, mut play) = paired(&t, "gate1-link");
    let mut api = Api::new();

    // A tool opened from the World: the Text tool joins the chain.
    call(&mut api, &mut app, m::SHELL_MENU, json!({"item": "text"}));
    let chain = app.restore_snapshot()["chain"].clone();
    assert!(
        chain["links"].as_array().unwrap().iter().any(|l| l["address"] == "text:Text"),
        "{chain}"
    );

    // A string edited, staged as a draft: nothing written.
    let staged = call(
        &mut api,
        &mut app,
        m::STRINGS_SET,
        json!({"id": KEY, "language": "en", "text": "Hello, Gate 1", "stage": true}),
    );
    assert_eq!(staged["staged"], true, "{staged}");
    assert_eq!(staged["drafts"], 1);
    let drafts = call(&mut api, &mut app, m::STRINGS_DRAFT_LIST, json!({}));
    assert_eq!(drafts["count"], 1);

    play.update(&mut app);
    let tabs = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
    let before = place(&app);

    // The link drops; the game runs on.
    let reply = call(&mut api, &mut app, m::GAME_DEBUG_DROP_LINK, Value::Null);
    assert_eq!(reply["requested"], true);
    play.update(&mut app);
    assert!(!relaunch(&app), "{:?}", app.pairing.requests);
    let status = call(&mut api, &mut app, m::GAME_STATUS, Value::Null);
    assert_eq!(status["world"]["phase"], "reconnecting", "{status}");
    assert!(status["exited"].is_null(), "{status}");
    assert_eq!(status["launched"]["state"], "none");
    assert_eq!(play.toasts(Instant::now()).count(), 0);
    no_crash_notice(&mut api, &mut app);
    // The tabs are as they were, and reading them changes nothing.
    let snapshot = app.restore_snapshot();
    assert_eq!(call(&mut api, &mut app, m::SHELL_TABS, Value::Null), tabs);
    assert_eq!(app.restore_snapshot(), snapshot, "shell.tabs changed the app");
    assert_eq!(place(&app), before);
    assert_eq!(call(&mut api, &mut app, m::STRINGS_DRAFT_LIST, json!({}))["count"], 1);

    // Studio reconnects to the same game, with no start of its own.
    frames_until(&mut play, &mut app, "the link to come back", |p, _| p.is_paired());
    for _ in 0..10 {
        frames_until(&mut play, &mut app, "a settled frame", |_, _| true);
    }
    let status = call(&mut api, &mut app, m::GAME_STATUS, Value::Null);
    assert_ne!(status["world"]["phase"], "reconnecting", "{status}");
    assert!(status["exited"].is_null(), "{status}");
    assert_eq!(status["launched"]["state"], "none");
    assert_eq!(play.toasts(Instant::now()).count(), 0);
    no_crash_notice(&mut api, &mut app);

    // The same scenario, tool, chain and tabs, and the draft kept.
    assert_eq!(app.loaded_map(), Some("example"));
    assert_eq!(place(&app), before);
    assert_eq!(call(&mut api, &mut app, m::SHELL_TABS, Value::Null), tabs);
    let drafts = call(&mut api, &mut app, m::STRINGS_DRAFT_LIST, json!({"map": "example"}));
    assert_eq!(drafts["count"], 1, "{drafts}");
    assert_eq!(drafts["drafts"][0]["text"], "Hello, Gate 1");
    assert_eq!(drafts["drafts"][0]["id"], KEY);

    // The draft saves: its line is written and the draft spent.
    let saved = call(&mut api, &mut app, m::STRINGS_DRAFT_SAVE, json!({"map": "example"}));
    assert_eq!(saved["failed"], json!([]), "{saved}");
    assert_eq!(saved["remaining"], 0);
    let line = &saved["saved"][0];
    assert_eq!((line["id"].as_str(), line["text"].as_str()), (Some(KEY), Some("Hello, Gate 1")));
    assert_eq!(line["changed"], true);
    assert_eq!(call(&mut api, &mut app, m::STRINGS_DRAFT_LIST, json!({}))["count"], 0);
    // Written once: the same text again changes nothing.
    let again = call(&mut api, &mut app, m::STRINGS_SET, json!({"id": KEY, "language": "en", "text": "Hello, Gate 1"}));
    assert_eq!(again["changed"], false, "{again}");
}

#[test]
fn gate1_a_stopped_world_stays_stopped_and_keeps_the_draft() {
    let t = Temp::new("gate1-stop");
    let (_game, mut app, mut play) = paired(&t, "gate1-stop");
    let mut api = Api::new();
    call(
        &mut api,
        &mut app,
        m::STRINGS_SET,
        json!({"id": KEY, "language": "en", "text": "Kept", "stage": true}),
    );
    play.update(&mut app);
    let before = place(&app);

    // The status screen's Stop: the link ends and nothing starts again,
    // however many frames pass, though the game is still listed.
    play.stop_world(&mut app);
    for _ in 0..50 {
        frames_until(&mut play, &mut app, "a stopped frame", |_, _| true);
    }
    assert!(!play.is_paired(), "a stopped World does not reconnect");
    assert!(!play.finder.running().is_empty(), "the game still runs");
    let status = call(&mut api, &mut app, m::GAME_STATUS, Value::Null);
    assert_eq!(status["world"]["phase"], "stopped", "{status}");
    assert!(status["exited"].is_null(), "{status}");
    assert_eq!(status["launched"]["state"], "none");
    no_crash_notice(&mut api, &mut app);
    assert_eq!(app.loaded_map(), Some("example"));
    assert_eq!(place(&app), before);
    let drafts = call(&mut api, &mut app, m::STRINGS_DRAFT_LIST, json!({}));
    assert_eq!(drafts["drafts"][0]["text"], "Kept", "{drafts}");
}

#[test]
fn session_safe_start_restores_or_keeps_the_defaults_and_needs_an_offer() {
    let t = Temp::new("gate1-safe-start");
    let data = t.path("data");
    let marker = data.join("studio").join("running.marker");
    // The session a crashed run left: the HUD tool.
    let mut left = App::new();
    left.set_data_root(data.clone());
    left.dispatch(Action::SetTool(ToolKind::Hud));
    left.save_session_snapshot().unwrap();
    // A start after a run that did not end: the offer, the session held.
    let start = || {
        std::fs::write(&marker, "not a process").unwrap();
        let mut app = App::new();
        app.set_data_root(data.clone());
        app.begin_run(true);
        app.load_session_snapshot();
        app
    };
    let mut api = Api::new();

    // No offer: status says null and the method is refused.
    let mut clean = App::new();
    clean.set_data_root(t.path("clean"));
    assert!(call(&mut api, &mut clean, m::STATUS, Value::Null)["safe_start"].is_null());
    assert_eq!(code_of(api.call(&mut clean, m::SESSION_SAFE_START, json!({"choice": "safe"}))), code::REFUSED);

    // Restore: the held session applies.
    let mut crashed = start();
    assert_eq!(call(&mut api, &mut crashed, m::STATUS, Value::Null)["safe_start"], json!({"held": true}));
    assert_ne!(crashed.tool, ToolKind::Hud, "held back until asked");
    for bad in [json!({}), json!({"choice": "later"}), json!({"choice": true})] {
        assert_eq!(code_of(api.call(&mut crashed, m::SESSION_SAFE_START, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    assert!(crashed.frame.safe_start.is_some(), "a bad call answers nothing");
    let r = call(&mut api, &mut crashed, m::SESSION_SAFE_START, json!({"choice": "restore"}));
    assert_eq!(r["choice"], "restore");
    assert_eq!(r["restored"], true);
    assert_eq!(r["tool"], tool_name(ToolKind::Hud));
    assert_eq!(crashed.tool, ToolKind::Hud);
    assert!(call(&mut api, &mut crashed, m::STATUS, Value::Null)["safe_start"].is_null());
    assert_eq!(
        code_of(api.call(&mut crashed, m::SESSION_SAFE_START, json!({"choice": "safe"}))),
        code::REFUSED,
        "answered once"
    );
    crashed.end_run();

    // Safe: the defaults stay, Home shows, and the next save writes them.
    let mut safe = start();
    let r = call(&mut api, &mut safe, m::SESSION_SAFE_START, json!({"choice": "safe"}));
    assert_eq!((r["choice"].as_str(), r["restored"].as_bool(), r["home"].as_bool()), (Some("safe"), Some(false), Some(true)));
    assert_ne!(safe.tool, ToolKind::Hud);
    assert!(call(&mut api, &mut safe, m::STATUS, Value::Null)["safe_start"].is_null());
    safe.save_session_snapshot().unwrap();
    let written: Value = serde_json::from_slice(&std::fs::read(data.join("studio").join("session.json")).unwrap()).unwrap();
    assert_ne!(written["tool"], ToolKind::Hud.title());
    safe.end_run();
}

#[test]
fn home_reports_the_actions_shown_for_current_problems() {
    let t = Temp::new("home-attention");
    let mut api = Api::new();
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    assert_eq!(call(&mut api, &mut app, m::GET_STARTED_READ, json!({}))["attention"], json!([]));
    crate::app::home_attention::failed_import_fixture(&mut app);
    let read = call(&mut api, &mut app, m::GET_STARTED_READ, json!({}));
    assert_eq!(read["attention"], json!([{
        "message": "Halo 3 disc: 3 maps could not be converted",
        "action": "Show it",
    }]));
    assert!(app.home_front(), "reading the repairs opens no page");
}

#[test]
fn home_lists_what_was_open_opens_it_again_and_takes_it_off() {
    let t = Temp::new("gate1-work");
    let mut api = Api::new();
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let map = t.path("textured.map");
    std::fs::write(&map, scenario_edit::fixture::fixture_with_textured_level()).unwrap();
    app.dispatch(Action::OpenSource(map));
    app.wait_loads();
    app.note_work_now();
    app.dispatch(Action::CloseDoc(crate::app::Doc::Map));

    let work = call(&mut api, &mut app, m::GET_STARTED_READ, json!({}))["work"].clone();
    let id = work[0]["id"].as_str().unwrap().to_owned();
    assert_eq!((work.as_array().unwrap().len(), &work[0]["kind"]), (1, &json!("level")));
    call(&mut api, &mut app, m::GET_STARTED_OPEN, json!({"id": id}));
    app.wait_loads();
    assert!(app.loaded_map().is_some());

    call(&mut api, &mut app, m::GET_STARTED_FORGET, json!({"id": id}));
    assert_eq!(call(&mut api, &mut app, m::GET_STARTED_READ, json!({}))["work"], json!([]));
    assert_eq!(code_of(api.call(&mut app, m::GET_STARTED_OPEN, json!({"id": id}))), code::REFUSED);
}

#[test]
fn home_reads_the_held_session_and_continues_it_only_when_it_checks_out() {
    let t = Temp::new("gate1-get-started");
    let mut api = Api::new();

    // An empty install: Home shows, nothing is held, Continue is refused.
    let mut empty = App::new();
    empty.set_data_root(t.path("empty"));
    empty.load_session_snapshot();
    let r = call(&mut api, &mut empty, m::GET_STARTED_READ, json!({}));
    assert_eq!(r["home"], true);
    assert!(r["continue"].is_null(), "{r}");
    assert_eq!(code_of(api.call(&mut empty, m::GET_STARTED_CONTINUE, json!({}))), code::REFUSED);

    // A session whose source is gone: the read names the blocker, Continue is refused.
    let data = t.path("gone");
    std::fs::create_dir_all(data.join("studio")).unwrap();
    let session = json!({"tool": ToolKind::Hud.title(), "source": t.path("gone.iso").display().to_string()});
    std::fs::write(data.join("studio").join("session.json"), session.to_string()).unwrap();
    let mut gone = App::new();
    gone.set_data_root(data);
    gone.load_session_snapshot();
    let r = call(&mut api, &mut gone, m::GET_STARTED_READ, json!({}));
    assert_eq!(r["continue"]["ok"], false, "{r}");
    assert!(r["continue"]["blockers"][0].as_str().unwrap().contains("gone.iso"));
    assert_eq!(code_of(api.call(&mut gone, m::GET_STARTED_CONTINUE, json!({}))), code::REFUSED);
    assert_ne!(gone.tool, ToolKind::Hud);

    // A session that checks out: read, then Continue applies it.
    let data = t.path("kept");
    let mut left = App::new();
    left.set_data_root(data.clone());
    left.dispatch(Action::SetTool(ToolKind::Hud));
    left.save_session_snapshot().unwrap();
    let mut kept = App::new();
    kept.set_data_root(data);
    kept.load_session_snapshot();
    let r = call(&mut api, &mut kept, m::GET_STARTED_READ, json!({}));
    assert_eq!(r["continue"]["ok"], true, "{r}");
    assert_eq!(r["continue"]["tool"], ToolKind::Hud.title());
    let r = call(&mut api, &mut kept, m::GET_STARTED_CONTINUE, json!({}));
    assert_eq!(r["tool"], tool_name(ToolKind::Hud));
    assert!(call(&mut api, &mut kept, m::GET_STARTED_READ, json!({}))["continue"].is_null());
}

#[test]
fn a_string_written_by_a_call_is_a_step_undo_takes_back() {
    let t = Temp::new("string-undo");
    let map = t.path("example.map");
    std::fs::write(&map, fixture::fixture_with_string(0x0800_0001, "Hello")).unwrap();
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.dispatch(Action::OpenSource(map));
    let mut api = Api::new();
    let write = |api: &mut Api, app: &mut App, text: &str| call(api, app, m::STRINGS_SET, json!({"id": KEY, "language": "en", "text": text}));
    let drafts = |api: &mut Api, app: &mut App| call(api, app, m::STRINGS_DRAFT_LIST, json!({}));
    assert_eq!(write(&mut api, &mut app, "Hunter")["changed"], true);
    assert_eq!(write(&mut api, &mut app, "Seeker")["changed"], true);

    // Each write is a step, with the level in front too.
    let undone = call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "strings"}));
    assert_eq!((&undone["done"], &undone["can_redo"]), (&json!(true), &json!(true)), "{undone}");
    assert_eq!(drafts(&mut api, &mut app)["drafts"][0]["text"], "Hunter");
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "strings"}));
    assert_eq!(drafts(&mut api, &mut app)["drafts"][0]["text"], "Hello");
    call(&mut api, &mut app, m::STRINGS_DRAFT_SAVE, json!({"all": true}));
    assert_eq!(drafts(&mut api, &mut app)["drafts"], json!([]), "the former words are saved");
}
