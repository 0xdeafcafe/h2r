//! The Spartan's biped over an invented Halo 2 template, the collision's
//! global materials by the `hlmt` table, and the disc tier on Guardian
//! (docs/games/h3/animation.md, "The Spartan").

use map::FourCC;
use tags::defs::{self, Defs, Str, Target, Val};
use tags::repo::{Region, TagKey};

use super::characters::*;
use crate::tests::{disc_halo2_globals, iso_path};

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn collision_materials_take_the_hlmt_s_global_material() {
    let halo2 = names(&["default_material", "hard_metal_thin_hum_masterchief"]);
    let table = vec![
        ("head".to_owned(), "hard_metal_thin_hum_masterchief".to_owned()),
        ("body".to_owned(), "hard_metal_thin_hum_masterchief".to_owned()),
    ];
    let got = collision_globals(&names(&["head", "body", ""]), &table, &halo2).unwrap();
    assert_eq!(got, vec![
        ("hard_metal_thin_hum_masterchief".to_owned(), 1),
        ("hard_metal_thin_hum_masterchief".to_owned(), 1),
        ("default_material".to_owned(), 0),
    ]);
    let e = collision_globals(&names(&["visor"]), &[("visor".into(), "glass_unknown".into())], &halo2).unwrap_err();
    assert!(e.contains("visor") && e.contains("glass_unknown"), "{e}");
}

fn source() -> BipedSource {
    let k = |g: &[u8; 4], p: &str| TagKey::new(FourCC(*g), p);
    BipedSource {
        key: k(b"bipd", "halo3\\objects\\characters\\masterchief\\mp_masterchief\\mp_masterchief"),
        hlmt: k(b"hlmt", "halo3\\objects\\characters\\masterchief\\mp_masterchief\\mp_masterchief"),
        mode: k(b"mode", "halo3\\objects\\characters\\masterchief\\mp_masterchief\\mp_masterchief"),
        bounding_radius: 0.75,
        bounding_offset: [0.0, 0.0, 0.4],
        nodes: names(&["pelvis", "spine", "head"]),
        head_marker_node: None,
        markers: names(&["head", "right_hand", "left_hand"]),
        hand_markers: [None, None],
        hud: Some(k(b"nhdt", "halo3\\ui\\chud\\spartan_h3_hud")),
        numbers: None,
        actor_colours: None,
        materials: (None, None),
        melee: Vec::new(),
        melee_empty: Vec::new(),
        foot: None,
        water: None,
    }
}

/// A biped with water values writes them into its extension with the bit;
/// one with none leaves the area at its defaults.
#[test]
fn the_biped_carries_its_water_values_in_the_extension() {
    let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let mut r = defs::default_record(d);
    r.set("unit.camera_marker_name", Val::text("head")).unwrap();
    let template = defs::encode(d, TagKey::new(FourCC(*b"bipd"), HALO2_PLAYER), &r, Region::Metadata).unwrap();
    let mut src = source();
    let (tag, _) = spartan_biped(&template, &src).unwrap();
    assert_eq!(defs::decode(d, &tag).unwrap().at("h3_water_flags"), Some(&Val::Flags(0)));
    let body = crate::object_water::cube(0.75, [0.0, 0.0, 0.4]);
    src.water = crate::vehicles::water_of(2, crate::vehicles::Unset::Floats, &body, &[0.1, 0.2, 2.0, 0.25, 0.5, 1.0, 2.0, 4.0]);
    let (tag, losses) = spartan_biped(&template, &src).unwrap();
    let out = defs::decode(d, &tag).unwrap();
    assert_eq!(out.at("h3_water_flags"), Some(&Val::Flags(1)));
    assert_eq!(out.at("water_density"), Some(&Val::Float(0.5)));
    assert_eq!(out.at("water_mass"), Some(&Val::Float(1.0)));
    assert!(losses.iter().any(|l| l.contains("buoyancy step")), "{losses:?}");
}

/// The biped takes the Spartan's model chain, bounds and node indices over
/// the template, keeps the template's other fields, and names a marker the
/// model lacks.
#[test]
fn spartan_biped_takes_its_model_over_the_template() {
    let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let mut r = defs::default_record(d);
    r.set("unit.camera_marker_name", Val::text("head")).unwrap();
    r.set("unit.right_hand_node", Val::text("right_hand")).unwrap();
    r.set("unit.left_hand_node", Val::text("left_hand_halo2")).unwrap();
    r.set("unit.camera_field_of_view", Val::Float(1.2)).unwrap();
    let template = defs::encode(d, TagKey::new(FourCC(*b"bipd"), HALO2_PLAYER), &r, Region::Metadata).unwrap();
    let src = source();
    let (tag, losses) = spartan_biped(&template, &src).unwrap();
    assert_eq!(tag.key, src.key);
    let out = defs::decode(d, &tag).unwrap();
    match out.at("unit.obje.model") {
        Some(Val::Ref { target: Target::Key(k), .. }) => assert_eq!(*k, src.hlmt),
        v => panic!("model {v:?}"),
    }
    match out.at("unit.obje.predicted_resources") {
        Some(Val::Block(b)) => assert_eq!(b.len(), 1),
        v => panic!("predicted {v:?}"),
    }
    assert!(matches!(out.at("pelvis_node_index"), Some(Val::Int(0))));
    assert!(matches!(out.at("head_node_index"), Some(Val::Int(2))));
    assert!(matches!(out.at("unit.camera_field_of_view"), Some(Val::Float(f)) if *f == 1.2));
    assert!(matches!(out.at("unit.camera_marker_name"), Some(Val::String(Str::Text(m))) if m == "head"));
    assert_eq!(losses, vec!["unit.left_hand_node: the model has no marker left_hand_halo2".to_owned()]);
}

#[test]
fn actor_colours_keep_named_and_unrestricted_choices_over_the_template() {
    let mut bytes = vec![0; 0x550];
    word(&mut bytes, 0x30, 1);
    block(&mut bytes, 0xd4, 2, 0x4e0);
    block(&mut bytes, 0x4e0, 2, 0x510);
    word(&mut bytes, 0x510 + 0x1c, 2);
    float(&mut bytes, 0x510, 0.75);
    float(&mut bytes, 0x530, 0.25);
    for (i, v) in [0.2, 0.4, 0.6, 0.1, 0.9, 0.8].into_iter().enumerate() {
        float(&mut bytes, 0x514 + 4 * i, v);
    }
    let root = read(&mut Mem(bytes), "bipd").root;
    let mut src = source();
    src.actor_colours = actor_colours::read(&root, |id| match id {
        1 => Some("minor".into()),
        2 => Some("captain".into()),
        _ => None,
    }).unwrap();
    let (tag, _) = spartan_biped(&template_tag(), &src).unwrap();
    let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let out = defs::decode(d, &tag).unwrap();
    assert_eq!(out.at("unit.obje.default_variant"), Some(&Val::text("minor")));
    let Some(Val::Block(rows)) = out.at("unit.obje.change_colors[0].initial_permutations") else { panic!() };
    assert_eq!(rows[0].get("variant_name"), Some(&Val::text("captain")));
    assert_eq!(rows[0].get("weight"), Some(&Val::Float(0.75)));
    assert_eq!(rows[0].get("color_lower_bound"), Some(&Val::floats(&[0.2, 0.4, 0.6])));
    assert_eq!(rows[0].get("color_upper_bound"), Some(&Val::floats(&[0.1, 0.9, 0.8])));
    assert_eq!(rows[1].get("variant_name"), Some(&Val::String(Str::Null)));
    assert_eq!(out.at("unit.obje.change_colors[1].initial_permutations"), Some(&Val::Block(vec![])));
    assert!(actor_colours::read(&root, |_| None).is_err());
}

