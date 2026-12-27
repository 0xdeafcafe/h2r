//! A map's own mist in its build (docs/tools/scenario-edit/fog-document.md,
//! "On a map made here").
//!
//! ```text
//! sources/<map>/fog.toml ─► the mist at the hour the sky is built at
//!                                  ─► the game's `fog ` tag on its plane
//! ```
//!
//! The tags hold no hours: a map has one, its sky's, and its mist is as it is
//! then. The document keeps every key, for whoever draws the mist by the
//! hour. Its air is the sky's (`sky.json`, [`crate::sky`]).

use std::io::ErrorKind;
use std::path::Path;

use content::fog_doc::{FogDoc, LevelFog, LevelMist, MADE_FILE};

use crate::{Error, Result};

/// The mist that is in the built map, beside [`MADE_FILE`] and as it is
/// written: the two are the same until the mist is changed.
pub const BUILT_FILE: &str = "fog-built.toml";
/// The hour a map with no sky of its own is built at.
pub const NOON: f32 = 12.0;

fn fail(e: impl std::fmt::Display) -> Error {
    Error::Fog(e.to_string())
}

/// The mist of the map that keeps `sources` (`sources/<map>` of a package);
/// `None` when it has none of its own.
pub fn read(sources: &Path) -> Result<Option<LevelFog>> {
    let doc = FogDoc::made_here(sources).map_err(fail)?;
    Ok(doc.map(|d| d.fog).filter(|f| !f.is_empty()))
}

/// The mist in the built map; `None` when it has none.
pub fn read_built(sources: &Path) -> Option<LevelFog> {
    let text = hostfs::read_to_string(sources.join(BUILT_FILE)).ok()?;
    FogDoc::parse(&text).ok().map(|d| d.fog)
}

/// The mist of `fog` as the document of the map `map`, whose scenario tag is
/// at the path `scenario`.
pub(crate) fn doc_of(map: &str, scenario: &str, fog: Option<&LevelFog>) -> Option<FogDoc> {
    let fog = LevelFog { air: None, ..fog?.clone() };
    (!fog.is_empty()).then(|| FogDoc { map: map.to_owned(), scenario: format!("scnr:{scenario}"), fog })
}

fn write_as(at: &Path, doc: Option<&FogDoc>) -> Result<()> {
    let io = |e: std::io::Error| fail(format!("{}: {e}", at.display()));
    let own = |doc: &FogDoc| FogDoc { fog: LevelFog { air: None, ..doc.fog.clone() }.rounded(), ..doc.clone() };
    match doc.map(own).filter(|d| !d.fog.is_empty()) {
        Some(doc) => {
            let text = doc.to_toml().map_err(fail)?;
            content::store::write_atomic(at, text.as_bytes()).map_err(io)
        }
        None => match hostfs::remove_file(at) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(io(e)),
            _ => Ok(()),
        },
    }
}

/// Writes `doc` in `sources` as the mist of the map that keeps them, or that
/// it has none. Its air is left out.
pub fn write(sources: &Path, doc: Option<&FogDoc>) -> Result<()> {
    write_as(&sources.join(MADE_FILE), doc)
}

/// Writes down that the map was built with the mist of `doc`, or with none.
pub(crate) fn keep_built(sources: &Path, doc: Option<&FogDoc>) -> Result<()> {
    write_as(&sources.join(BUILT_FILE), doc)
}

/// What of `fog` goes into a map built at `hour`, and what is said of the
/// rest.
pub fn at_hour(fog: &LevelFog, hour: f32) -> (Option<LevelMist>, Vec<String>) {
    let mut notes = Vec::new();
    let Some(mist) = &fog.mist else { return (None, notes) };
    if mist.at(hour).is_none() {
        if !mist.hidden {
            notes.push(format!("there is no mist at {hour:.2}, the hour the map is built at"));
        }
        return (None, notes);
    }
    let mut mist = mist.still(hour);
    if mist.sheets.take().is_some() {
        notes.push("a map made here has no drifting fog of the game's for the sheets to be like: they are left out".into());
    }
    (Some(mist), notes)
}

/// The hour the tags of `template` are built for.
pub(crate) fn hour_of(template: &crate::Template) -> f32 {
    template.worn.as_ref().map_or(NOON, |w| w.worn.hour)
}

/// `bytes`, the map `map` as it is built, with the template's own mist in it,
/// and what the report says of it.
pub(crate) fn lay(
    bytes: Vec<u8>,
    template: &crate::Template,
    map: &str,
    scenario: &str,
) -> Result<(Vec<u8>, Vec<String>)> {
    let Some(fog) = &template.fog else { return Ok((bytes, Vec::new())) };
    let (mist, mut notes) = at_hour(fog, hour_of(template));
    let fog = LevelFog { mist, ..LevelFog::default() };
    if let Some(doc) = doc_of(map, scenario, Some(&fog))
        && let Some(built) = workspace::lay_fog(&bytes, &doc).map_err(fail)?
    {
        notes.extend(built.report.skipped);
        return Ok((built.bytes, said(notes)));
    }
    Ok((bytes, said(notes)))
}

/// How a line of the mist's starts in a map's report.
pub(crate) const SAID: &str = "fog: ";

fn said(notes: Vec<String>) -> Vec<String> {
    notes.into_iter().map(|n| format!("{SAID}{n}")).collect()
}

#[cfg(test)]
#[path = "fog_tests.rs"]
mod tests;
