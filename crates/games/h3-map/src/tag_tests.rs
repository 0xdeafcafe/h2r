//! Tests on invented tag memory, then the typed groups of the owner's disc.

use crate::def::{self, Kind};
use crate::tag::{Segment, TagMemory, Value, read_root};
use crate::tests::image;
use crate::{Error, FourCc, TagId, disc};

fn fourcc(s: &str) -> FourCc {
    FourCc::new(s).unwrap()
}

/// The groups slices 2 and 9 define, the camera's exposure, and slice 13's
/// HUD, weapons, equipment, projectiles, damage effects, animation graphs,
/// vehicles and effects, the water material, Valhalla's foliage materials
/// and decal systems, the custom shaders (`rmcs`), the globals' materials, the
/// biped and AI layouts (`bipd`, `hlmt`, `char`, the globals' player blocks) and the devices
/// (`mach`, `ctrl`), the string lists (`unic`) and the plants (`dctr`).
const GROUPS: [&str; 63] = [
    "bitm", "sbsp", "sLdT", "scnr", "mode", "rmsh", "rmtr", "rmd ", "rmhg", "rmw ", "rmt2", "rmdf", "rmop", "pixl", "vtsh", "skya", "sddt",
    "coll", "phmo", "scen", "lsnd", "snd!", "ugh!", "snde", "cfxs", "chdt", "chgd", "weap", "eqip", "proj", "jpt!", "jmad",
    "vehi", "ssce", "rmfl", "rmcs", "decs", "ligh", "foot", "effe", "matg", "bipd", "hlmt", "char", "mach", "ctrl", "prt3", "lswd", "mffn", "crea", "flck", "beam", "cntl", "efsc", "drdf", "lens", "trak", "unic", "dctr", "mdlg", "cine", "cisc", "nclt",
];

/// Groups Guardian has no tag of.
const NOT_ON_GUARDIAN: [&str; 15] = ["cine", "cisc", "nclt", "mdlg", "char", "rmfl", "rmw ", "ssce", "rmcs", "mach", "ctrl", "lswd", "mffn", "drdf", "trak"];

struct Mem {
    base: u32,
    bytes: Vec<u8>,
}

impl TagMemory for Mem {
    fn read_addr(&mut self, addr: u32, len: usize) -> crate::Result<Vec<u8>> {
        let bounds = |what| Error::Bounds { what, offset: addr as u64, size: len as u64, limit: self.bytes.len() as u64 };
        let off = addr.checked_sub(self.base).ok_or_else(|| bounds("test memory"))? as usize;
        self.bytes.get(off..off + len).map(<[u8]>::to_vec).ok_or_else(|| bounds("test memory"))
    }
}

const BASE: u32 = 0x9000_0000;
const ELEMENTS_AT: u32 = BASE + 0x10;
const DATA_AT: u32 = ELEMENTS_AT + 2 * 0x48;

fn put(b: &mut [u8], o: usize, words: &[u32]) {
    for (i, w) in words.iter().enumerate() {
        b[o + 4 * i..o + 4 * i + 4].copy_from_slice(&w.to_be_bytes());
    }
}

/// An invented `rmop`: a root with a block of two parameters, the first with
/// five bytes of help text, the second with a tag reference.
fn rmop_memory() -> Mem {
    let mut bytes = vec![0u8; 0x10 + 2 * 0x48 + 5];
    put(&mut bytes, 0, &[2, ELEMENTS_AT, 0]);
    for e in 0..2usize {
        let at = 0x10 + e * 0x48;
        for i in 0..0x34 {
            bytes[at + i] = (i * 7 + e * 3) as u8;
        }
    }
    // First element: parameter_type 2 (real), help text.
    put(&mut bytes, 0x10 + 4, &[2]);
    put(&mut bytes, 0x10 + 0x34, &[5, 0, 0, DATA_AT, 0]);
    // Second element: a bitmap reference, no help text.
    put(&mut bytes, 0x10 + 0x48 + 0xc, &[u32::from_be_bytes(*b"bitm"), 0, 0, 0x0007_0012]);
    bytes[0x10 + 2 * 0x48..].copy_from_slice(b"hello");
    Mem { base: BASE, bytes }
}

