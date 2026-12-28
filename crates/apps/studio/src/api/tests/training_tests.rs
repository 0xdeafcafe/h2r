//! `train.*` over rounds that are written down (`app::training::tests`): no
//! game is ever started here.

use std::time::Instant;

use super::*;
use crate::app::training::tests::{Fake, app as trained_app, form, turns};
use crate::app::training::{Dirs, Gate, State, Training};

/// What a `train.*` example meets: a run of one finished step, a clanker
/// saved from it, and the map its rounds were on, by name.
pub(super) fn example(name: &str, app: &mut App, t: &Temp) {
    let dirs = Dirs { runs: t.path("training"), models: t.path("models") };
    *app.training = Training::with(dirs, Box::new(Fake::new().0));
    app.training.form = form();
    // The level of the form is one of the disc's.
    app.maps.extend(app.training.form.maps.clone());
    if name == m::TRAIN_START {
        return;
    }
    app.training_start().unwrap();
    // A step is six turns.
    turns(app, Instant::now(), 7);
    app.training_save(None, "Rusty").unwrap();
    match name {
        m::TRAIN_PAUSE | m::TRAIN_STOP => {}
        _ => app.training_pause().unwrap(),
    }
    // Put away again, for the call that opens it.
    if name == m::TRAIN_OPEN {
        app.training.open = None;
        app.training.state = State::Idle;
    }
}

struct Bench {
    api: Api,
    app: App,
    _dir: tempfile::TempDir,
}

impl Bench {
    fn new() -> Bench {
        let dir = tempfile::tempdir().unwrap();
        Bench { api: Api::new(), app: trained_app(dir.path(), Fake::new().0), _dir: dir }
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        call(&mut self.api, &mut self.app, method, params)
    }

    fn refused(&mut self, method: &str, params: Value) -> String {
        self.api.call(&mut self.app, method, params).unwrap_err().message
    }
}

#[test]
fn a_training_is_set_up_started_paused_and_read_by_its_calls() {
    let mut b = Bench::new();
    let set = b.call(m::TRAIN_SETUP, json!({"game_type": "ctf", "rival": "itself", "rewards": {"kills": 0, "score": 2}, "moves": ["aggression"], "name": "Flags"}));
    assert_eq!(set["setup"]["game_type"], "ctf");
    assert_eq!((&set["setup"]["itself"], &set["setup"]["rewards"]["score"]), (&json!(true), &json!(2.0)));
    assert_eq!((&set["problems"], &set["rounds_a_step"]), (&json!([]), &json!(12)));
    assert!(set["choices"]["rewards"].as_array().unwrap().iter().any(|r| r["reward"] == "win"));
    assert_eq!(b.call(m::TRAIN_STATUS, json!({}))["state"], "idle", "setting it up starts nothing");
    // A call that is wrong in part sets nothing.
    b.refused(m::TRAIN_SETUP, json!({"minutes": 9, "rewards": {"style": 1}}));
    b.refused(m::TRAIN_SETUP, json!({"minutes": 9, "learner": "nobody"}));
    assert_eq!(b.app.training.form.minutes, form().minutes);

    let started = b.call(m::TRAIN_START, json!({}));
    assert_eq!((&started["state"], &started["name"]), (&json!("playing"), &json!("Flags")));
    assert!(b.refused(m::TRAIN_START, json!({})).contains("already"));
    turns(&mut b.app, Instant::now(), 7);
    let at = b.call(m::TRAIN_STATUS, json!({}));
    assert_eq!((&at["steps"], &at["step"], at["curve"].as_array().unwrap().len()), (&json!(1), &json!(2), 1));
    assert_eq!(at["rounds"]["of"], 12);
    assert_eq!(b.call(m::TRAIN_PAUSE, json!({}))["state"], "paused");
    let step = b.call(m::TRAIN_STEP, json!({"show": true}));
    assert_eq!((step["tries"].as_array().unwrap().len(), step["rounds"].as_array().unwrap().len()), (2, 4));
    assert_eq!(b.app.training.step, Some(1));
    b.refused(m::TRAIN_STEP, json!({"step": 8}));
    assert_eq!(b.call(m::TRAIN_STOP, json!({}))["state"], "stopped");
    assert_eq!(b.call(m::TRAIN_RUNS, json!({}))["runs"][0]["name"], "Flags");
}

#[test]
fn showing_a_step_reopens_test_match_under_the_plot_or_where_it_was_docked() {
    use crate::app::panes::Place;

    let mut b = Bench::new();
    b.call(m::TRAIN_START, json!({}));
    turns(&mut b.app, Instant::now(), 7);
    for place in [Place::Foot, Place::Left] {
        let panes = b.app.frame.panes.edit("training");
        panes.dock("compare", place, Place::Foot);
        panes.shut.insert("compare".into());
        panes.away.extend([place, Place::Right, Place::Below]);
        b.call(m::TRAIN_STEP, json!({}));
        assert!(!b.app.frame.panes.layout("training").shows("compare", Place::Foot));
        b.call(m::TRAIN_STEP, json!({"show": true}));
        let panes = b.app.frame.panes.layout("training");
        assert!(panes.shows("compare", Place::Foot));
        assert_eq!(panes.front[&place], "compare");
        assert!(panes.shows("values", Place::Right));
        assert_eq!(panes.front[&Place::Right], "values");
        assert!(panes.away.contains(&Place::Below));
    }
}

