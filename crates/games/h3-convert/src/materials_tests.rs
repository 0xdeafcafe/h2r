//! Halo 3's global materials, ported: the index remap and the sheet's
//! element writer on invented materials, then every multiplayer map of the
//! owner's disc (the disc tier). No game data.

use std::collections::BTreeSet;

use h1_convert::materials::{GLOBAL_MATERIAL_SIZE, GLOBAL_MATERIALS, sheet as x};
use h3_map::{FourCc, TagId as H3Id};
use map::FourCC;
use map::build::{Fixup, FixupKind};
use tags::repo::{Body, TagKey, Value};

use super::*;

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

fn material(name: &str, parent: &str) -> Material {
    Material { name: name.into(), parent: parent.into(), ..Material::default() }
}

fn h3ref(group: &str, index: u16) -> (FourCc, H3Id) {
    (FourCc::new(group).unwrap(), H3Id::new(index, 0xe000))
}

/// Halo 2's three names, then Halo 3's four (one of them, thin metal,
/// Halo 2 has too).
fn invented() -> (Vec<String>, Vec<Material>) {
    let halo2 = strings(&["default_material", "hard_metal_thin", "hard_terrain_stone"]);
    let halo3 = vec![
        material("default_material", ""),
        material("hard_metal_thin", "default_material"),
        material("hard_metal_thin_hum_fence", "hard_metal_thin"),
        material("soft_terrain_beach", "soft_terrain"),
    ];
    (halo2, halo3)
}

/// The surfaces the material effects name that Halo 3's globals lack take
/// the Halo 2 global of the same substance, where Halo 2 has it.
#[test]
fn the_material_effects_surfaces_take_halo_2_s_same_substance() {
    let halo2 = strings(&["default_material", "tough_terrain_sand", "tough_inorganic_plastic", "tough_inorganic_armor_hum", "tough_floodflesh_carrierform"]);
    assert_eq!(index("soft_terrain_sand", &halo2), Some(1));
    assert_eq!(index("soft_inorganic_plastic", &halo2), Some(2));
    assert_eq!(index("soft_tough_armor", &halo2), Some(3));
    assert_eq!(index("soft_tough_armor_hum_kevlar", &halo2), Some(3));
    let mut exact = halo2.clone();
    exact.push("soft_tough_armor_hum_kevlar".into());
    assert_eq!(index("soft_tough_armor_hum_kevlar", &exact), Some(5));
    assert_eq!(index("soft_floodflesh_carrierform", &halo2), Some(4));
}

/// A Halo 3 name takes its own element after Halo 2's (thin metal too:
/// Halo 3's, not Halo 2's); a name Halo 3's globals lack takes its table
/// alias; an empty name is Halo 3's default; any other name has none.
#[test]
fn a_halo3_name_takes_its_ported_element_after_halo2s() {
    let (halo2, halo3) = invented();
    let g = globals(&halo2, &halo3);
    assert_eq!(g.len(), 7);
    assert_eq!(index("hard_metal_thin_hum_fence", &g), Some(5));
    assert_eq!(index("soft_terrain_beach", &g), Some(6));
    assert_eq!(index("hard_metal_thin", &g), Some(4), "Halo 3's own thin metal, ported");
    assert_eq!(index("", &g), Some(3), "Halo 3's default material");
    assert_eq!(index("stone", &g), Some(2), "not in Halo 3's globals: the table's Halo 2 stone");
    assert_eq!(index("mystery", &g), None);
    // Only Halo 2's names (a Halo 2 list): the names resolve as before.
    assert_eq!(index("hard_metal_thin", &halo2), Some(1));
    assert_eq!(index("metal_thin", &halo2), Some(1));
    assert_eq!(indices(&["hard_metal_thin_hum_fence", "stone", ""], &g).unwrap(), [5, 2, 3]);
    let e = indices(&["mystery", "soft_terrain_beach", "mystery"], &g).unwrap_err().to_string();
    assert!(e.contains("\"mystery\"") && !e.contains("beach"), "{e}");
    assert_eq!(e.matches("mystery").count(), 1, "{e}");
}