fn read(mem: &mut Mem) -> crate::Result<crate::Tag> {
    read_root(mem, TagId::new(0, 1), BASE, def::group(fourcc("rmop")).unwrap())
}

#[test]
fn every_definition_parses_and_tiles() {
    assert_eq!(def::all().len(), GROUPS.len());
    for code in GROUPS {
        let g = def::group(fourcc(code)).unwrap_or_else(|| panic!("no definition for {code}"));
        assert!(g.root.size > 0 && !g.label.is_empty());
        let mut stack = vec![&g.root];
        while let Some(s) = stack.pop() {
            let mut at = 0;
            for f in &s.fields {
                assert_eq!(f.offset, at, "{code}/{}: gap before {}", s.name, f.name);
                assert!(f.size > 0, "{code}/{}: empty field {}", s.name, f.name);
                at += f.size;
                if let Kind::Block(e) = &f.kind {
                    assert_eq!(f.size, def::BLOCK_LEN);
                    stack.push(e);
                }
            }
            assert_eq!(at, s.size, "{code}/{} does not tile", s.name);
        }
    }
}

#[test]
fn definitions_name_what_the_design_needs() {
    let scnr = &def::group(fourcc("scnr")).unwrap().root;
    for name in [
        "structure_bsps",
        "skies",
        "zone_sets",
        "scenery",
        "scenery_palette",
        "player_starting_locations",
        "trigger_volumes",
        "weapons",
        "vehicles",
        "equipment",
    ] {
        assert!(scnr.index(name).is_some(), "scnr.{name}");
    }
    let sbsp = &def::group(fourcc("sbsp")).unwrap().root;
    for name in ["clusters", "materials", "instanced_geometry_instances", "render_geometry_meshes", "render_geometry_compression_info"] {
        assert!(sbsp.index(name).is_some(), "sbsp.{name}");
    }
}

#[test]
fn parse_refuses_bad_definitions() {
    let bad = |text: &str| def::parse(text).unwrap_err();
    assert!(bad("group zzzz 0x8 x\n  0x0 u32 a\n  0x2 u16 b\n").contains("overlaps"));
    assert!(bad("group zzzz 0x4 x\n  0x2 u32 a\n").contains("past the size"));
    assert!(bad("group zzzz 0x8 x\n  0x0 widget a\n").contains("unknown type"));
    assert!(bad("group zzzz 0x8 x\n  0x0 u32 a\n  0x4 u32 a\n").contains("duplicate"));
    assert!(bad("group zzzz 0x8 x\n   0x0 u32 a\n").contains("odd indent"));
    assert!(bad("group zzzz 0x10 x\n  0x0 block b 4\n    0x4 u32 a\n").contains("past the size"));
    assert!(bad("0x0 u32 a\n").contains("first line"));
}

#[test]
fn a_block_of_unknown_layout_reads_only_when_empty() {
    let g: &'static _ = Box::leak(Box::new(def::parse("group zzzz 0xc x\n  0x0 block b 0x0\n").unwrap()));
    let mut mem = Mem { base: BASE, bytes: vec![0; 12] };
    assert!(read_root(&mut mem, TagId::new(0, 1), BASE, g).unwrap().root.block("b").unwrap().is_empty());
    put(&mut mem.bytes, 0, &[1, BASE, 0]);
    assert!(matches!(read_root(&mut mem, TagId::new(0, 1), BASE, g), Err(Error::Invalid(_))));
}

#[test]
fn parse_fills_gaps_with_raw_spans() {
    let g = def::parse("group rmd_ 0x10 thing\n  0x4 u16 a\n  0xc enum8 e 0=zero 5=five\n").unwrap();
    assert_eq!(g.code, fourcc("rmd "));
    let names: Vec<_> = g.root.fields.iter().map(|f| (f.offset, f.size, f.name.as_str())).collect();
    assert_eq!(
        names,
        [(0, 4, "raw_0"), (4, 2, "a"), (6, 6, "raw_6"), (0xc, 1, "e"), (0xd, 3, "raw_d")]
    );
    assert_eq!(g.root.raw_bytes(), 13);
    assert_eq!(g.root.fields[3].kind, Kind::Enum(1, vec![(0, "zero".into()), (5, "five".into())]));
}

