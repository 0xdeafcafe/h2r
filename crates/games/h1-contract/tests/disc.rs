//! Every shader tag of the owner's Halo 1 disc (`$H1_ISO`) and of Custom
//! Edition maps (`$H1_CE_DIR`, with the shared resource maps beside them)
//! against `h1_contract::shaders` (docs/engine/native-render/h1-shaders.md,
//! slice 2). Only counts and offsets are printed on a failure.
//!
//! ```text
//! cargo xtask test -p h1-contract --disc -E 'test(every_shader)'
//! H1_CE_DIR=.../h1pc cargo xtask test -p h1-contract --disc -E 'test(ce_shader)'
//! ```
//!
//! For every tag of the nine groups: the layout reads with no refusal; the
//! type word at `+0x24` is the group's for the map's origin; the tag's first
//! block starts where the root ends; and no reference or block the layout
//! does not name is in the root or in any element of a block it does (a
//! scan over every 4-aligned window: a reference is a window naming a group
//! of the map and a tag of that group or none, a block a small count and an
//! address inside the tag's own data).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, Cursor};

use h1_contract::shaders::{
    self as shaders, BLOCK_LEN, BlockField, BlockShape, Group, Origin, REF_LEN, Ref, TYPE_WORD,
};
use h1_map::{Group as H1Group, H1Map};

fn resolver<'a>(h1: &'a H1Map) -> impl Fn(BlockField, usize) -> Option<&'a [u8]> + 'a {
    move |b, stride| {
        h1.block(
            h1_map::Block {
                count: b.count,
                address: b.address,
            },
            stride,
        )
        .ok()
    }
}

/// What a scan of one region found that the layout does not name.
fn scan(
    h1: &H1Map,
    groups: &BTreeSet<[u8; 4]>,
    tag: &h1_map::Tag,
    region: &[u8],
    base: usize,
    refs: &[usize],
    blocks: &[usize],
    out: &mut Vec<String>,
) {
    let word = |at: usize| u32::from_le_bytes(region[at..at + 4].try_into().unwrap());
    let own = tag.data_address;
    let len = h1.tag_data(tag).map_or(0, <[u8]>::len) as u32;
    let mut at = 0;
    while at + REF_LEN <= region.len() {
        if !refs.contains(&at)
            && let Some(r) = Ref::read(region, at)
            && r.group.iter().all(|b| (0x20..0x7f).contains(b))
            && groups.contains(&r.group)
            && word(at + 8) < 512
            && (r.is_null()
                || h1.tag(h1_map::TagId(r.id)).is_ok_and(|t| {
                    let g = t.group.0.to_be_bytes();
                    g == r.group || (r.group == *b"shdr" && Group::from_code(&g).is_some())
                }))
        {
            out.push(format!("{} {}: a reference at +{:#x}", tag.group, tag.name, base + at));
        }
        at += 4;
    }
    let mut at = 0;
    while at + BLOCK_LEN <= region.len() {
        let (count, address) = (word(at), word(at + 4));
        if !blocks.contains(&at)
            && (1..=256).contains(&count)
            && address > own
            && address - own < len
            && address % 4 == 0
        {
            out.push(format!("{} {}: a block at +{:#x}", tag.group, tag.name, base + at));
        }
        at += 4;
    }
}

#[derive(Default)]
struct Census {
    tags: BTreeMap<Group, usize>,
    problems: Vec<String>,
}

fn check_map(h1: &H1Map, origin: Origin, census: &mut Census) {
    let groups: BTreeSet<[u8; 4]> = h1.tags().iter().map(|t| t.group.0.to_be_bytes()).collect();
    let resolve = resolver(h1);
    for tag in h1.tags() {
        let Some(group) = Group::from_code(&tag.group.0.to_be_bytes()) else {
            continue;
        };
        *census.tags.entry(group).or_default() += 1;
        let at = |why: String| format!("{group} {}: {why}", tag.name);
        let d = match h1.tag_data(tag) {
            Ok(d) => d,
            Err(e) => {
                census.problems.push(at(e.to_string()));
                continue;
            }
        };
        if let Err(e) = shaders::check(group, d, &resolve) {
            census.problems.push(at(e.to_string()));
            continue;
        }
        let word = u16::from_le_bytes([d[TYPE_WORD], d[TYPE_WORD + 1]]);
        if group.type_word(origin) != Some(word) {
            census.problems.push(at(format!("type word {word}, not {:?}", group.type_word(origin))));
        }
        let shape = group.shape();
        // The first block's elements follow the root.
        let first = shape
            .blocks
            .iter()
            .filter_map(|b| BlockField::read(d, b.at).filter(|f| f.count > 0))
            .map(|f| f.address)
            .min();
        match first {
            Some(a) if a != tag.data_address + group.root_len() as u32 => {
                census.problems.push(at(format!(
                    "the first block is at root + {:#x}, the root is {:#x}",
                    a - tag.data_address,
                    group.root_len()
                )));
            }
            None if d.len() != group.root_len() => {
                census.problems.push(at(format!(
                    "no block, {:#x} bytes, the root is {:#x}",
                    d.len(),
                    group.root_len()
                )));
            }
            _ => {}
        }
        // Nothing the layout does not name, in the root and each element.
        let refs: Vec<usize> = shape.refs.iter().map(|s| s.at).collect();
        let blocks: Vec<usize> = shape.blocks.iter().map(|b| b.at).collect();
        scan(
            h1,
            &groups,
            tag,
            &d[shaders::HEADER_LEN..group.root_len()],
            shaders::HEADER_LEN,
            &refs.iter().map(|a| a - shaders::HEADER_LEN).collect::<Vec<_>>(),
            &blocks.iter().map(|a| a - shaders::HEADER_LEN).collect::<Vec<_>>(),
            &mut census.problems,
        );
        for b in shape.blocks {
            let field = BlockField::read(d, b.at).unwrap();
            if field.count == 0 {
                continue;
            }
            let BlockShape { stride, refs, blocks, .. } = *b;
            let elements = resolve(field, stride).unwrap();
            for (i, e) in elements.chunks_exact(stride).enumerate() {
                scan(
                    h1,
                    &groups,
                    tag,
                    e,
                    i * stride,
                    &refs.iter().map(|s| s.at).collect::<Vec<_>>(),
                    &blocks.iter().map(|b| b.at).collect::<Vec<_>>(),
                    &mut census.problems,
                );
            }
        }
    }
}

