//! Halo 3 vehicles over invented Halo 2 templates, the variant regions,
//! and the disc tier on Riverworld (docs/games/h3/vehicles.md).

use map::FourCC;
use tags::defs::{self, Defs, Record, Str, Target, Val};
use tags::repo::{LooseTag, Region, TagKey};

use super::*;
use crate::arsenal::Num;
use crate::objects::{HlmtState, HlmtVariant, hlmt_variants};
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
    let mut tag = defs::encode(d, k(b"vehi", "objects\\vehicles\\warthog\\warthog"), &r, Region::Metadata).unwrap();
    retail_movement_words(&mut tag);
    tag
}

/// Writes `obje +0xa4..+0xac` as retail holds it: the empty block's count
/// and address, both zero (docs/formats/tags/objects.md, the `0xa4` row),
/// where the definition reads `h1_movement_mark` and the bare datum
/// `h1_movement`. A default record has null (`0xffffffff`) at `+0xa8`.
fn retail_movement_words(tag: &mut LooseTag) {
    let tags::repo::Body::Tree(t) = &mut tag.body else { panic!("a tree") };
    let root = &mut t.nodes[0];
    assert!(root.fields.iter().all(|(o, _)| !(0xa4..0xac).contains(o)));
    root.bytes[0xa4..0xac].fill(0);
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
        graph_modes: Vec::new(),
        engine_sounds: Vec::new(),
        foot: None,
        functions: Vec::new(),
        overlay_functions: Vec::new(),
        water: None,
        pieces: Pieces::default(),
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
    assert_eq!(seats[0].get("flags"), Some(&Val::Flags(1 << 2 | 1 << 30)), "the driver carries prevents weapon stowing, no allows weapons");
    assert_eq!(seats[1].get("flags"), Some(&Val::Flags(1 << 25)));
    assert!(matches!(seats[0].get("unit_hud_interface"), Some(Val::Block(b)) if b.len() == 1), "the driver keeps the HUD");
    assert!(matches!(seats[1].get("unit_hud_interface"), Some(Val::Block(b)) if b.is_empty()));
    assert_eq!(seats[0].get("invisible_seat_region_index"), Some(&Val::Int(2)));
    assert_eq!(seats[1].get("invisible_seat_region_index"), Some(&Val::Int(-1)));
    assert!(losses.iter().any(|l| l.contains("seat 0 (mongoose_d)") && l.contains("prevents weapon stowing") && l.contains("(by design:") && l.contains("vehicle's own")), "{losses:?}");
    assert!(!losses.iter().any(|l| l.contains("seat 0 (mongoose_d)") && l.contains("carried in the seat")), "a kept flag is not a not-run flag: {losses:?}");
    assert!(losses.iter().any(|l| l.contains("seat 1 (mongoose_p)") && l.contains("closes early opens late")), "{losses:?}");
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
    // No Halo 1 movement: the template's zero words at +0xa4/+0xa8 stay.
    assert_eq!(r.at("unit.obje.h1_movement_mark"), Some(&Val::Int(0)));
    assert_eq!(r.at("unit.obje.h1_movement"), Some(&Val::Datum(Target::Id(defs::ZERO_DATUM))));
    let tags::repo::Body::Tree(t) = &tag.body else { panic!("a tree") };
    assert_eq!(t.nodes[0].bytes[0xa4..0xac], [0; 8]);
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
    assert_eq!(template_of("objects\\vehicles\\hornet\\hornet"), Some("objects\\vehicles\\pelican\\pelican"));
    assert_eq!(
        template_of("objects\\vehicles\\brute_chopper\\brute_chopper"),
        Some("objects\\vehicles\\warthog\\warthog")
    );
    for b in ["vtol_type", "chopper_type", "human_plane_type"] {
        assert!(!UNSUPPORTED_TYPES.contains(&b), "{b}");
    }
    for (block, _) in TYPE_BLOCKS {
        assert!(DRIVE_FIELDS.iter().any(|(b, _)| b == block), "{block}");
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
        states: Vec::new(),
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
        states: Vec::new(),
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
    assert!(matches!(objects[0].get("parent_marker"), Some(Val::String(Str::Text(t))) if t == "turret"));
    let bad = HlmtVariant { name: "x".into(), regions: vec![(5, vec![(0, 1.0)])], objects: Vec::new(), states: Vec::new() };
    assert!(hlmt_variants(&m, &[bad]).is_err());
}

/// A state is on the permutation it names (or on every one the variant
/// lists for the region when that permutation copies its states), draws a
/// permutation the model has, and keeps only the property flags Halo 2
/// has; what Halo 2 lacks is named.
#[test]
fn a_variants_permutation_states_land_on_its_permutations() {
    let m = model(&[("hull", &["base", "damaged"]), ("bed", &["base"])]);
    let state = |region: &str, on: &str, copy_to_all: bool, name: &str, flags: u8| H3State {
        region: region.into(),
        on: on.into(),
        copy_to_all,
        name: name.into(),
        flags,
        state: 2,
        effect: Some(H3Id(7)),
        marker: "smoke".into(),
        probability: 0.5,
    };
    let v = H3Variant {
        name: "wrecked".into(),
        regions: vec![("hull".into(), vec![("base".into(), 1.0), ("damaged".into(), 1.0)])],
        objects: Vec::new(),
        states: vec![
            state("hull", "base", false, "damaged", 0b1101),
            state("hull", "damaged", true, "base", 0),
            state("hull", "base", false, "scorched", 0),
            state("hull", "cab", false, "damaged", 0),
            state("wing", "base", false, "damaged", 0),
        ],
    };
    let (regions, _) = variant_regions(&m, &v);
    let (states, lost) = variant_states(&m, &v, &regions);
    // The first state on slot 0; the copying one on both slots.
    let on: Vec<_> = states.iter().map(|(s, _)| (s.region, s.slot, s.permutation, s.flags, s.state)).collect();
    assert_eq!(on, [(0, 0, 1, 0b01, 2), (0, 0, 0, 0, 2), (0, 1, 0, 0, 2)]);
    assert!(states.iter().all(|(s, e)| s.marker == "smoke" && s.probability == 0.5 && e.is_some() && s.effect.is_none()));
    assert!(lost.iter().any(|l| l.contains("unshielded")), "{lost:?}");
    assert!(lost.iter().any(|l| l.contains("scorched")), "{lost:?}");
    assert!(lost.iter().any(|l| l.contains("cab")), "{lost:?}");
    assert!(lost.iter().any(|l| l.contains("wing")), "{lost:?}");
    assert_eq!(lost.len(), 4, "{lost:?}");
}

/// The written permutation carries each state: the drawn permutation's
/// name and index, flags, state, effect, marker and probability.
#[test]
fn a_written_permutation_carries_its_states() {
    let m = model(&[("hull", &["base", "damaged"])]);
    let v = HlmtVariant {
        name: "default".into(),
        regions: vec![(0, vec![(0, 1.0)])],
        objects: Vec::new(),
        states: vec![HlmtState {
            region: 0,
            slot: 0,
            permutation: 1,
            flags: 1,
            state: 3,
            effect: Some((FourCC(*b"effe"), map::TagId(0xfc00_0002))),
            marker: "smoke".into(),
            probability: 0.25,
        }],
    };
    let out = hlmt_variants(&m, &[v]).unwrap();
    let Some(Val::Block(regions)) = out[0].get("regions") else { panic!("regions") };
    let Some(Val::Block(perms)) = regions[0].get("permutations") else { panic!("permutations") };
    let Some(Val::Block(states)) = perms[0].get("states") else { panic!("states") };
    assert_eq!(states.len(), 1);
    assert!(matches!(states[0].get("permutation_name"), Some(Val::String(Str::Text(t))) if t == "damaged"));
    assert!(matches!(states[0].get("looping_effect_marker_name"), Some(Val::String(Str::Text(t))) if t == "smoke"));
    assert!(matches!(states[0].get("looping_effect"), Some(Val::Ref { group, target: Target::Id(_) }) if *group == FourCC(*b"effe").as_u32()));
}

// ---- the Hornet and the Chopper ---------------------------------------------------

/// Riverworld's Hornet `vtol_type` (docs/games/h3/notes/2026-12-06-hornet-chopper-research.md).
#[allow(clippy::approx_constant)] // Riverworld's Hornet tag values (1.0472, 6.2832), kept as stored
fn hornet_drive() -> Fields {
    let floats = |a: f32, b: f32| H3Val::Num(Num::Floats(vec![a, b]));
    let vtol = DRIVE_FIELDS.iter().find(|(b, _)| *b == "vtol_type").unwrap().1;
    let mut f = fields(vtol, &[
        ("maximum_left_turn", num(0.0524)),
        ("maximum_right_turn_negative", num(-0.0524)),
        ("turn_rate", num(1.0472)),
        ("maximum_left_acceleration", num(6.0)),
        ("maximum_forward_acceleration", num(9.0)),
        ("constant_deceleration", num(1.0)),
    ]);
    f.extend(fields(VTOL_EXTENSION, &[
        ("left_lift_marker", txt("thrust_l")),
        ("right_lift_marker", txt("thrust_r")),
        ("thrust_marker", txt("thrust")),
        ("full_lift_angle_up", num(0.1745)),
        ("lift_dead_angle_up", num(0.1396)),
        ("full_lift_angle_down", num(-0.6109)),
        ("lift_dead_angle_down", num(-0.5585)),
        ("rise_target_lag", floats(0.15, 1.0)),
        ("up_acceleration", floats(0.5, 19.0)),
        ("rotor_damping", num(2.25)),
        ("lift_arm_pivot_length", num(0.2)),
        ("drag_coeficient", num(0.075)),
        ("constant_deceleration", num(1.0)),
        ("magic_angular_acceleration_exponent", num(1.15)),
        ("magic_angular_acceleration_scale", num(15.0)),
        ("magic_angular_acceleration_k", num(1.25)),
        ("lift_angles_acceleration", num(6.2832)),
        ("render_lift_angles_acceleration", num(6.2832)),
        ("propeller_rotation_speed", floats(5.0, 27.0)),
    ]));
    f
}

/// A Halo 2 dropship template (the Pelican's type 3).
fn dropship() -> LooseTag {
    let d = vehi_def();
    let mut r = defs::default_record(d);
    r.set("vehicle_type", Val::Enum(3)).unwrap();
    defs::encode(d, k(b"vehi", "objects\\vehicles\\pelican\\pelican"), &r, Region::Metadata).unwrap()
}

#[test]
fn sierra_dropships_use_plane_speeds_and_report_unmapped_rise() {
    let mut src = source();
    src.type_block = "human_plane_type".into();
    src.vehicle_type = 3;
    src.drive = fields(&[], &[
        ("maximum_forward_speed", num(16.0)),
        ("maximum_reverse_speed", num(7.0)),
        ("speed_acceleration", num(12.0)),
        ("speed_deceleration", num(24.0)),
        ("maximum_left_slide", num(9.0)),
        ("maximum_right_slide", num(8.0)),
        ("slide_acceleration", num(11.0)),
        ("slide_deceleration", num(18.0)),
        ("flying_torque_scale", num(0.5)),
        ("air_friction_deceleration", num(0.25)),
        ("thrust_scale", num(1.5)),
        ("rise_acceleration", num(5.0)),
    ]);
    src.gears.clear();
    src.friction.clear();
    let (tag, losses) = vehicle_tag(&dropship(), &src, &names(&["default_material"])).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert_eq!(r.at("vehicle_type"), Some(&Val::Enum(3)));
    assert_eq!(float(&r, "maximum_forward_speed"), 16.0);
    assert_eq!(float(&r, "maximum_reverse_speed"), 7.0);
    assert_eq!(float(&r, "maximum_left_slide"), 9.0);
    assert_eq!(float(&r, "maximum_right_slide"), 8.0);
    assert_eq!(float(&r, "flight_torque_scale"), 0.5);
    assert_eq!(float(&r, "air_drag_deceleration"), 0.25);
    assert_eq!(float(&r, "thrust_multiplier"), 1.5);
    assert!(losses.iter().any(|loss| loss.contains("rise_acceleration")));
    assert!(!losses.iter().any(|loss| loss.contains("speeds derived")));
}

#[test]
fn sierra_vehicle_variants_select_only_their_own_family() {
    let chin = r"objects\vehicles\phantom\turrets\chin_gun\chin_gun";
    let pod = r"objects\vehicles\pelican\pelican_rocket_pod\pelican_rocket_pod";
    for path in [chin, pod, r"objects\vehicles\phantom\phantom", r"objects\vehicles\pelican\pelican"] {
        assert_eq!(template_of(path), Some(path));
    }
    assert_eq!(template_of(&format!("{chin}_friendly")), Some(chin));
    assert_eq!(template_of(r"objects\vehicles\pelican\pelican_rocket_pod02\pelican_rocket_pod02"), Some(pod));
    assert_eq!(template_of(r"objects\vehicles\banshee\banshee_ambient"), Some(r"objects\vehicles\banshee\banshee"));
    assert_eq!(template_of(&format!("{chin}_unknown")), None);
}

/// The Hornet's thrust meets its drag at the thrust itself: below
/// 1 / drag (13.3) the drag is the constant 1 times the speed, so forward
/// thrust 9 settles at 9 and left thrust 6 at 6. Above it the quadratic
/// term rules: thrust 20 settles where v^3 drag^2 = 20.
#[test]
fn the_hornet_s_speeds_are_its_thrust_s_terminal_speeds() {
    assert!((vtol_drag(9.0, 0.075, 1.0) - 9.0).abs() < 1e-4);
    assert!((terminal_speed(9.0, 0.075, 1.0).unwrap() - 9.0).abs() < 1e-3);
    assert!((terminal_speed(6.0, 0.075, 1.0).unwrap() - 6.0).abs() < 1e-3);
    let fast = terminal_speed(20.0, 0.075, 1.0).unwrap();
    assert!((fast * fast * fast * 0.075 * 0.075 - 20.0).abs() < 1e-2, "{fast}");
    assert_eq!(terminal_speed(0.0, 0.075, 1.0), Some(0.0));
    assert_eq!(terminal_speed(9.0, 0.0, 0.0), None, "no drag: no terminal speed");
    let [f, r, l, rr] = vtol_speeds(&hornet_drive()).unwrap();
    for (got, want) in [(f, 9.0), (r, 9.0), (l, 6.0), (rr, 6.0)] {
        assert!((got - want).abs() < 1e-3, "{got} {want}");
    }
}

/// The Hornet over a type 3 template: turns in degrees, thrust maxima as
/// type 3's rates, the derived speeds, and the rest in the engine
/// extension with the vtol bit; the tag writes the extension's signature.
#[test]
fn the_hornet_maps_its_vtol_fields_onto_type_3_and_the_extension() {
    let mut src = source();
    src.type_block = "vtol_type".into();
    src.vehicle_type = 3;
    src.drive = hornet_drive();
    src.gears = Vec::new();
    src.friction = Vec::new();
    let (tag, losses) = vehicle_tag(&dropship(), &src, &names(&["default_material"])).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert!((float(&r, "turn_rate") - 60.0).abs() < 1e-2, "1.0472 rad");
    assert!((float(&r, "maximum_left_turn") - 3.0).abs() < 1e-2);
    assert!((float(&r, "maximum_right_turn") + 3.0).abs() < 1e-2);
    assert_eq!(float(&r, "speed_acceleration"), 9.0);
    assert_eq!(float(&r, "slide_acceleration"), 6.0);
    assert_eq!(float(&r, "speed_deceleration"), 1.0);
    for (path, want) in [
        ("maximum_forward_speed", 9.0),
        ("maximum_reverse_speed", 9.0),
        ("maximum_left_slide", 6.0),
        ("maximum_right_slide", 6.0),
    ] {
        assert!((float(&r, path) - want).abs() < 1e-3, "{path}");
    }
    assert_eq!(r.at("h3_behaviours"), Some(&Val::Flags(BEHAVIOUR_VTOL)));
    assert_eq!(float(&r, "vtol_rotor_damping"), 2.25);
    assert_eq!(float(&r, "vtol_drag_coefficient"), 0.075);
    assert_eq!(float(&r, "vtol_magic_angular_acceleration_k"), 1.25);
    assert_eq!(float(&r, "vtol_full_lift_angle_down"), -0.6109, "angles stay radians");
    assert_eq!(r.at("vtol_up_acceleration"), Some(&Val::floats(&[0.5, 19.0])));
    assert_eq!(r.at("vtol_rise_target_lag"), Some(&Val::floats(&[0.15, 1.0])));
    assert!(matches!(r.at("vtol_left_lift_marker"), Some(Val::String(Str::Text(m))) if m == "thrust_l"));
    assert_eq!(float(&r, "chopper_gyroscopic_damping"), 0.0, "no chopper fields");
    let tree = tag.tree().unwrap();
    let root = &tree.nodes[0];
    assert_eq!(root.bytes.len(), 0x3d8, "the root carries the extension");
    assert_eq!(&root.bytes[0x300..0x304], &defs::EXTENSION_SIGNATURE.to_le_bytes());
    assert_eq!(tree.format, tags::repo::TagFormat::Halo3, "a converted vehicle says it is Halo 3's");
    assert_eq!(tag.group_label(), "vehi\u{b7}h3");
    assert!(vehi_def().extension_present(tree.format, &root.bytes));
    assert!(losses.iter().any(|l| l.contains("speeds derived")), "{losses:?}");
}

/// The Chopper over the jeep: the jeep's drive and gears, Halo 3's boost
/// cycle in Halo 2's boost words, and magic turning, bank, wheel
/// acceleration, gyroscope and boost push in the extension.
#[test]
#[allow(clippy::approx_constant)] // the Chopper tag's own values (6.2832, 3.1416), kept as stored
fn the_chopper_is_a_jeep_with_its_boost_and_the_extension() {
    let mut src = source();
    src.type_block = "chopper_type".into();
    let chopper = DRIVE_FIELDS.iter().find(|(b, _)| *b == "chopper_type").unwrap().1;
    let mut drive = fields(chopper, &[
        ("maximum_left_turn", num(1.2217)),
        ("turn_rate", num(6.2832)),
        ("engine_moment", num(2500.0)),
        ("engine_maximum_angular_velocity", num(6.5)),
        ("wheel_circumferance", num(6.0)),
    ]);
    drive.extend(fields(CHOPPER_EXTENSION, &[
        ("rotation_marker", txt("antigrav_rotation")),
        ("magic_turning_scale", num(0.7)),
        ("magic_turning_acceleration", num(12.0)),
        ("magic_turning_maximum_velocity", num(3.0)),
        ("magic_turning_exponent", num(1.6)),
        ("bank_to_slide_ratio", num(6.0)),
        ("bank_slide_exponent", num(1.2)),
        ("bank_to_turn_ratio", num(3.1416)),
        ("bank_turn_exponent", num(1.1)),
        ("bank_fraction", num(0.65)),
        ("bank_rate", num(12.0)),
        ("wheel_acceleration", num(7.0)),
        ("gyroscopic_damping", num(3.0)),
    ]));
    src.drive = drive;
    src.gears = vec![fields(GEAR_FIELDS, &[("gear_ratio", num(-0.4))]), fields(GEAR_FIELDS, &[("gear_ratio", num(1.0))])];
    src.root.extend(fields(BOOST_FIELDS, &[
        ("boost_peak_power", num(6.0)),
        ("boost_rise_power", num(0.05)),
        ("boost_peak_time", num(0.6)),
        ("boost_fall_power", num(0.1)),
        ("boost_dead_time", num(3.0)),
    ]));
    let halo2 = names(&["default_material", "tough_inorganic_rubber_hum_tire"]);
    let (tag, _) = vehicle_tag(&template(), &src, &halo2).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert_eq!(r.at("vehicle_type"), Some(&Val::Enum(1)));
    assert!((float(&r, "turn_rate") - 360.0).abs() < 1e-2);
    assert_eq!(float(&r, "engine_moment"), 2500.0);
    assert_eq!(float(&r, "wheel_circumference"), 6.0);
    assert_eq!(float(&r, "gears[0].speed_ratio"), -0.4);
    assert_eq!(float(&r, "gears[1].speed_ratio"), 1.0);
    assert_eq!(float(&r, "boost_peak"), 6.0);
    assert_eq!(float(&r, "boost_peak_duration"), 0.6);
    assert_eq!(float(&r, "boost_recovery_time"), 3.0);
    assert_eq!(r.at("h3_behaviours"), Some(&Val::Flags(BEHAVIOUR_CHOPPER)));
    assert_eq!(float(&r, "chopper_boost_push"), 6.0);
    assert_eq!(float(&r, "chopper_magic_turning_exponent"), 1.6);
    assert_eq!(float(&r, "chopper_bank_rate"), 12.0);
    assert_eq!(float(&r, "chopper_wheel_acceleration"), 7.0);
    assert_eq!(float(&r, "chopper_gyroscopic_damping"), 3.0);
    assert!(matches!(r.at("chopper_rotation_marker"), Some(Val::String(Str::Text(m))) if m == "antigrav_rotation"));
    assert_eq!(float(&r, "vtol_rotor_damping"), 0.0, "no vtol fields");
}

/// A Halo 3 vehicle of another type uses none of the extension, but as a
/// Halo 3 tag it has the whole root, the extension at its defaults: a
/// reader that goes by the format marker never reads past a retail root.
#[test]
fn a_vehicle_of_another_type_has_the_extension_at_its_defaults() {
    let (tag, _) = vehicle_tag(&template(), &source(), &names(&["default_material"])).unwrap();
    let tree = tag.tree().unwrap();
    assert_eq!(tree.format, tags::repo::TagFormat::Halo3);
    assert_eq!(tree.nodes[0].bytes.len(), 0x3d8);
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert_eq!(r.at("h3_behaviours"), Some(&Val::Flags(0)));
}

/// Fields Halo 3 has under the same name and unit are carried into the
/// root; one it lacks keeps the template's.
#[test]
fn the_shared_vehicle_fields_carry_when_halo_3_has_them() {
    let mut src = source();
    src.root.extend(fields(VEHICLE_FIELDS, &[("maximum_flipping_angular_velocity", num(4.5)), ("blur_speed", num(7.0))]));
    src.root.remove("crouch_transition_time");
    let halo2 = names(&["default_material", "tough_inorganic_rubber_hum_tire"]);
    let (tag, _) = vehicle_tag(&template(), &src, &halo2).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert_eq!(float(&r, "maximum_flipping_angular_velocity"), 4.5);
    assert_eq!(float(&r, "blur_speed"), 7.0);
}

/// A drive number Halo 2 stands still or divides on, at zero in Halo 3's
/// block, is named and left at the template's; a good one is not.
#[test]
fn a_drive_that_could_not_move_is_named_and_keeps_the_template() {
    let jeep = DRIVE_FIELDS.iter().find(|(b, _)| *b == "human_jeep_type").unwrap().1;
    let good = fields(jeep, &[
        ("engine_moment", num(2000.0)),
        ("engine_maximum_angular_velocity", num(6.0)),
        ("wheel_circumferance", num(5.0)),
    ]);
    assert!(drive_problems("human_jeep_type", &good).is_empty());
    let mut bad = good.clone();
    bad.insert("wheel_circumferance".into(), num(0.0));
    assert_eq!(drive_problems("human_jeep_type", &bad), vec!["wheel_circumferance"]);
    assert!(drive_problems("turret_type", &bad).is_empty(), "a turret does not drive");
    let halo2 = names(&["default_material", "tough_inorganic_rubber_hum_tire"]);
    let mut src = source();
    src.drive = bad;
    let (_, losses) = vehicle_tag(&template(), &src, &halo2).unwrap();
    assert!(losses.iter().any(|l| l.contains("wheel_circumferance is not above zero")), "{losses:?}");
    src.gears = Vec::new();
    let (_, losses) = vehicle_tag(&template(), &src, &halo2).unwrap();
    assert!(losses.iter().any(|l| l.contains("has no gears")), "{losses:?}");
}

// ---- the disc -------------------------------------------------------------------

/// A Halo 2 template of each vehicle type, made from the definition (the
/// disc tier reads no store).
fn synthetic(key: &TagKey) -> std::result::Result<LooseTag, String> {
    let d = vehi_def();
    let mut r = defs::default_record(d);
    let path = VEHICLES.iter().find(|(_, t)| t.eq_ignore_ascii_case(&key.path)).map(|(h3, _)| *h3).unwrap_or("");
    let ty = if path.contains("turret") || path.contains("shade") || path.contains("pelican_rocket_pod") {
        6
    } else if path.contains("ghost") || path.contains("wraith") {
        4
    } else if path.contains("banshee") {
        5
    } else if path.contains("scorpion") {
        0
    } else if path.contains("hornet") || path.contains("phantom") || path.contains("pelican") {
        3
    } else {
        1
    };
    r.set("vehicle_type", Val::Enum(ty)).unwrap();
    defs::encode(d, key.clone(), &r, Region::Metadata).map_err(|e| e.to_string())
}

/// Exercise every Sierra vehicle with the campaign's exported templates and
/// the shared material index used by h3_store_import. No H2 map is opened.
#[test]
#[ignore = "reads Sierra 117 ($H3_ISO) and an extracted Halo 2 tag tree ($H2_TAGS)"]
fn disc_sierra_vehicles_convert_from_loose_tags() {
    use tags::repo::{TagRepo, TagSource};

    let path = iso_path().expect("set H3_ISO");
    let root = std::path::PathBuf::from(std::env::var_os("H2_TAGS").expect("set H2_TAGS"));
    let mut repo = TagRepo::gameplay(&root, map::CacheType::Campaign).unwrap();
    let mut shared = TagRepo::gameplay(&root, map::CacheType::Multiplayer).unwrap();
    let globals = h1_objects::base::stored_materials(&mut shared).unwrap();
    let mut set =
        h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "010_jungle").unwrap();
    let globals = crate::materials::globals(&globals, &crate::materials::read_globals(&mut set.main).unwrap());
    let mut templates = |key: &TagKey| {
        repo.read(key).map_err(|e| e.to_string())?.ok_or_else(|| format!("missing {key}"))
    };
    let ids = set.main.tags_of_group(group());
    assert_eq!(ids.len(), 9);
    let mut failures = Vec::new();
    for id in ids {
        let name = set.main.tag_name(id).unwrap().to_owned();
        let c = match convert_vehicle(&mut set, id, "halo3\\", &globals, &mut templates) {
            Ok(c) => c,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        assert_eq!(c.vehicles[0].key, k(b"vehi", &format!("halo3\\{name}")));
        for tag in &c.object.tags {
            tag.to_store().unwrap_or_else(|e| panic!("{name}: {}: {e}", tag.key));
        }
        if matches!(name.as_str(), r"objects\vehicles\phantom\phantom" | r"objects\vehicles\pelican\pelican") {
            let r = defs::decode(vehi_def(), &c.vehicles[0]).unwrap();
            assert_eq!(r.at("vehicle_type"), Some(&Val::Enum(3)));
            assert_eq!(float(&r, "maximum_reverse_speed"), 10.0);
            assert_eq!(float(&r, "slide_acceleration"), 12.0);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Riverworld's warthog (with its chaingun, gauss and troop turrets),
/// mongoose, ghost, banshee, scorpion, wraith and machine-gun turret
/// convert: each `vehi` and chain lays out for the store, the warthog's
/// variants attach its turrets, the physics model is one body of Halo 3's
/// mass, and every seat has a label, a marker the model has (or none) and a flag word Halo 2 reads.
///
/// ```sh
/// H3_ISO=disc/halo3.iso H2_DISC=disc/halo2.iso cargo xtask test -p h3_convert --disc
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
        h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "riverworld").unwrap();
    // The globals a conversion indexes, as the import's: Halo 2's, then
    // this map's Halo 3 materials, ported.
    let halo2 = crate::materials::globals(&halo2, &crate::materials::read_globals(&mut set.main).unwrap());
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
            // The driver's camera track is Halo 3's own `trak`, written as a Halo 2 `trak`
            // (the layout the `h3-map` `trak` definition names, proven here on retail).
            let Some(Val::Block(seats)) = r.at("seats") else { panic!("{leaf}: seats") };
            let track = key_ref(&seats[0], "camera_tracks[0].track").unwrap_or_else(|| panic!("{leaf}: the driver has no camera track"));
            assert!(track.path.starts_with("halo3\\"), "{track}");
            let t = c.object.tags.iter().find(|t| t.key == track).unwrap_or_else(|| panic!("{track} is not written"));
            let tr = defs::from_built(def(b"trak"), &t.root).unwrap();
            assert!(matches!(tr.at("control_points"), Some(Val::Block(p)) if p.len() >= 2));
            let turrets: Vec<&str> = c.vehicles.iter().map(|t| t.key.path.as_str()).collect();
            for t in ["chaingun", "gauss", "troop"] {
                assert!(turrets.iter().any(|p| p.ends_with(&format!("turrets\\{t}\\{t}"))), "{t}: {turrets:?}");
            }
            let hlmt = c.object.tags.iter().find(|t| t.key.group == FourCC(*b"hlmt") && t.key.path.ends_with("warthog\\warthog")).unwrap();
            let h = defs::from_built(Defs::builtin().group(FourCC(*b"hlmt")).unwrap(), &hlmt.root).unwrap();
            assert_eq!(h.at("lod_distances"), Some(&Val::floats(&[0.0, 0.0, 0.0, 0.0, 15.0])));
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
            h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), map).unwrap();
        // The globals a conversion indexes, as the import's: Halo 2's, then
        // this map's Halo 3 materials, ported.
        let halo2 = crate::materials::globals(&halo2, &crate::materials::read_globals(&mut set.main).unwrap());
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

/// Riverworld's Hornet and Chopper convert: the Hornet over a type 3
/// template with Halo 3's speeds derived (9 forward, 6 slide), the Chopper
/// over the jeep with its two gears and hover points; both carry the
/// engine extension's signature and their behaviour bit.
///
/// ```sh
/// H3_ISO=disc/halo3.iso H2_DISC=disc/halo2.iso cargo xtask test -p h3_convert --disc
/// ```
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and the Halo 2 disc ($H2_DISC)"]
fn disc_riverworld_hornet_and_chopper_convert_with_the_extension() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let halo2 = disc_halo2_globals();
    let mut set =
        h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "riverworld").unwrap();
    // The globals a conversion indexes, as the import's: Halo 2's, then
    // this map's Halo 3 materials, ported.
    let halo2 = crate::materials::globals(&halo2, &crate::materials::read_globals(&mut set.main).unwrap());
    for (leaf, ty, bit) in [
        ("objects\\vehicles\\hornet\\hornet", 3, BEHAVIOUR_VTOL),
        ("objects\\vehicles\\brute_chopper\\brute_chopper", 1, BEHAVIOUR_CHOPPER),
    ] {
        let id = set.main.find_tag(leaf, group()).unwrap_or_else(|| panic!("riverworld has no {leaf}"));
        let c = convert_vehicle(&mut set, id, "halo3\\", &halo2, &mut synthetic)
            .unwrap_or_else(|e| panic!("{leaf}: {e}"));
        for t in &c.object.tags {
            t.to_store().unwrap_or_else(|e| panic!("{leaf}: {} does not lay out: {e}", t.key));
        }
        let tree = c.vehicles[0].tree().unwrap();
        let root = &tree.nodes[0];
        assert_eq!(&root.bytes[0x300..0x304], &defs::EXTENSION_SIGNATURE.to_le_bytes(), "{leaf}");
        assert_eq!(tree.format, tags::repo::TagFormat::Halo3, "{leaf}");
        let r = defs::decode(vehi_def(), &c.vehicles[0]).unwrap();
        assert_eq!(r.at("vehicle_type"), Some(&Val::Enum(ty)), "{leaf}");
        assert_eq!(r.at("h3_behaviours"), Some(&Val::Flags(bit)), "{leaf}");
        if ty == 3 {
            assert!((float(&r, "maximum_forward_speed") - 9.0).abs() < 1e-2);
            assert!((float(&r, "maximum_left_slide") - 6.0).abs() < 1e-2);
            assert_eq!(float(&r, "vtol_rotor_damping"), 2.25);
        } else {
            let Some(Val::Block(gears)) = r.at("gears") else { panic!("gears") };
            assert_eq!(gears.len(), 2);
            let Some(Val::Block(hover)) = r.at("anti_gravity_points") else { panic!("hover") };
            assert!(!hover.is_empty(), "the Chopper's rear hovers");
            assert_eq!(float(&r, "chopper_gyroscopic_damping"), 3.0);
            assert_eq!(float(&r, "boost_peak"), 6.0);
        }
        eprintln!("{leaf}: {} vehi, {} tags, {} losses", c.vehicles.len(), c.object.tags.len(), c.object.losses.len());
        for (k, l) in &c.object.losses {
            eprintln!("  {k}: {l}");
        }
    }
}

