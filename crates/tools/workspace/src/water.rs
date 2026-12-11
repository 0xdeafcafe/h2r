//! The `water` builder: a level's placed water
//! (docs/engine/native-render/water.md, "Placed water").
//!
//! A `water` item adds no tag and changes no map. Its source must be a
//! `*.water.yaml` that reads as a [`level_packs::water_authored::Doc`]
//! (every surface a rectangle, a height and a look, ids unique); the game's
//! loader resolves the items that take a map over the package stack and
//! lays their surfaces into the level's water.
use level_packs::water_authored::{Doc, SUFFIX};

use crate::build::{Cx, Failure};
use crate::builders::Job;

fn read(job: &Job<'_>) -> Result<Doc, Failure> {
    if job.item.tag.is_some() {
        return Err("a water item adds no tag: drop `tag`".into());
    }
    if let Some(source) = job.item.source.as_deref()
        && !source.ends_with(SUFFIX)
    {
        return Err(Failure::from(format!("a water item's source is a `*{SUFFIX}` document, not {source:?}")));
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    Doc::parse(text).map_err(Failure::from)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map: the loader reads the document. The source is
/// read again so a build stops on a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}
