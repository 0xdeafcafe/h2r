//! Synthetic tests: invented maps and string lists, nothing from a real
//! disc. The owner's disc is read only by the `real_disc_*` tests, from
//! `$H1_ISO`.

use crate::text::convert::Locales;
use crate::text::h1::{Hmt, MessagePart, Ustr, scenario_text};
use h1_map::TagId as H1TagId;
use h1_map::{Group, H1Map, Tag, testing};
use map::build::{Block, FixupKind, TagPayload, TagSet, string_id};
use map::{CacheType, FourCC, Map, TagId};
use std::io::Cursor;

// ---------------------------------------------------------------------------
// Invented Halo 1 maps.

const SCNR_ID: u32 = testing::SCNR_ID;

/// One invented tag. `build` gets the tag's own data address and returns
/// its bytes, so address fields can be filled in consistently.
pub(crate) struct SynthTag {
    group: &'static [u8; 4],
    name: &'static str,
    build: Box<dyn Fn(u32) -> Vec<u8>>,
}

pub(crate) fn tag(
    group: &'static [u8; 4],
    name: &'static str,
    build: impl Fn(u32) -> Vec<u8> + 'static,
) -> SynthTag {
    SynthTag {
        group,
        name,
        build: Box::new(build),
    }
}

fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// A decompressed map: index header, tag array, names, then each tag's
/// data (4-aligned). The scenario is tag 0.
pub(crate) fn synth_map(tags: Vec<SynthTag>) -> H1Map {
    let index_len = 0x24;
    let base = testing::BASE;
    // Pass 1 measures every tag; pass 2 builds each at its real address.
    let sizes: Vec<usize> = tags.iter().map(|t| (t.build)(base).len()).collect();
    let mut meta = vec![0u8; index_len];
    let array_at = meta.len();
    meta.resize(array_at + tags.len() * h1_map::TAG_ENTRY_LEN, 0);
    let addr = |off: usize| base + off as u32;
    let mut name_addrs = Vec::new();
    for t in &tags {
        name_addrs.push(addr(meta.len()));
        meta.extend(t.name.as_bytes());
        meta.push(0);
    }
    let mut data_addrs = Vec::new();
    for (i, t) in tags.iter().enumerate() {
        while !meta.len().is_multiple_of(4) {
            meta.push(0);
        }
        data_addrs.push(addr(meta.len()));
        let start = meta.len();
        meta.extend((t.build)(addr(meta.len())));
        assert_eq!(
            meta.len() - start,
            sizes[i],
            "tag size stable across passes"
        );
    }
    put(&mut meta, 0x00, addr(array_at));
    put(&mut meta, 0x04, SCNR_ID);
    put(&mut meta, 0x0c, tags.len() as u32);
    put(&mut meta, index_len - 4, h1_map::TAGS);
    for (i, t) in tags.iter().enumerate() {
        let e = array_at + i * h1_map::TAG_ENTRY_LEN;
        put(&mut meta, e, u32::from_be_bytes(*t.group));
        put(&mut meta, e + 4, u32::MAX);
        put(&mut meta, e + 8, u32::MAX);
        put(&mut meta, e + 0xc, SCNR_ID + i as u32);
        put(&mut meta, e + 0x10, name_addrs[i]);
        put(&mut meta, e + 0x14, data_addrs[i]);
    }
    let file_len = h1_map::HEADER_LEN + meta.len();
    let mut file = vec![0u8; file_len];
    put(&mut file, 0, h1_map::HEAD);
    put(&mut file, 4, h1_map::VERSION);
    put(&mut file, 8, file_len as u32);
    put(&mut file, 0x10, h1_map::HEADER_LEN as u32);
    put(&mut file, 0x14, meta.len() as u32);
    file[0x20..0x24].copy_from_slice(b"synt");
    put(&mut file, h1_map::FOOT_OFFSET, h1_map::FOOT);
    file[h1_map::HEADER_LEN..].copy_from_slice(&meta);
    H1Map::from_decompressed(file).expect("invented map parses")
}

/// A scenario long enough for its text fields, every tag reference null
/// (`ffffffff`, as a null reference's ID is stored).
pub(crate) fn scenario() -> Vec<u8> {
    let mut s = vec![0u8; 0x5b0];
    for at in [0x574, 0x584, 0x594] {
        put(&mut s, at + 0xc, u32::MAX);
    }
    s
}

/// A `ustr` tag's bytes at address `at`: block, 20-byte elements, then the
/// strings packed, as the disc lays them out.
pub(crate) fn ustr_tag(strings: &[&str], at: u32) -> Vec<u8> {
    let mut elements = Vec::new();
    let mut units = Vec::new();
    let mut offsets = Vec::new();
    for s in strings {
        offsets.push(units.len() as u32);
        for u in s.encode_utf16() {
            units.extend_from_slice(&u.to_le_bytes());
        }
        units.extend_from_slice(&0u16.to_le_bytes());
        let size = 2 * (s.encode_utf16().count() + 1);
        elements.extend_from_slice(&(size as u32).to_le_bytes());
        elements.extend_from_slice(&[0; 8]); // flags, offset (below)
        elements.extend_from_slice(&[0; 8]); // address, unused
    }
    let strings_off = 12 + elements.len() as u32;
    for (i, off) in offsets.iter().enumerate() {
        let e = 12 + i * 0x14;
        let string_at = strings_off + off;
        // The offset field is tag-relative; the address is absolute.
        elements[e - 12 + 8..e - 12 + 12].copy_from_slice(&(string_at).to_le_bytes());
        elements[e - 12 + 12..e - 12 + 16].copy_from_slice(&(at + string_at).to_le_bytes());
    }
    let mut data = vec![0u8; 12];
    put(&mut data, 0, strings.len() as u32);
    put(&mut data, 4, at + 12);
    data.extend(elements);
    data.extend(units);
    data
}

