//! What tags a map holds, and which of them each one names: one map's part of
//! Studio's Index of every level (docs/apps/studio-web/web-editor.md, "Every
//! map's tags at once"). The page's worker reads a map of the disc at a time
//! ([`read`]) and hands over the list as bytes ([`MapTags::encode`]), which
//! the browser keeps by [`key`]. Studio puts the lists together
//! (`app::graph::Gathered`).
//!
//! A list holds names alone, no values of a tag. Its links are followed
//! through the field registry, so a field nothing describes adds none.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};

use map::{FourCC, Map, TagId};
use tags::registry::{Kind, Layout, Registry};
use tags::repo::{TagFormat, TagKey, hex, sha256};

use crate::ranges::Cursor;

const MAGIC: &[u8; 4] = b"H2TL";
/// Of the bytes and of what [`read`] finds. A list kept under another is read
/// from the disc again.
const VERSION: u32 = 2;
/// No scenario.
const NONE: u32 = u32::MAX;
/// The header of a map, whose checksum stands for the rest of it.
const HEADER: u64 = 0x800;
/// The elements read of one tag at the most. The lists of a damaged map may
/// overlap one another.
const MOST: u32 = 4 << 20;

/// One tag of a map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub key: TagKey,
    /// The tags it names, by their place in [`MapTags::tags`], each once.
    pub uses: Vec<u32>,
    /// First-person and player links (slot, field, position in uses).
    pub slots: Vec<(u32, u32, u32)>,
}

/// The tags of a map in its own order. The disc index omits unnamed
/// tags. The open document keeps them, addressed by their place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapTags {
    /// Its scenario, by its place in `tags`.
    pub scenario: Option<u32>,
    pub tags: Vec<Listed>,
}

/// The links in one element of a list.
struct Shape {
    size: u32,
    /// Where the datum of each tag it names is.
    tags: Vec<u32>,
    /// The lists in it that lead to more.
    lists: Vec<(u32, Shape)>,
    player: bool,
}

impl Shape {
    /// `None` for a layout that names no tag.
    fn of(layout: &Layout) -> Option<Self> {
        let (mut tags, mut lists) = (Vec::new(), Vec::new());
        for field in &layout.fields {
            match &field.kind {
                // The class comes before the datum.
                Kind::TagRef { .. } => tags.push(field.offset + 4),
                Kind::Datum { .. } => tags.push(field.offset),
                Kind::Block(child) => lists.extend(Shape::of(child).map(|mut shape| {
                    shape.player = matches!(field.name.as_str(), "first_person" | "player_representations");
                    (field.offset, shape)
                })),
                _ => {}
            }
        }
        (layout.size > 0 && !(tags.is_empty() && lists.is_empty())).then_some(Self { size: layout.size, tags, lists, player: false })
    }
}

fn u32_at(bytes: &[u8], at: u32) -> Option<u32> {
    let at = at as usize;
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// Bytes of a map by the address the game has them at.
#[derive(Clone, Copy)]
struct Region<'a> {
    address: u32,
    bytes: &'a [u8],
}

impl<'a> Region<'a> {
    fn at(&self, address: u32, len: u32) -> Option<&'a [u8]> {
        let from = address.checked_sub(self.address)? as usize;
        self.bytes.get(from..from.checked_add(len as usize)?)
    }
}

