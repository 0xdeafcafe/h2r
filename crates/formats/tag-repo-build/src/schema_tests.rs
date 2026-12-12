//! The map source reading what the schema's unpinner built: the two
//! schema tests that end in `MapSource` (they moved here from
//! `tags::schema::tests`, since `MapSource` is this crate's).
use std::collections::BTreeMap;
use std::io::Cursor;
use crate::{MapSource, SharedFiles};
use tags::repo::Body;
use tags::schema::{Field, Refusal, Schema, Struct, transplant};
use map::build::{Block, RawRef, TagPayload, TagSet};
use map::{CacheType, FourCC, Map, TagId};


const THNG: FourCC = FourCC(*b"thng");

/// An invented map: globals, scenario and `n` tags of an invented group.
/// Each `thng` root (0x30 bytes) has a block at 0x8 of `k` elements (0x14
/// bytes, a data reference at 0x4 and a string ID at 0x10), a tag reference
/// to the globals at 0x18, a raw pointer at 0x20, a bare datum (the scenario) at 0x24 and a float
/// at 0x2c. With `stray`, the last tag gets an undescribed pointer at 0x28.
fn invented(n: u32, stray: bool) -> (Map<Cursor<Vec<u8>>>, Vec<TagId>) {
    let mut set = TagSet::new(CacheType::Multiplayer, "schema", "invented\\schema");
    for g in [b"matg", b"scnr", b"thng"] {
        set.add_group(FourCC(*g), None, None);
    }
    set.globals = set
        .add_tag(
            FourCC(*b"matg"),
            "globals",
            TagPayload::Built(Block::zeroed(0x284)),
        )
        .unwrap();
    set.scenario = set
        .add_tag(
            FourCC(*b"scnr"),
            "scenario",
            TagPayload::Built(Block::zeroed(0x3e0)),
        )
        .unwrap();
    let raws = [
        set.add_raw(vec![1; 0x40], 0x200),
        set.add_raw(vec![2; 0x40], 0x200),
    ];
    let mut ids = Vec::new();
    for t in 0..n {
        let k = t % 3 + 1;
        let mut elems = Block::zeroed(0x14 * k as usize);
        for e in 0..k {
            let mut data = Block::new(vec![t as u8; (e + 3) as usize]).aligned(1);
            data.bytes[0] = e as u8;
            elems
                .put_u32((e * 0x14) as usize, 0x1234_0000 + e)
                .data(e * 0x14 + 4, data)
                .string_id(e * 0x14 + 0x10, if e % 2 == 0 { "alpha" } else { "beta" });
        }
        let mut root = Block::zeroed(0x30);
        root.put_u32(0, t)
            .block(8, k, elems)
            .tag_ref(0x18, set.globals)
            .raw(0x20, RawRef::Local(raws[t as usize % 2]))
            .tag_id(0x24, set.scenario)
            .put_f32(0x2c, 1.5);
        ids.push(
            set.add_tag(THNG, &format!("thing{t}"), TagPayload::Built(root))
                .unwrap(),
        );
    }
    let bytes = set.build().unwrap().0;
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    if stray {
        // Point the last tag's 0x28 at its own first byte, in place.
        let last = *ids.last().unwrap();
        let loc = map.tag(last).unwrap().location.unwrap();
        let mut set = TagSet::from_map(&mut map).unwrap();
        if let TagPayload::Pinned { bytes, .. } = &mut set.tag_mut(last).unwrap().payload {
            bytes[0x28..0x2c].copy_from_slice(&loc.address.to_le_bytes());
        }
        map = Map::from_reader(Cursor::new(set.build().unwrap().0)).unwrap();
    }
    (map, ids)
}

fn expected() -> Struct {
    let data = Struct {
        size: 1,
        align: 1,
        fields: BTreeMap::new(),
    };
    let elem = Struct {
        size: 0x14,
        align: 4,
        fields: BTreeMap::from([(4, Field::Block(Box::new(data))), (0x10, Field::StringId)]),
    };
    Struct {
        size: 0x30,
        align: 4,
        fields: BTreeMap::from([
            (8, Field::Block(Box::new(elem))),
            (0x18, Field::TagRef),
            (0x20, Field::Raw),
            (0x24, Field::TagId),
        ]),
    }
}


