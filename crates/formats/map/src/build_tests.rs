//! Synthetic map-builder tests: invented groups, names and bytes only.
use crate::build::*;
use crate::*;
use std::io::Cursor;

fn cc(s: &[u8; 4]) -> FourCC {
    FourCC(*s)
}
fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

struct Tiny {
    set: TagSet,
    globals: TagId,
    scenario: TagId,
    bsp: TagId,
    lightmap: TagId,
    thing: TagId,
    raw: RawId,
}

/// globals, scenario (with one BSP descriptor), a BSP with lightmap, and a
/// "thng" tag holding a nested block, a data reference, a tag reference,
/// string IDs and raw pointers. Slot 3 is null and named.
fn tiny() -> Tiny {
    let mut set = TagSet::new(CacheType::Multiplayer, "tiny", "invented\\scenarios\\tiny");
    for g in [b"matg", b"scnr", b"sbsp", b"ltmp"] {
        set.add_group(cc(g), None, None);
    }
    set.add_group(cc(b"thng"), Some(cc(b"base")), None);
    set.add_group(cc(b"base"), None, None);
    set.strings = vec![Some(String::new()), Some("existing".into())];

    let mut globals = Block::zeroed(0x40);
    globals.put_u32(0, 0x1234_5678).string_id(4, "existing");
    let globals = set
        .add_tag(cc(b"matg"), "globals\\globals", TagPayload::Built(globals))
        .unwrap();
    // The scenario is filled in once the other tags exist.
    let scenario = set
        .add_tag(cc(b"scnr"), "invented\\scenarios\\tiny", TagPayload::Empty)
        .unwrap();
    let raw = set.add_raw(b"raw resource bytes!!".to_vec(), 0x200);

    let mut bsp = Block::zeroed(0x20);
    bsp.string_id(0, "bsp name")
        .block(8, 2, Block::new((0u8..16).collect()));
    let bsp = set
        .add_tag(cc(b"sbsp"), "invented\\bsp", TagPayload::Built(bsp))
        .unwrap();
    set.slots.push(Slot {
        name: Some("null slot keeps its name".into()),
        tag: None,
    });
    let mut light = Block::zeroed(0x10);
    light.tag_ref(0, bsp);
    let lightmap = set
        .add_tag(cc(b"ltmp"), "invented\\bsp", TagPayload::Built(light))
        .unwrap();

    let mut element = Block::zeroed(0xc);
    element.put_u32(0, 0xaaaa_aaaa).string_id(4, "new name");
    let mut elements = Block::zeroed(0x18);
    elements.put_u32(0, 7).put_u32(0xc, 9);
    elements.string_id(4, "first");
    elements.string_id(0x10, "second");
    let mut thing = Block::zeroed(0x48);
    thing
        .put_f32(0, 1.5)
        .block(4, 2, elements)
        .data(0xc, Block::new(b"data reference".to_vec()))
        .tag_ref(0x14, globals)
        .tag_ref(0x1c, TagId::NULL)
        .tag_id(0x24, bsp)
        .raw(0x28, RawRef::Local(raw))
        .raw(
            0x2c,
            RawRef::External {
                file: ResourceFile::Shared,
                offset: 0x1234,
            },
        )
        .raw(0x30, RawRef::Null)
        .block(0x34, 1, element.aligned(0x10))
        .block(0x3c, 0, Block::zeroed(0));
    let thing = set
        .add_tag(cc(b"thng"), "invented\\thing", TagPayload::Built(thing))
        .unwrap();

    let section = set.add_bsp(bsp, Some(lightmap));
    let mut descriptor = Block::zeroed(0x44);
    descriptor
        .fixup(
            0,
            FixupKind::Bsp {
                section,
                field: BspField::FileOffset,
            },
        )
        .fixup(
            4,
            FixupKind::Bsp {
                section,
                field: BspField::Size,
            },
        )
        .fixup(
            8,
            FixupKind::Bsp {
                section,
                field: BspField::Address,
            },
        )
        .tag_id(0x14, bsp)
        .tag_id(0x1c, lightmap);
    let mut scen = Block::zeroed(0x3e0);
    scen.block(0x210, 1, descriptor);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(scen);
    set.scenario = scenario;
    set.globals = globals;
    Tiny {
        set,
        globals,
        scenario,
        bsp,
        lightmap,
        thing,
        raw,
    }
}

fn read(bytes: Vec<u8>) -> Map<Cursor<Vec<u8>>> {
    Map::from_reader(Cursor::new(bytes)).expect("built map reads back")
}

#[test]
fn equal_bsp_and_lightmap_children_stay_inside_their_own_payloads() {
    let mut t = tiny();
    for id in [t.bsp, t.lightmap] {
        let mut root = Block::zeroed(0x10);
        root.block(0x8, 1, Block::new(vec![4, 0]).shared(7));
        t.set.tag_mut(id).unwrap().payload = TagPayload::Built(root);
    }
    let mut map = read(t.set.build().unwrap().0);
    for id in [t.bsp, t.lightmap] {
        let addr = map.tag(id).unwrap().location.as_ref().unwrap().address;
        let bytes = map.read_tag_bytes(id).unwrap();
        let child = word(&bytes, 0xc).checked_sub(addr).expect("child before its tag") as usize;
        assert_eq!(&bytes[child..child + 2], &[4, 0]);
    }
}

#[test]
fn resource_parts_keep_the_buffers_and_match_the_file_byte_for_byte() {
    let mut set = tiny().set;
    set.add_raw(Vec::new(), PAGE);
    set.add_raw(vec![0x55; 0x200], 4);
    set.add_raw(vec![0x66; 7], 4);
    set.low_detail = Some(set.add_raw(vec![0x77; 513], PAGE));
    let (expected, layout) = set.build().unwrap();
    let buffers: Vec<_> = set.raw.iter().filter(|r| !r.bytes.is_empty()).map(|r| r.bytes.as_ptr()).collect();
    let build = set.build_resources().unwrap();
    assert_eq!(build.layout, layout);
    let mut bytes = Vec::new();
    let mut raw = Vec::new();
    let mut structural = Vec::new();
    for part in build.parts() {
        assert_eq!(part.offset, bytes.len() as u64);
        if part.raw {
            raw.push(part.bytes.as_ptr());
        } else {
            structural.extend_from_slice(part.bytes);
        }
        bytes.extend_from_slice(part.bytes);
    }
    assert_eq!(raw, buffers, "resources retain their original allocations");
    assert_eq!(build.into_structural(), structural);
    assert_eq!(bytes, expected);
    let mut map = read(bytes);
    map.validate_checksum().unwrap();
    assert!(TagSet::from_map(&mut map).unwrap().build_resources().is_err());
}

