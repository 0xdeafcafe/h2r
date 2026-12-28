//! Bots and training (docs/apps/studio/design/training.md) as pictures: the
//! page before a run, and a run of written rounds with a step looked at.
//! One PNG each in `<temp>/studio-frame-shots/` (`training-*.png`).
use std::time::Instant;

use super::*;
use crate::app::training::tests::{Fake, app as with, turns};
use crate::app::training::{Gate, State, TrainingAction, View, act};
use crate::app::{Action, App};

fn shot(h: &mut Headless, app: &mut App, name: &str) {
    let dir = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&dir);
    h.screenshot(app, 4, &dir.join(format!("training-{name}.png"))).unwrap();
}

#[test]
fn a_clanker_is_trained_on_its_page() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (fake, _) = Fake::new();
    let mut app = with(dir.path(), fake);
    app.training.form.steps = 24;
    app.training.form.tries = 6;
    app.training.form.rounds = 12;
    app.dispatch(Action::Go(crate::app::shell::Dest::Key("training".into())));
    h.frames(&mut app, 4).unwrap();
    assert!(h.scene.find("win:screen-training").is_ok());
    shot(&mut h, &mut app, "empty");

    app.training_start().unwrap();
    app.training.gate = Gate::Free;
    let now = turns(&mut app, Instant::now(), 600);
    assert_eq!(app.training.state, State::Done);
    let kept = app.training_save(Some(12), "Copper").unwrap();
    app.dispatch(act(TrainingAction::Step(Some(20))));
    app.training_versus(["step:20".into(), kept], 12).unwrap();
    turns(&mut app, now, 12);
    assert_eq!(app.training.versus.as_ref().unwrap().state, State::Done);
    h.frames(&mut app, 3).unwrap();
    shot(&mut h, &mut app, "run");
}

/// The page's other two views, and the World's Playtest pane over the marks
/// of the same matches.
#[test]
fn the_level_is_played_and_its_spots_are_tried() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = crate::play::testing::Temp::new("training-views");
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    app.dispatch(Action::OpenSource(dir.map("example")));
    h.frames(&mut app, 4).unwrap();
    crate::app::playtest::tests::on_show(&mut app);
    crate::app::simulation::said::tests::tried(&mut app.sim);
    app.choose_level_tab(crate::app::level_tab::LevelTab::Playtest);
    h.frames(&mut app, 4).unwrap();
    assert!(h.scene.find("win:pane-world-playtest").is_ok());
    shot(&mut h, &mut app, "world-playtest");

    app.dispatch(Action::Go(crate::app::shell::Dest::Key("training".into())));
    for (view, name) in [(View::Playtest, "playtest"), (View::Superbounce, "superbounce")] {
        app.training.view = view;
        h.frames(&mut app, 4).unwrap();
        shot(&mut h, &mut app, name);
    }
}
