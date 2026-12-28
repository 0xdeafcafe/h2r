//! `voice.teach.*` and `voice.samples` over invented lines and the fake
//! model: no disc, no network, no audio device.
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::super::voice_clone::test_setup;
use crate::App;
use crate::api::{Api, Reply};
use crate::app::voice_teach::How;
use crate::voice::clone::trained;
use crate::voice::sidecar::Backend;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-teach-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn test_app(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn fails(r: Reply) -> agent_proto::RpcError {
    match r {
        Ok(v) => panic!("expected an error, got {v}"),
        Err(e) => e,
    }
}

/// Asks for the state until it is as `want` says.
fn until(api: &mut Api, app: &mut App, want: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        // The window looks at the disk again once a second.
        app.voice_look_again("cortana");
        let s = call(api, app, m::VOICE_TEACH_STATE, json!({"voice": "cortana", "lines": true}));
        if want(&s) {
            return s;
        }
        assert!(Instant::now() < end, "{s}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

const LITTLE: How = How { again: false, steps: Some(3), min_minutes: Some(0.0), use_it: false };

#[test]
fn lines_with_no_words_are_left_out_and_a_tick_is_one_step_of_undo() {
    let t = Temp::new("lines");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, true);
    app.open_voice("cortana");
    app.voices.pane = crate::app::voices::Pane::Teach;
    let s = until(&mut api, &mut app, |s| s["ready"]["listened"] == 5);
    assert_eq!((s["ready"]["lines"].as_u64(), s["ready"]["of"].as_u64()), (Some(2), Some(5)), "{s}");
    assert_eq!(s["state"], "choosing");
    assert!(s["off"].as_str().unwrap().contains("It needs 10 minutes"), "{s}");
    let lines = s["lines"].as_array().unwrap();
    let on = lines.iter().find(|l| l["on"] == true).unwrap()["id"].clone();
    let shut = lines.iter().find(|l| l["on"] == false).unwrap();
    assert_eq!(shut["why"], "Nobody wrote down the words");

    // Nothing to learn from: it is not ticked, with why.
    let e = fails(api.call(&mut app, m::VOICE_TEACH_SET, json!({"voice": "cortana", "line": shut["id"], "on": true})));
    assert!(e.message.contains("nothing to learn from"), "{}", e.message);

    let s = call(&mut api, &mut app, m::VOICE_TEACH_SET, json!({"voice": "cortana", "line": on, "on": false}));
    assert_eq!(s["ready"]["lines"], 1);
    assert!(app.can_undo());
    app.dispatch(crate::app::Action::Undo);
    let s = call(&mut api, &mut app, m::VOICE_TEACH_STATE, json!({"voice": "cortana"}));
    assert_eq!(s["ready"]["lines"], 2);
    app.dispatch(crate::app::Action::Redo);
    let s = call(&mut api, &mut app, m::VOICE_TEACH_STATE, json!({"voice": "cortana"}));
    assert_eq!(s["ready"]["lines"], 1);

    // It is on the disk: another window reads the same.
    let mut other = test_app(&t);
    test_setup(&mut other, true, false);
    let s = call(&mut api, &mut other, m::VOICE_TEACH_STATE, json!({"voice": "cortana"}));
    assert_eq!(s["ready"]["lines"], 1);

    for bad in [json!({"steps": 7}), json!({"every": 9}), json!({"say": {"n": 4, "words": "No."}}), json!({"say": {"n": 1, "words": " "}}), json!({})] {
        let e = fails(api.call(&mut app, m::VOICE_TEACH_SET, bad));
        assert_eq!(e.code, code::INVALID_PARAMS, "{}", e.message);
    }
    let e = fails(api.call(&mut app, m::VOICE_TEACH_START, json!({"voice": "cortana"})));
    assert!(e.message.contains("needs 10"), "{}", e.message);
}

#[test]
fn a_voice_is_heard_along_the_way_and_the_point_that_is_picked_says_its_lines() {
    let t = Temp::new("whole");
    let mut app = test_app(&t);
    let mut api = Api::new();
    let fake = test_setup(&mut app, true, true);
    app.voice_teach_start("cortana", LITTLE).unwrap();
    let s = until(&mut api, &mut app, |s| s["state"] == "done");
    assert_eq!((s["step"].as_u64(), s["steps"].as_u64()), (Some(3), Some(3)), "{s}");
    let asked = &fake.calls_of("train")[0];
    assert!(asked["say"].as_str().unwrap().ends_with("say.txt") && asked["like"].as_str().unwrap().ends_with(".wav"), "{asked}");

    // Nobody picked one, so nothing speaks with it.
    let dir = t.0.join("data/voices/cortana");
    assert!(trained(&dir, Backend::F5).is_none());
    let r = call(&mut api, &mut app, m::VOICE_SAMPLES, json!({"voice": "cortana"}));
    let points = r["points"].as_array().unwrap();
    assert_eq!(points.iter().map(|p| (p["step"].as_u64().unwrap(), p["can_keep"].as_bool().unwrap())).collect::<Vec<_>>(), [(0, false), (3, true)]);
    assert_eq!(points[1]["takes"].as_array().unwrap().len(), 3);
    assert!(r["real"]["path"].as_str().unwrap().ends_with(".wav"), "{r}");
    call(&mut api, &mut app, m::VOICE_SAMPLES_PLAY, json!({"voice": "cortana", "step": 3, "n": 2}));
    let e = fails(api.call(&mut app, m::VOICE_TEACH_KEEP, json!({"voice": "cortana", "step": 0})));
    assert!(e.message.contains("nothing is learnt yet"), "{}", e.message);

    let s = call(&mut api, &mut app, m::VOICE_TEACH_KEEP, json!({"voice": "cortana"}));
    let kept = s["kept"].as_array().unwrap();
    assert_eq!((kept.len(), kept[0]["step"].as_u64(), kept[0]["in_use"].as_bool()), (1, Some(3), Some(true)), "{s}");
    let (_, weights) = trained(&dir, Backend::F5).expect("it is used");
    assert!(weights.starts_with(dir.join("model/kept")), "{}", weights.display());

    // The one in use is let go of when it is removed.
    let s = call(&mut api, &mut app, m::VOICE_TEACH_REMOVE, json!({"voice": "cortana", "kept": kept[0]["id"]}));
    assert!(s["kept"].as_array().unwrap().is_empty());
    assert!(trained(&dir, Backend::F5).is_none() && !weights.exists());
}

#[test]
fn a_teaching_that_is_stopped_goes_on_as_it_was_asked_for() {
    let t = Temp::new("stop");
    let mut app = test_app(&t);
    let mut api = Api::new();
    let fake = test_setup(&mut app, true, true);
    fake.hold.store(true, Ordering::SeqCst);
    app.voice_teach_start("cortana", LITTLE).unwrap();
    until(&mut api, &mut app, |s| s["state"] == "learning" && !fake.calls_of("train").is_empty());
    assert_eq!(call(&mut api, &mut app, m::VOICE_TEACH_STOP, json!({"voice": "cortana"}))["stopped"], true);
    let s = until(&mut api, &mut app, |s| s["state"] == "stopped");
    assert_eq!((&s["failed"], &s["off"]), (&Value::Null, &Value::Null), "{s}");
    assert_eq!(call(&mut api, &mut app, m::VOICE_TEACH_STOP, json!({"voice": "cortana"}))["stopped"], false);

    // What is ticked by now is for the next one: this one goes on the same.
    fake.stopped.store(false, Ordering::SeqCst);
    fake.hold.store(false, Ordering::SeqCst);
    call(&mut api, &mut app, m::VOICE_TEACH_SET, json!({"voice": "cortana", "steps": 900}));
    let r = call(&mut api, &mut app, m::VOICE_TEACH_START, json!({"voice": "cortana"}));
    assert_eq!(r["goes_on_from"], 0, "{r}");
    until(&mut api, &mut app, |s| s["state"] == "done");
    let asked = fake.calls_of("train");
    assert_eq!((asked.len(), &asked[0]), (2, &asked[1]));
}

#[test]
fn the_announcer_is_not_taught() {
    let t = Temp::new("announcer");
    let mut app = test_app(&t);
    let mut api = Api::new();
    test_setup(&mut app, true, false);
    let e = fails(api.call(&mut app, m::VOICE_TEACH_STATE, json!({"voice": "announcer"})));
    assert!(e.message.contains("another service"), "{}", e.message);
}