#[test]
fn ai_hand_markers_follow_the_converted_rig() {
    let mut src = source();
    src.hand_markers = [Some("left_hand".into()), Some("right_hand".into())];
    let (tag, _) = spartan_biped(&template_tag(), &src).unwrap();
    let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let r = defs::decode(d, &tag).unwrap();
    assert_eq!(r.at("unit.right_hand_node"), Some(&Val::text("left_hand")));
    assert_eq!(r.at("unit.left_hand_node"), Some(&Val::text("right_hand")));
}

#[test]
fn a_head_marker_binds_the_hunter_without_renaming_its_skeleton() {
    let mut src = source();
    src.nodes = names(&["pelvis", "headextend", "neck"]);
    src.head_marker_node = Some(1);
    src.hud = None;
    let (tag, losses) = spartan_biped(&template_tag(), &src).unwrap();
    let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let r = defs::decode(d, &tag).unwrap();
    assert_eq!(r.at("head_node_index"), Some(&Val::Int(1)));
    assert!(!losses.iter().any(|l| l.contains("head_node_index")));
}

fn check_character_chain(c: &Spartan, graph: &str) -> defs::Record {
    let find = |key: &TagKey| c.object.tags.iter().find(|t| t.key == *key).unwrap_or_else(|| panic!("missing {key}"));
    let hlmt = find(&c.biped.hlmt).to_store().unwrap();
    let d = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();
    let h = defs::decode(d, &hlmt.tag).unwrap();
    let expected = TagKey::new(FourCC(*b"jmad"), format!("halo3\\{graph}"));
    assert_eq!(h.at("animation"), Some(&Val::Datum(Target::Key(expected.clone()))));
    assert!(!find(&expected).to_store().unwrap().raws.is_empty());
    for (field, group) in [("render_model", b"mode"), ("collision_model", b"coll"), ("physics_model", b"phmo")] {
        let Some(Val::Ref { target: Target::Key(key), .. }) = h.at(field) else { panic!("missing {field}") };
        assert_eq!(key.group.0, *group);
        assert!(key.path.starts_with("halo3\\"));
        find(key).to_store().unwrap();
    }
    h
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and the Halo 2 disc ($H2_DISC)"]
fn disc_campaign_ai_units_have_their_own_models_and_resolved_animations() {
    let Some(path) = iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), AI_MAP).unwrap();
    let materials = crate::materials::read_globals(&mut set.main).unwrap();
    let globals = crate::materials::globals(&disc_halo2_globals(), &materials);
    for unit in AI_UNITS {
        let c = convert_ai_with(&mut set, "halo3\\", &globals, unit, None, None)
            .unwrap_or_else(|e| panic!("{}: {e}", unit.role));
        assert_eq!(c.biped.key, TagKey::new(FourCC(*b"bipd"), format!("halo3\\{}", unit.biped)));
        assert_eq!(c.biped.hud, None);
        assert!(!c.object.materials.is_empty(), "{}", unit.role);
        assert!(!c.object.tags.iter().any(|t| t.key.path.contains("\\fp\\")));
        let mut template = template_tag();
        template.key = TagKey::new(FourCC(*b"bipd"), unit.halo2_template);
        let (tag, losses) = spartan_biped(&template, &c.biped).unwrap();
        assert_eq!(tag.tree().unwrap().format, TagFormat::Halo3);
        assert!(!losses.iter().any(|l| l.contains("node_index")), "{}: {losses:?}", unit.role);
        if matches!(unit.role, "brute" | "jackal") {
            let id = set.main.find_tag(unit.biped, h3_map::FourCc::new("bipd").unwrap()).unwrap();
            let authored = set.main.read_typed(id).unwrap();
            let expected = authored.root.block("change_colors").unwrap();
            let def = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
            let decoded = defs::decode(def, &tag).unwrap();
            let Some(Val::Block(channels)) = decoded.at("unit.obje.change_colors") else { panic!() };
            if unit.role == "brute" {
                assert_eq!(decoded.at("unit.obje.default_variant"), Some(&Val::text("minor")));
            }
            let (slots, ranks) = if unit.role == "brute" { (2, 12) } else { (3, 2) };
            assert_eq!((channels.len(), expected.len()), (slots, slots));
            for (channel, source) in channels.iter().zip(expected) {
                let Some(Val::Block(actual)) = channel.get("initial_permutations") else { panic!() };
                let rows = source.block("initial_permutations").unwrap();
                assert_eq!((actual.len(), rows.len()), (ranks, ranks));
                for (out, row) in actual.iter().zip(rows) {
                    let name = set.main.string_id(row.int("variant_name").unwrap() as u32).unwrap();
                    assert_eq!(out.get("variant_name"), Some(&Val::text(name)));
                    assert_eq!(out.get("weight"), Some(&Val::Float(row.float("weight").unwrap())));
                    for key in ["color_lower_bound", "color_upper_bound"] {
                        assert_eq!(out.get(key), Some(&Val::floats(row.floats(key).unwrap())));
                    }
                }
            }
        }
        // Crewmen share the Marine rig on the disc.
        let graph = if unit.role == "crewman" { r"objects\characters\marine\marine" } else { unit.biped };
        let model = check_character_chain(&c, graph);
        let losses = &c.object.losses;
        if unit.role == "brute" {
            let Some(Val::Block(variants)) = model.at("variants") else { panic!("missing Brute variants") };
            assert_eq!(variants.len(), 12);
            assert_eq!(variants[11].get("name"), Some(&Val::text("captain_major")));
            assert!(!losses.iter().any(|(_, why)| why.contains("omitted with instanced meshes") || why.contains("instance_placements")));
            let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
            let body = defs::decode(d, &tag).unwrap();
            let Some(Val::Block(channels)) = body.at("unit.obje.change_colors") else { panic!() };
            for variant in variants {
                let rank = variant.get("name").unwrap();
                for channel in channels {
                    let Some(Val::Block(rows)) = channel.get("initial_permutations") else { panic!() };
                    assert_eq!(rows.iter().filter(|row| row.get("variant_name") == Some(rank)).count(), 1);
                }
                let Some(Val::Block(regions)) = variant.get("regions") else { panic!() };
                let attached = regions.last().unwrap();
                assert_eq!(attached.get("region"), Some(&Val::text(crate::model::instances::REGION)));
                assert!(matches!(attached.get("permutations"), Some(Val::Block(p)) if !p.is_empty()));
            }
        } else if unit.role == "jackal" {
            let Some(Val::Block(variants)) = model.at("variants") else { panic!("missing Jackal variants") };
            assert_eq!(variants.len(), 4);
            assert_eq!(variants[3].get("name"), Some(&Val::text("major")));
        }
    }
}

/// Guardian's Spartan: the `hlmt`, `coll` and `phmo` beside its models and
/// graphs, the physics model a ragdoll over several bodies, the collision's
/// materials Halo 2's, and the biped's node and marker names on its model.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and the Halo 2 disc ($H2_DISC)"]
fn disc_spartan_converts_with_its_collision_and_physics() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let halo2 = disc_halo2_globals();
    let mut set =
        h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let s = convert_spartan(&mut set, "halo3\\", &halo2).unwrap();
    check_multiplayer_armour(&check_character_chain(&s, SPARTAN_GRAPH), &[0, 0, -1, 0, 0, 0, 0, 0]);
    let groups: Vec<[u8; 4]> = s.object.tags.iter().map(|t| t.key.group.0).collect();
    for g in [b"mode", b"hlmt", b"coll", b"phmo", b"jmad"] {
        assert!(groups.contains(g), "{}: {groups:?}", FourCC(*g));
    }
    assert_eq!(s.object.tags.iter().filter(|t| &t.key.group.0 == b"mode").count(), 3);
    assert!(s.object.tags.iter().filter(|t| &t.key.group.0 == b"jmad").count() >= 20);
    let physics = s.object.losses.iter().find(|(_, w)| w.contains("physics model built")).unwrap();
    assert!(!physics.1.contains("ragdoll of 0 constraints"), "{}", physics.1);
    for (_, name) in BIPED_NODES {
        assert!(s.biped.nodes.iter().any(|n| n == name), "{name}");
    }
    for m in ["head", "right_hand", "left_hand"] {
        assert!(s.biped.markers.iter().any(|x| x == m), "{m}: {:?}", s.biped.markers);
    }
    assert_eq!(s.biped.hud.as_ref().map(|k| k.path.as_str()), Some("halo3\\ui\\chud\\spartan_h3_hud"), "the player HUD");
    eprintln!("{:#?}", s.object.losses);
}

