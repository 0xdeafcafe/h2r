//! Halo 3 vehicles over invented Halo 2 templates, the variant regions,
//! and the disc tier on Riverworld (docs/tools/h3/vehicles.md).

use map::FourCC;
use tags::defs::{self, Defs, Record, Str, Target, Val};
use tags::repo::{LooseTag, Region, TagKey};

use super::*;
use crate::arsenal::Num;
use crate::objects::{HlmtVariant, hlmt_variants};
use crate::tests::{disc_halo2_globals, iso_path};

fn k(g: &[u8; 4], p: &str) -> TagKey {
    TagKey::new(FourCC(*g), p)
}

fn num(x: f32) -> H3Val {
    H3Val::Num(Num::Float(x))
}

fn int(x: i64) -> H3Val {
    H3Val::Num(Num::Int(x))
}

fn txt(x: &str) -> H3Val {
    H3Val::Text(x.into())
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Every plain field of `pairs`' Halo 3 side, with `with` over them.
fn fields(pairs: &[Pair], with: &[(&str, H3Val)]) -> Fields {
    let d = Defs::builtin().group(FourCC(*b"vehi")).unwrap();
    let _ = d;
    let mut f = Fields::new();
    for (_, h3, _) in pairs {
        f.insert((*h3).to_owned(), num(0.0));
    }
    for (n, v) in with {
        f.insert((*n).to_owned(), v.clone());
    }
    f
}

fn vehi_def() -> &'static defs::StructDef {
    Defs::builtin().group(FourCC(*b"vehi")).unwrap()
}

/// A Halo 2 jeep template: two seats (a driver with a HUD, a passenger),
/// a weapon, an attachment on a marker the Halo 3 model has and one on a
/// marker it lacks, a widget.
fn template() -> LooseTag {
    let d = vehi_def();
    let mut r = defs::default_record(d);
    r.set("vehicle_type", Val::Enum(1)).unwrap();
    let sd = d.child("seats").unwrap();
    let mut driver = defs::default_record(sd);
    driver.set("label", Val::text("warthog_d")).unwrap();
    driver.set("flags", Val::Flags(1 << 2)).unwrap();
    let hd = sd.child("unit_hud_interface").unwrap();
    let mut hud = defs::default_record(hd);
    hud.set("hud_interface", Val::Ref { group: FourCC(*b"nhdt").as_u32(), target: Target::Key(k(b"nhdt", "ui\\hud\\warthog")) })
        .unwrap();
    driver.set("unit_hud_interface", Val::Block(vec![hud])).unwrap();
    let mut passenger = defs::default_record(sd);
    passenger.set("label", Val::text("warthog_p")).unwrap();
    r.set("seats", Val::Block(vec![driver, passenger])).unwrap();
    let wd = d.child("unit.weapons").unwrap();
    let mut w = defs::default_record(wd);
    w.set("weapon", Val::Ref { group: FourCC(*b"weap").as_u32(), target: Target::Key(k(b"weap", "objects\\horn")) }).unwrap();
    r.set("unit.weapons", Val::Block(vec![w])).unwrap();
    let ad = d.child("unit.obje.attachments").unwrap();
    let mut a = defs::default_record(ad);
    a.set("marker", Val::text("fx_headlight")).unwrap();
    let mut b = defs::default_record(ad);
    b.set("marker", Val::text("halo2_only")).unwrap();
    r.set("unit.obje.attachments", Val::Block(vec![a, b])).unwrap();
    let wgd = d.child("unit.obje.widgets").unwrap();
    r.set("unit.obje.widgets", Val::Block(vec![defs::default_record(wgd)])).unwrap();
    defs::encode(d, k(b"vehi", "objects\\vehicles\\warthog\\warthog"), &r, Region::Metadata).unwrap()
}

