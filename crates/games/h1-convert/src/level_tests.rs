//! Invented levels: the store tags a level's closure holds
//! (docs/games/h1/asset-store.md, slice 5, "Accept").

use std::collections::HashSet;

use h1_store::key;
use map::build::{Block, BspField, FixupKind, RawRef, TagPayload, TagSet};
use map::{CacheType, FourCC, TagId};
use tags::repo::{Body, Region, TagKey, Value};

use super::*;

const DESCRIPTOR: usize = 0x44;

fn group(set: &mut TagSet, g: &[u8; 4]) -> FourCC {
    let g = FourCC(*g);
    set.add_group(g, None, None);
    g
}

fn tag(set: &mut TagSet, g: &[u8; 4], name: &str, root: Block) -> TagId {
    let g = group(set, g);
    set.add_tag(g, name, TagPayload::Built(root)).unwrap()
}

/// A level: a scenario with one BSP descriptor, a script word naming the
/// level's shader, a reference to a retail Halo 2 tag; a BSP with a raw
/// section, naming the shader and itself.
struct Fixture {
    level: LevelSet,
    shader: TagId,
    retail: TagId,
}

fn fixture() -> Fixture {
    let mut set = TagSet::new(CacheType::Multiplayer, "m", "scenarios\\solo\\m\\m");
    let retail = tag(&mut set, b"bitm", "ui\\retail", Block::zeroed(0x10));
    let shader = tag(&mut set, b"shad", "levels\\m\\rock", Block::zeroed(0x10));
    let sbsp_id = {
        let g = group(&mut set, b"sbsp");
        set.add_tag(g, "levels\\m\\m", TagPayload::Empty).unwrap()
    };
    let ltmp_id = {
        let g = group(&mut set, b"ltmp");
        set.add_tag(g, "levels\\m\\m", TagPayload::Empty).unwrap()
    };
    let section = set.add_bsp(sbsp_id, Some(ltmp_id));
    let raw = set.add_raw(vec![1, 2, 3, 4, 5, 6, 7, 8], 0x200);
    // The BSP: a cluster naming the shader and its own BSP, with a raw
    // section.
    let mut cluster = Block::zeroed(0x20);
    cluster.tag_ref(0x8, shader).tag_id(0x10, sbsp_id).raw(0x14, RawRef::Local(raw));
    let mut sbsp = Block::zeroed(0x20);
    sbsp.block(0x4, 1, cluster);
    set.tag_mut(sbsp_id).unwrap().payload = TagPayload::Built(sbsp);
    set.tag_mut(ltmp_id).unwrap().payload = TagPayload::Built(Block::zeroed(0x10));
    // The scenario: one descriptor, an element of script data whose second
    // word is the shader's datum.
    let mut descriptor = Block::zeroed(DESCRIPTOR);
    for (k, field) in [BspField::FileOffset, BspField::Size, BspField::Address]
        .into_iter()
        .enumerate()
    {
        descriptor.fixup((4 * k) as u32, FixupKind::Bsp { section, field });
    }
    descriptor.tag_ref(0x10, sbsp_id).tag_ref(0x18, ltmp_id);
    let mut script = Block::zeroed(8);
    script.bytes[4..8].copy_from_slice(&shader.0.to_le_bytes());
    let mut scnr = Block::zeroed(0x240);
    scnr.block(0x210, 1, descriptor);
    scnr.block(0x100, 1, script);
    scnr.tag_ref(0x20, retail);
    let scenario = tag(&mut set, b"scnr", "scenarios\\solo\\m\\m", scnr);
    set.scenario = scenario;
    let from_level: HashSet<TagKey> = [TagKey::new(FourCC(*b"shad"), "levels\\m\\rock")]
        .into_iter()
        .collect();
    Fixture {
        level: LevelSet {
            set,
            from_level,
            scenario: "levels\\m\\m".into(),
            payloads: Default::default(),
        },
        shader,
        retail,
    }
}

fn read(t: &Built) -> &tags::repo::Tree {
    match &t.tag.body {
        Body::Tree(t) => t,
        _ => panic!("a tree"),
    }
}

#[test]
fn the_scenario_and_bsp_name_only_halo1_keys_and_listed_templates() {
    let f = fixture();
    let out = to_loose(&f.level, &|_| false).unwrap();
    assert_eq!(out.scenario.to_string(), "halo1\\levels\\m\\m.scnr");
    let keys: Vec<String> = out.tags.iter().map(|t| t.tag.key.to_string()).collect();
    assert_eq!(
        keys,
        [
            "halo1\\levels\\m\\m.scnr",
            "halo1\\levels\\m\\m.sbsp",
            "halo1\\levels\\m\\m.ltmp"
        ],
        "the scenario first, then its BSP and lightmap"
    );
    // Every reference of every tag is a `halo1\` key or a listed template.
    for t in &out.tags {
        for r in t.tag.references() {
            assert!(
                key::is_halo1(&r) || out.templates.contains(&r),
                "{} names {r}",
                t.tag.key
            );
        }
    }
    let retail = TagKey::new(FourCC(*b"bitm"), "ui\\retail");
    assert_eq!(out.templates.iter().collect::<Vec<_>>(), [&retail]);
    let shader = TagKey::new(FourCC(*b"shad"), "halo1\\levels\\m\\rock");
    assert!(out.reaches.contains(&shader));
    assert!(out.reaches.iter().all(key::is_halo1));
    let _ = (f.shader, f.retail);
}