#[test]
fn reads_names_values_blocks_and_data() {
    let mut mem = rmop_memory();
    let tag = read(&mut mem).unwrap();
    let params = tag.root.block("parameters").unwrap();
    assert_eq!(params.len(), 2);
    assert_eq!(params[0].int("parameter_type"), Some(2));
    assert_eq!(params[0].enum_name("parameter_type"), Some("real"));
    assert_eq!(params[0].data("help_text").unwrap().data, b"hello");
    assert_eq!(params[1].data("help_text").unwrap().data, b"");
    let r = params[1].tag_ref("default_bitmap").unwrap();
    assert_eq!(r.group, fourcc("bitm"));
    assert_eq!(r.datum, TagId(0x0007_0012));
    assert_eq!(tag.root.count(), 3);
    assert!(tag.root.get("nope").is_none() && tag.root.int("parameters").is_none());
}

#[test]
fn a_tag_writes_back_to_the_bytes_it_was_read_from() {
    let mut mem = rmop_memory();
    let tag = read(&mut mem).unwrap();
    let segs = tag.segments().unwrap();
    let addrs: Vec<u32> = segs.iter().map(|s| s.addr).collect();
    assert_eq!(addrs, [BASE, ELEMENTS_AT, DATA_AT]);
    for Segment { addr, bytes } in &segs {
        assert_eq!(&mem.read_addr(*addr, bytes.len()).unwrap(), bytes, "segment at {addr:#x}");
    }
    assert_eq!(segs.iter().map(|s| s.bytes.len()).sum::<usize>(), 12 + 2 * 0x48 + 5);
    assert_eq!(tag.root_bytes().unwrap(), mem.read_addr(BASE, 12).unwrap());
}

#[test]
fn an_edit_changes_the_written_bytes() {
    let mut mem = rmop_memory();
    let mut tag = read(&mut mem).unwrap();
    let i = tag.root.def.index("parameters").unwrap();
    let Value::Block(b) = &mut tag.root.values[i] else { panic!() };
    let j = b.elements[0].def.index("default_real_value").unwrap();
    b.elements[0].values[j] = Value::Float(1.5);
    let segs = tag.segments().unwrap();
    let el = segs.iter().find(|s| s.addr == ELEMENTS_AT).unwrap();
    assert_eq!(el.bytes[0x1c..0x20], 1.5f32.to_be_bytes());
    // A value of the wrong type is refused rather than written.
    let Value::Block(b) = &mut tag.root.values[i] else { panic!() };
    b.elements[0].values[j] = Value::Int(1);
    assert!(matches!(tag.segments(), Err(Error::Invalid(_))));
}

#[test]
fn bad_pointers_are_errors() {
    // A block with elements and no address.
    let mut mem = rmop_memory();
    put(&mut mem.bytes, 0, &[2, 0, 0]);
    assert!(matches!(read(&mut mem), Err(Error::Invalid(_))));
    // A block past the end of tag memory.
    let mut mem = rmop_memory();
    put(&mut mem.bytes, 0, &[0x1000, ELEMENTS_AT, 0]);
    assert!(matches!(read(&mut mem), Err(Error::Bounds { .. })));
    // Data with a size and no address.
    let mut mem = rmop_memory();
    put(&mut mem.bytes, 0x10 + 0x34, &[5, 0, 0, 0, 0]);
    assert!(matches!(read(&mut mem), Err(Error::Invalid(_))));
    // A group with no definition.
    let mut m = crate::H3Map::open(std::io::Cursor::new(crate::testing::tag_map(&[], &[], &[]))).unwrap();
    let id = m.singleton(fourcc("zone")).unwrap();
    assert!(matches!(m.read_typed(id), Err(Error::Unsupported(_))));
}

// The owner's disc.