#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs"]
fn disc_sierra_player_uses_the_campaign_body_and_hands() {
    let Some(path) = iso_path() else { return };
    let mut set = h3_map::disc::open_set(
        || std::fs::File::open(&path).map(std::io::BufReader::new), "010_jungle",
    ).unwrap();
    let numbers = spartan_numbers(&mut set).unwrap();
    let s = convert_player(&mut set, "halo3\\", &disc_halo2_globals(), &CHIEF).unwrap();
    assert_eq!(s.biped.numbers.as_ref().unwrap().standing_camera_height, numbers.standing_camera_height);
    for path in [CHIEF.biped, CHIEF.fp_hands, CHIEF.fp_body] {
        let model = TagKey::new(FourCC(*b"mode"), format!("halo3\\{path}"));
        assert!(s.object.tags.iter().any(|t| t.key == model), "{model}");
    }
    assert!(s.object.tags.iter().all(|t| !t.key.path.contains("mp_masterchief")));
    // A fresh campaign store has no multiplayer player export to supply
    // the second slot. Require every graph from both source folders.
    for folder in [FIRST_PERSON_GRAPHS, ELITE_FIRST_PERSON_GRAPHS] {
        let mut count = 0;
        for id in set.main.tags_of_group(h3_map::FourCc::new("jmad").unwrap()) {
            let Some(path) = set.main.tag_name(id).filter(|n| n.starts_with(folder)) else { continue };
            let key = first_person_graph("halo3\\", path);
            assert!(s.object.tags.iter().any(|t| t.key == key), "missing {key}");
            count += 1;
        }
        assert!(count > 0, "missing source graphs in {folder}");
    }
    assert!(s.biped.hud.is_some());
}

fn check_multiplayer_armour(model: &defs::Record, expected: &[i64]) {
    assert_eq!(model.at("variants[0].name"), Some(&Val::text("default")));
    let Some(Val::Block(regions)) = model.at("variants[0].regions") else { panic!("missing variant regions") };
    assert_eq!(regions.len(), expected.len());
    for (index, (region, &pick)) in regions.iter().zip(expected).enumerate() {
        assert_eq!(region.get("model_region"), Some(&Val::Int(index as i64)));
        let Some(Val::Block(choices)) = region.get("permutations") else { panic!("missing picks") };
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].get("runtime_model_permutation_index"), Some(&Val::Int(pick)));
        assert_eq!(choices[0].get("permutation"), Some(&Val::text(if pick == -1 { "" } else { "base" })));
        assert_eq!(choices[0].get("probability"), Some(&Val::Float(1.0)));
        if pick == -1 {
            assert_eq!(region.get("region"), Some(&Val::text("chest")));
            let Some(Val::Block(perms)) = model.at(&format!("regions[{index}].permutations")) else { panic!() };
            assert!(perms.len() > 1, "retain custom chest choices");
        }
    }
}

/// The multiplayer Elite converts on Guardian by the same chain as the
/// Spartan, from its own tags: its biped, hands and body models, collision,
/// physics and graphs; its weapons' first-person graphs are the Arbiter's
/// (`dervish`) folder, and it names the `elite` HUD.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and the Halo 2 disc ($H2_DISC)"]
fn disc_elite_converts_from_its_own_tags() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let halo2 = disc_halo2_globals();
    let mut set =
        h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let s = convert_player(&mut set, "halo3\\", &halo2, &ELITE).unwrap();
    let model = check_character_chain(&s, r"objects\characters\dervish\dervish");
    check_multiplayer_armour(&model, &[0, -1, 0, 0, 0, 2, 4, 0, 1]);
    let groups: Vec<[u8; 4]> = s.object.tags.iter().map(|t| t.key.group.0).collect();
    for g in [b"mode", b"hlmt", b"coll", b"phmo", b"jmad"] {
        assert!(groups.contains(g), "{}: {groups:?}", FourCC(*g));
    }
    let modes: Vec<&str> = s.object.tags.iter().filter(|t| &t.key.group.0 == b"mode").map(|t| t.key.path.as_str()).collect();
    for m in [ELITE.biped, ELITE.fp_hands, ELITE.fp_body] {
        assert!(modes.contains(&format!("halo3\\{m}").as_str()), "{m}: {modes:?}");
    }
    let graphs: Vec<&str> = s.object.tags.iter().filter(|t| &t.key.group.0 == b"jmad").map(|t| t.key.path.as_str()).collect();
    assert!(
        graphs.iter().any(|p| p.starts_with(&format!("halo3\\{ELITE_FIRST_PERSON_GRAPHS}"))),
        "no Arbiter first-person graph: {graphs:?}"
    );
    assert!(!graphs.iter().any(|p| p.starts_with(&format!("halo3\\{FIRST_PERSON_GRAPHS}"))), "a Spartan graph: {graphs:?}");
    assert_eq!(s.biped.hud.as_ref().map(|k| k.path.as_str()), Some("halo3\\ui\\chud\\elite_h3_hud"), "the Elite's HUD");
    eprintln!("{:#?}", s.object.losses);
}

// ---- Halo 3's numbers -------------------------------------------------------------

use h3_map::biped::{Biped, DamageInformation, DamageSection, Globals};
use tags::repo::TagFormat;

const BASE: u32 = 0x9000_0000;

/// Invented tag memory at [`BASE`].
pub(crate) struct Mem(pub Vec<u8>);

impl h3_map::tag::TagMemory for Mem {
    fn read_addr(&mut self, addr: u32, len: usize) -> h3_map::Result<Vec<u8>> {
        let off = (addr - BASE) as usize;
        Ok(self.0[off..off + len].to_vec())
    }
}

