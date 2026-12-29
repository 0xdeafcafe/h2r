//! One copy of the geometry a level's structures hold alike
//! (docs/engine/wide-geometry.md, "The shared block"). An imported
//! campaign's zones are joined from overlapping sets of BSPs, so each zone's
//! `wgeo` holds the rooms it shares with its neighbours in full.
use std::collections::HashMap;

use content_hash::Sha256;
use level_geo::shared::split;
use level_geo::wgeo::{GROUP, RAW};
use map::TagId;
use map::build::{Block, FixupKind, RawId, RawRef, TagPayload, TagSet};

/// How a raw resource lies in the map file.
const SECTOR: u32 = 0x200;

/// The offsets of the named block's raw pointer and size in a `wgeo` root.
fn at(name: &str) -> (u32, usize) {
    let (_, _, at) = RAW.iter().find(|(raw, ..)| *raw == name).expect("a block of the wgeo root");
    (*at as u32, at + 4)
}

/// The resource `block` names at `offset`.
fn raw_at(block: &Block, offset: u32) -> Option<usize> {
    block.fixups.iter().find_map(|f| match f.kind {
        FixupKind::Raw(RawRef::Local(RawId(raw))) if f.offset == offset => Some(raw),
        _ => None,
    })
}

/// Keep each array of the set's render blocks once, in a raw every `wgeo`
/// names, and leave each block a recipe over it. A set with one structure,
/// or whose structures have nothing worth sharing, stays as it is. Answers
/// the bytes saved.
pub(super) fn share(set: &mut TagSet) -> Result<u64, String> {
    let (render, render_size) = at("render_raw");
    let (shared, shared_size) = at("shared_raw");
    let mut roots: Vec<(TagId, usize)> = Vec::new();
    for tag in set.slots.iter().filter_map(|s| s.tag.as_ref()).filter(|t| t.group.0 == GROUP) {
        let TagPayload::Built(root) = &tag.payload else { continue };
        if raw_at(root, shared).is_some() {
            return Ok(0);
        }
        roots.extend(raw_at(root, render).map(|raw| (tag.id, raw)));
    }
    if roots.len() < 2 {
        return Ok(0);
    }

    let mut pool: Vec<u8> = Vec::new();
    let mut placed: HashMap<Sha256, u32> = HashMap::new();
    let mut recipes: HashMap<usize, Vec<u8>> = HashMap::new();
    let mut before = 0;
    for &(id, raw) in &roots {
        if recipes.contains_key(&raw) {
            continue;
        }
        let block = &set.raw[raw].bytes;
        before += block.len();
        let recipe = split(block, |array| {
            *placed.entry(Sha256::of(array)).or_insert_with(|| {
                let start = pool.len() as u32;
                pool.extend_from_slice(array);
                start
            })
        });
        let recipe = recipe.ok_or_else(|| format!("wgeo tag {:#010x}: its render block does not read", id.0))?;
        recipes.insert(raw, recipe);
    }
    let after = pool.len() + recipes.values().map(Vec::len).sum::<usize>();
    if after >= before || u32::try_from(pool.len()).is_err() {
        return Ok(0);
    }

    let pool_size = pool.len() as u32;
    let pool = set.add_raw(pool, SECTOR);
    for (id, raw) in roots {
        let size = recipes[&raw].len() as u32;
        let Some(TagPayload::Built(root)) = set.tag_mut(id).map(|t| &mut t.payload) else { continue };
        root.fixups.retain(|f| f.offset != shared);
        root.put_u32(render_size, size).put_u32(shared_size, pool_size).raw(shared, RawRef::Local(pool));
    }
    for (raw, recipe) in recipes {
        set.raw[raw].bytes = recipe;
    }
    Ok((before - after) as u64)
}

#[cfg(test)]
#[path = "shared_geo_tests.rs"]
mod tests;