/// An `hmt ` tag's bytes at address `at`, from raw parts: the blob
/// strings, the 2-byte elements (kind, value), and the messages (name,
/// element start, element count).
fn hmt_raw(
    strings: &[&str],
    elements: &[(u8, u8)],
    messages: &[(&str, u16, u32)],
    at: u32,
) -> Vec<u8> {
    let units: Vec<u16> = strings
        .iter()
        .flat_map(|s| s.encode_utf16().chain(std::iter::once(0)))
        .collect();
    let mut data = vec![0u8; 0x80];
    put(&mut data, 0, units.len() as u32 * 2);
    put(&mut data, 8, 0x80); // offset from the tag's start
    put(&mut data, 0xc, at + 0x80);
    data.extend(units.iter().flat_map(|u| u.to_le_bytes()));
    while !data.len().is_multiple_of(4) {
        data.push(0);
    }
    let elements_at = data.len() as u32;
    put(&mut data, 0x14, elements.len() as u32);
    put(&mut data, 0x18, at + elements_at);
    for (kind, value) in elements {
        data.push(*kind);
        data.push(*value);
    }
    while !data.len().is_multiple_of(4) {
        data.push(0);
    }
    let messages_at = data.len() as u32;
    put(&mut data, 0x20, messages.len() as u32);
    put(&mut data, 0x24, at + messages_at);
    for (name, start, count) in messages {
        let mut e = vec![0u8; 0x40];
        let name = name.as_bytes();
        e[..name.len()].copy_from_slice(name);
        e[0x22..0x24].copy_from_slice(&start.to_le_bytes());
        put(&mut e, 0x24, *count);
        data.extend(e);
    }
    data
}

/// One message per string, one text element per message, each message
/// named after its string.
pub(crate) fn hmt_simple(strings: &[&str], at: u32) -> Vec<u8> {
    let elements: Vec<(u8, u8)> = strings
        .iter()
        .map(|s| (0, (s.encode_utf16().count() + 1) as u8))
        .collect();
    let messages: Vec<(&str, u16, u32)> = strings
        .iter()
        .enumerate()
        .map(|(i, s)| (*s, i as u16, 1))
        .collect();
    hmt_raw(strings, &elements, &messages, at)
}

pub(crate) fn find<'a>(map: &'a H1Map, group: &[u8; 4]) -> &'a Tag {
    map.tags()
        .iter()
        .find(|t| t.group == Group::new(group))
        .expect("tag present")
}

#[test]
fn multiplayer_pickup_text_routes_only_the_rebuilt_item_slots() {
    use crate::text::hud::{EVENTS, GROUP, PROMPT_SUBJECTS, SCENARIO_HMT};
    use crate::text::multiplayer::PickupText;

    let source = synth_map(vec![
        tag(b"scnr", "fixture", |_| scenario()),
        tag(b"hudg", "globals", |_| {
            let mut bytes = vec![0; 0x100];
            put(&mut bytes, 0xa0, SCNR_ID + 3);
            put(&mut bytes, 0xb0, u32::MAX);
            put(&mut bytes, 0xc0, u32::MAX);
            put(&mut bytes, 0xfc, SCNR_ID + 2);
            bytes
        }),
        tag(b"hmt ", "messages", |at| {
            hmt_raw(
                &[],
                &[(1, 18), (1, 32), (1, 24), (1, 18), (1, 32), (1, 33)],
                &[
                    ("pickup", 0, 2),
                    ("swap_weapon", 2, 1),
                    ("remind_to_switch_weapons", 3, 1),
                    ("swap_powerup", 4, 2),
                ],
                at,
            )
        }),
        tag(b"ustr", "items", |at| {
            ustr_tag(
                &["unused", "Picked up a gadget", "Picked up an example pack"],
                at,
            )
        }),
        tag(b"weap", "gadget", |_| {
            let mut bytes = vec![0; 0x490];
            put(&mut bytes, 0x180, 1);
            bytes
        }),
        tag(b"eqip", "pack", |_| {
            let mut bytes = vec![0; 0x310];
            put(&mut bytes, 0x180, 2);
            put(&mut bytes, 0x308, 5);
            bytes
        }),
    ]);
    let weapon = FourCC(*b"weap");
    let equipment = FourCC(*b"eqip");
    for (weapons, fresh) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut set = TagSet::new(CacheType::Multiplayer, "fixture", "fixture");
        let scenario = set
            .add_tag(
                FourCC(*b"scnr"),
                "fixture",
                if fresh {
                    TagPayload::Built(Block::zeroed(0x210))
                } else {
                    TagPayload::Pinned { address: 0, bytes: vec![0; 0x210] }
                },
            )
            .unwrap();
        set.scenario = scenario;
        let untouched = TagPayload::Built(Block::zeroed(0x31c));
        let base_weapon = set.add_tag(weapon, "gadget", untouched.clone()).unwrap();
        let first = set.slots.len();
        let rebuilt_weapon = set.add_tag(weapon, "gadget", untouched.clone()).unwrap();
        let pack = set
            .add_tag(equipment, "pack", TagPayload::Built(Block::zeroed(0x13c)))
            .unwrap();
        let end = set.slots.len();
        PickupText::read(&source, weapons)
            .unwrap()
            .install(&mut set, first..end)
            .unwrap();

        assert_eq!(set.tag(base_weapon).unwrap().payload, untouched);
        let TagPayload::Built(weapon) = &set.tag(rebuilt_weapon).unwrap().payload else {
            panic!()
        };
        let TagPayload::Built(equipment) = &set.tag(pack).unwrap().payload else {
            panic!()
        };
        let hud = match &set.tag(scenario).unwrap().payload {
            TagPayload::Pinned { bytes, .. } => {
                let reference = &bytes[SCENARIO_HMT as usize..];
                assert_eq!(reference[..4], GROUP.as_u32().to_le_bytes());
                TagId(u32::from_le_bytes(reference[4..8].try_into().unwrap()))
            }
            TagPayload::Built(root) => {
                let reference = root.fixups.iter().find(|f| f.offset == SCENARIO_HMT).unwrap();
                let FixupKind::TagRef(id) = reference.kind else { panic!() };
                id
            }
            _ => panic!(),
        };
        let TagPayload::Built(hud) = &set.tag(hud).unwrap().payload else {
            panic!()
        };
        let child = |offset| {
            let fixup = hud
                .fixups
                .iter()
                .find(|fixup| fixup.offset == offset)
                .unwrap();
            let FixupKind::Block { child, count } = &fixup.kind else {
                panic!()
            };
            (child, *count)
        };
        let (events, count) = child(EVENTS);
        assert_eq!(count, if weapons { 8 } else { 1 });
        for (root, offset) in [(weapon, 0xcc), (equipment, 0xe0)] {
            let binding = root.fixups.iter().find(|fixup| fixup.offset == offset);
            assert_eq!(binding.is_some(), weapons || offset == 0xe0);
            if let Some(binding) = binding {
                assert!(events.fixups.iter().any(|fixup| fixup.kind == binding.kind));
            }
        }
        let (subjects, count) = child(PROMPT_SUBJECTS);
        assert_eq!(count, 1);
        assert_eq!(subjects.fixups[0].kind, FixupKind::TagId(pack));
    }
}