#[test]
fn resource_layout_keeps_the_logical_size_limit_and_handles_no_resources() {
    let mut set = tiny().set;
    let (_, layout) = set.build().unwrap();
    set.file_size_limit = Some(u64::from(layout.file_size - 1));
    assert!(set.build_resources().is_err());

    let set = TagSet::new(CacheType::Shared, "shared", "");
    let (expected, layout) = set.build().unwrap();
    let build = set.build_resources().unwrap();
    assert_eq!(build.layout, layout);
    assert_eq!(build.parts().count(), 1);
    assert_eq!(build.into_structural(), expected);
}

#[test]
fn tiny_map_reads_back_through_the_reader() {
    let t = tiny();
    let (bytes, layout) = t.set.build().unwrap();
    assert_eq!(bytes.len() as u32, layout.file_size);
    let mut map = read(bytes.clone());
    map.validate_checksum().unwrap();
    let h = map.header().clone();
    assert_eq!(h.name, "tiny");
    assert_eq!(h.scenario_path, "invented\\scenarios\\tiny");
    assert_eq!(h.cache_type, CacheType::Multiplayer);
    assert_eq!(h.file_size as usize, bytes.len());
    assert_eq!(h.index_size, layout.index_size);
    assert_eq!(h.meta_size, layout.memory_size);
    // Retail layout rules: metadata ends the file, sizes are pages, index
    // at the retail base, metadata after the largest BSP.
    assert_eq!(h.index_offset + h.index_size + h.tag_data_size, h.file_size);
    assert_eq!(h.tag_data_size % PAGE, 0);
    assert_eq!(map.index_space().virtual_base, INDEX_VIRTUAL_BASE);
    assert_eq!(
        map.metadata_space().unwrap().virtual_base,
        INDEX_VIRTUAL_BASE + h.meta_size - h.tag_data_size
    );

    assert_eq!(map.index_slots(), 6);
    assert_eq!(map.scenario().unwrap().id, t.scenario);
    assert_eq!(map.globals().unwrap().id, t.globals);
    let names: Vec<_> = map.tags().iter().map(|t| t.name.clone().unwrap()).collect();
    assert_eq!(
        names,
        [
            "globals\\globals",
            "invented\\scenarios\\tiny",
            "invented\\bsp",
            "invented\\bsp",
            "invented\\thing"
        ]
    );
    assert_eq!(map.groups().len(), 6);
    let thng = map
        .groups()
        .iter()
        .find(|g| g.class == cc(b"thng"))
        .unwrap();
    assert_eq!(thng.parent, Some(cc(b"base")));
    assert_eq!(thng.grandparent, None);
    // The null slot's name survives in the table.
    let edit_names = {
        let t = h.tag_names;
        let index = map.read_file_range(t.index_offset.into(), 24).unwrap();
        word(&index, 12)
    };
    assert_ne!(edit_names, u32::MAX);

    // Existing strings keep their index; new ones follow in visit order.
    let strings: Vec<_> = map.strings().iter().map(|s| s.clone().unwrap()).collect();
    assert_eq!(
        strings,
        ["", "existing", "bsp name", "first", "second", "new name"]
    );
    assert_eq!(layout.string_count, 6);
    let fixed = map
        .read_file_range(h.fixed_strings_offset.into(), 6 * 0x80)
        .unwrap();
    assert_eq!(&fixed[0x80 * 5..0x80 * 5 + 9], b"new name\0");

    let globals = map.read_tag_bytes(t.globals).unwrap();
    assert_eq!(word(&globals, 0), 0x1234_5678);
    assert_eq!(word(&globals, 4), string_id(1, "existing").unwrap());
    assert_eq!(word(&globals, 4), 8 << 24 | 1);

    let thing_tag = map.tag(t.thing).unwrap().clone();
    let loc = thing_tag.location.unwrap();
    let thing = map.read_tag_bytes(t.thing).unwrap();
    let at = |a: u32| (a - loc.address) as usize;
    assert_eq!(f32::from_le_bytes(thing[0..4].try_into().unwrap()), 1.5);
    // Nested block: count, pointer inside this tag's payload.
    assert_eq!(word(&thing, 4), 2);
    let elements = at(word(&thing, 8));
    assert_eq!(word(&thing, elements), 7);
    assert_eq!(word(&thing, elements + 4), string_id(3, "first").unwrap());
    assert_eq!(
        word(&thing, elements + 0x10),
        string_id(4, "second").unwrap()
    );
    // Data reference.
    assert_eq!(word(&thing, 0xc), 14);
    let data = at(word(&thing, 0x10));
    assert_eq!(&thing[data..data + 14], b"data reference");
    // Tag references and a bare datum.
    assert_eq!(word(&thing, 0x14), cc(b"matg").as_u32());
    assert_eq!(TagId(word(&thing, 0x18)), t.globals);
    assert_eq!(word(&thing, 0x1c), u32::MAX);
    assert_eq!(word(&thing, 0x20), u32::MAX);
    assert_eq!(TagId(word(&thing, 0x24)), t.bsp);
    // Raw pointers: local, external selector, null.
    let local = RawPointer::decode(word(&thing, 0x28)).unwrap();
    assert_eq!(local.file, ResourceFile::Local);
    assert_eq!(local.offset, layout.raw[t.raw.0]);
    assert_eq!(local.offset % 0x200, 0);
    assert_eq!(
        map.read_file_range(local.offset.into(), 20).unwrap(),
        b"raw resource bytes!!"
    );
    let shared = RawPointer::decode(word(&thing, 0x2c)).unwrap();
    assert_eq!(shared.file, ResourceFile::Shared);
    assert_eq!(shared.offset, 0x1234);
    assert_eq!(word(&thing, 0x30), u32::MAX);
    // Aligned child and an empty block.
    let element = word(&thing, 0x38);
    assert_eq!(element % 0x10, 0);
    assert_eq!(word(&thing, at(element)), 0xaaaa_aaaa);
    assert_eq!(word(&thing, 0x34), 1);
    assert_eq!(&thing[0x3c..0x44], &[0; 8][..]);
    assert_eq!(loc.size as u64, {
        // Whole tree inside the tag's payload, padding included.
        (at(element) + 0xc) as u64
    });

    // BSP and lightmap resolve through the scenario's descriptor.
    let bsp = map.tag(t.bsp).unwrap().clone();
    let light = map.tag(t.lightmap).unwrap().clone();
    assert_eq!(bsp.index_address, 0);
    let bl = bsp.location.unwrap();
    let ll = light.location.unwrap();
    assert_eq!(bl.space.virtual_base, layout.bsp_base);
    assert_eq!(bl.address, layout.bsp_base + 16);
    assert_eq!(bl.space.file_offset, u64::from(layout.bsps[0].0));
    assert_eq!(bl.size, 0x30);
    assert_eq!(ll.address, bl.address + 0x30);
    assert_eq!(ll.size, 0x10);
    let bsp_bytes = map.read_tag_bytes(t.bsp).unwrap();
    assert_eq!(word(&bsp_bytes, 0), string_id(2, "bsp name").unwrap());
    assert_eq!(word(&bsp_bytes, 8), 2);
    let child = bl.space.translate(word(&bsp_bytes, 0xc), 16).unwrap();
    assert_eq!(
        map.read_file_range(child, 16).unwrap(),
        (0u8..16).collect::<Vec<_>>()
    );
    let light_bytes = map.read_tag_bytes(t.lightmap).unwrap();
    assert_eq!(TagId(word(&light_bytes, 4)), t.bsp);
    // BSP space sits between the index and the metadata.
    assert!(layout.bsp_base + layout.bsps[0].1 <= layout.metadata_base);
}