fn source() -> VehicleSource {
    let p = "halo3\\objects\\vehicles\\mongoose\\mongoose";
    let seat = |label: &str, flags: i64, region: &str| {
        fields(SEAT_FIELDS, &[
            ("seat_animation", txt(label)),
            ("seat_marker_name", txt("driver")),
            ("entry_marker_s_name", txt("driver_enter")),
            ("boarding_grenade_marker", txt("")),
            ("boarding_grenade_string", txt("")),
            ("boarding_melee_string", txt("")),
            ("camera_marker_name", txt("")),
            ("camera_submerged_marker_name", txt("")),
            ("enter_seat_string", txt("")),
            ("invisible_seat_region", txt(region)),
            ("ai_seat_type", int(5)),
            ("boarding_seat_index", int(-1)),
            ("flags", int(flags)),
            ("acceleration_range", H3Val::Num(Num::Floats(vec![0.1, 0.2, 0.3]))),
            ("yaw_rate_bounds", H3Val::Num(Num::Floats(vec![70.0, 50.0]))),
            ("pitch_rate_bounds", H3Val::Num(Num::Floats(vec![30.0, 30.0]))),
            ("pitch_range", H3Val::Num(Num::Floats(vec![-0.5, 0.5]))),
            ("yaw", H3Val::Num(Num::Floats(vec![-1.0, 1.0]))),
            ("turnover_time", num(0.65)),
        ])
    };
    let mut root = fields(UNIT_FIELDS, &[
        ("camera_marker_name", txt("camera_halo3")),
        ("right_hand_node", txt("gun")),
        ("left_hand_node", txt("")),
        ("preferred_gun_node", txt("")),
        ("acceleration_range", H3Val::Num(Num::Floats(vec![0.3, 0.3, 0.6]))),
        ("pitch_range", H3Val::Num(Num::Floats(vec![-1.0, 1.0]))),
        ("camera_field_of_view", num(1.2217)),
    ]);
    root.extend(fields(GROUND_FIELDS, &[("ground_friction", num(3.35)), ("radius", num(0.36))]));
    let jeep = DRIVE_FIELDS.iter().find(|(b, _)| *b == "human_jeep_type").unwrap().1;
    VehicleSource {
        key: k(b"vehi", p),
        hlmt: k(b"hlmt", p),
        mode: k(b"mode", p),
        bounding_radius: 1.5,
        bounding_offset: [0.0, 0.0, 0.5],
        default_variant: String::new(),
        type_block: "human_jeep_type".into(),
        vehicle_type: 1,
        drive: fields(jeep, &[("turn_rate", num(std::f32::consts::PI)), ("engine_moment", num(2000.0))]),
        gears: vec![fields(GEAR_FIELDS, &[("gear_ratio", num(0.75))])],
        root,
        seats: vec![seat("mongoose_d", (1 << 2) | (1 << 30), "seat"), seat("mongoose_p", 1 << 25, "")],
        powered: vec![fields(POWERED_FIELDS, &[("driver_powerup_time", num(0.25))])],
        friction: vec![fields(FRICTION_FIELDS, &[
            ("marker_name", txt("left_front_tire")),
            ("collision_global_material_name", txt("tough_inorganic_rubber_hum_tire")),
            ("region_name", txt("lf_wheel")),
            ("flags", int(0x26)),
            ("friction_type", int(1)),
            ("model_state_destroyed", int(4)),
        ])],
        hover: Vec::new(),
        weapons: vec![Some(k(b"weap", "halo3\\objects\\vehicles\\mongoose\\weapon\\mongoose_horn"))],
        regions: names(&["hull", "lf_wheel", "seat"]),
        markers: names(&["fx_headlight", "driver"]),
    }
}

fn float(r: &Record, path: &str) -> f32 {
    match r.at(path) {
        Some(Val::Float(f)) => *f,
        v => panic!("{path}: {v:?}"),
    }
}

