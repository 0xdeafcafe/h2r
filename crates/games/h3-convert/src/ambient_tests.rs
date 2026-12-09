//! Leaf systems and muffins on invented Halo 3 tag memory, and (ignored)
//! the disc's (`$H3_ISO`).

use std::collections::BTreeMap;

use h3_map::def::{Kind as H3Kind, StructDef as H3Def};
use h3_map::tag::{TagMemory, read_root};
use h3_map::{FourCc, TagId as H3Id};

use super::*;

#[derive(Default)]
struct Mem(BTreeMap<u32, Vec<u8>>);

impl TagMemory for Mem {
    fn read_addr(&mut self, addr: u32, len: usize) -> h3_map::Result<Vec<u8>> {
        let mut out = vec![0u8; len];
        for (&at, bytes) in &self.0 {
            for (i, b) in bytes.iter().enumerate() {
                let a = at as usize + i;
                if a >= addr as usize && a < addr as usize + len {
                    out[a - addr as usize] = *b;
                }
            }
        }
        Ok(out)
    }
}

const ROOT: u32 = 0x4000_0000;
const ELEMENTS: u32 = 0x4000_1000;
const NONE: u32 = u32::MAX;

fn child<'a>(d: &'a H3Def, name: &str) -> &'a H3Def {
    let i = d.index(name).unwrap_or_else(|| panic!("Halo 3 {} has no {name}", d.name));
    match &d.fields[i].kind {
        H3Kind::Block(e) => e,
        _ => panic!("{name} is not a block"),
    }
}

fn at(d: &H3Def, name: &str) -> usize {
    d.fields[d.index(name).unwrap_or_else(|| panic!("Halo 3 {} has no {name}", d.name))].offset as usize
}

fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_be_bytes());
}

fn putf(b: &mut [u8], d: &H3Def, name: &str, v: &[f32]) {
    for (i, f) in v.iter().enumerate() {
        put32(b, at(d, name) + 4 * i, f.to_bits());
    }
}

fn block(b: &mut [u8], d: &H3Def, name: &str, count: u32, addr: u32) {
    let o = at(d, name);
    put32(b, o, count);
    put32(b, o + 4, addr);
}

/// A tag reference: group, two zero words, datum.
fn tagref(b: &mut [u8], d: &H3Def, name: &str, group: &[u8; 4], datum: u32) {
    let o = at(d, name);
    b[o..o + 4].copy_from_slice(group);
    put32(b, o + 12, datum);
}

fn string(id: u32) -> Option<String> {
    (id == 7).then(|| "leaf_marker".to_owned())
}

fn path(r: &h3_map::tag::TagRef) -> Option<String> {
    Some(format!("levels\\test\\tag_{}", r.datum.index()))
}

/// An invented leaf system: two leaf types, a sprite plate, a marker, wind
/// and the structure and water collision flags.
fn leaf_system() -> Struct {
    let g = h3_map::def::group(FourCc::new("lswd").unwrap()).expect("a Halo 3 lswd definition");
    let types = child(&g.root, "leaf_types");
    let mut root = vec![0u8; g.root.size as usize];
    put32(&mut root, at(&g.root, "flags"), 0b101);
    put32(&mut root, at(&g.root, "marker_attach_name"), 7);
    tagref(&mut root, &g.root, "bitmap_sprite_plate", b"bitm", H3Id::new(3, 1).0);
    putf(&mut root, &g.root, "emission_rate", &[2.0, 4.0]);
    putf(&mut root, &g.root, "lifetime", &[6.0]);
    putf(&mut root, &g.root, "wind", &[0.5, 1.5]);
    putf(&mut root, &g.root, "wind_scale", &[2.0]);
    putf(&mut root, &g.root, "emissions_sphere_radius", &[8.0]);
    putf(&mut root, &g.root, "movement_cylinder_radius", &[12.0]);
    block(&mut root, &g.root, "leaf_types", 2, ELEMENTS);
    let mut mem = Mem::default();
    mem.0.insert(ELEMENTS, vec![0u8; 2 * types.size as usize]);
    mem.0.insert(ROOT, root);
    read_root(&mut mem, H3Id::new(0, 0), ROOT, g).unwrap().root
}

