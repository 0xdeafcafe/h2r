//! An invented multiplayer base for building and reading a stage without a disc.

use std::collections::HashMap;

use ::map::{CacheType, FourCC, TagGroup};
use tags::repo::{Body, LooseTag, Node, RawRes, Region, TagKey, TagSource, Tree, Value};

use crate::stage::kit::{FIXED, LTMP, SBSP, SCNR, STEM, biped};
use crate::stage::map::Base;

pub const SCENARIO: &str = "scenarios\\multi\\test\\test";
pub const HEIGHT: f32 = 0.62;
pub const RADIUS: f32 = 0.21;
/// The bipd's datum on the invented base, held by a script word.
pub const BIPED_DATUM: u32 = 0xe175_0001;

fn g(s: &[u8; 4]) -> FourCC {
    FourCC(*s)
}

fn put(bytes: &mut [u8], at: usize, v: u32) {
    bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn tag(key: TagKey, region: Region, nodes: Vec<Node>) -> LooseTag {
    LooseTag {
        key,
        body: Body::Tree(Tree {
            region,
            format: Default::default(),
            nodes,
            raws: Vec::new(),
            losses: Vec::new(),
        }),
    }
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

pub struct Fake {
    pub tags: Vec<LooseTag>,
}

impl TagSource for Fake {
    fn keys(&self) -> Vec<TagKey> {
        self.tags.iter().map(|t| t.key.clone()).collect()
    }
    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        Ok(self.tags.iter().find(|t| &t.key == key).cloned())
    }
    fn raw(&mut self, raw: &RawRes) -> tags::repo::Result<Vec<u8>> {
        Err(tags::repo::Error::Invalid(format!("no raw {}", raw.hex())))
    }
    fn groups(&self) -> Vec<TagGroup> {
        let mut out: Vec<TagGroup> = Vec::new();
        for t in &self.tags {
            if !out.iter().any(|x| x.class == t.key.group) {
                out.push(TagGroup {
                    class: t.key.group,
                    parent: None,
                    grandparent: None,
                });
            }
        }
        out
    }
}

/// The globals, scenario, structure, lightmap and biped keys.
pub fn keys() -> (TagKey, TagKey, TagKey, TagKey, TagKey) {
    (
        TagKey::new(g(b"matg"), "globals\\globals"),
        TagKey::new(SCNR, SCENARIO),
        TagKey::new(SBSP, SCENARIO),
        TagKey::new(LTMP, format!("{SCENARIO}_lightmap")),
        TagKey::new(g(b"bipd"), biped()),
    )
}

/// The invented base and its description.
pub fn make() -> (Fake, Base) {
    let (globals, scenario, sbsp, ltmp, biped) = keys();
    let mut tags = Vec::new();

    // The globals: two global materials, the floor's second.
    let mut root = node(0x158, 1, vec![(0x150, Value::Block(1))]);
    put(&mut root.bytes, 0x150, 2);
    let list = node(
        0xb4,
        2,
        vec![
            (0, Value::String("hard_metal_thin".into())),
            (0xb4, Value::String(crate::stage::kit::floor_material().into())),
        ],
    );
    tags.push(tag(globals.clone(), Region::Metadata, vec![root, list]));

    // The player.
    let mut root = node(0x280, 1, Vec::new());
    root.bytes[0x268..0x26c].copy_from_slice(&HEIGHT.to_le_bytes());
    root.bytes[0x270..0x274].copy_from_slice(&RADIUS.to_le_bytes());
    tags.push(tag(biped.clone(), Region::Metadata, vec![root]));

    // The stems and the default bitmaps, each a 16 by 16 image.
    for stem in [h1_convert::shad::TEX_BUMP.stem, h1_convert::shad::SKY_PICTURE.stem] {
        tags.push(tag(
            TagKey::new(STEM, stem),
            Region::Metadata,
            vec![node(4, 1, Vec::new())],
        ));
    }
    for f in FIXED {
        let mut root = node(0x4c, 1, vec![(0x44, Value::Block(1))]);
        put(&mut root.bytes, 0x44, 1);
        let mut image = node(0x74, 1, Vec::new());
        image.bytes[4..6].copy_from_slice(&16u16.to_le_bytes());
        image.bytes[6..8].copy_from_slice(&16u16.to_le_bytes());
        tags.push(tag(
            TagKey::new(g(b"bitm"), f.path()),
            Region::Metadata,
            vec![root, image],
        ));
    }

    // The level the stage replaces.
    tags.push(tag(
        sbsp.clone(),
        Region::Bsp,
        vec![node(0x280, 1, Vec::new())],
    ));
    tags.push(tag(
        ltmp.clone(),
        Region::Bsp,
        vec![node(0x200, 1, Vec::new())],
    ));

    // The scenario: a scenery placement and its palette entry, a
    // starting location, the BSP descriptor, a script node holding the
    // biped's datum.
    let mut root = node(
        0x3e0,
        1,
        vec![
            (0x50, Value::Block(1)),
            (0x58, Value::Block(2)),
            (0x100, Value::Block(3)),
            (0x210, Value::Block(4)),
            (0x238, Value::Block(5)),
        ],
    );
    for at in [0x50, 0x58, 0x100, 0x210, 0x238] {
        put(&mut root.bytes, at, 1);
    }
    let scenery = node(0x5c, 1, Vec::new());
    let mut palette = node(
        0x28,
        1,
        vec![(
            4,
            Value::Ref(TagKey::new(g(b"scen"), "scenery\\rock\\rock")),
        )],
    );
    put(&mut palette.bytes, 0, u32::from_le_bytes(*b"scen"));
    let mut start = node(0x34, 1, Vec::new());
    start.bytes[0x2c..0x2e].copy_from_slice(&(-1i16).to_le_bytes());
    let mut desc = node(
        0x44,
        1,
        vec![
            (0, Value::Bsp),
            (0x14, Value::Ref(sbsp.clone())),
            (0x1c, Value::Ref(ltmp.clone())),
        ],
    );
    put(&mut desc.bytes, 0x10, SBSP.as_u32());
    put(&mut desc.bytes, 0x18, LTMP.as_u32());
    let mut script = node(0x14, 1, Vec::new());
    put(&mut script.bytes, 0x0c, BIPED_DATUM);
    tags.push(tag(
        scenario.clone(),
        Region::Metadata,
        vec![root, scenery, palette, start, desc, script],
    ));

    let keys: Vec<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let datums = HashMap::from([(BIPED_DATUM, biped)]);
    let base = Base {
        map: "test".into(),
        cache_type: CacheType::Multiplayer,
        scenario,
        globals,
        keys,
        strings: Vec::new(),
        header: vec![0; 0x800],
        low_detail: None,
        index_word_14: 0,
        datums,
    };
    (Fake { tags }, base)
}