#[test]
fn the_group_table_is_written_sorted_for_the_engines_binary_search() {
    // `tiny` declares matg scnr sbsp ltmp thng base: a parent after its
    // child, as a build that declares ancestors on the way does. The
    // engine's `tag_group_find` bisects on the stored word, so unsorted
    // records hide groups (a fresh a10 lost `bitm` to `obje` and `unit`).
    let (bytes, _) = tiny().set.build().unwrap();
    let map = read(bytes);
    let words: Vec<u32> = map.groups().iter().map(|g| g.class.as_u32()).collect();
    assert!(words.is_sorted(), "{:?}", map.groups());
    assert_eq!(words.len(), 6);
    let thng = map.groups().iter().find(|g| g.class == cc(b"thng")).unwrap();
    assert_eq!(thng.parent, Some(cc(b"base")));
}

/// Slot 0 is where the reader finds the metadata, also when what it holds no
/// longer fits its old place, or its old bytes stay for another tag.
#[test]
fn a_rebuilt_first_tag_keeps_its_place_whatever_it_holds() {
    let first = tiny().set.build().unwrap().0;
    for (rest, stays) in [(4, false), (0x400, false), (4, true), (0x400, true)] {
        let t = tiny();
        let mut map = read(first.clone());
        let old = map.tag(t.globals).unwrap().location.unwrap();
        let bytes = map.read_tag_bytes(t.globals).unwrap();
        let mut set = TagSet::from_map(&mut map).unwrap();
        if stays {
            set.pinned.as_mut().unwrap().unowned.push((old.address, bytes.clone()));
        }
        let mut root = Block::new(bytes);
        root.put_u32(0, 0x8765_4321).data(0x20, Block::new(vec![7; rest]));
        set.tag_mut(t.globals).unwrap().payload = TagPayload::Built(root);
        let (bytes, layout) = set.build().unwrap();
        let mut map = read(bytes);
        map.validate_checksum().unwrap();
        let now = map.tag(t.globals).unwrap().location.unwrap();
        assert_eq!((now.address, layout.metadata_base), (old.address, old.address), "{rest}, {stays}");
        let b = map.read_tag_bytes(t.globals).unwrap();
        assert_eq!((word(&b, 0), word(&b, 0x20)), (0x8765_4321, rest as u32));
        let child = now.space.translate(word(&b, 0x24), rest as u32).unwrap();
        assert_eq!(map.read_file_range(child, rest as u64).unwrap(), vec![7; rest]);
        // It is read and laid out again as any map is.
        let again = TagSet::from_map(&mut map).unwrap().build().unwrap().0;
        assert_eq!(read(again).read_tag_bytes(t.globals).unwrap(), b);
    }
}

#[test]
fn building_is_deterministic() {
    let a = tiny().set.build().unwrap().0;
    let b = tiny().set.build().unwrap().0;
    assert_eq!(a, b);
}

#[test]
fn an_all_pinned_decomposition_rebuilds_byte_identically() {
    let first = tiny().set.build().unwrap().0;
    let mut map = read(first.clone());
    let set = TagSet::from_map(&mut map).unwrap();
    assert!(
        set.slots
            .iter()
            .flatten_tags()
            .all(|t| matches!(t.payload, TagPayload::Pinned { .. } | TagPayload::Empty))
    );
    let second = set.build().unwrap().0;
    assert_eq!(first.len(), second.len());
    assert!(first == second, "rebuild differs");
}

#[test]
fn a_bsp_region_past_the_pinned_bsp_space_is_refused_unless_unchecked() {
    let t = tiny();
    let mut map = read(t.set.build().unwrap().0);
    let thing = map.read_tag_bytes(t.thing).unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    let pinned = set.pinned.clone().unwrap();
    // A region a page past the pinned BSP space.
    set.tag_mut(t.bsp).unwrap().payload =
        TagPayload::Built(Block::zeroed((pinned.bsp_size + PAGE) as usize));
    let section = set.add_bsp(t.bsp, None);
    match set.build() {
        Err(Error::Invalid(m)) => assert_eq!(m, "BSP space outgrew the pinned metadata base"),
        other => panic!("{:?}", other.map(|b| b.1)),
    }
    // Unchecked (an intermediate laid out anew later): the pinned
    // metadata keeps its addresses and the region runs into their range.
    set.check_bsp_space = false;
    let (bytes, layout) = set.build().unwrap();
    assert_eq!(layout.metadata_base, pinned.metadata_base);
    let (offset, size) = layout.bsps[section];
    assert!(size > pinned.bsp_size);
    assert!(layout.bsp_base + size > layout.metadata_base);
    let mut map = read(bytes);
    assert_eq!(map.read_tag_bytes(t.thing).unwrap(), thing);
    assert_eq!(
        map.read_file_range(u64::from(offset) + 12, 4).unwrap(),
        b"psbs"
    );
}

#[test]
fn a_pinned_tag_can_be_replaced_by_a_built_one_that_moves() {
    let t = tiny();
    let first = t.set.build().unwrap().0;
    let mut map = read(first);
    let old = map.tag(t.scenario).unwrap().location.unwrap();
    let old_bsp = map.tag(t.bsp).unwrap().location.unwrap();
    let bytes = map.read_tag_bytes(t.scenario).unwrap();
    let descriptor_at = (word(&bytes, 0x214) - old.address) as usize;
    let mut set = TagSet::from_map(&mut map).unwrap();
    // Rebuild the scenario from its known layout: root plus the BSP
    // descriptor block, whose values (pinned BSP) stay as they are.
    let mut scenario = Block::new(bytes[..0x3e0].to_vec());
    scenario.block(
        0x210,
        1,
        Block::new(bytes[descriptor_at..descriptor_at + 0x44].to_vec()),
    );
    scenario.string_id(0, "brand new");
    // Larger than before, so it cannot go back into its old range.
    scenario.data(0x30, Block::zeroed(0x100));
    let raw = set.add_raw(vec![9; 0x30], 0x1000);
    scenario.raw(4, RawRef::Local(raw));
    set.tag_mut(t.scenario).unwrap().payload = TagPayload::Built(scenario);
    let (bytes, layout) = set.build().unwrap();
    let mut map = read(bytes);
    map.validate_checksum().unwrap();
    let loc = map.tag(t.scenario).unwrap().location.unwrap();
    assert!(loc.address > old.address);
    assert_eq!(loc.size, 0x3e0 + 0x44 + 0x100);
    let b = map.read_tag_bytes(t.scenario).unwrap();
    assert_eq!(map.strings()[6].as_deref(), Some("brand new"));
    assert_eq!(word(&b, 0), string_id(6, "brand new").unwrap());
    assert_eq!(word(&b, 4), layout.raw[0]);
    assert_eq!(layout.raw[0] % 0x1000, 0);
    assert_eq!(
        map.read_file_range(layout.raw[0].into(), 0x30).unwrap(),
        vec![9; 0x30]
    );
    // The pinned BSP still resolves through the moved descriptor.
    let bsp = map.tag(t.bsp).unwrap().location.unwrap();
    assert_eq!(
        (bsp.address, bsp.size, bsp.space),
        (old_bsp.address, old_bsp.size, old_bsp.space)
    );
    assert_eq!(word(&map.read_tag_bytes(t.bsp).unwrap(), 8), 2);
    // Everything else is where it was.
    assert_eq!(
        map.tag(t.globals).unwrap().location.unwrap().address,
        layout.metadata_base
    );
    let thing = map.tag(t.thing).unwrap().location.unwrap();
    assert!(thing.address < loc.address);
}