#[test]
fn a_hold_says_why_and_what_a_step_found_is_kept_and_compared() {
    let mut b = Bench::new();
    b.app.training.gate = Gate::Game("A game is running on this machine");
    b.call(m::TRAIN_START, json!({}));
    let now = turns(&mut b.app, Instant::now(), 1);
    let held = b.call(m::TRAIN_STATUS, json!({}));
    assert_eq!(held["state"], "held");
    assert!(held["why"].as_str().unwrap().contains("game"));
    b.app.training.gate = Gate::Free;
    let now = turns(&mut b.app, now, 80);
    assert_eq!(b.call(m::TRAIN_STATUS, json!({}))["state"], "done");

    let saved = b.call(m::TRAIN_SAVE, json!({"name": "Rusty", "step": 1}));
    assert_eq!(saved["clanker"], "clanker-rusty");
    assert_eq!(b.call(m::TRAIN_MODELS, json!({}))["clankers"][0]["step"], 1);
    assert_eq!(b.call(m::TRAIN_COMPARE, json!({}))["state"], "idle");
    let playing = b.call(m::TRAIN_COMPARE, json!({"a": "clanker-rusty", "b": "heroic", "rounds": 2}));
    assert_eq!((&playing["state"], &playing["a"]["name"]), (&json!("playing"), &json!("Rusty")));
    turns(&mut b.app, now, 4);
    let done = b.call(m::TRAIN_COMPARE, json!({}));
    assert_eq!((&done["state"], &done["done"]), (&json!("done"), &json!(4)));
    assert!(done["result"]["reward"].is_number());
    assert!(b.refused(m::TRAIN_COMPARE, json!({"stop": true})).contains("no two"));
    assert!(b.refused(m::TRAIN_PLAY, json!({"clanker": "clanker-rusty"})).contains("No game"));
}

#[test]
fn a_test_uses_the_step_update_and_freezes_the_original_match() {
    let mut b = Bench::new();
    b.call(m::TRAIN_START, json!({}));
    let play = json!({"a":"step:2","b":"easy","rounds":2});
    assert!(b.refused(m::TRAIN_COMPARE, play.clone()).contains("Pause"));
    let now = turns(&mut b.app, Instant::now(), 80);
    let at = b.call(m::TRAIN_STEP, json!({"step":2,"show":true}));
    b.call(m::TRAIN_SETUP, json!({"maps":["midship"],"seed":17}));
    let started = b.call(m::TRAIN_COMPARE, play.clone());
    assert_eq!(started["setup"]["learner"]["params"], at["params"]);
    assert_eq!(started["setup"]["maps"], json!(["lockout"]));
    assert_eq!(started["total"], 4);
    b.call(m::TRAIN_STEP, json!({"step":1,"show":true}));
    b.call(m::TRAIN_SETUP, json!({"minutes":8}));
    turns(&mut b.app, now, 8);
    let end = b.call(m::TRAIN_COMPARE, json!({}));
    assert_eq!(end["a"]["name"], "Step 2");
    assert_eq!(end["setup"], started["setup"]);
    assert_eq!(end["state"], "done");
    assert_eq!(b.call(m::TRAIN_COMPARE, play)["seeds"], started["seeds"]);
    b.call(m::TRAIN_UNDO, json!({}));
    assert_eq!(b.app.training.form.minutes, form().minutes);
    assert!(b.app.training.models().is_empty());
}

#[test]
fn a_round_is_watched_worked_and_closed() {
    let mut b = Bench::new();
    b.refused(m::TRAIN_WATCH, json!({"play": true}));
    b.call(m::TRAIN_START, json!({}));
    turns(&mut b.app, Instant::now(), 60);
    b.app.set_loaded_map("lockout");
    let w = &b.call(m::TRAIN_WATCH, json!({"step": 2, "at": 1, "speed": 2, "play": false}))["watching"];
    assert_eq!((&w["open"], &w["at"], &w["playing"]), (&json!(true), &json!(1.0), &json!(false)));
    assert_eq!(w["bots"].as_array().unwrap().len(), 2);
    let w = &b.call(m::TRAIN_WATCH, json!({"kill": "next"}))["watching"];
    assert_eq!(w["at"], 3.0);
    b.refused(m::TRAIN_WATCH, json!({"kill": "sideways"}));
    assert_eq!(b.call(m::TRAIN_WATCH, json!({"close": true}))["watching"], Value::Null);
}
