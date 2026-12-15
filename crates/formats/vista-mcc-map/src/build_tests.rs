//! The builder on invented tag sets: no game data.
use crate::build::{VistaMccPayload, VistaMccSet, VistaMccSlot};
use crate::*;
use map::ResourceFile;
use map::build::{Block, FixupKind, RawId, RawRef};

const MASK: u32 = 0x0140_0000;

fn four(s: &str) -> FourCC {
    s.parse().unwrap()
}
fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn group(class: &str) -> TagGroup {
    TagGroup { class: four(class), parent: None, grandparent: None }
}
fn id(slot: usize) -> TagId {
    TagId((((0xe174 + slot as u32) & 0xffff) << 16) | slot as u32)
}
fn built(slot: usize, class: &str, name: &str, root: Block) -> Option<VistaMccSlot> {
    Some(VistaMccSlot { group: four(class), id: id(slot), name: Some(name.into()), payload: VistaMccPayload::Built(root) })
}

/// A scenario whose root points at everything the builder resolves, a
/// weapon with a block shared twice, an empty slot and a tag of the shared
/// map.
fn set(kind: VistaMccKind) -> VistaMccSet {
    let shared = kind.shared_base();

    let deep = Block::new(b"deep".to_vec());
    let mut elements = Block::zeroed(0x20).aligned(16);
    elements.string_id(0, "warthog").string_id(0x10, "red_flag").data(8, deep);
    let mut scenario = Block::zeroed(0x40);
    scenario
        .block(0, 2, elements)
        .tag_ref(8, id(1))
        .tag_ref(0x10, id(shared))
        .tag_ref(0x18, TagId::NULL)
        .string_id(0x20, "default")
        .string_id(0x24, "red_flag")
        .raw(0x28, RawRef::Local(RawId(1)))
        .raw(0x2c, RawRef::External { file: ResourceFile::Shared, offset: 0x1234 })
        .raw(0x30, RawRef::Null)
        .tag_id(0x34, id(1))
        .fixup(0x38, FixupKind::TagOffset { count: 3, tag: id(1), offset: 4 });

    let mut weapon = Block::new(b"weapon root data".to_vec());
    weapon.fixup(0, FixupKind::Pointer(Block::new(vec![9; 8]).shared(7)));
    weapon.data(8, Block::new(vec![9; 8]).shared(7));

    let mut slots = vec![None; shared + 1];
    slots[0] = built(0, "scnr", "scenarios\\multi\\test\\test", scenario);
    slots[1] = built(1, "weap", "objects\\weapons\\test\\test", weapon);
    slots[shared] =
        Some(VistaMccSlot { group: four("matg"), id: id(shared), name: Some("globals\\globals".into()), payload: VistaMccPayload::Shared });
    VistaMccSet {
        kind,
        cache_type: CacheType::Multiplayer,
        name: "test".into(),
        scenario_path: "scenarios\\multi\\test\\test".into(),
        created: 0x01c7_8b4d_1234_5678,
        mask: MASK,
        groups: vec![group("scnr"), group("weap"), group("matg")],
        strings: vec![Some(String::new()), Some("default".into()), None, Some("warthog".into())],
        slots,
        scenario: id(0),
        globals: id(shared),
        raws: vec![vec![1; 5], vec![2; 0x30]],
        header: Vec::new(),
    }
}

fn root(map: &VistaMccMap, slot: usize) -> Vec<u8> {
    let tag = *map.tag(id(slot)).unwrap();
    map.tag_bytes(&tag).unwrap().unwrap().to_vec()
}

#[test]
fn both_kinds_build_and_read_back() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let set = set(kind);
        let map = VistaMccMap::parse(set.build().unwrap()).unwrap();
        assert_eq!(map.kind(), kind);
        assert_eq!(map.groups(), &set.groups[..]);
        let h = map.header();
        assert_eq!((h.name.as_str(), h.cache_type, h.created), ("test", CacheType::Multiplayer, 0x01c7_8b4d_1234_5678));
        assert_eq!(h.mask, MASK);
        assert_eq!(h.index_size % 0x1000, 0);
        assert_eq!(h.tag_data_size % 0x1000, 0);
        assert_eq!((h.meta_offset + h.meta_size) as usize, map.bytes().len());
        assert_eq!(map.slots().len(), set.slots.len());
        for (i, slot) in set.slots.iter().enumerate() {
            assert_eq!(map.name(i), slot.as_ref().and_then(|s| s.name.as_deref()), "slot {i}");
            assert_eq!(map.slots()[i].map(|t| (t.group, t.id)), slot.as_ref().map(|s| (s.group, s.id)), "slot {i}");
        }
        for (i, s) in set.strings.iter().enumerate() {
            assert_eq!(map.string(i), s.as_deref());
        }
        assert_eq!((map.scenario(), map.globals()), (set.scenario, set.globals));
        map.validate_checksum().unwrap();
        match kind {
            VistaMccKind::Mcc => {
                assert_eq!(&map.bytes()[0xc..0xe], &0x0201u16.to_le_bytes());
                assert_eq!(h.flags, FLAG_TOOL_BUILT);
                assert!(!h.compressed() && !map.was_compressed());
                assert_eq!(h.string_block, None);
            }
            VistaMccKind::Vista => {
                let at = h.string_block.unwrap() as usize;
                assert_eq!(&map.bytes()[at + 0x80..at + 0x88], b"default\0");
                assert_eq!(at % 0x200, 0);
            }
        }
    }
}