trait FlattenTags<'a> {
    fn flatten_tags(self) -> impl Iterator<Item = &'a TagEntry>;
}
impl<'a, I: Iterator<Item = &'a Slot>> FlattenTags<'a> for I {
    fn flatten_tags(self) -> impl Iterator<Item = &'a TagEntry> {
        self.filter_map(|s| s.tag.as_ref())
    }
}

#[test]
fn invalid_sets_are_rejected() {
    let err = |set: &TagSet| set.build().unwrap_err().to_string();

    let mut t = tiny();
    t.set.groups.retain(|g| g.class != cc(b"thng"));
    assert!(err(&t.set).contains("undeclared class"));

    let mut t = tiny();
    let dangling = TagId(0xdead_0007);
    t.set
        .tag_mut(t.thing)
        .map(|e| match &mut e.payload {
            TagPayload::Built(b) => {
                b.tag_id(0x44, dangling);
            }
            _ => unreachable!(),
        })
        .unwrap();
    assert!(err(&t.set).contains("not in the set"));

    let mut t = tiny();
    if let TagPayload::Built(b) = &mut t.set.tag_mut(t.thing).unwrap().payload {
        b.string_id(0x46, "out of range");
    }
    assert!(err(&t.set).contains("outside its block"));

    let mut t = tiny();
    if let TagPayload::Built(b) = &mut t.set.tag_mut(t.thing).unwrap().payload {
        b.string_id(0x44, &"x".repeat(200));
    }
    assert!(err(&t.set).contains("fixed slot"));

    let mut t = tiny();
    let mut bad = Block::zeroed(8);
    bad.block(0, 3, Block::zeroed(8));
    t.set.tag_mut(t.thing).unwrap().payload = TagPayload::Built(bad);
    assert!(err(&t.set).contains("count does not match"));

    let mut t = tiny();
    if let TagPayload::Built(b) = &mut t.set.tag_mut(t.thing).unwrap().payload {
        b.tag_id(0x10, t.globals);
    }
    assert!(err(&t.set).contains("overlapping fixups"));

    let mut t = tiny();
    t.set.scenario = t.globals;
    assert!(err(&t.set).contains("root tag"));

    let mut t = tiny();
    t.set.name = "x".repeat(32);
    assert!(err(&t.set).contains("map name"));

    let mut t = tiny();
    if let TagPayload::Built(b) = &mut t.set.tag_mut(t.thing).unwrap().payload {
        b.raw(
            0x44,
            RawRef::External {
                file: ResourceFile::Shared,
                offset: 1 << 30,
            },
        );
    }
    assert!(err(&t.set).contains("30 bits"));

    // Slot 0 anchors the metadata; a BSP-only slot 0 cannot.
    let mut t = tiny();
    t.set.slots.swap(0, 2);
    for (i, s) in t.set.slots.iter_mut().enumerate() {
        if let Some(e) = &mut s.tag {
            e.id = TagId(e.id.0 & 0xffff_0000 | i as u32);
        }
    }
    assert!(t.set.build().is_err());

    // Too much metadata for the cache type: one tag the size of its bound.
    let mut t = tiny();
    t.set.cache_type = CacheType::MainMenu;
    let bound = crate::writer::max_metadata_size(CacheType::MainMenu).unwrap();
    t.set
        .add_tag(
            cc(b"thng"),
            "big",
            TagPayload::Built(Block::zeroed(bound as usize)),
        )
        .unwrap();
    assert!(err(&t.set).contains("tag memory"));
}

#[test]
fn string_id_encoding() {
    assert_eq!(string_id(0, "").unwrap(), 0);
    assert_eq!(string_id(0x12_3456, "abc").unwrap(), 0x0312_3456);
    assert!(string_id(1 << 24, "a").is_err());
    assert!(string_id(0, &"a".repeat(256)).is_err());
    let mut set = TagSet::new(CacheType::Multiplayer, "x", "y");
    let a = set.intern("alpha").unwrap();
    assert_eq!(set.intern("alpha").unwrap(), a);
    assert_eq!(set.intern("beta").unwrap(), 4 << 24 | 1);
}

/// `intern` keeps an index between calls; it answers as a fresh pass over
/// the table would: the first entry with the value, whatever was done to
/// the table in between.
#[test]
fn intern_follows_the_table() {
    let id = |i: u32, s: &str| (s.len() as u32) << 24 | i;
    let mut set = TagSet::new(CacheType::Multiplayer, "x", "y");
    set.strings = vec![
        Some(String::new()),
        Some("a".into()),
        Some("a".into()),
        None,
    ];
    assert_eq!(set.intern("a").unwrap(), id(1, "a"), "the first");
    assert_eq!(set.intern("b").unwrap(), id(4, "b"));
    // Entries pushed by hand are seen.
    set.strings.push(Some("c".into()));
    assert_eq!(set.intern("c").unwrap(), id(5, "c"));
    // The table replaced, the same length or shorter.
    set.strings = vec![Some("b".into()), Some("x".into()), None, None, None, None];
    assert_eq!(set.intern("b").unwrap(), id(0, "b"));
    assert_eq!(set.intern("a").unwrap(), id(6, "a"));
    set.strings = vec![Some("a".into())];
    assert_eq!(set.intern("a").unwrap(), id(0, "a"));
    // An entry changed in place that the index would still name.
    set.strings[0] = Some("z".into());
    set.strings.push(Some("a".into()));
    assert_eq!(set.intern("a").unwrap(), id(1, "a"));
    // A copy has the same table and indexes it itself.
    let mut copy = set.clone();
    assert_eq!(copy, set);
    assert_eq!(copy.intern("z").unwrap(), id(0, "z"));
    assert_eq!(copy.intern("new").unwrap(), id(2, "new"));
    assert_eq!(set.strings.len(), 2);
}