#[test]
fn seat_flags_keep_bits_0_to_19_and_carry_the_rest() {
    // Driver, gunner, allow-AI-noncombatants and boarding are kept as they are.
    let kept = (1 << 2) | (1 << 3) | (1 << 10) | (1 << 11) | (1 << 18) | (1 << 19);
    assert_eq!(
        seat_flags(kept | 1 << 22 | 1 << 24, -1),
        (kept | 1 << 22 | 1 << 24, vec!["allows exit and detach", "exits to ground"])
    );
    // A seat naming a boarding target is a boarding seat.
    assert_eq!(seat_flags(1 << 2, 1), (1 << 2 | SEAT_BOARDING, vec![]));
    assert_eq!(seat_flags(0, 0).0, SEAT_BOARDING);
    assert_eq!(seat_flags(0, -1), (0, vec![]));
}

#[test]
fn a_passenger_that_prevents_stowing_allows_weapons_and_a_driver_does_not() {
    let (passenger, names) = seat_flags(1 << 30 | 1 << 20, -1);
    assert_eq!(passenger, 1 << 30 | 1 << 20 | SEAT_ALLOWS_WEAPONS);
    assert_eq!(names, vec!["melee instant killable", "prevents weapon stowing"]);
    assert_eq!(seat_flags(1 << 30 | 1 << 2, -1).0 & SEAT_ALLOWS_WEAPONS, 0, "driver");
    assert_eq!(seat_flags(1 << 30 | 1 << 3, -1).0 & SEAT_ALLOWS_WEAPONS, 0, "gunner");
}