// ---------------------------------------------------------------------------
// Reading.

#[test]
fn ustr_reads_its_strings() {
    let map = synth_map(vec![
        tag(b"scnr", "levels\\synth\\synth", |_| scenario()),
        tag(b"ustr", "levels\\synth\\strings", |at| {
            ustr_tag(&["Flawless Cowboy", "", "Reunion Tour"], at)
        }),
    ]);
    let ustr_tag = find(&map, b"ustr").clone();
    let ustr = Ustr::read(&map, &ustr_tag).unwrap();
    assert_eq!(ustr.strings, ["Flawless Cowboy", "", "Reunion Tour"]);
    let scenario = map.scenario().clone();
    assert!(Ustr::read(&map, &scenario).is_err());
}

#[test]
fn ustr_rejects_a_string_size_below_its_nul() {
    let map = synth_map(vec![
        tag(b"scnr", "levels\\synth\\synth", |_| scenario()),
        tag(b"ustr", "levels\\synth\\strings", |at| {
            let mut data = ustr_tag(&["ok", "two"], at);
            // Shrink the first string's size to its characters, no NUL.
            put(&mut data, 12, 4);
            data
        }),
    ]);
    let t = find(&map, b"ustr").clone();
    assert!(Ustr::read(&map, &t).is_err());
}

#[test]
fn hmt_reads_named_messages() {
    let map = synth_map(vec![
        tag(b"scnr", "levels\\synth\\synth", |_| scenario()),
        tag(b"hmt ", "levels\\synth\\hud messages", |at| {
            hmt_simple(&["pickup", ">> Evade Covenant patrols", "done."], at)
        }),
    ]);
    let t = find(&map, b"hmt ").clone();
    let hmt = Hmt::read(&map, &t).unwrap();
    let got: Vec<(String, String)> = hmt
        .messages
        .iter()
        .map(|m| (m.name.clone(), m.plain_text()))
        .collect();
    assert_eq!(
        got,
        [
            ("pickup".to_string(), "pickup".to_string()),
            (
                ">> Evade Covenant patrols".to_string(),
                ">> Evade Covenant patrols".to_string()
            ),
            ("done.".to_string(), "done.".to_string()),
        ]
    );
    assert!(hmt.messages.iter().all(|m| m.parts.len() == 1));
    let scenario = map.scenario().clone();
    assert!(Hmt::read(&map, &scenario).is_err());
}

#[test]
fn hmt_reads_glyph_elements_between_text() {
    // "Click in <glyph> to zoom": two text runs and one glyph.
    let map = synth_map(vec![
        tag(b"scnr", "levels\\synth\\synth", |_| scenario()),
        tag(b"hmt ", "levels\\synth\\hud messages", |at| {
            let elements = [
                (0, ("Click in ".encode_utf16().count() + 1) as u8),
                (1, 26),
                (0, (" to zoom".encode_utf16().count() + 1) as u8),
            ];
            hmt_raw(&["Click in ", " to zoom"], &elements, &[("zoom", 0, 3)], at)
        }),
    ]);
    let t = find(&map, b"hmt ").clone();
    let hmt = Hmt::read(&map, &t).unwrap();
    assert_eq!(
        hmt.messages[0].parts,
        [
            MessagePart::Text("Click in ".into()),
            MessagePart::Glyph(26),
            MessagePart::Text(" to zoom".into()),
        ]
    );
    assert_eq!(hmt.messages[0].plain_text(), "Click in  to zoom");
}

#[test]
fn hmt_rejects_elements_that_do_not_tile() {
    let map = synth_map(vec![
        tag(b"scnr", "levels\\synth\\synth", |_| scenario()),
        tag(b"hmt ", "levels\\synth\\hud messages", |at| {
            let mut data = hmt_simple(&["one", "two"], at);
            // Point the second message at element 0 instead of 1.
            let second = data.len() - 0x40;
            data[second + 0x22..second + 0x24].copy_from_slice(&0u16.to_le_bytes());
            data
        }),
    ]);
    let t = find(&map, b"hmt ").clone();
    assert!(Hmt::read(&map, &t).is_err());
}

#[test]
fn hmt_rejects_unknown_element_types() {
    let map = synth_map(vec![
        tag(b"scnr", "levels\\synth\\synth", |_| scenario()),
        tag(b"hmt ", "levels\\synth\\hud messages", |at| {
            hmt_raw(&["abc"], &[(2, 4)], &[("x", 0, 1)], at)
        }),
    ]);
    let t = find(&map, b"hmt ").clone();
    assert!(Hmt::read(&map, &t).is_err());
}

#[test]
fn hmt_rejects_text_that_overshoots_the_blob() {
    let map = synth_map(vec![
        tag(b"scnr", "levels\\synth\\synth", |_| scenario()),
        tag(b"hmt ", "levels\\synth\\hud messages", |at| {
            hmt_raw(&["abc"], &[(0, 5)], &[("x", 0, 1)], at)
        }),
    ]);
    let t = find(&map, b"hmt ").clone();
    assert!(Hmt::read(&map, &t).is_err());
}

/// A scenario whose text fields name the given tags (0 leaves the field
/// null).
fn scnr_with(help: u32, hud: u32) -> Vec<u8> {
    let mut s = scenario();
    if help != 0 {
        put(&mut s, 0x584, u32::from_be_bytes(*b"ustr"));
        put(&mut s, 0x584 + 0xc, help);
    }
    if hud != 0 {
        put(&mut s, 0x594, u32::from_be_bytes(*b"hmt "));
        put(&mut s, 0x594 + 0xc, hud);
    }
    s
}

#[test]
fn scenario_text_resolves_its_references() {
    let map = synth_map(vec![
        tag(b"scnr", "levels\\synth\\synth", |_| {
            scnr_with(SCNR_ID + 1, SCNR_ID + 2)
        }),
        tag(b"ustr", "levels\\synth\\help", |at| ustr_tag(&["help"], at)),
        tag(b"hmt ", "levels\\synth\\hud messages", |at| {
            hmt_simple(&["m"], at)
        }),
    ]);
    let text = scenario_text(&map).unwrap();
    assert_eq!(text.object_names, None);
    assert_eq!(text.help_text.expect("help ref").id, H1TagId(SCNR_ID + 1));
    assert_eq!(text.hud_messages.expect("hud ref").id, H1TagId(SCNR_ID + 2));

    // A help-text reference naming an hmt tag is refused.
    let map = synth_map(vec![
        tag(b"scnr", "levels\\synth\\synth", |_| {
            scnr_with(SCNR_ID + 1, 0)
        }),
        tag(b"hmt ", "levels\\synth\\hud messages", |at| {
            hmt_simple(&["m"], at)
        }),
    ]);
    assert!(scenario_text(&map).is_err());
}

