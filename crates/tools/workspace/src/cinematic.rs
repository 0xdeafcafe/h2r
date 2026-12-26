//! Builds a `cinematic` item. The document itself, and what it compiles
//! to, are `cine_edit`'s (docs/apps/studio/cinematics.md, "Package
//! cinematics").
//!
//! The builder checks the document and changes no map: the script and the
//! blocks are not installed into a built map yet. Studio lists the
//! cutscene on the map's Cinematics page from the compiled source, timed
//! as any other script.
pub use cine_edit::doc::*;

use crate::build::{Cx, Failure};
use crate::builders::Job;

fn read(job: &Job<'_>) -> Result<Cinematic, Failure> {
    if job.item.tag.is_some() {
        return Err("a cinematic item adds no tag: drop `tag`".into());
    }
    if let Some(source) = job.item.source.as_deref()
        && !source.ends_with(SUFFIX)
    {
        return Err(Failure::from(format!("a cinematic item's source is a `*{SUFFIX}` document, not {source:?}")));
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    let doc = Cinematic::parse(text).map_err(Failure::from)?;
    if !job.item.maps.takes(&doc.map) {
        return Err(Failure::from(format!("the cinematic is for {}, which the item's maps do not take", doc.map)));
    }
    Ok(doc)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map yet: the source is read again so a build
/// stops on a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}