#[test]
fn a_seat_marker_the_model_lacks_falls_to_the_templates_then_the_origin() {
    let markers = names(&["driver", "passenger_enter"]);
    assert_eq!(seat_marker("driver", "x", &markers), ("driver".into(), false));
    assert_eq!(seat_marker("", "x", &markers), (String::new(), false));
    assert_eq!(seat_marker("side_enter", "passenger_enter", &markers), ("passenger_enter".into(), true));
    assert_eq!(seat_marker("side_enter", "warthog_enter", &markers), (String::new(), true));
}

#[test]
fn a_seat_label_the_graph_lacks_takes_the_templates() {
    let modes = names(&["mongoose_d"]);
    assert_eq!(seat_label("mongoose_d", "warthog_d", &modes), "mongoose_d");
    assert_eq!(seat_label("mongoose_p", "warthog_p", &modes), "warthog_p");
    assert_eq!(seat_label("mongoose_p", "warthog_p", &[]), "mongoose_p", "no graph: the label stays");
}

#[test]
fn a_seat_is_aliased_and_its_markers_mended_in_the_tag() {
    let mut src = source();
    src.graph_modes = names(&["other"]);
    src.seats[1] = {
        let mut f = src.seats[1].clone();
        f.insert("entry_marker_s_name".into(), txt("missing_enter"));
        f.insert("boarding_seat_index".into(), int(0));
        f
    };
    let halo2 = names(&["default_material", "tough_inorganic_rubber_hum_tire"]);
    let (tag, losses) = vehicle_tag(&template(), &src, &halo2).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    let Some(Val::Block(seats)) = r.at("seats") else { panic!("seats") };
    assert!(matches!(seats[1].get("label"), Some(Val::String(Str::Text(m))) if m == "warthog_p"));
    assert!(matches!(seats[1].get("entry_marker_name"), Some(Val::String(Str::Null))) || matches!(seats[1].get("entry_marker_name"), Some(Val::String(Str::Text(m))) if m.is_empty()), "{:?}", seats[1].get("entry_marker_name"));
    assert!(matches!(seats[1].get("flags"), Some(Val::Flags(f)) if f & SEAT_BOARDING != 0));
    assert!(losses.iter().any(|l| l.contains("seat 1") && l.contains("warthog_p")), "{losses:?}");
}