#[test]
fn a_nested_block_resolves_through_memory() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let map = VistaMccMap::parse(set(kind).build().unwrap()).unwrap();
        let scenario = root(&map, 0);
        assert_eq!(word(&scenario, 0), 2);
        let elements_at = word(&scenario, 4);
        assert_eq!(elements_at % 16, 0);
        let elements = map.memory(elements_at, 0x20).unwrap();
        assert_eq!(word(elements, 8), 4);
        assert_eq!(map.memory(word(elements, 0xc), 4).unwrap(), b"deep");
        // Children follow their parent, depth first.
        assert!(elements_at > map.tag(id(0)).unwrap().address);
        assert!(word(elements, 0xc) > elements_at);
    }
}

#[test]
fn tag_references_name_built_shared_and_null_tags() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let map = VistaMccMap::parse(set(kind).build().unwrap()).unwrap();
        let scenario = root(&map, 0);
        assert_eq!((word(&scenario, 8), word(&scenario, 0xc)), (four("weap").as_u32(), id(1).0));
        let globals = TagId(word(&scenario, 0x14));
        assert_eq!(word(&scenario, 0x10), four("matg").as_u32());
        assert_eq!(globals, id(kind.shared_base()));
        let tag = map.tag(globals).unwrap();
        assert!(map.is_shared(tag));
        assert_eq!((tag.address, tag.size), (0, 0));
        assert_eq!((word(&scenario, 0x18), word(&scenario, 0x1c)), (u32::MAX, u32::MAX));
        assert_eq!(word(&scenario, 0x34), id(1).0);

        // The tag offset is the weapon's address plus 4.
        let weapon = *map.tag(id(1)).unwrap();
        assert_eq!((word(&scenario, 0x38), word(&scenario, 0x3c)), (3, weapon.address + 4));
        // The shared block is placed once: the pointer and the data agree.
        let bytes = root(&map, 1);
        assert_eq!(word(&bytes, 0), word(&bytes, 0xc));
        assert_eq!(word(&bytes, 8), 8);
        assert_eq!(map.memory(word(&bytes, 0), 8).unwrap(), &[9; 8]);
        assert_eq!(weapon.size, 0x18);
        assert_eq!(&bytes[4..8], b"on r");
    }
}

#[test]
fn string_ids_are_interned() {
    let map = VistaMccMap::parse(set(VistaMccKind::Mcc).build().unwrap()).unwrap();
    let scenario = root(&map, 0);
    // An existing string keeps its index; a new one is appended once.
    assert_eq!(word(&scenario, 0x20), 1 | 7 << 24);
    assert_eq!(word(&scenario, 0x24), 4 | 8 << 24);
    let elements = map.memory(word(&scenario, 4), 0x20).unwrap();
    assert_eq!(word(elements, 0), 3 | 7 << 24);
    assert_eq!(word(elements, 0x10), 4 | 8 << 24);
    assert_eq!(map.string_count(), 5);
    assert_eq!(map.string(4), Some("red_flag"));
}

#[test]
fn raw_pointers_hold_aligned_file_offsets() {
    for kind in [VistaMccKind::Vista, VistaMccKind::Mcc] {
        let map = VistaMccMap::parse(set(kind).build().unwrap()).unwrap();
        let scenario = root(&map, 0);
        let at = word(&scenario, 0x28);
        assert_eq!(at % kind.region_align(), 0);
        assert!(at as usize >= kind.fields().size);
        assert_eq!(map.file_range(at, 0x30).unwrap(), &[2; 0x30]);
        assert_eq!(word(&scenario, 0x2c), 2 << 30 | 0x1234);
        assert_eq!(word(&scenario, 0x30), u32::MAX);
        let (table, size) = map.header().raw_table;
        assert_eq!(table as usize, kind.fields().size);
        assert_eq!(size, at + 0x30 - table);
    }
}