#[test]
fn a_script_word_naming_a_datum_is_a_reference() {
    let f = fixture();
    let out = to_loose(&f.level, &|_| false).unwrap();
    let scnr = out.tags.iter().find(|t| t.tag.key.group == FourCC(*b"scnr")).unwrap();
    let shader = TagKey::new(FourCC(*b"shad"), "halo1\\levels\\m\\rock");
    // The word in the script block is a `Ref`, found by walking the tree.
    let tree = read(scnr);
    let hit = tree.nodes.iter().any(|n| {
        n.fields.iter().any(|(o, v)| matches!(v, Value::Ref(k) if *k == shader) && *o == 4)
    });
    assert!(hit, "the script word is a reference");
}

#[test]
fn recorded_inputs_survive_the_store_even_when_they_spell_template_datums() {
    use tags::repo::format::{decode, encode};

    let bitmap = TagKey::new(FourCC(*b"bitm"), r"ui\unrelated");
    let id = Refs::new().id(&bitmap);
    assert_eq!(id.0, 0xfc00_0000);
    // The first row and a later row both contain aligned datum-shaped
    // control bytes. The tail need not be a whole number of words.
    let streams = [
        vec![0x39, 0, 3, 1, 0, 0, 0, 0xfc, 0x3a],
        vec![0, 0, 0, 0xfc, 0x39, 1, 0, 0, 0, 0, 0, 0xfc],
    ];
    let mut rows = Block::zeroed(2 * 0x34);
    rows.data(0x2c, Block::new(streams[0].clone()));
    rows.data(0x34 + 0x2c, Block::new(streams[1].clone()));
    let mut root = Block::zeroed(0x400);
    root.block(0x110, 2, rows);
    let scenario = r"levels\m\m";
    let tags = [(id, bitmap.group, bitmap.path, 0)];
    let level = LevelSet {
        set: new_set(CacheType::Campaign, "m", scenario, &tags, root).unwrap(),
        from_level: HashSet::new(),
        scenario: scenario.into(),
        payloads: Default::default(),
    };
    let out = to_loose(&level, &|_| false).unwrap();
    assert!(out.templates.is_empty());
    let stored = decode(&encode(&out.tags[0].tag)).unwrap();
    let nodes = &stored.tree().unwrap().nodes;
    let [(0x110, Value::Block(rows))] = nodes[0].fields.as_slice() else {
        panic!("missing recording rows");
    };
    let rows = &nodes[*rows as usize];
    assert_eq!(rows.count, 2);
    assert_eq!(rows.fields.len(), 2);
    for (i, (offset, value)) in rows.fields.iter().enumerate() {
        assert_eq!(*offset as usize, i * 0x34 + 0x2c);
        let Value::Data(stream) = value else {
            panic!("missing stream");
        };
        let data = &nodes[*stream as usize];
        assert_eq!(data.bytes, streams[i]);
        assert!(data.fields.is_empty());
    }
}

#[test]
fn a_matching_data_offset_outside_recordings_still_resolves_datums() {
    let mut f = fixture();
    let id = f.level.set.scenario;
    let TagPayload::Built(root) = &mut f.level.set.tag_mut(id).unwrap().payload else {
        panic!("missing scenario");
    };
    let mut other = Block::zeroed(0x34);
    other.data(0x2c, Block::new(f.shader.0.to_le_bytes().to_vec()));
    root.block(0x118, 1, other);
    let out = to_loose(&f.level, &|_| false).unwrap();
    let tree = read(&out.tags[0]);
    let shader = f.level.key_of(f.shader).unwrap();
    assert!(tree.nodes.iter().any(|n| {
        n.bytes.len() == 4 && matches!(n.fields.as_slice(), [(0, Value::Ref(k))] if k == &shader)
    }));
}