/// A vehicle's `hlmt` takes Halo 3's damage information through the
/// biped path: body vitality and every section with its name and health.
#[test]
fn vehicle_hlmt_carries_its_own_damage() {
    use h3_map::biped::{DamageInformation, DamageSection};
    let section = |vitality: f32| DamageSection {
        name: 0,
        flags: 0,
        vitality_percentage: vitality,
        stun_time: 0.0,
        recharge_time: 0.0,
        runtime_recharge_velocity: 0.0,
        instant_responses: Vec::new(),
    };
    let info = DamageInformation {
        flags: 0,
        indirect_material: 0,
        shield_material: 0,
        maximum_vitality: 350.0,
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
        sections: vec![section(0.5), section(1.0)],
        ..Default::default()
    };
    let d = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();
    let mut r = defs::default_record(d);
    let names = vec!["tire_lf".to_owned(), "hull".to_owned()];
    crate::characters::damage_information(&mut r, &info, &names, &Default::default(), &|_| String::new()).unwrap();
    let Some(Val::Block(b)) = r.at("new_damage_info") else { panic!("damage block") };
    assert!(matches!(b[0].at("maximum_vitality"), Some(Val::Float(v)) if *v == 350.0));
    let Some(Val::Block(s)) = b[0].at("damage_sections") else { panic!("sections") };
    assert_eq!(s.len(), 2);
    assert!(matches!(s[0].at("name"), Some(Val::String(Str::Text(n))) if n == "tire_lf"));
    assert!(matches!(s[0].at("vitality_percentage"), Some(Val::Float(v)) if *v == 0.5));
    assert!(matches!(s[1].at("name"), Some(Val::String(Str::Text(n))) if n == "hull"));
}