#[test]
fn a_sorted_block_is_in_string_id_order() {
    let mut set = set(VistaMccKind::Mcc);
    let mut names = Block::zeroed(0x10).sorted_by_string_id(8);
    names.string_id(0, "warthog").string_id(8, "default");
    names.bytes[4] = b'w';
    names.bytes[0xc] = b'd';
    let mut top = Block::zeroed(8);
    top.block(0, 2, names);
    set.slots[1] = built(1, "weap", "objects\\weapons\\test\\test", top);
    let map = VistaMccMap::parse(set.build().unwrap()).unwrap();
    let elements = map.memory(word(&root(&map, 1), 4), 0x10).unwrap();
    assert_eq!((word(elements, 0), elements[4]), (1 | 7 << 24, b'd'));
    assert_eq!((word(elements, 8), elements[0xc]), (3 | 7 << 24, b'w'));
}

#[test]
fn a_header_template_keeps_the_bytes_no_field_owns() {
    let mut set = set(VistaMccKind::Vista);
    let mut header = vec![0u8; VISTA.size];
    header[0x400] = 0x5a;
    set.header = header;
    let file = set.build().unwrap();
    assert_eq!(file[0x400], 0x5a);
    VistaMccMap::parse(file).unwrap().validate_checksum().unwrap();
}

/// What building a broken copy of the set returns.
fn refused(change: impl FnOnce(&mut VistaMccSet)) -> Error {
    let mut set = set(VistaMccKind::Mcc);
    change(&mut set);
    set.build().unwrap_err()
}
fn scenario_root(set: &mut VistaMccSet) -> &mut Block {
    match &mut set.slots[0].as_mut().unwrap().payload {
        VistaMccPayload::Built(b) => b,
        VistaMccPayload::Shared | VistaMccPayload::Alias(_) => unreachable!(),
    }
}

#[test]
fn each_error() {
    let invalid = |e: Error| matches!(e, Error::Invalid(_));
    let bounds = |e: Error| matches!(e, Error::Bounds { .. });
    assert!(invalid(refused(|s| {
        scenario_root(s).fixup(0x3c, FixupKind::Bsp { section: 0, field: map::build::BspField::Size });
    })));
    assert!(invalid(refused(|s| {
        scenario_root(s).tag_ref(0x18, id(2));
    })));
    assert!(invalid(refused(|s| {
        scenario_root(s).raw(0x30, RawRef::Local(RawId(9)));
    })));
    assert!(invalid(refused(|s| {
        scenario_root(s).raw(0x30, RawRef::External { file: ResourceFile::MainMenu, offset: 1 << 30 });
    })));
    assert!(invalid(refused(|s| {
        scenario_root(s).string_id(0x20, &"x".repeat(256));
    })));
    assert!(bounds(refused(|s| {
        scenario_root(s).tag_ref(0x3c, id(1));
    })));
    assert!(bounds(refused(|s| {
        scenario_root(s).fixup(0x38, FixupKind::TagOffset { count: 1, tag: id(1), offset: 0x100 });
    })));
    assert!(invalid(refused(|s| {
        let shared = s.kind.shared_base();
        scenario_root(s).fixup(0x38, FixupKind::TagOffset { count: 1, tag: id(shared), offset: 0 });
    })));
    assert!(invalid(refused(|s| {
        scenario_root(s).block(0x38, 1, Block::zeroed(4).aligned(3));
    })));
    assert!(invalid(refused(|s| {
        scenario_root(s).block(0x38, 1, Block::zeroed(6).sorted_by_string_id(4));
    })));
    assert!(invalid(refused(|s| s.header = vec![0; 0x10])));
    assert!(invalid(refused(|s| s.slots[1].as_mut().unwrap().id = id(2))));
    assert!(invalid(refused(|s| s.slots[1].as_mut().unwrap().group = four("bipd"))));
    assert!(invalid(refused(|s| s.slots[1].as_mut().unwrap().payload = VistaMccPayload::Shared)));
    assert!(invalid(refused(|s| {
        let shared = s.kind.shared_base();
        s.slots[shared].as_mut().unwrap().payload = VistaMccPayload::Built(Block::zeroed(4));
    })));
    assert!(invalid(refused(|s| s.scenario = id(2))));
    assert!(invalid(refused(|s| s.name = "n".repeat(32))));
    assert!(invalid(refused(|s| s.cache_type = CacheType::Unknown(9))));
}
