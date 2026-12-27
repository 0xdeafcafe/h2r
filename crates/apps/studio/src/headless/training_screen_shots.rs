//! Bots and training (docs/apps/studio/design/training.md) as pictures: the
//! page before a run, and a run of written rounds with a step looked at.
//! One PNG each in `<temp>/studio-frame-shots/` (`training-*.png`).
use std::time::Instant;

use super::*;
use crate::app::training::tests::{Fake, app as with, turns};
use crate::app::training::{Gate, State, TrainingAction, act};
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
    app.training.form.tries = 5;
    app.dispatch(Action::OpenPage("training".into()));
    h.frames(&mut app, 4).unwrap();
    assert!(h.scene.find("win:screen-training").is_ok());
    shot(&mut h, &mut app, "empty");

    app.training_start().unwrap();
    app.training.gate = Gate::Free;
    turns(&mut app, Instant::now(), 600);
    assert_eq!(app.training.state, State::Done);
    app.training_save(Some(12), "Rusty").unwrap();
    app.dispatch(act(TrainingAction::Step(Some(20))));
    h.frames(&mut app, 3).unwrap();
    shot(&mut h, &mut app, "run");
}