/// A pinned tag an edit grew: its 0x8 block moved to a larger array past
/// the metadata (`PinnedImage::grown`), the old array left in its bytes.
/// The plain unpin refuses it (the new array is in no tag); with the
/// grown arrays added it unpins, the new array its block, the old one
/// left out.
#[test]
fn a_grown_tag_unpins_with_its_new_array_and_without_its_old_one() {
    let (mut map, ids) = invented(1, false);
    let schema = Schema {
        groups: BTreeMap::from([(THNG, expected())]),
    };
    let id = ids[0];
    let mut set = TagSet::from_map(&mut map).unwrap();
    let TagPayload::Pinned { address, bytes } = &set.tag(id).unwrap().payload else {
        panic!("pinned");
    };
    let (at, root) = (*address, bytes.clone());
    let word = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let old = word(&root, 0xc);
    let old_elem = map
        .read_file_range(map.file_offset(old, 0x14).unwrap(), 0x14)
        .unwrap();
    // Two elements with no data, each keeping the old string ID.
    let mut grown = vec![0u8; 0x28];
    for e in 0..2 {
        grown[e * 0x14..e * 0x14 + 4].copy_from_slice(&(0x5678_0000 + e as u32).to_le_bytes());
        grown[e * 0x14 + 0x10..e * 0x14 + 0x14].copy_from_slice(&old_elem[0x10..0x14]);
    }
    // The arrays the edit replaces: the old element and its data.
    let replaced = vec![
        (old, word(&root, 8) * 0x14),
        (word(&old_elem, 8), word(&old_elem, 4)),
    ];
    let pinned = set.pinned.as_mut().unwrap();
    let new = pinned.metadata_base + pinned.metadata_size.next_multiple_of(16);
    pinned.metadata_size = new - pinned.metadata_base + grown.len() as u32;
    pinned.unowned.push((new, grown.clone()));
    pinned.grown.push(map::build::GrownTag {
        tag: id,
        region: new,
        replaced: replaced.clone(),
    });
    let TagPayload::Pinned { bytes, .. } = &mut set.tag_mut(id).unwrap().payload else {
        unreachable!()
    };
    bytes[8..0xc].copy_from_slice(&2u32.to_le_bytes());
    bytes[0xc..0x10].copy_from_slice(&new.to_le_bytes());
    assert!((at..at + root.len() as u32).contains(&old), "the old array is the tag's own");
    let image = set.build().unwrap().0;
    let mut built = Map::from_reader(Cursor::new(image.clone())).unwrap();

    let mut dst = TagSet::from_map(&mut built).unwrap();
    let mut plain = transplant::Unpinner::new(&schema, &mut built).unwrap();
    let refused = plain.unpin(&mut built, &[id], &mut dst).unwrap().unwrap_err();
    assert_eq!(refused[0].detail.refusal, Refusal::OutOfBounds);

    let mut u = transplant::Unpinner::new(&schema, &mut built).unwrap();
    u.add_grown(&mut built, [id], [(new, grown.clone())]);
    assert_eq!(u.unpin(&mut built, &[id], &mut dst).unwrap().unwrap(), 1);
    let TagPayload::Built(tree) = &dst.tag(id).unwrap().payload else {
        panic!("built");
    };
    let block = tree
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            map::build::FixupKind::Block { count, child } if f.offset == 8 => Some((*count, child)),
            _ => None,
        })
        .unwrap();
    assert_eq!(block.0, 2);
    assert_eq!(block.1.bytes.len(), grown.len());
    assert_eq!(word(&block.1.bytes, 0), 0x5678_0000);
    assert_eq!(word(&block.1.bytes, 0x14), 0x5678_0001);

    // Read by path (the fresh build's from-scratch read), with the new
    // arrays added: the tag's two elements are read, and it is taken
    // exactly only when the replaced arrays are named, since no field
    // points at those bytes any more.
    let read = |replaced: &[(u32, u32)]| {
        let mut shared = SharedFiles::default();
        let map = Map::from_reader(Cursor::new(image.clone())).unwrap();
        let mut source = MapSource::new(&schema, map, &mut shared).unwrap();
        source.add_regions([(new, grown.clone())]);
        source.add_replaced(replaced.iter().copied());
        let Body::Tree(tree) = source.extract(id).unwrap().unwrap().body else {
            panic!("a tree");
        };
        assert_eq!(tree.nodes.iter().filter(|n| n.count == 2).count(), 1);
        tree.losses
    };
    let missed = read(&[]);
    assert_eq!(missed.len(), 1, "{missed:?}");
    assert!(missed[0].contains("no array covers"), "{missed:?}");
    assert_eq!(read(&replaced), Vec::<String>::new());
}