fn walk(s: &crate::tag::Struct, f: &mut impl FnMut(&crate::tag::Struct)) {
    f(s);
    for v in &s.values {
        if let Value::Block(b) = v {
            b.elements.iter().for_each(|e| walk(e, f));
        }
    }
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_every_typed_tag_of_guardian_reads_and_writes_back_to_its_bytes() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/guardian.map").unwrap();
    let (mut tags, mut structs, mut bytes) = (0usize, 0usize, 0usize);
    for code in GROUPS {
        let ids = m.tags_of_group(fourcc(code));
        assert!(!ids.is_empty() || NOT_ON_GUARDIAN.contains(&code), "guardian has no {code} tag");
        for id in ids {
            let name = m.tag_name(id).unwrap_or("?").to_owned();
            let tag = m.read_typed(id).unwrap_or_else(|e| panic!("{code} {name}: {e}"));
            let root_len = tag.def.root.size as usize;
            assert_eq!(tag.root_bytes().unwrap(), m.read_tag_addr(tag.addr, root_len).unwrap(), "{code} {name}: root");
            for seg in tag.segments().unwrap() {
                let want = m.read_tag_addr(seg.addr, seg.bytes.len()).unwrap();
                assert!(want == seg.bytes, "{code} {name}: segment at {:#x}+{:#x}", seg.addr, seg.bytes.len());
                bytes += seg.bytes.len();
            }
            walk(&tag.root, &mut |_| structs += 1);
            tags += 1;
        }
    }
    eprintln!("{tags} tags, {structs} structs, {bytes} bytes written back");
    assert!(tags > 2000 && structs > tags);
}

/// Riverworld's vehicles (warthog and its turrets, mongoose, ghost,
/// banshee, scorpion, wraith, the machine-gun turret) read through the
/// `vehi` definition and write back to their bytes.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_riverworld_vehicles_read_and_write_back_to_their_bytes() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/riverworld.map").unwrap();
    let ids = m.tags_of_group(fourcc("vehi"));
    let names: Vec<String> = ids.iter().map(|id| m.tag_name(*id).unwrap_or("?").to_owned()).collect();
    for want in ["warthog\\warthog", "mongoose\\mongoose", "ghost\\ghost", "banshee\\banshee", "scorpion\\scorpion"] {
        assert!(names.iter().any(|n| n.ends_with(want)), "riverworld has no {want}: {names:?}");
    }
    for (id, name) in ids.into_iter().zip(&names) {
        let tag = m.read_typed(id).unwrap_or_else(|e| panic!("{name}: {e}"));
        let root_len = tag.def.root.size as usize;
        assert_eq!(tag.root_bytes().unwrap(), m.read_tag_addr(tag.addr, root_len).unwrap(), "{name}: root");
        for seg in tag.segments().unwrap() {
            let want = m.read_tag_addr(seg.addr, seg.bytes.len()).unwrap();
            assert!(want == seg.bytes, "{name}: segment at {:#x}+{:#x}", seg.addr, seg.bytes.len());
        }
    }
}

/// Deadlock's and Zanzibar's machines and controls (Guardian has none) read
/// through the `mach` and `ctrl` definitions and write back to their bytes;
/// the fields the device system reads hold the values the research note
/// records (`docs/engine/sim-objects/notes/2026-12-06-device-system-research.md`).
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_deadlock_and_zanzibar_devices_read_and_write_back_to_their_bytes() {
    let (mut machines, mut controls) = (0, 0);
    for map in ["deadlock", "zanzibar"] {
        let Some(img) = image() else { return };
        let mut m = disc::open_map(img, &format!("maps/{map}.map")).unwrap();
        for code in ["mach", "ctrl"] {
            for id in m.tags_of_group(fourcc(code)) {
                let name = m.tag_name(id).unwrap_or("?").to_owned();
                let tag = m.read_typed(id).unwrap_or_else(|e| panic!("{map} {name}: {e}"));
                let root_len = tag.def.root.size as usize;
                assert_eq!(tag.root_bytes().unwrap(), m.read_tag_addr(tag.addr, root_len).unwrap(), "{name}: root");
                let want = if code == "mach" { 7 } else { 8 };
                assert_eq!(tag.root.int("object_type"), Some(want), "{name}: object type");
                if code == "mach" {
                    machines += 1;
                    if name.ends_with("deadlock_gate_v3") {
                        assert!((tag.root.float("delay_time").unwrap() - 0.2).abs() < 1e-6);
                        assert_eq!(tag.root.flag_names("machine_flags").unwrap(), ["portal_blocker"]);
                    }
                    if name.ends_with("zan_barricade") {
                        assert_eq!(tag.root.enum_name("machine_type"), Some("platform"));
                    }
                    if name.ends_with("big_wheel") {
                        assert_eq!(tag.root.enum_name("machine_type"), Some("gear"));
                    }
                } else {
                    controls += 1;
                    assert_eq!(tag.root.enum_name("control_type"), Some("toggle"), "{name}");
                    assert!(tag.root.int("action_string").unwrap() != 0, "{name}: an action string");
                }
            }
        }
    }
    assert!(machines >= 5 && controls >= 3, "{machines} machines, {controls} controls");
}