/// An empty sweetener takes its parent's (resolved up the chain) unless
/// its inheritance bit is set; a set one keeps its own.
#[test]
fn sweeteners_inherit_down_the_parents_unless_the_bit_says_not() {
    let (_, mut halo3) = invented();
    let small = h3ref("snd!", 1);
    let medium = h3ref("snd!", 2);
    let own = h3ref("snd!", 3);
    halo3[0].sweeteners[0] = Some(small);
    halo3[0].sweeteners[1] = Some(medium);
    halo3[2].sweeteners[1] = Some(own);
    halo3[2].inheritance = 1 << 8;
    halo3[0].sweeteners[8] = Some(h3ref("effe", 4));
    inherit(&mut halo3);
    // Thin metal takes the default's; the fence takes them through thin
    // metal, keeps its own medium, and its bit 8 keeps the effect empty.
    assert_eq!(halo3[1].sweeteners[0], Some(small));
    assert_eq!(halo3[1].sweeteners[8], Some(h3ref("effe", 4)));
    assert_eq!(halo3[2].sweeteners[0], Some(small));
    assert_eq!(halo3[2].sweeteners[1], Some(own));
    assert_eq!(halo3[2].sweeteners[8], None);
    // The beach's parent is not in the list: it keeps its own (none).
    assert_eq!(halo3[3].sweeteners[0], None);
}

/// A ported material stands on its own Halo 2 namesake, else the table's,
/// else its nearest parent's, else the default.
#[test]
fn the_alias_is_the_nearest_halo2_material_up_the_parents() {
    let (halo2, mut halo3) = invented();
    assert_eq!(alias(1, &halo3, &halo2), "hard_metal_thin");
    assert_eq!(alias(2, &halo3, &halo2), "hard_metal_thin", "the fence, through its parent");
    assert_eq!(alias(3, &halo3, &halo2), DEFAULT, "the beach: no namesake, no known parent");
    halo3.push(material("stone", ""));
    assert_eq!(alias(4, &halo3, &halo2), "hard_terrain_stone", "the table");
    // A loop of parents ends at the default.
    let looped = vec![material("a", "b"), material("b", "a")];
    assert_eq!(alias(0, &looped, &halo2), DEFAULT);
}

fn fixup_at(fixups: &[Fixup], at: usize) -> Option<&FixupKind> {
    fixups.iter().find(|f| f.offset as usize == at).map(|f| &f.kind)
}

