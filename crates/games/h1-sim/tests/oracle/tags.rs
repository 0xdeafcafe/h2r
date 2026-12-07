//! One Halo 1 map's tag data, placed where the engine keeps it, so the
//! routines read real `vehi`, `phys` and `matg` through their own pointers.

use std::fs::File;

use h1_map::{Group, H1Map, Tag};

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

/// The `phys` part of the vehicle `vehi_name` names, read through
/// `h1_contract` as the converter writes it: the port's input.
pub fn phys(map: &H1Map, vehi_name: &str) -> h1_contract::physics::phys::Phys {
    use h1_contract::physics::phys;
    let vehi = map.find(group(b"vehi"), vehi_name).unwrap_or_else(|| panic!("no vehi {vehi_name}"));
    let tag = map.tag(h1_map::TagId(u32_at(map, vehi, 0x8c))).expect("the vehicle's phys tag");
    let part = phys::part(map.tag_data(tag).unwrap(), &resolver(map)).expect("the phys part");
    phys::Phys::read(&part).expect("the phys part reads")
}

/// The `vehi` words of `vehi_name` (`+0x2f0..+0x3b0`), read through
/// `h1_contract` as the converter writes them.
pub fn vehicle(map: &H1Map, vehi_name: &str) -> h1_contract::physics::vehicle::Vehicle {
    use h1_contract::physics::vehicle;
    let vehi = map.find(group(b"vehi"), vehi_name).unwrap_or_else(|| panic!("no vehi {vehi_name}"));
    let d = map.tag_data(vehi).unwrap();
    vehicle::Vehicle::read(&d[vehicle::START..vehicle::END]).expect("the vehi words read")
}

/// The map's `matg` terrain rows, read through `h1_contract`.
pub fn materials(map: &H1Map) -> Vec<h1_contract::physics::materials::Terrain> {
    use h1_contract::physics::materials;
    let matg = map.tags().iter().find(|t| t.group == group(b"matg")).expect("a matg tag");
    let part = materials::part(map.tag_data(matg).unwrap(), &resolver(map)).expect("the materials part");
    materials::read(&part).expect("the materials part reads")
}

fn resolver<'a>(map: &'a H1Map) -> impl Fn(h1_contract::physics::BlockField, usize) -> Option<&'a [u8]> + 'a {
    move |b, stride| map.block(h1_map::Block { count: b.count, address: b.address }, stride).ok()
}
