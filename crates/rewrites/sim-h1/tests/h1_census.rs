//! The census of Halo 1's movement tags on the disc: ignored, disc-only
//! (`H1_ISO`). docs/rewrites/h1-physics.md, slice 2; the numbers are in
//! docs/rewrites/notes/2026-12-06-h1-physics-census.md.
//!
//! `cargo xtask test -p sim-h1 --disc -E 'test(h1_census)'` walks every map
//! of the disc and prints, per distinct `vehi`, its type word, flags and the
//! shape of its `phys` (radius sign, powered and plain mass points), per
//! distinct `bipd` its flags and `phys`, and per map the `matg` material
//! rows. A tag of the same name that differs between maps is printed per
//! map. Nothing is committed from it but counts.

// The rig's disc lookup and log; the rest of the rig is the oracle's.
#[allow(dead_code)]
mod oracle;

use std::collections::BTreeMap;
use std::fs::File;

use h1map::{Block, Group, H1Map, Tag, TagId};
use oracle::rig::{iso_path, say};

/// `vehi +0x2f0`: the vehicle flags; `+0x2f4`: the type word.
const VEHI_FLAGS: usize = 0x2f0;
const VEHI_TYPE: usize = 0x2f4;
/// `bipd +0x2f4`: the biped flags.
const BIPD_FLAGS: usize = 0x2f4;
/// `obje +0x80`: the `phys` reference (its tag id at `+0x8c`).
const OBJE_PHYS_ID: usize = 0x8c;
/// `phys`: the radius word, the powered mass points and the mass points
/// (blocks of `0x80`).
const PHYS_RADIUS: usize = 0x00;
const PHYS_POWERED: usize = 0x68;
const PHYS_POINTS: usize = 0x74;
const POINT_LEN: usize = 0x80;
/// `matg +0x194`: the material rows, `0x374` bytes each (**S**: the run to
/// the next block is 32 rows and `0x80` bytes more; V: 32 rows on every
/// map but `ui`, which has none).
const MATG_MATERIALS: usize = 0x194;
const MATG_MATERIAL_LEN: usize = 0x374;

fn u16_at(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([d[at], d[at + 1]])
}
fn i16_at(d: &[u8], at: usize) -> i16 {
    u16_at(d, at) as i16
}
fn u32_at(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}
fn block(map: &H1Map, d: &[u8], at: usize, len: usize) -> Vec<Vec<u8>> {
    let b = Block { count: u32_at(d, at), address: u32_at(d, at + 4) };
    let bytes = map.block(b, len).unwrap_or_else(|e| panic!("block at +{at:#x}: {e}"));
    bytes.chunks(len).map(<[u8]>::to_vec).collect()
}

/// What a `phys` tag holds that picks and feeds the solver.
fn phys_row(map: &H1Map, id: u32) -> String {
    if id == u32::MAX {
        return "no phys".into();
    }
    let t = map.tag(TagId(id)).expect("the phys tag");
    let d = map.tag_data(t).expect("phys data");
    let radius = f32::from_bits(u32_at(d, PHYS_RADIUS));
    let powered = block(map, d, PHYS_POWERED, POINT_LEN);
    let points = block(map, d, PHYS_POINTS, POINT_LEN);
    let pflags: Vec<String> = powered.iter().map(|p| format!("{:#x}", u32_at(p, 0x20))).collect();
    let pts: Vec<String> = points
        .iter()
        .map(|p| format!("{}/{}/{}", i16_at(p, 0x20), i16_at(p, 0x22), u16_at(p, 0x5c)))
        .collect();
    format!(
        "phys {} radius {radius} ({}) | {} powered, flags [{}] | {} points (powered/node/friction) [{}]",
        t.name,
        if radius > 0.0 { "positive" } else { "zero or negative" },
        powered.len(),
        pflags.join(" "),
        points.len(),
        pts.join(" ")
    )
}

fn data<'a>(map: &'a H1Map, t: &Tag) -> &'a [u8] {
    map.tag_data(t).unwrap_or_else(|e| panic!("{}: {e}", t.name))
}

#[test]
#[ignore = "needs the Halo 1 disc (H1_ISO)"]
fn h1_census() {
    let Some(iso) = iso_path() else { return };
    let mut x = xiso::Xiso::open(File::open(&iso).unwrap()).unwrap();
    let disc = h1map::disc::Disc::open(&mut x).unwrap();
    // name -> (row, maps it is on)
    let mut vehicles: BTreeMap<String, Vec<(String, Vec<String>)>> = BTreeMap::new();
    let mut bipeds: BTreeMap<String, Vec<(String, Vec<String>)>> = BTreeMap::new();
    let mut materials: Vec<String> = Vec::new();
    let note = |set: &mut BTreeMap<String, Vec<(String, Vec<String>)>>, name: &str, row: String, map: &str| {
        let rows = set.entry(name.to_string()).or_default();
        match rows.iter_mut().find(|(r, _)| *r == row) {
            Some((_, maps)) => maps.push(map.to_string()),
            None => rows.push((row, vec![map.to_string()])),
        }
    };
    for e in &disc.maps {
        let stem = h1map::disc::map_stem(e).to_string();
        let map = match disc.read_map(&mut x, &stem) {
            Ok(m) => m,
            Err(err) => {
                say(format!("{stem}: not read ({err})"));
                continue;
            }
        };
        for t in map.tags() {
            if t.external || t.data.is_none() {
                continue;
            }
            if t.group == Group::new(b"vehi") {
                let d = data(&map, t);
                let row = format!(
                    "type {} flags {:#010x} | {}",
                    u16_at(d, VEHI_TYPE),
                    u32_at(d, VEHI_FLAGS),
                    phys_row(&map, u32_at(d, OBJE_PHYS_ID))
                );
                note(&mut vehicles, &t.name, row, &stem);
            } else if t.group == Group::new(b"bipd") {
                let d = data(&map, t);
                let phys = u32_at(d, OBJE_PHYS_ID);
                let row = format!(
                    "flags {:#010x} | {}",
                    u32_at(d, BIPD_FLAGS),
                    if phys == u32::MAX { "no phys".into() } else { phys_row(&map, phys) }
                );
                note(&mut bipeds, &t.name, row, &stem);
            } else if t.group == Group::new(b"matg") {
                let d = data(&map, t);
                let count = u32_at(d, MATG_MATERIALS);
                let ok = map
                    .block(Block { count, address: u32_at(d, MATG_MATERIALS + 4) }, MATG_MATERIAL_LEN)
                    .is_ok();
                materials.push(format!("{stem}: matg {} materials {count} x {MATG_MATERIAL_LEN:#x} (in the tag data: {ok})", t.name));
            }
        }
    }
    say(format!("census: {} maps", disc.maps.len()));
    let mut by_type: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, rows) in &vehicles {
        for (row, maps) in rows {
            say(format!("vehi {name} [{}]: {row}", maps.join(" ")));
            let ty = row.split(" flags").next().unwrap().to_string();
            by_type.entry(ty).or_default().push(name.clone());
        }
        if rows.len() > 1 {
            say(format!("vehi {name}: {} different rows across maps", rows.len()));
        }
    }
    for (ty, names) in &by_type {
        say(format!("{ty}: {}", names.join(", ")));
    }
    for (name, rows) in &bipeds {
        for (row, maps) in rows {
            say(format!("bipd {name} [{}]: {row}", maps.join(" ")));
        }
    }
    for m in &materials {
        say(m.clone());
    }
    assert!(!vehicles.is_empty(), "the disc holds vehicles");
}
