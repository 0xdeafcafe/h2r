//! One Halo 1 map's tag data, placed where the engine keeps it, so the
//! routines read real `vehi`, `phys` and `matg` through their own pointers.

use std::fs::File;

use h1map::{Group, H1Map, Tag};

use super::rig::{H1Image, Region};

/// Reads the map `name` (a stem such as `a10`) off the disc.
pub fn open_map(image: &H1Image, name: &str) -> H1Map {
    let mut x = xiso::Xiso::open(File::open(&image.iso).unwrap()).unwrap();
    let e = x.find(&format!("/maps/{name}.map")).unwrap_or_else(|e| panic!("map {name}: {e}"));
    H1Map::from_bytes(&x.read(&e).unwrap()).unwrap_or_else(|e| panic!("map {name}: {e}"))
}

/// The map's tag data (index header, tag array and every tag's data) at its
/// load address: the bytes from the index offset on, at `metadata_base`.
pub fn region(map: &H1Map) -> Region {
    let start = map.header().index_offset as usize;
    let len = map.header().metadata_size as usize;
    Region { base: map.metadata_base(), bytes: map.bytes()[start..start + len].to_vec() }
}

pub fn group(code: &[u8; 4]) -> Group {
    Group::new(code)
}

/// The `u16` at `off` in the tag's own data.
pub fn u16_at(map: &H1Map, tag: &Tag, off: usize) -> u16 {
    let d = map.tag_data(tag).unwrap();
    u16::from_le_bytes([d[off], d[off + 1]])
}

pub fn u32_at(map: &H1Map, tag: &Tag, off: usize) -> u32 {
    let d = map.tag_data(tag).unwrap();
    u32::from_le_bytes(d[off..off + 4].try_into().unwrap())
}
