//! A longer list of materials in an invented level whose structure is in its
//! own part of the file, as retail maps are laid out.
use super::*;
use map::build::{Block, BspField, FixupKind, TagPayload, TagSet};
use std::io::Cursor;

const LEAVES: usize = 24;

fn element(shader: u32) -> Element {
    let mut e = [0; ELEMENT];
    e[..8].fill(0xff);
    e[8..12].copy_from_slice(&FourCC(*b"shad").as_u32().to_le_bytes());
    e[12..16].copy_from_slice(&shader.to_le_bytes());
    e
}

/// The per-leaf block's bytes, none of them alike.
fn leaves() -> Vec<u8> {
    (0..LEAVES * LEAF_SIZE).map(|i| i as u8).collect()
}

/// A structure that lists two materials, with a per-leaf block of `LEAVES`
/// and a visibility code of eight bytes.
fn level() -> (Vec<u8>, TagId) {
    let mut set = TagSet::new(map::CacheType::Multiplayer, "invented", r"levels\test\listed");
    for g in [b"scnr", b"sbsp"] {
        set.add_group(FourCC(*g), None, None);
    }
    let scenario = set.add_tag(FourCC(*b"scnr"), r"levels\test\listed", TagPayload::Empty).unwrap();
    set.scenario = scenario;
    let mut root = Block::zeroed(0x290);
    root.block(LIST_FIELD as u32, 2, Block::new([element(1), element(2)].concat()));
    root.block(LEAVES_FIELD as u32, LEAVES as u32, Block::new(leaves()));
    root.block(MOPP_FIELD as u32, 8, Block::new(vec![7; 8]));
    let bsp = set.add_tag(FourCC(*b"sbsp"), r"levels\test\listed", TagPayload::Built(root)).unwrap();
    let section = set.add_bsp(bsp, None);
    let mut entry = Block::zeroed(0x44);
    for (at, field) in [(0, BspField::FileOffset), (4, BspField::Size), (8, BspField::Address)] {
        entry.fixup(at, FixupKind::Bsp { section, field });
    }
    entry.tag_ref(0x10, bsp).tag_ref(0x18, TagId::NULL);
    let mut scnr = Block::zeroed(0x3e0);
    scnr.block(0x210, 1, entry);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(scnr);
    (set.build().unwrap().0, bsp)
}

fn open(bytes: &[u8]) -> Map<Cursor<Vec<u8>>> {
    Map::from_reader(Cursor::new(bytes.to_vec())).unwrap()
}

/// `w` in the map, as the save writes it.
fn saved(bytes: &[u8], w: &LevelWrites) -> Vec<u8> {
    let mut map = open(bytes);
    let mut e = map.edit();
    for p in &w.patches {
        e.patch_bsp(p.space.unwrap(), p.address, &p.bytes).unwrap();
    }
    for g in &w.grown {
        let at = e.append_metadata(&g.bytes, g.align).unwrap();
        let pair = [g.count.to_le_bytes(), at.to_le_bytes()].concat();
        e.patch_bsp(g.pair_space.unwrap(), g.pair, &pair).unwrap();
    }
    let mut out = Cursor::new(Vec::new());
    e.write_to(&mut out).unwrap();
    out.into_inner()
}

/// The block at `field`: its bytes, and whether they are in the structure's
/// own part of the file.
fn block(bytes: &[u8], bsp: TagId, field: usize, stride: usize) -> (Vec<u8>, bool) {
    let mut map = open(bytes);
    let space = map.tag(bsp).unwrap().location.unwrap().space;
    let root = map.read_tag_bytes(bsp).unwrap();
    let (bytes, at) = read_at(&mut map, space, u32_at(&root, field + 4), u32_at(&root, field) as usize * stride).unwrap();
    (bytes, at == Some(space))
}

#[test]
fn a_longer_list_stays_in_the_structure_and_keeps_every_number() {
    let (bytes, bsp) = level();
    let added = [element(3), element(4)];
    let w = lengthen(&mut open(&bytes), bsp, &added, &Taken::default()).unwrap();
    assert_eq!(w.grown.iter().map(|g| g.name).collect::<Vec<_>>(), ["leaf_clusters"], "the code is too short to take it");
    let out = saved(&bytes, &w);
    let list = [element(1), element(2), element(3), element(4)].concat();
    assert_eq!(block(&out, bsp, LIST_FIELD, ELEMENT), (list, true), "where all that reads a level looks");
    assert_eq!(block(&out, bsp, LEAVES_FIELD, LEAF_SIZE), (leaves(), false), "written again in the metadata");
    assert_eq!(block(&out, bsp, MOPP_FIELD, 1), (vec![7; 8], true));
}

#[test]
fn a_block_the_save_moves_already_gives_its_place_and_one_it_changes_does_not() {
    let (bytes, bsp) = level();
    let mut map = open(&bytes);
    let at = map.tag(bsp).unwrap().location.unwrap();
    let pair = at.address + LEAVES_FIELD as u32;
    let moved = Taken { moved: vec![(Some(at.space), pair)], ..Taken::default() };
    let w = lengthen(&mut map, bsp, &[element(3)], &moved).unwrap();
    assert!(w.grown.is_empty() && w.patches.len() == 2);

    let root = map.read_tag_bytes(bsp).unwrap();
    let leaf = u32_at(&root, LEAVES_FIELD + 4) + 9;
    let changed = Taken { patched: vec![(Some(at.space), leaf..leaf + 1)], ..Taken::default() };
    let why = lengthen(&mut map, bsp, &[element(3)], &changed).unwrap_err().to_string();
    assert!(why.contains("lists 2 materials and has no room for 1 more"), "{why}");
}
