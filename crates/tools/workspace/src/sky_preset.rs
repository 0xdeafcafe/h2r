//! The `sky-preset` builder: a 3D sky preset
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "Presets").
//!
//! A `sky-preset` item adds no tag and changes no map. Its source must be a
//! `*.skyp.yaml` that reads as a [`sky_light::preset::SkyPreset`] (every key
//! known by name, the bodies and the atmosphere in range); the game and
//! Studio resolve the item that takes a map into the 3D sky's bodies.
use ::sky_light::preset::{SUFFIX, SkyPreset};

use crate::build::{Cx, Failure};
use crate::builders::Job;

fn read(job: &Job<'_>) -> Result<SkyPreset, Failure> {
    if job.item.tag.is_some() {
        return Err("a sky-preset item adds no tag: drop `tag`".into());
    }
    if let Some(source) = job.item.source.as_deref()
        && !source.ends_with(SUFFIX)
    {
        return Err(Failure::from(format!("a sky-preset item's source is a `*{SUFFIX}` document, not {source:?}")));
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    SkyPreset::parse(text).map_err(Failure::from)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map: the game reads the doc. The source is read
/// again so a build stops on a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}