#[test]
fn new_datums_carry_slot_and_salt() {
    let mut set = TagSet::new(CacheType::Multiplayer, "x", "y");
    set.add_group(cc(b"matg"), None, None);
    let a = set.add_tag(cc(b"matg"), "a", TagPayload::Empty).unwrap();
    let b = set.add_tag(cc(b"matg"), "b", TagPayload::Empty).unwrap();
    assert_eq!(a.index(), 0);
    assert_eq!(b.index(), 1);
    assert_eq!(b.salt(), a.salt() + 1);
    assert!(set.tag(TagId(b.0 ^ 0x1_0000)).is_none());
}

#[test]
fn a_pinned_map_can_drop_its_index_tail_and_header_extras() {
    let t = tiny();
    let first = t.set.build().unwrap().0;
    // Give the source map an index tail and uninterpreted header bytes.
    let mut source = first.clone();
    let h = read(first).header().clone();
    let index_end = h.index_offset as usize + 0x20 + 6 * 12 + 6 * 16;
    source[index_end..index_end + 4].copy_from_slice(b"tail");
    source[0x144..0x148].copy_from_slice(&[1, 2, 3, 4]);
    source[0x180..0x188].copy_from_slice(&[5; 8]);
    source[0x154..0x160].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    source[0x158..0x15c].copy_from_slice(&0x800u32.to_le_bytes());
    let mut checksum = crate::checksum::XorChecksum::default();
    checksum.update(&source[0x800..]);
    let value = checksum.finish();
    source[0x2d0..0x2d4].copy_from_slice(&value.to_le_bytes());
    let mut map = read(source.clone());
    let mut set = TagSet::from_map(&mut map).unwrap();
    assert_eq!(set.build().unwrap().0, source);

    let pinned = set.pinned.as_mut().unwrap();
    assert_eq!(pinned.clear_index_tail(), 4);
    pinned.clear_header();
    let (bytes, _) = set.build().unwrap();
    let mut rebuilt = read(bytes.clone());
    rebuilt.validate_checksum().unwrap();
    assert_eq!(&bytes[index_end..index_end + 4], &[0; 4]);
    assert_eq!(&bytes[0x144..0x148], &[0; 4]);
    assert_eq!(&bytes[0x180..0x188], &[0; 8]);
    assert_eq!(rebuilt.header().low_detail_offset, 0x800);
    assert_eq!(rebuilt.header().name, "tiny");
    // Tags are untouched.
    let ids: Vec<_> = map.tags().iter().map(|t| t.id).collect();
    for id in ids {
        assert_eq!(
            map.read_tag_bytes(id).unwrap(),
            rebuilt.read_tag_bytes(id).unwrap()
        );
    }
}

#[test]
fn shared_blocks_are_placed_once() {
    let mut t = tiny();
    let child = || Block::new((0u8..32).collect()).shared(7);
    let mut a = Block::zeroed(0x10);
    a.block(0, 2, child()).block(8, 2, child());
    let mut b = Block::zeroed(0x10);
    b.block(4, 2, child());
    let a = t
        .set
        .add_tag(cc(b"thng"), "invented\\a", TagPayload::Built(a))
        .unwrap();
    let b = t
        .set
        .add_tag(cc(b"thng"), "invented\\b", TagPayload::Built(b))
        .unwrap();
    let mut map = read(t.set.build().unwrap().0);
    let ba = map.read_tag_bytes(a).unwrap();
    let bb = map.read_tag_bytes(b).unwrap();
    let target = word(&ba, 4);
    assert_eq!(word(&ba, 12), target);
    assert_eq!(word(&bb, 8), target);
    // Only the first tag holds the shared bytes.
    assert_eq!(ba.len(), 0x10 + 32);
    assert_eq!(bb.len(), 0x10);
    let loc = map.tag(a).unwrap().location.unwrap();
    assert_eq!(target, loc.address + 0x10);
    // Without keys every reference gets its own copy.
    let mut t = tiny();
    let mut c = Block::zeroed(0x10);
    c.block(0, 2, Block::new((0u8..32).collect()))
        .block(8, 2, Block::new((0u8..32).collect()));
    let c = t
        .set
        .add_tag(cc(b"thng"), "invented\\c", TagPayload::Built(c))
        .unwrap();
    let mut map = read(t.set.build().unwrap().0);
    let bc = map.read_tag_bytes(c).unwrap();
    assert_eq!(bc.len(), 0x10 + 64);
    assert_ne!(word(&bc, 4), word(&bc, 12));
}

/// Add `n` small built tags to a decomposed copy of the tiny map.
fn grown(n: usize, dirty_tail: bool, clear_tail: bool) -> (Map<Cursor<Vec<u8>>>, Vec<TagId>) {
    let (map, ids, _) = grown_with(n, dirty_tail, clear_tail, false);
    (map, ids)
}

/// [`grown`], optionally with [`TagSet::relocate_groups`], and the layout.
fn grown_with(
    n: usize,
    dirty_tail: bool,
    clear_tail: bool,
    relocate_groups: bool,
) -> (Map<Cursor<Vec<u8>>>, Vec<TagId>, BuildLayout) {
    let mut source = read(tiny().set.build().unwrap().0);
    let mut set = TagSet::from_map(&mut source).unwrap();
    set.relocate_groups = relocate_groups;
    let p = set.pinned.as_mut().unwrap();
    let end = p.index_entries_end as usize;
    if dirty_tail {
        p.index[end] = 0x5a;
    }
    if clear_tail {
        p.clear_index_tail();
    }
    let ids = (0..n)
        .map(|i| {
            let mut b = Block::zeroed(12);
            b.put_u32(8, i as u32);
            set.add_tag(
                cc(b"thng"),
                &format!("invented\\grown\\{i}"),
                TagPayload::Built(b),
            )
            .unwrap()
        })
        .collect();
    let (bytes, layout) = set.build().unwrap();
    (read(bytes), ids, layout)
}

fn check_grown(map: &mut Map<Cursor<Vec<u8>>>, ids: &[TagId]) -> u32 {
    let original = read(tiny().set.build().unwrap().0);
    for t in original.tags() {
        let u = map.tag(t.id).unwrap();
        assert_eq!((u.group, &u.name), (t.group, &t.name));
    }
    for (i, &id) in ids.iter().enumerate() {
        let t = map.tag(id).unwrap().clone();
        assert_eq!(
            t.name.as_deref(),
            Some(format!("invented\\grown\\{i}").as_str())
        );
        assert_eq!(word(&map.read_tag_bytes(id).unwrap(), 8), i as u32);
    }
    map.validate_checksum().unwrap();
    let h = map.header().clone();
    let index = map
        .read_file_range(h.index_offset.into(), h.index_size.into())
        .unwrap();
    word(&index, 8)
}

#[test]
fn a_pinned_index_grows_into_a_zero_tail() {
    let (mut map, ids) = grown(20, false, false);
    let t = check_grown(&mut map, &ids);
    assert!(t < INDEX_VIRTUAL_BASE + map.header().index_size);
}

