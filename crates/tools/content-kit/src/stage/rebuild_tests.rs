//! A new structure over a map this build made: which tags are hidden, the
//! picture keys refused, and the scenario made ready. No disc.

use std::collections::{HashMap, HashSet};

use ::map::{CacheType, FourCC};
use tags::repo::{Body, LooseTag, Node, Region, TagKey, Tree, Value};

use crate::stage::kit::{BITM, Keys, LTMP, SBSP, SCNR, SHAD, SKY};
use crate::stage::map::{BSPS, Base, own_scenario, rebuild_free, rebuild_hidden};
use crate::stage::sky::SKIES;

const SCENARIO: &str = "scenarios\\multi\\mine\\mine";

fn key(group: FourCC, path: &str) -> TagKey {
    TagKey::new(group, path)
}

fn base(keys: Vec<TagKey>) -> Base {
    Base {
        map: "mine".into(),
        cache_type: CacheType::Multiplayer,
        scenario: key(SCNR, SCENARIO),
        globals: key(FourCC(*b"matg"), "globals\\globals"),
        keys,
        strings: Vec::new(),
        header: vec![0; 0x800],
        low_detail: None,
        index_word_14: 0,
        datums: HashMap::new(),
    }
}

#[test]
fn the_old_structure_is_hidden_and_the_rest_kept() {
    let keys = Keys::new(SCENARIO);
    let mut held = keys.all();
    let picture_bitmap = key(BITM, "scenarios\\multi\\mine\\bitmaps\\import\\brick");
    let picture_shader = key(SHAD, "scenarios\\multi\\mine\\Shaders\\Import\\brick");
    let other_sbsp = key(SBSP, "scenarios\\multi\\other\\other");
    let other_ltmp = key(LTMP, "scenarios\\multi\\other\\other_lightmap");
    let kept = [
        key(SHAD, "scenarios\\multi\\mine\\shaders\\grass"),
        key(BITM, "scenarios\\multi\\other\\bitmaps\\import\\brick"),
        key(FourCC(*b"bloc"), "objects\\blockout\\wall"),
        key(SKY, "sky\\day\\day"),
        key(SCNR, SCENARIO),
    ];
    held.extend([picture_bitmap.clone(), picture_shader.clone(), other_sbsp.clone(), other_ltmp.clone()]);
    held.extend(kept.iter().cloned());

    let hidden = rebuild_hidden(&keys, &held);
    for k in keys.all().iter().filter(|k| **k != keys.scenario) {
        assert!(hidden.contains(k), "{k} is not hidden");
    }
    for k in [&picture_bitmap, &picture_shader, &other_sbsp, &other_ltmp] {
        assert!(hidden.contains(k), "{k} is not hidden");
    }
    for k in &kept {
        assert!(!hidden.contains(k), "{k} is hidden");
    }
    // Only what the map holds.
    assert!(hidden.iter().all(|k| held.contains(k)));
}

#[test]
fn a_picture_key_clashes_only_with_a_kept_tag() {
    let keys = Keys::new(SCENARIO);
    let replaced = key(BITM, &keys.beside("bitmaps\\import\\brick"));
    let foreign = key(SHAD, "levels\\shared\\shaders\\brick");
    let b = base(vec![replaced.clone(), foreign.clone()]);
    let hidden = rebuild_hidden(&keys, &b.keys);
    rebuild_free(&b, &hidden, std::slice::from_ref(&replaced)).expect("the old picture is replaced");
    rebuild_free(&b, &hidden, &[key(SHAD, &keys.beside("shaders\\import\\new"))])
        .expect("a picture the map does not hold");
    assert!(rebuild_free(&b, &HashSet::new(), &[replaced]).is_err());
    assert!(rebuild_free(&b, &hidden, &[foreign]).is_err());
}

fn node(size: u32, count: u32, fields: Vec<(u32, Value)>) -> Node {
    Node {
        bytes: vec![0; (size * count) as usize],
        count,
        size,
        align: 4,
        fields,
    }
}

