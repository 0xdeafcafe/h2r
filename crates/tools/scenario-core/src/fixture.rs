//! An invented multiplayer cache: every byte below is made up here. No
//! layout value, name or data comes from a game file. Used by this crate's
//! tests and by the editor's headless renders (docs/apps/studio/editor/headless-screenshots.md).
use map::build::INDEX_VIRTUAL_BASE;
use map::{FourCC, TagId};

pub const INDEX: usize = 0x1000;
pub const META_FILE: usize = 0x1200;
pub const META: u32 = 0x9000_0000;
pub const SCNR: usize = 0x100; // payload offset inside metadata
pub const SCNR_SIZE: usize = 0x1000;
pub const FILE: usize = 0x4000;

pub fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
pub fn putf(b: &mut [u8], at: usize, v: f32) {
    put(b, at, v.to_bits());
}
pub fn id(slot: u32) -> TagId {
    TagId(0xe100_0000 | slot)
}
/// File offset of a scenario payload offset.
pub fn sfile(at: usize) -> usize {
    META_FILE + SCNR + at
}
pub fn block(b: &mut [u8], field: usize, count: u32, at: usize) {
    put(b, sfile(field), count);
    put(b, sfile(field) + 4, META + (SCNR + at) as u32);
}

pub const WEAPONS_AT: usize = 0x400;
pub const WEAPON_PALETTE_AT: usize = 0x4b0;
pub const STARTS_AT: usize = 0x500;
pub const FLAGS_AT: usize = 0x580;
pub const NETGAME_AT: usize = 0x600;
pub const SCENERY_AT: usize = 0x700;
pub const NAMES_AT: usize = 0x800;

/// The invented tags' names, in tag order, each ending in a NUL.
pub const NAMES: &[u8] =
    b"globals\0levels\\test\\fixture\0objects\\test\\blaster\0objects\\test\\kit\0";
pub const CLASSES: [[u8; 4]; 4] = [*b"matg", *b"scnr", *b"weap", *b"itmc"];
/// Each tag's (metadata offset, size).
pub const PAYLOADS: [(usize, usize); 4] =
    [(0, 0x10), (SCNR, SCNR_SIZE), (0x1100, 0x10), (0x1200, 0x10)];

/// Write the tag-name table: the NUL-separated names at 0x980, their
/// offsets at 0x900, one per tag.
pub fn tag_names(b: &mut [u8], names: &[u8]) {
    let count = names.iter().filter(|&&c| c == 0).count();
    b[0x980..0x980 + names.len()].copy_from_slice(names);
    put(b, 0x2c0, count as u32);
    put(b, 0x2c4, 0x980);
    put(b, 0x2c8, names.len() as u32);
    put(b, 0x2cc, 0x900);
    let mut at = 0;
    for (i, n) in names.split(|&c| c == 0).take(count).enumerate() {
        put(b, 0x900 + i * 4, at);
        at += n.len() as u32 + 1;
    }
}

/// Write the tag index: one group per class, then one tag per class
/// (tag `i` is [`id`]`(i)`, its payload at metadata offset
/// `payloads[i].0`). The scenario is tag 1 and the globals tag 0.
pub fn tag_index(b: &mut [u8], classes: &[[u8; 4]], payloads: &[(usize, usize)]) {
    let groups = INDEX + 32;
    let tags = groups + classes.len() * 12;
    for (i, c) in classes.iter().enumerate() {
        put(b, groups + i * 12, FourCC(*c).as_u32());
        put(b, groups + i * 12 + 4, u32::MAX);
        put(b, groups + i * 12 + 8, u32::MAX);
        let t = tags + i * 16;
        put(b, t, FourCC(*c).as_u32());
        put(b, t + 4, id(i as u32).0);
        put(b, t + 8, META + payloads[i].0 as u32);
        put(b, t + 12, payloads[i].1 as u32);
    }
    for (o, v) in [
        (0, 0x8000_0020),
        (4, classes.len() as u32),
        (8, 0x8000_0020 + 12 * classes.len() as u32),
        (12, id(1).0),
        (16, id(0).0),
        (24, classes.len() as u32),
        (28, FourCC(*b"tags").as_u32()),
    ] {
        put(b, INDEX + o, v);
    }
}

/// A multiplayer cache with globals, a scenario, a weapon and a collection.
pub fn fixture() -> Vec<u8> {
    let mut b = vec![0u8; FILE];
    b[..4].copy_from_slice(b"daeh");
    b[0x7fc..0x800].copy_from_slice(b"toof");
    for (o, v) in [
        (4, 8),
        (8, FILE as u32),
        (0x10, INDEX as u32),
        (0x14, 0x200),
        (0x18, 0x2000),
        (0x1c, 0x2000),
    ] {
        put(&mut b, o, v);
    }
    b[0x120..0x12e].copy_from_slice(b"02.09.27.09809");
    put(&mut b, 0x140, 1);
    b[0x198..0x19f].copy_from_slice(b"fixture");
    tag_names(&mut b, NAMES);
    tag_index(&mut b, &CLASSES, &PAYLOADS);
    // Unknown bytes everywhere in the block area, so preservation is tested.
    for (k, x) in b[sfile(0x400)..sfile(0x800)].iter_mut().enumerate() {
        *x = 0xa0 ^ (k as u8);
    }
    // Weapons: two placements, one palette entry naming the weapon tag.
    block(&mut b, 0x90, 2, WEAPONS_AT);
    block(&mut b, 0x98, 1, WEAPON_PALETTE_AT);
    for i in 0..2 {
        let e = sfile(WEAPONS_AT + i * 0x54);
        b[e..e + 2].copy_from_slice(&0i16.to_le_bytes());
        for k in 0..3 {
            putf(&mut b, e + 8 + 4 * k, (i * 10 + k) as f32);
            putf(&mut b, e + 0x14 + 4 * k, 0.0);
        }
        putf(&mut b, e + 0x20, 1.0);
    }
    put(&mut b, sfile(WEAPON_PALETTE_AT), FourCC(*b"weap").as_u32());
    put(&mut b, sfile(WEAPON_PALETTE_AT) + 4, id(2).0);
    // Two starting locations, one flag, one netgame item, one scenery.
    block(&mut b, 0x100, 2, STARTS_AT);
    for i in 0..2 {
        let e = sfile(STARTS_AT + i * 0x34);
        for k in 0..3 {
            putf(&mut b, e + 4 * k, -(i as f32) - k as f32);
        }
        putf(&mut b, e + 0xc, 0.5);
        b[e + 0x10..e + 0x12].copy_from_slice(&1i16.to_le_bytes());
    }
    block(&mut b, 0x118, 1, FLAGS_AT);
    let e = sfile(FLAGS_AT);
    for k in 0..4 {
        putf(&mut b, e + 4 * k, 3.0);
    }
    // A bomb spawn of team 1, in play as retail's are.
    b[e + 0x10..e + 0x18].copy_from_slice(&[2, 0, 1, 0, 0, 0, 3, 0]);
    block(&mut b, 0x120, 1, NETGAME_AT);
    let e = sfile(NETGAME_AT);
    b[e + 0xe..e + 0x10].copy_from_slice(&30i16.to_le_bytes());
    b[e + 0x14] = 0;
    for k in 0..6 {
        putf(&mut b, e + 0x40 + 4 * k, 1.0);
    }
    put(&mut b, e + 0x58, FourCC(*b"itmc").as_u32());
    put(&mut b, e + 0x5c, id(3).0);
    block(&mut b, 0x50, 1, SCENERY_AT);
    let e = sfile(SCENERY_AT);
    b[e..e + 2].copy_from_slice(&(-1i16).to_le_bytes());
    for k in 0..3 {
        putf(&mut b, e + 8 + 4 * k, 5.0);
        putf(&mut b, e + 0x14 + 4 * k, 0.0);
    }
    putf(&mut b, e + 0x20, 0.0);
    // Object names: (type, placement) = weapon 1, scenery 0, weapon 0.
    block(&mut b, 0x48, 3, NAMES_AT);
    for (i, (ty, p)) in [(2i16, 1i16), (6, 0), (2, 0)].into_iter().enumerate() {
        let e = sfile(NAMES_AT + i * 0x24);
        b[e..e + 4].copy_from_slice(b"nm\0\0");
        b[e + 0x20..e + 0x22].copy_from_slice(&ty.to_le_bytes());
        b[e + 0x22..e + 0x24].copy_from_slice(&p.to_le_bytes());
    }
    b
}

/// Where [`fixture_with_encounters`] puts its blocks in the scenario.
pub mod encounters_at {
    pub const CONDITIONS: usize = 0xac0;
    pub const CHARACTERS: usize = 0xb00;
    pub const GROUPS: usize = 0xb10;
    pub const SQUADS: usize = 0xb60;
    pub const STARTS_0: usize = 0xc50;
    pub const STARTS_1: usize = 0xd18;
    pub const ZONES: usize = 0xd80;
    pub const POSITIONS: usize = 0xdc0;
    pub const AREAS: usize = 0xe20;
    pub const ORDERS: usize = 0xf30;
    pub const PRIMARY: usize = 0xfb0;
    pub const TRIGGERS: usize = 0xfc0;
}

/// [`fixture`] with one string in its English locale table: `key`
/// reads `text` (`tags::Localization::read`). The globals are a fifth
/// tag (`globals\locale`), big enough for the nine locale descriptors at
/// `+0x188`, and the header names it; the first tag stays the metadata's
/// anchor. The table's index and text lie past the metadata.
pub fn fixture_with_string(key: u32, text: &str) -> Vec<u8> {
    const GLOBALS_AT: usize = 0x1300;
    const GLOBALS_SIZE: usize = 0x284;
    const LOCALE_INDEX: usize = 0x3800;
    const LOCALE_TEXT: usize = 0x3810;
    assert!(LOCALE_TEXT + text.len() < FILE && !text.contains('\0'));
    let mut b = fixture();
    let mut names = NAMES.to_vec();
    names.extend(b"globals\\locale\0");
    tag_names(&mut b, &names);
    let mut classes = CLASSES.to_vec();
    classes.push(*b"matg");
    let mut payloads = PAYLOADS.to_vec();
    payloads.push((GLOBALS_AT, GLOBALS_SIZE));
    tag_index(&mut b, &classes, &payloads);
    put(&mut b, INDEX + 16, id(4).0);
    // English is the first descriptor: one row, its text NUL-ended.
    let english = META_FILE + GLOBALS_AT + 0x188;
    put(&mut b, english + 8, 1);
    put(&mut b, english + 0xc, text.len() as u32 + 1);
    put(&mut b, english + 0x10, LOCALE_INDEX as u32);
    put(&mut b, english + 0x14, LOCALE_TEXT as u32);
    put(&mut b, LOCALE_INDEX, key);
    put(&mut b, LOCALE_INDEX + 4, 0);
    b[LOCALE_TEXT..LOCALE_TEXT + text.len()].copy_from_slice(text.as_bytes());
    b
}

/// [`fixture_at_end`] whose spare kit tag is a weapon no palette lists.
pub fn fixture_with_spare_weapon() -> Vec<u8> {
    fixture_with_spare(*b"weap")
}