/// The vehicle takes the Halo 3 model chain, seats, weapons and drive over
/// the template: angles in degrees, unknown seat bits dropped and named,
/// region and material indices found by name, the template's HUD kept on
/// the seat of the same kind, attachments on missing markers dropped.
#[test]
fn a_vehicle_takes_halo_3_seats_drive_and_points_over_the_template() {
    let src = source();
    let halo2 = names(&["default_material", "tough_inorganic_rubber_hum_tire"]);
    let (tag, losses) = vehicle_tag(&template(), &src, &halo2).unwrap();
    assert_eq!(tag.key, src.key);
    let r = defs::decode(vehi_def(), &tag).unwrap();
    match r.at("unit.obje.model") {
        Some(Val::Ref { target: Target::Key(x), .. }) => assert_eq!(*x, src.hlmt),
        v => panic!("model {v:?}"),
    }
    assert_eq!(float(&r, "unit.obje.bounding_radius"), 1.5);
    assert!((float(&r, "turn_rate") - 180.0).abs() < 1e-3, "radians become degrees");
    assert_eq!(float(&r, "engine_moment"), 2000.0);
    assert_eq!(float(&r, "ground_friction"), 3.35);
    assert_eq!(float(&r, "vehicle_physics_radius"), 0.36);
    assert_eq!(float(&r, "gears[0].speed_ratio"), 0.75);
    assert_eq!(float(&r, "unit.powered_seats[0].driver_power_rise_time"), 0.25);
    assert!(matches!(r.at("unit.right_hand_node"), Some(Val::String(Str::Text(m))) if m == "gun"));
    // Seats: labels, flags kept to bits 0..18, the driver's HUD kept.
    let Some(Val::Block(seats)) = r.at("seats") else { panic!("seats") };
    assert_eq!(seats.len(), 2);
    assert!(matches!(seats[0].get("label"), Some(Val::String(Str::Text(m))) if m == "mongoose_d"));
    assert_eq!(seats[0].get("flags"), Some(&Val::Flags(1 << 2)));
    assert_eq!(seats[1].get("flags"), Some(&Val::Flags(0)));
    assert!(matches!(seats[0].get("unit_hud_interface"), Some(Val::Block(b)) if b.len() == 1), "the driver keeps the HUD");
    assert!(matches!(seats[1].get("unit_hud_interface"), Some(Val::Block(b)) if b.is_empty()));
    assert_eq!(seats[0].get("invisible_seat_region_index"), Some(&Val::Int(2)));
    assert_eq!(seats[1].get("invisible_seat_region_index"), Some(&Val::Int(-1)));
    assert!(losses.iter().any(|l| l.contains("seat 0 (mongoose_d)") && l.contains("0x40000000")), "{losses:?}");
    assert!(losses.iter().any(|l| l.contains("seat 1 (mongoose_p)") && l.contains("0x2000000")), "{losses:?}");
    // Friction point: material and region by name.
    assert_eq!(r.at("friction_points[0].collision_material_index"), Some(&Val::Int(1)));
    assert_eq!(r.at("friction_points[0].region_index"), Some(&Val::Int(1)));
    assert_eq!(r.at("friction_points[0].flags"), Some(&Val::Flags(0x26)));
    // Weapons: Halo 3's.
    match r.at("unit.weapons[0].weapon") {
        Some(Val::Ref { target: Target::Key(x), .. }) => assert_eq!(*x, src.weapons[0].clone().unwrap()),
        v => panic!("weapon {v:?}"),
    }
    // Attachments on markers the model lacks, and the widgets, go.
    assert!(matches!(r.at("unit.obje.attachments"), Some(Val::Block(b)) if b.len() == 1));
    assert!(matches!(r.at("unit.obje.widgets"), Some(Val::Block(b)) if b.is_empty()));
    assert!(losses.iter().any(|l| l.contains("attachments are dropped")));
    assert!(losses.iter().any(|l| l.contains("camera_halo3")), "a camera marker the model lacks is named");
}

/// A weapon that did not convert keeps the template's of its index.
#[test]
fn an_unconverted_weapon_keeps_the_template_s() {
    let mut src = source();
    src.weapons = vec![None];
    let (tag, losses) = vehicle_tag(&template(), &src, &names(&["default_material"])).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    match r.at("unit.weapons[0].weapon") {
        Some(Val::Ref { target: Target::Key(x), .. }) => assert_eq!(x.path, "objects\\horn"),
        v => panic!("weapon {v:?}"),
    }
    assert!(losses.iter().any(|l| l.contains("the template's weapon is kept")));
}

