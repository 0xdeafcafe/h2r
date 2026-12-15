//! Synthetic exports: invented tags and bytes only.
use std::io::Cursor;

use map::build::{Block, FixupKind, TagPayload, TagSet};
use map::target::{is_retail_group, retail_groups};
use map::{CacheTarget, CacheType, Error, FourCC, Map, TagId};

use super::*;
use crate::defs::{Defs, EXTENSION_SIGNATURE};

fn cc(s: &[u8; 4]) -> FourCC {
    FourCC(*s)
}

fn put(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn read(bytes: &[u8]) -> Map<Cursor<&[u8]>> {
    Map::from_reader(Cursor::new(bytes)).expect("the map reads")
}

const CRATE: &str = "invented\\crate";

/// Globals, a scenario with `equipment` netgame equipment entries, and a
/// crate whose root is retail's: a null reference at `+0x10`, the empty
/// word pair at `+0xa4`.
fn retail_like(equipment: u32) -> TagSet {
    let mut set = TagSet::new(CacheType::Multiplayer, "tiny", "invented\\scenarios\\tiny");
    set.groups = retail_groups();
    set.strings = vec![Some(String::new())];
    let globals = set
        .add_tag(cc(b"matg"), "globals\\globals", TagPayload::Built(Block::zeroed(0x40)))
        .unwrap();
    let mut scen = Block::zeroed(0x3e0);
    scen.block(0x120, equipment, Block::zeroed(equipment as usize * 0x90));
    let scenario = set
        .add_tag(cc(b"scnr"), "invented\\scenarios\\tiny", TagPayload::Built(scen))
        .unwrap();
    let mut root = Block::zeroed(0xc0);
    root.tag_ref(0x10, TagId::NULL);
    set.add_tag(cc(b"bloc"), CRATE, TagPayload::Built(root)).unwrap();
    set.scenario = scenario;
    set.globals = globals;
    set
}

/// `set` built, then rebuilt with a byte in its index tail, as a retail
/// map's is: tags added to it cannot grow the entries in place.
fn with_live_tail(set: &TagSet) -> Vec<u8> {
    let (bytes, _) = set.build().unwrap();
    let mut set = TagSet::from_map(&mut read(&bytes)).unwrap();
    let p = set.pinned.as_mut().unwrap();
    let end = p.index_entries_end as usize;
    p.index[end] = 0x5a;
    set.build().unwrap().0
}

fn pinned_mut<'a>(set: &'a mut TagSet, group: &[u8; 4], name: &str) -> &'a mut Vec<u8> {
    let id = set.find(cc(group), name).unwrap();
    match &mut set.tag_mut(id).unwrap().payload {
        TagPayload::Pinned { bytes, .. } => bytes,
        other => panic!("{name} is not pinned: {other:?}"),
    }
}

/// `base` as this engine extends it: a cloud tag and a Halo 1 movement
/// entry of our own groups, the crate naming both.
fn extended(base: &[u8]) -> (TagSet, TagId, TagId) {
    let mut set = TagSet::from_map(&mut read(base)).unwrap();
    set.add_group(cc(b"clds"), None, None);
    set.add_group(cc(b"h1mv"), None, None);
    let clouds = set
        .add_tag(cc(b"clds"), "sky\\clouds", TagPayload::Built(Block::new(vec![0x11; 0x124])))
        .unwrap();
    let entry = set
        .add_tag(cc(b"h1mv"), "halo1\\crate", TagPayload::Built(Block::new(vec![0x22; 0x3c])))
        .unwrap();
    let root = pinned_mut(&mut set, b"bloc", CRATE);
    put(root, 0x10, cc(b"clds").as_u32());
    put(root, 0x14, clouds.0);
    put(root, 0xa4, MARKS[0]);
    put(root, 0xa8, entry.0);
    (set, clouds, entry)
}

/// A map's index and tag memory: every byte from the index to the end.
fn tag_memory(bytes: &[u8]) -> &[u8] {
    let at = u32::from_le_bytes(bytes[0x10..0x14].try_into().unwrap()) as usize;
    &bytes[at..]
}