/// [`fixture_at_end`] whose spare kit tag is a `class` no palette lists.
pub fn fixture_with_spare(class: [u8; 4]) -> Vec<u8> {
    let mut bytes = fixture();
    let mut classes = CLASSES;
    classes[3] = class;
    tag_index(&mut bytes, &classes, &PAYLOADS);
    at_end(bytes)
}

/// `bytes` with its tag index loaded right before the metadata, as the
/// header of a retail map has it: where a reader looks for an entry table
/// that left the index.
pub fn index_before_metadata(mut bytes: Vec<u8>) -> Vec<u8> {
    let word = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let (size, groups, total) = (word(&bytes, 0x14), word(&bytes, INDEX + 4), word(&bytes, 0x1c));
    let table = META - size + 32;
    put(&mut bytes, INDEX, table);
    put(&mut bytes, INDEX + 8, table + 12 * groups);
    put(&mut bytes, 0x1c, total + size);
    bytes
}

/// An available character outside the encounter palette. The spare kit
/// tag stands in for a map-local character with the same path.
pub fn fixture_with_spare_character() -> Vec<u8> {
    let mut bytes = fixture_with_encounters();
    let mut classes = CLASSES;
    classes[3] = *b"char";
    tag_index(&mut bytes, &classes, &PAYLOADS);
    at_end(bytes)
}

/// [`fixture`] with an invented campaign encounter: two squad groups
/// (`assault`, and `reserve` inside it), two squads (`grunts`: two spawns,
/// the second its own character; `elites`: one), one zone `zone_a` with
/// areas `front` (two firing positions) and `back` (one), one order
/// `advance` whose goal is `back`, a character palette of two (tags this
/// map does not hold) and one AI trigger.
pub fn fixture_with_encounters() -> Vec<u8> {
    with_encounters(fixture())
}

/// A growable encounter whose firing positions are in an invented BSP.
pub fn fixture_with_encounters_and_room() -> Vec<u8> {
    let mut bytes = with_encounters(fixture_with_tree(&collision_room([11.0, 3.0, 0.0])));
    // Both front firing positions must also stand on the room's floor.
    for (index, x) in [(0, 12.0), (1, 13.0)] {
        putf(&mut bytes, sfile(encounters_at::POSITIONS + index * 0x20), x);
    }
    at_end(bytes)
}

fn with_encounters(mut b: Vec<u8>) -> Vec<u8> {
    use encounters_at as at;
    let i16s = |b: &mut [u8], e: usize, pairs: &[(usize, i16)]| {
        for &(o, v) in pairs {
            b[e + o..e + o + 2].copy_from_slice(&v.to_le_bytes());
        }
    };
    let name = |b: &mut [u8], e: usize, text: &str| b[e..e + text.len()].copy_from_slice(text.as_bytes());
    let vec3 = |b: &mut [u8], e: usize, v: [f32; 3]| {
        for (k, x) in v.into_iter().enumerate() {
            putf(b, e + 4 * k, x);
        }
    };
    // A nested pair inside an element at file offset `e`.
    let nested = |b: &mut [u8], e: usize, count: u32, to: usize| {
        put(b, e, count);
        put(b, e + 4, META + (SCNR + to) as u32);
    };
    block(&mut b, 0x178, 2, at::CHARACTERS);
    for k in 0..2 {
        put(&mut b, sfile(at::CHARACTERS + 8 * k), FourCC(*b"char").as_u32());
        put(&mut b, sfile(at::CHARACTERS + 8 * k) + 4, id(20 + k as u32).0);
    }
    block(&mut b, 0x158, 2, at::GROUPS);
    for (k, (n, parent)) in [("assault", -1i16), ("reserve", 0)].into_iter().enumerate() {
        let e = sfile(at::GROUPS + k * 0x24);
        name(&mut b, e, n);
        i16s(&mut b, e, &[(0x20, parent), (0x22, -1)]);
    }
    block(&mut b, 0x160, 2, at::SQUADS);
    let squads: [(&str, [i16; 7], u32, usize); 2] = [
        // name, (group, character, weapon, zone, order, normal, legendary), starts
        ("grunts", [0, 0, 0, 0, 0, 2, 2], 2, at::STARTS_0),
        ("elites", [1, 1, -1, 0, -1, 1, 1], 1, at::STARTS_1),
    ];
    for (k, (n, v, starts, to)) in squads.into_iter().enumerate() {
        let e = sfile(at::SQUADS + k * 0x74);
        name(&mut b, e, n);
        b[e + 0x24..e + 0x26].copy_from_slice(&3u16.to_le_bytes());
        i16s(&mut b, e, &[
            (0x26, v[0]), (0x36, v[1]), (0x3c, v[2]), (0x38, v[3]), (0x42, v[4]),
            (0x2c, v[5]), (0x2e, v[6]), (0x34, -1), (0x3e, -1), (0x70, -1),
        ]);
        nested(&mut b, e + 0x48, starts, to);
    }
    let starts: [(usize, [f32; 3], f32, i16); 3] = [
        (at::STARTS_0, [10.0, 0.0, 0.0], 0.0, -1),
        (at::STARTS_0 + 0x64, [12.0, 0.0, 0.0], std::f32::consts::FRAC_PI_2, 1),
        (at::STARTS_1, [20.0, 5.0, 0.0], std::f32::consts::PI, -1),
    ];
    for (to, p, yaw, character) in starts {
        let e = sfile(to);
        vec3(&mut b, e + 4, p);
        putf(&mut b, e + 0x14, yaw);
        i16s(&mut b, e, &[(0x10, -1), (0x20, character), (0x22, -1), (0x24, -1), (0x28, -1), (0x3c, -1), (0x60, -1)]);
    }
    block(&mut b, 0x168, 1, at::ZONES);
    let e = sfile(at::ZONES);
    name(&mut b, e, "zone_a");
    i16s(&mut b, e, &[(0x24, -1)]);
    nested(&mut b, e + 0x28, 3, at::POSITIONS);
    nested(&mut b, e + 0x30, 2, at::AREAS);
    for (k, (p, area)) in [([10.0, 5.0, 0.0], 0i16), ([11.0, 5.0, 0.0], 0), ([20.0, 8.0, 0.0], 1)]
        .into_iter()
        .enumerate()
    {
        let e = sfile(at::POSITIONS + k * 0x20);
        vec3(&mut b, e, p);
        i16s(&mut b, e, &[(0xc, -1), (0x10, area), (0x12, 0)]);
        put(&mut b, e + 0x14, 7);
    }
    for (k, (n, mean, first, count)) in
        [("front", [10.5, 5.0, 0.0], 0i16, 2i16), ("back", [20.0, 8.0, 0.0], 2, 1)].into_iter().enumerate()
    {
        let e = sfile(at::AREAS + k * 0x88);
        name(&mut b, e, n);
        vec3(&mut b, e + 0x24, mean);
        i16s(&mut b, e, &[(0x30, -1), (0x38, first), (0x3a, count), (0x7c, -1)]);
    }
    block(&mut b, 0x240, 1, at::ORDERS);
    let e = sfile(at::ORDERS);
    name(&mut b, e, "advance");
    name(&mut b, e + 0x2c, "hold_line");
    nested(&mut b, e + 0x54, 1, at::PRIMARY);
    let e = sfile(at::PRIMARY);
    i16s(&mut b, e, &[(0, 2), (4, 0), (6, 1)]);
    block(&mut b, 0x248, 1, at::TRIGGERS);
    let e = sfile(at::TRIGGERS);
    name(&mut b, e, "t_seen");
    nested(&mut b, e + 0x28, 1, at::CONDITIONS);
    let e = sfile(at::CONDITIONS);
    b[e..e + 0x38].fill(0);
    // It asks whether a script is true.
    i16s(&mut b, e, &[(0, 7), (2, -1), (4, -1), (0xc, -1), (0x30, 1)]);
    name(&mut b, e + 0x10, "hold_line");
    b
}

/// [`fixture_with_encounters`] with its metadata ending the file, so its
/// blocks can grow.
pub fn fixture_with_encounters_at_end() -> Vec<u8> {
    at_end(fixture_with_encounters())
}

pub const VOLUMES_AT: usize = 0x900;
pub const KILLS_AT: usize = 0x990;
pub const SWITCHES_AT: usize = 0x9a0;

/// The trigger volumes [`fixture_with_volumes`] adds: (origin corner,
/// forward, full size). Volume 0 is axis-aligned; volume 1 is turned a
/// quarter (forward +y) and is the one the kill trigger names; the BSP
/// switch names volume 0, from BSP 0 to 1. Both are far from the
/// placements, so a ray at one meets no glyph.
pub const VOLUMES: [([f32; 3], [f32; 3], [f32; 3]); 2] = [
    ([100.0, 100.0, 0.0], [1.0, 0.0, 0.0], [4.0, 4.0, 4.0]),
    ([-40.0, -40.0, -10.0], [0.0, 1.0, 0.0], [6.0, 2.0, 3.0]),
];