/// A template of another vehicle type is refused.
#[test]
fn a_template_of_another_type_is_refused() {
    let mut src = source();
    src.vehicle_type = 4;
    src.type_block = "alien_scout_type".into();
    let e = vehicle_tag(&template(), &src, &[]).unwrap_err().to_string();
    assert!(e.contains("vehicle type"), "{e}");
}

#[test]
fn radians_become_degrees_only_where_halo_2_keeps_degrees() {
    let pi = std::f32::consts::PI;
    assert_eq!(in_unit(&Num::Float(pi), Unit::Degrees), Num::Float(180.0));
    assert_eq!(in_unit(&Num::Float(pi), Unit::Same), Num::Float(pi));
    assert_eq!(in_unit(&Num::Int(3), Unit::Degrees), Num::Int(3));
}

#[test]
fn every_halo_3_vehicle_has_one_template_and_the_table_is_case_blind() {
    for (i, (a, _)) in VEHICLES.iter().enumerate() {
        assert!(VEHICLES[i + 1..].iter().all(|(b, _)| !a.eq_ignore_ascii_case(b)), "{a} twice");
    }
    assert_eq!(template_of("OBJECTS\\vehicles\\mongoose\\mongoose"), Some("objects\\vehicles\\warthog\\warthog"));
    assert_eq!(template_of("objects\\vehicles\\hornet\\hornet"), None);
    for (_, t) in TYPE_BLOCKS {
        assert!(DRIVE_FIELDS.iter().any(|(b, _)| TYPE_BLOCKS.iter().any(|(x, y)| x == b && y == t)));
    }
}

#[test]
fn a_seat_is_written_over_the_template_seat_of_its_label_then_its_kind() {
    let sd = vehi_def().child("seats").unwrap();
    let seat = |label: &str, flags: u32| {
        let mut s = defs::default_record(sd);
        s.set("label", Val::text(label)).unwrap();
        s.set("flags", Val::Flags(flags)).unwrap();
        s
    };
    let seats = vec![seat("warthog_d", 1 << 2), seat("warthog_g", 1 << 3), seat("warthog_p", 0)];
    let label = |s: Option<&Record>| match s.and_then(|s| s.get("label")) {
        Some(Val::String(Str::Text(t))) => t.clone(),
        _ => String::new(),
    };
    assert_eq!(label(template_seat(&seats, "warthog_p", 1 << 2)), "warthog_p");
    assert_eq!(label(template_seat(&seats, "mongoose_d", 1 << 2)), "warthog_d");
    assert_eq!(label(template_seat(&seats, "turret_g", 1 << 3)), "warthog_g");
    assert_eq!(label(template_seat(&seats, "mongoose_p", 0)), "warthog_p");
    assert!(template_seat(&[], "x", 0).is_none());
}

fn model(regions: &[(&str, &[&str])]) -> h1m::Model {
    h1m::Model {
        flags: 0,
        node_list_checksum: 0,
        lod_cutoffs: [0.0; 5],
        base_map_scale: [1.0, 1.0],
        markers: Vec::new(),
        nodes: Vec::new(),
        regions: regions
            .iter()
            .map(|(n, ps)| h1m::Region {
                name: (*n).into(),
                permutations: ps
                    .iter()
                    .map(|p| h1m::Permutation { name: (*p).into(), flags: 0, lods: [0; 5] })
                    .collect(),
            })
            .collect(),
        geometries: Vec::new(),
        shaders: Vec::new(),
    }
}

/// A variant draws the permutations it lists that the model has, else the
/// region's first; a listed permutation the model lacks is named.
#[test]
fn a_variant_draws_its_listed_permutations_else_the_first() {
    let m = model(&[("hull", &["base", "damaged"]), ("turret", &["chaingun", "gauss"]), ("bed", &["base"])]);
    let v = H3Variant {
        name: "gauss".into(),
        regions: vec![("turret".into(), vec![("gauss".into(), 1.0), ("rocket".into(), 1.0)])],
        objects: Vec::new(),
    };
    let (regions, lost) = variant_regions(&m, &v);
    assert_eq!(regions, vec![(0, vec![(0, 1.0)]), (1, vec![(1, 1.0)]), (2, vec![(0, 1.0)])]);
    assert_eq!(lost.len(), 1);
    assert!(lost[0].contains("rocket"));
}