/// Riverworld's decal systems read through the `decs` definition, write
/// back to their bytes, and hold an `rmd ` method inline: a definition
/// reference to `rmdf` and a template in the postprocess.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_riverworld_decal_systems_read_and_write_back_to_their_bytes() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/riverworld.map").unwrap();
    let ids = m.tags_of_group(fourcc("decs"));
    assert!(ids.len() >= 10, "{} decal systems", ids.len());
    for id in ids {
        let name = m.tag_name(id).unwrap_or("?").to_owned();
        let tag = m.read_typed(id).unwrap_or_else(|e| panic!("{name}: {e}"));
        let root_len = tag.def.root.size as usize;
        assert_eq!(tag.root_bytes().unwrap(), m.read_tag_addr(tag.addr, root_len).unwrap(), "{name}: root");
        for seg in tag.segments().unwrap() {
            let want = m.read_tag_addr(seg.addr, seg.bytes.len()).unwrap();
            assert!(want == seg.bytes, "{name}: segment at {:#x}+{:#x}", seg.addr, seg.bytes.len());
        }
        let systems = tag.root.block("decal_system").unwrap();
        assert!(!systems.is_empty(), "{name}");
        let first = &systems[0];
        assert_eq!(first.tag_ref("definition").unwrap().group, fourcc("rmdf"), "{name}");
        let post = first.block("postprocess").unwrap();
        assert_eq!(post[0].tag_ref("shader_template").unwrap().group, fourcc("rmt2"), "{name}");
        let radius = first.floats("radius").unwrap();
        assert!(radius[0] > 0.0 && radius[1] >= radius[0], "{name}: {radius:?}");
        assert!(tag.root.float("runtime_maximum_radius").unwrap() >= radius[1], "{name}");
    }
}

/// Valhalla's foliage materials (the pines' leaves and the BSP's trees)
/// read through the `rmfl` definition and write back to their bytes.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_riverworld_foliage_reads_and_writes_back_to_its_bytes() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/riverworld.map").unwrap();
    let ids = m.tags_of_group(fourcc("rmfl"));
    let names: Vec<String> = ids.iter().map(|id| m.tag_name(*id).unwrap_or("?").to_owned()).collect();
    assert!(names.iter().any(|n| n.contains("tree_leaf")), "riverworld has no tree foliage: {names:?}");
    for (id, name) in ids.into_iter().zip(&names) {
        let tag = m.read_typed(id).unwrap_or_else(|e| panic!("{name}: {e}"));
        let root_len = tag.def.root.size as usize;
        assert_eq!(tag.root_bytes().unwrap(), m.read_tag_addr(tag.addr, root_len).unwrap(), "{name}: root");
        for seg in tag.segments().unwrap() {
            let want = m.read_tag_addr(seg.addr, seg.bytes.len()).unwrap();
            assert!(want == seg.bytes, "{name}: segment at {:#x}+{:#x}", seg.addr, seg.bytes.len());
        }
    }
}

