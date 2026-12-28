//! The training page as a person works it. Its rounds are written by
//! `app::training::tests`: no game runs.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use dear_imgui_rs::Key;

use super::*;
use crate::app::training::Gate;
use crate::app::training::tests::{Fake, app as with, turns};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};

const TOOLS: &str = "tools-training>";
const PAGE: &str = "screen-training>";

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
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap_or_else(|e| panic!("{part}: {e}"));
    frames(h, app, 3);
}

/// `test` on the page, with what was asked of the rounds.
fn page(test: impl FnOnce(&mut Headless, &mut App, &Arc<Mutex<Vec<String>>>)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (fake, log) = Fake::new();
    let mut app = with(dir.path(), fake);
    app.dispatch(Action::Go(crate::app::shell::Dest::Key("training".into())));
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app, &log);
}

/// The run played to its end, on a clock of its own.
fn play_out(app: &mut App) {
    app.training.gate = Gate::Free;
    turns(app, Instant::now(), 90);
    assert_eq!(app.training.state, State::Done, "{:?}", app.training.state);
}

#[test]
fn opening_the_page_plays_nothing() {
    page(|h, app, log| {
        for part in ["win:screen-training", "win:pane-training-runs", "win:pane-training-setup", "win:pane-training-compare"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        frames(h, app, 30);
        assert_eq!(app.training.state, State::Idle);
        assert!(log.lock().unwrap().is_empty(), "no round is asked for");
        assert!(h.scene.find(&format!("{PAGE}##training-plot")).is_err(), "no plot of nothing");
    });
}

#[test]
fn a_first_run_opens_setups_map_picker_and_only_start_plays_rounds() {
    use crate::app::map_cards::Kind;
    page(|h, app, log| {
        app.set_map_lists_for_test(&[], &[]);
        app.training.form.maps.clear();
        frames(h, app, 4);
        assert!(h.scene.find("Open Games###training-none").is_ok());
        app.set_map_lists_for_test(&[("lockout", "Lockout", Some(Kind::Multiplayer))], &[]);
        frames(h, app, 4);
        press(h, app, "Choose maps…###training-none");
        assert!(h.scene.find("##training-maps-find").is_ok());
        press(h, app, "##training-map-lockout");
        key(h, app, Key::Escape);
        assert_eq!(app.training.form.maps, ["lockout"]);
        assert!(log.lock().unwrap().is_empty());
        press(h, app, "Start training###training-none");
        assert!(app.training.state.active());
    });
}

#[test]
fn the_comparison_sits_under_the_plot_and_leaves_numbers_full_height() {
    page(|h, app, _| {
        app.training_start().unwrap();
        play_out(app);
        frames(h, app, 4);
        let rect = |name| h.scene.find(name).unwrap().0;
        let plot = rect("screen-training>##training-plot");
        let compare = rect("win:pane-training-compare");
        let numbers = rect("win:pane-training-values");
        assert_eq!(plot[3] - plot[1], size::TRAINING_PLOT);
        assert_eq!(compare[3] - compare[1], size::TRAINING_MATCH);
        assert_eq!(numbers[2] - numbers[0], size::TRAINING_NUMBERS);
        assert!(plot[3] <= compare[1] && plot[0] >= compare[0] && plot[2] <= compare[2]);
        assert!(compare[2] <= numbers[0] && compare[1] < numbers[3]);
        assert!(rect("###training-did")[3] <= rect("###training-measures-won")[1]);
        assert!(rect("###training-second-player-value")[2] <= rect("###training-versus-play")[0]);
    });
}

#[test]
fn a_run_is_started_paused_and_gone_on_with() {
    page(|h, app, _| {
        press(h, app, &format!("{TOOLS}##training-go"));
        assert!(app.training.state.active(), "{:?}", app.training.state);
        press(h, app, &format!("{TOOLS}##training-go"));
        assert_eq!(app.training.state, State::Paused);
        press(h, app, &format!("{TOOLS}##training-go"));
        assert!(app.training.state.active());
        press(h, app, &format!("{TOOLS}##training-stop"));
        assert_eq!(app.training.state, State::Stopped);
        assert_eq!(app.training.runs().len(), 1, "it is in the list");
    });
}

#[test]
fn the_steps_are_gone_along_and_one_is_kept() {
    page(|h, app, _| {
        app.training_start().unwrap();
        play_out(app);
        frames(h, app, 3);
        assert!(h.scene.find(&format!("{PAGE}##training-plot")).is_ok());
        press(h, app, "###training-step-2");
        assert_eq!(app.training.step, Some(2));
        press(h, app, &format!("{PAGE}###training-measure-1"));
        app.dispatch(act(TrainingAction::Step(None)));
        app.frame.panes.edit("training").show("values", Place::Right);
        frames(h, app, 3);
        assert!(h.scene.items.iter().any(|i| i.label.contains("training-numbers")), "the step's numbers");

        press(h, app, &format!("{TOOLS}##training-save"));
        assert!(h.scene.find("pane-training-values>###training-save-ok").is_ok(), "Keep is inline in Numbers");
        assert_eq!(app.training.step, Some(3));
        assert!(app.training.models().is_empty(), "opening Name must not save");
        press(h, app, "###training-save-ok");
        assert_eq!(app.training.models().len(), 1);
        assert_eq!(app.training.models()[0].step, 3, "the newest step's");
        let row = format!("###training-model-{}", app.training.models()[0].id);
        assert!(h.scene.find(&row).is_ok());
        press(h, app, &format!("{TOOLS}##training-undo"));
        assert!(app.training.models().is_empty());
        assert!(h.scene.find(&row).is_err());
    });
}

#[test]
fn the_bot_picker_keeps_the_chosen_opponent_until_play() {
    page(|h, app, _| {
        app.training_start().unwrap();
        play_out(app);
        app.training_save(Some(1), "Copper").unwrap();
        app.training_save(Some(2), "Silver").unwrap();
        frames(h, app, 4);
        press(h, app, "###training-second-player-value");
        press(h, app, "###training-pick-0");
        press(h, app, "###training-choose-bot-ok");
        assert!(app.training.versus.is_none());
        assert!(h.scene.find("###training-choose-bot-ok").is_err());
        let easy = Player::of(Skill::Easy);
        assert!(h.scene.find(&format!("{}###training-second-player-value", easy.name)).is_ok());
        press(h, app, "###training-versus-play");
        assert_eq!(app.training.versus.as_ref().unwrap().b.name, easy.name);
    });
}

#[test]
fn changing_step_does_not_change_the_players_in_a_test() {
    page(|h, app, _| {
        app.training_start().unwrap();
        app.training.gate = Gate::Free;
        let now = turns(app, Instant::now(), 90);
        app.training_save(Some(1), "Copper").unwrap();
        frames(h, app, 4);
        press(h, app, "###training-step-2");
        press(h, app, &format!("{TOOLS}##training-compare"));
        assert!(app.training.versus.is_none());
        press(h, app, "###training-versus-play");
        let open = app.training.open.as_ref().unwrap();
        let v = app.training.versus.as_ref().unwrap();
        assert!(v.includes(&open.id, 2));
        assert_eq!(v.a.params, open.run.steps[1].params);
        assert_eq!(v.b.name, "Copper");
        press(h, app, "###training-step-3");
        app.training.gate = Gate::Free;
        turns(app, now, 60);
        frames(h, app, 4);
        assert_eq!(app.training.step, Some(3));
        assert_eq!(app.training.versus.as_ref().unwrap().state, State::Done);
        for id in ["Step 2###training-versus-0", "Copper###training-versus-1", "###training-trace-0"] {
            assert!(h.scene.find(id).is_ok(), "{id}");
        }
    });
}

#[test]
fn numbers_have_the_digits_their_range_needs() {
    let of = |key: &str, v: f64| number(sim_bench::clanker::move_of(key).unwrap(), v);
    assert_eq!(of("reaction", 12.0), "12");
    assert_eq!(of("error", 0.0345), "0.035");
    assert_eq!(of("caution", 0.5), "0.50");
    assert_eq!(measure("accuracy", 0.42), "42%");
    assert_eq!(measure("objective_ticks", 300.0), "10 s");
    assert_eq!(paid(0.5), "+0.50");
}

#[test]
fn a_player_is_found_among_those_listed() {
    let all = players(&Kept::default());
    assert_eq!(all.len(), 4);
    assert_eq!(place(&all, &Player::of(Skill::Heroic)), 2);
    let mut own = Player::of(Skill::Heroic);
    own.params.aggression = Some(0.9);
    assert_eq!(place(&all, &own), 4, "numbers of its own are none of them");
}

#[test]
fn each_view_has_its_own_panes_and_starts_nothing() {
    page(|h, app, log| {
        press(h, app, &format!("{TOOLS}###training-view-1"));
        assert_eq!(app.training.view, View::Playtest);
        assert!(h.scene.find("win:pane-training-matches").is_ok());
        assert!(h.scene.find("win:pane-training-runs").is_err(), "a run's panes are Training's");
        // Nothing to play without a level: the key says why.
        key(h, app, Key::P);
        assert!(!app.playtest.is_shown());

        press(h, app, &format!("{TOOLS}###training-view-2"));
        assert_eq!(app.training.view, View::Superbounce);
        assert!(h.scene.find("win:pane-training-spots").is_ok());
        assert!(h.scene.find(&format!("{PAGE}##sim-flight")).is_err(), "no flight yet");
        press(h, app, &format!("{TOOLS}###training-view-0"));
        assert!(h.scene.find("win:pane-training-runs").is_ok());
        assert_eq!(app.training.state, State::Idle);
        assert!(log.lock().unwrap().is_empty());
    });
}

#[test]
fn matches_that_were_played_are_read_on_the_page() {
    page(|h, app, _| {
        crate::app::playtest::tests::on_show(app);
        app.training.view = View::Playtest;
        frames(h, app, 3);
        assert!(h.scene.items.iter().any(|i| i.label.contains("playtest-failed-0")), "the failed one, with what is known of it");
        press(h, app, "###playtest-failed");
        assert!(!h.scene.items.iter().any(|i| i.label.contains("playtest-failed-0")), "folded away");
        assert!(h.scene.items.iter().any(|i| i.label.contains("playtest-played-slayer-s1")), "the one that was played");
    });
}

#[test]
fn a_flight_is_played_and_gone_along() {
    page(|h, app, _| {
        crate::app::simulation::said::tests::tried(&mut app.sim);
        // It goes by the clock on the wall: long enough that a slow machine
        // is not at its end before the second press.
        let flight = app.sim.highlight.as_mut().unwrap();
        let end = *flight.positions.last().unwrap();
        flight.positions.resize(3_000, end);
        app.training.view = View::Superbounce;
        frames(h, app, 3);
        assert!(h.scene.find("###sim-spot-7").is_ok(), "the spots are listed");
        press(h, app, &format!("{PAGE}##sim-flight"));
        assert!(app.sim.cursor > 0.0 && !app.sim.playing, "a press goes there and holds");
        press(h, app, &format!("{PAGE}##sim-play"));
        assert!(app.sim.playing);
        press(h, app, &format!("{PAGE}##sim-play"));
        assert!(!app.sim.playing);
    });
}