#[test]
fn bsps_are_region_tags_and_the_descriptor_is_one_field() {
    let f = fixture();
    let out = to_loose(&f.level, &|_| false).unwrap();
    for t in &out.tags {
        let tree = read(t);
        let bsp = matches!(&t.tag.key.group.0, b"sbsp" | b"ltmp");
        assert_eq!(tree.region == Region::Bsp, bsp, "{}", t.tag.key);
    }
    let scnr = out.tags.iter().find(|t| t.tag.key.group == FourCC(*b"scnr")).unwrap();
    let bsps = read(scnr)
        .nodes
        .iter()
        .flat_map(|n| n.fields.iter())
        .filter(|(_, v)| matches!(v, Value::Bsp))
        .count();
    assert_eq!(bsps, 1, "three fixups, one descriptor field");
    // The BSP's section is a raw resource of the tag, once.
    let sbsp = out.tags.iter().find(|t| t.tag.key.group == FourCC(*b"sbsp")).unwrap();
    assert_eq!(sbsp.raws, vec![vec![1, 2, 3, 4, 5, 6, 7, 8]]);
}

/// The wide render path's `wgeo` tag, which nothing names, goes to the
/// store with the level whatever `extra` says, at its BSP's key, with its
/// render block; a build from the store reaches it as the BSP's companion.
#[test]
fn the_wide_geometry_goes_with_its_bsp() {
    let mut f = fixture();
    let raw = f.level.set.add_raw(vec![9; 16], 0x200);
    let mut root = Block::zeroed(0x5c);
    root.raw(0x30, RawRef::Local(raw));
    tag(&mut f.level.set, b"wgeo", "levels\\m\\m", root);
    let out = to_loose(&f.level, &|_| false).unwrap();
    let keys: Vec<String> = out.tags.iter().map(|t| t.tag.key.to_string()).collect();
    assert_eq!(
        keys,
        [
            "halo1\\levels\\m\\m.scnr",
            "halo1\\levels\\m\\m.sbsp",
            "halo1\\levels\\m\\m.ltmp",
            "halo1\\levels\\m\\m.wgeo"
        ]
    );
    let wgeo = &out.tags[3];
    assert_eq!(wgeo.raws, vec![vec![9; 16]]);
    assert_eq!(tags::repo::companion(&out.tags[1].tag.key), Some(wgeo.tag.key.clone()));
}

#[test]
fn a_tag_of_an_extra_group_is_the_levels_own() {
    let mut f = fixture();
    let lm = tag(&mut f.level.set, b"bitm", "levels\\m\\m_lightmap", Block::zeroed(0x10));
    f.level
        .from_level
        .insert(TagKey::new(FourCC(*b"bitm"), "levels\\m\\m_lightmap"));
    let _ = lm;
    let without = to_loose(&f.level, &|_| false).unwrap();
    assert_eq!(without.tags.len(), 3);
    let with = to_loose(&f.level, &|k| k.group == FourCC(*b"bitm")).unwrap();
    assert!(
        with.tags
            .iter()
            .any(|t| t.tag.key.to_string() == "halo1\\levels\\m\\m_lightmap.bitm")
    );
}

/// A level's own `unic` (b30's `h1\levels\b30\custom_object_names`) is
/// stored with its rows as the payload a build reads
/// (`level_sandbox::settle`); one the level built without them is refused
/// at the import, not at the build.
#[test]
fn a_levels_own_text_list_carries_its_payload() {
    let mut f = fixture();
    let path = "h1\\levels\\m\\custom_object_names";
    tag(&mut f.level.set, b"unic", path, Block::zeroed(0x34));
    let unic = TagKey::new(FourCC(*b"unic"), path);
    f.level.from_level.insert(unic.clone());
    let level_made = |k: &TagKey| k.group == FourCC(*b"unic");

    let e = to_loose(&f.level, &level_made).unwrap_err().to_string();
    assert!(
        e.contains("halo1\\h1\\levels\\m\\custom_object_names.unic") && e.contains("payload"),
        "{e}"
    );

    let rows = vec![1, 2, 3, 4];
    f.level.payloads.insert(unic, rows.clone());
    let out = to_loose(&f.level, &level_made).unwrap();
    let t = out
        .tags
        .iter()
        .find(|t| t.tag.key.to_string() == "halo1\\h1\\levels\\m\\custom_object_names.unic")
        .expect("the level puts its text list");
    let payload = h1_store::payload_of(&t.tag).expect("a payload");
    let at = read(t).raws.iter().position(|r| r == payload).unwrap();
    assert_eq!(t.raws[at], rows);
}

#[test]
fn a_datum_no_tag_holds_is_an_error_naming_the_field() {
    let mut f = fixture();
    let id = f.level.set.scenario;
    let Some(TagPayload::Built(root)) = f.level.set.tag_mut(id).map(|t| &mut t.payload) else {
        panic!()
    };
    root.tag_ref(0x30, TagId(0x1234_0002));
    let e = to_loose(&f.level, &|_| false).unwrap_err().to_string();
    assert!(e.contains("halo1\\levels\\m\\m.scnr") && e.contains("+0x30"), "{e}");
}