/// Every multiplayer map's custom shaders (`rmcs`, which structure
/// collision materials name) read through the `rmcs` definition, write back
/// to their bytes and carry a global material name.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_multiplayer_custom_shaders_read_and_write_back_to_their_bytes() {
    let maps = ["chill", "construct", "cyberdyne", "deadlock", "guardian", "isolation", "riverworld", "salvation", "shrine", "snowbound", "zanzibar"];
    let mut count = 0usize;
    for map in maps {
        let Some(img) = image() else { return };
        let mut m = disc::open_map(img, &format!("maps/{map}.map")).unwrap();
        for id in m.tags_of_group(fourcc("rmcs")) {
            let name = format!("{map}: {}", m.tag_name(id).unwrap_or("?"));
            let tag = m.read_typed(id).unwrap_or_else(|e| panic!("{name}: {e}"));
            let root_len = tag.def.root.size as usize;
            assert_eq!(tag.root_bytes().unwrap(), m.read_tag_addr(tag.addr, root_len).unwrap(), "{name}: root");
            for seg in tag.segments().unwrap() {
                let want = m.read_tag_addr(seg.addr, seg.bytes.len()).unwrap();
                assert!(want == seg.bytes, "{name}: segment at {:#x}+{:#x}", seg.addr, seg.bytes.len());
            }
            assert!(tag.root.int("global_material_name").is_some(), "{name}");
            count += 1;
        }
    }
    eprintln!("{count} custom shaders");
    assert!(count > 0, "no multiplayer map has a custom shader");
}