fn put(bytes: &mut [u8], at: usize, v: u32) {
    bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// The map's scenario as read back: its skies block naming `sky`, its BSP
/// descriptor naming the map's level with its section words, a crate.
fn scenario(keys: &Keys, sky: &TagKey) -> LooseTag {
    let mut root = node(
        0x3e0,
        1,
        vec![
            (SKIES, Value::Block(1)),
            (BSPS, Value::Block(2)),
        ],
    );
    for at in [SKIES, BSPS] {
        put(&mut root.bytes, at as usize, 1);
    }
    let mut skies = node(8, 1, vec![(4, Value::Ref(sky.clone()))]);
    put(&mut skies.bytes, 0, SKY.as_u32());
    let mut desc = node(
        0x44,
        1,
        vec![
            (0, Value::Bsp),
            (0x14, Value::Ref(keys.sbsp.clone())),
            (0x1c, Value::Ref(keys.ltmp.clone())),
        ],
    );
    put(&mut desc.bytes, 0x10, SBSP.as_u32());
    put(&mut desc.bytes, 0x18, LTMP.as_u32());
    LooseTag {
        key: keys.scenario.clone(),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![root, skies, desc],
            raws: Vec::new(),
            losses: Vec::new(),
        }),
    }
}

fn tree(t: &LooseTag) -> &Tree {
    let Body::Tree(tree) = &t.body else {
        panic!("an alias")
    };
    tree
}

#[test]
fn the_stage_dome_is_named_again_and_a_base_sky_kept() {
    let keys = Keys::new(SCENARIO);
    let (tag, sky, gaps) = own_scenario(scenario(&keys, &keys.sky), &keys).expect("ready");
    assert!(gaps.is_empty());
    assert_eq!(sky, None);
    let t = tree(&tag);
    assert!(!t.nodes[0].fields.iter().any(|(o, _)| *o == SKIES));
    assert_eq!(&t.nodes[0].bytes[SKIES as usize..SKIES as usize + 8], &[0; 8]);
    // The scenario no longer names the dome anywhere: the closure follows
    // every node's references, and the dome is hidden from the rebuild.
    assert!(!tag.references().contains(&keys.sky), "{:?}", tag.references());
    // The section words go; the level's references stay.
    let desc = &t.nodes[2];
    assert!(!desc.fields.iter().any(|(_, v)| matches!(v, Value::Bsp)));
    assert!(desc.fields.contains(&(0x14, Value::Ref(keys.sbsp.clone()))));
    assert!(desc.fields.contains(&(0x1c, Value::Ref(keys.ltmp.clone()))));
    assert_eq!(tag.key, keys.scenario);

    let day = key(SKY, "sky\\day\\day");
    let (tag, sky, _) = own_scenario(scenario(&keys, &day), &keys).expect("ready");
    assert_eq!(sky, Some(day));
    assert!(!tree(&tag).nodes[0].fields.iter().any(|(o, _)| *o == SKIES));
}

#[test]
fn a_scenario_naming_another_level_is_refused() {
    let keys = Keys::new(SCENARIO);
    let other = Keys::new("scenarios\\multi\\other\\other");
    let tag = scenario(&other, &other.sky);
    let mut tag = LooseTag {
        key: keys.scenario.clone(),
        ..tag
    };
    assert!(own_scenario(tag.clone(), &keys).is_err());
    if let Body::Tree(t) = &mut tag.body {
        t.nodes[2].count = 2;
    }
    assert!(own_scenario(tag, &keys).is_err());
}

#[test]
fn dead_bytes_are_gaps_and_a_lost_block_stays_a_loss() {
    let keys = Keys::new(SCENARIO);
    let dead = "62 nonzero bytes in 1 ranges no array covers";
    let lost = "block +0x50 (scenery) left empty: 3 elements";
    let mut tag = scenario(&keys, &keys.sky);
    if let Body::Tree(t) = &mut tag.body {
        t.losses = vec![
            format!("block +{SKIES:#x} (skies) left empty: 1 elements"),
            dead.to_owned(),
            lost.to_owned(),
        ];
    }
    let (tag, _, gaps) = own_scenario(tag, &keys).expect("ready");
    // Bytes nothing reaches (a removed placement's old elements) are
    // recorded; the skies block is rebuilt anyway; a block that could not
    // be read stays a loss, which stops the build.
    assert_eq!(gaps, [dead]);
    assert_eq!(tree(&tag).losses, [lost]);
}
