//! Every `vehi` and `bipd` of the owner's Halo 1 disc (`$H1_ISO`) against
//! `h1_contract::physics` (docs/games/h1/physics.md, slice 3). Only
//! counts, offsets and names are printed.
//!
//! ```text
//! cargo xtask test -p h1-contract --disc -E 'test(h1_physics)'
//! ```
//!
//! For each: the entry builds through `entry::from_halo1` (every part's
//! reader, the positive-radius and type checks) or fails with a named
//! error; the root is the length the layout says (the first block of the
//! tag starts where it ends); no reference or block the layout does not
//! name sits in a part's span or in a kept element; and each part keeps
//! every byte of its span but the map's words it clears.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, Cursor};

use h1_contract::physics::entry::{self, Kind, Sources};
use h1_contract::physics::{self as physics, BLOCK_LEN, BlockField, NULL_ID, REF_LEN, biped, materials, phys, unit, vehicle};
use h1_map::{Group as H1Group, H1Map, Tag};

fn resolver<'a>(h1: &'a H1Map) -> impl Fn(BlockField, usize) -> Option<&'a [u8]> + 'a {
    move |b, stride| h1.block(h1_map::Block { count: b.count, address: b.address }, stride).ok()
}

fn word(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}

/// The data of the tag a reference at `at` of `d` names.
fn target<'a>(h1: &'a H1Map, d: &[u8], at: usize) -> Option<&'a Tag> {
    let id = word(d, at + 12);
    (id != NULL_ID).then(|| h1.tag(h1_map::TagId(id)).ok()).flatten()
}

/// Reference-like and block-like windows of `region` (at `base` in the
/// tag) that the layout does not name.
fn scan(h1: &H1Map, groups: &BTreeSet<[u8; 4]>, tag: &Tag, region: &[u8], base: usize, refs: &[usize], blocks: &[usize]) -> Vec<String> {
    let mut out = Vec::new();
    let own = tag.data_address;
    let len = h1.tag_data(tag).map_or(0, <[u8]>::len) as u32;
    let mut at = 0;
    while at + REF_LEN <= region.len() {
        let g = word(region, at).to_be_bytes();
        let id = word(region, at + 12);
        if !refs.contains(&at)
            && groups.contains(&g)
            && word(region, at + 8) < 512
            && (id == NULL_ID || h1.tag(h1_map::TagId(id)).is_ok_and(|t| t.group.0.to_be_bytes() == g))
        {
            out.push(format!("{} {}: a reference at +{:#x}", tag.group, tag.name, base + at));
        }
        at += 4;
    }
    let mut at = 0;
    while at + BLOCK_LEN <= region.len() {
        let (count, address) = (word(region, at), word(region, at + 4));
        if !blocks.contains(&at) && (1..=256).contains(&count) && address > own && address - own < len && address % 4 == 0 {
            out.push(format!("{} {}: a block at +{:#x}", tag.group, tag.name, base + at));
        }
        at += 4;
    }
    out
}

/// The smallest address of a block-like window in the first `root` bytes
/// of `d` pointing into the tag, from the tag's start.
fn first_block(tag: &Tag, d: &[u8], root: usize) -> Option<u32> {
    (0..root.min(d.len()) - BLOCK_LEN)
        .step_by(4)
        .filter_map(|at| {
            let (count, address) = (word(d, at), word(d, at + 4));
            ((1..=4096).contains(&count) && address >= tag.data_address && address - tag.data_address < d.len() as u32)
                .then(|| address - tag.data_address)
        })
        .min()
}

#[derive(Default)]
struct Census {
    /// Per tag name: kind, type word or biped flags, radius sign, powered
    /// and mass point counts.
    seen: BTreeMap<String, String>,
    errors: BTreeMap<String, String>,
    problems: Vec<String>,
    maps: usize,
}

