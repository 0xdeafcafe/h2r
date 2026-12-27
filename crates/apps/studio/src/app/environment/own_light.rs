//! The light the level's own sky gives its clouds and mist
//! ([`EnvDoc::own_light`](super::EnvDoc)), on the renderer's `own.*` params
//! while the sky is being made. A save keeps it with the environment.
use sky_light::own_light::{NAMES, OwnLight};

use super::Sent;
use crate::play::engine::Engine;

/// Tells the renderer `light`, or takes back what it was told.
pub(super) fn put(e: &mut Engine, sent: &mut Sent, light: Option<OwnLight>) {
    let told = || crate::play::local::hub().params().iter().any(|p| p.set && p.name == NAMES[0]);
    let values = match light {
        Some(light) => light.values().map(|v| Some(f64::from(v))),
        None if told() => [None; NAMES.len()],
        None => return,
    };
    for (name, value) in NAMES.into_iter().zip(values) {
        sent.param(e, name, value);
    }
}