// ---------------------------------------------------------------------------
// Converting, and reading the conversion back through Halo 2's decoders.

struct BuiltText {
    bytes: Vec<u8>,
    unic: Vec<TagId>,
}

/// Converts `lists` (tag path, strings) into a built Halo 2 map: a matg
/// with the locale index and blob as raw resources, one unic per list.
fn build_text_map(lists: &[(&str, Vec<&str>)]) -> BuiltText {
    let mut set = TagSet::new(CacheType::Campaign, "synth", "levels\\synth\\synth");
    for g in [b"matg", b"scnr", b"unic"] {
        set.add_group(FourCC(*g), None, None);
    }
    set.strings = vec![Some(String::new())];
    let matg = set
        .add_tag(
            FourCC(*b"matg"),
            "globals\\globals",
            TagPayload::Built(Block::zeroed(0x400)),
        )
        .unwrap();
    set.scenario = set
        .add_tag(
            FourCC(*b"scnr"),
            "levels\\synth\\synth",
            TagPayload::Built(Block::zeroed(0x3e0)),
        )
        .unwrap();
    set.globals = matg;

    let mut locales = Locales::new();
    let mut unic = Vec::new();
    for (path, strings) in lists {
        let ustr = Ustr {
            strings: strings.iter().map(|s| s.to_string()).collect(),
        };
        let (converted, _) = crate::text::convert::add_ustr(&mut locales, &mut set, path, &ustr).unwrap();
        unic.push(
            converted
                .install(&mut set, &format!("unic\\{path}"))
                .unwrap(),
        );
    }
    let index = set.add_raw(locales.index(), 4);
    let blob = set.add_raw(locales.blob().to_vec(), 4);

    // Pass 1 learns the raw resources' file offsets; the matg descriptor
    // holds them as plain values, so they go in and the map is built again.
    let (_, first) = set.build().unwrap();
    let mut matg_block = Block::zeroed(0x400);
    locales.patch_matg(&mut matg_block, first.raw[index.0], first.raw[blob.0]);
    set.tag_mut(matg).unwrap().payload = TagPayload::Built(matg_block);
    let (bytes, second) = set.build().unwrap();
    assert_eq!(
        first.raw, second.raw,
        "patching the matg must not move the raws"
    );
    BuiltText { bytes, unic }
}

/// The packed string ID for `name`, from the built map's name table.
fn key_of(map: &Map<Cursor<Vec<u8>>>, name: &str) -> u32 {
    let index = map
        .strings()
        .iter()
        .position(|s| s.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("string id {name:?} is in the name table"));
    string_id(index, name).unwrap()
}

#[test]
fn converted_strings_read_back_identically() {
    let lists = [
        (
            "levels\\synth\\strings",
            vec!["Flawless Cowboy", "", "» Unicode, too"],
        ),
        ("levels\\synth\\more", vec!["a", "line one\r\nline two"]),
    ];
    let built = build_text_map(&lists);
    let mut map = Map::from_reader(Cursor::new(built.bytes.clone())).unwrap();
    let localization = tags::Localization::read(&mut map).unwrap();

    let mut checked = 0;
    for (i, (path, strings)) in lists.iter().enumerate() {
        let unic = localization.unic(&mut map, built.unic[i]).unwrap();
        for (j, want) in strings.iter().enumerate() {
            let got = localization
                .text_in(
                    &unic,
                    tags::StringId(key_of(&map, &format!("{path}\\{j}"))),
                    tags::Language::English,
                )
                .unwrap()
                .unwrap_or_else(|| panic!("string {path}\\{j} resolves"));
            assert_eq!(&got, want, "string {path}\\{j}");
            checked += 1;
        }
    }
    assert_eq!(checked, 5);
}

#[test]
fn two_unic_tags_keep_their_own_rows() {
    let built = build_text_map(&[
        ("levels\\a\\strings", vec!["one", "two"]),
        ("levels\\b\\strings", vec!["three", "four"]),
    ]);
    let mut map = Map::from_reader(Cursor::new(built.bytes.clone())).unwrap();
    let localization = tags::Localization::read(&mut map).unwrap();
    let first = localization.unic(&mut map, built.unic[0]).unwrap();
    let second = localization.unic(&mut map, built.unic[1]).unwrap();
    let text = |u: &tags::Unic, path: &str, i: usize| {
        localization
            .text_in(
                u,
                tags::StringId(key_of(&map, &format!("{path}\\{i}"))),
                tags::Language::English,
            )
            .unwrap()
    };
    // Rows do not leak across ranges, in either direction.
    assert_eq!(
        text(&first, "levels\\a\\strings", 0).as_deref(),
        Some("one")
    );
    assert_eq!(text(&first, "levels\\b\\strings", 0), None);
    assert_eq!(
        text(&second, "levels\\b\\strings", 1).as_deref(),
        Some("four")
    );
    assert_eq!(text(&second, "levels\\a\\strings", 1), None);
}

// ---------------------------------------------------------------------------
// The owner's disc. Run with `cargo test -p h1text -- --ignored`.