/// An invented muffin tag: a render model, three markers and two types,
/// the first with a death effect and a jiggle.
fn muffin(model: u32) -> Struct {
    let g = h3_map::def::group(FourCc::new("mffn").unwrap()).expect("a Halo 3 mffn definition");
    let types = child(&g.root, "muffin_types");
    let markers = child(&g.root, "muffin_markers");
    let mut root = vec![0u8; g.root.size as usize];
    tagref(&mut root, &g.root, "render_model", b"mode", model);
    block(&mut root, &g.root, "muffin_markers", 3, ELEMENTS);
    block(&mut root, &g.root, "muffin_types", 2, ELEMENTS + 0x100);
    let mut t = vec![0u8; 2 * types.size as usize];
    for i in 0..2 {
        let e = &mut t[i * types.size as usize..][..types.size as usize];
        tagref(e, types, "death_effect", b"effe", NONE);
    }
    let first = &mut t[..types.size as usize];
    tagref(first, types, "death_effect", b"effe", H3Id::new(9, 1).0);
    putf(first, types, "jiggle", &[0.5]);
    let mut mem = Mem::default();
    mem.0.insert(ELEMENTS, vec![0u8; 3 * markers.size as usize]);
    mem.0.insert(ELEMENTS + 0x100, t);
    mem.0.insert(ROOT, root);
    read_root(&mut mem, H3Id::new(0, 0), ROOT, g).unwrap().root
}

#[test]
fn a_leaf_system_is_read_and_named_as_a_loss() {
    let l = LeafSystem::read(&leaf_system(), &string, &path);
    assert_eq!(l.leaf_types, 2);
    assert_eq!(l.marker, "leaf_marker");
    assert_eq!(l.bitmap, "levels\\test\\tag_3");
    assert_eq!((l.emission_rate, l.lifetime, l.wind, l.wind_scale), ([2.0, 4.0], 6.0, [0.5, 1.5], 2.0));
    assert_eq!((l.emission_radius, l.movement_radius), (8.0, 12.0));
    assert_eq!(l.flags, vec!["collides_structure".to_owned(), "collides_water".to_owned()]);
    let why = l.loss();
    assert!(why.starts_with("leaf system not converted: "), "{why}");
    assert!(why.contains("weat"), "{why}");
    assert!(why.contains("2 leaf types") && why.contains("marker leaf_marker") && why.contains("collides_structure+collides_water"), "{why}");
}

#[test]
fn a_leaf_system_with_nothing_set_says_none() {
    let g = h3_map::def::group(FourCc::new("lswd").unwrap()).unwrap();
    let mut mem = Mem::default();
    mem.0.insert(ROOT, vec![0u8; g.root.size as usize]);
    let s = read_root(&mut mem, H3Id::new(0, 0), ROOT, g).unwrap().root;
    let l = LeafSystem::read(&s, &|_| None, &path);
    assert_eq!((l.leaf_types, l.marker.as_str()), (0, ""));
    let why = l.loss();
    assert!(why.contains("0 leaf types") && why.contains("marker none") && why.contains("flags none"), "{why}");
}

#[test]
fn muffins_are_counted_and_named_as_a_loss() {
    let m = Muffin::read(&muffin(H3Id::new(5, 1).0), &path);
    assert_eq!((m.markers, m.types, m.with_death_effect, m.jiggling), (3, 2, 1, 1));
    assert_eq!(m.render_model, "levels\\test\\tag_5");
    let why = m.loss();
    assert!(why.starts_with("muffins not converted: "), "{why}");
    assert!(why.contains("2 muffin types on 3 markers, 1 jiggle, 1 with a death effect"), "{why}");
}

#[test]
fn a_muffin_with_no_model_says_none() {
    let m = Muffin::read(&muffin(NONE), &path);
    assert_eq!(m.render_model, "");
    assert!(m.loss().ends_with("model none]"), "{}", m.loss());
}

/// Deadlock has a leaf system and Zanzibar a muffin tag (2026-12-06
/// survey): each tag of either group is one named loss under its own key.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_leaf_systems_and_muffins_are_each_one_named_loss() {
    let Some(iso) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let (mut leaves, mut muffins) = (0usize, 0usize);
    for stem in ["chill", "construct", "cyberdyne", "deadlock", "guardian", "isolation", "riverworld", "salvation", "shrine", "snowbound", "zanzibar"] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&iso).map(std::io::BufReader::new), stem).unwrap();
        let tags = ["lswd", "mffn"].map(|c| set.main.tags_of_group(FourCc::new(c).unwrap()).len());
        let lost = losses(&mut set.main, "halo3\\");
        assert_eq!(lost.len(), tags[0] + tags[1], "{stem}");
        for (k, why) in &lost {
            assert!(k.path.starts_with("halo3\\"), "{stem}: {k}");
            assert!(why.contains("not converted"), "{stem}: {k}: {why}");
            eprintln!("{stem}: {k}: {why}");
        }
        leaves += tags[0];
        muffins += tags[1];
    }
    eprintln!("{leaves} leaf systems, {muffins} muffin tags");
    assert!(leaves > 0 && muffins > 0, "the survey found a leaf system on deadlock and a muffin tag on zanzibar");
}
