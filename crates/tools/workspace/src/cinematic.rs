//! Builds a `cinematic` item. The document itself, and what it compiles
//! to, are `cine_edit`'s (docs/apps/studio/cinematics.md, "Package
//! cinematics" and "In a built map").
//!
//! The builder puts the cinematic into the map it is for: its camera
//! points, flags and actors, the sounds its mixes are, its titles and
//! subtitles, its script, and the script that puts things back when it is
//! stopped ([`Cinematic::end_script`]). An event starts it by its script's
//! name, or the level does ([`Start`]). A map without something it names
//! refuses it, and every such thing is in the error.
pub use cine_edit::doc::*;
pub use cine_edit::differs;
pub use cine_edit::{Change, Ease, Edge, Keyed, Player, Ripple, key_curves, play, timeline, walk};

use std::collections::BTreeMap;

use content::package::Kind;

use crate::build::{Cx, Failure, Loaded, Target};
use crate::builders::Job;

pub(crate) mod install;
mod lamps;
mod mixes;
pub(crate) mod subtitle;
mod walks;

#[cfg(test)]
mod tests;

/// The files of a package by path.
type Files = BTreeMap<String, Vec<u8>>;

fn parse(source: &[u8]) -> Result<Cinematic, String> {
    let text = std::str::from_utf8(source).map_err(|e| format!("not text: {e}"))?;
    Cinematic::parse(text)
}

fn read(job: &Job<'_>) -> Result<Cinematic, Failure> {
    if job.item.tag.is_some() {
        return Err("a cinematic item adds no tag: drop `tag`".into());
    }
    if let Some(source) = job.item.source.as_deref()
        && !source.ends_with(SUFFIX)
    {
        return Err(Failure::from(format!(
            "a cinematic item's source is a `*{SUFFIX}` document, not {source:?}"
        )));
    }
    let doc = parse(job.source)?;
    if !job.item.maps.takes(&doc.map) {
        return Err(Failure::from(format!(
            "the cinematic is for {}, which the item's maps do not take",
            doc.map
        )));
    }
    Ok(doc)
}

/// The document reads, its script is one the game could have whatever the
/// map holds, and the package has the sounds of its mixes.
pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    let doc = read(job)?;
    let compiled = doc.compiled();
    install::check(&compiled)?;
    Ok(mixes::check(&compiled.sounds, job.files)?)
}

/// Puts the cinematic in the map it is for. An item whose `maps` take more
/// maps than that leaves the others alone.
pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let doc = read(job)?;
    if !doc.map.eq_ignore_ascii_case(cx.map) {
        return Ok(());
    }
    Ok(install::install(cx, &doc, job.files)?)
}

/// A cinematic a built map holds, for whoever starts one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub title: String,
    /// The script to run, and an event's name for it.
    pub script: String,
    /// The script to run once it has been stopped part way.
    pub end_script: String,
    pub ticks: u32,
    /// It changes the world, not only what is seen and heard
    /// ([`Compiled::world`]).
    pub world: bool,
    /// The level starts it.
    pub starts_itself: bool,
}

/// The cinematics `packages` put in `target`, in the order they go in.
pub fn list(packages: &[Loaded], target: &Target<'_>) -> Vec<Listed> {
    let mut out = Vec::new();
    for loaded in packages {
        for item in &loaded.package.manifest.items {
            if item.kind != Kind::Cinematic || !target.takes(&item.maps) {
                continue;
            }
            let source = item.source.as_ref().and_then(|s| loaded.files.get(s));
            let Some(Ok(doc)) = source.map(|s| parse(s)) else {
                continue;
            };
            if !doc.map.eq_ignore_ascii_case(target.name) {
                continue;
            }
            out.push(Listed {
                end_script: doc.end_script(),
                ticks: doc.ticks(),
                world: !doc.compiled().world.is_empty(),
                starts_itself: doc.start != Start::Event,
                title: doc.title,
                script: doc.script,
            });
        }
    }
    out
}