/// The written variant's region map sends each region back to the variant
/// region that names it, -1 elsewhere, and its object names the child.
#[test]
fn a_written_variant_maps_each_region_to_its_entry() {
    let m = model(&[("hull", &["base"]), ("turret", &["a", "b"])]);
    let v = HlmtVariant {
        name: "default".into(),
        regions: vec![(1, vec![(1, 1.0)]), (0, vec![(0, 1.0)])],
        objects: vec![("turret".into(), String::new(), FourCC(*b"vehi"), map::TagId(0xfc00_0001))],
    };
    let out = hlmt_variants(&m, &[v]).unwrap();
    assert_eq!(out.len(), 1);
    let Some(Val::List(map)) = out[0].get("region_map") else { panic!("region map") };
    assert_eq!(map[0], Val::Int(1));
    assert_eq!(map[1], Val::Int(0));
    assert!(map[2..].iter().all(|x| *x == Val::Int(-1)));
    let Some(Val::Block(regions)) = out[0].get("regions") else { panic!("regions") };
    assert_eq!(regions[0].get("model_region"), Some(&Val::Int(1)));
    assert!(matches!(regions[0].get("region"), Some(Val::String(Str::Text(t))) if t == "turret"));
    let Some(Val::Block(objects)) = out[0].get("objects") else { panic!("objects") };
    assert!(matches!(objects[0].get("string_0"), Some(Val::String(Str::Text(t))) if t == "turret"));
    let bad = HlmtVariant { name: "x".into(), regions: vec![(5, vec![(0, 1.0)])], objects: Vec::new() };
    assert!(hlmt_variants(&m, &[bad]).is_err());
}

// ---- the disc -------------------------------------------------------------------

/// A Halo 2 template of each vehicle type, made from the definition (the
/// disc tier reads no store).
fn synthetic(key: &TagKey) -> std::result::Result<LooseTag, String> {
    let d = vehi_def();
    let mut r = defs::default_record(d);
    let path = VEHICLES.iter().find(|(_, t)| t.eq_ignore_ascii_case(&key.path)).map(|(h3, _)| *h3).unwrap_or("");
    let ty = if path.contains("turret") || path.contains("shade") {
        6
    } else if path.contains("ghost") || path.contains("wraith") {
        4
    } else if path.contains("banshee") {
        5
    } else if path.contains("scorpion") {
        0
    } else {
        1
    };
    r.set("vehicle_type", Val::Enum(ty)).unwrap();
    defs::encode(d, key.clone(), &r, Region::Metadata).map_err(|e| e.to_string())
}