pub(crate) fn word(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

pub(crate) fn float(b: &mut [u8], at: usize, v: f32) {
    word(b, at, v.to_bits());
}

/// A block field at `at`: its element count and the address of its elements.
pub(crate) fn block(b: &mut [u8], at: usize, count: u32, elements_at: usize) {
    word(b, at, count);
    word(b, at + 4, BASE + elements_at as u32);
}

pub(crate) fn read(mem: &mut Mem, code: &str) -> h3_map::Tag {
    let def = h3_map::def::group(h3_map::FourCc::new(code).unwrap()).unwrap();
    h3_map::tag::read_root(mem, h3_map::TagId::new(0, 1), BASE, def).unwrap()
}

/// An invented Halo 3 `bipd`: the retail numbers of the research note's
/// table where it records them, flags that name both games' bits and
/// Halo 3's alone, the extension's and the animation fields.
pub(crate) fn h3_biped() -> Biped {
    let mut b = vec![0u8; 0x4e0 + 2 * 0x60];
    b[0xfc..0xfe].copy_from_slice(&7u16.to_be_bytes());
    float(&mut b, 0x194, 4.5); // stunned_movement_threshold
    float(&mut b, 0x30c, 1.25); // moving_turning_speed
    word(&mut b, 0x310, 1 | 1 << 6 | 1 << 8 | 1 << 10); // biped_flags
    float(&mut b, 0x314, 0.5); // stationary_turning_threshold
    float(&mut b, 0x318, 3.08);
    float(&mut b, 0x31c, 0.6);
    float(&mut b, 0x320, 0.1);
    float(&mut b, 0x324, 0.5);
    float(&mut b, 0x328, 3.8);
    float(&mut b, 0x32c, 10.0);
    float(&mut b, 0x334, 1.7);
    float(&mut b, 0x338, 0.63);
    float(&mut b, 0x33c, 0.41);
    float(&mut b, 0x340, 0.25);
    float(&mut b, 0x344, 0.26);
    float(&mut b, 0x348, 1.57);
    float(&mut b, 0x34c, 0.75);
    float(&mut b, 0x350, 0.53);
    float(&mut b, 0x354, 0.5);
    float(&mut b, 0x358, 0.13);
    float(&mut b, 0x36c, 0.875);
    float(&mut b, 0x370, 5.0);
    word(&mut b, 0x38c, 1 | 1 << 2 | 1 << 7); // biped_flags_2
    float(&mut b, 0x390, 0.725);
    float(&mut b, 0x394, 0.5);
    float(&mut b, 0x398, 0.175);
    float(&mut b, 0x39c, 125.0);
    block(&mut b, 0x3b8, 2, 0x4e0);
    float(&mut b, 0x3d0, 0.8727);
    float(&mut b, 0x3ec, 0.6428);
    float(&mut b, 0x400, 0.9);
    float(&mut b, 0x404, 0.5);
    float(&mut b, 0x408, 0.25);
    float(&mut b, 0x40c, 2.0);
    float(&mut b, 0x420, 2.25);
    float(&mut b, 0x438, 0.5);
    word(&mut b, 0x43c, 1);
    float(&mut b, 0x4b0, 0.33);
    float(&mut b, 0x4c4, 0.1);
    float(&mut b, 0x4dc, 0.75);
    let tag = read(&mut Mem(b), "bipd");
    Biped::from_tag(&tag).unwrap()
}

fn template_tag() -> tags::repo::LooseTag {
    let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let mut r = defs::default_record(d);
    r.set("flags", Val::Flags(1 << 1 | 1 << 4)).unwrap();
    r.set("unit.camera_marker_name", Val::text("head")).unwrap();
    defs::encode(d, TagKey::new(FourCC(*b"bipd"), HALO2_PLAYER), &r, Region::Metadata).unwrap()
}

pub(crate) fn float_at(r: &defs::Record, path: &str) -> f32 {
    match r.at(path) {
        Some(Val::Float(v)) => *v,
        other => panic!("{path}: {other:?}"),
    }
}

/// Halo 3's flag bits land on Halo 2's bit of the same name (Halo 3's bit
/// 8 is Halo 2's 9), Halo 2's other bits stay the template's, and a Halo 3
/// bit with no Halo 2 name is a named loss.
#[test]
fn biped_flags_land_on_halo_2_s_bits_by_name() {
    let (flags, lost) = biped_flags(1 | 1 << 6 | 1 << 8 | 1 << 10 | 1 << 12, 1 << 1 | 1 << 4);
    assert_eq!(flags, 1 | 1 << 1 | 1 << 4 | 1 << 9 | 1 << 11);
    assert_eq!(lost, ["random_speed_increase", "snaps_turns"]);
    let (flags, lost) = biped_flags(0, 1 | 1 << 9);
    assert_eq!((flags, lost.len()), (0, 0), "a clear Halo 3 bit clears Halo 2's of that name");
}

/// Halo 3's numbers land in Halo 2's retail fields of the same name, the
/// flag bits Halo 2 lacks and the animation fields in the extension.
#[test]
fn a_biped_s_numbers_land_in_the_retail_fields_and_the_extension() {
    let b = h3_biped();
    let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let mut r = defs::default_record(d);
    r.set("flags", Val::Flags(1 << 1 | 1 << 4)).unwrap();
    let losses = biped_numbers(&mut r, &b).unwrap();
    assert_eq!(r.at("unit.default_team"), Some(&Val::Enum(7)));
    for (path, want) in [
        ("moving_turning_speed", 1.25),
        ("stationary_turning_threshold", 0.5),
        ("cosine_stationary_turning_threshold", 0.875),
        ("jump_velocity", 3.08),
        ("maximum_soft_landing_time", 0.6),
        ("maximum_hard_landing_time", 0.1),
        ("minimum_soft_landing_velocity", 0.5),
        ("minimum_hard_landing_velocity", 3.8),
        ("maximum_hard_landing_velocity", 10.0),
        ("death_hard_landing_velocity", 0.0),
        ("stun_duration", 1.7),
        ("crouch_transition_time", 0.25),
        ("crouch_transition_velocity", 5.0),
        ("unit.stunned_movement_threshold", 4.5),
        ("height_standing", 0.725),
        ("height_crouching", 0.5),
        ("radius", 0.175),
        ("mass", 125.0),
        ("maximum_slope_angle", 0.8727),
        ("cosine_maximum_slope_angle", 0.6428),
        ("maximum_velocity", 2.25),
        ("crouch_velocity_modifier", 0.5),
        ("climb_inflection_angle", 0.9),
        ("airborne_reaction_time_scale", 0.5),
        ("ground_adhesion_velocity_scale", 0.25),
        ("gravity_scale", 2.0),
        ("ground_normal_dampening", 0.33),
        ("foot_roll_maximum", 0.1),
        ("pivot_offset_dampening", 0.75),
    ] {
        assert_eq!(float_at(&r, path), want, "{path}");
    }
    assert_eq!(r.at("flags"), Some(&Val::Flags(1 | 1 << 1 | 1 << 4 | 1 << 9 | 1 << 11)));
    assert_eq!(r.at("physics_flags"), Some(&Val::Flags(0b101)), "biped_flags_2 bits 0 to 6");
    assert_eq!(r.at("h3_flags_2"), Some(&Val::Flags(1)), "bit 7 is the extension's bit 0");
    assert_eq!(r.at("flying_flags"), Some(&Val::Flags(1)));
    assert!(losses.iter().any(|l| l == "biped_flags with no Halo 2 bit: random_speed_increase"), "{losses:?}");
}

/// The retail Elite template's vertical scale is 0.75. The two games'
/// multiplayer eye heights coincide, so use distinct heights as well.
#[test]
fn the_camera_comes_from_the_source_biped() {
    let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let template = template_tag();
    let mut r = defs::decode(d, &template).unwrap();
    r.set("standing_camera_height", Val::Float(0.62)).unwrap();
    r.set("crouching_camera_height", Val::Float(0.45)).unwrap();
    r.set("camera_vertical_movement_scale", Val::Float(0.75)).unwrap();
    let template = defs::encode(d, template.key, &r, Region::Metadata).unwrap();
    let mut src = source();
    src.numbers = Some(h3_biped());
    let (tag, _) = spartan_biped(&template, &src).unwrap();
    let root = &tag.tree().unwrap().nodes[0].bytes;
    let camera: [f32; 9] = std::array::from_fn(|i| {
        let at = 0x218 + 4 * i;
        f32::from_le_bytes(root[at..at + 4].try_into().unwrap())
    });
    assert_eq!(camera, [0.63, 0.41, 0.25, 0.26, 1.57, 0.75, 0.53, 0.5, 0.13]);
}

/// The written `bipd` is in Halo 3's format (the `bipd·h3` marker), reads
/// back its extension, and names the melee damage effects and body
/// materials it was given.
#[test]
fn spartan_biped_carries_halo_3_s_numbers_and_the_marker() {
    let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let mut src = source();
    src.numbers = Some(h3_biped());
    let jpt = TagKey::new(FourCC(*b"jpt!"), "halo3\\objects\\characters\\masterchief\\melee");
    src.melee = vec![("unit.melee_damage", jpt.clone())];
    src.materials = (Some("hard_metal_thin_hum_masterchief".to_owned()), None);
    let (tag, losses) = spartan_biped(&template_tag(), &src).unwrap();
    assert_eq!(tag.tree().unwrap().format, TagFormat::Halo3, "bipd·h3");
    let r = defs::decode(d, &tag).unwrap();
    assert_eq!(float_at(&r, "gravity_scale"), 2.0);
    assert_eq!(float_at(&r, "jump_velocity"), 3.08);
    assert_eq!(r.at("h3_flags_2"), Some(&Val::Flags(1)));
    match r.at("unit.melee_damage") {
        Some(Val::Ref { target: Target::Key(k), .. }) => assert_eq!(*k, jpt),
        v => panic!("melee {v:?}"),
    }
    assert!(
        matches!(r.at("living_global_material_name"), Some(Val::String(Str::Text(m))) if m == "hard_metal_thin_hum_masterchief")
    );
    assert!(losses.iter().any(|l| l.contains("random_speed_increase")), "{losses:?}");
}

/// A melee slot Halo 3 leaves empty (the multiplayer Spartan's
/// `melee_damage`: retail `mp_masterchief` names none, and none for the
/// landing or flurry blow) is written empty over the template's. Halo 2's
/// hit test `0xcf3d0` takes the unit's `melee_damage` when the held weapon
/// names no blow (a Mongoose or Ghost driver's horn or gun), so the Halo 2
/// player's left in place would land Halo 2's melee, a kill, from a seat
/// Halo 3 gives no melee.
#[test]
fn a_melee_slot_halo_3_leaves_empty_is_written_empty_over_the_template_s() {
    let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let mut t = defs::decode(d, &template_tag()).unwrap();
    let theirs = TagKey::new(FourCC(*b"jpt!"), "objects\\characters\\masterchief\\melee");
    for path in ["unit.melee_damage", "unit.landing_melee_damage", "unit.flurry_melee_damage", "unit.boarding_melee_damage"] {
        t.set(path, Val::Ref { group: FourCC(*b"jpt!").as_u32(), target: Target::Key(theirs.clone()) }).unwrap();
    }
    let template = defs::encode_as(d, template_tag().key.clone(), &t, tags::repo::Region::Metadata, TagFormat::Halo2).unwrap();
    let boarding = TagKey::new(FourCC(*b"jpt!"), "halo3\\objects\\characters\\masterchief\\boarding_melee");
    let mut src = source();
    src.melee = vec![("unit.boarding_melee_damage", boarding.clone())];
    src.melee_empty = vec!["unit.melee_damage", "unit.landing_melee_damage", "unit.flurry_melee_damage"];
    let (tag, losses) = spartan_biped(&template, &src).unwrap();
    let r = defs::decode(d, &tag).unwrap();
    for path in ["unit.melee_damage", "unit.landing_melee_damage", "unit.flurry_melee_damage"] {
        assert!(matches!(r.at(path), Some(Val::Ref { target: Target::Null, .. })), "{path}: {:?}", r.at(path));
        assert!(losses.iter().any(|l| l.starts_with(path)), "{path}: {losses:?}");
    }
    match r.at("unit.boarding_melee_damage") {
        Some(Val::Ref { target: Target::Key(k), .. }) => assert_eq!(*k, boarding, "a named slot is Halo 3's"),
        v => panic!("boarding {v:?}"),
    }
}

/// Halo 3's damage information lands in the Halo 2 `new_damage_info`
/// fields of the same name, its flag bits 9 to 14 in the `hlmt` extension.
#[test]
fn damage_information_lands_in_new_damage_info() {
    let info = DamageInformation {
        flags: 1 | 1 << 9 | 1 << 11 | 1 << 16,
        indirect_material: 0,
        shield_material: 0,
        maximum_vitality: 45.0,
        minimum_stun_damage: 1.0,
        stun_time: 10.0,
        recharge_time: 5.0,
        recharge_fraction: 0.5,
        maximum_shield_vitality: 70.0,
        shield_minimum_stun_damage: 2.0,
        shield_stun_time: 5.0,
        shield_recharge_time: 2.0,
        shield_damaged_threshold: 0.25,
        shield_recharge_velocity: 0.5,
        health_recharge_velocity: 0.2,
        sections: vec![DamageSection {
            name: 7,
            flags: 1 | 1 << 9,
            vitality_percentage: 1.0,
            stun_time: 3.0,
            recharge_time: 4.0,
            runtime_recharge_velocity: 0.1,
            instant_responses: vec![
                h3_map::biped::InstantResponse {
                    response_type: 2,
                    constraint_damage_type: 1,
                    flags: 1 | 1 << 18 | 1 << 26,
                    damage_threshold: 0.5,
                    region: 11,
                    new_state: 4,
                    effect_marker_name: 12,
                    response_delay: 0.75,
                    skip_fraction: 0.25,
                    total_damage_threshold: 9.0,
                    secondary_region: 13,
                    references: vec!["generic_transition_effect"],
                    ..Default::default()
                },
                Default::default(),
            ],
        }],
        collision_reporting_type: 8,
        response_reporting_type: 5,
        shield_effects: vec!["shield_depleted_effect"],
    };
    let d = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();
    let mut r = defs::default_record(d);
    let materials = DamageMaterials { shield: Some(("energy_shield_thin".to_owned(), 41)), indirect: None };
    let losses = damage_information(&mut r, &info, &["head".to_owned()], &materials, &|sid| match sid {
        11 => "hull".to_owned(),
        12 => "fx_marker".to_owned(),
        13 => "other".to_owned(),
        _ => String::new(),
    })
    .unwrap();
    let Some(Val::Block(b)) = r.at("new_damage_info") else { panic!("{:?}", r.at("new_damage_info")) };
    assert_eq!(b.len(), 1);
    let e = &b[0];
    for (path, want) in [
        ("maximum_vitality", 45.0),
        ("minimum_stun_damage", 1.0),
        ("stun_time", 10.0),
        ("recharge_time", 5.0),
        ("recharge_fraction", 0.5),
        ("maximum_shield_vitality", 70.0),
        ("shield_minimum_stun_damage", 2.0),
        ("shield_stun_time", 5.0),
        ("shield_recharge_time", 2.0),
        ("shield_damaged_threshold", 0.25),
        ("shield_recharge_velocity", 0.5),
        ("health_recharge_velocity", 0.2),
    ] {
        assert_eq!(float_at(e, path), want, "{path}");
    }
    assert_eq!(e.at("flags"), Some(&Val::Flags(1)));
    // The shield's material by name and element, for Halo 2's damage table;
    // no indirect material is element -1, not element 0.
    assert!(matches!(e.at("shield_global_material_name"), Some(Val::String(Str::Text(n))) if n == "energy_shield_thin"));
    assert_eq!(e.at("shield_global_material_index"), Some(&Val::Int(41)));
    assert_eq!(e.at("indirect_global_material_index"), Some(&Val::Int(-1)));
    let Some(Val::Block(s)) = e.at("damage_sections") else { panic!("sections") };
    assert_eq!(s.len(), 1);
    assert!(matches!(s[0].at("name"), Some(Val::String(Str::Text(n))) if n == "head"));
    assert_eq!(float_at(&s[0], "stun_time"), 3.0);
    assert_eq!(float_at(&s[0], "runtime_recharge_velocity"), 0.1);
    assert_eq!(r.at("h3_damage_flags"), Some(&Val::Flags(0b101)), "bits 9 and 11, kept from bit 0");
    assert!(losses.iter().any(|l| l.contains("flag bits 0x10000")), "{losses:?}");
    assert!(losses.iter().any(|l| l.contains("damage section 0")), "{losses:?}");
    // The reporting types: Halo 3's magnum is Halo 2's magnum pistol; the mauler has no Halo 2 name,
    // so Halo 2's field keeps its default and Halo 3's number is in the extension.
    assert_eq!(e.at("response_damage_reporting_type"), Some(&Val::Enum(5)));
    assert_eq!(e.at("collision_damage_reporting_type"), Some(&Val::Enum(0)));
    assert_eq!(r.at("h3_collision_damage_reporting_type"), Some(&Val::Int(8)));
    assert_eq!(r.at("h3_response_damage_reporting_type"), Some(&Val::Int(5)));
    assert!(losses.iter().any(|l| l.contains("collision damage reporting type mauler")), "{losses:?}");
    assert!(!losses.iter().any(|l| l.contains("response damage reporting type")), "{losses:?}");
    assert!(losses.iter().any(|l| l.contains("shield_depleted_effect")), "{losses:?}");
    // The section's instant responses are Halo 2's own.
    let Some(Val::Block(ir)) = s[0].at("instant_responses") else { panic!("instant responses") };
    assert_eq!(ir.len(), 2);
    assert_eq!(ir[0].at("response_type"), Some(&Val::Enum(2)));
    assert_eq!(ir[0].at("constraint_damage_type"), Some(&Val::Enum(1)));
    assert_eq!(ir[0].at("new_state"), Some(&Val::Enum(4)));
    assert_eq!(ir[0].at("flags"), Some(&Val::Flags(1)), "bit 18 and 26 have no Halo 2 bit");
    assert_eq!(float_at(&ir[0], "damage_threshold"), 0.5);
    assert_eq!(float_at(&ir[0], "response_delay"), 0.75);
    assert_eq!(float_at(&ir[0], "skip_fraction"), 0.25);
    assert_eq!(float_at(&ir[0], "total_damage_threshold"), 9.0);
    assert!(matches!(ir[0].at("region"), Some(Val::String(Str::Text(n))) if n == "hull"));
    assert!(matches!(ir[0].at("effect_marker_name"), Some(Val::String(Str::Text(n))) if n == "fx_marker"));
    let lost = losses.join("\n");
    assert!(lost.contains("instant response 0: flag bits 0x4040000"), "{lost}");
    assert!(lost.contains("generic_transition_effect"), "{lost}");
    assert!(lost.contains("secondary region \"other\""), "{lost}");
    assert!(!lost.contains("instant response 1"), "an empty response loses nothing: {lost}");
}

/// Halo 2's damage reporting types are matched to Halo 3's by name.
#[test]
fn reporting_types_match_by_name() {
    use crate::characters::{reporting_type, H2_REPORTING_TYPES, H3_REPORTING_TYPES};
    assert_eq!(reporting_type(0), (Some(0), None));
    assert_eq!(reporting_type(5), (Some(5), None), "magnum is the magnum pistol");
    assert_eq!(reporting_type(8), (None, Some("mauler")));
    assert_eq!(reporting_type(45), (Some(34), None), "spectre_gunner");
    assert_eq!(reporting_type(44), (Some(33), None), "spectre is the driver");
    assert_eq!(reporting_type(200).0, None);
    assert_eq!((H2_REPORTING_TYPES.len(), H3_REPORTING_TYPES.len()), (42, 61));
}

/// Both multiplayer bipeds on Guardian: the retail values the research
/// note records (docs/games/h3/notes/2026-12-06-h3-bipeds-research.md,
/// "Retail data") are in the retail fields and the extension of the
/// converted `bipd` and in the `new_damage_info` of its `hlmt`, both in
/// Halo 3's format; the player globals sheet carries the `matg`'s.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and the Halo 2 disc ($H2_DISC)"]
fn disc_both_bipeds_carry_the_retail_numbers() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let halo2 = disc_halo2_globals();
    let mut set =
        h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let near = |got: f32, want: f32, what: &str| assert!((got - want).abs() < 1e-3, "{what}: {got} != {want}");
    let bd = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let hd = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();
    let jd = Defs::builtin().group(FourCC(*b"jpt!")).unwrap();
    for (who, p) in [("the Spartan", SPARTAN), ("the Elite", ELITE)] {
        let c = convert_player(&mut set, "halo3\\", &halo2, &p).unwrap();
        let (tag, _) = spartan_biped(&template_tag(), &c.biped).unwrap();
        assert_eq!(tag.tree().unwrap().format, TagFormat::Halo3, "{who}: bipd·h3");
        let r = defs::decode(bd, &tag).unwrap();
        for (path, want) in [
            ("jump_velocity", 3.08),
            ("maximum_soft_landing_time", 0.6),
            ("maximum_hard_landing_time", 0.1),
            ("minimum_soft_landing_velocity", 0.5),
            ("minimum_hard_landing_velocity", 3.8),
            ("maximum_hard_landing_velocity", 10.0),
            ("death_hard_landing_velocity", 0.0),
            ("stun_duration", 1.7),
            ("standing_camera_height", 0.62),
            ("crouching_camera_height", 0.45),
            ("camera_vertical_movement_scale", 0.5),
            ("crouch_transition_velocity", 5.0),
            ("height_standing", 0.725),
            ("height_crouching", 0.5),
            ("radius", 0.175),
            ("mass", 125.0),
            ("maximum_slope_angle", 50f32.to_radians()),
            ("airborne_reaction_time_scale", 0.0),
            ("ground_adhesion_velocity_scale", 0.0),
            ("gravity_scale", 0.0),
        ] {
            near(float_at(&r, path), want, &format!("{who} {path}"));
        }
        assert!(!c.biped.melee.is_empty(), "{who}: its melee damage effects convert");
        let hlmt = c.object.tags.iter().find(|t| &t.key.group.0 == b"hlmt").unwrap().to_store().unwrap();
        assert_eq!(hlmt.tag.tree().unwrap().format, TagFormat::Halo3, "{who}: hlmt·h3");
        let h = defs::decode(hd, &hlmt.tag).unwrap();
        assert_eq!(h.at("lod_distances"), Some(&Val::floats(&[0.0, 0.0, 0.0, 0.0, 10.0])));
        let Some(Val::Block(b)) = h.at("new_damage_info") else { panic!("{who}: no damage information") };
        assert_eq!(b.len(), 1, "{who}");
        for (path, want) in [
            ("maximum_vitality", 45.0),
            ("maximum_shield_vitality", 70.0),
            ("recharge_time", 5.0),
            ("shield_recharge_time", 2.0),
            ("health_recharge_velocity", 0.2),
            ("shield_recharge_velocity", 0.5),
            ("stun_time", 10.0),
            ("shield_stun_time", 5.0),
        ] {
            near(float_at(&b[0], path), want, &format!("{who} {path}"));
        }
        for t in c.object.tags.iter().filter(|t| &t.key.group.0 == b"jpt!") {
            let j = defs::decode(jd, &t.to_store().unwrap().tag).unwrap();
            assert!(j.at("h3_flags").is_some(), "{who}: {} carries the jpt! extension", t.key);
        }
    }
    let sheet = crate::player_globals::convert_globals(&mut set, "halo3\\", &halo2).unwrap();
    let out = sheet.tags.iter().find(|t| &t.key.group.0 == b"matg").unwrap().to_store().unwrap();
    assert_eq!(out.tag.tree().unwrap().format, TagFormat::Halo3, "matg·h3");
    let m = defs::decode(Defs::builtin().group(FourCC(*b"matg")).unwrap(), &out.tag).unwrap();
    let Some(Val::Block(info)) = m.at("player_information") else { panic!("player information") };
    assert_eq!(info[0].at("first_person_idle_time"), Some(&Val::floats(&[15.0, 45.0])));
    near(float_at(&info[0], "first_person_skip_fraction"), 0.75, "skip idle pose");
    near(float_at(&m, "h3_stun_movement_penalty"), 0.8, "stun movement penalty");
    near(float_at(&m, "h3_stun_jumping_penalty"), 1.0, "jumping penalty"); // retail, as h3_map's biped_tests read it
    near(float_at(&m, "h3_airborne_acceleration"), 1.05, "airborne acceleration");
    let Some(Val::Block(mv)) = m.at("h3_biped_movement") else { panic!("the Spartan's movement table") };
    assert_eq!(mv.len(), 1);
    assert!(float_at(&mv[0], "jump_velocity") > 0.0, "the Spartan jumps");
    let Some(Val::Block(c)) = m.at("player_control") else { panic!("player control") };
    near(float_at(&c[0], "seconds_to_start"), 4.0, "seconds_to_start");
    near(float_at(&c[0], "seconds_to_full_speed"), 0.8, "seconds_to_full_speed");
    near(float_at(&c[0], "decay_rate"), 2.0, "decay_rate");
    near(float_at(&c[0], "full_speed_multiplier"), 1.0, "full_speed_multiplier");
    let Some(Val::Block(f)) = m.at("falling_damage") else { panic!("falling damage") };
    near(float_at(&f[0], "maximum_falling_distance"), 14.0, "maximum_falling_distance");
    let Some(Val::Block(t)) = m.at("damage_table") else { panic!("damage table") };
    assert_eq!(t.len(), 2, "two damage tables");
    let Some(Val::Block(g)) = t[0].at("damage_groups") else { panic!("damage groups") };
    assert_eq!(g.len(), 21, "damage groups");
}