/// The Halo 3 engine loop replaces the sound of the template's looping
/// sound attachment, which keeps its marker (even one the model lacks) and
/// its speed functions; an extra Halo 3 loop is named.
#[test]
fn a_vehicle_s_engine_loop_is_halo_3_s_over_the_template_s_attachment() {
    let d = vehi_def();
    let mut r = defs::decode(d, &template()).unwrap();
    let ad = d.child("unit.obje.attachments").unwrap();
    let mut a = defs::default_record(ad);
    a.set("type", Val::Ref { group: FourCC(*b"lsnd").as_u32(), target: Target::Key(k(b"lsnd", "sound\\vehicles\\warthog\\engine")) })
        .unwrap();
    a.set("marker", Val::text("halo2_only_engine")).unwrap();
    a.set("primary_scale", Val::text("engine_speed")).unwrap();
    r.set("unit.obje.attachments", Val::Block(vec![a])).unwrap();
    let t = defs::encode(d, k(b"vehi", "objects\\vehicles\\warthog\\warthog"), &r, Region::Metadata).unwrap();
    let mut src = source();
    let h3 = k(b"lsnd", "halo3\\sound\\vehicles\\mongoose\\engine");
    src.engine_sounds = vec![h3.clone(), k(b"lsnd", "halo3\\sound\\vehicles\\mongoose\\second")];
    let (tag, losses) = vehicle_tag(&t, &src, &names(&["default_material", "tough_inorganic_rubber_hum_tire"])).unwrap();
    let r = defs::decode(d, &tag).unwrap();
    let Some(Val::Block(b)) = r.at("unit.obje.attachments") else { panic!("attachments") };
    assert_eq!(b.len(), 2, "the second loop rides a copy of the template's attachment");
    assert!(matches!(b[0].get("type"), Some(Val::Ref { target: Target::Key(x), .. }) if *x == h3));
    assert!(matches!(b[0].get("primary_scale"), Some(Val::String(Str::Text(m))) if m == "engine_speed"));
    assert!(matches!(b[1].get("type"), Some(Val::Ref { target: Target::Key(x), .. }) if x.path.ends_with("second")));
    assert!(matches!(b[1].get("primary_scale"), Some(Val::String(Str::Text(m))) if m == "engine_speed"));
    assert!(!losses.iter().any(|l| l.contains("looping sounds are left out")), "{losses:?}");
}

/// With no Halo 3 engine loop the template's attachment is untouched.
#[test]
fn a_vehicle_with_no_engine_loop_keeps_the_template_s() {
    let (_, losses) = vehicle_tag(&template(), &source(), &names(&["default_material", "tough_inorganic_rubber_hum_tire"])).unwrap();
    assert!(!losses.iter().any(|l| l.contains("looping")), "{losses:?}");
}

// ---------------------------------------------------------------------------
// Moving parts: object functions beside the graph's object overlays.

fn function(export: &str, import: &str, scale_by: &str, data: Vec<u8>) -> FunctionSource {
    FunctionSource {
        flags: 0x1,
        import: import.into(),
        export: export.into(),
        turn_off_with: String::new(),
        minimum: 0.5,
        data,
        scale_by: scale_by.into(),
    }
}

/// A Halo 3 mapping function as the retail disc stores it (a one-piece
/// multi-spline: slope 1.25, intercept 2.25 over any input; the header's
/// range 2 to 5, flags `0x34`) and the Halo 2 linear function it converts to.
fn linear_pair() -> (Vec<u8>, Vec<u8>) {
    use tags::effects::function::{Function, FunctionType, HEADER_LEN};
    let be = |x: u32| x.to_be_bytes();
    let mut h3 = vec![8, 0x34, 0, 0];
    h3.extend(be(2.0f32.to_bits()));
    h3.extend(be(5.0f32.to_bits()));
    h3.extend([0u8; 0x10]);
    h3.extend(be(20));
    h3.extend(be(1));
    h3.extend([4, 0, 0, 0xcd]);
    h3.extend(be(0x7f7f_ffff));
    h3.extend(be(1.25f32.to_bits()));
    h3.extend(be(2.25f32.to_bits()));
    let len = FunctionType::Linear.blob_len().unwrap();
    let mut payload = vec![0u8; len - HEADER_LEN];
    for set in 0..2 {
        payload[4 * (6 * set + 4)..][..4].copy_from_slice(&1.25f32.to_le_bytes());
        payload[4 * (6 * set + 5)..][..4].copy_from_slice(&2.25f32.to_le_bytes());
    }
    let h2 = Function { kind: FunctionType::Linear, flags: 0x34, sub_types: [0, 0], range: [2.0, 5.0], unknown_0c: [0; 8], payload }.to_bytes();
    (h2, h3)
}

/// Halo 3's mapping function layout (a `0x20` header, the bytes that follow
/// at `+0x1c`, then a set of per-type data) as Halo 2's blob: the retail
/// player responses' transition, constant and one-piece multi-spline.
#[test]
fn halo_3_mapping_bytes_convert_to_a_halo_2_blob() {
    use tags::effects::function::{Function, FunctionType, Set};
    let (h2, h3) = linear_pair();
    assert_eq!(vehicle_functions::blob(&h3), Some(h2));
    assert_eq!(vehicle_functions::blob(&[1, 2, 3]), None, "shorter than a header");
    assert_eq!(vehicle_functions::blob(&h3[..h3.len() - 4]), None, "a length its header does not state");
    let be = |x: f32| x.to_bits().to_be_bytes();
    let head = |kind: u8, flags: u8, rest: u32| {
        let mut v = vec![kind, flags, 0, 0];
        v.extend(be(0.8));
        v.extend(be(0.8));
        v.extend([0u8; 8]);
        v.extend(be(0.49));
        v.extend(be(0.5));
        v.extend(rest.to_be_bytes());
        v
    };
    // strike_melee's vibration: a transition from 0.8 to 0.4 by shape 1.
    let mut transition = head(2, 0x34, 12);
    transition.extend([1, 0xcd, 0xcd, 0xcd]);
    transition.extend(be(0.8));
    transition.extend(be(0.4));
    let f = Function::parse(&vehicle_functions::blob(&transition).unwrap()).unwrap();
    assert_eq!((f.kind, f.flags, f.sub_types[0], f.range), (FunctionType::Transition, 0x34, 1, [0.8, 0.8]));
    assert_eq!(f.set_values(0), Some(Set::Transition { from: 0.8, to: 0.4 }));
    // A periodic wave: the wave byte, then frequency, phase, minimum, maximum.
    let mut periodic = head(3, 0x34, 20);
    periodic.extend([2, 0xcd, 0xcd, 0xcd]);
    for x in [2.0, 0.25, 0.1, 0.9] {
        periodic.extend(be(x));
    }
    let f = Function::parse(&vehicle_functions::blob(&periodic).unwrap()).unwrap();
    assert_eq!((f.kind, f.sub_types[0]), (FunctionType::Periodic, 2));
    assert_eq!(f.set_values(0), Some(Set::Periodic { frequency: 2.0, phase: 0.25, minimum: 0.1, maximum: 0.9 }));
    // A constant holds its value in the header's range, mapped onto it: the
    // raw-output nibble would read the function's own 0.
    let f = Function::parse(&vehicle_functions::blob(&head(1, 0x34, 0)).unwrap()).unwrap();
    assert_eq!((f.kind, f.flags, f.range), (FunctionType::Constant, 0x04, [0.8, 0.8]));
    // A ranged transition has its second set after the first.
    let mut ranged = head(2, 0x35, 24);
    for (shape, from, to) in [(1u8, 0.0, 1.0), (3, 0.5, 0.75)] {
        ranged.extend([shape, 0xcd, 0xcd, 0xcd]);
        ranged.extend(be(from));
        ranged.extend(be(to));
    }
    let f = Function::parse(&vehicle_functions::blob(&ranged).unwrap()).unwrap();
    assert_eq!(f.sub_types, [1, 3]);
    assert_eq!((f.set_values(0), f.set_values(1)), (Some(Set::Transition { from: 0.0, to: 1.0 }), Some(Set::Transition { from: 0.5, to: 0.75 })));
    // A shape Halo 2's table lacks, a kind this does not read and a
    // multi-spline of several pieces are not converted.
    let mut shape = head(2, 0x34, 12);
    shape.extend([9, 0xcd, 0xcd, 0xcd]);
    shape.extend(be(0.0));
    shape.extend(be(1.0));
    assert_eq!(vehicle_functions::blob(&shape), None);
    assert_eq!(vehicle_functions::blob(&head(7, 0x34, 0)), None);
    let mut pieces = head(8, 0x34, 36);
    pieces.extend(2u32.to_be_bytes());
    pieces.extend([4, 0, 0, 0xcd]);
    pieces.extend(be(0.5));
    pieces.extend(be(1.0));
    pieces.extend(be(0.0));
    pieces.extend([4, 0, 0, 0xcd]);
    pieces.extend(0x7f7f_ffffu32.to_be_bytes());
    pieces.extend(be(0.0));
    pieces.extend(be(0.5));
    assert_eq!(vehicle_functions::blob(&pieces), None);
    let identity = vehicle_functions::identity();
    assert!(Function::parse(&identity).is_ok());
}

#[test]
fn the_overlays_functions_and_what_they_scale_by_are_wanted() {
    let all = vec![
        function("wheel_fl", "front_left_tire_velocity", "wheel_scale", vec![]),
        function("wheel_scale", "speed_absolute", "", vec![]),
        function("unused", "thrust", "", vec![]),
        function("barrel", "barrel_spin", "", vec![]),
    ];
    let got: Vec<&str> = vehicle_functions::wanted(&all, &names(&["wheel_fl", "absent", ""])).iter().map(|f| f.export.as_str()).collect();
    assert_eq!(got, ["wheel_fl", "wheel_scale"]);
}

