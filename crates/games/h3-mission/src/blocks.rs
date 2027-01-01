//! Reading a Halo 3 scenario's rows and writing Halo 2's.

use std::collections::BTreeMap;

use h1_store::Refs;
use h3_map::tag::Struct;
use map::FourCC;
use map::build::{Block, FixupKind};
use tags::repo::TagKey;

use crate::{Result, invalid};

/// Where Halo 2's scenario keeps what this crate writes: the field and the
/// size of a row (`crates/formats/tag-defs-data/defs/scnr.txt`).
pub mod at {
    pub const OBJECT_NAMES: (u32, usize) = (0x48, 0x24);
    pub const SCENERY: (u32, usize) = (0x50, 0x5c);
    pub const SCENERY_PALETTE: (u32, usize) = (0x58, 0x28);
    pub const VEHICLES: (u32, usize) = (0x78, 0x28);
    pub const WEAPONS: (u32, usize) = (0x98, 0x28);
    pub const VOLUMES: (u32, usize) = (0x108, 0x44);
    pub const SWITCHES: (u32, usize) = (0x130, 14);
    pub const SQUAD_GROUPS: (u32, usize) = (0x158, 0x24);
    pub const SQUADS: (u32, usize) = (0x160, 0x74);
    pub const ZONES: (u32, usize) = (0x168, 0x38);
    pub const CHARACTERS: (u32, usize) = (0x178, 8);
    pub const STRINGS: u32 = 0x1b0;
    pub const SCRIPTS: u32 = 0x1b8;
    pub const GLOBALS: u32 = 0x1c0;
    pub const REFERENCES: u32 = 0x1c8;
    pub const SCRIPTING_DATA: (u32, usize) = (0x1d8, 0x80);
    pub const FLAGS: (u32, usize) = (0x1e0, 0x38);
    pub const CAMERAS: (u32, usize) = (0x1e8, 0x40);
    pub const TITLES: (u32, usize) = (0x1f0, 0x24);
    pub const TITLE_TEXT: u32 = 0x200;
    pub const SUBTITLES: u32 = 0x358;
    pub const DIALOGUE: (u32, usize) = (0x3b0, 8);
    pub const SEATS: (u32, usize) = (0x228, 8);
    pub const NODES: u32 = 0x238;
    pub const ORDERS: (u32, usize) = (0x240, 0x7c);
}

/// A block's rows, none where the scenario has no such block.
pub fn rows<'a>(s: &'a Struct, name: &str) -> &'a [Struct] {
    s.block(name).unwrap_or_default()
}

/// A field's number, -1 where the row has none.
pub fn int(row: &Struct, name: &str) -> i64 {
    row.int(name).unwrap_or(-1)
}

/// A field that names a row of a block of `len`.
pub fn index(row: &Struct, name: &str, len: usize) -> Option<usize> {
    usize::try_from(int(row, name)).ok().filter(|&i| i < len)
}

pub fn text(row: &Struct, name: &str) -> String {
    row.text(name).unwrap_or_default()
}

/// A field's floats, zero where one is not a number.
pub fn floats<const N: usize>(row: &Struct, name: &str) -> [f32; N] {
    let all = row.floats(name).unwrap_or_default();
    std::array::from_fn(|i| all.get(i).copied().filter(|v| v.is_finite()).unwrap_or(0.0))
}

pub fn put3(b: &mut Block, at: usize, v: [f32; 3]) {
    for (i, x) in v.into_iter().enumerate() {
        b.put_f32(at + 4 * i, x);
    }
}

/// A name in a field of 32 bytes, cut to what fits with its closing zero.
pub fn name32(b: &mut Block, at: usize, name: &str) {
    let bytes: Vec<u8> = name.bytes().filter(u8::is_ascii).take(31).collect();
    b.bytes[at..at + bytes.len()].copy_from_slice(&bytes);
}

/// Writes a block over what the field held.
pub fn put_rows(b: &mut Block, (at, stride): (u32, usize), rows: Vec<Block>) {
    b.fixups.retain(|f| f.offset != at);
    if rows.is_empty() {
        return;
    }
    let count = rows.len() as u32;
    let mut all = Block::zeroed(rows.len() * stride);
    for (i, row) in rows.into_iter().enumerate() {
        all.bytes[i * stride..(i + 1) * stride].copy_from_slice(&row.bytes);
        all.fixups.extend(row.fixups.into_iter().map(|mut f| {
            f.offset += (i * stride) as u32;
            f
        }));
    }
    b.block(at, count, all);
}

/// The rows a field holds, one block with their references.
pub fn child(b: &Block, at: u32) -> Option<(usize, &Block)> {
    b.fixups.iter().find(|f| f.offset == at).and_then(|f| match &f.kind {
        FixupKind::Block { count, child } => Some((*count as usize, child)),
        _ => None,
    })
}

/// The rows a field holds, apart.
pub fn split(b: &Block, (at, stride): (u32, usize)) -> Vec<Block> {
    let Some((count, all)) = child(b, at) else { return Vec::new() };
    let mut out: Vec<Block> = all.bytes.chunks_exact(stride).take(count).map(|r| Block::new(r.to_vec())).collect();
    for f in &all.fixups {
        let Some(row) = out.get_mut(f.offset as usize / stride) else { continue };
        let mut f = f.clone();
        f.offset %= stride as u32;
        row.fixups.push(f);
    }
    out
}

/// The name in a written row's 32 bytes.
pub fn name_in(b: &Block, at: usize) -> String {
    let field = b.bytes.get(at..at + 32).unwrap_or_default();
    let end = field.iter().position(|&c| c == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

pub fn half(b: &Block, at: usize) -> u16 {
    b.bytes.get(at..at + 2).map_or(u16::MAX, |v| u16::from_le_bytes([v[0], v[1]]))
}

/// Adds the keys of `group` a palette lacks after what it holds, and says
/// where each one is.
pub fn extend_palette(
    root: &mut Block,
    refs: &mut Refs,
    (at, stride): (u32, usize),
    group: FourCC,
    keys: impl IntoIterator<Item = TagKey>,
) -> Result<BTreeMap<TagKey, i16>> {
    let mut rows = split(root, (at, stride));
    let mut places = BTreeMap::new();
    for (i, row) in rows.iter().enumerate() {
        if let Some(key) = row.tag_at(0).and_then(|id| refs.key(id)) {
            places.entry(key.clone()).or_insert(i as i16);
        }
    }
    for key in keys.into_iter().filter(|k| k.group == group) {
        if places.contains_key(&key) {
            continue;
        }
        let place = i16::try_from(rows.len()).map_err(|_| invalid(format!("the {group:?} palette is full")))?;
        let mut row = Block::zeroed(stride);
        row.tag_ref(0, refs.id(&key));
        rows.push(row);
        places.insert(key, place);
    }
    put_rows(root, (at, stride), rows);
    Ok(places)
}
