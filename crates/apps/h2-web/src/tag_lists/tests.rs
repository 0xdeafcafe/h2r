//! The list of the small built map of `api::tests`, and of one whose links
//! are in lists of its tags.

use std::collections::BTreeMap;
use std::io::Cursor as Bytes;
use std::sync::Arc;

use map::CacheType;
use map::build::{Block, TagPayload, TagSet};
use tags::registry::Field;

use super::*;
use crate::api::tests::{registry, tiny};

fn cc(b: &[u8; 4]) -> FourCC {
    FourCC(*b)
}

fn listed(bytes: Vec<u8>, registry: &Registry) -> MapTags {
    read(&mut Map::from_reader(Bytes::new(bytes)).unwrap(), registry).unwrap()
}

/// What `path` names, by path.
fn uses(list: &MapTags, path: &str) -> Vec<String> {
    let tag = list.tags.iter().find(|t| t.key.path == path).unwrap();
    tag.uses.iter().map(|&to| list.tags[to as usize].key.path.clone()).collect()
}

#[test]
fn a_map_lists_its_tags_and_what_each_names() {
    let list = listed(tiny(), registry());
    assert_eq!(list.tags.len(), 3);
    assert_eq!(uses(&list, "invented\\thing"), ["globals\\globals"]);
    assert!(uses(&list, "globals\\globals").is_empty());
    let scenario = &list.tags[list.scenario.unwrap() as usize];
    assert_eq!(scenario.key, TagKey::new(cc(b"scnr"), "invented\\scenarios\\tiny"));
}

fn field(offset: u32, kind: Kind) -> Field {
    Field {
        offset,
        name: format!("f{offset}"),
        section: String::new(),
        named: true,
        kind,
        meaning: String::new(),
        doc: None,
        applies: None,
        label: None,
        unit: None,
        reserved: false,
        axes: Vec::new(),
        view: None,
        range: None,
    }
}

fn layout(size: u32, fields: Vec<Field>) -> Arc<Layout> {
    Arc::new(Layout {
        name: "x".into(),
        size,
        align: 4,
        fields,
        title: None,
        section_titles: BTreeMap::new(),
        section_notes: BTreeMap::new(),
    })
}

#[test]
fn a_link_in_a_list_counts_once_and_a_tag_does_not_name_itself() {
    let slot = layout(8, vec![field(0, Kind::TagRef { groups: Vec::new() })]);
    let mut registry = Registry::default();
    registry.groups.insert(cc(b"rack"), layout(0xc, vec![field(0, Kind::Block(slot)), field(8, Kind::Datum { groups: Vec::new() })]));

    let mut set = TagSet::new(CacheType::Multiplayer, "racks", "invented\\racks");
    for group in [b"matg", b"scnr", b"rack", b"item"] {
        set.add_group(cc(group), None, None);
    }
    set.globals = set.add_tag(cc(b"matg"), "globals\\globals", TagPayload::Built(Block::zeroed(0x40))).unwrap();
    set.scenario = set.add_tag(cc(b"scnr"), "invented\\racks", TagPayload::Built(Block::zeroed(0x3e0))).unwrap();
    let item = set.add_tag(cc(b"item"), "invented\\item", TagPayload::Built(Block::zeroed(4))).unwrap();
    let mut slots = Block::zeroed(0x10);
    slots.tag_ref(0, item).tag_ref(8, item);
    let mut rack = Block::zeroed(0xc);
    rack.block(0, 2, slots);
    let me = set.add_tag(cc(b"rack"), "invented\\rack", TagPayload::Built(rack.clone())).unwrap();
    rack.tag_id(8, me);
    set.add_tag(cc(b"rack"), "invented\\other", TagPayload::Built(rack)).unwrap();
    let list = listed(set.build().unwrap().0, &registry);

    assert_eq!(uses(&list, "invented\\rack"), ["invented\\item"]);
    let mut other = uses(&list, "invented\\other");
    other.sort();
    assert_eq!(other, ["invented\\item", "invented\\rack"]);
}

#[test]
fn a_list_reads_back_as_it_was_and_a_cut_one_is_refused() {
    let list = listed(tiny(), registry());
    let bytes = list.encode();
    assert_eq!(MapTags::decode(&bytes).unwrap(), list);
    for end in 0..bytes.len() {
        assert!(MapTags::decode(&bytes[..end]).is_err(), "{end}");
    }
    assert!(MapTags::decode(&[&bytes[..], &[0]].concat()).is_err());
}

#[test]
fn a_map_has_the_key_of_its_header_wherever_it_lies() {
    let map = tiny();
    let len = map.len() as u64;
    let mut disc = vec![7; 64];
    disc.extend(&map);
    let alone = key(Bytes::new(&map), 0, len).unwrap();
    assert_eq!(key(Bytes::new(&disc), 64, len).unwrap(), alone);
    let mut other = map.clone();
    // The checksum of the header.
    other[0x2d0] ^= 1;
    assert_ne!(key(Bytes::new(&other), 0, len).unwrap(), alone);
}

#[test]
fn the_worker_keeps_player_slots_even_when_the_model_is_shared() {
    let mut set = TagSet::new(CacheType::Multiplayer, "slots", "invented\\slots");
    for group in [b"matg", b"scnr", b"weap", b"mode"] {
        set.add_group(cc(group), None, None);
    }
    let model = set.add_tag(cc(b"mode"), "draw", TagPayload::Built(Block::zeroed(4))).unwrap();
    let mut players = Block::zeroed(0xbc);
    players.tag_ref(0, model);
    let mut globals = Block::zeroed(0x284);
    globals.block(0x138, 1, players);
    set.globals = set.add_tag(cc(b"matg"), "globals", TagPayload::Built(globals)).unwrap();
    set.scenario = set.add_tag(cc(b"scnr"), "invented\\slots", TagPayload::Built(Block::zeroed(0x3e0))).unwrap();
    let mut arms = Block::zeroed(0x20);
    arms.tag_ref(0, model).tag_ref(0x10, model);
    let mut weapon = Block::zeroed(0x31c);
    weapon.block(0x2a8, 2, arms);
    set.add_tag(cc(b"weap"), "bolt", TagPayload::Built(weapon)).unwrap();
    let list = listed(set.build().unwrap().0, Registry::builtin());
    let it = |s| list.tags.iter().find(|t| t.key.path == s).unwrap();
    assert_eq!(it("globals").slots, [(0, 0, 0)]);
    assert_eq!(it("bolt").slots, [(0, 0, 0), (1, 0, 0)]);
    assert_eq!(MapTags::decode(&list.encode()).unwrap(), list);
}