/// Deadlock's leaf system and Zanzibar's muffins read through the `lswd` and
/// `mffn` definitions and write back to their bytes (the survey of
/// docs/games/h3/notes/2026-12-06-seven-maps-survey.md finds one of each).
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_every_leaf_system_and_muffin_reads_and_writes_back_to_its_bytes() {
    let maps = ["chill", "construct", "cyberdyne", "deadlock", "guardian", "isolation", "riverworld", "salvation", "shrine", "snowbound", "zanzibar"];
    let (mut leaves, mut muffins) = (0usize, 0usize);
    for map in maps {
        let Some(img) = image() else { return };
        let mut m = disc::open_map(img, &format!("maps/{map}.map")).unwrap();
        for code in ["lswd", "mffn"] {
            for id in m.tags_of_group(fourcc(code)) {
                let name = format!("{map}: {code} {}", m.tag_name(id).unwrap_or("?"));
                let tag = m.read_typed(id).unwrap_or_else(|e| panic!("{name}: {e}"));
                let root_len = tag.def.root.size as usize;
                assert_eq!(tag.root_bytes().unwrap(), m.read_tag_addr(tag.addr, root_len).unwrap(), "{name}: root");
                for seg in tag.segments().unwrap() {
                    let want = m.read_tag_addr(seg.addr, seg.bytes.len()).unwrap();
                    assert!(want == seg.bytes, "{name}: segment at {:#x}+{:#x}", seg.addr, seg.bytes.len());
                }
                if code == "lswd" {
                    assert!(tag.root.block("leaf_types").is_some(), "{name}");
                    leaves += 1;
                } else {
                    assert!(tag.root.block("muffin_types").is_some(), "{name}");
                    muffins += 1;
                }
            }
        }
    }
    eprintln!("{leaves} leaf systems, {muffins} muffins");
    assert!(leaves > 0 && muffins > 0, "the survey found a leaf system on deadlock and muffins on zanzibar");
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_tag_references_name_tags_of_their_own_group() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/guardian.map").unwrap();
    let mut refs = 0usize;
    for code in GROUPS {
        for id in m.tags_of_group(fourcc(code)) {
            let tag = m.read_typed(id).unwrap();
            let mut all = Vec::new();
            walk(&tag.root, &mut |s| {
                for v in &s.values {
                    if let Value::TagRef(r) = v {
                        all.push(*r);
                    }
                }
            });
            for r in all {
                if r.datum.is_none() {
                    continue;
                }
                m.tag(r.datum).unwrap_or_else(|e| panic!("{code}: {:?}: {e}", r.datum));
                assert_eq!(m.tag_group(r.datum).unwrap(), r.group, "{code} {}", m.tag_name(id).unwrap_or("?"));
                refs += 1;
            }
        }
    }
    eprintln!("{refs} tag references");
    assert!(refs > 1000);
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_scenario_and_structure_say_what_a_multiplayer_map_has() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/guardian.map").unwrap();
    let scnr = m.read_typed(m.singleton(fourcc("scnr")).unwrap()).unwrap();
    let bsps = scnr.root.block("structure_bsps").unwrap();
    assert!(!bsps.is_empty());
    for b in bsps {
        let r = b.tag_ref("structure_bsp").unwrap();
        assert_eq!(r.group, fourcc("sbsp"));
        assert!(m.tag_name(r.datum).unwrap().contains("guardian"));
    }
    assert!(!scnr.root.block("player_starting_locations").unwrap().is_empty());
    assert!(!scnr.root.block("scenery_palette").unwrap().is_empty());
    let sbsp = m.read_typed(m.singleton(fourcc("sbsp")).unwrap()).unwrap();
    assert!(!sbsp.root.block("clusters").unwrap().is_empty());
    assert!(!sbsp.root.block("render_geometry_meshes").unwrap().is_empty());
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_hud_tags_say_what_the_hud_is_made_of() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/guardian.map").unwrap();
    // 53 chud definitions and the one globals tag.
    let huds = m.tags_of_group(fourcc("chdt"));
    assert_eq!(huds.len(), 53);
    assert_eq!(m.tags_of_group(fourcc("chgd")).len(), 1);
    let (mut collections, mut bitmaps, mut texts) = (0, 0, 0);
    for id in huds {
        let t = m.read_typed(id).unwrap();
        for c in t.root.block("widget_collections").unwrap() {
            collections += 1;
            bitmaps += c.block("bitmap_widgets").unwrap().len();
            texts += c.block("text_widgets").unwrap().len();
        }
    }
    assert_eq!((collections, bitmaps, texts), (255, 658, 170));
    // The player's: 22 collections, the shield meter second, its meter widget on the shield.
    let spartan = m.find_tag("ui\\chud\\spartan", fourcc("chdt")).unwrap();
    let t = m.read_typed(spartan).unwrap();
    let cs = t.root.block("widget_collections").unwrap();
    assert_eq!(cs.len(), 22);
    assert_eq!(m.string_id(cs[1].int("artist_name").unwrap() as u32), Some("shield_meter"));
    assert_eq!(cs[1].enum_name("scripting_class"), Some("shield"));
    let meter = &cs[1].block("bitmap_widgets").unwrap()[2];
    assert_eq!(m.string_id(meter.int("artist_name").unwrap() as u32), Some("meter"));
    let render = &meter.block("render_data").unwrap()[0];
    assert_eq!(render.enum_name("shader_type"), Some("meter_shield"));
    assert_eq!(render.enum_name("external_input_a"), Some("shield_amount"));
    let r = meter.tag_ref("bitmap").unwrap();
    assert_eq!(m.tag_name(r.datum), Some("ui\\chud\\bitmaps\\shield_meter"));
    assert_eq!(m.tag_group(r.datum).unwrap(), fourcc("bitm"));
    // The assault rifle's ammo panel: a top-right collection with a meter, two sprites, two counts.
    let ar = m.find_tag("ui\\chud\\assault_rifle", fourcc("chdt")).unwrap();
    let t = m.read_typed(ar).unwrap();
    assert_eq!(t.root.int("low_ammo_loaded_threshold"), Some(8));
    let panel = &t.root.block("widget_collections").unwrap()[4];
    assert_eq!(panel.block("bitmap_widgets").unwrap().len(), 3);
    assert_eq!(panel.block("text_widgets").unwrap().len(), 2);
    let place = &panel.block("placement_data").unwrap()[0];
    assert_eq!(place.enum_name("anchor_type"), Some("top_right"));
    assert_eq!(place.floats("origin_offset"), Some(&[12.0, -8.0][..]));
    // The globals: three colour sets, 25 chud shaders, 35 training entries.
    let g = m.read_typed(m.singleton(fourcc("chgd")).unwrap()).unwrap();
    assert_eq!(g.root.block("hud_globals").unwrap().len(), 3);
    assert_eq!(g.root.block("shaders").unwrap().len(), 25);
    assert_eq!(g.root.block("player_training_data").unwrap().len(), 35);
    let curve = &g.root.block("hud_globals").unwrap()[0].block("curvature_infos").unwrap()[0];
    assert_eq!((curve.int("virtual_width"), curve.int("virtual_height")), (Some(1280), Some(720)));
}