/// Every tag as (group and name, datum).
fn listing(bytes: &[u8]) -> Vec<(String, u32)> {
    read(bytes)
        .tags()
        .iter()
        .map(|t| (format!("{}.{}", t.name.as_deref().unwrap_or("?"), t.group), t.id.0))
        .collect()
}

#[test]
fn a_retail_map_that_gained_our_tags_exports_back_to_its_tag_memory() {
    let base = with_live_tail(&retail_like(3));
    let (set, _, _) = extended(&base);
    let (port, layout) = set.build().unwrap();
    assert!(layout.index_in_metadata > 0, "the entries moved into the metadata");
    assert_ne!(port, base);

    let out = export_map(&port, CacheTarget::Xbox).unwrap();
    // The index and every byte of tag memory are the retail map's. The
    // file before them keeps the source's layout: the name tables a build
    // moved stay where it put them.
    let (got, want) = (tag_memory(&out.bytes), tag_memory(&base));
    let first = got.iter().zip(want).position(|(a, b)| a != b);
    assert!(got == want, "tag memory differs at {first:x?}: {:#x} bytes, retail {:#x}", got.len(), want.len());
    assert_eq!(listing(&out.bytes), listing(&base));
    assert_eq!(read(&out.bytes).strings(), read(&base).strings());
    read(&out.bytes).validate_checksum().unwrap();
    let r = &out.report;
    let names: Vec<String> = r.removed.iter().map(|x| x.tag.to_string()).collect();
    assert_eq!(names, ["sky\\clouds.clds", "halo1\\crate.h1mv"]);
    assert_eq!(r.removed[0].bytes, 0x124);
    assert_eq!(r.groups, [cc(b"clds"), cc(b"h1mv")]);
    assert_eq!(r.cleared.len(), 1);
    assert_eq!(r.cleared[0].from.as_ref().unwrap().to_string(), format!("{CRATE}.bloc"));
    assert_eq!(r.cleared[0].to.len(), 2);
    assert!(r.suspect.is_empty() && r.areas.is_empty() && r.refused.is_empty());
    assert!(r.stale_index > 0, "the moved entry table left the metadata");
    assert!(!r.is_clean());
}

#[test]
fn a_retail_map_exports_unchanged_and_clean() {
    let base = with_live_tail(&retail_like(100));
    let out = export_map(&base, CacheTarget::Xbox).unwrap();
    assert!(out.bytes == base);
    assert!(out.report.is_clean());
    assert_eq!((out.report.stale_index, out.report.freed), (0, 0));
    assert!(survey_map(&base, CacheTarget::Xbox).unwrap().is_clean());
}

#[test]
fn the_port_target_gives_the_source_back_and_the_vista_mcc_targets_are_refused() {
    let base = with_live_tail(&retail_like(3));
    let (port, _) = extended(&base).0.build().unwrap();
    // Records after the map's end stay with a map for this engine.
    let out = export_map(&port, CacheTarget::Port).unwrap();
    assert!(out.bytes == port && out.layout.is_none() && out.report.is_clean());
    for pc in [CacheTarget::Vista, CacheTarget::Mcc] {
        match export_map(&port, pc) {
            Err(Error::Unsupported(why)) => assert!(why.contains("vista_mcc_tags::export"), "{why}"),
            other => panic!("{other:?}"),
        }
    }
    let mut damaged = port.clone();
    let last = damaged.len() - 1;
    damaged[last] ^= 0xff;
    assert!(export_map(&damaged, CacheTarget::Port).is_err(), "a bad checksum is refused");
}

#[test]
fn a_datum_with_no_group_or_mark_before_it_is_listed_and_left() {
    let base = with_live_tail(&retail_like(3));
    let (mut set, clouds, _) = extended(&base);
    put(pinned_mut(&mut set, b"matg", "globals\\globals"), 0x30, clouds.0);
    let report = export(&mut set, CacheTarget::Xbox).unwrap();
    assert_eq!(report.suspect.len(), 1);
    let s = &report.suspect[0];
    assert_eq!((s.offset, s.to.group), (0x30, cc(b"clds")));
    assert_eq!(s.from.as_ref().unwrap().group, cc(b"matg"));
    assert_eq!(word(pinned_mut(&mut set, b"matg", "globals\\globals"), 0x30), clouds.0);
    // The crate's two references went all the same.
    let root = pinned_mut(&mut set, b"bloc", CRATE);
    assert_eq!(root[0x10..0x18], [0xff; 8]);
    assert_eq!(root[0xa4..0xac], [0; 8]);
}