#[test]
fn matg_locales_use_descriptor_lengths_across_a_large_raw_gap() {
    use tags::localization::{Language, Localization};

    let matg = FourCC(*b"matg");
    let scnr = FourCC(*b"scnr");
    let mut src = TagSet::new(CacheType::Campaign, "locale", "levels\\locale");
    src.add_group(matg, None, None);
    src.add_group(scnr, None, None);
    let index = src.add_raw(vec![0, 0, 0, 1, 0, 0, 0, 0], 0x200);
    let blob = src.add_raw(b"x\0".to_vec(), 0x200);
    let mut globals = Block::zeroed(0x284);
    globals
        .put_u32(0x190, 1)
        .put_u32(0x194, 2)
        .raw(0x198, RawRef::Local(index))
        .raw(0x19c, RawRef::Local(blob));
    src.globals = src
        .add_tag(matg, "globals", TagPayload::Built(globals))
        .unwrap();
    src.scenario = src
        .add_tag(
            scnr,
            "levels\\locale",
            TagPayload::Built(Block::zeroed(0x3e0)),
        )
        .unwrap();
    let (_, layout) = src.build().unwrap();
    let globals_id = src.globals;
    let TagPayload::Built(globals) = &mut src.tag_mut(globals_id).unwrap().payload else {
        unreachable!();
    };
    // Retail uses a nonzero file offset even when both lengths are zero.
    // The next recognized boundary would make that a read over 64 MiB.
    globals
        .put_u32(0x278, layout.index_offset)
        .put_u32(0x27c, layout.index_offset);
    let bytes = src.build().unwrap().0;
    let mut map = Map::from_reader(Cursor::new(&bytes[..])).unwrap();
    let schema = Schema::builtin();
    let mut dst = TagSet::from_map(&mut map).unwrap();
    let mut u = transplant::Unpinner::new(schema, &mut map).unwrap();
    u.add_starts([layout.index_offset + (80 << 20)]);
    assert_eq!(
        u.unpin(&mut map, &[globals_id], &mut dst).unwrap().unwrap(),
        1
    );
    assert_eq!(u.raw, (2, 10));
    assert_eq!(
        dst.raw.iter().map(|r| r.bytes.len()).collect::<Vec<_>>(),
        [8, 2, 0]
    );
    let mut rebuilt = Map::from_reader(Cursor::new(dst.build().unwrap().0)).unwrap();
    let locales = Localization::read(&mut rebuilt).unwrap();
    assert_eq!(locales.table(Language::English).bytes(0), Some(&b"x"[..]));
    assert_eq!(locales.descriptors[8].count, 0);
    assert_eq!(locales.descriptors[8].data_size, 0);

    // The dense-index build reads the same exact extents via MapSource.
    let mut shared = SharedFiles::default();
    let mut source = MapSource::new(schema, map, &mut shared).unwrap();
    let Body::Tree(globals) = source.extract(globals_id).unwrap().unwrap().body else {
        panic!("globals should extract as a tree");
    };
    assert_eq!(
        globals.raws.iter().map(|r| r.len).collect::<Vec<_>>(),
        [8, 2, 0]
    );
}