/// The globals of an invented `matg`: one element of each player block
/// and a damage table of one group with one armour modifier.
pub(crate) fn matg_globals() -> Globals {
    let (pi, pc, fd, dt, dg, am) = (0x554, 0x614, 0x69c, 0x714, 0x720, 0x730);
    let mut b = vec![0u8; 0x738];
    block(&mut b, 0x158, 1, pi);
    block(&mut b, 0x104, 1, pc);
    block(&mut b, 0x170, 1, fd);
    block(&mut b, 0xd4, 1, dt);
    float(&mut b, pi, 1.5); // walking_speed
    float(&mut b, pi + 0x4, 2.25);
    float(&mut b, pi + 0x10, 9.6);
    float(&mut b, pi + 0x24, 1.05);
    float(&mut b, pi + 0x34, 0.8);
    float(&mut b, pi + 0x38, 0.7);
    float(&mut b, pi + 0x3c, 1.0);
    float(&mut b, pi + 0x40, 0.5);
    float(&mut b, pi + 0x44, 3.0);
    float(&mut b, pi + 0x48, 12.5);
    float(&mut b, pi + 0x4c, 37.0);
    float(&mut b, pi + 0x50, 0.625);
    float(&mut b, pc + 0x20, 4.0);
    float(&mut b, pc + 0x24, 0.8);
    float(&mut b, pc + 0x28, 2.0);
    float(&mut b, pc + 0x2c, 1.0);
    float(&mut b, fd, 6.0);
    float(&mut b, fd + 4, 10.0);
    word(&mut b, fd + 0x18 + 12, 0x0001_0002); // jumping_damage
    float(&mut b, fd + 0x58, 14.0);
    float(&mut b, fd + 0x6c, 9.479);
    float(&mut b, fd + 0x70, 6.205);
    float(&mut b, fd + 0x74, 8.011);
    block(&mut b, dt, 1, dg);
    word(&mut b, dg, 0x41);
    block(&mut b, dg + 4, 1, am);
    word(&mut b, am, 0x42);
    float(&mut b, am + 4, 0.75);
    let tag = read(&mut Mem(b), "matg");
    Globals::from_tag(&tag).unwrap()
}