fn check_map(h1: &H1Map, census: &mut Census) {
    let groups: BTreeSet<[u8; 4]> = h1.tags().iter().map(|t| t.group.0.to_be_bytes()).collect();
    let resolve = resolver(h1);
    let Some(matg) = h1.tags().iter().find(|t| t.group == H1Group::new(b"matg")) else {
        census.problems.push(format!("{}: no matg", h1.header().name));
        return;
    };
    let matg = h1.tag_data(matg).unwrap();
    for tag in h1.tags() {
        let code = tag.group.0.to_be_bytes();
        let kind = match &code {
            b"vehi" => Kind::Vehicle,
            b"bipd" => Kind::Biped,
            _ => continue,
        };
        let Ok(d) = h1.tag_data(tag) else { continue };
        let root = if kind == Kind::Vehicle { 0x3f0 } else { biped::END };
        match first_block(tag, d, root) {
            Some(a) if (a as usize) < root => {
                census.problems.push(format!("{code:?} {}: a block's elements at +{a:#x}, inside the root", tag.name))
            }
            _ => {}
        }
        let phys_tag = (kind == Kind::Vehicle || word(d, 0x80 + 12) != NULL_ID).then(|| target(h1, d, 0x80)).flatten();
        let model = target(h1, d, 0x28);
        let phys_data = phys_tag.map(|t| h1.tag_data(t).unwrap());
        let graph = (kind == Kind::Vehicle).then(|| target(h1, d, 0x38)).flatten().map(|g| h1.tag_data(g).unwrap());
        let s = Sources { object: d, phys: phys_data, model: model.map(|m| h1.tag_data(m).unwrap()), matg, graph };
        // The spans hold nothing the layout does not name.
        let (span, refs, blocks): (std::ops::Range<usize>, Vec<usize>, Vec<usize>) = match kind {
            Kind::Vehicle => (vehicle::START..vehicle::END, vec![], vec![]),
            Kind::Biped => (biped::START..biped::END, vec![biped::UNUSED_DAMAGE, biped::FOOTSTEPS], vec![biped::CONTACT_POINTS]),
        };
        census.problems.extend(scan(h1, &groups, tag, &d[span.clone()], span.start, &refs, &blocks));
        census.problems.extend(scan(h1, &groups, tag, &d[unit::START..unit::END], unit::START, &unit::REFS, &unit::BLOCKS));
        if let Some(p) = phys_tag {
            let pd = h1.tag_data(p).unwrap();
            census.problems.extend(scan(h1, &groups, p, &pd[..phys::ROOT_LEN], 0, &[], &phys::KEPT.map(|k| k.0)));
            if let Some(a) = first_block(p, pd, phys::ROOT_LEN).filter(|&a| a as usize != phys::ROOT_LEN) {
                census.problems.push(format!("phys {}: the first block at +{a:#x}", p.name));
            }
        }
        let row = match entry::from_halo1(kind, &s, &resolve) {
            Ok(e) => {
                let r = e.read().unwrap();
                // Every byte of the spans is kept but the cleared words.
                if kind == Kind::Vehicle {
                    assert_eq!(e.words, d[vehicle::START..vehicle::END], "{}", tag.name);
                }
                let p = r.phys.as_ref();
                format!(
                    "{} {} radius {} powered {} points {} nodes {} seats {}",
                    match kind {
                        Kind::Vehicle => "vehi",
                        Kind::Biped => "bipd",
                    },
                    match (&r.vehicle, &r.biped) {
                        (Some(v), _) => format!("type {:?} flags {:#x}", v.kind, v.flags),
                        (_, Some(b)) => format!("flags {:#x} contacts {}", b.flags, b.contact_points.len()),
                        _ => unreachable!(),
                    },
                    p.map_or("none".into(), |p| format!("{:?}", p.radius.signum())),
                    p.map_or(0, |p| p.powered.len()),
                    p.map_or(0, |p| p.points.len()),
                    r.nodes.len(),
                    r.unit.seats,
                )
            }
            Err(e) => {
                census.errors.insert(tag.name.clone(), e.to_string());
                continue;
            }
        };
        if let Some(old) = census.seen.get(&tag.name)
            && *old != row
        {
            census.problems.push(format!("{}: differs between maps: {old} / {row}", tag.name));
        }
        census.seen.insert(tag.name.clone(), row);
    }
    // The material rows (the `ui` map's `matg` has none).
    if word(matg, materials::MATG_MATERIALS) != 0 {
        match materials::part(matg, &resolve) {
            Ok(part) => assert_eq!(materials::read(&part).unwrap().len(), materials::TYPES),
            Err(e) => census.problems.push(format!("{} matg: {e}", h1.header().name)),
        }
    }
    census.maps += 1;
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn h1_physics_every_disc_vehicle_and_biped_reads() {
    let Ok(path) = std::env::var("H1_ISO") else {
        eprintln!("SKIPPED: set H1_ISO");
        return;
    };
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let mut census = Census::default();
    let mut terrain = None;
    for e in &disc.maps.clone() {
        let Ok(h1) = H1Map::from_reader(Cursor::new(iso.read(e).unwrap())) else { continue };
        check_map(&h1, &mut census);
        if terrain.is_none()
            && let Some(m) = h1.tags().iter().find(|t| t.group == H1Group::new(b"matg"))
            && word(h1.tag_data(m).unwrap(), materials::MATG_MATERIALS) != 0
        {
            let part = materials::part(h1.tag_data(m).unwrap(), &resolver(&h1)).unwrap();
            terrain = Some(materials::read(&part).unwrap());
        }
    }
    for (name, row) in &census.seen {
        println!("{name}: {row}");
    }
    for (name, e) in &census.errors {
        println!("{name}: ERROR {e}");
    }
    if let Some(t) = terrain {
        for (i, r) in t.iter().enumerate() {
            println!("material {i}: {r:?}");
        }
    }
    println!("{} maps, {} tags, {} named errors, {} problems", census.maps, census.seen.len(), census.errors.len(), census.problems.len());
    let _ = physics::Error::Entry("");
    assert!(census.problems.is_empty(), "{:#?}", census.problems);
}
