//! The `primitives` builder: a UI primitive as YAML
//! (docs/rewrites/ui-prim/ui-primitives.md, "How to add a UI primitive").
//!
//! A `primitives` item adds no tag. The game draws the doc on the native
//! overlay, so the builder's work is the part that needs no map: the source
//! must read as a [`Primitive`] (every op and field known, by YAML path)
//! and pass its doc checks (every `$name` a declared point, every state's
//! part ids real). [`primitives`] is what the game and Studio read from a
//! set.
use content::package::Kind;
use ui_prim::Primitive;

use crate::build::{Cx, Failure, Loaded};
use crate::builders::Job;

fn read(job: &Job<'_>) -> Result<Primitive, Failure> {
    if job.item.tag.is_some() {
        return Err("a primitives item adds no tag: drop `tag`".into());
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    let doc = Primitive::parse(text).map_err(|f| format!("{f}"))?;
    if let Some(first) = doc.check().first() {
        return Err(format!("{first}").into());
    }
    Ok(doc)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map: the game draws the doc itself. The source is
/// read again so a build stops on a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// The primitives of `packages`' `primitives` items, in the set's order
/// with each item's order inside it, by package id. A later primitive of
/// the same id replaces an earlier one; an item that does not read is left
/// out (`check_package` names it).
pub fn primitives(packages: &[Loaded]) -> Vec<(String, Primitive)> {
    let mut out: Vec<(String, Primitive)> = Vec::new();
    for loaded in packages {
        let manifest = &loaded.package.manifest;
        for item in manifest.items.iter().filter(|i| i.kind == Kind::Primitives) {
            let Some(bytes) = item.source.as_ref().and_then(|s| loaded.files.get(s)) else {
                continue;
            };
            let job = Job { item, source: bytes, files: &loaded.files };
            if let Ok(doc) = read(&job) {
                out.retain(|(_, d)| d.id != doc.id);
                out.push((manifest.package.id.clone(), doc));
            }
        }
    }
    out
}