/// The sheet: element `k` is for build element `N + k`, Halo 3's values in
/// Halo 2's slots and the rest in the extension; a sweetener with no
/// converted tag is a null reference.
#[test]
fn the_sheet_holds_each_material_in_halo2s_element_and_the_extension() {
    let (halo2, mut halo3) = invented();
    let fence = &mut halo3[2];
    fence.friction = 0.75;
    fence.restitution = 0.25;
    fence.density = 7.5;
    fence.flags = 2;
    fence.physics_flags = 0x10;
    fence.general_armor = "metal".into();
    fence.water_drag = Some([1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
    fence.sweeteners[0] = Some(h3ref("snd!", 1));
    fence.sweeteners[6] = Some(h3ref("snd!", 2));
    fence.sweeteners[5] = Some(h3ref("snd!", 3));
    fence.sweeteners[14] = Some(h3ref("effe", 4));
    fence.sweeteners[9] = Some(h3ref("effe", 9));
    fence.inheritance = 0x1_0000;
    fence.breakable_surface = Some(h3ref("bsdt", 5));
    fence.underwater = vec![("default_material".into(), "soft_terrain_beach".into())];
    let key = |r: (FourCc, H3Id)| -> Option<TagKey> {
        // The effect at index 9 does not convert.
        (r.1.index() != 9).then(|| TagKey::new(FourCC(*b"snd!"), format!("halo3\\s{}", r.1.index())))
    };
    let (ported, losses) = port(&halo3, &halo2, &mut |r| key(r)).unwrap();
    assert_eq!(ported.len(), 4);
    let p = &ported[2];
    assert_eq!((p.index, p.halo3_index, p.alias.as_str()), (5, 2, "hard_metal_thin"));
    assert_eq!(p.underwater, [3, 6]);
    assert!(losses.iter().any(|l| l.contains("hard_metal_thin_hum_fence") && l.contains("bsdt")), "{losses:?}");

    let mut refs = Refs::new();
    let root = sheet_root(&ported, &mut refs);
    assert_eq!(root.bytes.len(), sheet_root_len());
    assert!(sheet_root_len() >= MATG_ROOT);
    let Some(FixupKind::Block { count, child }) = fixup_at(&root.fixups, GLOBAL_MATERIALS) else {
        panic!("no materials block")
    };
    assert_eq!((*count, child.bytes.len()), (4, 4 * x::ELEMENT));
    assert_eq!(x::ELEMENT, GLOBAL_MATERIAL_SIZE + x::EXTENSION);
    let e = 2 * x::ELEMENT;
    let b = &child.bytes;
    let f32_at = |at: usize| f32::from_le_bytes(b[e + at..e + at + 4].try_into().unwrap());
    let i16_at = |at: usize| i16::from_le_bytes(b[e + at..e + at + 2].try_into().unwrap());
    let u32_at = |at: usize| u32::from_le_bytes(b[e + at..e + at + 4].try_into().unwrap());
    assert_eq!((f32_at(x::FRICTION), f32_at(x::RESTITUTION), f32_at(x::DENSITY)), (0.75, 0.25, 7.5));
    assert_eq!(u32_at(x::INHERITANCE), 0);
    assert_eq!((i16_at(x::INDEX), i16_at(x::HALO3_INDEX)), (5, 2));
    assert_eq!(u16::from_le_bytes([b[e + x::HALO3_FLAGS], b[e + x::HALO3_FLAGS + 1]]), 2);
    assert_eq!(u32_at(x::PHYSICS_FLAGS), 0x10);
    assert_eq!(f32_at(x::WATER_DRAG + 28), 8.0);
    assert_eq!(u32_at(x::HALO3_INHERITANCE), 0x1_0000);
    assert_eq!((i16_at(x::UNDERWATER), i16_at(x::UNDERWATER + 2)), (3, 6));
    let s = |at: usize| match fixup_at(&child.fixups, e + at) {
        Some(FixupKind::StringId(s)) => Some(s.as_str()),
        _ => None,
    };
    assert_eq!(s(x::NAME), Some("hard_metal_thin_hum_fence"));
    assert_eq!(s(x::PARENT_NAME), Some("hard_metal_thin"));
    assert_eq!(s(x::GENERAL_ARMOR), Some("metal"));
    assert_eq!(s(x::SPECIFIC_ARMOR), None);
    assert_eq!(s(x::ALIAS), Some("hard_metal_thin"));
    let r = |at: usize| match fixup_at(&child.fixups, e + at) {
        Some(FixupKind::TagRef(id)) => refs.key(*id).cloned(),
        other => panic!("{at:#x}: {other:?}"),
    };
    let sk = |i: u16| Some(TagKey::new(FourCC(*b"snd!"), format!("halo3\\s{i}")));
    // Halo 2's slots: small sound, the medium melee in the one melee slot,
    // no unnamed ones, the effect that did not convert left null.
    assert_eq!(r(x::SWEETENERS), sk(1));
    assert_eq!(r(x::SWEETENERS + 8 * 5), sk(2));
    assert_eq!(r(x::SWEETENERS + 8 * 6), None);
    assert_eq!(r(x::SWEETENERS + 8 * 8), None);
    // The extension: melee small, then the small water ripple.
    assert_eq!(r(x::MORE_SWEETENERS), sk(3));
    assert_eq!(r(x::MORE_SWEETENERS + 16), sk(4));

    // Laid out for the store, the block's element is the sheet's stride
    // and every string and reference is a field at its offset.
    let built = sheet_out(&ported).to_store().unwrap();
    assert_eq!(built.tag.key, sheet_key());
    let Body::Tree(t) = &built.tag.body else { panic!("a tree") };
    let m = t.nodes[0]
        .fields
        .iter()
        .find_map(|(o, v)| match v {
            Value::Block(c) if *o as usize == GLOBAL_MATERIALS => Some(*c as usize),
            _ => None,
        })
        .unwrap();
    assert_eq!((t.nodes[m].count, t.nodes[m].size as usize), (4, x::ELEMENT));
    assert!(t.nodes[m].fields.contains(&((e + x::NAME) as u32, Value::String("hard_metal_thin_hum_fence".into()))));
}

/// More materials than an `i16` index reaches is an error.
#[test]
fn past_the_i16_index_is_an_error() {
    let halo2 = vec![String::new(); i16::MAX as usize];
    let halo3 = vec![material("a", "")];
    assert!(port(&halo3, &halo2, &mut |_| None).is_err());
}

// ---- the disc tier ----------------------------------------------------------

/// Halo 3's eleven multiplayer maps on the disc.
const MULTIPLAYER: [&str; 11] =
    ["chill", "construct", "cyberdyne", "deadlock", "guardian", "isolation", "riverworld", "salvation", "shrine", "snowbound", "zanzibar"];

/// Every global material name a map's structure collision, model material
/// tables, physics models and vehicle friction points give.
fn named<R: std::io::Read + std::io::Seek>(set: &mut h3_map::resource::MapSet<R>) -> BTreeSet<String> {
    let g = |s: &str| FourCc::new(s).unwrap();
    let mut out = BTreeSet::new();
    for id in set.main.tags_of_group(g("sbsp")) {
        let t = set.main.read_typed(id).unwrap();
        for m in t.root.block("collision_materials").unwrap_or_default() {
            let r = *m.tag_ref("render_method").unwrap();
            if r.datum.is_none() {
                continue;
            }
            let index = m.int("global_material_index").unwrap() as i16;
            out.insert(crate::structure::render_method_material(set, &r, index).unwrap());
        }
    }
    // A model's collision materials name their global materials through
    // its material table (`characters::hlmt_materials`).
    for id in set.main.tags_of_group(g("hlmt")) {
        out.extend(crate::characters::hlmt_materials(set, id).unwrap().into_iter().map(|(_, global)| global));
    }
    let sid = |set: &mut h3_map::resource::MapSet<R>, v: Option<i64>| -> String {
        let id = v.unwrap_or(0) as u32;
        if id == 0 { String::new() } else { set.main.string_id(id).unwrap_or("").to_owned() }
    };
    for id in set.main.tags_of_group(g("phmo")) {
        let t = set.main.read_typed(id).unwrap();
        for m in t.root.block("materials").unwrap_or_default() {
            out.insert(sid(set, m.int("global_material_name")));
        }
    }
    for id in set.main.tags_of_group(g("vehi")) {
        let t = set.main.read_typed(id).unwrap();
        for f in t.root.block("friction_points").unwrap_or_default() {
            out.insert(sid(set, f.int("collision_global_material_name")));
        }
    }
    out.remove("");
    out
}

/// On every multiplayer map: Halo 3's globals list the same materials in
/// the same order (so a ported index means one material on every map), and
/// every material the map's collision, models and vehicles name resolves to
/// its ported element, which carries Halo 3's own friction, restitution
/// and density. The counts are printed.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_every_multiplayer_maps_materials_resolve_to_ported_elements() {
    let Some(path) = crate::tests::iso_path() else { return };
    let halo2 = crate::tests::disc_halo2_globals();
    let mut first: Option<Vec<String>> = None;
    let mut misses = Vec::new();
    let mut all = BTreeSet::new();
    for stem in MULTIPLAYER {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap();
        let mut halo3 = read_globals(&mut set.main).unwrap();
        let names: Vec<String> = halo3.iter().map(|m| m.name.clone()).collect();
        match &first {
            None => first = Some(names),
            Some(f) => assert_eq!(f, &names, "{stem}: Halo 3's global materials differ from {}'s", MULTIPLAYER[0]),
        }
        let g = globals(&halo2, &halo3);
        let named = named(&mut set);
        inherit(&mut halo3);
        let (ported, _) = port(&halo3, &halo2, &mut |_| None).unwrap();
        for n in &named {
            let Some(i) = index(n, &g) else {
                misses.push(format!("{stem}: {n:?} has no element"));
                continue;
            };
            let Some(p) = (i as usize).checked_sub(halo2.len()).map(|k| &ported[k]) else {
                misses.push(format!("{stem}: {n:?} resolves to Halo 2's {:?}, not a ported element", g[i as usize]));
                continue;
            };
            let m = halo3.iter().find(|m| &m.name == n).unwrap();
            assert_eq!(&p.material.name, n);
            assert_eq!(
                (p.material.friction, p.material.restitution, p.material.density),
                (m.friction, m.restitution, m.density),
                "{stem}: {n}"
            );
            assert!(halo2.iter().any(|h| *h == p.alias) || p.alias == DEFAULT, "{n}: alias {}", p.alias);
        }
        eprintln!("{stem}: {} names, every one {}", named.len(), if misses.is_empty() { "ported" } else { "checked" });
        all.extend(named);
    }
    let h3 = first.map_or(0, |f| f.len());
    eprintln!(
        "{} Halo 2 and {h3} Halo 3 global materials: {} elements in a build; {} names across the maps: {all:?}",
        halo2.len(),
        halo2.len() + h3,
        all.len()
    );
    assert!(misses.is_empty(), "{}", misses.join("\n"));
}
