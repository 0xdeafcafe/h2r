//! Package items compile after the level's ordinary tag closure. Read the
//! settled image for the actual chassis and the import for missing donors.
//! Reuse the level writer, then add only its record and link to the set.

use map::{FourCC, build::{TagPayload, TagSet}};
use tags::facets::Drives;
use tags::repo::{LooseTag, RawRes, Result, TagKey, TagSource};

use super::SandboxSource;
use crate::sandbox::Resolved;

struct Final<M, D> {
    image: M,
    donors: D,
}

impl<M: TagSource, D: TagSource> TagSource for Final<M, D> {
    fn keys(&self) -> Vec<TagKey> { self.image.keys() }

    fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        // Unit reads through the wrapper are tuning lookups. The chassis
        // itself comes directly from image below. The import retains the
        // private datum fixups which a retail schema cannot reconstruct.
        if (key.group.0 == *b"vehi" || key.group.0 == *b"bipd")
            && let Some(donor) = self.donors.read(key)? {
            return Ok(Some(donor));
        }
        match self.image.read(key)? {
            Some(unit) => Ok(Some(unit)),
            None => self.donors.read(key),
        }
    }

    fn groups(&self) -> Vec<map::TagGroup> { self.donors.groups() }
    fn raw(&mut self, raw: &RawRes) -> Result<Vec<u8>> { self.image.raw(raw) }
}

/// Scan the winning slots rather than trusting every package compiler to
/// list the full closure in its report. Aliases share the owner's bytes.
pub(crate) fn unbound_units(set: &TagSet, drives: &Drives) -> Vec<TagKey> {
    set.slots.iter().filter_map(|slot| {
        let tag = slot.tag.as_ref()?;
        if tag.group.0 != *b"vehi" && tag.group.0 != *b"bipd" { return None; }
        let bytes = match &tag.payload {
            TagPayload::Built(block) => &block.bytes,
            TagPayload::Pinned { bytes, .. } => bytes,
            _ => return None,
        };
        drives.makers.iter().any(|m| m.prepare_for_override() && !m.marked(bytes))
            .then(|| TagKey::new(tag.group, slot.name.clone().unwrap_or_default()))
    }).collect()
}

/// The tag set and report belong to the successful package attempt.
/// A refused package must never leave a movement record in the image.
pub(crate) fn finish_units(
    set: &mut TagSet,
    image: impl TagSource,
    donors: impl TagSource,
    resolved: &Resolved,
    drives: Drives,
    units: &[TagKey],
) -> std::result::Result<(Vec<TagKey>, Vec<String>), String> {
    let source = Final { image, donors };
    // These tags have already had their palette and HUD edits. Only the
    // movement pass runs, with no second sandbox swap.
    let mut src = SandboxSource::bare(source, resolved.clone(), &set.name,
        TagKey::new(FourCC(*b"scnr"), &set.name), TagKey::new(FourCC(*b"matg"), "globals"), drives);
    let mut added = Vec::new();
    let mut notes = Vec::new();
    for key in units {
        let id = set.find(key.group, &key.path).ok_or_else(|| format!("{key}: missing after package build"))?;
        let mut unit = src.inner.image.read(key).map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{key}: missing from the settled image"))?;
        src.prepare_movement(&mut unit).map_err(|e| e.to_string())?;
        for maker in src.drive_set.makers.clone() {
            let Some((at, target)) = maker.binding(&unit) else { continue };
            let record = tag_repo_build::build::add_closure(set, &mut src, &[target], None)
                .map_err(|e| format!("{key}: movement record: {e}"))?;
            added.extend(record.keys);
            let root = &unit.tree().ok_or_else(|| format!("{key}: alias"))?.nodes[0];
            let bytes = match &mut set.tag_mut(id).ok_or_else(|| format!("{key}: missing unit"))?.payload {
                TagPayload::Built(block) => {
                    // A null datum fixup would otherwise overwrite the link.
                    block.fixups.retain(|f| !(at..at + 8).contains(&f.offset));
                    &mut block.bytes
                }
                TagPayload::Pinned { bytes, .. } => bytes,
                _ => return Err(format!("{key}: no writable unit body")),
            };
            let at = at as usize;
            let link = bytes.get_mut(at..at + 8).ok_or_else(|| format!("{key}: short unit body"))?;
            link[..4].copy_from_slice(&root.bytes[at..at + 4]);
            link[4..].copy_from_slice(&record.roots[0].0.to_le_bytes());
            if let Some(how) = src.drive_outcome(key) {
                notes.push(format!("{key}: {how}"));
            }
        }
    }
    Ok((added, notes))
}