#[test]
fn a_vehicle_carries_the_functions_its_overlays_name_after_the_templates() {
    let d = vehi_def();
    let ed = d.child("unit.obje.functions").unwrap();
    let mut r = defs::default_record(d);
    let mut have = defs::default_record(ed);
    have.set("output", Val::text("kept")).unwrap();
    r.set("unit.obje.functions", Val::Block(vec![have])).unwrap();
    let (h2, h3) = linear_pair();
    let all = vec![
        function("wheel_fl", "front_left_tire_velocity", "wheel_scale", h3),
        function("wheel_scale", "speed_absolute", "", vec![1, 2, 3]),
        function("kept", "thrust", "", vec![]),
    ];
    let mut losses = Vec::new();
    vehicle_functions::records(&mut r, ed, "unit.obje.functions", &all, &names(&["wheel_fl", "kept"]), &mut losses).unwrap();
    let Some(Val::Block(fs)) = r.at("unit.obje.functions") else { panic!("functions") };
    assert_eq!(fs.len(), 3, "the template's, then the two new");
    let text = |e: &Record, n: &str| match e.get(n) {
        Some(Val::String(Str::Text(t))) => t.clone(),
        other => panic!("{n}: {other:?}"),
    };
    assert_eq!(text(&fs[1], "output"), "wheel_fl");
    assert_eq!(text(&fs[1], "import_name"), "front_left_tire_velocity");
    assert_eq!(text(&fs[1], "scale_by"), "wheel_scale");
    assert_eq!(fs[1].get("default_function"), Some(&Val::Data(h2)));
    assert_eq!(fs[1].get("flags"), Some(&Val::Flags(1)));
    assert_eq!(text(&fs[2], "output"), "wheel_scale");
    assert_eq!(fs[2].get("default_function"), Some(&Val::Data(vehicle_functions::identity())));
    assert!(losses.iter().any(|l| l.contains("wheel_scale") && l.contains("identity")), "{losses:?}");
    assert!(losses.iter().any(|l| l.contains("kept") && l.contains("template")), "{losses:?}");
}

#[test]
fn a_vehicle_tag_writes_the_overlay_functions() {
    let mut src = source();
    src.functions = vec![function("wheel_fl", "front_left_tire_velocity", "", linear_pair().1)];
    src.overlay_functions = names(&["wheel_fl"]);
    let halo2 = names(&["default_material", "tough_inorganic_rubber_hum_tire"]);
    let (tag, _) = vehicle_tag(&template(), &src, &halo2).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    let Some(Val::Block(fs)) = r.at("unit.obje.functions") else { panic!("functions") };
    assert!(fs.iter().any(|e| matches!(e.get("output"), Some(Val::String(Str::Text(t))) if t == "wheel_fl")));
}

/// A Halo 2 template of vehicle type `ty` with no seats.
fn bare_template(ty: u32) -> LooseTag {
    let d = vehi_def();
    let mut r = defs::default_record(d);
    r.set("vehicle_type", Val::Enum(ty)).unwrap();
    defs::encode(d, k(b"vehi", "objects\\vehicles\\banshee\\banshee"), &r, Region::Metadata).unwrap()
}

/// The Banshee over type 5 (which runs its own roll and loop): Halo 3's
/// boost in Halo 2's boost words (not the Chopper's push), and no
/// engine-extension behaviour bit.
#[test]
fn the_banshee_carries_its_boost_and_runs_halo_2_s_tricks() {
    let mut src = source();
    src.type_block = "alien_fighter_type".into();
    src.vehicle_type = 5;
    src.gears = Vec::new();
    src.friction = Vec::new();
    let fighter = DRIVE_FIELDS.iter().find(|(b, _)| *b == "alien_fighter_type").unwrap().1;
    src.drive = fields(fighter, &[("maximum_forward_speed", num(24.0)), ("speed_acceleration", num(8.0))]);
    src.root.extend(fields(BOOST_FIELDS, &[
        ("boost_peak_power", num(2.0)),
        ("boost_peak_time", num(1.5)),
        ("boost_dead_time", num(4.0)),
    ]));
    let (tag, _) = vehicle_tag(&bare_template(5), &src, &names(&["default_material"])).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert_eq!(r.at("h3_behaviours"), Some(&Val::Flags(0)), "Halo 2's type 5 does the trick");
    assert_eq!(float(&r, "boost_peak"), 2.0);
    assert_eq!(float(&r, "boost_peak_duration"), 1.5);
    assert_eq!(float(&r, "boost_recovery_time"), 4.0);
    assert_eq!(float(&r, "chopper_boost_push"), 0.0, "the push is the Chopper's");
}

/// A Ghost gets Halo 3's boost numbers and no behaviour bit.
#[test]
fn the_ghost_boosts_on_halo_3_s_numbers() {
    let mut src = source();
    src.type_block = "alien_scout_type".into();
    src.vehicle_type = 4;
    src.gears = Vec::new();
    src.friction = Vec::new();
    let scout = DRIVE_FIELDS.iter().find(|(b, _)| *b == "alien_scout_type").unwrap().1;
    src.drive = fields(scout, &[("maximum_forward_speed", num(20.0)), ("speed_acceleration", num(6.0))]);
    src.root.extend(fields(BOOST_FIELDS, &[
        ("boost_peak_power", num(1.8)),
        ("boost_rise_power", num(0.05)),
        ("boost_peak_time", num(2.0)),
        ("boost_fall_power", num(0.1)),
        ("boost_dead_time", num(5.0)),
    ]));
    let (tag, _) = vehicle_tag(&bare_template(4), &src, &names(&["default_material"])).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert_eq!(float(&r, "boost_peak"), 1.8);
    assert_eq!(float(&r, "boost_rise_power"), 0.05);
    assert_eq!(float(&r, "boost_peak_duration"), 2.0);
    assert_eq!(float(&r, "boost_fall_power"), 0.1);
    assert_eq!(float(&r, "boost_recovery_time"), 5.0);
    assert_eq!(r.at("h3_behaviours"), Some(&Val::Flags(0)));
}

/// A Mongoose (jeep type) with boost numbers carries the boost bit; a jeep
/// with none (the Warthog) does not.
#[test]
fn a_boosting_jeep_carries_the_boost_bit() {
    let halo2 = names(&["default_material", "tough_inorganic_rubber_hum_tire"]);
    let mut src = source();
    src.root.extend(fields(BOOST_FIELDS, &[
        ("boost_peak_power", num(1.6)),
        ("boost_rise_power", num(0.05)),
        ("boost_peak_time", num(2.0)),
        ("boost_fall_power", num(0.1)),
        ("boost_dead_time", num(4.0)),
    ]));
    let (tag, _) = vehicle_tag(&template(), &src, &halo2).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert_eq!(r.at("h3_behaviours"), Some(&Val::Flags(BEHAVIOUR_BOOST)));
    assert_eq!(float(&r, "boost_peak"), 1.6);
    let mut src = source();
    src.root.extend(fields(BOOST_FIELDS, &[
        ("boost_peak_power", num(0.0)),
        ("boost_rise_power", num(0.0)),
        ("boost_peak_time", num(0.0)),
        ("boost_fall_power", num(0.0)),
        ("boost_dead_time", num(0.0)),
    ]));
    let (tag, _) = vehicle_tag(&template(), &src, &halo2).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert_eq!(r.at("h3_behaviours"), Some(&Val::Flags(0)));
}

/// A converted `foot` replaces the template's material effects.
#[test]
fn a_vehicle_takes_its_converted_material_effects() {
    let mut src = source();
    let halo2 = names(&["default_material", "tough_inorganic_rubber_hum_tire"]);
    let foot = k(b"foot", "halo3\\globals\\mongoose_foot");
    src.foot = Some(foot.clone());
    let (tag, _) = vehicle_tag(&template(), &src, &halo2).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    match r.at("unit.obje.material_effects") {
        Some(Val::Ref { target: Target::Key(x), .. }) => assert_eq!(*x, foot),
        v => panic!("material effects {v:?}"),
    }
}

// ---- the Prowler and the Elephant ------------------------------------------------

/// The Prowler's scout block as the Sandtrap disc holds it (`mauler`): all
/// speeds and slides zero, thrust 10 forward and 5 back, drag 0.45 and
/// constant deceleration 2.5, specific type 4 (hovercraft).
fn prowler_drive() -> Fields {
    let scout = DRIVE_FIELDS.iter().find(|(b, _)| *b == "alien_scout_type").unwrap().1;
    let mut f = fields(scout, &[
        ("overdampen_cusp_angle", num(0.04363)),
        ("overdampen_exponent", num(1.15)),
        ("speed_acceleration", num(10.0)),
        ("speed_deceleration", num(5.0)),
        ("drag_coeficient", num(0.45)),
        ("constant_deceleration", num(2.5)),
        ("torque_scale", num(1.7)),
    ]);
    f.insert("specific_type".into(), int(SCOUT_HOVERCRAFT));
    f
}

/// A Halo 2 Ghost template: type 4 at the Ghost's speeds.
fn ghost() -> LooseTag {
    let d = vehi_def();
    let mut r = defs::default_record(d);
    r.set("vehicle_type", Val::Enum(4)).unwrap();
    r.set("maximum_forward_speed", Val::Float(5.0)).unwrap();
    r.set("maximum_reverse_speed", Val::Float(2.5)).unwrap();
    r.set("maximum_left_slide", Val::Float(2.5)).unwrap();
    r.set("maximum_right_slide", Val::Float(2.5)).unwrap();
    defs::encode(d, k(b"vehi", "objects\\vehicles\\ghost\\ghost"), &r, Region::Metadata).unwrap()
}

/// The scout update's drag: the constant below `sqrt(constant) / drag`,
/// the quadratic term above; thrust 10 against 0.45 and 2.5 meets it at
/// `sqrt(10) / 0.45`, thrust 5 at `sqrt(5) / 0.45`.
#[test]
fn the_prowler_s_speeds_are_where_its_thrust_meets_the_scout_drag() {
    assert!((scout_drag(2.0, 0.45, 2.5) - 2.5).abs() < 1e-4, "the constant rules below 3.51");
    assert!((scout_drag(8.0, 0.45, 2.5) - (0.45f32 * 8.0).powi(2)).abs() < 1e-4);
    assert_eq!(scout_drag(0.0, 0.45, 2.5), 0.0, "at rest nothing drags");
    let [fwd, rev] = hover_speeds(&prowler_drive()).unwrap();
    assert!((fwd - 10.0f32.sqrt() / 0.45).abs() < 1e-3, "{fwd}");
    assert!((rev - 5.0f32.sqrt() / 0.45).abs() < 1e-3, "{rev}");
    let mut ghost = prowler_drive();
    ghost.insert("specific_type".into(), int(1));
    assert_eq!(hover_speeds(&ghost), None, "a Ghost carries its speed fields");
}