fn real_disc() -> Option<xiso::Xiso<std::io::BufReader<std::fs::File>>> {
    // The default reaches the main checkout's disc from a worktree.
    let path = std::env::var("H1_ISO").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../../../disc/halo1.iso").to_string()
    });
    let f = std::fs::File::open(&path)
        .map_err(|e| eprintln!("{path}: {e}"))
        .ok()?;
    Some(xiso::Xiso::open(std::io::BufReader::new(f)).expect("an XDVDFS image"))
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn real_disc_every_string_list_decodes() {
    let mut iso = real_disc().expect("set H1_ISO to the Halo 1 disc");
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let mut total_ustr = 0;
    let mut total_hmt = 0;
    let mut total_strings = 0;
    let mut total_messages = 0;
    let mut offsets_matching = 0;
    let mut offsets_off = 0;
    for entry in disc.maps.clone() {
        let name = h1_map::disc::map_stem(&entry);
        let bytes = iso.read(&entry).unwrap();
        let map = H1Map::from_reader(Cursor::new(&bytes)).unwrap();
        let mut ustr_count = 0;
        let mut hmt_count = 0;
        let mut strings = 0;
        let mut messages = 0;
        let mut glyphs = 0;
        for t in map.tags() {
            match t.group {
                g if g == Group::new(b"ustr") => {
                    ustr_count += 1;
                    let ustr = Ustr::read(&map, t).expect("ustr decodes");
                    // The element offset field is the unpadded cumulative
                    // size of the earlier strings from the tag start;
                    // multiplayer and ui maps dword-pad the strings, so the
                    // address leads it there (campaign maps pad nothing, and
                    // it matches). Counted, not asserted: the reader uses the
                    // addresses.
                    let data = map.tag_data(t).unwrap();
                    let block = h1_map::Block::read(data, 0).unwrap();
                    for e in map
                        .block(block, crate::text::h1::DATA_REF)
                        .unwrap()
                        .as_chunks::<{ crate::text::h1::DATA_REF }>()
                        .0
                    {
                        let address = u32::from_le_bytes(e[12..16].try_into().unwrap());
                        let off = u32::from_le_bytes(e[8..12].try_into().unwrap());
                        if address.wrapping_sub(t.data_address) == off {
                            offsets_matching += 1;
                        } else {
                            offsets_off += 1;
                        }
                    }
                    strings += ustr.strings.len();
                }
                g if g == Group::new(b"hmt ") => {
                    hmt_count += 1;
                    let hmt = Hmt::read(&map, t).expect("hmt decodes");
                    for m in &hmt.messages {
                        assert!(!m.name.is_empty(), "{name}: message name");
                        glyphs += m
                            .parts
                            .iter()
                            .filter(|p| matches!(p, MessagePart::Glyph(_)))
                            .count();
                    }
                    messages += hmt.messages.len();
                }
                _ => {}
            }
        }
        // The scenario's text fields are where every campaign map has them.
        let text = scenario_text(&map).expect("scenario text fields");
        for (field, group, r) in [
            ("object names", b"ustr", &text.object_names),
            ("help text", b"ustr", &text.help_text),
            ("hud messages", b"hmt ", &text.hud_messages),
        ] {
            if let Some(r) = r {
                let target = map.tag(r.id).unwrap();
                assert_eq!(target.group, Group::new(group), "{name}: {field}");
            }
        }
        if map.header().cache_type == h1_map::CacheType::Campaign {
            assert!(text.hud_messages.is_some(), "{name}: hud messages");
            assert!(text.help_text.is_some(), "{name}: help text");
        }
        total_ustr += ustr_count;
        total_hmt += hmt_count;
        total_strings += strings;
        total_messages += messages;
        eprintln!(
            "{name:<4} ustr {ustr_count:>3} ({strings:>4} strings)  hmt {hmt_count} ({messages:>3} messages, {glyphs} glyphs)"
        );
    }
    eprintln!(
        "total: {total_ustr} ustr ({total_strings} strings), {total_hmt} hmt ({total_messages} messages); element offsets: {offsets_matching} tag-relative, {offsets_off} off"
    );
    assert!(total_ustr > 0 && total_hmt > 0);
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn real_disc_a30_converts_and_reads_back_through_halo_2() {
    let mut iso = real_disc().expect("set H1_ISO to the Halo 1 disc");
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let entry = disc.map("a30").expect("a30 on the disc");
    let bytes = iso.read(entry).unwrap();
    let map = H1Map::from_reader(Cursor::new(&bytes)).unwrap();

    let mut set = TagSet::new(CacheType::Campaign, "a30", "levels\\a30\\a30");
    for g in [b"matg", b"scnr", b"unic"] {
        set.add_group(FourCC(*g), None, None);
    }
    set.strings = vec![Some(String::new())];
    let matg = set
        .add_tag(
            FourCC(*b"matg"),
            "globals\\globals",
            TagPayload::Built(Block::zeroed(0x400)),
        )
        .unwrap();
    set.scenario = set
        .add_tag(
            FourCC(*b"scnr"),
            "levels\\a30\\a30",
            TagPayload::Built(Block::zeroed(0x3e0)),
        )
        .unwrap();
    set.globals = matg;

    let mut locales = Locales::new();
    let mut rows: Vec<(TagId, Vec<(u32, String)>)> = Vec::new();
    for t in map.tags() {
        let (texts, ids) = match t.group {
            g if g == Group::new(b"ustr") => {
                let ustr = Ustr::read(&map, t).unwrap();
                let ids = {
                    let (converted, ids) = crate::text::convert::add_ustr(&mut locales, &mut set, &t.name, &ustr).unwrap();
                    let id = converted
                        .install(&mut set, &format!("unic\\{}", t.name))
                        .unwrap();
                    rows.push((id, Vec::new()));
                    ids
                };
                (ustr.strings, ids)
            }
            g if g == Group::new(b"hmt ") => {
                let hmt = Hmt::read(&map, t).unwrap();
                let ids = {
                    let (converted, ids) = crate::text::convert::add_hmt(&mut locales, &mut set, &t.name, &hmt).unwrap();
                    let id = converted
                        .install(&mut set, &format!("unic\\{}", t.name))
                        .unwrap();
                    rows.push((id, Vec::new()));
                    ids
                };
                (hmt.messages.iter().map(|m| m.plain_text()).collect(), ids)
            }
            _ => continue,
        };
        let slot = rows.last_mut().expect("just pushed");
        slot.1 = ids.iter().map(|k| k.0).zip(texts).collect();
    }
    assert!(rows.len() > 1, "a30 has string lists");
    eprintln!("a30: {} unic tags, {} rows", rows.len(), locales.len());

    let index = set.add_raw(locales.index(), 4);
    let blob = set.add_raw(locales.blob().to_vec(), 4);
    let (_, first) = set.build().unwrap();
    let mut matg_block = Block::zeroed(0x400);
    locales.patch_matg(&mut matg_block, first.raw[index.0], first.raw[blob.0]);
    set.tag_mut(matg).unwrap().payload = TagPayload::Built(matg_block);
    let (built, second) = set.build().unwrap();
    assert_eq!(first.raw, second.raw);

    let mut h2 = Map::from_reader(Cursor::new(built)).unwrap();
    let localization = tags::Localization::read(&mut h2).unwrap();
    let mut checked = 0;
    for (id, list) in &rows {
        let unic = localization.unic(&mut h2, *id).unwrap();
        for (key, text) in list {
            let got = localization
                .text_in(&unic, tags::StringId(*key), tags::Language::English)
                .unwrap()
                .unwrap_or_else(|| panic!("row {key:#x} resolves"));
            assert_eq!(&got, text, "row {key:#x}");
            checked += 1;
        }
    }
    eprintln!("a30: {checked} strings read back identical");
    assert!(checked > 100);
}

#[test]
fn an_extended_table_keeps_the_base_rows_first() {
    let mut set = TagSet::new(CacheType::Campaign, "synth", "levels\\synth\\synth");
    set.strings = vec![Some(String::new())];
    // A base table of two rows: "one", "two".
    let mut index = Vec::new();
    for (key, at) in [(0x0100_0001u32, 0u32), (0x0100_0002, 4)] {
        index.extend_from_slice(&key.to_le_bytes());
        index.extend_from_slice(&at.to_le_bytes());
    }
    let blob = b"one\0two\0".to_vec();
    let mut locales = Locales::extending(&index, blob.clone()).unwrap();
    assert_eq!(locales.len(), 2);
    let ustr = Ustr {
        strings: vec!["three".into()],
    };
    let (unic, ids) = crate::text::convert::add_ustr(&mut locales, &mut set, "h1\\list", &ustr).unwrap();
    // The base rows and blob are untouched; the new row follows them, and
    // the unic's English range starts after the base rows.
    assert_eq!(&locales.index()[..16], &index[..]);
    assert_eq!(&locales.index()[16..20], &ids[0].0.to_le_bytes());
    assert_eq!(&locales.index()[20..24], &8u32.to_le_bytes());
    assert_eq!(locales.blob(), b"one\0two\0three\0");
    assert_eq!(&unic.root.bytes[0x10..0x14], &[2, 0, 1, 0]);
    // Malformed tables are refused.
    assert!(Locales::extending(&index[..12], blob.clone()).is_err());
    assert!(Locales::extending(&index, b"x\0".to_vec()).is_err());
}

/// A campaign level with an object-name list (`help`), HUD messages
/// (`mission`, a glyph in `hint`) and HUD globals.
fn mission_level() -> H1Map {
    synth_map(vec![
        tag(b"scnr", "levels\\synthetic", |_| {
            let mut bytes = scnr_with(SCNR_ID + 1, SCNR_ID + 2);
            put(&mut bytes, 0x574, u32::from_be_bytes(*b"ustr"));
            put(&mut bytes, 0x580, SCNR_ID + 1);
            bytes
        }),
        tag(b"ustr", "help", |at| ustr_tag(&["Walk slowly with %move"], at)),
        tag(b"hmt ", "mission", |at| {
            hmt_raw(
                &["Try ", " next", "Reach the door"],
                &[(0, 5), (1, 26), (0, 6), (0, 15)],
                &[("hint", 0, 3), ("objective", 3, 1)],
                at,
            )
        }),
        tag(b"hudg", "globals", |_| vec![0; 0xe8]),
    ])
}

#[test]
fn mission_hud_rebuild_links_text_and_extends_pinned_locales() {
    use crate::text::hud::{GROUP, MARKER, MARKER_AT, SCENARIO_HMT};
    use crate::text::scenario::{LevelText, unicode_path};

    let h1 = mission_level();
    let base = build_text_map(&[("base", vec!["Already here"])]);
    let mut map = Map::from_reader(Cursor::new(base.bytes)).unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    let mut locales = Locales::from_map(&mut map).unwrap();
    assert_eq!(locales.len(), 1);

    let level = LevelText::install(&h1, &mut set, &mut locales).unwrap();
    assert_eq!(level.message_index("OBJECTIVE"), Some(1));
    assert_eq!(level.message_index("missing"), None);
    let mut scenario = Block::zeroed(0x3e0);
    level.write(&mut scenario);
    set.tag_mut(set.scenario).unwrap().payload = TagPayload::Built(scenario);
    locales.install_pinned(&mut set).unwrap();
    let (bytes, _) = set.build().unwrap();
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();

    let root = map.read_tag_bytes(set.scenario).unwrap();
    let word = |bytes: &[u8], at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!(word(&root, SCENARIO_HMT as usize), GROUP.as_u32());
    let hud = TagId(word(&root, SCENARIO_HMT as usize + 4));
    let bytes = map.read_tag_bytes(hud).unwrap();
    assert_eq!(word(&bytes, MARKER_AT as usize), MARKER);
    assert_eq!(word(&bytes, 8), 6);
    assert_eq!(word(&bytes, 0x10), 3);
    assert_eq!(word(&bytes, crate::text::hud::SCENARIO_HELP as usize), 0x0001_0002);
    let messages = map.file_offset(word(&bytes, 0x14), 0x80).unwrap();
    let entries = map.read_file_range(messages, 0x80).unwrap();
    assert_eq!(&entries[0x60..0x65], &[11, 0, 3, 0, 1]);

    let localization = tags::Localization::read(&mut map).unwrap();
    let english = localization.table(tags::Language::English);
    assert_eq!(english.bytes(0), Some("Already here".as_bytes()));
    let name = unicode_path("mission");
    let tag = map
        .tag(map::TagQuery::NameInGroup(&name, FourCC(*b"unic")))
        .unwrap()
        .id;
    let unic = localization.unic(&mut map, tag).unwrap();
    let key = tags::StringId(key_of(&map, "mission\\hint"));
    assert_eq!(
        localization
            .text_in(&unic, key, tags::Language::English)
            .unwrap()
            .as_deref(),
        Some("Try \u{e451} next"),
    );
}

/// Every `unic` a campaign level's text installs (`h1\<path>`) keeps its
/// rows as the payload its stored tag carries: a build from the store
/// (`level_sandbox::settle`) mints them again, so the rows are the level's
/// own, in source order (the HUD message index the scripts use), and read
/// back as the level's map has them.
#[test]
fn a_campaign_levels_text_unics_carry_their_rows() {
    use crate::text::scenario::{LevelText, unicode_path};
    use crate::text::store::{place, rows_of};

    let h1 = mission_level();
    let base = build_text_map(&[("base", vec!["Already here"])]);
    let mut map = Map::from_reader(Cursor::new(base.bytes)).unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    let mut locales = Locales::from_map(&mut map).unwrap();
    let level = LevelText::install(&h1, &mut set, &mut locales).unwrap();

    let payloads: Vec<(String, Vec<(String, String)>)> = level
        .unic_payloads()
        .map(|(path, bytes)| (path.to_owned(), rows_of(&bytes).expect("a rows payload")))
        .collect();
    // Every `h1\` unic the level made has one.
    let unics: Vec<&str> = set
        .slots
        .iter()
        .filter(|s| s.tag.as_ref().is_some_and(|t| t.group == FourCC(*b"unic")))
        .filter_map(|s| s.name.as_deref())
        .filter(|n| n.starts_with("h1\\"))
        .collect();
    let paths: Vec<&str> = payloads.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(paths, unics);
    assert_eq!(paths, [unicode_path("help"), unicode_path("mission")]);

    assert_eq!(
        payloads[0].1,
        [("help\\0".to_owned(), "Walk slowly with %move".to_owned())]
    );
    // HUD messages keep the source order the scripts index by, and their
    // controller substitutions.
    let mission = &payloads[1].1;
    let names: Vec<&str> = mission.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["mission\\hint", "mission\\objective"]);
    assert_eq!(level.message_index("objective"), Some(1));
    assert_eq!(mission[0].1, "Try \u{e451} next");

    // Each payload placed into a build's table reads back as the level's
    // own map has it.
    locales.install_pinned(&mut set).unwrap();
    let mut scenario = Block::zeroed(0x3e0);
    level.write(&mut scenario);
    set.tag_mut(set.scenario).unwrap().payload = TagPayload::Built(scenario);
    let (bytes, _) = set.build().unwrap();
    let mut built = Map::from_reader(Cursor::new(bytes)).unwrap();
    let localization = tags::Localization::read(&mut built).unwrap();
    let mut again = Locales::new();
    for (path, rows) in &payloads {
        let id = built
            .tag(map::TagQuery::NameInGroup(path, FourCC(*b"unic")))
            .unwrap()
            .id;
        let unic = localization.unic(&mut built, id).unwrap();
        for (name, text) in rows {
            let key = tags::StringId(key_of(&built, name));
            assert_eq!(
                localization
                    .text_in(&unic, key, tags::Language::English)
                    .unwrap()
                    .as_deref(),
                Some(text.as_str()),
                "{path}: {name}"
            );
        }
        let mut block = Block::zeroed(crate::text::convert::UNIC_SIZE);
        place(rows, &mut again, &mut set, &mut block).unwrap();
    }
    assert_eq!(again.len(), payloads.iter().map(|(_, r)| r.len()).sum::<usize>());
}

