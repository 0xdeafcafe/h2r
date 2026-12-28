//! The level's own contrast and strength of colour
//! ([`EnvDoc::grade`](super::EnvDoc)), on the renderer's `grade.*` params
//! while the level is given its look. A save keeps them with the environment.
use sky_light::grade::{Grade, NAMES};

use super::Sent;
use crate::app::App;
use crate::play::engine::Engine;

/// Tells the renderer `grade`, or takes back what it was told.
pub(super) fn put(e: &mut Engine, sent: &mut Sent, grade: Grade) {
    let told = || crate::play::local::hub().params().iter().any(|p| p.set && p.name == NAMES[0]);
    let values = if grade != Grade::default() {
        [grade.contrast, grade.colour].map(|v| Some(f64::from(v)))
    } else if told() {
        [None; NAMES.len()]
    } else {
        return;
    };
    for (name, value) in NAMES.into_iter().zip(values) {
        sent.param(e, name, value);
    }
}

/// Puts the draft's own in force.
pub(in crate::app) fn renew(app: &mut App) {
    let grade = app.pairing.environment.draft.grade;
    put(&mut app.pairing.engine, &mut Sent::default(), grade);
}