/// The Prowler over the Ghost template: Halo 3's derived speeds replace the
/// Ghost's 5 and 2.5, the slides are none, the numbers with no field are
/// named, and a Ghost (specific type 1) keeps copying its own speeds.
#[test]
fn the_prowler_drives_at_its_halo_3_speeds_not_the_ghost_s() {
    let mut src = source();
    src.type_block = "alien_scout_type".into();
    src.vehicle_type = 4;
    src.drive = prowler_drive();
    src.gears = Vec::new();
    src.friction = Vec::new();
    let (tag, losses) = vehicle_tag(&ghost(), &src, &names(&["default_material"])).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert!((float(&r, "maximum_forward_speed") - 7.027).abs() < 1e-2, "{}", float(&r, "maximum_forward_speed"));
    assert!((float(&r, "maximum_reverse_speed") - 4.969).abs() < 1e-2);
    assert_eq!(float(&r, "maximum_left_slide"), 0.0);
    assert_eq!(float(&r, "maximum_right_slide"), 0.0);
    assert_eq!(float(&r, "speed_acceleration"), 10.0);
    assert_eq!(float(&r, "speed_deceleration"), 5.0);
    assert!(losses.iter().any(|l| l.contains("speeds derived from Halo 3's thrust and drag")), "{losses:?}");
    assert!(
        losses.iter().any(|l| l.contains("alien_scout_type numbers with no Halo 2 field") && l.contains("torque_scale")),
        "{losses:?}"
    );
    assert!(!losses.iter().any(|l| l.contains("is not above zero")), "{losses:?}");
    // The Ghost: its own speeds.
    let mut g = prowler_drive();
    g.insert("specific_type".into(), int(1));
    for (n, v) in [("maximum_forward_speed", 5.0), ("maximum_reverse_speed", 2.5), ("maximum_left_slide", 2.5)] {
        g.insert(n.into(), num(v));
    }
    src.drive = g;
    let (tag, _) = vehicle_tag(&ghost(), &src, &names(&["default_material"])).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert_eq!(float(&r, "maximum_forward_speed"), 5.0);
    assert_eq!(float(&r, "maximum_left_slide"), 2.5);
}

/// The Elephant's tank block as the Sandtrap disc holds it (`behemoth`):
/// both forward differentials 0.4, accelerating at 2.5 and decelerating
/// at 3.0. They land in Halo 2's slide fields, which its tank steering
/// reads, so the Elephant no longer turns by the Scorpion's.
#[test]
fn the_elephant_steers_by_its_halo_3_differentials() {
    let tank = DRIVE_FIELDS.iter().find(|(b, _)| *b == "human_tank_type").unwrap().1;
    let mut src = source();
    src.type_block = "human_tank_type".into();
    src.vehicle_type = 0;
    src.drive = fields(tank, &[
        ("engine_moment", num(1.0)),
        ("engine_maximum_angular_velocity", num(1.0)),
        ("wheel_circumference", num(1.0)),
        ("maximum_left_differential", num(0.4)),
        ("maximum_right_differential", num(0.4)),
        ("differential_acceleration", num(2.5)),
        ("differential_deceleration", num(3.0)),
    ]);
    src.gears = Vec::new();
    src.friction = Vec::new();
    // Halo 2's Scorpion, the tank template the Elephant is written over.
    let scorpion = {
        let d = vehi_def();
        let mut r = defs::default_record(d);
        r.set("vehicle_type", Val::Enum(0)).unwrap();
        defs::encode(d, k(b"vehi", "objects\\vehicles\\scorpion\\scorpion"), &r, Region::Metadata).unwrap()
    };
    let (tag, _) = vehicle_tag(&scorpion, &src, &names(&["default_material"])).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert!((float(&r, "maximum_left_slide") - 0.4).abs() < 1e-6, "{}", float(&r, "maximum_left_slide"));
    assert!((float(&r, "maximum_right_slide") - 0.4).abs() < 1e-6);
    assert!((float(&r, "slide_acceleration") - 2.5).abs() < 1e-6);
    assert!((float(&r, "slide_deceleration") - 3.0).abs() < 1e-6);
}


/// The five density classes read the water's drag past `k`, `q`, `e`:
/// super floater, floater, neutral, sinker, super sinker; `default` is what
/// the object is, `none` and an unknown class give none.
#[test]
fn a_water_density_class_picks_its_value_of_the_waters_drag() {
    let drag = [0.1, 0.2, 2.0, 0.25, 0.5, 1.0, 2.0, 4.0];
    let pick = |c| water_class_value(&drag, c, Unset::Sinks);
    assert_eq!([pick(1), pick(2), pick(3), pick(4), pick(5)], [Some(0.25), Some(0.5), Some(1.0), Some(2.0), Some(4.0)]);
    assert_eq!(pick(0), Some(4.0), "a vehicle's default sinks");
    assert_eq!(water_class_value(&drag, 0, Unset::Floats), Some(0.5), "anything else's floats");
    assert_eq!(pick(6), None, "none");
    assert_eq!(pick(9), None);
}

fn body() -> WaterBody {
    WaterBody {
        min: [-2.0, -1.0, -0.5],
        max: [2.0, 1.0, 0.5],
        center_of_mass: [0.0, 0.0, 0.1],
        mass: 3293.4,
    }
}

/// The water values are the body's box, centre and mass, the water's
/// drag and the class's density; a box with no height or a class of
/// `none` writes none.
#[test]
fn the_water_values_come_from_the_body_the_material_and_the_class() {
    let drag = [0.1, 0.2, 2.0, 0.25, 0.5, 1.0, 2.0, 4.0];
    let w = water_of(2, Unset::Sinks, &body(), &drag).unwrap();
    assert_eq!(w.density, 0.5);
    assert_eq!(w.drag, [0.1, 0.2, 2.0]);
    assert_eq!((w.min, w.max, w.center_of_mass, w.mass), ([-2.0, -1.0, -0.5], [2.0, 1.0, 0.5], [0.0, 0.0, 0.1], 3293.4));
    assert!(water_of(6, Unset::Sinks, &body(), &drag).is_none());
    assert!(water_of(2, Unset::Sinks, &WaterBody { max: body().min, ..body() }, &drag).is_none());
    assert!(water_of(2, Unset::Sinks, &WaterBody { mass: 0.0, ..body() }, &drag).is_none());
}

/// A vehicle with water values carries them in the extension with the
/// buoyancy bit; one with none writes none.
#[test]
fn a_floating_vehicle_carries_its_water_values_in_the_extension() {
    let halo2 = names(&["default_material", "tough_inorganic_rubber_hum_tire"]);
    let mut src = source();
    let drag = [0.1, 0.2, 2.0, 0.25, 0.5, 1.0, 2.0, 4.0];
    src.water = water_of(2, Unset::Sinks, &body(), &drag);
    let (tag, _) = vehicle_tag(&template(), &src, &halo2).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert_eq!(r.at("h3_behaviours"), Some(&Val::Flags(BEHAVIOUR_BUOYANT)));
    assert_eq!(float(&r, "water_density"), 0.5);
    assert_eq!(float(&r, "water_mass"), 3293.4);
    assert_eq!(r.at("water_drag"), Some(&Val::floats(&[0.1, 0.2, 2.0])));
    assert_eq!(r.at("water_box_min"), Some(&Val::floats(&[-2.0, -1.0, -0.5])));
    assert_eq!(r.at("water_box_max"), Some(&Val::floats(&[2.0, 1.0, 0.5])));
    assert_eq!(r.at("water_center_of_mass"), Some(&Val::floats(&[0.0, 0.0, 0.1])));
    let (tag, _) = vehicle_tag(&template(), &source(), &halo2).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert_eq!(float(&r, "water_density"), 0.0);
    assert_eq!(r.at("h3_behaviours"), Some(&Val::Flags(0)));
}

#[test]
fn a_seat_flag_the_sim_runs_has_no_loss_and_one_it_does_not_names_its_reason() {
    // Run: melee instant killable, blocks headshots, disallow AI shooting,
    // prevents weapon stowing (its own by-design line).
    for name in ["melee instant killable", "blocks headshots", "disallow AI shooting", "prevents weapon stowing"] {
        assert_eq!(seat_flag_unrun(name), None, "{name}");
    }
    // Not run: each says why, and none says the sim reads nothing.
    for (bit, name) in [(21, "leader preference"), (22, "allows exit and detach"), (24, "exits to ground"), (25, "closes early opens late"), (26, "forward from attachment"), (28, "closes early opens early"), (29, "closes late opens late")] {
        assert!(SEAT_FLAGS_CARRIED_NAMES.contains(&(bit, name)), "{name}");
        let why = seat_flag_unrun(name).unwrap_or_else(|| panic!("{name} has no reason"));
        assert!(!why.contains("no sim code reads it") && !why.contains("no sim reads"), "{name}: {why}");
    }
    // Every carried name is either run or has a reason of its own.
    for (_, name) in SEAT_FLAGS_CARRIED_NAMES {
        assert_ne!(seat_flag_unrun(name), Some("no sim code reads it"), "{name}");
    }
}

fn key_ref(r: &Record, path: &str) -> Option<TagKey> {
    match r.at(path) {
        Some(Val::Ref { target: Target::Key(k), .. }) => Some(k.clone()),
        _ => None,
    }
}