/// Every `ustr` and `hmt ` of the owner's Custom Edition maps (`$H1_CE_DIR`),
/// stored in `loc.map`, reads: lists have strings, and the messages have text
/// or glyphs. `font` tags have no reader here; they only resolve.
#[test]
#[ignore = "needs the Custom Edition maps in $H1_CE_DIR"]
fn custom_edition_text_reads_from_loc_map() {
    let dir = std::env::var_os("H1_CE_DIR").expect("H1_CE_DIR names the Custom Edition maps");
    let dir = std::path::Path::new(&dir);
    for name in ["dangercanyon.map", "timberland.map"] {
        let map = H1Map::open(dir.join(name)).unwrap();
        let (mut lists, mut strings, mut hmts, mut parts, mut fonts) = (0, 0, 0, 0, 0);
        for tag in map.tags() {
            match tag.group.to_string().as_str() {
                "ustr" => {
                    let u = Ustr::read(&map, tag).unwrap_or_else(|e| panic!("{}: {e}", tag.name));
                    assert!(!u.strings.is_empty(), "{}", tag.name);
                    assert!(u.strings.iter().any(|s| !s.is_empty()), "{}", tag.name);
                    lists += 1;
                    strings += u.strings.len();
                }
                "hmt " => {
                    let h = Hmt::read(&map, tag).unwrap_or_else(|e| panic!("{}: {e}", tag.name));
                    assert!(!h.messages.is_empty(), "{}", tag.name);
                    assert!(h.messages.iter().all(|m| !m.parts.is_empty()), "{}", tag.name);
                    hmts += 1;
                    parts += h.messages.iter().map(|m| m.parts.len()).sum::<usize>();
                }
                "font" => {
                    assert!(!map.tag_data(tag).unwrap().is_empty(), "{}", tag.name);
                    fonts += 1;
                }
                _ => {}
            }
        }
        assert!(lists > 0 && strings > 0 && hmts > 0 && parts > 0, "{name}");
        eprintln!("{name}: {lists} ustr ({strings} strings), {hmts} hmt ({parts} parts), {fonts} font");
    }
}

