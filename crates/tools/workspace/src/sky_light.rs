//! The `sky-light` builder: a map's sky light and atmosphere
//! (docs/engine/native-render/lighting/dynamic-live-gi.md, "Sky light").
//!
//! A `sky-light` item adds no tag and changes no map. The source must read
//! as a [`sky_light::SkyLight`] (every field known by name)
//! and pass its checks; the game installs the item of the map it loads.
use ::sky_light::SkyLight;

use crate::build::{Cx, Failure};
use crate::builders::Job;

fn read(job: &Job<'_>) -> Result<SkyLight, Failure> {
    if job.item.tag.is_some() {
        return Err("a sky-light item adds no tag: drop `tag`".into());
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    SkyLight::parse(text).map_err(Failure::from)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map: the game reads the doc. The source is read
/// again so a build stops on a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}