#[test]
fn campaign_rebuild_rebinds_script_literals_and_scenery() {
    use crate::build::{BuildOptions, from_source};
    use tags::bytes::u32_at;
    use tags::repo::{TagKey, Value};

    let opts = BuildOptions {
        cache_type: CacheType::Campaign,
        name: "syntax".into(),
        scenario: TagKey::new(FourCC(*b"scnr"), "levels\\syntax"),
        globals: TagKey::new(FourCC(*b"matg"), "globals"),
        strings: vec![Some("dummy".into()), Some("extra".into())],
        header_template: None,
        low_detail: None,
        index_word_14: 0,
    };
    let mut set = TagSet::new(opts.cache_type, &opts.name, &opts.scenario.path);
    set.salt_base = 0xde00;
    for group in [b"matg", b"scnr", b"effe"] {
        set.add_group(FourCC(*group), None, None);
    }
    set.globals = set
        .add_tag(
            opts.globals.group,
            &opts.globals.path,
            TagPayload::Built(Block::zeroed(0x284)),
        )
        .unwrap();
    let effect = TagKey::new(FourCC(*b"effe"), "beam");
    let id = set
        .add_tag(
            effect.group,
            &effect.path,
            TagPayload::Built(Block::zeroed(0x30)),
        )
        .unwrap();
    // No separate script dependency list. Only the literal pulls in beam.
    let mut syntax = Block::zeroed(0x14 * 3);
    for (i, (op, ty)) in [(33, 33), (11, 11), (33, 2)].into_iter().enumerate() {
        let at = 0x14 * i;
        syntax
            .put_u16(at, 1)
            .put_u16(at + 2, op)
            .put_u16(at + 4, ty)
            .put_u16(at + 6, 9)
            .put_u32(at + 8, 0x800c_1c98);
    }
    syntax
        .tag_id(0x10, id)
        .string_id(0x24, "gate")
        .put_u32(0x38, id.0);
    let mut scenery = Block::zeroed(0x5c);
    scenery
        .string_id(0x34, "open")
        .block(0x50, 2, Block::new(vec![0, 0, 1, 0, 1, 0, 2, 0]));
    let mut scenario = Block::zeroed(0x3e0);
    scenario.block(0x50, 1, scenery).block(0x238, 3, syntax);
    set.scenario = set
        .add_tag(
            opts.scenario.group,
            &opts.scenario.path,
            TagPayload::Built(scenario),
        )
        .unwrap();
    let source_map = Map::from_reader(Cursor::new(set.build().unwrap().0)).unwrap();
    let mut shared = SharedFiles::default();
    let mut source = MapSource::new(Schema::builtin(), source_map, &mut shared).unwrap();
    let roots = [opts.scenario.clone(), opts.globals.clone()];
    let (built, _, closure) = from_source(&mut source, &roots, &opts).unwrap();
    let rebound = built.find(effect.group, &effect.path).unwrap();
    assert_ne!(id, rebound);
    let scnr = closure
        .tags
        .iter()
        .find(|t| t.key == opts.scenario)
        .unwrap();
    let tree = scnr.tree().unwrap();
    assert!(tree.losses.is_empty(), "{:?}", tree.losses);
    let slots = tree.nodes.iter().find(|n| n.size == 0x14).unwrap();
    assert_eq!(
        slots.fields,
        [
            (0x10, Value::Ref(effect)),
            (0x24, Value::String("gate".into()))
        ]
    );
    let mut map = Map::from_reader(Cursor::new(built.build().unwrap().0)).unwrap();
    let addr = map.tag(built.scenario).unwrap().location.unwrap().address;
    let bytes = map.read_tag_bytes(built.scenario).unwrap();
    let child = |o| (u32_at(&bytes, o + 4) - addr) as usize;
    let text = |o| map.strings()[(u32_at(&bytes, o) & 0x00ff_ffff) as usize].as_deref();
    let at = child(0x238);
    assert_eq!(u32_at(&bytes, at + 0x10), rebound.0);
    assert_eq!(text(at + 0x24), Some("gate"));
    assert_eq!(u32_at(&bytes, at + 0x38), id.0);
    let scenery = child(0x50);
    assert_eq!(text(scenery + 0x34), Some("open"));
    let refs = child(scenery + 0x50);
    assert_eq!(u32_at(&bytes, refs + 4), 0x0002_0001);
}