/// [`fixture`] with two trigger volumes, a kill trigger and a BSP switch.
pub fn fixture_with_volumes() -> Vec<u8> {
    let mut b = fixture();
    block(&mut b, 0x108, VOLUMES.len() as u32, VOLUMES_AT);
    for (i, (origin, forward, size)) in VOLUMES.into_iter().enumerate() {
        let e = sfile(VOLUMES_AT + i * 0x44);
        // No name, no parent object.
        b[e + 4..e + 6].copy_from_slice(&(-1i16).to_le_bytes());
        for (at, v) in [
            (0xc, forward),
            (0x18, [0.0, 0.0, 1.0]),
            (0x24, origin),
            (0x30, size),
        ] {
            for (k, x) in v.into_iter().enumerate() {
                putf(&mut b, e + at + 4 * k, x);
            }
        }
    }
    block(&mut b, 0x230, 1, KILLS_AT);
    let e = sfile(KILLS_AT);
    b[e..e + 2].copy_from_slice(&1i16.to_le_bytes());
    block(&mut b, 0x130, 1, SWITCHES_AT);
    let e = sfile(SWITCHES_AT);
    for (k, v) in [0i16, 0, 1].into_iter().enumerate() {
        b[e + 2 * k..e + 2 * k + 2].copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// [`fixture_with_spawn_zones`]'s spawn data element and its zones.
pub const SPAWN_DATA_AT: usize = 0xa00;
pub const SPAWN_ZONES_AT: usize = 0xa60;

/// The fixture with a spawn data element: two respawn zones, the first of
/// team 1 with its own heights and the second of teams 0 and 1 with the
/// element's, and one initial spawn zone.
pub fn fixture_with_spawn_zones() -> Vec<u8> {
    let mut b = fixture();
    block(&mut b, 0x318, 1, SPAWN_DATA_AT);
    let data = sfile(SPAWN_DATA_AT);
    putf(&mut b, data, -0.25);
    putf(&mut b, data + 4, 0.75);
    block(&mut b, SPAWN_DATA_AT + 0x50, 2, SPAWN_ZONES_AT);
    block(&mut b, SPAWN_DATA_AT + 0x58, 1, SPAWN_ZONES_AT + 0x60);
    let rows: [(u32, [f32; 3], [f32; 5]); 3] = [
        (0b10, [102.0, 101.0, 0.5], [-1.0, 3.0, 2.0, 5.0, 10.0]),
        (0b11, [110.0, 101.0, 0.5], [0.0, 0.0, 0.0, 4.0, 5.0]),
        (0b01, [104.0, 108.0, 0.5], [0.5, 2.0, 1.0, 3.0, 20.0]),
    ];
    for (i, (teams, position, tail)) in rows.into_iter().enumerate() {
        let e = sfile(SPAWN_ZONES_AT + i * 0x30);
        put(&mut b, e + 4, teams);
        for (k, v) in position.into_iter().chain(tail).enumerate() {
            putf(&mut b, e + 0x10 + 4 * k, v);
        }
    }
    b
}

/// The fixture with its metadata region ending the file, as in retail maps,
/// so a block can grow.
pub fn fixture_at_end() -> Vec<u8> {
    at_end(fixture())
}

/// [`fixture_with_volumes`] with its metadata ending the file, so the
/// volume blocks can grow.
pub fn fixture_with_volumes_at_end() -> Vec<u8> {
    at_end(fixture_with_volumes())
}

/// [`fixture_with_volumes_at_end`] with a string table: volume 0 is named
/// `yard`, and `cellar` names nothing.
pub fn fixture_with_named_volumes() -> Vec<u8> {
    let mut b = fixture_with_volumes();
    string_ids(&mut b, &["", "yard", "cellar"]);
    put(&mut b, sfile(VOLUMES_AT), (4 << 24) | 1);
    at_end(b)
}

/// `b` with a copy of its tag index and metadata placed after everything
/// else and the header pointed at it, so the metadata ends the file while
/// raw data past the old metadata stays where its pointers say (the old
/// copy is left as dead bytes). A grown section's block can then be
/// inserted before the index (`map::MapEditor::append_raw`).
pub fn metadata_last(mut b: Vec<u8>) -> Vec<u8> {
    let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let index = word(&b, 0x10) as usize;
    let len = (word(&b, 0x14) + word(&b, 0x18)) as usize;
    let moved = b.len();
    let copy = b[index..index + len].to_vec();
    b.extend(copy);
    put(&mut b, 0x10, moved as u32);
    let len = b.len() as u32;
    put(&mut b, 8, len);
    b
}

/// [`fixture_with_textured_bsp`] with its metadata ending the file
/// ([`metadata_last`]).
pub fn fixture_with_textured_bsp_last() -> Vec<u8> {
    metadata_last(fixture_with_textured_bsp())
}

/// The sides of [`fixture_with_smaller_copies`]'s pictures, and of the small
/// copy each has for far away.
pub const COPIES_SIDE: u16 = 8;
pub const COPIES_FAR_SIDE: u16 = 4;
/// What the full size with its smaller copies takes in the file, the first
/// smaller one with those below it, and a small copy for far away.
pub const COPIES_LODS: [usize; 2] = [0x180, 0x80];
pub const COPIES_FAR_SIZE: usize = 0x80;

/// [`fixture_with_textured_bsp_last`] whose floor's bitmap (`id(7)`) has three
/// pictures of [`COPIES_SIDE`] texels with all their smaller copies, each
/// from its full size and again from its half size, as a map keeps those it
/// draws at any distance. The map has a region of small copies for far away:
/// the first picture's own, and one that the other two have between them.
/// All of [`TEX_BASE_RGBA`], and everything invented.
pub fn fixture_with_smaller_copies() -> Vec<u8> {
    const PICTURES: usize = 3;
    // The tag's own part, and one picture's record.
    const ROOT: usize = 0x50;
    const RECORD: usize = 0x74;
    let mut b = fixture_with_textured_bsp();
    let [r, g, bl, a] = TEX_BASE_RGBA;
    let mut lay = |size: usize| {
        let at = b.len();
        b.extend([bl, g, r, a].repeat(size / 4));
        at as u32
    };
    let far = lay(2 * COPIES_FAR_SIZE);
    let chains: [[u32; 2]; PICTURES] = std::array::from_fn(|_| COPIES_LODS.map(&mut lay));
    put(&mut b, 0x158, far);
    put(&mut b, 0x15c, 2 * COPIES_FAR_SIZE as u32);

    // The bitmap again after the rest of the metadata, which ends the file.
    let mut b = metadata_last(b);
    let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let (index, size) = (word(&b, 0x10) as usize, word(&b, 0x18));
    let (root, tag_size) = (b.len(), ROOT + PICTURES * RECORD);
    let address = META + size;
    b.resize(root + tag_size, 0);
    let old = META_FILE + TEX_BASE;
    b.copy_within(old..old + ROOT, root);
    put(&mut b, root + 0x44, PICTURES as u32);
    put(&mut b, root + 0x48, address + ROOT as u32);
    let half = |b: &mut [u8], at: usize, v: u16| b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    for (n, chain) in chains.into_iter().enumerate() {
        let i = root + ROOT + n * RECORD;
        b.copy_within(old + ROOT..old + ROOT + RECORD, i);
        half(&mut b, i + 4, COPIES_SIDE);
        half(&mut b, i + 6, COPIES_SIDE);
        // 4, 2 and 1 texels.
        half(&mut b, i + 0x14, 3);
        for (lod, (at, size)) in chain.into_iter().zip(COPIES_LODS).enumerate() {
            put(&mut b, i + 0x1c + 4 * lod, at);
            put(&mut b, i + 0x34 + 4 * lod, size as u32);
        }
        // Its small copy: where, how long, and its shape.
        put(&mut b, i + 0x60, (n.min(1) * COPIES_FAR_SIZE) as u32);
        put(&mut b, i + 0x64, COPIES_FAR_SIZE as u32);
        for (o, v) in [(0x68, 11), (0x6a, COPIES_FAR_SIDE), (0x6c, COPIES_FAR_SIDE), (0x6e, 1)] {
            half(&mut b, i + o, v);
        }
    }
    let groups = word(&b, index + 4) as usize;
    let entry = index + 32 + groups * 12 + 7 * 16;
    put(&mut b, entry + 8, address);
    put(&mut b, entry + 12, tag_size as u32);
    let len = b.len() as u32;
    put(&mut b, 8, len);
    for at in [0x18, 0x1c] {
        put(&mut b, at, size + tag_size as u32);
    }
    b
}

/// [`fixture_with_textured_level`]'s collision room: open inside
/// `[0, TEX_FLOOR]` by `[0, TEX_FLOOR]` by `[0, TEX_LEVEL_HEIGHT]`.
pub const TEX_LEVEL_HEIGHT: f32 = 3.0;
/// The level's one portal stands in the plane `x = TEX_PORTAL_X`.
pub const TEX_PORTAL_X: f32 = 2.0;
/// Metadata [`fixture_with_textured_level`] adds at the end of the map.
pub const TEX_LEVEL_EXTRA: usize = 0x4000;

/// [`fixture_with_textured_level`]'s collision: the room over the floor,
/// faces in, collision material 0, its last plane the portal's.
pub fn textured_level_room() -> tags::collision::Bsp {
    let (s, h) = (TEX_FLOOR, TEX_LEVEL_HEIGHT);
    let c = |i: usize| [if i & 1 != 0 { s } else { 0.0 }, if i & 2 != 0 { s } else { 0.0 }, if i & 4 != 0 { h } else { 0.0 }];
    let q = |is: [usize; 4]| collision_build::Polygon::new(is.iter().rev().map(|&i| c(i)).collect(), 0);
    let faces = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
    let polygons: Vec<_> = faces.into_iter().map(q).collect();
    let mut bsp = collision_build::build(&polygons).expect("the room compiles").bsp;
    bsp.planes.push(tags::collision::Plane([1.0, 0.0, 0.0, TEX_PORTAL_X]));
    bsp
}

/// The portal's corners: across the room, floor to ceiling.
pub fn textured_level_portal() -> Vec<[f32; 3]> {
    let (s, h, x) = (TEX_FLOOR, TEX_LEVEL_HEIGHT, TEX_PORTAL_X);
    vec![[x, 0.0, 0.0], [x, s, 0.0], [x, s, h], [x, 0.0, h]]
}

/// [`fixture_with_textured_bsp_last`] with a level a stroke rebuilds: the
/// metadata grown by [`TEX_LEVEL_EXTRA`] to hold [`textured_level_room`]
/// as the structure's collision (one collision material), a per-leaf block
/// (every leaf cluster 0, then `a0 a1 a2 a3`, the leaf index and `5a`), its
/// MOPP and one portal ([`textured_level_portal`], clusters 0 and 0) on
/// the room's last plane. No pathfinding. The cluster element moves out of
/// the root (`+0x180` overlaps the MOPP pair at `+0x1e0`).
pub fn fixture_with_textured_level() -> Vec<u8> {
    let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let mut b = fixture_with_textured_bsp_last();
    let meta_file = (word(&b, 0x10) + word(&b, 0x14)) as usize;
    let meta_size = word(&b, 0x18);
    let declared = word(&b, 0x1c);
    put(&mut b, 0x18, meta_size + TEX_LEVEL_EXTRA as u32);
    put(&mut b, 0x1c, declared + TEX_LEVEL_EXTRA as u32);
    b.resize(b.len() + TEX_LEVEL_EXTRA, 0);
    let len = b.len() as u32;
    put(&mut b, 8, len);
    let base = META + meta_size;
    let file = |addr: u32| meta_file + (addr - META) as usize;
    let root = meta_file + TEX_SBSP;
    let bsp = textured_level_room();
    let plane = bsp.planes.len() as u32 - 1;
    // The cluster stays inside the structure's payload (the render reader
    // follows it there); the rest lies past it, where the level readers look.
    let cluster = META + (TEX_SBSP + 0x340) as u32;
    assert!(0x340 + 0xb0 <= TEX_SBSP_SIZE);
    let (materials, element, leaves, mopp_at, portal, portal_vertices) =
        (base, base + 0x100, base + 0x1900, base + 0x2000, base + 0x3000, base + 0x3040);
    let old = root + 0x180;
    let cluster_bytes = b[old..old + 0xb0].to_vec();
    b[file(cluster)..file(cluster) + 0xb0].copy_from_slice(&cluster_bytes);
    b[old..old + 0xb0].fill(0);
    put(&mut b, root + 0xa0, cluster);
    put(&mut b, root + 0x0c, 1);
    put(&mut b, root + 0x10, materials);
    let encoded = bsp.encode_blocks(element);
    assert!(0x100 + encoded.len() <= 0x1900, "the room's blocks fit");
    b[file(element)..file(element) + encoded.len()].copy_from_slice(&encoded);
    put(&mut b, root + tags::pathfinding::SBSP_COLLISION_FIELD, 1);
    put(&mut b, root + tags::pathfinding::SBSP_COLLISION_FIELD + 4, element);
    let leaf_bytes: Vec<u8> = (0..bsp.leaves.len()).flat_map(|k| [0, 0, 0xa0, 0xa1, 0xa2, 0xa3, k as u8, 0x5a]).collect();
    assert!(leaf_bytes.len() <= 0x700);
    b[file(leaves)..file(leaves) + leaf_bytes.len()].copy_from_slice(&leaf_bytes);
    put(&mut b, root + 0x2c, bsp.leaves.len() as u32);
    put(&mut b, root + 0x30, leaves);
    let mopp = mopp::build_structure(&bsp);
    assert!(mopp.len() <= 0x1000);
    b[file(mopp_at)..file(mopp_at) + mopp.len()].copy_from_slice(&mopp);
    put(&mut b, root + 0x1e0, mopp.len() as u32);
    put(&mut b, root + 0x1e4, mopp_at);
    let points = textured_level_portal();
    let n = points.len() as f32;
    let centre = points.iter().fold([0.0f32; 3], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n, a[2] + p[2] / n]);
    let p = file(portal);
    put(&mut b, p + 4, plane);
    for (k, v) in centre.into_iter().chain([2.5]).enumerate() {
        putf(&mut b, p + 8 + 4 * k, v);
    }
    put(&mut b, p + 0x1c, points.len() as u32);
    put(&mut b, p + 0x20, portal_vertices);
    for (k, v) in points.iter().flatten().enumerate() {
        putf(&mut b, file(portal_vertices) + 4 * k, *v);
    }
    put(&mut b, root + 0x5c, 1);
    put(&mut b, root + 0x60, portal);
    b
}

/// [`fixture_with_textured_level`] with the structure's payload declared
/// to the end of the metadata, so its collision and portal lie inside it as
/// a real map's do: what reads the structure by its tag finds them.
pub fn fixture_with_textured_level_whole() -> Vec<u8> {
    let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let mut b = fixture_with_textured_level();
    let (index, meta) = (word(&b, 0x10) as usize, (word(&b, 0x10) + word(&b, 0x14)) as usize);
    let size = word(&b, 0x18) - TEX_SBSP as u32;
    let entry = (index..meta)
        .step_by(4)
        .find(|&at| word(&b, at) == META + TEX_SBSP as u32 && word(&b, at + 4) == TEX_SBSP_SIZE as u32)
        .expect("the structure's tag entry");
    put(&mut b, entry + 4, size);
    b
}

/// The size of [`fixture_retail`]'s tag index: one page, so it has room
/// for more tags.
pub const RETAIL_INDEX_SIZE: usize = 0x1000;

/// [`fixture_at_end`] laid out as retail maps are: the tag index is a whole
/// page at [`INDEX_VIRTUAL_BASE`], the metadata loads right after it, and
/// every pointer says so. What rebuilds a map
/// (`map::build::TagSet::from_map`) takes no other, so this is the fixture
/// to build a package into. The copy-time checksum covers the new layout.
pub fn fixture_retail() -> Vec<u8> {
    as_retail(fixture_at_end())
}

/// [`fixture_with_spare`] laid out as [`fixture_retail`] is.
pub fn fixture_retail_with_spare(class: [u8; 4]) -> Vec<u8> {
    as_retail(fixture_with_spare(class))
}

fn as_retail(mut b: Vec<u8>) -> Vec<u8> {
    // What builds a map again reads every list in it. The scenery's list of
    // paths, which the level reader leaves alone, has unknown bytes in
    // [`fixture`]: here it is an empty one, as a map has it.
    b[sfile(SCENERY_AT + 0x50)..sfile(SCENERY_AT + 0x58)].fill(0);
    let meta_size = b.len() - META_FILE;
    let base = INDEX_VIRTUAL_BASE + RETAIL_INDEX_SIZE as u32;
    let word = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let groups = INDEX_VIRTUAL_BASE + 32;
    let entries = groups + 12 * word(&b, INDEX + 4);
    put(&mut b, INDEX, groups);
    put(&mut b, INDEX + 8, entries);
    // Nothing the fixture holds is a word in this range but its pointers.
    for at in (INDEX + 32..b.len()).step_by(4) {
        let w = word(&b, at);
        if (META..META + meta_size as u32).contains(&w) {
            put(&mut b, at, w - META + base);
        }
    }
    let old = META_FILE - INDEX;
    b.splice(META_FILE..META_FILE, std::iter::repeat_n(0, RETAIL_INDEX_SIZE - old));
    let len = b.len() as u32;
    for (o, v) in [
        (8, len),
        (0x14, RETAIL_INDEX_SIZE as u32),
        (0x18, meta_size as u32),
        (0x1c, (RETAIL_INDEX_SIZE + meta_size) as u32),
    ] {
        put(&mut b, o, v);
    }
    assert!(content::repair_checksum(&mut b));
    b
}

fn at_end(mut b: Vec<u8>) -> Vec<u8> {
    let end = META_FILE + 0x2000;
    b.truncate(end);
    put(&mut b, 8, end as u32);
    b
}

/// Where [`fixture_with_collision`]'s structure BSP payload is, in the
/// metadata, and its size.
pub const SBSP: usize = 0x1300;
pub const SBSP_SIZE: usize = 0x600;
/// The collision BSP's blocks inside that payload.
pub const SBSP_COLLISION_AT: usize = 0x200;
/// The scenario's structure BSP block (`scnr+0x210`, one 0x44 entry).
pub const BSPS_AT: usize = 0xa00;
/// The corner of [`collision_room`] in [`fixture_with_collision`], far
/// from the placements and volumes.
pub const ROOM_AT: [f32; 3] = [200.0, 200.0, 0.0];

/// An invented collision BSP of quads, each (four corners, plane). Each
/// quad's four edges run round it on their own (left surface the quad,
/// right none); no node, leaf or 2D tree, since only the surfaces are read.
/// Surface 2 has the breakable flag (bit 3).
pub fn collision_quads(quads: &[([[f32; 3]; 4], [f32; 4])]) -> tags::collision::Bsp {
    use tags::collision::{Bsp, Edge, Plane, Surface, Vertex};
    let mut bsp = Bsp::default();
    for (q, (corners, plane)) in quads.iter().enumerate() {
        let v0 = bsp.vertices.len() as u16;
        let e0 = bsp.edges.len() as u16;
        for c in corners {
            bsp.vertices.push(Vertex {
                point: *c,
                edge: u32::from(e0),
            });
        }
        for k in 0..4u16 {
            bsp.edges.push(Edge {
                start_vertex: v0 + k,
                end_vertex: v0 + (k + 1) % 4,
                forward_edge: e0 + (k + 1) % 4,
                reverse_edge: e0 + (k + 3) % 4,
                left_surface: q as u16,
                right_surface: 0xffff,
            });
        }
        bsp.planes.push(Plane(*plane));
        bsp.surfaces.push(Surface {
            plane: q as u16,
            first_edge: e0,
            flags: if q == 2 { 0x08 } else { 0 },
            breakable_surface: 0xff,
            material: q as u16,
        });
    }
    bsp
}

/// The invented room with its corner at `at`: surface 0 a 10 by 10
/// floor, surface 1 a wall 4 high on the room's low-x side facing in,
/// surface 2 the same wall on the high-x side.
pub fn collision_room(at: [f32; 3]) -> tags::collision::Bsp {
    let p = |x: f32, y: f32, z: f32| [at[0] + x, at[1] + y, at[2] + z];
    collision_quads(&[
        (
            [
                p(0.0, 0.0, 0.0),
                p(10.0, 0.0, 0.0),
                p(10.0, 10.0, 0.0),
                p(0.0, 10.0, 0.0),
            ],
            [0.0, 0.0, 1.0, at[2]],
        ),
        (
            [
                p(0.0, 0.0, 0.0),
                p(0.0, 10.0, 0.0),
                p(0.0, 10.0, 4.0),
                p(0.0, 0.0, 4.0),
            ],
            [1.0, 0.0, 0.0, at[0]],
        ),
        (
            [
                p(10.0, 0.0, 0.0),
                p(10.0, 0.0, 4.0),
                p(10.0, 10.0, 4.0),
                p(10.0, 10.0, 0.0),
            ],
            [-1.0, 0.0, 0.0, -(at[0] + 10.0)],
        ),
    ])
}

/// [`fixture`] with a fifth tag, a structure BSP the scenario names
/// (`scnr+0x210`), whose collision BSP is [`collision_room`] at
/// [`ROOM_AT`]. It has no render geometry and no lightmap, so nothing
/// drawn covers any of its surfaces.
pub fn fixture_with_collision() -> Vec<u8> {
    fixture_with_tree(&collision_room(ROOM_AT))
}

/// [`fixture_with_collision`] with the collision `bsp`. The metadata grows
/// to hold one larger than the room's.
pub fn fixture_with_tree(bsp: &tags::collision::Bsp) -> Vec<u8> {
    let blocks = META + (SBSP + SBSP_COLLISION_AT) as u32;
    let encoded = bsp.encode_blocks(blocks);
    let size = SBSP_SIZE.max(SBSP_COLLISION_AT + encoded.len());
    let mut b = fixture();
    let held = 0x2000;
    if SBSP + size > held {
        let more = (SBSP + size - held).next_multiple_of(0x200);
        b = at_end(b);
        b.resize(b.len() + more, 0);
        let len = b.len() as u32;
        for (o, v) in [(8, len), (0x18, (held + more) as u32), (0x1c, (held + more) as u32)] {
            put(&mut b, o, v);
        }
    }
    let mut names = NAMES.to_vec();
    names.extend(b"levels\\test\\room\0");
    tag_names(&mut b, &names);
    let mut classes = CLASSES.to_vec();
    classes.push(*b"sbsp");
    let mut payloads = PAYLOADS.to_vec();
    payloads.push((SBSP, size));
    tag_index(&mut b, &classes, &payloads);
    // The structure BSP: an empty root but for its collision block.
    let root = META_FILE + SBSP;
    let field = tags::pathfinding::SBSP_COLLISION_FIELD;
    put(&mut b, root + field, 1);
    put(&mut b, root + field + 4, blocks);
    let at = root + SBSP_COLLISION_AT;
    b[at..at + encoded.len()].copy_from_slice(&encoded);
    // The scenario names it: tag reference at +0x10, no lightmap.
    block(&mut b, 0x210, 1, BSPS_AT);
    let e = sfile(BSPS_AT);
    put(&mut b, e + 0x10, FourCC(*b"sbsp").as_u32());
    put(&mut b, e + 0x14, id(4).0);
    put(&mut b, e + 0x18, u32::MAX);
    put(&mut b, e + 0x1c, u32::MAX);
    b
}

/// A collision tree `depth` nodes deep with no surface: a chain, each node
/// with a leaf behind it and the next node in front.
pub fn collision_chain(depth: usize) -> tags::collision::Bsp {
    use tags::collision::{Bsp, Child, Leaf, Node3d, Plane};
    let mut bsp = Bsp::default();
    for k in 0..depth {
        bsp.planes.push(Plane([1.0, 0.0, 0.0, k as f32]));
        let front = if k + 1 < depth { Child::Node(k as u32 + 1) } else { Child::Leaf(depth as u32) };
        bsp.nodes.push(Node3d { plane: k as u16, front, back: Child::Leaf(k as u32) });
    }
    bsp.leaves = vec![Leaf { flags: 0, ref_count: 0, first_ref: 0xffff }; depth + 1];
    bsp
}

/// Where [`fixture_with_pathfinding`]'s pathfinding element and its
/// blocks are in the structure BSP payload, after the collision.
pub const PATHFINDING_AT: usize = 0x400;
/// The two invented sectors' flags: different, so they tint differently.
pub const SECTOR_FLAGS: [u16; 2] = [0x0019, 0x0008];

/// [`fixture_with_collision`] with invented pathfinding data
/// (`sbsp+0xc4`, docs/formats/tags/pathfinding.md) over [`collision_room`]'s
/// floor: sector 0 its low-x half, sector 1 its high-x half, both
/// counter-clockwise from above, sharing link 1. Links 0 to 6 ring the two
/// sectors; link 7 is an orphan (no sector either side). The floor's ref
/// names a 2D BSP node splitting the room at x 5; the walls' name nothing.
pub fn fixture_with_pathfinding() -> Vec<u8> {
    let mut b = fixture_with_collision();
    let root = META_FILE + SBSP;
    let addr = |at: usize| META + (SBSP + at) as u32;
    let element = PATHFINDING_AT;
    let size = tags::pathfinding::PathfindingData::SIZE;
    // Every block after the element, in order: (field, count, bytes).
    let [x, y, z] = ROOM_AT;
    let vertices: [[f32; 3]; 6] = [
        [x, y, z],
        [x + 5.0, y, z],
        [x + 5.0, y + 10.0, z],
        [x, y + 10.0, z],
        [x + 10.0, y, z],
        [x + 10.0, y + 10.0, z],
    ];
    const NONE: u16 = 0xffff;
    // vertex1, vertex2, flags, hint, forward, reverse, left, right.
    let links: [[u16; 8]; 8] = [
        [0, 1, 0, NONE, 1, NONE, 0, NONE],
        [1, 2, 0x40, NONE, 2, 4, 0, 1],
        [2, 3, 0, NONE, 3, NONE, 0, NONE],
        [3, 0, 0, NONE, 0, NONE, 0, NONE],
        [1, 4, 0, NONE, 5, NONE, 1, NONE],
        [4, 5, 0, NONE, 6, NONE, 1, NONE],
        [5, 2, 0, NONE, 1, NONE, 1, NONE],
        [0, 4, 0, NONE, NONE, NONE, NONE, NONE],
    ];
    let mut sectors = Vec::new();
    for (flags, first) in [(SECTOR_FLAGS[0], 0u32), (SECTOR_FLAGS[1], 4)] {
        sectors.extend(flags.to_le_bytes());
        sectors.extend(NONE.to_le_bytes());
        sectors.extend(first.to_le_bytes());
    }
    let links: Vec<u8> = links
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let refs: Vec<u8> = [0x8000_0000u32, u32::MAX, u32::MAX]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    // The line x = 205: positive (x >= 205) sector 1, negative sector 0.
    let mut nodes = Vec::new();
    for v in [1.0f32, 0.0, x + 5.0] {
        nodes.extend(v.to_le_bytes());
    }
    nodes.extend(1u32.to_le_bytes());
    nodes.extend(0u32.to_le_bytes());
    let vertices: Vec<u8> = vertices
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let blocks: [(usize, u32, Vec<u8>); 5] = [
        (0x00, 2, sectors),
        (0x08, 8, links),
        (0x10, 3, refs),
        (0x18, 1, nodes),
        (0x28, 6, vertices),
    ];
    let mut at = element + size;
    for (field, count, bytes) in blocks {
        put(&mut b, root + element + field, count);
        put(&mut b, root + element + field + 4, addr(at));
        b[root + at..root + at + bytes.len()].copy_from_slice(&bytes);
        at += bytes.len();
    }
    assert!(at <= SBSP_SIZE, "the pathfinding blocks fit the payload");
    let field = tags::pathfinding::SBSP_PATHFINDING_FIELD;
    put(&mut b, root + field, 1);
    put(&mut b, root + field + 4, addr(element));
    b
}

/// Where [`fixture_with_instance_collision`]'s instanced geometry
/// definition and its placement are in the structure BSP payload.
pub const INSTANCE_DEF_AT: usize = 0x400;
pub const INSTANCE_AT: usize = 0x580;
/// Where that placement puts the definition's unit quad (its corner).
pub const INSTANCE_POSITION: [f32; 3] = [202.0, 202.0, 3.0];

/// The unit quad in the `z = 0` plane, the instance definition's
/// collision.
pub fn collision_unit_quad() -> tags::collision::Bsp {
    collision_quads(&[(
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        [0.0, 0.0, 1.0, 0.0],
    )])
}

/// [`fixture_with_collision`] with one instanced geometry definition
/// (`sbsp+0x138`) whose collision BSP is [`collision_unit_quad`], and one
/// placement of it (`sbsp+0x140`) at [`INSTANCE_POSITION`], unturned.
pub fn fixture_with_instance_collision() -> Vec<u8> {
    use tags::structure::{InstancedGeometryDefinition as Def, InstancedGeometryInstance as Inst};
    let mut b = fixture_with_collision();
    let root = META_FILE + SBSP;
    let addr = |at: usize| META + (SBSP + at) as u32;
    let data_at = INSTANCE_DEF_AT + Def::SIZE;
    // The fields go in the definition, the blocks' data after it.
    let encoded = collision_unit_quad().encode_blocks(addr(data_at) - 0x40);
    assert!(data_at + encoded.len() - 0x40 <= INSTANCE_AT);
    const { assert!(INSTANCE_AT + Inst::SIZE <= SBSP_SIZE) };
    let fields = root + INSTANCE_DEF_AT + Def::COLLISION;
    b[fields..fields + 0x40].copy_from_slice(&encoded[..0x40]);
    let data = root + data_at;
    b[data..data + encoded.len() - 0x40].copy_from_slice(&encoded[0x40..]);
    put(&mut b, root + tags::structure::SBSP_INSTANCE_DEFINITIONS, 1);
    put(
        &mut b,
        root + tags::structure::SBSP_INSTANCE_DEFINITIONS + 4,
        addr(INSTANCE_DEF_AT),
    );
    put(&mut b, root + 0x140, 1);
    put(&mut b, root + 0x144, addr(INSTANCE_AT));
    let p = root + INSTANCE_AT;
    // Scale 1, forward x, left y, up z, the position; definition 0.
    for (o, v) in [(0, 1.0), (4, 1.0), (0x14, 1.0), (0x24, 1.0)] {
        putf(&mut b, p + o, v);
    }
    for (k, v) in INSTANCE_POSITION.into_iter().enumerate() {
        putf(&mut b, p + 0x28 + 4 * k, v);
    }
    b
}

/// [`fixture_with_object_collision`]'s tags: a scenery, its model, the
/// model's `coll` and its `phmo`, at these metadata offsets.
pub const OBJ_SCEN: usize = 0x1300;
pub const OBJ_HLMT: usize = 0x1400;
pub const OBJ_COLL: usize = 0x1600;
pub const OBJ_COLL_SIZE: usize = 0x500;
pub const OBJ_PHMO: usize = 0x1b00;
pub const OBJ_PHMO_SIZE: usize = 0x300;
/// The scenario's scenery palette (`scnr+0x58`, one 0x28 entry).
pub const SCENERY_PALETTE_AT: usize = 0xa80;
/// The model's two node names (invented string IDs: length in the top
/// byte, index below): a root, and a child one unit above it. Both are in
/// the string-ID table [`fixture_with_object_collision`] writes.
pub const NODE_NAMES: [u32; 2] = [0x0400_0001, 0x0500_0002];
/// The invented string-ID table, by index.
const STRING_IDS: [&str; 3] = ["", "root", "child"];

/// Write the string-ID table: the offsets at 0xc00, the NUL-separated
/// strings at 0xc40.
fn string_ids(b: &mut [u8], strings: &[&str]) {
    let (index, data) = (0xc00, 0xc40);
    let mut at = 0;
    for (i, s) in strings.iter().enumerate() {
        put(b, index + i * 4, at as u32);
        b[data + at..data + at + s.len()].copy_from_slice(s.as_bytes());
        b[data + at + s.len()] = 0;
        at += s.len() + 1;
    }
    assert!(data + at <= INDEX);
    put(b, 0x164, strings.len() as u32);
    put(b, 0x168, at as u32);
    put(b, 0x16c, index as u32);
    put(b, 0x170, data as u32);
}
/// The `phmo` sphere: its radius and its centre in the root node's space.
pub const SPHERE_RADIUS: f32 = 0.5;
pub const SPHERE_CENTER: [f32; 3] = [0.0, 0.0, 0.5];

/// A unit cube round the origin as six quads, facing out.
pub fn collision_cube() -> tags::collision::Bsp {
    let c = |x: f32, y: f32, z: f32| [x - 0.5, y - 0.5, z - 0.5];
    collision_quads(&[
        (
            [c(0., 0., 0.), c(0., 1., 0.), c(1., 1., 0.), c(1., 0., 0.)],
            [0.0, 0.0, -1.0, 0.5],
        ),
        (
            [c(0., 0., 1.), c(1., 0., 1.), c(1., 1., 1.), c(0., 1., 1.)],
            [0.0, 0.0, 1.0, 0.5],
        ),
        (
            [c(0., 0., 0.), c(1., 0., 0.), c(1., 0., 1.), c(0., 0., 1.)],
            [0.0, -1.0, 0.0, 0.5],
        ),
        (
            [c(0., 1., 0.), c(0., 1., 1.), c(1., 1., 1.), c(1., 1., 0.)],
            [0.0, 1.0, 0.0, 0.5],
        ),
        (
            [c(0., 0., 0.), c(0., 0., 1.), c(0., 1., 1.), c(0., 1., 0.)],
            [-1.0, 0.0, 0.0, 0.5],
        ),
        (
            [c(1., 0., 0.), c(1., 1., 0.), c(1., 1., 1.), c(1., 0., 1.)],
            [1.0, 0.0, 0.0, 0.5],
        ),
    ])
}

/// [`fixture`] whose scenery (at `[5, 5, 5]`, unturned) places an invented
/// `scen` tag. Its model (`hlmt`) has two nodes, the second one unit above
/// the first; its `coll` is [`collision_cube`] on the second node (the BSP's
/// leading word, through the `coll` node names); its `phmo` is one sphere
/// ([`SPHERE_RADIUS`] at [`SPHERE_CENTER`]) on a rigid body of the first
/// node. Tags 4 to 7.
pub fn fixture_with_object_collision() -> Vec<u8> {
    let mut b = fixture();
    let mut names = NAMES.to_vec();
    names.extend(
        b"objects\\test\\crate\0objects\\test\\crate_model\0objects\\test\\crate_coll\0objects\\test\\crate_phmo\0",
    );
    tag_names(&mut b, &names);
    string_ids(&mut b, &STRING_IDS);
    let mut classes = CLASSES.to_vec();
    classes.extend([*b"scen", *b"hlmt", *b"coll", *b"phmo"]);
    let mut payloads = PAYLOADS.to_vec();
    payloads.extend([
        (OBJ_SCEN, 0x100),
        (OBJ_HLMT, 0x200),
        (OBJ_COLL, OBJ_COLL_SIZE),
        (OBJ_PHMO, OBJ_PHMO_SIZE),
    ]);
    tag_index(&mut b, &classes, &payloads);
    let file = |at: usize| META_FILE + at;
    let addr = |at: usize| META + at as u32;
    let null = |b: &mut [u8], at: usize| {
        put(b, at, u32::MAX);
        put(b, at + 4, u32::MAX);
    };
    // The scenery tag: object type 6, its model, null references.
    let s = file(OBJ_SCEN);
    b[s..s + 2].copy_from_slice(&6u16.to_le_bytes());
    putf(&mut b, s + 4, 1.0);
    put(&mut b, s + 0x34, FourCC(*b"hlmt").as_u32());
    put(&mut b, s + 0x38, id(5).0);
    for o in [0x3c, 0x44, 0x4c, 0x54] {
        null(&mut b, s + o);
    }
    // The model: collision and physics references, two nodes.
    let h = file(OBJ_HLMT);
    for o in [0, 0x10, 0x18, 0x8c, 0x94, 0xf0] {
        null(&mut b, h + o);
    }
    put(&mut b, h + 8, FourCC(*b"coll").as_u32());
    put(&mut b, h + 0xc, id(6).0);
    put(&mut b, h + 0x20, FourCC(*b"phmo").as_u32());
    put(&mut b, h + 0x24, id(7).0);
    let nodes_at = OBJ_HLMT + 0x100;
    put(&mut b, h + 0x78, 2);
    put(&mut b, h + 0x7c, addr(nodes_at));
    for (i, (parent, z)) in [(-1i16, 0.0f32), (0, 1.0)].into_iter().enumerate() {
        let n = file(nodes_at + i * 0x5c);
        put(&mut b, n, NODE_NAMES[i]);
        b[n + 4..n + 6].copy_from_slice(&parent.to_le_bytes());
        b[n + 6..n + 10].copy_from_slice(&[0xff; 4]);
        putf(&mut b, n + 0x14, z);
        putf(&mut b, n + 0x24, 1.0);
        putf(&mut b, n + 0x28, 1.0);
    }
    // The coll: one region, one permutation, the cube on coll node 1.
    let c = file(OBJ_COLL);
    let (region, perm, bsp) = (OBJ_COLL + 0x40, OBJ_COLL + 0x50, OBJ_COLL + 0x70);
    put(&mut b, c + 0x1c, 1);
    put(&mut b, c + 0x20, addr(region));
    put(&mut b, file(region) + 4, 1);
    put(&mut b, file(region) + 8, addr(perm));
    put(&mut b, file(perm) + 4, 1);
    put(&mut b, file(perm) + 8, addr(bsp));
    put(&mut b, file(bsp), 1);
    let encoded = collision_cube().encode_blocks(addr(bsp + 4));
    let nodes = OBJ_COLL + 0x400;
    assert!(bsp + 4 + encoded.len() <= nodes);
    b[file(bsp + 4)..file(bsp + 4) + encoded.len()].copy_from_slice(&encoded);
    put(&mut b, c + 0x2c, 2);
    put(&mut b, c + 0x30, addr(nodes));
    for (i, name) in NODE_NAMES.into_iter().enumerate() {
        let n = file(nodes + i * 12);
        put(&mut b, n, name);
        b[n + 4..n + 12].copy_from_slice(&[0xff; 8]);
    }
    // The phmo: one sphere, one rigid body on node 0 holding it.
    let p = file(OBJ_PHMO);
    let (sphere, body) = (OBJ_PHMO + 0x110, OBJ_PHMO + 0x190);
    put(&mut b, p + 0x48, 1);
    put(&mut b, p + 0x4c, addr(sphere));
    putf(&mut b, file(sphere) + 0x2c, SPHERE_RADIUS);
    for k in 0..3 {
        putf(&mut b, file(sphere) + 0x40 + k * 0x14, 1.0);
        putf(&mut b, file(sphere) + 0x70 + 4 * k, SPHERE_CENTER[k]);
    }
    put(&mut b, p + 0x38, 1);
    put(&mut b, p + 0x3c, addr(body));
    // Node 0, shape {sphere, 0}.
    put(&mut b, file(body) + 0x38, 0);
    // The scenery palette names the tag; the scenery places entry 0.
    block(&mut b, 0x58, 1, SCENERY_PALETTE_AT);
    put(&mut b, sfile(SCENERY_PALETTE_AT), FourCC(*b"scen").as_u32());
    put(&mut b, sfile(SCENERY_PALETTE_AT) + 4, id(4).0);
    b[sfile(SCENERY_AT)..sfile(SCENERY_AT) + 2].copy_from_slice(&0i16.to_le_bytes());
    b
}

/// [`fixture_with_launcher`]'s phantom type: its direction acceleration
/// and its direction speed.
pub const LAUNCHER_ACCELERATION: f32 = 20.0;
pub const LAUNCHER_SPEED: f32 = 3.0;

/// [`fixture_with_object_collision`] whose `phmo` pushes: one phantom type
/// (`+0x28`, [`LAUNCHER_ACCELERATION`] at `+0x30`, [`LAUNCHER_SPEED`] at
/// `+0x34`) that its one material (`+0x40`, phantom type at `+8`) names,
/// the material of its sphere.
pub fn fixture_with_launcher() -> Vec<u8> {
    let mut b = fixture_with_object_collision();
    let file = |at: usize| META_FILE + at;
    let addr = |at: usize| META + at as u32;
    let p = file(OBJ_PHMO);
    let (phantom, material) = (OBJ_PHMO + 0x220, OBJ_PHMO + 0x290);
    assert!(material + 0xc <= OBJ_PHMO + OBJ_PHMO_SIZE);
    put(&mut b, p + 0x28, 1);
    put(&mut b, p + 0x2c, addr(phantom));
    putf(&mut b, file(phantom) + 0x30, LAUNCHER_ACCELERATION);
    putf(&mut b, file(phantom) + 0x34, LAUNCHER_SPEED);
    put(&mut b, p + 0x40, 1);
    put(&mut b, p + 0x44, addr(material));
    b[file(material) + 8..file(material) + 10].copy_from_slice(&0i16.to_le_bytes());
    b
}

/// Where [`fixture_with_textured_bsp`]'s tags are in the metadata, and
/// their sizes: the structure BSP, its lightmap, the floor's shader, its
/// base map and the lightmap page.
pub const TEX_SBSP: usize = 0x1300;
pub const TEX_SBSP_SIZE: usize = 0x400;
pub const TEX_LTMP: usize = 0x1700;
pub const TEX_LTMP_SIZE: usize = 0x600;
pub const TEX_SHAD: usize = 0x1d00;
pub const TEX_BASE: usize = 0x1e00;
pub const TEX_PAGE: usize = 0x1f00;
/// Where the section's raw block and the two bitmaps' pixels are in the
/// file (past the metadata), and each bitmap LOD's size.
pub const TEX_BLOCK_FILE: usize = 0x3200;
pub const TEX_BASE_FILE: usize = 0x3600;
pub const TEX_PAGE_FILE: usize = 0x3700;
pub const TEX_LOD_SIZE: usize = 0x80;
/// The textured map's tenth tag (`id(9)`): an item collection no
/// placement names and with no entries, so a test can set an item
/// reference to a tag that was not read when the map opened.
pub const TEX_SPARE_ITEM: usize = 0x1280;
/// The floor quad: `TEX_FLOOR` units square in the `z = 0` plane from the
/// origin.
pub const TEX_FLOOR: f32 = 4.0;
/// The base map's one colour (R, G, B, A) and the lightmap page's palette
/// colour (`A8R8G8B8`), index 1.
pub const TEX_BASE_RGBA: [u8; 4] = [200, 60, 20, 255];
pub const TEX_PAGE_COLOR: u32 = 0xff80_8080;
/// The BSP's checksum, which its lightmap group repeats.
const TEX_CHECKSUM: u32 = 0x00c0_ffee;

/// One resource of a raw `blkh` block: (kind, field, secondary, bytes).
type Resource = (u8, u16, u16, Vec<u8>);

fn bytes16(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
fn bytes32(values: impl IntoIterator<Item = u32>) -> Vec<u8> {
    values.into_iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// The floor's structure section: four vertices, two triangles in one
/// triangle-list part of material 0, with positions, texture coordinates,
/// a `+z` tangent frame and lightmap coordinates.
fn floor_resources() -> Vec<Resource> {
    let mut part = vec![0u8; 0x48];
    part[0..2].copy_from_slice(&2u16.to_le_bytes()); // kind: drawn, opaque
    part[2..4].copy_from_slice(&0xbu16.to_le_bytes()); // triangle list
    part[8..10].copy_from_slice(&6u16.to_le_bytes()); // index count
    part[0xc..0xe].copy_from_slice(&1u16.to_le_bytes()); // one subpart
    let subpart = bytes16(&[0, 6, 0xffff, 0]);
    let indices = bytes16(&[0, 1, 2, 1, 3, 2]);
    let mut descriptors = vec![0u8; 0x80];
    for (i, (kind, stride)) in [(0x01u8, 12u8), (0x18, 8), (0x1b, 12), (0x1f, 4)]
        .into_iter()
        .enumerate()
    {
        descriptors[i * 0x20] = kind;
        descriptors[i * 0x20 + 1] = stride;
    }
    let s = TEX_FLOOR;
    let corners = [[0.0f32, 0.0], [s, 0.0], [0.0, s], [s, s]];
    let positions = bytes32(
        corners
            .iter()
            .flat_map(|c| [c[0], c[1], 0.0])
            .map(f32::to_bits),
    );
    let uvs = bytes32(
        [[0.0f32, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]
            .iter()
            .flatten()
            .map(|v| v.to_bits()),
    );
    // +z normal packed 11:11:10 (z = 511 in the top ten bits), binormal
    // and tangent zero.
    let frame = bytes32((0..4).flat_map(|_| [511u32 << 22, 0, 0]));
    // Two normalised i16 coordinates, both one half.
    let lightmap = bytes16(&[0x4000; 8]);
    vec![
        (0, 0, 0x48, part),
        (0, 8, 8, subpart),
        (0, 0x20, 2, indices),
        (0, 0x38, 0x20, descriptors),
        (2, 0x38, 0, positions),
        (2, 0x38, 1, uvs),
        (2, 0x38, 2, frame),
        (2, 0x38, 3, lightmap),
    ]
}

/// A `blkh` raw block of a 0x44-byte structure section and its resource
/// table. The section's block counts follow from its resources.
fn raw_block(resources: &[Resource]) -> (Vec<u8>, Vec<[u8; 16]>) {
    let mut section = vec![0u8; 0x44];
    let mut data = Vec::new();
    let mut table = Vec::new();
    for (kind, field, secondary, bytes) in resources {
        if *kind == 0 {
            let at = usize::from(*field);
            let count = (bytes.len() / usize::from(*secondary)) as u32;
            section[at..at + 4].copy_from_slice(&count.to_le_bytes());
        }
        data.extend(b"crsr");
        let mut e = [0u8; 16];
        e[0] = *kind;
        e[1] = 2;
        e[2..4].copy_from_slice(&field.to_le_bytes());
        e[4..6].copy_from_slice(&field.to_le_bytes());
        e[6..8].copy_from_slice(&secondary.to_le_bytes());
        e[8..12].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        e[12..16].copy_from_slice(&(data.len() as u32).to_le_bytes());
        data.extend(bytes);
        table.push(e);
    }
    let mut block = b"hklb".to_vec();
    block.extend((data.len() as u32).to_le_bytes());
    block.extend(&section);
    block.extend(&data);
    block.extend(b"fklb");
    (block, table)
}

/// One 4 by 4 swizzled bitmap with one image of `format` whose LOD 0 is
/// at `pixels_file` in the file, written at metadata offset `at`.
fn put_bitmap(b: &mut [u8], at: usize, format: u16, pixels_file: usize) {
    let root = META_FILE + at;
    let image = 0x50;
    put(b, root + 0x44, 1);
    put(b, root + 0x48, META + (at + image) as u32);
    let i = root + image;
    put(b, i, FourCC(*b"bitm").as_u32());
    b[i + 4..i + 6].copy_from_slice(&4u16.to_le_bytes());
    b[i + 6..i + 8].copy_from_slice(&4u16.to_le_bytes());
    b[i + 8] = 1; // depth
    b[i + 0xc..i + 0xe].copy_from_slice(&format.to_le_bytes());
    b[i + 0xe..i + 0x10].copy_from_slice(&8u16.to_le_bytes()); // swizzled
    put(b, i + 0x1c, pixels_file as u32); // LOD 0, local
    for w in [0x20, 0x24, 0x28, 0x2c, 0x30] {
        put(b, i + w, u32::MAX);
    }
    put(b, i + 0x34, TEX_LOD_SIZE as u32);
}

/// A map with one textured, lit structure BSP: one cluster, the floor
/// quad, its material's shader naming a base map, and a lightmap whose
/// group gives the cluster page 0 of a P8 bitmap through palette 0. Tags
/// 4 to 8 are the BSP, the lightmap, the shader, the base map and the
/// page. Everything is invented; the readers it goes through are
/// `native_render::load::load_world`, `base_map` and the decodes.
pub fn fixture_with_textured_bsp() -> Vec<u8> {
    textured_bsp(false)
}

/// The textured floor plus a cube collision BSP with six materials,
/// in a map that can grow metadata.
pub fn fixture_with_render_and_collision() -> Vec<u8> {
    metadata_last(textured_bsp(true))
}

fn textured_bsp(with_collision: bool) -> Vec<u8> {
    let mut b = fixture();
    let mut names = NAMES.to_vec();
    names.extend(
        b"levels\\test\\floor\0levels\\test\\floor_lightmap\0levels\\test\\shaders\\floor\0levels\\test\\bitmaps\\floor\0levels\\test\\bitmaps\\floor_lightmap\0objects\\test\\spare_kit\0",
    );
    if with_collision {
        names.extend(b"objects\\test\\cube_coll\0");
    }
    tag_names(&mut b, &names);
    let mut classes = CLASSES.to_vec();
    classes.extend([*b"sbsp", *b"ltmp", *b"shad", *b"bitm", *b"bitm", *b"itmc"]);
    let mut payloads = PAYLOADS.to_vec();
    payloads.extend([
        (TEX_SBSP, TEX_SBSP_SIZE),
        (TEX_LTMP, TEX_LTMP_SIZE),
        (TEX_SHAD, 0x100),
        (TEX_BASE, 0x100),
        (TEX_PAGE, 0x100),
        (TEX_SPARE_ITEM, 0x10),
    ]);
    if with_collision {
        // Keep the collision payload after all three raw blocks.
        let coll = 0x2600;
        let end = coll + OBJ_COLL_SIZE;
        put(&mut b, 0x18, end as u32);
        put(&mut b, 0x1c, end as u32);
        classes.push(*b"coll");
        payloads.push((coll, OBJ_COLL_SIZE));
        // Leave room for the cube's encoded BSP blocks before the materials.
        let (materials, region, perm, bsp) = (coll + 0x400, coll + 0x40, coll + 0x50, coll + 0x70);
        let material_count = 6;
        assert!(materials + material_count as usize * 4 <= end);
        for (field, count, block) in [
            (coll + 0x14, material_count, materials),
            (coll + 0x1c, 1, region),
            (region + 4, 1, perm),
            (perm + 4, 1, bsp),
        ] {
            put(&mut b, META_FILE + field, count);
            put(&mut b, META_FILE + field + 4, META + block as u32);
        }
        let bytes = collision_cube().encode_blocks(META + (bsp + 4) as u32);
        let start = META_FILE + bsp + 4;
        assert!(start + bytes.len() <= META_FILE + materials);
        b[start..start + bytes.len()].copy_from_slice(&bytes);
    }
    tag_index(&mut b, &classes, &payloads);
    let file = |at: usize| META_FILE + at;
    let addr = |at: usize| META + at as u32;

    // The structure BSP: checksum, one material, one cluster.
    let s = file(TEX_SBSP);
    put(&mut b, s + 8, TEX_CHECKSUM);
    let (material, cluster, table) = (TEX_SBSP + 0x150, TEX_SBSP + 0x180, TEX_SBSP + 0x240);
    put(&mut b, s + 0xa4, 1);
    put(&mut b, s + 0xa8, addr(material));
    put(&mut b, file(material) + 8, FourCC(*b"shad").as_u32());
    put(&mut b, file(material) + 0xc, id(6).0);
    put(&mut b, s + 0x9c, 1);
    put(&mut b, s + 0xa0, addr(cluster));
    let (raw, entries) = raw_block(&floor_resources());
    assert!(TEX_BLOCK_FILE + raw.len() <= TEX_BASE_FILE);
    assert!(table + 16 * entries.len() <= TEX_SBSP + TEX_SBSP_SIZE);
    b[TEX_BLOCK_FILE..TEX_BLOCK_FILE + raw.len()].copy_from_slice(&raw);
    let c = file(cluster);
    b[c..c + 2].copy_from_slice(&4u16.to_le_bytes()); // vertices
    b[c + 2..c + 4].copy_from_slice(&2u16.to_le_bytes()); // triangles
    b[c + 4..c + 6].copy_from_slice(&1u16.to_le_bytes()); // parts
    b[c + 0xc..c + 0xe].copy_from_slice(&4u16.to_le_bytes());
    let info = c + 0x28;
    put(&mut b, info, TEX_BLOCK_FILE as u32);
    put(&mut b, info + 4, raw.len() as u32);
    put(&mut b, info + 8, 0x44);
    put(&mut b, info + 0xc, (raw.len() - 0x44 - 12) as u32);
    put(&mut b, info + 0x10, entries.len() as u32);
    put(&mut b, info + 0x14, addr(table));
    put(&mut b, info + 0x18, id(4).0);
    b[info + 0x1c..info + 0x1e].copy_from_slice(&0x24u16.to_le_bytes());
    b[info + 0x1f] = 1;
    put(&mut b, info + 0x20, u32::MAX);
    for (i, e) in entries.iter().enumerate() {
        let at = file(table) + 16 * i;
        b[at..at + 16].copy_from_slice(e);
    }
    let f = TEX_FLOOR;
    for (i, v) in [0.0f32, f, 0.0, f, 0.0, 0.0].into_iter().enumerate() {
        putf(&mut b, c + 0x54 + 4 * i, v);
    }
    b[c + 0x6e] = 0xff; // no sky

    // The lightmap: one group for that checksum, the page bitmap, one
    // palette, and the cluster on page 0 through palette 0.
    let l = file(TEX_LTMP);
    let (group, render, palette) = (TEX_LTMP + 0x110, TEX_LTMP + 0x180, TEX_LTMP + 0x200);
    put(&mut b, l + 0x80, 1);
    put(&mut b, l + 0x84, addr(group));
    let g = file(group);
    put(&mut b, g + 4, TEX_CHECKSUM);
    put(&mut b, g + 8, 1);
    put(&mut b, g + 0xc, addr(palette));
    put(&mut b, file(palette) + 4, TEX_PAGE_COLOR);
    put(&mut b, g + 0x18, FourCC(*b"bitm").as_u32());
    put(&mut b, g + 0x1c, id(8).0);
    put(&mut b, g + 0x28, 1);
    put(&mut b, g + 0x2c, addr(render));
    put(&mut b, file(render), 0); // page 0, palette 0

    // The shader: no template, one postprocess naming the base map.
    let h = file(TEX_SHAD);
    let (post, bitmaps) = (TEX_SHAD + 0x60, TEX_SHAD + 0xe0);
    put(&mut b, h + 4, u32::MAX);
    put(&mut b, h + 0x20, 1);
    put(&mut b, h + 0x24, addr(post));
    put(&mut b, file(post) + 4, 1);
    put(&mut b, file(post) + 8, addr(bitmaps));
    put(&mut b, file(bitmaps), id(7).0);

    // The base map, ARGB8888 (bytes B, G, R, A), and the P8 page, every
    // texel index 1.
    put_bitmap(&mut b, TEX_BASE, 11, TEX_BASE_FILE);
    let [r, g8, bl, a] = TEX_BASE_RGBA;
    let texels = [bl, g8, r, a].repeat(TEX_LOD_SIZE / 4);
    b[TEX_BASE_FILE..TEX_BASE_FILE + TEX_LOD_SIZE].copy_from_slice(&texels);
    put_bitmap(&mut b, TEX_PAGE, 18, TEX_PAGE_FILE);
    b[TEX_PAGE_FILE..TEX_PAGE_FILE + TEX_LOD_SIZE].fill(1);

    // The scenario names the BSP and its lightmap.
    block(&mut b, 0x210, 1, BSPS_AT);
    let e = sfile(BSPS_AT);
    put(&mut b, e + 0x10, FourCC(*b"sbsp").as_u32());
    put(&mut b, e + 0x14, id(4).0);
    put(&mut b, e + 0x18, FourCC(*b"ltmp").as_u32());
    put(&mut b, e + 0x1c, id(5).0);
    b
}

/// [`fixture_with_textured_bsp`]'s floor in a map laid out as retail
/// maps are, built by `map::build::TagSet` (index at its retail base,
/// tables, index, metadata, and the BSP in its own region), so
/// `TagSet::from_map` and the wide twin (`level_geo::twin::write`) take
/// it. It holds a scenario naming one structure BSP, whose one cluster
/// is the same floor section (four vertices, two triangles, one part) in
/// a local raw block. No lightmap, shader or bitmap. Returns the map and
/// the BSP's tag.
pub fn fixture_with_textured_bsp_retail() -> (Vec<u8>, TagId) {
    use map::build::{Block, BspField, FixupKind, RawRef, TagPayload, TagSet};
    let mut set = TagSet::new(map::CacheType::Multiplayer, "fixture", r"levels\test\floor");
    for g in [b"scnr", b"sbsp"] {
        set.add_group(FourCC(*g), None, None);
    }
    let scenario = set
        .add_tag(FourCC(*b"scnr"), r"levels\test\floor", TagPayload::Empty)
        .unwrap();
    set.scenario = scenario;
    let bsp = set
        .add_tag(FourCC(*b"sbsp"), r"levels\test\floor_bsp", TagPayload::Empty)
        .unwrap();
    let (raw, entries) = raw_block(&floor_resources());
    let size = raw.len();
    let raw = set.add_raw(raw, 0x200);

    // The cluster as `textured_bsp` lays it: counts, the section's block
    // and resource table, bounds, no sky.
    let mut cluster = Block::zeroed(0xb0);
    cluster.put_u16(0, 4).put_u16(2, 2).put_u16(4, 1).put_u16(0xc, 4);
    let info = 0x28;
    cluster
        .put_u32(info + 4, size as u32)
        .put_u32(info + 8, 0x44)
        .put_u32(info + 0xc, (size - 0x44 - 12) as u32)
        .put_u16(info + 0x1c, 0x24)
        .put_u32(info + 0x20, u32::MAX);
    cluster.bytes[info + 0x1f] = 1;
    cluster
        .raw(info as u32, RawRef::Local(raw))
        .block(info as u32 + 0x10, entries.len() as u32, Block::new(entries.concat()))
        .tag_id(info as u32 + 0x18, bsp);
    let f = TEX_FLOOR;
    for (i, v) in [0.0f32, f, 0.0, f, 0.0, 0.0].into_iter().enumerate() {
        cluster.put_f32(0x54 + 4 * i, v);
    }
    cluster.bytes[0x6e] = 0xff;
    // The floor's part is material 0: one material, naming no shader.
    let mut material = Block::zeroed(0x20);
    material.tag_ref(0, TagId::NULL).tag_ref(8, TagId::NULL);
    material.bytes[0x1c] = 0xff; // no breakable surface
    let mut root = Block::zeroed(0x290);
    root.put_u32(8, TEX_CHECKSUM);
    root.block(0x9c, 1, cluster).block(0xa4, 1, material);
    set.tag_mut(bsp).unwrap().payload = TagPayload::Built(root);
    let region = set.add_bsp(bsp, None);

    // The scenario's one structure BSP entry, its region's fixups.
    let mut entry = Block::zeroed(0x44);
    for (offset, field) in [(0, BspField::FileOffset), (4, BspField::Size), (8, BspField::Address)] {
        entry.fixup(offset, FixupKind::Bsp { section: region, field });
    }
    entry.tag_ref(0x10, bsp).tag_ref(0x18, TagId::NULL);
    let mut scnr = Block::zeroed(0x3e0);
    scnr.block(0x210, 1, entry);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(scnr);
    (set.build().unwrap().0, bsp)
}

/// A level of one structure, two clusters parted at `x = 0`, with one
/// decal on the floor of the first at `x = -4`: laid out as retail maps
/// are (`map::build::TagSet`), so its structure is in a region of its own.
/// Returns the map and the structure's tag.
pub fn fixture_with_decals() -> (Vec<u8>, TagId) {
    use map::build::{Block, BspField, FixupKind, TagPayload, TagSet};
    use tags::collision::Bsp;
    use tags::decal_rows;
    let mut set = TagSet::new(map::CacheType::Multiplayer, "fixture", r"levels\test\marked");
    for g in [b"scnr", b"sbsp", b"deca"] {
        set.add_group(FourCC(*g), None, None);
    }
    let scenario = set
        .add_tag(FourCC(*b"scnr"), r"levels\test\marked", TagPayload::Empty)
        .unwrap();
    set.scenario = scenario;
    let decal = set
        .add_tag(FourCC(*b"deca"), r"invented\mark", TagPayload::Built(Block::zeroed(0xac)))
        .unwrap();
    let mut nodes = Block::zeroed(8);
    // The plane, then the leaf behind it and the one before it.
    nodes.bytes.copy_from_slice(&[0, 0, 0, 0, 0x80, 1, 0, 0x80]);
    let mut planes = Block::zeroed(16);
    planes.put_f32(0, 1.0);
    let mut collision = Block::zeroed(Bsp::STRUCTURE_SIZE);
    collision.block(0, 1, nodes).block(8, 1, planes).block(16, 2, Block::zeroed(8));
    let mut leaves = Block::zeroed(16);
    leaves.put_u16(8, 1);
    let mark = decal_rows::row(0, decal_rows::turn_onto([0.0, 0.0, 1.0]), [-4.0, 1.0, 0.0]);
    let mut clusters = Block::zeroed(2 * tags::structure::Cluster::SIZE);
    clusters
        .put_u16(decal_rows::RUN + 2, 1)
        .put_u16(tags::structure::Cluster::SIZE + decal_rows::RUN, 0xffff);
    let mut root = Block::zeroed(0x23c);
    root.block(tags::pathfinding::SBSP_COLLISION_FIELD as u32, 1, collision)
        .block(0x2c, 2, leaves)
        .block(decal_rows::CLUSTERS_FIELD as u32, 2, clusters)
        .block(decal_rows::FIELD as u32, 1, Block::new(decal_rows::built(&mark).unwrap().to_vec()));
    let bsp = set
        .add_tag(FourCC(*b"sbsp"), r"levels\test\marked_bsp", TagPayload::Built(root))
        .unwrap();
    let region = set.add_bsp(bsp, None);
    let mut entry = Block::zeroed(0x44);
    for (offset, field) in [(0, BspField::FileOffset), (4, BspField::Size), (8, BspField::Address)] {
        entry.fixup(offset, FixupKind::Bsp { section: region, field });
    }
    entry.tag_ref(0x10, bsp).tag_ref(0x18, TagId::NULL);
    let mut palette = Block::zeroed(8);
    palette.tag_ref(0, decal);
    let mut scnr = Block::zeroed(0x3e0);
    scnr.block(decal_rows::SCENARIO_FIELD as u32, 1, Block::new(mark.to_vec()))
        .block(0x140, 1, palette)
        .block(0x210, 1, entry);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(scnr);
    (set.build().unwrap().0, bsp)
}

/// Where [`fixture_with_screen`]'s screen tag (`id(4)`, a `wgit`) is in
/// the metadata, and its name.
pub const SCREEN_AT: usize = 0x1400;
pub const SCREEN_TAG: &str = "ui\\screens\\invented\\lobby";
/// The screen's two text blocks' rects, `[top, left, bottom, right]`.
pub const SCREEN_TEXTS: [[i16; 4]; 2] = [[75, -260, 55, 70], [95, -260, 75, 70]];
/// The screen's invented string IDs (length in the top byte, index
/// below): the header's, then each text block's.
pub const SCREEN_STRINGS: [u32; 3] = [0x0f00_0001, 0x0f00_0002, 0x0f00_0003];

/// [`fixture`] with an invented UI screen tag: a root, one pane and two
/// text blocks naming [`SCREEN_STRINGS`], every array inside the tag's
/// bytes.
pub fn fixture_with_screen() -> Vec<u8> {
    let mut b = fixture();
    string_ids(
        &mut b,
        &["", "invented_header", "invented_text_0", "invented_text_1"],
    );
    let mut names = NAMES.to_vec();
    names.extend(SCREEN_TAG.as_bytes());
    names.push(0);
    tag_names(&mut b, &names);
    let (root, pane, texts) = (SCREEN_AT, SCREEN_AT + 0x68, SCREEN_AT + 0x68 + 0x4c);
    let size = 0x68 + 0x4c + 0x2c * SCREEN_TEXTS.len();
    let mut classes = CLASSES.to_vec();
    classes.push(*b"wgit");
    let mut payloads = PAYLOADS.to_vec();
    payloads.push((SCREEN_AT, size));
    tag_index(&mut b, &classes, &payloads);
    let file = |at: usize| META_FILE + at;
    b[file(root)..file(root) + size].fill(0);
    b[file(root) + 4..file(root) + 6].copy_from_slice(&14i16.to_le_bytes());
    // No strings tag.
    put(&mut b, file(root) + 0x18, u32::MAX);
    put(&mut b, file(root) + 0x1c, u32::MAX);
    put(&mut b, file(root) + 0x20, 1);
    put(&mut b, file(root) + 0x24, META + pane as u32);
    put(&mut b, file(root) + 0x2c, SCREEN_STRINGS[0]);
    put(&mut b, file(pane) + 0x1c, SCREEN_TEXTS.len() as u32);
    put(&mut b, file(pane) + 0x20, META + texts as u32);
    for (i, r) in SCREEN_TEXTS.into_iter().enumerate() {
        let e = file(texts) + 0x2c * i + 0x1c;
        for (k, v) in r.into_iter().enumerate() {
            b[e + 2 * k..e + 2 * k + 2].copy_from_slice(&v.to_le_bytes());
        }
        put(&mut b, e + 8, SCREEN_STRINGS[1 + i]);
    }
    b
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use map::Map;
    use map::build::{Block, TagPayload, TagSet};

    use super::*;
    use crate::layout::BlockKind;
    use crate::scenario::Scenario;

    #[test]
    fn the_retail_layout_takes_another_tag_and_reads_the_same() {
        let mut plain = Map::from_reader(Cursor::new(fixture_at_end())).unwrap();
        let mut map = Map::from_reader(Cursor::new(fixture_retail())).unwrap();
        map.validate_checksum().unwrap();
        assert_eq!(map.index_space().virtual_base, INDEX_VIRTUAL_BASE);
        let weapons = |s: Scenario| {
            let b = s.block(BlockKind::Weapons);
            (b.len(), b.palette.clone())
        };
        let held = weapons(Scenario::read(&mut plain).unwrap());
        assert_eq!(held.0, 2);
        assert_eq!(weapons(Scenario::read(&mut map).unwrap()), held);

        let mut set = TagSet::from_map(&mut map).unwrap();
        let class = FourCC(*b"jpt!");
        set.add_group(class, None, None);
        set.add_tag(class, "objects\\test\\storm", TagPayload::Built(Block::zeroed(16))).unwrap();
        let (bytes, _) = set.build().unwrap();
        let mut built = Map::from_reader(Cursor::new(bytes)).unwrap();
        assert!(built.tags().iter().any(|t| t.group == class && t.name.as_deref() == Some("objects\\test\\storm")));
        assert_eq!(weapons(Scenario::read(&mut built).unwrap()), held);
    }

    #[test]
    fn the_retail_layout_keeps_the_spare_tag() {
        let light = FourCC(*b"ligh");
        let mut map = Map::from_reader(Cursor::new(fixture_retail_with_spare(*b"ligh"))).unwrap();
        map.validate_checksum().unwrap();
        let (bytes, _) = TagSet::from_map(&mut map).unwrap().build().unwrap();
        let built = Map::from_reader(Cursor::new(bytes)).unwrap();
        let names = |m: &Map<Cursor<Vec<u8>>>| m.tags().iter().filter(|t| t.group == light).map(|t| t.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&map).len(), 1);
        assert_eq!(names(&built), names(&map));
    }

    /// A level that is a map of its own is laid out anew when it is built.
    #[test]
    fn the_retail_layouts_level_can_be_laid_out_anew() {
        use tags::schema::{Relocator, Schema};
        for bytes in [fixture_retail(), fixture_retail_with_spare(*b"ligh")] {
            let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
            let mut relocator = Relocator::new(Schema::builtin(), &mut map).unwrap();
            relocator.allow_left_behind([id(1)]);
            relocator.check(id(1)).unwrap();
            relocator.to_built(id(1)).unwrap();
        }
    }
}