fn report(origin: &str, census: &Census) -> String {
    let counts: Vec<String> = census.tags.iter().map(|(g, n)| format!("{g} {n}")).collect();
    format!(
        "{origin}: {}; {} problems, first {:?}",
        counts.join(", "),
        census.problems.len(),
        census.problems.iter().take(8).collect::<Vec<_>>()
    )
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn every_shader_tag_of_the_disc_reads_and_names_only_what_the_layout_names() {
    let path = std::env::var("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let mut census = Census::default();
    for e in &disc.maps.clone() {
        let h1 = H1Map::from_reader(Cursor::new(iso.read(e).unwrap())).unwrap().with_bump_palette(disc.bump_palette.clone().ok());
        check_map(&h1, Origin::Xbox, &mut census);
    }
    let text = report("disc", &census);
    assert!(census.problems.is_empty(), "{text}");
    // Every group the Xbox executable draws is on the disc; `scex` is not.
    for g in Group::ALL {
        let n = census.tags.get(&g).copied().unwrap_or(0);
        assert_eq!(n > 0, g != Group::ChicagoExtended, "{text}");
    }
    println!("{text}");
}

#[test]
#[ignore = "reads Custom Edition maps ($H1_CE_DIR)"]
fn ce_shader_tags_read_with_the_pc_type_numbering() {
    let dir = std::path::PathBuf::from(std::env::var("H1_CE_DIR").expect("set H1_CE_DIR"));
    let mut census = Census::default();
    let mut maps = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        let stem = p.file_stem().unwrap().to_string_lossy().to_string();
        if ["bitmaps", "sounds", "loc"].contains(&stem.as_str())
            || p.extension().is_none_or(|x| x != "map")
        {
            continue;
        }
        let h1 = H1Map::open_ce(&p, &dir).unwrap();
        check_map(&h1, Origin::Ce, &mut census);
        maps += 1;
    }
    let text = report("ce", &census);
    assert!(maps > 0, "no map in {}", dir.display());
    assert!(census.problems.is_empty(), "{text}");
    assert!(census.tags.get(&Group::ChicagoExtended).copied().unwrap_or(0) > 0, "{text}");
    let _ = H1Group::new(b"scex");
    println!("{text}");
}

/// Independent of the reader's field constants. The two half-tile phases
/// distinguish the UV words from the adjacent speed and repeat count.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn b30_water_reads_all_four_moving_ripples() {
    use shaders::water::{self, Ripple};

    let path = std::env::var("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let entry = disc.maps.iter().find(|e| e.path.eq_ignore_ascii_case("/maps/b30.map")).unwrap();
    let map = H1Map::from_reader(Cursor::new(iso.read(entry).unwrap())).unwrap();
    let tag = map.tags().iter().find(|t| t.group == H1Group::new(b"swat")).unwrap();
    let data = map.tag_data(tag).unwrap();
    let block = water::ripples(data, &resolver(&map)).unwrap().unwrap();
    assert_eq!(u16::from_le_bytes(data[water::RIPPLE_MIPS..][..2].try_into().unwrap()), 4);
    for (at, expected) in [(water::RIPPLE_FADE, 0.9), (water::RIPPLE_BIAS, 0.6)] {
        assert_eq!(f32::from_le_bytes(data[at..][..4].try_into().unwrap()), expected);
    }
    let [facing, grazing] = water::reflection_ramp(data).unwrap();
    assert_eq!(grazing, [1.0; 4]);
    for (v, expected) in facing.into_iter().zip([77.0 / 255.0, 130.0 / 255.0, 124.0 / 255.0, 0.1]) {
        assert!((v - expected).abs() < 0.00001);
    }
    let layers = Ripple::read_all(block);
    let expected = [
        (0.0, 0.03, [0.0, 0.0]),
        (120.0, 0.02, [0.0, 0.5]),
        (90.0, 0.05, [0.5, 0.0]),
        (-90.0, 0.025, [0.0, 0.0]),
    ];
    assert_eq!(layers.len(), expected.len());
    for (layer, (degrees, speed, offset)) in layers.iter().zip(expected) {
        assert!((layer.angle.to_degrees() - degrees).abs() < 0.001);
        assert_eq!((layer.contribution, layer.velocity, layer.offset, layer.repeats),
                   (0.3, speed, offset, 1));
    }
}