#[test]
fn scenario_rebuild_keeps_bsp_geometry_collision_and_lightmap() {
    use crate::build::{BuildOptions, from_source};
    use map::build::{BspField, FixupKind};
    use tags::repo::{TagKey, Value};

    let opts = BuildOptions {
        cache_type: CacheType::Multiplayer,
        name: "structure".into(),
        scenario: TagKey::new(FourCC(*b"scnr"), "levels\\structure"),
        globals: TagKey::new(FourCC(*b"matg"), "globals"),
        strings: Vec::new(),
        header_template: None,
        low_detail: None,
        index_word_14: 0,
    };
    let mut set = TagSet::new(opts.cache_type, &opts.name, &opts.scenario.path);
    for group in [b"matg", b"scnr", b"sbsp", b"ltmp"] {
        set.add_group(FourCC(*group), None, None);
    }
    set.globals = set
        .add_tag(
            opts.globals.group,
            &opts.globals.path,
            TagPayload::Built(Block::zeroed(0x284)),
        )
        .unwrap();
    set.scenario = set
        .add_tag(opts.scenario.group, &opts.scenario.path, TagPayload::Empty)
        .unwrap();
    let bsp = set
        .add_tag(FourCC(*b"sbsp"), "world", TagPayload::Empty)
        .unwrap();
    let mut collision = Block::zeroed(0x40);
    collision.block(0, 1, Block::zeroed(8).aligned(8));
    let raw = set.add_raw(vec![0x37; 49], 0x200);
    let mut clusters = Block::zeroed(2 * 0xb0);
    clusters
        .raw(0xb0 + 0x28, RawRef::Local(raw))
        .put_u32(0xb0 + 0x2c, 49)
        .tag_id(0xb0 + 0x40, bsp);
    let mut definitions = Block::zeroed(0xc8);
    definitions.block(0x70, 1, Block::zeroed(8).aligned(8));
    let mut world = Block::zeroed(0x23c);
    world
        .block(0x14, 1, collision)
        .block(0x9c, 2, clusters)
        .block(0x138, 1, definitions);
    set.tag_mut(bsp).unwrap().payload = TagPayload::Built(world);

    let mut group = Block::zeroed(0x68);
    group.block(8, 1, Block::new(vec![0x71; 0x400]).aligned(64));
    let mut lightmap = Block::zeroed(0x104);
    lightmap.block(0x80, 1, group);
    let light = set
        .add_tag(FourCC(*b"ltmp"), "light", TagPayload::Built(lightmap))
        .unwrap();
    let section = set.add_bsp(bsp, Some(light));
    let mut descriptor = Block::zeroed(0x44);
    for (offset, field) in [
        (0, BspField::FileOffset),
        (4, BspField::Size),
        (8, BspField::Address),
    ] {
        descriptor.fixup(offset, FixupKind::Bsp { section, field });
    }
    descriptor.tag_ref(0x10, bsp).tag_ref(0x18, light);
    let mut slot = Block::zeroed(0xc64);
    slot.put_u32(0x8cc, 0x1234_5678);
    let mut menu = Block::zeroed(0x18);
    menu.block(0x10, 1, slot);
    let mut scenario = Block::zeroed(0x3e0);
    scenario.block(0x210, 1, descriptor).block(0x398, 1, menu);
    let scnr = set.scenario;
    set.tag_mut(scnr).unwrap().payload = TagPayload::Built(scenario);

    let (mut image, layout) = set.build().unwrap();
    let (file, size) = layout.bsps[0];
    let bytes = &mut image[file as usize..(file + size) as usize];
    let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let child = |b: &[u8], at: usize| (word(b, at + 4) - layout.bsp_base) as usize;
    // A packed child pair and two UTF-16 code units that look like pointers.
    let nodes = child(bytes, child(bytes, 16 + 0x14));
    bytes[nodes + 4..nodes + 8].copy_from_slice(&layout.bsp_base.to_le_bytes());
    let group = child(bytes, (word(bytes, 8) - layout.bsp_base) as usize + 0x80);
    let palette = child(bytes, group + 8);
    bytes[group + 0x68..palette].fill(0xaf);
    let used = word(bytes, 0);
    bytes[used as usize..].fill(0xaf);
    bytes[..4].copy_from_slice(&size.to_le_bytes());
    let map = Map::from_reader(Cursor::new(&image[..])).unwrap();
    let loc = map.tag(scnr).unwrap().location.unwrap();
    let file_at = loc.file_offset().unwrap() as usize;
    let child = |b: &[u8], at: usize| file_at + (word(b, at + 4) - loc.address) as usize;
    let slot = child(&image, child(&image, file_at + 0x398) + 0x10);
    image[slot + 0x974..slot + 0x978].copy_from_slice(&loc.address.to_le_bytes());

    let mut shared = SharedFiles::default();
    let read = |data| Map::from_reader(Cursor::new(data)).unwrap();
    let mut source = MapSource::new(Schema::builtin(), read(image.clone()), &mut shared).unwrap();
    let roots = [opts.scenario.clone(), opts.globals.clone()];
    let (built, report, closure) = from_source(&mut source, &roots, &opts).unwrap();
    assert_eq!(report.bsps, 1);
    assert_eq!(report.raw, (1, 49));
    assert_eq!(built.raw[0].bytes, [0x37; 49]);
    assert_eq!(closure.tags.len(), 4);
    let mut rebuilt_shared = SharedFiles::default();
    let mut rebuilt = MapSource::new(
        Schema::builtin(),
        read(built.build().unwrap().0),
        &mut rebuilt_shared,
    )
    .unwrap();
    for tag in &closure.tags {
        let tree = tag.tree().unwrap();
        assert!(tree.losses.is_empty(), "{}: {:?}", tag.key, tree.losses);
        let id = built.find(tag.key.group, &tag.key.path).unwrap();
        assert_eq!(rebuilt.extract(id).unwrap().unwrap(), *tag);
        if tag.key.group == FourCC(*b"sbsp") {
            assert!(
                tree.nodes
                    .iter()
                    .any(|n| n.size == 8 && word(&n.bytes, 4) == layout.bsp_base)
            );
            assert!(tree.nodes.iter().any(|n| {
                n.size == 0xc8
                    && n.fields
                        .iter()
                        .any(|(o, v)| *o == 0x70 && matches!(v, Value::Block(_)))
            }));
            assert!(tree.nodes.iter().any(|n| {
                n.size == 0xb0
                    && n.fields
                        .contains(&(0xb0 + 0x40, Value::Ref(tag.key.clone())))
            }));
        }
        if tag.key.group == FourCC(*b"ltmp") {
            assert!(
                tree.nodes
                    .iter()
                    .any(|n| n.align == 64 && n.bytes == [0x71; 0x400])
            );
        }
    }
    // Four bytes past the last array in a non-page-sized region are a loss.
    image[file as usize..file as usize + 4].copy_from_slice(&(used + 4).to_le_bytes());
    let mut source = MapSource::new(Schema::builtin(), read(image), &mut shared).unwrap();
    let tag = source.extract(light).unwrap().unwrap();
    assert_eq!(
        tag.tree().unwrap().losses,
        ["4 nonzero bytes in 1 ranges no array covers"]
    );
}