/// The biped's converted `foot` is its material effects; with none the
/// template's stand.
#[test]
fn spartan_biped_takes_its_converted_footsteps() {
    let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let r = defs::default_record(d);
    let template = defs::encode(d, TagKey::new(FourCC(*b"bipd"), HALO2_PLAYER), &r, Region::Metadata).unwrap();
    let mut src = source();
    let foot = TagKey::new(FourCC(*b"foot"), "halo3\\globals\\mp_masterchief_foot");
    src.foot = Some(foot.clone());
    let (tag, _) = spartan_biped(&template, &src).unwrap();
    let out = defs::decode(d, &tag).unwrap();
    match out.at("unit.obje.material_effects") {
        Some(Val::Ref { target: Target::Key(k), .. }) => assert_eq!(*k, foot),
        v => panic!("material effects {v:?}"),
    }
    src.foot = None;
    let (tag, _) = spartan_biped(&template, &src).unwrap();
    let out = defs::decode(d, &tag).unwrap();
    assert!(!matches!(out.at("unit.obje.material_effects"), Some(Val::Ref { target: Target::Key(k), .. }) if *k == foot));
}

/// The damage information's shield and indirect materials resolve to the
/// element of the conversion's globals list (Halo 2's names, then Halo
/// 3's): Halo 3's own where it has the name; an empty name is none, and a
/// name nowhere in the list is an error.
#[test]
fn damage_materials_resolve_to_the_globals_elements() {
    let globals: Vec<String> = ["default_material", "energy_shield_thin", "hard_metal_thin", "energy_shield_thin"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let names = |sid: u32| match sid {
        1 => "energy_shield_thin".to_owned(),
        2 => "metal_thin".to_owned(),
        3 => "no_such_material".to_owned(),
        _ => String::new(),
    };
    let info = |shield: u32, indirect: u32| DamageInformation {
        flags: 0,
        indirect_material: indirect,
        shield_material: shield,
        maximum_vitality: 0.0,
        minimum_stun_damage: 0.0,
        stun_time: 0.0,
        recharge_time: 0.0,
        recharge_fraction: 0.0,
        maximum_shield_vitality: 0.0,
        shield_minimum_stun_damage: 0.0,
        shield_stun_time: 0.0,
        shield_recharge_time: 0.0,
        shield_damaged_threshold: 0.0,
        shield_recharge_velocity: 0.0,
        health_recharge_velocity: 0.0,
        sections: Vec::new(),
        ..Default::default()
    };
    let m = DamageMaterials::of(&info(1, 2), &names, &globals).unwrap();
    // Halo 3's own element (the last match), and the alias of a name only Halo 3's table knows.
    assert_eq!(m.shield, Some(("energy_shield_thin".to_owned(), 3)));
    assert_eq!(m.indirect, Some(("hard_metal_thin".to_owned(), 2)));
    assert_eq!(DamageMaterials::of(&info(0, 0), &names, &globals).unwrap(), DamageMaterials::default());
    assert!(DamageMaterials::of(&info(3, 0), &names, &globals).is_err());
}

/// A player's `hlmt` names Halo 2's own camouflage shader and, with damage
/// information, its shield and overshield shaders and shield effects; the
/// Spartan and the Elite each take their own, the Spartan's has no damaged
/// effect, and any other player takes none.
#[test]
fn a_player_s_hlmt_names_halo_2_s_camouflage_and_overshield_looks() {
    let d = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();
    let mut r = defs::default_record(d);
    let e = defs::default_record(d.child("new_damage_info").unwrap());
    r.set("new_damage_info", Val::Block(vec![e])).unwrap();
    let mut refs = h1_store::Refs::new();
    let looks = shield_looks(&SPARTAN).expect("the Spartan has looks");
    assert_eq!(looks, &SPARTAN_LOOKS);
    apply_shield_looks(&mut r, &mut refs, looks, true).unwrap();
    let tag = |refs: &mut h1_store::Refs, g: &[u8; 4], p: &str| Val::tag(FourCC(*g), refs.id(&TagKey::new(FourCC(*g), p)));
    for (path, g, p) in [
        ("active_camo_shader", b"shad", "objects\\characters\\masterchief\\shaders\\active_camo"),
        ("new_damage_info[0].overshield_shader", b"shad", "objects\\characters\\masterchief\\shaders\\materchief_overshield"),
        ("new_damage_info[0].overshield_first_person_shader", b"shad", "objects\\characters\\masterchief\\shaders\\materchief_overshield_fp"),
        ("new_damage_info[0].shield_damaged_shader", b"shad", "objects\\characters\\masterchief\\shaders\\materchief_plasma_shield"),
        ("new_damage_info[0].shield_recharging_effect", b"effe", "effects\\objects\\characters\\masterchief\\shield_recharge"),
    ] {
        let want = tag(&mut refs, g, p);
        assert_eq!(r.at(path), Some(&want), "{path}");
    }
    // The Spartan's own template names no damaged effect; the Elite's does.
    assert!(SPARTAN_LOOKS.damaged_effect.is_none() && ELITE_LOOKS.damaged_effect.is_some());
    assert_eq!(shield_looks(&ELITE), Some(&ELITE_LOOKS));
    // Without damage information only the camouflage shader is written.
    let mut bare = defs::default_record(d);
    apply_shield_looks(&mut bare, &mut refs, &ELITE_LOOKS, false).unwrap();
    let want = tag(&mut refs, b"shad", "objects\\characters\\elite\\shaders\\active_camo");
    assert_eq!(bare.at("active_camo_shader"), Some(&want));
}

#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs"]
fn disc_sierra_actors_use_their_own_models_and_no_player_resources() {
    actor_models(
        "010_jungle",
        CRATER_ACTORS.into_iter().chain(JUNGLE_ACTORS).chain([JACKAL_ACTOR]),
    );
}

#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs"]
fn disc_workertown_actors_use_their_own_models_and_no_player_resources() {
    actor_models("050_floodvoi", WORKERTOWN_ACTORS.into_iter().chain(WORKERTOWN_REINFORCEMENTS).chain(FLOODGATE_ACTORS));
}

fn actor_models(stem: &str, actors: impl IntoIterator<Item = Character<'static>>) {
    let Some(path) = iso_path() else { return };
    let mut set = h3_map::disc::open_set(
        || std::fs::File::open(&path).map(std::io::BufReader::new), stem,
    ).unwrap();
    let materials = crate::materials::read_globals(&mut set.main).unwrap();
    let globals = crate::materials::globals(&disc_halo2_globals(), &materials);
    for unit in actors {
        let name = unit.biped();
        let s = convert_character(&mut set, "halo3\\", &globals, unit, None, None)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(s.biped.key.path, format!("halo3\\{name}"));
        assert!(s.biped.hud.is_none());
        if name == MONITOR_BIPED {
            assert!(s.object.losses.iter().any(|(_, w)| w.contains("one rigid shell")));
        }
        assert!(s.object.tags.iter().any(|t| t.key == s.biped.hlmt));
        assert!(s.object.tags.iter().any(|t| t.key == s.biped.mode));
        for g in [b"jmad", b"coll", b"phmo"] {
            assert!(s.object.tags.iter().any(|t| &t.key.group.0 == g), "{name}: {}", FourCC(*g));
        }
        assert!(s.object.tags.iter().all(|t| !t.key.path.contains("\\fp\\") && !t.key.path.contains("\\fp_body\\")));
    }
}

#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs"]
fn disc_control_room_actors_use_their_own_models_and_no_player_resources() {
    actor_models("120_halo", CONTROL_ROOM_ACTORS);
}

#[test]
fn control_room_monitor_uses_its_native_sentinel_team_only() {
    let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let mut r = defs::default_record(d);
    r.set("unit.default_team", Val::Enum(5)).unwrap();
    let monitor = CONTROL_ROOM_ACTORS[2].biped();
    let key = TagKey::new(FourCC(*b"bipd"), monitor);
    let template = defs::encode(d, key.clone(), &r, Region::Metadata).unwrap();
    let mut src = source();
    let mut b = h3_biped();
    b.default_team = 8;
    src.numbers = Some(b);
    assert!(spartan_biped(&template, &src).is_err());
    src.key = TagKey::new(FourCC(*b"bipd"), format!("halo3\\{monitor}"));
    assert!(spartan_biped(&template_tag(), &src).is_err());
    let (tag, _) = spartan_biped(&template, &src).unwrap();
    assert_eq!(defs::decode(d, &tag).unwrap().at("unit.default_team"), Some(&Val::Enum(5)));
    r.set("unit.default_team", Val::Enum(2)).unwrap();
    let wrong = defs::encode(d, key, &r, Region::Metadata).unwrap();
    assert!(spartan_biped(&wrong, &src).is_err());
}

#[test]
fn coop_seats_play_chief_arbiter_and_two_elites() {
    assert_eq!(h3_coop_seat_body(0), CHIEF.biped);
    assert_eq!(h3_coop_seat_body(1), ARBITER_SEAT_BIPED);
    assert_eq!(h3_coop_seat_body(2), ELITE.biped);
    assert_eq!(h3_coop_seat_body(3), ELITE.biped);
    assert_eq!(h3_coop_seat_body(4), ELITE.biped);
    assert_eq!(
        [0, 1, 4, 4].map(coop_seat_role),
        [Some("chief"), Some("arbiter"), Some("elite"), Some("elite")]
    );
    assert_eq!(coop_seat_role(2), None);
}

/// A Halo 3 model's aim targets become Halo 2's `hlmt` targets, which the
/// target search resolves by marker: without them nothing turns the reticle
/// red, pulls it or bends the shot.
#[test]
fn model_targets_land_in_the_hlmt_targets_block() {
    use h3_map::biped::ModelTarget;
    let body = ModelTarget {
        marker: 1,
        size: 0.35,
        cone_angle: 0.0,
        damage_section_index: 0,
        variant_index: -1,
        targeting_relevance: 1.0,
        lock_on_flags: 0x2 | 1 << 5,
        lock_on_distance: 15.0,
    };
    let head = ModelTarget { marker: 2, size: 0.1, cone_angle: 2.5, damage_section_index: 1, lock_on_flags: 0x6, ..body };
    let gone = ModelTarget { marker: 3, ..body };
    let wide = ModelTarget { marker: 1, damage_section_index: 9, variant_index: 2, ..body };
    let d = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();

    let mut r = defs::default_record(d);
    let markers = names(&["body", "head", "vanished"]);
    let model = names(&["body", "head"]);
    let losses = model_targets(&mut r, &[body, head, gone], &markers, &model, 2).unwrap();
    assert_eq!(r.at("targets[0].marker"), Some(&Val::text("body")));
    assert_eq!(r.at("targets[0].radius"), Some(&Val::Float(0.35)));
    assert_eq!(r.at("targets[0].weight"), Some(&Val::Float(1.0)));
    assert_eq!(r.at("targets[0].lock_on_distance"), Some(&Val::Float(15.0)));
    assert_eq!(r.at("targets[0].flags"), Some(&Val::Int(0x2)), "Halo 3's bit 5 has no Halo 2 bit");
    assert_eq!(r.at("targets[0].variant_index"), Some(&Val::Int(-1)));
    assert_eq!(r.at("targets[1].marker"), Some(&Val::text("head")));
    assert_eq!(r.at("targets[1].cone_angle"), Some(&Val::Float(2.5)));
    assert_eq!(r.at("targets[1].damage_section_index"), Some(&Val::Int(1)));
    assert_eq!(r.at("targets[1].flags"), Some(&Val::Int(0x6)));
    assert_eq!(r.at("targets[2].marker"), None, "a target whose marker the model lacks is left out");
    assert!(losses.iter().any(|l| l.contains("vanished")), "{losses:?}");
    assert!(losses.iter().any(|l| l.contains("0x20")), "{losses:?}");

    // A section the model lacks and a variant: -1, and the variant is a loss.
    let mut r = defs::default_record(d);
    let losses = model_targets(&mut r, &[wide], &names(&["body"]), &model, 2).unwrap();
    assert_eq!(r.at("targets[0].damage_section_index"), Some(&Val::Int(-1)));
    assert_eq!(r.at("targets[0].variant_index"), Some(&Val::Int(-1)));
    assert!(losses.iter().any(|l| l.contains("variant 2")), "{losses:?}");

    // No Halo 3 targets leaves the block as it was.
    let mut r = defs::default_record(d);
    model_targets(&mut r, &[], &[], &model, 0).unwrap();
    assert_eq!(r.at("targets[0].marker"), None);
}