#[test]
fn a_pinned_index_with_a_live_tail_moves_its_entries_to_the_metadata() {
    let (mut map, ids) = grown(20, true, false);
    let t = check_grown(&mut map, &ids);
    assert!(t >= INDEX_VIRTUAL_BASE + map.header().index_size);
    // The tail byte survives, and the map decomposes and rebuilds the same.
    let h = map.header().clone();
    let index = map
        .read_file_range(h.index_offset.into(), h.index_size.into())
        .unwrap();
    assert!(index.contains(&0x5a));
    let set = TagSet::from_map(&mut map).unwrap();
    let mut again = read(set.build().unwrap().0);
    check_grown(&mut again, &ids);
    // Clearing the tail puts the entries back in the index.
    let (mut map, ids) = grown(20, true, true);
    let t = check_grown(&mut map, &ids);
    assert!(t < INDEX_VIRTUAL_BASE + map.header().index_size);
}

#[test]
fn a_live_tail_can_move_the_groups_instead_of_the_entries() {
    // The tiny map's six groups (72 bytes) give room for four more entries.
    let (mut map, ids, layout) = grown_with(4, true, false, true);
    let t = check_grown(&mut map, &ids);
    assert_eq!(t, INDEX_VIRTUAL_BASE + 0x20);
    assert_eq!(layout.index_in_metadata, 6 * 12);
    let h = map.header().clone();
    let index = map
        .read_file_range(h.index_offset.into(), h.index_size.into())
        .unwrap();
    assert!(word(&index, 0) >= INDEX_VIRTUAL_BASE + h.index_size);
    assert!(index.contains(&0x5a));
    let original = read(tiny().set.build().unwrap().0);
    let mut sorted = original.groups().to_vec();
    sorted.sort_by_key(|g| g.class.as_u32());
    assert_eq!(map.groups(), sorted.as_slice());
    // It decomposes and rebuilds to the same tags.
    let mut set = TagSet::from_map(&mut map).unwrap();
    set.relocate_groups = true;
    let mut again = read(set.build().unwrap().0);
    check_grown(&mut again, &ids);
    // The default moves the entries, 16 bytes a slot.
    let (mut map, ids, layout) = grown_with(4, true, false, false);
    let t = check_grown(&mut map, &ids);
    assert!(t >= INDEX_VIRTUAL_BASE + map.header().index_size);
    assert_eq!(layout.index_in_metadata, 16 * map.index_slots());
    // A fifth tag does not fit before the tail: the entries move.
    let (mut map, ids, layout) = grown_with(5, true, false, true);
    let t = check_grown(&mut map, &ids);
    assert!(t >= INDEX_VIRTUAL_BASE + map.header().index_size);
    assert_eq!(layout.index_in_metadata, 16 * map.index_slots());
}

#[test]
fn an_index_past_its_region_moves_its_entries_to_the_metadata() {
    let (mut map, ids) = grown(400, false, false);
    let t = check_grown(&mut map, &ids);
    assert!(t >= INDEX_VIRTUAL_BASE + map.header().index_size);
}

#[test]
fn tag_offsets_point_into_placed_tags_and_phase_holds() {
    let mut t = tiny();
    // b: 0x40 bytes, a: points at b + 0x10 and at its own + 0x20.
    let mut b = Block::new((0u8..0x40).collect());
    b.phase = 4;
    b.align = 16;
    let b = t
        .set
        .add_tag(cc(b"thng"), "invented\\b", TagPayload::Built(b))
        .unwrap();
    let a = t
        .set
        .add_tag(cc(b"thng"), "invented\\a", TagPayload::Empty)
        .unwrap();
    let mut block = Block::zeroed(0x30);
    block
        .fixup(
            0,
            FixupKind::TagOffset {
                count: 3,
                tag: b,
                offset: 0x10,
            },
        )
        .fixup(
            8,
            FixupKind::TagOffset {
                count: 1,
                tag: a,
                offset: 0x20,
            },
        );
    t.set.tag_mut(a).unwrap().payload = TagPayload::Built(block);
    let mut map = read(t.set.build().unwrap().0);
    let lb = map.tag(b).unwrap().location.unwrap();
    let la = map.tag(a).unwrap().location.unwrap();
    assert_eq!(lb.address % 16, 4);
    let ba = map.read_tag_bytes(a).unwrap();
    assert_eq!((word(&ba, 0), word(&ba, 4)), (3, lb.address + 0x10));
    assert_eq!((word(&ba, 8), word(&ba, 12)), (1, la.address + 0x20));
    // A target outside its tag is refused.
    let mut t = tiny();
    let mut bad = Block::zeroed(8);
    bad.fixup(
        0,
        FixupKind::TagOffset {
            count: 1,
            tag: t.thing,
            offset: 0x10_0000,
        },
    );
    t.set
        .add_tag(cc(b"thng"), "invented\\bad", TagPayload::Built(bad))
        .unwrap();
    assert!(t.set.build().is_err());
}

#[test]
fn an_alias_follows_its_target() {
    let mut t = tiny();
    let b = t
        .set
        .add_tag(
            cc(b"thng"),
            "invented\\target",
            TagPayload::Built(Block::zeroed(0x20)),
        )
        .unwrap();
    let a = t
        .set
        .add_tag(
            cc(b"thng"),
            "invented\\alias",
            TagPayload::Alias { tag: b, offset: 4 },
        )
        .unwrap();
    let map = read(t.set.build().unwrap().0);
    let lb = map.tag(b).unwrap().location.unwrap();
    let la = map.tag(a).unwrap();
    assert_eq!((la.index_address, la.index_size), (lb.address + 4, 0));
    let mut t = tiny();
    t.set
        .add_tag(
            cc(b"thng"),
            "invented\\alias",
            TagPayload::Alias {
                tag: t.bsp,
                offset: 0,
            },
        )
        .unwrap();
    assert!(t.set.build().is_err());
}

#[test]
fn a_header_template_and_low_detail_raw_reach_the_header() {
    let mut t = tiny();
    let mut template = vec![0u8; 0x800];
    template[0x180..0x188].copy_from_slice(&[7; 8]);
    t.set.header_template = Some(template);
    let low = t.set.add_raw(b"low detail bitmaps".to_vec(), 0x200);
    t.set.low_detail = Some(low);
    let bytes = t.set.build().unwrap().0;
    assert_eq!(bytes[0x180..0x188], [7; 8], "uninterpreted bytes kept");
    let (at, len) = (word(&bytes, 0x158) as usize, word(&bytes, 0x15c) as usize);
    assert_eq!(&bytes[at..at + len], b"low detail bitmaps");
    // The builder's own fields are written over the template.
    let map = read(bytes);
    assert_eq!(map.header().scenario_path, "invented\\scenarios\\tiny");

    t.set.header_template = Some(vec![0; 0x10]);
    assert!(t.set.build().is_err(), "a template is a whole header");
}

