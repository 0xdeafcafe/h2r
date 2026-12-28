//! The Profiler as a person works it, on frames the tests hand it: no game
//! runs.

use perf_recording::costs::Kind;
use serde_json::{Value, json};

use super::*;
use crate::app::Action;
use crate::app::profiler::Said;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};

const TOOLS: &str = "tools-profiler>";
const PAGE: &str = "screen-profiler>";

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap();
    frames(h, app, 3);
}

/// 60 frames of 8 ms with a hitch at the 40th, whose tick made a call that
/// was given an object.
fn window() -> Said {
    let sim = json!({"ticks": 1, "tick_ms": 3.0, "rows": [{"name": "ai", "calls": 1, "ms": 2.0}],
        "callouts": [{"name": "havok_agent_collide", "calls": 4, "ms": 1.0, "max_ms": 0.7, "slowest": {"object_a": "0xe3d00161", "arg0": "0x1"}}]});
    let spikes: Vec<Value> = (1..=60)
        .map(|n| {
            let ms = if n == 40 { 60.0 } else { 8.0 };
            json!({"present": n, "ms": ms, "busy_ms": ms - 1.0, "map": "coagulation", "phases": {"cpu": ms - 3.0, "encode": 2.0, "gpu-wait": 1.0}, "counts": {"draws": 900}, "sim": sim})
        })
        .collect();
    Said::Frames(json!({"frames": 60, "spikes": spikes}))
}

/// `test` on the page.
fn page(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    app.dispatch(Action::Go(crate::app::shell::Dest::Key("profiler".into())));
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

/// The same with frames in the strip and the keyboard in the document.
pub(super) fn filled(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    page(name, |h, app| {
        app.profiler.take(window());
        frames(h, app, 3);
        press(h, app, "pane-profiler-costs>###profiler-kind-0");
        test(h, app);
    });
}

#[test]
fn with_no_game_it_says_what_to_do() {
    page("profiler-none", |h, app| {
        for part in ["win:screen-profiler", "win:pane-profiler-recordings", "win:pane-profiler-frame"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        assert!(h.scene.find(&format!("{PAGE}###profiler-no-game")).is_ok(), "a recording opens without a game");
        assert!(h.scene.find(&format!("{PAGE}##profiler-frames")).is_err(), "no strip of nothing");
        press(h, app, "pane-profiler-frame>###frame-target-120");
        assert_eq!(app.profiler.line, Line::OneTwenty);
        app.profiler.take(window());
        frames(h, app, 3);
        assert!(h.scene.find("###frame-target-120").is_err());
        assert!(h.scene.find("###frame-hitch-40").is_ok());
    });
}

#[test]
fn live_readings_sit_below_recordings_and_fold_away() {
    filled("profiler-beside", |h, app| {
        app.profiler.beside = vec![crate::app::profiler::Process {
            name: "Studio", does: "This window", frame_ms: Some(12.0), fps: Some(60.0),
            cpu: Some(24.0), bytes: Some(320_000_000),
        }];
        frames(h, app, 3);
        let live = h.scene.find("###recording-live").unwrap().0;
        let process = h.scene.find("###beside-process-Studio").unwrap().0;
        assert!(live[1] < process[1]);
        assert!(h.scene.find("###profiler-fact-beside-fps").is_ok());
        press(h, app, "pane-profiler-recordings>###profiler-beside");
        assert!(h.scene.find("###beside-process-Studio").is_err());
        assert!(h.scene.find("###recording-live").is_ok());
    });
}

#[test]
fn the_keys_pick_a_frame_go_from_hitch_to_hitch_and_let_go() {
    filled("profiler-keys", |h, app| {
        assert!(h.scene.find(&format!("{PAGE}##profiler-frames")).is_ok());
        key(h, app, Key::LeftArrow);
        assert_eq!(app.profiler.picked, Some(60), "the newest first");
        assert!(app.profiler.held(), "a frame looked at does not run away");
        key(h, app, Key::LeftArrow);
        assert_eq!(app.profiler.picked, Some(59));
        key(h, app, Key::Home);
        assert_eq!(app.profiler.picked, Some(1));
        key(h, app, Key::Period);
        assert_eq!(app.profiler.picked, Some(40), "the hitch");
        assert!(h.scene.find("pane-profiler-frame>###profiler-part-call-havok_agent_collide").is_ok(), "what ran in it");
        assert!(h.scene.find("pane-profiler-frame>##profiler-part-call-havok_agent_collide-trail").is_ok(), "and where it leads");
        key(h, app, Key::Escape);
        assert_eq!(app.profiler.picked, None);
    });
}

#[test]
fn the_views_the_lists_and_the_line_have_keys() {
    filled("profiler-views", |h, app| {
        key(h, app, Key::C);
        assert_eq!(app.profiler.list(), Kind::System);
        key(h, app, Key::L);
        assert_eq!(app.profiler.line, Line::OneTwenty);
        key(h, app, Key::Key2);
        assert_eq!(app.profiler.view, View::Drawing);
        assert!(h.scene.find("win:pane-profiler-costs").is_err());
        assert!(h.scene.find(&format!("{PAGE}##profiler-frames")).is_err());
        key(h, app, Key::Key3);
        assert_eq!(app.profiler.view, View::Memory);
        press(h, app, &format!("{TOOLS}###profiler-view-0"));
        assert_eq!(app.profiler.view, View::Frames);
        assert!(h.scene.find("win:pane-profiler-costs").is_ok());
        press(h, app, "pane-profiler-costs>###profiler-kind-3");
        assert_eq!(app.profiler.list(), Kind::Call);
        assert!(h.scene.find("pane-profiler-costs>###profiler-cost-havok_agent_collide-Call").is_ok());
    });
}

#[test]
fn frames_are_kept_marked_good_and_held_against() {
    filled("profiler-keep", |h, app| {
        press(h, app, &format!("{TOOLS}##profiler-keep"));
        let Shown::Kept(id) = app.profiler.shown.clone() else { panic!("what was kept is shown") };
        assert_eq!(app.profiler.files.entry(&id).unwrap().head.name, "coagulation");
        assert!(h.scene.find(&format!("###recording-{id}")).is_ok());
        press(h, app, &format!("{TOOLS}##profiler-good"));
        assert!(app.profiler.files.is_good(&id));
        key(h, app, Key::Escape);
        assert_eq!(app.profiler.shown, Shown::Live);
        assert_eq!(app.profiler.against_id(), Some(id), "the strip is held against it");
        assert!(app.profiler.told().was.is_some());
        assert!(h.scene.find("win:pane-profiler-costs").is_ok());
        key(h, app, Key::A);
        assert_eq!(app.profiler.against_id(), None);
        press(h, app, &format!("{TOOLS}##profiler-hold"));
        assert!(app.profiler.held());
        key(h, app, Key::H);
        assert!(!app.profiler.held());
    });
}
