//! The `vr-tuning` builder: the numbers that tune the VR session
//! (docs/extensions/game/vr-head-look.md, "Tuning is content").
//!
//! A `vr-tuning` item adds no tag and changes no map. The source must read as
//! a [`frame_types::vr_tuning::VrTuning`] (every field known, by YAML path)
//! and pass its checks; the game installs it at a map load.
use frame_types::vr_tuning::VrTuning;

use crate::build::{Cx, Failure};
use crate::builders::Job;

fn read(job: &Job<'_>) -> Result<VrTuning, Failure> {
    if job.item.tag.is_some() {
        return Err("a vr-tuning item adds no tag: drop `tag`".into());
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    VrTuning::parse(text).map_err(Failure::from)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map: the game reads the doc. The source is read
/// again so a build stops on a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}