// ---------------------------------------------------------------------------
// Weapon glyphs in the pickup rows.

/// An invented weapon model at address `at`: a body and a stock as two
/// parts (vertices and triangles in the tag, as source tags have them), one
/// node, and the muzzle and hand markers.
fn weapon_model(at: u32) -> Vec<u8> {
    fn alloc(b: &mut Vec<u8>, at: u32, bytes: &[u8]) -> u32 {
        while !b.len().is_multiple_of(4) {
            b.push(0);
        }
        let a = at + b.len() as u32;
        b.extend(bytes);
        a
    }
    fn blk(b: &mut [u8], field: usize, count: usize, address: u32) {
        put(b, field, count as u32);
        put(b, field + 4, address);
    }
    fn putf(b: &mut [u8], at: usize, v: &[f32]) {
        for (i, x) in v.iter().enumerate() {
            put(b, at + 4 * i, x.to_bits());
        }
    }
    let mut b = vec![0u8; crate::models::h1::MODE_HEADER];
    let mut node = vec![0u8; 0x9c];
    node[..4].copy_from_slice(b"root");
    for o in [0x20, 0x22, 0x24] {
        node[o..o + 2].copy_from_slice(&(-1i16).to_le_bytes());
    }
    putf(&mut node, 0x34, &[0.0, 0.0, 0.0, 1.0]);
    let nodes = alloc(&mut b, at, &node);
    let mut markers = vec![0u8; 2 * 0x40];
    for (i, (name, pos)) in [("primary trigger", [0.3f32, 0.0, 0.05]), ("left hand marine", [0.1, 0.0, -0.02])]
        .into_iter()
        .enumerate()
    {
        let mut inst = vec![0u8; 0x20];
        putf(&mut inst, 4, &pos);
        putf(&mut inst, 0x10, &[0.0, 0.0, 0.0, 1.0]);
        let inst = alloc(&mut b, at, &inst);
        markers[i * 0x40..i * 0x40 + name.len()].copy_from_slice(name.as_bytes());
        blk(&mut markers[i * 0x40..], 0x34, 1, inst);
    }
    let markers = alloc(&mut b, at, &markers);
    let mut perm = vec![0u8; 0x58];
    perm[..6].copy_from_slice(b"__base");
    for i in 0..5 {
        perm[0x40 + 2 * i..0x42 + 2 * i].copy_from_slice(&0i16.to_le_bytes());
    }
    let perm = alloc(&mut b, at, &perm);
    let mut region = vec![0u8; 0x4c];
    region[..4].copy_from_slice(b"body");
    blk(&mut region, 0x40, 1, perm);
    let region = alloc(&mut b, at, &region);
    let vertex = |p: [f32; 3]| {
        let mut v = vec![0u8; 0x20];
        putf(&mut v, 0, &p);
        for o in [0xc, 0x10, 0x14] {
            put(&mut v, o, 0x7fc0_0000);
        }
        v[0x1c] = 0;
        v[0x1d] = 0xfd;
        v[0x1e..0x20].copy_from_slice(&32767i16.to_le_bytes());
        v
    };
    let mut parts = vec![0u8; 2 * 0x68];
    for (k, (x, z, depth)) in [((0.0f32, 0.3f32), (0.0f32, 0.1f32), 0.0f32), ((0.0, 0.08), (-0.1, 0.0), 0.02)]
        .into_iter()
        .enumerate()
    {
        let verts = [
            vertex([x.0, depth, z.0]),
            vertex([x.1, depth, z.0]),
            vertex([x.0, depth, z.1]),
            vertex([x.1, depth, z.1]),
        ]
        .concat();
        let verts = alloc(&mut b, at, &verts);
        let mut rows = Vec::new();
        for t in [[0u16, 1, 2], [3, 0xffff, 0xffff]] {
            rows.extend(t.iter().flat_map(|i| i.to_le_bytes()));
        }
        let rows = alloc(&mut b, at, &rows);
        let p = &mut parts[k * 0x68..(k + 1) * 0x68];
        p[4..6].copy_from_slice(&(-1i16).to_le_bytes());
        p[0xa..0xc].copy_from_slice(&(-1i16).to_le_bytes());
        blk(p, 0x2c, 4, verts);
        blk(p, 0x38, 2, rows);
    }
    let parts = alloc(&mut b, at, &parts);
    let mut geo = vec![0u8; 0x30];
    blk(&mut geo, 0x24, 2, parts);
    let geo = alloc(&mut b, at, &geo);
    blk(&mut b, 0xac, 2, markers);
    blk(&mut b, 0xb8, 1, nodes);
    blk(&mut b, 0xc4, 1, region);
    blk(&mut b, 0xd0, 1, geo);
    b
}