/// A block marked sorted by string ID is laid out in ascending string-ID
/// order (the engine's binary search, `0x001dd560`), whatever order its
/// elements were made in: a longer name sorts after a shorter one (the
/// length is the ID's top byte), and among new strings of one length the
/// one interned first sorts first. Each element's other fixups move with
/// it.
#[test]
fn a_block_sorted_by_string_id_is_laid_out_in_id_order() {
    let mut t = tiny();
    // Interned in this order: "zz" (index 2), "aa" (3).
    t.set.intern("zz").unwrap();
    t.set.intern("aa").unwrap();
    let names = ["unarmed", "aa", "rifle", "zz", "existing"];
    let mut elements = Block::zeroed(names.len() * 0xc);
    for (i, n) in names.iter().enumerate() {
        let at = (i * 0xc) as u32;
        elements.string_id(at, n).put_u32(at as usize + 4, i as u32);
        elements.tag_id(at + 8, t.globals);
    }
    let mut root = Block::zeroed(8);
    root.block(0, names.len() as u32, elements.sorted_by_string_id(0xc));
    let id = t
        .set
        .add_tag(cc(b"thng"), "invented\\sorted", TagPayload::Built(root))
        .unwrap();
    let mut map = read(t.set.build().unwrap().0);
    let b = map.read_tag_bytes(id).unwrap();
    let ids: Vec<u32> = (0..names.len()).map(|i| word(&b, 8 + i * 0xc)).collect();
    let order: Vec<u32> = (0..names.len()).map(|i| word(&b, 8 + i * 0xc + 4)).collect();
    assert!(ids.windows(2).all(|w| (w[0] as i32) < (w[1] as i32)), "{ids:x?}");
    // "zz" (2) and "aa" (3), then "rifle", then "unarmed" and "existing"
    // (7 and 8 bytes).
    assert_eq!(order, [3, 1, 2, 0, 4]);
    let strings = map.strings().to_vec();
    for (i, &w) in ids.iter().enumerate() {
        let name = strings[(w & 0xff_ffff) as usize].as_deref().unwrap();
        assert_eq!(name, names[order[i] as usize]);
        assert_eq!(word(&b, 8 + i * 0xc + 8), t.globals.0);
    }
}

#[test]
fn only_a_recorded_source_conversion_can_satisfy_a_source_reference() {
    let mut set = TagSet::new(CacheType::Multiplayer, "source", "source");
    let g = cc(b"shad");
    set.add_group(g, None, None);
    let native = set.add_tag(g, "shared", TagPayload::Empty).unwrap();
    assert_eq!(set.converted(g, "shared"), None);
    let source = set
        .add_tag(g, "shared", TagPayload::Built(Block::zeroed(16)))
        .unwrap();
    set.record_conversion(g, "shared", source);
    assert_ne!(source, native);
    assert_eq!(set.converted(g, "shared"), Some(source));
    set.slots[source.index()].name = Some("replacement".into());
    assert_eq!(set.converted(g, "shared"), None);
}