#[test]
fn a_built_tags_fixups_to_removed_tags_go_null() {
    let mut set = retail_like(3);
    set.add_group(cc(b"clds"), None, None);
    set.add_group(cc(b"h1mv"), None, None);
    let clouds = set.add_tag(cc(b"clds"), "sky\\clouds", TagPayload::Built(Block::zeroed(0x124))).unwrap();
    let entry = set.add_tag(cc(b"h1mv"), "halo1\\thing", TagPayload::Built(Block::zeroed(0x3c))).unwrap();
    let mut inner = Block::zeroed(0x10);
    inner.tag_ref(0, clouds).tag_id(8, clouds);
    let mut root = Block::zeroed(0x4c);
    root.tag_ref(0x10, clouds).block(0x18, 1, inner);
    root.put_u32(0x20, MARKS[0]).tag_id(0x24, entry);
    let thing = set.add_tag(cc(b"bitm"), "invented\\thing", TagPayload::Built(root)).unwrap();

    let report = export(&mut set, CacheTarget::Xbox).unwrap();
    assert_eq!(report.cleared.len(), 1);
    assert_eq!(report.cleared[0].to.len(), 4);
    assert_eq!(set.slots.len(), 6, "a slot emptied before a kept tag stays, null");
    assert!(set.slots[3].tag.is_none() && set.slots[3].name.is_none());
    assert!(set.groups.iter().all(|g| is_retail_group(g.class)));
    let TagPayload::Built(root) = &set.tag(thing).unwrap().payload else { panic!() };
    assert_eq!(root.bytes[0x20..0x28], [0; 8], "the mark and its datum");
    assert!(root.fixups.iter().all(|f| f.offset != 0x24));
    let refs: Vec<&FixupKind> = root.fixups.iter().map(|f| &f.kind).collect();
    assert!(matches!(refs[0], FixupKind::TagRef(TagId::NULL)));
    let FixupKind::Block { child, .. } = refs[1] else { panic!() };
    assert!(matches!(child.fixups[0].kind, FixupKind::TagRef(TagId::NULL)));
    assert!(matches!(child.fixups[1].kind, FixupKind::TagId(TagId::NULL)));

    let (bytes, _) = set.build().unwrap();
    let back = read(&bytes);
    assert_eq!(back.groups().len(), 119);
    assert_eq!(back.tags().len(), 4);
}

#[test]
fn an_array_of_a_kept_tag_inside_a_removed_tag_stops_the_export() {
    let mut set = retail_like(3);
    set.add_group(cc(b"clds"), None, None);
    let clouds = set.add_tag(cc(b"clds"), "sky\\clouds", TagPayload::Built(Block::zeroed(0x124))).unwrap();
    let mut root = Block::zeroed(0x4c);
    root.fixup(0x10, FixupKind::TagOffset { count: 1, tag: clouds, offset: 0x20 });
    set.add_tag(cc(b"bitm"), "invented\\thing", TagPayload::Built(root)).unwrap();
    assert!(matches!(export(&mut set, CacheTarget::Xbox), Err(Error::Invalid(_))));
}

/// The crate's root with its engine extension area: the signature, a
/// value and an array in the area.
fn extended_crate(set: &mut TagSet) -> (u32, u32) {
    let def = Defs::builtin().group(cc(b"bloc")).unwrap();
    let r = def.retail.expect("bloc has an engine extension");
    let end = def.h1.unwrap_or(def.size);
    assert!(end >= r + 0x18);
    let mut root = Block::zeroed(end as usize);
    root.tag_ref(0x10, TagId::NULL);
    root.put_u32(r as usize, EXTENSION_SIGNATURE).put_f32(r as usize + 4, 2.5);
    root.block(r + 8, 2, Block::new(vec![0x33; 8]));
    let id = set.find(cc(b"bloc"), CRATE).unwrap();
    set.tag_mut(id).unwrap().payload = TagPayload::Built(root);
    (r, end)
}