/// Tells `found` every datum that `count` elements of `shape` at `address`
/// name, and those of the lists in them.
fn follow(shape: &Shape, address: u32, count: u32, regions: &[Region<'_>], left: &mut u32, found: &mut dyn FnMut(TagId, Option<(u32, u32)>)) {
    let len = count.checked_mul(shape.size);
    let Some(all) = len.and_then(|len| regions.iter().find_map(|r| r.at(address, len))) else { return };
    for (i, element) in all.chunks_exact(shape.size as usize).enumerate() {
        let Some(rest) = left.checked_sub(1) else { return };
        *left = rest;
        for &at in &shape.tags {
            if let Some(datum) = u32_at(element, at) {
                found(TagId(datum), shape.player.then(|| (i as u32, at.saturating_sub(4))));
            }
        }
        for (at, list) in &shape.lists {
            if let (Some(count @ 1..), Some(address)) = (u32_at(element, *at), u32_at(element, at + 4)) {
                follow(list, address, count, regions, left, found);
            }
        }
    }
}

/// The tags of `map` and what each names, by the layouts of `registry`.
pub fn read<R: Read + Seek>(map: &mut Map<R>, registry: &Registry) -> map::Result<MapTags> {
    let space = map.metadata_space();
    let meta = match space {
        Some(s) => map.read_file_range(s.file_offset, u64::from(s.size))?,
        None => Vec::new(),
    };
    from_metadata(map, registry, &meta, false)
}

/// The open document already has the names in map order, so its worker
/// need only send the positions. The disc index needs full names.
pub(crate) fn from_metadata<R: Read + Seek>(map: &mut Map<R>, registry: &Registry, bytes: &[u8], local: bool) -> map::Result<MapTags> {
    let space = map.metadata_space();
    let meta = Region { address: space.map_or(0, |s| s.virtual_base), bytes };
    let named: Vec<_> = map.tags().iter().filter_map(|t| {
        let path = if local { String::new() } else { t.name.clone()? };
        Some((t.id, t.group, path, t.location))
    }).collect();
    let places: HashMap<TagId, u32> = (0..).zip(&named).map(|(at, t)| (t.0, at)).collect();
    let scenario = map.scenario().and_then(|t| places.get(&t.id).copied());
    let mut shapes: HashMap<FourCC, Option<Shape>> = HashMap::new();
    let mut tags = Vec::with_capacity(named.len());
    // The last tag that named each, so that it is listed once.
    let mut last = vec![NONE; named.len()];
    for (me, (id, group, name, location)) in (0u32..).zip(named) {
        let mut uses = Vec::new();
        let mut slots = Vec::new();
        let shape = shapes.entry(group).or_insert_with(|| registry.root(group, TagFormat::Halo2).and_then(|l| Shape::of(l)));
        if let (Some(shape), Some(at)) = (shape, location)
            && at.size >= shape.size
        {
            // A structure and its lightmap are outside the other tags'.
            let own = if Some(at.space) == space { Vec::new() } else { map.read_tag_bytes(id)? };
            let regions = [Region { address: at.address, bytes: &own }, meta];
            let mut left = MOST;
            follow(shape, at.address, 1, &regions, &mut left, &mut |datum: TagId, slot| {
                // Zero is a blank field.
                let Some(&to) = places.get(&datum).filter(|_| datum.0 != 0) else { return };
                if to != me && std::mem::replace(&mut last[to as usize], me) != me {
                    uses.push(to);
                }
                if let Some((i, field)) = slot && let Some(n) = uses.iter().position(|&id| id == to) {
                    slots.push((i, field, n as u32));
                }
            });
        }
        tags.push(Listed { key: TagKey::new(group, name), uses, slots });
    }
    Ok(MapTags { scenario, tags })
}

/// What the list of the map at `base` of `reader`, `len` bytes long, is kept
/// under: its header has the checksum of the rest.
pub fn key<R: Read + Seek>(mut reader: R, base: u64, len: u64) -> Result<String, String> {
    let mut header = vec![0; HEADER.min(len) as usize];
    reader.seek(SeekFrom::Start(base)).and_then(|_| reader.read_exact(&mut header)).map_err(|e| e.to_string())?;
    Ok(format!("{VERSION}-{len:x}-{}", hex(&sha256(&header))))
}

impl MapTags {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        let mut put = |bytes: &[u8]| out.extend_from_slice(bytes);
        for n in [VERSION, self.scenario.unwrap_or(NONE), self.tags.len() as u32] {
            put(&n.to_le_bytes());
        }
        for tag in &self.tags {
            put(&tag.key.group.0);
            put(&(tag.key.path.len() as u32).to_le_bytes());
            put(tag.key.path.as_bytes());
            put(&(tag.uses.len() as u32).to_le_bytes());
            tag.uses.iter().for_each(|to| put(&to.to_le_bytes()));
            put(&(tag.slots.len() as u32).to_le_bytes());
            for &(i, field, n) in &tag.slots {
                for value in [i, field, n] { put(&value.to_le_bytes()); }
            }
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut r = Cursor { bytes, at: 0 };
        if r.take(4)? != MAGIC || r.u32()? != VERSION {
            return Err("not a list of tags of this version".into());
        }
        let (scenario, count) = (r.u32()?, r.u32()?);
        let known = |to: u32| if to < count { Ok(to) } else { Err(format!("tag {to} of {count}")) };
        let scenario = if scenario == NONE { None } else { Some(known(scenario)?) };
        let mut tags = Vec::new();
        for _ in 0..count {
            let group = FourCC(r.take(4)?.try_into().map_err(|_| "a class of four letters")?);
            let len = r.u32()? as usize;
            let path = std::str::from_utf8(r.take(len)?).map_err(|e| e.to_string())?.to_owned();
            let uses: Vec<u32> = (0..r.u32()?).map(|_| r.u32().and_then(known)).collect::<Result<_, _>>()?;
            let mut slots = Vec::new();
            for _ in 0..r.u32()? {
                let (i, field, n) = (r.u32()?, r.u32()?, r.u32()?);
                if n as usize >= uses.len() { return Err("Missing player reference".into()); }
                slots.push((i, field, n));
            }
            tags.push(Listed { key: TagKey::new(group, path), uses, slots });
        }
        if r.at != bytes.len() {
            return Err("bytes after the last tag".into());
        }
        Ok(Self { scenario, tags })
    }
}

#[cfg(test)]
mod tests;