/// Halo 3's AI flag bits land on the Halo 2 bits the AI reads, every other
/// bit of the template stays, and what has no Halo 2 bit is named.
#[test]
fn the_vehicle_flags_carry_the_ai_bits_and_keep_the_templates_others() {
    // Halo 3: ai_weapon_cannot_rotate (3), ai_driver_enable (5), ai_driver_flying (6),
    // ai_driver_can_sidestep (7), plus no_friction_with_driver (0) and hovering (8).
    let h3 = 1 << 3 | 1 << 5 | 1 << 6 | 1 << 7 | 1 | 1 << 8;
    let template = 0x0000_0d11 | 1 << 20; // bits 0, 4, 8, 10, 11 and 20
    let (word, lost) = vehicle_flags(template, h3);
    assert_eq!(word, (template & !(1 << 8 | 1 << 11 | 1 << 12 | 1 << 13)) | 1 << 8 | 1 << 11 | 1 << 12 | 1 << 13);
    assert_eq!(word & (1 << 20 | 1 << 10 | 1 << 4 | 1), 1 << 20 | 1 << 10 | 1 << 4 | 1, "the template's other bits stay");
    assert_eq!(lost, vec!["no_friction_with_driver", "ai_driver_hovering"]);
    // A bit Halo 3 clears is cleared in Halo 2.
    let (word, lost) = vehicle_flags(1 << 12, 0);
    assert_eq!(word, 0);
    assert!(lost.is_empty());
}

/// Halo 3's phantom box and sphere sets land on the template's element (a
/// later set under Halo 2's `multisphere_<n>` names); its flags keep bits 0
/// and 1.
#[test]
fn a_phantom_carries_the_box_and_the_sphere_sets() {
    let d = vehi_def();
    let ph: Fields = [
        ("flags", int(0x3 | 1 << 5)),
        ("x0", num(-1.0)),
        ("x1", num(1.5)),
        ("y0", num(-0.75)),
        ("y1", num(0.75)),
        ("z0", num(-0.25)),
        ("z1", num(0.5)),
        ("multisphere_count", int(2)),
        ("number_of_spheres", int(2)),
        ("sphere_0", H3Val::Num(Num::Floats(vec![0.1, 0.2, 0.3]))),
        ("w_sphere_0", num(0.4)),
        ("sphere_1", H3Val::Num(Num::Floats(vec![1.0, 2.0, 3.0]))),
        ("w_sphere_1", num(0.5)),
        ("sphere_representation_1_number_of_spheres", int(1)),
        ("four_vectors_1_sphere_0", H3Val::Num(Num::Floats(vec![4.0, 5.0, 6.0]))),
        ("four_vectors_1_w_sphere_0", num(0.6)),
    ]
    .into_iter()
    .map(|(n, v)| (n.to_owned(), v))
    .collect();
    let mut r = defs::decode(d, &template()).unwrap();
    assert!(matches!(r.at("phantom_shapes"), Some(Val::Block(b)) if b.is_empty()), "the invented template has none");
    write_phantom(&mut r, d, &ph).unwrap();
    assert_eq!(r.at("phantom_shapes[0].flags"), Some(&Val::Flags(3)));
    assert_eq!(float(&r, "phantom_shapes[0].x1"), 1.5);
    assert_eq!(float(&r, "phantom_shapes[0].z0"), -0.25);
    assert_eq!(r.at("phantom_shapes[0].sphere_1"), Some(&Val::floats(&[1.0, 2.0, 3.0])));
    assert_eq!(float(&r, "phantom_shapes[0].w_sphere_0"), 0.4);
    assert_eq!(r.at("phantom_shapes[0].multisphere_count"), Some(&Val::Int(2)));
    assert_eq!(r.at("phantom_shapes[0].multisphere_1.number_of_spheres"), Some(&Val::Int(1)));
    assert_eq!(r.at("phantom_shapes[0].multisphere_1.sphere_0"), Some(&Val::floats(&[4.0, 5.0, 6.0])));
    assert_eq!(float(&r, "phantom_shapes[0].multisphere_1.sphere_radius_0"), 0.6);
}

/// A camera track is Halo 2's `trak` with the same points.
#[test]
fn a_camera_track_is_halo_2_s_with_its_points() {
    let points = [([0.0, 0.0, 2.05], [0.0, 0.7, 0.0, 0.7]), ([-3.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0])];
    let root = track_root(0, &points).unwrap();
    let d = def(b"trak");
    let r = defs::from_built(d, &root).unwrap();
    let Some(Val::Block(p)) = r.at("control_points") else { panic!("points") };
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].get("position"), Some(&Val::floats(&points[0].0)));
    assert_eq!(p[1].get("orientation"), Some(&Val::floats(&points[1].1)));
}

/// What Halo 3 names takes the place of the template's camera tracks, HUDs,
/// melee damage, sounds, effect, phantom and flags; with none, the
/// template's camera and seat HUD stay and say so.
#[test]
fn a_vehicle_takes_halo_3_s_pieces_over_the_template_s() {
    let mut src = source();
    src.pieces = Pieces {
        camera_tracks: vec![k(b"trak", "halo3\\globals\\unit_track")],
        seat_camera_tracks: vec![vec![k(b"trak", "halo3\\globals\\driver_track")], Vec::new()],
        huds: vec![k(b"nhdt", "halo3\\ui\\chud\\mongoose_h3_hud")],
        seat_huds: vec![vec![k(b"nhdt", "halo3\\ui\\chud\\mongoose_driver_h3_hud")], Vec::new()],
        melee: vec![("unit.melee_damage", k(b"jpt!", "halo3\\globals\\damage\\vehicle_melee"))],
        melee_empty: vec!["unit.landing_melee_damage"],
        suspension_sound: Some(k(b"snd!", "halo3\\sound\\suspension")),
        special_effect: None,
        phantom: None,
    };
    src.root.insert("vehicle_flags".into(), int(1 << 5 | 1 << 10));
    let (tag, losses) = vehicle_tag(&template(), &src, &names(&["default_material", "tough_inorganic_rubber_hum_tire"])).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert_eq!(key_ref(&r, "unit.camera_tracks[0].track").unwrap().path, "halo3\\globals\\unit_track");
    assert_eq!(key_ref(&r, "seats[0].camera_tracks[0].track").unwrap().path, "halo3\\globals\\driver_track");
    assert_eq!(key_ref(&r, "unit.hud_interfaces[0].hud_interface").unwrap().path, "halo3\\ui\\chud\\mongoose_h3_hud");
    assert_eq!(key_ref(&r, "seats[0].unit_hud_interface[0].hud_interface").unwrap().path, "halo3\\ui\\chud\\mongoose_driver_h3_hud");
    assert_eq!(key_ref(&r, "unit.melee_damage").unwrap().path, "halo3\\globals\\damage\\vehicle_melee");
    assert_eq!(key_ref(&r, "unit.landing_melee_damage"), None, "Halo 3's empty slot is empty, not the template's");
    assert_eq!(key_ref(&r, "suspension_sound").unwrap().path, "halo3\\sound\\suspension");
    assert_eq!(key_ref(&r, "special_effect"), None);
    let flags = match r.at("vehicle_flags") {
        Some(Val::Flags(x)) => *x,
        v => panic!("vehicle_flags {v:?}"),
    };
    assert_eq!(flags, 1 << 11, "ai_driver_enable; causes_collision_damage has no Halo 2 bit");
    assert!(losses.iter().any(|l| l.contains("vehicle_flags") && l.contains("causes_collision_damage")), "{losses:?}");
    // The template's seat 0 HUD was replaced, so nothing says it stays; seat 1 had none.
    assert!(!losses.iter().any(|l| l.contains("seat 0") && l.contains("HUD")), "{losses:?}");
    assert!(losses.iter().any(|l| l.starts_with("crash_sound stays the template's")), "{losses:?}");
    assert!(
        losses
            .iter()
            .any(|l| l.starts_with("human_jeep_type has no number for Halo 2's speed words") && l.contains("maximum_forward_speed")),
        "{losses:?}"
    );
    assert!(!losses.iter().any(|l| l.starts_with("written over the Halo 2 template")), "{losses:?}");
}

#[test]
fn a_piece_halo_3_names_none_of_keeps_the_template_s_and_says_so() {
    let (tag, losses) = vehicle_tag(&template(), &source(), &names(&["default_material", "tough_inorganic_rubber_hum_tire"])).unwrap();
    let r = defs::decode(vehi_def(), &tag).unwrap();
    assert!(key_ref(&r, "seats[0].unit_hud_interface[0].hud_interface").is_some());
    assert!(losses.iter().any(|l| l.contains("seat 0 (mongoose_d) HUD") && l.contains("template's stay")), "{losses:?}");
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and the Halo 2 disc ($H2_DISC)"]
fn disc_last_resort_gauss_vehicle_keeps_its_source_identity() {
    let path = iso_path().expect("set H3_ISO");
    let mut set =
        h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "zanzibar").unwrap();
    let globals = crate::materials::globals(&disc_halo2_globals(), &crate::materials::read_globals(&mut set.main).unwrap());
    let name = r"objects\vehicles\warthog\warthog_gauss";
    let id = set.main.find_tag(name, group()).expect("Last Resort Gauss Warthog");
    let converted = convert_vehicle(&mut set, id, "halo3\\", &globals, &mut synthetic).unwrap();
    assert_eq!(converted.object.key.path, format!("halo3\\{name}"));
    let vehicle = defs::decode(vehi_def(), &converted.vehicles[0]).unwrap();
    assert!(matches!(vehicle.at("seats"), Some(Val::Block(seats)) if !seats.is_empty()));
    for tag in &converted.object.tags {
        tag.to_store().unwrap_or_else(|e| panic!("{}: {e}", tag.key));
    }
}