#[test]
fn packed_plane_and_shader_values_do_not_become_addresses() {
    use tags::schema::{Memory, walk};

    let schema = Schema::builtin();
    let child = |group, path: &[u32]| {
        let mut layout = &schema.groups[&FourCC(group)];
        for offset in path {
            let Field::Block(element) = &layout.fields[offset] else {
                panic!("missing block at {offset:#x}");
            };
            layout = element;
        }
        layout
    };

    // The Z component of a plane normal can be a negative subnormal.
    let base = 0x802c_0400u32;
    let mut plane = vec![0; 16];
    plane[..4].copy_from_slice(&1.0f32.to_le_bytes());
    plane[8..12].copy_from_slice(&base.to_le_bytes());
    let mem = Memory::from_regions(vec![(base, plane)], vec![]);
    walk(child(*b"coll", &[0x1c, 4, 4, 0xc]), base, &mem).unwrap();

    // The two bytes after the pass belong to compiler padding. The next
    // two animation ranges are inline, even if their bits look like a file offset.
    let pass = child(*b"prt3", &[0x8c, 0x2c]);
    let mem = Memory::from_regions(vec![(base, base.to_le_bytes().to_vec())], vec![]);
    let walked = walk(pass, base, &mem).unwrap();
    assert_eq!(walked.arrays, [(0, 2)]);
    for off in [0x1c, 0x2c, 0x34] {
        assert_eq!(child(*b"prt3", &[0x8c, off]), child(*b"shad", &[0x20, off]));
    }
}