/// The assault rifle's pickup argument names its glyph's code unit, and a
/// font patched with that glyph draws the row's last character as it.
/// A weapon whose model is not there keeps the plain row.
#[test]
fn a_weapons_prompt_row_resolves_to_its_glyph() {
    use crate::glyphs::{self, Set};
    use crate::text::events::{self, Scope};
    use h1_tags::weapons;

    let map = synth_map(vec![
        tag(b"scnr", "fixture", |_| scenario()),
        tag(b"hudg", "globals", |_| {
            let mut bytes = vec![0; 0x100];
            put(&mut bytes, 0xa0, SCNR_ID + 3);
            put(&mut bytes, 0xb0, u32::MAX);
            put(&mut bytes, 0xc0, u32::MAX);
            put(&mut bytes, 0xfc, SCNR_ID + 2);
            bytes
        }),
        tag(b"hmt ", "messages", |at| {
            hmt_raw(
                &[],
                &[(1, 18), (1, 32), (1, 24), (1, 18), (1, 32), (1, 33)],
                &[
                    ("pickup", 0, 2),
                    ("swap_weapon", 2, 1),
                    ("remind_to_switch_weapons", 3, 1),
                    ("swap_powerup", 4, 2),
                ],
                at,
            )
        }),
        tag(b"ustr", "items", |at| {
            ustr_tag(&["unused", "Picked up a rifle", "Picked up a pistol"], at)
        }),
        tag(b"mode", "weapons\\assault rifle\\assault rifle", weapon_model),
        tag(b"weap", "weapons\\assault rifle\\assault rifle", |_| {
            let mut bytes = vec![0; 0x490];
            put(&mut bytes, 0x28 + 12, SCNR_ID + 4);
            put(&mut bytes, 0x180, 1);
            bytes
        }),
        // No model: no glyph to draw.
        tag(b"weap", "weapons\\pistol\\pistol", |_| {
            let mut bytes = vec![0; 0x490];
            put(&mut bytes, 0x28 + 12, u32::MAX);
            put(&mut bytes, 0x180, 2);
            bytes
        }),
    ]);
    let rifle = weapons::slot_of_tag(b"weap", "weapons\\assault rifle\\assault rifle").unwrap();
    assert_eq!(glyphs::drawable(&map, b"weap", "weapons\\assault rifle\\assault rifle"), Some(rifle));
    assert_eq!(glyphs::drawable(&map, b"weap", "weapons\\pistol\\pistol"), None);

    let events = events::read(&map, Scope::Multiplayer { weapons: true }).unwrap();
    let glyph = char::from_u32(u32::from(weapons::unit(rifle))).unwrap();
    let rows: Vec<String> = events.entries.iter().map(|m| m.plain_text()).collect();
    assert!(rows.contains(&format!("rifle {glyph}")), "{rows:?}");
    assert!(rows.contains(&"pistol".to_string()), "{rows:?}");
    assert!(
        !rows.iter().any(|r| r.contains("pistol") && r.chars().any(|c| ('\u{e700}'..'\u{e800}').contains(&c))),
        "{rows:?}"
    );

    // The glyph the import draws, in a font the `glyphs` kit patched.
    let mut set = Set::new();
    let drawn = glyphs::add_to(&mut set, &map);
    // The pistol has no model: named, not skipped.
    let pistol = drawn.iter().find(|d| d.slot != rifle).unwrap();
    assert!(matches!(pistol.result, Err(glyphs::Error::NoModel(_))));
    drawn.iter().find(|d| d.slot == rifle).unwrap().result.as_ref().unwrap();
    let g = set.get(rifle).unwrap().clone();
    assert!(g.is_retail_shaped());
    let mut blank = vec![0; font::RECORDS_OFFSET + font::RECORD_LEN];
    let mut at = |o: usize, n: u32| blank[o..o + 4].copy_from_slice(&n.to_le_bytes());
    at(font::HEADER_OFFSET, font::MAGIC);
    at(font::HEADER_OFFSET + 4, 18);
    at(font::HEADER_OFFSET + 0xc, 1);
    let patched = set.patch(&blank).unwrap();
    let f = font::Font::parse(&patched).unwrap();
    let row: Vec<u16> = format!("rifle {glyph}").encode_utf16().collect();
    let last = *font::layout(&f, &row).unwrap().glyphs.last().unwrap();
    assert_eq!(last.index, f.glyph_index(weapons::unit(rifle)));
    assert_eq!((last.width, last.height), (g.width, g.height));
}