/// Riverworld's warthog (with its chaingun, gauss and troop turrets),
/// mongoose, ghost, banshee, scorpion, wraith and machine-gun turret
/// convert: each `vehi` and chain lays out for the store, the warthog's
/// variants attach its turrets, the physics model is one body of Halo 3's
/// mass, and every seat keeps its Halo 3 label.
///
/// ```sh
/// H3_ISO=disc/halo3.iso H2_DISC=disc/halo2.iso cargo xtask test -p h3convert --disc
/// ```
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and the Halo 2 disc ($H2_DISC)"]
fn disc_riverworld_vehicles_convert_over_their_halo_2_kinds() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let halo2 = disc_halo2_globals();
    let mut set =
        h3map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "riverworld").unwrap();
    for leaf in [
        "objects\\vehicles\\warthog\\warthog",
        "objects\\vehicles\\mongoose\\mongoose",
        "objects\\vehicles\\ghost\\ghost",
        "objects\\vehicles\\banshee\\banshee",
        "objects\\vehicles\\scorpion\\scorpion",
        "objects\\vehicles\\wraith\\wraith",
        "objects\\weapons\\turret\\machinegun_turret\\machinegun_turret",
    ] {
        let id = set.main.find_tag(leaf, group()).unwrap_or_else(|| panic!("riverworld has no {leaf}"));
        let c = convert_vehicle(&mut set, id, "halo3\\", &halo2, &mut synthetic)
            .unwrap_or_else(|e| panic!("{leaf}: {e}"));
        assert_eq!(c.vehicles[0].key, c.object.key, "{leaf}: the vehicle first");
        for t in &c.object.tags {
            t.to_store().unwrap_or_else(|e| panic!("{leaf}: {} does not lay out: {e}", t.key));
        }
        for g in [b"hlmt", b"mode", b"coll", b"phmo"] {
            assert!(c.object.tags.iter().any(|t| t.key.group == FourCC(*g)), "{leaf}: no {}", FourCC(*g));
        }
        let r = defs::decode(vehi_def(), &c.vehicles[0]).unwrap();
        let Some(Val::Block(seats)) = r.at("seats") else { panic!("{leaf}: seats") };
        assert!(!seats.is_empty(), "{leaf}: no seats");
        let phmo = c.object.losses.iter().find(|(_, w)| w.contains("physics model built")).unwrap();
        assert!(phmo.1.contains("one rigid body"), "{}", phmo.1);
        eprintln!("{leaf}: {} vehi, {} tags, {} losses", c.vehicles.len(), c.object.tags.len(), c.object.losses.len());
        for (k, l) in &c.object.losses {
            eprintln!("  {k}: {l}");
        }
        if leaf.ends_with("warthog") {
            let turrets: Vec<&str> = c.vehicles.iter().map(|t| t.key.path.as_str()).collect();
            for t in ["chaingun", "gauss", "troop"] {
                assert!(turrets.iter().any(|p| p.ends_with(&format!("turrets\\{t}\\{t}"))), "{t}: {turrets:?}");
            }
            let hlmt = c.object.tags.iter().find(|t| t.key.group == FourCC(*b"hlmt") && t.key.path.ends_with("warthog\\warthog")).unwrap();
            let h = defs::from_built(Defs::builtin().group(FourCC(*b"hlmt")).unwrap(), &hlmt.root).unwrap();
            let Some(Val::Block(variants)) = h.at("variants") else { panic!("variants") };
            assert!(variants.len() >= 4, "{}", variants.len());
        }
    }
}

/// The vehicles the sandbox gains rows for convert over their Halo 2
/// kinds: Sandtrap's (`shrine`) Elephant over the Scorpion and its Prowler
/// over the Ghost, Guardian's plasma cannon and Shade over the Covenant
/// turret. Each lays out for the store, and each vehicle's weapons are
/// Halo 3's own (no unit weapon left to the template).
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and the Halo 2 disc ($H2_DISC)"]
fn disc_elephant_prowler_and_plasma_cannon_convert() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let halo2 = disc_halo2_globals();
    for (map, leaves) in [
        ("shrine", &["objects\\levels\\multi\\shrine\\behemoth\\behemoth", "objects\\vehicles\\mauler\\mauler"][..]),
        ("guardian", &["objects\\weapons\\turret\\plasma_cannon\\plasma_cannon", "objects\\vehicles\\shade\\shade"][..]),
    ] {
        let mut set =
            h3map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), map).unwrap();
        for leaf in leaves {
            let id = set.main.find_tag(leaf, group()).unwrap_or_else(|| panic!("{map} has no {leaf}"));
            let c = convert_vehicle(&mut set, id, "halo3\\", &halo2, &mut synthetic)
                .unwrap_or_else(|e| panic!("{map} {leaf}: {e}"));
            assert_eq!(c.vehicles[0].key, c.object.key, "{leaf}: the vehicle first");
            for t in &c.object.tags {
                t.to_store().unwrap_or_else(|e| panic!("{leaf}: {} does not lay out: {e}", t.key));
            }
            assert!(c.object.tags.iter().any(|t| t.key.group == FourCC(*b"weap")), "{leaf}: no Halo 3 weapon written");
            let unconverted: Vec<_> = c.object.losses.iter().filter(|(_, l)| l.contains("not converted: ")).collect();
            assert!(unconverted.iter().all(|(_, l)| !l.starts_with("unit weapon")), "{leaf}: {unconverted:?}");
            eprintln!("{map} {leaf}: {} vehi, {} tags, {} losses", c.vehicles.len(), c.object.tags.len(), c.object.losses.len());
        }
    }
}