#[test]
fn a_built_roots_extension_area_is_cut_off() {
    let mut set = retail_like(3);
    let (r, end) = extended_crate(&mut set);
    let report = export(&mut set, CacheTarget::Xbox).unwrap();
    assert_eq!(report.areas.len(), 1);
    assert_eq!((report.areas[0].bytes, report.areas[0].cut), (end - r, true));
    let id = set.find(cc(b"bloc"), CRATE).unwrap();
    let TagPayload::Built(root) = &set.tag(id).unwrap().payload else { panic!() };
    assert_eq!(root.bytes.len(), r as usize);
    assert_eq!(root.fixups.len(), 1, "the retail reference stays, the area's array goes");
    // What retail's own map would be.
    assert!(set.build().unwrap().0 == retail_like(3).build().unwrap().0);
}

#[test]
fn a_pinned_roots_extension_area_is_zeroed_where_it_lies() {
    let mut set = retail_like(3);
    let (r, end) = extended_crate(&mut set);
    let (port, _) = set.build().unwrap();
    let mut set = TagSet::from_map(&mut read(&port)).unwrap();
    let report = export(&mut set, CacheTarget::Xbox).unwrap();
    assert_eq!(report.areas.len(), 1);
    assert_eq!((report.areas[0].bytes, report.areas[0].cut), (end - r, false));
    let root = pinned_mut(&mut set, b"bloc", CRATE);
    assert!(root[r as usize..end as usize].iter().all(|b| *b == 0));
    assert_eq!(root[0x10..0x18], [0xff; 8], "the retail part is as it was");
    assert_eq!(root[end as usize..], [0x33; 8], "the area's array keeps its place, unnamed");
    // A retail root is no area, whatever follows it.
    let mut plain = TagSet::from_map(&mut read(&retail_like(3).build().unwrap().0)).unwrap();
    assert!(export(&mut plain, CacheTarget::Xbox).unwrap().areas.is_empty());
}

#[test]
fn retails_bounds_hold_an_export() {
    // 101 netgame equipment entries: one more than retail keeps state for.
    let over = retail_like(101).build().unwrap().0;
    let report = survey_map(&over, CacheTarget::Xbox).unwrap();
    assert_eq!(report.refused.len(), 1);
    assert!(report.refused[0].contains("101 netgame equipment"), "{}", report.refused[0]);
    assert!(matches!(export_map(&over, CacheTarget::Xbox), Err(Error::Unsupported(_))));
    assert!(export_map(&over, CacheTarget::Port).is_ok(), "this engine holds 255");

    // Tag memory this engine loads and retail does not.
    let mut set = retail_like(3);
    let big = CacheTarget::Xbox.metadata_limit(CacheType::Multiplayer).unwrap() as usize;
    set.add_tag(cc(b"bitm"), "invented\\big", TagPayload::Built(Block::zeroed(big))).unwrap();
    let port = set.build().expect("this engine's bound holds it").0;
    let mut set = TagSet::from_map(&mut read(&port)).unwrap();
    export(&mut set, CacheTarget::Xbox).unwrap();
    assert_eq!(set.file_size_limit, Some(0x0500_0000));
    assert_eq!(set.metadata_limit, Some(big as u32));
    assert!(matches!(set.build(), Err(Error::TagMemory(_))));
}

#[test]
fn a_placement_block_past_retails_limit_holds_an_xbox_export() {
    // 257 vehicles: one more than the slots retail's mask gives them
    // (`0x44074c`); this engine's mask grows to the block.
    let mut set = retail_like(3);
    let scenario = set.scenario;
    let TagPayload::Built(root) = &mut set.tag_mut(scenario).unwrap().payload else { panic!("built") };
    root.block(0x70, 257, Block::zeroed(257 * 0x54));
    let over = set.build().unwrap().0;
    let report = survey_map(&over, CacheTarget::Xbox).unwrap();
    assert_eq!(report.refused.len(), 1, "{:?}", report.refused);
    assert!(report.refused[0].contains("257 vehicle placements"), "{}", report.refused[0]);
    assert!(report.refused[0].contains("256"), "{}", report.refused[0]);
    assert!(export_map(&over, CacheTarget::Port).is_ok(), "this engine places 8192");
}