/// A streamed build's runs over its source, as one file.
fn lay_streamed(source: &[u8], built: &StreamedBuild) -> Vec<u8> {
    let mut out = source[..built.base as usize].to_vec();
    out.resize(built.len as usize, 0);
    for (at, bytes) in &built.runs {
        out[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
    }
    out
}

/// The tiny map decomposed `streamed` or not. `grow`: forty tags, a raw
/// resource and new strings, so every table grows past its old place;
/// else a shorter name, so every table is rewritten where it was.
fn changed_set(map: &mut Map<Cursor<Vec<u8>>>, streamed: bool, grow: bool) -> TagSet {
    let mut set = if streamed {
        TagSet::from_map_streamed(map).unwrap()
    } else {
        TagSet::from_map(map).unwrap()
    };
    if !grow {
        set.slots[0].name = Some("x".into());
        return set;
    }
    set.pinned.as_mut().unwrap().clear_index_tail();
    for i in 0..40 {
        let mut b = Block::zeroed(16);
        b.put_u32(8, i);
        b.string_id(12, &format!("invented_{i}"));
        if i == 0 {
            let raw = set.add_raw(vec![0x5c; 0x900], 0x200);
            b.raw(4, RawRef::Local(raw));
        }
        set.add_tag(cc(b"thng"), &format!("invented\\streamed\\{i}"), TagPayload::Built(b))
            .unwrap();
    }
    set
}

#[test]
fn a_streamed_build_is_the_buffered_build_with_its_prefix_left_in_the_source() {
    let source = tiny().set.build().unwrap().0;
    let index_offset = u64::from(read(source.clone()).header().index_offset);
    for grow in [false, true] {
        let (buffered, layout) = changed_set(&mut read(source.clone()), false, grow)
            .build()
            .unwrap();
        let streamed = changed_set(&mut read(source.clone()), true, grow);
        let prefix = streamed.pinned.as_ref().unwrap();
        assert!(prefix.file.is_empty());
        assert_eq!(prefix.file_in_source, index_offset - 0x800);
        assert!(streamed.build().is_err(), "a streamed set builds only streamed");
        let (built, streamed_layout) = streamed
            .build_streamed(&mut Cursor::new(source.as_slice()))
            .unwrap();
        assert_eq!(streamed_layout, layout);
        assert_eq!(built.len, buffered.len() as u64);
        assert_eq!(built.base, index_offset);
        assert!(lay_streamed(&source, &built) == buffered, "grow {grow}: streamed bytes differ");
        // The header, the tables rewritten in place (inside the prefix),
        // then the tail from `base`.
        let (first, last) = (&built.runs[0], built.runs.last().unwrap());
        assert_eq!((first.0, first.1.len()), (0, 0x800));
        assert_eq!(last.0, built.base);
        let middle = &built.runs[1..built.runs.len() - 1];
        assert!(middle.iter().all(|(at, b)| *at >= 0x800 && at + b.len() as u64 <= built.base));
        assert_eq!(middle.is_empty(), grow, "tables in place only when nothing grew");
        // Held: the header, the tables, and what follows the prefix.
        let tables: u64 = built.runs[1..built.runs.len() - 1].iter().map(|r| r.1.len() as u64).sum();
        assert_eq!(built.held(), 0x800 + tables + (built.len - built.base));
        read(buffered).validate_checksum().unwrap();
    }
}

#[test]
fn a_streamed_set_whose_prefix_was_written_in_memory_is_refused() {
    let source = tiny().set.build().unwrap().0;
    let mut set = TagSet::from_map_streamed(&mut read(source.clone())).unwrap();
    set.pinned.as_mut().unwrap().file.push(1);
    assert!(matches!(
        set.build_streamed(&mut Cursor::new(source.as_slice())),
        Err(Error::Invalid(m)) if m.contains("written to it in memory")
    ));
    // A source shorter than the prefix is refused too.
    let set = TagSet::from_map_streamed(&mut read(source.clone())).unwrap();
    assert!(set.build_streamed(&mut Cursor::new(&source[..0x900])).is_err());
}

/// A set builds under the file size limit it names, not the cache type's:
/// a converted Halo 1 campaign level is served from a native slot, so its
/// limit is the native one, and a set over the limit it names is refused.
#[test]
fn the_file_size_limit_a_set_names_replaces_the_cache_types() {
    let size = tiny().set.build().unwrap().0.len() as u64;
    let mut over = tiny().set;
    over.file_size_limit = Some(size - 1);
    let e = over.build().expect_err("one byte over the limit it names");
    assert!(e.to_string().contains("cache size limit"), "{e}");
    let mut at = tiny().set;
    at.file_size_limit = Some(size);
    assert_eq!(at.build().unwrap().0.len() as u64, size);
    assert!(matches!(e, Error::CacheSize { size: actual, limit, raw }
        if u64::from(actual) == size && limit == size - 1
            && raw == over.raw.iter().map(|b| b.bytes.len() as u64).sum::<u64>()));
    // The cache type's limit is the default.
    assert_eq!(tiny().set.file_size_limit, None);
}

/// Three elements of 8 bytes, the first naming a raw resource and the
/// second an array of its own.
fn bsp_array(set: &mut TagSet) -> Block {
    let raw = set.add_raw(vec![0x3d; 0x40], 0x200);
    let mut array = Block::zeroed(24).aligned(0x10);
    array.raw(0, RawRef::Local(raw)).block(8, 1, Block::new(vec![7; 4]));
    array.put_u32(16, 9);
    array
}

#[test]
fn a_pinned_bsp_takes_an_array_kept_in_the_ordinary_metadata() {
    let (source, before) = tiny().set.build().unwrap();
    // The BSP's own array at 8: its root follows the region's header.
    let pair = before.bsps[0].0 + 16 + 8;
    let lay = |set: &mut TagSet, count| {
        let array = bsp_array(set);
        set.bsp_arrays.push(BspArray { pair, count, array });
    };
    let mut set = TagSet::from_map(&mut read(source.clone())).unwrap();
    lay(&mut set, 3);
    let (built, layout) = set.build().unwrap();
    let mut map = read(built.clone());
    map.validate_checksum().unwrap();

    let at = |address: u32| (layout.index_offset + layout.index_size + address - layout.metadata_base) as usize;
    assert_eq!(word(&built, pair as usize), 3);
    let array = word(&built, pair as usize + 4);
    assert_eq!(array % 0x10, 0);
    assert!(array >= before.metadata_base + before.metadata_size, "after everything the map had");
    let raw = word(&built, at(array)) as usize;
    assert_eq!(&built[raw..raw + 0x40], [0x3d; 0x40]);
    assert_eq!(word(&built, at(array) + 8), 1);
    assert_eq!(&built[at(word(&built, at(array) + 12))..][..4], [7; 4]);
    assert_eq!(word(&built, at(array) + 16), 9);
    // Nothing else of the BSP is touched.
    let (from, size) = (before.bsps[0].0 as usize, before.bsps[0].1 as usize);
    let mut same = built[from..from + size].to_vec();
    let own = pair as usize - from;
    same[own..own + 8].copy_from_slice(&source[pair as usize..pair as usize + 8]);
    assert!(same == source[from..from + size]);

    // Streamed, the pair is a run over the source, and the file is the same.
    let mut streamed = TagSet::from_map_streamed(&mut read(source.clone())).unwrap();
    lay(&mut streamed, 3);
    let (parts, _) = streamed.build_streamed(&mut Cursor::new(source.as_slice())).unwrap();
    assert!(lay_streamed(&source, &parts) == built);

    // No elements: an empty pair, and nothing placed.
    let mut set = TagSet::from_map(&mut read(source.clone())).unwrap();
    set.bsp_arrays.push(BspArray { pair, count: 0, array: Block::zeroed(0) });
    let (emptied, layout) = set.build().unwrap();
    assert_eq!(emptied[pair as usize..pair as usize + 8], [0; 8]);
    assert_eq!(layout.metadata_size, before.metadata_size);
}

#[test]
fn bytes_of_a_pinned_bsp_are_written_over_where_they_are() {
    let (source, before) = tiny().set.build().unwrap();
    let at = before.bsps[0].0 + 16 + 4;
    let mut expected = TagSet::from_map(&mut read(source.clone())).unwrap().build().unwrap().0;
    let mut set = TagSet::from_map(&mut read(source.clone())).unwrap();
    set.bsp_patches.push((at, vec![0xd7; 3]));
    let (built, _) = set.build().unwrap();
    read(built.clone()).validate_checksum().unwrap();
    expected[at as usize..at as usize + 3].fill(0xd7);
    assert!(built[0x800..] == expected[0x800..]);

    let mut streamed = TagSet::from_map_streamed(&mut read(source.clone())).unwrap();
    streamed.bsp_patches.push((at, vec![0xd7; 3]));
    let (parts, _) = streamed.build_streamed(&mut Cursor::new(source.as_slice())).unwrap();
    assert!(lay_streamed(&source, &parts) == built);

    for (at, len) in [(0x40, 4), (read(source.clone()).header().index_offset - 4, 8)] {
        let mut set = TagSet::from_map(&mut read(source.clone())).unwrap();
        set.bsp_patches.push((at, vec![0; len]));
        assert!(set.build().is_err(), "{at:#x}");
    }
}

#[test]
fn a_bsp_array_outside_a_pinned_maps_bsps_is_refused() {
    let one = |pair| BspArray { pair, count: 1, array: Block::zeroed(4) };
    let mut fresh = tiny().set;
    fresh.bsp_arrays.push(one(0x1000));
    assert!(fresh.build().is_err(), "a set with nothing pinned builds its BSPs whole");
    let source = tiny().set.build().unwrap().0;
    let end = read(source.clone()).header().index_offset;
    for pairs in [vec![0x40], vec![end - 4], vec![0x1000, 0x1004]] {
        let mut set = TagSet::from_map(&mut read(source.clone())).unwrap();
        set.bsp_arrays.extend(pairs.iter().map(|p| one(*p)));
        assert!(set.build().is_err(), "{pairs:x?}");
    }
}

#[test]
fn a_reference_is_read_from_its_fixup_or_its_bytes() {
    let id = TagId(0xe174_0001);
    let mut block = Block::zeroed(0x20);
    block.tag_ref(0, id).tag_ref(8, TagId::NULL);
    block.put_u32(0x14, id.0);
    let named: Vec<_> = [0, 8, 0x10, 0x18, 0x20].map(|at| block.tag_at(at)).into();
    assert_eq!(named, [Some(id), None, Some(id), None, None]);
}

/// A tag laid from the tag tree has its references' datums as fixups, over
/// bytes that hold the reference's number in the stored tag.
#[test]
fn a_reference_is_read_from_its_datums_fixup() {
    let id = TagId(0xe174_0001);
    let mut block = Block::zeroed(0x10);
    block.put_u32(4, 1).tag_id(4, id);
    block.put_u32(0xc, 2).tag_id(0xc, TagId::NULL);
    assert_eq!([0, 8].map(|at| block.tag_at(at)), [Some(id), None]);
}
