//! More shaders on a structure's list of materials ([`LIST_FIELD`],
//! docs/apps/studio/bsp-editing.md, "Drop a shader on the surface").
//!
//! The list has no room after it, and what draws and reads a level looks
//! for it in the structure's own part of the file alone. So the longer list
//! goes where another block of the structure was: the level collision's
//! blocks, its per-leaf block and its visibility code are read wherever
//! their pair points ([`crate::level_collision`]), so one of them is written
//! again in the ordinary metadata and its old place takes the list.
//!
//! ```text
//! before  [list n][...][block][...]            | metadata
//! after   [dead  ][...][list n + k][...]       | metadata [block]
//! ```
//!
//! A block the same save writes again elsewhere already is taken first: its
//! old place is free. One the save changes where it stands is left alone.

use std::io::{Read, Seek};
use std::ops::Range;

use map::{AddressSpace, FourCC, Map, TagId};
use tags::bytes::u32_at;
use tags::collision::{BSP_BLOCKS_SIZE, BSP_STRIDES};

use collision_build::level::LEAF_SIZE;

use crate::level_collision::{COLLISION_FIELD, GROWN_ALIGN, GrownBlock, LEAVES_FIELD, LevelWrites, MOPP_FIELD, read_at};
use crate::session::{Error, RegionWrite};

/// The structure's list of materials: its `(count, address)`.
pub const LIST_FIELD: usize = 0xa4;
/// The bytes of one of them.
pub const ELEMENT: usize = 0x20;

/// One material as the list holds it.
pub type Element = [u8; ELEMENT];

/// What else the same save writes: the addresses it changes where they are,
/// and the pairs whose blocks it writes in a new place.
#[derive(Clone, Debug, Default)]
pub struct Taken {
    pub patched: Vec<(Option<AddressSpace>, Range<u32>)>,
    pub moved: Vec<(Option<AddressSpace>, u32)>,
}

impl Taken {
    fn touches(&self, space: Option<AddressSpace>, at: &Range<u32>) -> bool {
        self.patched.iter().any(|(of, range)| *of == space && range.start < at.end && at.start < range.end)
    }
}

/// A block of the structure that may stand anywhere.
struct Movable {
    name: &'static str,
    pair_space: Option<AddressSpace>,
    pair: u32,
    count: u32,
    address: u32,
    bytes: Vec<u8>,
}

fn refused(tag: TagId, reason: impl Into<String>) -> Error {
    Error::Refused { target: format!("structure_materials:{:08x}", tag.0), reason: reason.into() }
}

/// The blocks of structure `root` that lie in its own `space`.
fn movables<R: Read + Seek>(map: &mut Map<R>, space: AddressSpace, base: u32, root: &[u8]) -> Result<Vec<Movable>, Error> {
    let mut pairs = Vec::new();
    for (name, field, stride) in [("leaf_clusters", LEAVES_FIELD, LEAF_SIZE), ("mopp", MOPP_FIELD, 1)] {
        if root.len() >= field + 8 {
            pairs.push((name, Some(space), base + field as u32, u32_at(root, field), u32_at(root, field + 4), stride));
        }
    }
    if root.len() >= COLLISION_FIELD + 8 && u32_at(root, COLLISION_FIELD) == 1 {
        let at = u32_at(root, COLLISION_FIELD + 4);
        let (element, held) = read_at(map, space, at, BSP_BLOCKS_SIZE)?;
        for (i, stride) in BSP_STRIDES.iter().enumerate() {
            let name = collision_build::coll::BLOCK_NAMES[i];
            pairs.push((name, held, at + 8 * i as u32, u32_at(&element, 8 * i), u32_at(&element, 8 * i + 4), *stride));
        }
    }
    let mut out = Vec::new();
    for (name, pair_space, pair, count, address, stride) in pairs {
        if count == 0 {
            continue;
        }
        let (bytes, held) = read_at(map, space, address, count as usize * stride)?;
        if held == Some(space) {
            out.push(Movable { name, pair_space, pair, count, address, bytes });
        }
    }
    Ok(out)
}

/// The writes that put `added` after the materials structure `tag` lists,
/// in a save that also writes `taken`. Every material keeps its number.
pub fn lengthen<R: Read + Seek>(map: &mut Map<R>, tag: TagId, added: &[Element], taken: &Taken) -> Result<LevelWrites, Error> {
    let mut out = LevelWrites::default();
    if added.is_empty() {
        return Ok(out);
    }
    let t = map.tag(tag)?.clone();
    let location = t.location.filter(|_| t.group == FourCC(*b"sbsp")).ok_or_else(|| refused(tag, "it is not a structure of this map"))?;
    let root = map.read_tag_bytes(tag)?;
    if root.len() < LIST_FIELD + 8 {
        return Err(refused(tag, "the structure's root is too short"));
    }
    let (count, address) = (u32_at(&root, LIST_FIELD), u32_at(&root, LIST_FIELD + 4));
    let (mut list, _) = read_at(map, location.space, address, count as usize * ELEMENT)?;
    list.extend(added.iter().flatten());
    let count = count + added.len() as u32;
    let pair = location.address + LIST_FIELD as u32;

    let space = (Some(location.space) != map.metadata_space()).then_some(location.space);
    let Some(space) = space else {
        // All of the structure is in the ordinary metadata, and so is this.
        out.grown.push(GrownBlock { name: "materials", pair_space: None, pair, count, bytes: list, align: GROWN_ALIGN });
        return Ok(out);
    };
    let need = list.len() as u32;
    let place = |m: &Movable| {
        let at = m.address.next_multiple_of(GROWN_ALIGN);
        (at + need <= m.address + m.bytes.len() as u32).then_some(at..at + need)
    };
    let moved = |m: &Movable| taken.moved.contains(&(m.pair_space, m.pair));
    let free = |m: &Movable| {
        let whole = m.address..m.address + m.bytes.len() as u32;
        moved(m) || !(taken.touches(Some(space), &whole) || taken.touches(m.pair_space, &(m.pair..m.pair + 8)))
    };
    let blocks = movables(map, space, location.address, &root)?;
    let best = blocks.iter().filter(|m| free(m)).filter_map(|m| Some((m, place(m)?))).min_by_key(|(m, _)| (!moved(m), m.bytes.len()));
    let Some((block, at)) = best else {
        return Err(refused(
            tag,
            format!("the level lists {} materials and has no room for {} more", count as usize - added.len(), added.len()),
        ));
    };
    if !moved(block) {
        out.grown.push(GrownBlock {
            name: block.name,
            pair_space: block.pair_space,
            pair: block.pair,
            count: block.count,
            bytes: block.bytes.clone(),
            align: GROWN_ALIGN,
        });
    }
    let offset = (at.start - block.address) as usize;
    let was = block.bytes[offset..offset + list.len()].to_vec();
    out.patches.push(RegionWrite { space: Some(space), address: at.start, bytes: list, was });
    let bytes = [count.to_le_bytes(), at.start.to_le_bytes()].concat();
    out.patches.push(RegionWrite { space: Some(space), address: pair, bytes, was: root[LIST_FIELD..LIST_FIELD + 8].to_vec() });
    Ok(out)
}

#[cfg(test)]
#[path = "material_list_tests.rs"]
mod tests;
