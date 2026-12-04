//! The `sky-clouds` builder: a map's volumetric cloud layer
//! (docs/rewrites/native-render/post/clouds.md, "The content item").
//!
//! A `sky-clouds` item adds no tag and changes no map. The source must read
//! as a [`frame_types::sky_clouds::SkyClouds`] (every field known by name)
//! and pass its checks; the game installs the item of the map it loads.
use frame_types::sky_clouds::SkyClouds;

use crate::build::{Cx, Failure};
use crate::builders::Job;

fn read(job: &Job<'_>) -> Result<SkyClouds, Failure> {
    if job.item.tag.is_some() {
        return Err("a sky-clouds item adds no tag: drop `tag`".into());
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    SkyClouds::parse(text).map_err(Failure::from)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map: the game reads the doc. The source is read
/// again so a build stops on a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}
