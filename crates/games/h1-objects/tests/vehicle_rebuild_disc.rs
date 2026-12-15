//! Every Halo 1 vehicle built from the `vehi` definition
//! (`h1_objects::rebuild::vehicle`, the only vehicle path) against the
//! discs. Reads `$H1_ISO` and `$H2_DISC`; nothing is written.
//!
//! ```sh
//! H1_ISO=... H2_DISC=... cargo test --release -p h1_objects --test it vehicle_rebuild_disc:: -- --ignored --nocapture
//! ```
//!
//! - `vehicle_type_and_flags_match_halo_2s_counterparts`: on eight pairs of
//!   a Halo 1 vehicle and its Halo 2 counterpart, Halo 1's `vehi +0x2f4`
//!   is Halo 2's `vehicle_type` on every pair, Halo 1's `+0x2f0` is the
//!   low half of Halo 2's `vehicle_flags` on at least five, and the camera
//!   field of view agrees on every pair.
//! - `every_vehicle_rebuilds_from_its_definition`: every `vehi` of the ten
//!   campaign levels (on 05a_deltaapproach) and the multiplayer maps (on
//!   their bases, coagulation and beavercreek) converts; the `vehi`, its `hlmt`
//!   and `phmo` read back through the definitions, write the same again,
//!   pin nothing and hold no template bytes; the known fields are Halo 1's
//!   (type, flags, camera, bounds, seats and weapons).
//! - `powered_mass_points_become_markers_and_no_points`: the warthog's
//!   four tires and the ghost's three powered points become markers of
//!   the converted model on node 0 at their Halo 1 positions (Halo 1's
//!   mass point positions are in object space), and the converted `vehi`
//!   holds no friction or hover points; the warthog holds two coasting
//!   gears.
//! - `seat_flags_match_halo_2s_counterparts`: on 05a the boarding bit is
//!   set on exactly the retail `_b_` seats; Halo 1's seat bits stay below
//!   bit 11 and equal the counterpart seat's on most of the eight pairs'
//!   seats, the driver bit on every one.
//! - `every_seat_passes_the_engines_boarding_rule`: every seat of every
//!   vehicle (campaign and both sandboxes) passes the engine's enter-seat
//!   search for the converted Halo 1 player and, on the sandboxes, Halo
//!   2's `masterchief_mp`: flags, markers, entry distances and angles, and
//!   the label's enter animation.
//! - `the_body_holds_every_collision_node_wheels_above_the_hull`: the
//!   converted Blood Gulch scorpion's, warthog's and ghost's bodies hold
//!   one enclosing piece per collision node, wheels and treads cut at the
//!   hull's lowest point, no wider than their Halo 1 collision and as low
//!   as its hull.
//! - `every_powered_point_rides_the_root_node`: the converted Blood Gulch
//!   ghost's three powered point markers are on node 0, each at its Halo
//!   1 mass point's position in the object's space.
//! - `blood_gulch_vehicles_take_no_drive_on_both_bases`: each Blood Gulch
//!   vehicle converts on both bases with no drive field of its Halo 2
//!   counterpart, no friction or hover points and Halo 1's seats.
//! - `the_store_model_gets_each_vehicles_point_markers`: on Blood Gulch,
//!   `vehicle_model_markers` gives each vehicle's model a marker per
//!   powered mass point, on node 0, with no error.
//!
//! The converted vehicle moves by Halo 1's physics (its `h1mv` entry,
//! docs/games/h1/physics.md); its `vehi` holds no drive.

use tags::bytes::{f32_at, u32_at};
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Cursor};

use h1_map::H1Map;
use h1_objects::base::Base;
use h1_objects::convert::{Converter, Tree, template_candidates};
use h1_objects::rebuild::{
    H1_SEAT_FLAGS, H1_VEHICLE_FLAGS, H1_VEHICLE_TYPE, SEAT_BOARDING, SEAT_DRIVER, SEAT_FLAGS, SEAT_GUNNER,
    SEAT_NEEDS_DRIVER, SEAT_NOT_NON_PLAYER, SEAT_NOT_PLAYER, VEHI_GEARS, VEHI_PHYSICS, VEHI_SEATS,
};
use h1_objects::{Converted, h1};
use map::{FourCC, Map, TagId};
use tags::defs::{self, Defs, Record, Str, StructDef, Target, Val};

fn disc(var: &str, name: &str) -> String {
    std::env::var(var)
        .unwrap_or_else(|_| format!("{}/../../../disc/{name}", env!("CARGO_MANIFEST_DIR")))
}

fn h2_map(want: &str) -> Map<Cursor<Vec<u8>>> {
    let mut iso = xiso::Xiso::open(BufReader::new(
        File::open(disc("H2_DISC", "halo2.iso")).unwrap(),
    ))
    .unwrap();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.rsplit(['/', '\\']).next() == Some(&format!("{want}.map")))
        .unwrap();
    Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap()
}

fn h1_level(name: &str) -> Option<H1Map> {
    let mut iso = xiso::Xiso::open(BufReader::new(
        File::open(disc("H1_ISO", "halo1.iso")).unwrap(),
    ))
    .unwrap();
    let d = h1_map::disc::Disc::open(&mut iso).unwrap();
    let e = d.map(name)?.clone();
    Some(H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(d.bump_palette.clone().ok()))
}

fn def(g: &[u8; 4]) -> &'static StructDef {
    Defs::builtin().group(FourCC(*g)).unwrap()
}

/// A field's offset in `d`, through embedded structs.
fn offset(d: &StructDef, path: &str, at: u32) -> u32 {
    let (head, rest) = path
        .split_once('.')
        .map_or((path, None), |(h, r)| (h, Some(r)));
    let f = d.fields.iter().find(|f| f.name == head).unwrap();
    match (rest, &f.kind) {
        (None, _) => at + f.offset,
        (Some(r), defs::Kind::Struct(s)) => offset(s, r, at + f.offset),
        _ => panic!("{path}"),
    }
}

/// Eight Halo 1 vehicles and their Halo 2 counterparts on 05a.
const PAIRS: &[(&str, &str, &str)] = &[
    ("b30", "vehicles\\warthog\\warthog", "objects\\vehicles\\warthog\\warthog"),
    ("b30", "vehicles\\ghost\\ghost", "objects\\vehicles\\ghost\\ghost"),
    ("a10", "vehicles\\scorpion\\scorpion", "objects\\vehicles\\scorpion\\scorpion"),
    ("b30", "vehicles\\banshee\\banshee", "objects\\vehicles\\banshee\\banshee"),
    ("a50", "vehicles\\wraith\\wraith", "objects\\vehicles\\wraith\\wraith"),
    ("a30", "vehicles\\pelican\\pelican", "objects\\vehicles\\pelican\\pelican"),
    ("a30", "vehicles\\c_dropship\\c_dropship", "objects\\vehicles\\phantom\\phantom"),
    (
        "a50",
        "vehicles\\c gun turret\\c gun turret",
        "objects\\vehicles\\c_turret_ap\\c_turret_ap",
    ),
];

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn vehicle_type_and_flags_match_halo_2s_counterparts() {
    let mut base_map = h2_map("05a_deltaapproach");
    let base = Base::read(&mut base_map).unwrap();
    let d = def(b"vehi");
    let (ty, fl, fov) = (
        offset(d, "vehicle_type", 0) as usize,
        offset(d, "vehicle_flags", 0) as usize,
        offset(d, "unit.camera_field_of_view", 0) as usize,
    );
    let mut levels = BTreeMap::new();
    let mut flags_agree = 0;
    for (level, h1_name, h2_name) in PAIRS {
        let h1 = levels.entry(*level).or_insert_with(|| h1_level(level).unwrap());
        let t = h1
            .tags()
            .iter()
            .find(|t| t.name == *h1_name && t.group.0.to_be_bytes() == *b"vehi")
            .unwrap_or_else(|| panic!("{h1_name}"));
        let b = h1.tag_data(t).unwrap();
        let u = h1::Unit::read(h1, t).unwrap();
        let r = base.root(base.find(b"vehi", h2_name).unwrap()).unwrap();
        let h1_type = u16::from_le_bytes([b[H1_VEHICLE_TYPE], b[H1_VEHICLE_TYPE + 1]]);
        let h2_type = u16::from_le_bytes([r[ty], r[ty + 1]]);
        assert_eq!(h1_type, h2_type, "{h1_name}: vehicle type");
        let (a, z) = (u32_at(b, H1_VEHICLE_FLAGS), u32_at(&r, fl));
        if a & 0xffff == z & 0xffff {
            flags_agree += 1;
        }
        assert_eq!(u.camera_field_of_view, f32_at(&r, fov), "{h1_name}: camera");
        println!(
            "{h1_name}: type {h1_type}; flags low half {:#06x} vs {:#06x}",
            a & 0xffff,
            z & 0xffff
        );
    }
    println!("flags low halves agree on {flags_agree} of {}", PAIRS.len());
    assert!(flags_agree >= 5, "flags: {flags_agree} pairs");
}

/// The tree's tag a local datum names.
fn local(tree: &Tree, id: TagId) -> Option<&Converted> {
    if h1_objects::convert::local_index(id).is_none() {
        return None;
    }
    tree.tags.get(id.0 as usize & 0xffff).map(|t| &t.1)
}

fn reference(r: &Record, path: &str) -> Option<TagId> {
    match r.at(path)? {
        Val::Ref {
            target: Target::Id(id),
            ..
        } => Some(*id),
        _ => None,
    }
}

fn pinned_blocks(d: &StructDef, r: &Record, path: &str, out: &mut Vec<String>) {
    for (f, (_, v)) in d.fields.iter().zip(&r.fields) {
        let p = format!("{path}.{}", f.name);
        match (&f.kind, v) {
            (_, Val::Unresolved { .. }) => out.push(p),
            (defs::Kind::Block(s), Val::Block(e)) => {
                for x in e {
                    pinned_blocks(s, x, &p, out);
                }
            }
            (defs::Kind::Struct(s), Val::Struct(x)) => pinned_blocks(s, x, &p, out),
            _ => {}
        }
    }
}

fn text(r: &Record, path: &str) -> String {
    match r.at(path) {
        Some(Val::String(Str::Text(t))) => t.clone(),
        _ => String::new(),
    }
}

/// Reads `c`'s root through its group's definition, checks it writes the
/// same again, pins nothing and holds no template bytes.
fn read_back(c: &Converted, name: &str) -> Record {
    let g = c.group.0;
    let d = def(&g);
    assert!(c.raw.is_empty(), "{name}: {} raw", c.group);
    let r = defs::from_built(d, &c.root).unwrap_or_else(|e| panic!("{name}: {e}"));
    let again = defs::to_built(d, &r, &mut |_| None).unwrap();
    assert_eq!(defs::from_built(d, &again).unwrap(), r, "{name}: {}", c.group);
    let mut pinned = Vec::new();
    pinned_blocks(d, &r, &c.group.to_string(), &mut pinned);
    assert!(pinned.is_empty(), "{name}: pinned {pinned:?}");
    r
}

/// The `hlmt`'s render, collision and animation tags' groups.
fn chain(tree: &Tree, r: &Record) -> Vec<Option<FourCC>> {
    let Some(h) = reference(r, "unit.obje.model").and_then(|x| local(tree, x)) else {
        return vec![None];
    };
    let hr = defs::from_built(def(b"hlmt"), &h.root).unwrap();
    let anim = match hr.at("animation") {
        Some(Val::Datum(Target::Id(id))) => local(tree, *id).map(|x| x.group),
        _ => None,
    };
    vec![
        Some(h.group),
        reference(&hr, "render_model")
            .and_then(|x| local(tree, x))
            .map(|x| x.group),
        reference(&hr, "collision_model")
            .and_then(|x| local(tree, x))
            .map(|x| x.group),
        anim,
    ]
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn every_vehicle_rebuilds_from_its_definition() {
    let only = std::env::var("H1_LEVELS").ok();
    let mut sets: Vec<(&str, Vec<String>)> = vec![(
        "05a_deltaapproach",
        h1_map::disc::CAMPAIGN_LEVELS
            .iter()
            .map(|s| s.to_string())
            .collect(),
    )];
    for mp in ["coagulation", "beavercreek"] {
        sets.push((
            mp,
            h1_convert::convert::MAPS
                .iter()
                .filter(|m| m.2 == mp)
                .map(|m| m.0.to_string())
                .collect(),
        ));
    }
    let d = def(b"vehi");
    let mut lines = Vec::new();
    let mut count = 0;
    let mut reclassified = 0;
    let mut templated = 0;
    for (base_name, levels) in sets {
        let mut base_map = h2_map(base_name);
        let base = Base::read(&mut base_map).unwrap();
        let mut seen = HashSet::new();
        for level in levels {
            if only
                .as_deref()
                .is_some_and(|o| !o.split(',').any(|x| x == level))
            {
                continue;
            }
            let Some(h1) = h1_level(&level) else { continue };
            for t in h1.tags() {
                if t.group.0.to_be_bytes() != *b"vehi" || !seen.insert(t.name.clone()) {
                    continue;
                }
                let name = format!("{level} {}", t.name);
                let b = h1.tag_data(t).unwrap();
                let u = h1::Unit::read(&h1, t).unwrap();
                let mut c = Converter::new(&h1, &base);
                let id = c.object(t).unwrap_or_else(|e| panic!("{name}: {e}"));
                let got = local(&c.tree, id).expect("vehi in the tree");
                if let Some(group) = h1_objects::scripted_props::replacement_group(&t.name) {
                    assert_eq!(got.group, FourCC(group), "{name}");
                    read_back(got, &name);
                    reclassified += 1;
                    continue;
                }
                assert_eq!(got.group, FourCC(*b"vehi"));
                let r = read_back(got, &name);

                // Halo 1's fields.
                let h1_type = u16::from_le_bytes([b[H1_VEHICLE_TYPE], b[H1_VEHICLE_TYPE + 1]]);
                assert_eq!(r.at("vehicle_type"), Some(&Val::Enum(h1_type.into())), "{name}");
                let flags = match r.at("vehicle_flags") {
                    Some(Val::Int(x)) => *x as u32,
                    x => panic!("{name}: flags {x:?}"),
                };
                assert_eq!(flags & 0xffff, u32_at(b, H1_VEHICLE_FLAGS) & 0xffff, "{name}");
                assert_eq!(r.at("unit.obje.object_type"), Some(&Val::Enum(1)));
                // The sphere is the model's (`rebuild::model_sphere`;
                // `tests/vehicle_ground_disc.rs`), Halo 1's without one.
                let model = u.object.model.map(|m| {
                    h1_assets::models::model_from_map(&h1, h1.tag(m).unwrap(), &Default::default()).unwrap().0
                });
                let (radius, centre) = model
                    .as_ref()
                    .and_then(h1_objects::rebuild::model_sphere)
                    .unwrap_or((u.object.bounding_radius, u.object.bounding_offset));
                assert_eq!(r.at("unit.obje.bounding_radius"), Some(&Val::Float(radius)), "{name}");
                assert_eq!(r.at("unit.obje.bounding_offset"), Some(&Val::floats(&centre)), "{name}");
                assert_eq!(
                    r.at("unit.camera_field_of_view"),
                    Some(&Val::Float(u.camera_field_of_view)),
                    "{name}"
                );
                let Some(Val::Block(seats)) = r.at(VEHI_SEATS) else { panic!() };
                assert_eq!(seats.len(), u.seats.len(), "{name}: seats");
                for (k, s) in u.seats.iter().enumerate() {
                    let p = format!("{VEHI_SEATS}[{k}]");
                    // The rider's whole mode, as the biped graphs name
                    // it: a10's lifepod seat is `driver lifepod`, a unit
                    // of the cyborg's graph of its own.
                    assert_eq!(
                        text(&r, &format!("{p}.label")),
                        h1_assets::models::names::mode_name(&s.label),
                        "{name}: seat {k} label"
                    );
                    // Halo 1's marker, or none where the model lacks it.
                    let m = text(&r, &format!("{p}.seat_marker_name"));
                    assert!(
                        m.is_empty() || m.eq_ignore_ascii_case(&s.marker),
                        "{name}: seat {k} marker {m:?}"
                    );
                }
                // Weapons: each a converted weap in the tree.
                let Some(Val::Block(weapons)) = r.at("unit.weapons") else { panic!() };
                for (k, w) in weapons.iter().enumerate() {
                    let Some(Val::Ref { target: Target::Id(id), .. }) = w.get("weapon") else {
                        panic!("{name}: weapon {k}")
                    };
                    assert_eq!(local(&c.tree, *id).map(|x| x.group), Some(FourCC(*b"weap")));
                }
                let h1_weapons = u
                    .references
                    .iter()
                    .filter(|x| x.tag.is_some() && x.group.0.to_be_bytes() == *b"weap")
                    .count();
                let Some(Val::Block(phys)) = r.at(VEHI_PHYSICS) else { panic!() };
                assert_eq!(phys.len(), 1, "{name}: every retail vehicle has one");

                assert_eq!(flags & 0xffff_0000, 0, "{name}");
                // No drive: the control word is the definition's, and no
                // friction or hover points.
                assert_eq!(r.bytes("control", 2), Some(vec![0, 0]), "{name}");
                for block in ["friction_points", "anti_gravity_points"] {
                    assert!(
                        matches!(r.at(block), Some(Val::Block(b)) if b.is_empty())
                            || matches!(r.at(block), Some(Val::Unresolved { count: 0, .. })),
                        "{name}: {block}"
                    );
                }
                // The Halo 1 motion record handles driving. The Halo 2
                // ramp and its transition time both stay at zero.
                assert_eq!(r.at("vehicle_size"), Some(&Val::Enum(0)), "{name}");
                for field in [
                    "crouch_transition_time",
                    "crouch_transition_rate",
                    "seat_entrance_acceleration_scale",
                    "seat_exit_acceleration_scale",
                    "ground_friction",
                    "ground_moving_friction",
                ] {
                    assert_eq!(r.at(field), Some(&Val::Float(0.0)), "{name}: {field}");
                }

                // The model chain: hlmt, mode, its coll and jmad; a phmo
                // (vehicle_new refuses a model with none), all from
                // definitions.
                let hlmt = reference(&r, "unit.obje.model").and_then(|x| local(&c.tree, x));
                let hlmt = hlmt.unwrap_or_else(|| panic!("{name}: no hlmt"));
                let h = read_back(hlmt, &name);
                let phmo = reference(&h, "physics_model")
                    .and_then(|x| local(&c.tree, x))
                    .unwrap_or_else(|| panic!("{name}: no phmo"));
                read_back(phmo, &name);
                let rc = chain(&c.tree, &r);
                assert_eq!(rc[1], Some(FourCC(*b"mode")), "{name}");
                assert_eq!(rc[2].is_some(), u.object.collision.is_some(), "{name}: coll");
                assert_eq!(rc[3].is_some(), u.object.animation.is_some(), "{name}: jmad");
                let path = if template_candidates(b"vehi", &t.name).is_empty() {
                    "no template row".to_owned()
                } else {
                    let mut tc = Converter::new(&h1, &base);
                    let tid = tc.object(t).unwrap_or_else(|e| panic!("{name}: template: {e}"));
                    let tr = defs::from_built(d, &local(&tc.tree, tid).unwrap().root).unwrap();
                    assert_eq!(chain(&tc.tree, &tr), rc, "{name}: model chain");
                    templated += 1;
                    "template path's chain".to_owned()
                };
                count += 1;
                lines.push(format!(
                    "{base_name}: {name}: type {h1_type}, {} seats {:?}, {}/{h1_weapons} weapons; {path}",
                    seats.len(),
                    seats
                        .iter()
                        .enumerate()
                        .map(|(k, _)| text(&r, &format!("{VEHI_SEATS}[{k}].label")))
                        .collect::<Vec<_>>(),
                    weapons.len(),
                ));
            }
        }
    }
    for l in &lines {
        println!("{l}");
    }
    println!(
        "{count} vehicles rebuilt, {reclassified} rebuilt as other kinds, {templated} with a template row compared"
    );
    if only.is_none() {
        // 23 distinct campaign vehicles, 3 on each multiplayer base.
        assert!(
            count + reclassified >= 29,
            "every Halo 1 vehicle tag on the discs"
        );
    }
}

/// Halo 1 vehicles whose powered mass points become markers: level, name,
/// how many it has, and whether they grip (friction) or lift (hover).
const POINTED: &[(&str, &str, usize, bool)] = &[
    ("b30", "vehicles\\warthog\\warthog", 4, true),
    ("b30", "vehicles\\ghost\\ghost", 3, false),
];

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn powered_mass_points_become_markers_and_no_points() {
    let mut base_map = h2_map("05a_deltaapproach");
    let base = Base::read(&mut base_map).unwrap();
    let h1 = h1_level("b30").unwrap();
    for (_, name, want, grips) in POINTED {
        let t = h1
            .tags()
            .iter()
            .find(|t| t.name == *name && t.group.0.to_be_bytes() == *b"vehi")
            .unwrap();
        let u = h1::Unit::read(&h1, t).unwrap();
        let phys = h1::Physics::read(&h1, h1.tag(u.object.physics.unwrap()).unwrap()).unwrap();
        let model = h1_assets::models::model_from_map(&h1, h1.tag(u.object.model.unwrap()).unwrap(), &Default::default())
            .unwrap()
            .0;
        // Halo 1's mass point positions are in the object's space: each
        // gripping point lies within its radius (plus a tenth of a unit)
        // of its node's default position.
        let world = h1_assets::models::mode::world_transforms(
            &model
                .nodes
                .iter()
                .map(|n| (n.parent, n.rotation, n.translation))
                .collect::<Vec<_>>(),
        );
        let powered: Vec<_> = phys.mass_points.iter().filter(|m| m.powered_mass_point >= 0).collect();
        assert_eq!(powered.len(), *want, "{name}: Halo 1 powered points");
        if *grips {
            for m in &powered {
                let t = world[m.model_node as usize].1;
                let dist = (0..3).map(|a| (m.position[a] - t[a]).powi(2)).sum::<f32>().sqrt();
                assert!(dist <= m.radius + 0.1, "{name}: {} {dist} from its node", m.name);
            }
        }

        let mut c = Converter::new(&h1, &base);
        let id = c.object(t).unwrap();
        let r = read_back(local(&c.tree, id).unwrap(), name);
        for block in ["friction_points", "anti_gravity_points"] {
            assert!(
                matches!(r.at(block), Some(Val::Block(b)) if b.is_empty())
                    || matches!(r.at(block), Some(Val::Unresolved { count: 0, .. })),
                "{name}: {block}"
            );
        }
        // Each powered point is a marker of the converted model, on node 0.
        let h = defs::from_built(
            def(b"hlmt"),
            &reference(&r, "unit.obje.model").and_then(|x| local(&c.tree, x)).unwrap().root,
        )
        .unwrap();
        let mode = reference(&h, "render_model").and_then(|x| local(&c.tree, x)).unwrap();
        let m = defs::from_built(def(b"mode"), &mode.root).unwrap();
        let Some(Val::Block(groups)) = m.at("marker_groups") else { panic!() };
        for p in &powered {
            let marker = h1_objects::coll::sid_name(&p.name);
            let g = groups
                .iter()
                .find(|g| g.get("name") == Some(&Val::String(Str::Text(marker.clone()))))
                .unwrap_or_else(|| panic!("{name}: no marker {marker}"));
            let Some(Val::Block(ms)) = g.get("markers") else { panic!() };
            assert!(!ms.is_empty(), "{name}: {marker} has instances");
            for x in ms {
                assert_eq!(x.get("node"), Some(&Val::Int(0)), "{name}: {marker} node");
            }
            println!("{name}: {marker}, {} instances", ms.len());
        }
        let gears = match r.at(VEHI_GEARS) {
            Some(Val::Block(g)) => g.len(),
            _ => 0,
        };
        println!("{name}: {gears} gears");
        assert_eq!(gears, if *grips { 2 } else { 0 }, "{name}: coasting gears");
    }
}

/// The 4 bytes of an element at `field` ([`Record::bytes`]), as a word.
fn word(x: &Record, field: &str) -> u32 {
    match x.bytes(field, 4) {
        Some(b) => u32::from_le_bytes(b[..4].try_into().unwrap()),
        None => panic!("{field}: no 4 plain bytes"),
    }
}

fn string(x: &Record, field: &str, strings: &[Option<String>]) -> String {
    match x.get(field) {
        Some(Val::String(Str::Text(t))) => t.clone(),
        Some(Val::String(Str::Index(w))) => strings
            .get((w & 0xff_ffff) as usize)
            .cloned()
            .flatten()
            .unwrap_or_default(),
        _ => String::new(),
    }
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn seat_flags_match_halo_2s_counterparts() {
    let mut base_map = h2_map("05a_deltaapproach");
    let base = Base::read(&mut base_map).unwrap();
    let strings = base_map.strings().to_vec();
    let d = def(b"vehi");
    let mut levels = BTreeMap::new();
    let (mut matched, mut agree) = (0, 0);
    // Every retail seat on 05a: a boarding seat (`_b_` in its label, halo1/scripts.md
    // "Seats") holds SEAT_BOARDING, no other does.
    for t in base.tags.iter().filter(|t| t.1 == FourCC(*b"vehi")) {
        let r = base.record(d, t.0).unwrap();
        let Some(Val::Block(seats)) = r.at(VEHI_SEATS) else { panic!() };
        for x in seats {
            let label = string(x, "label", &strings);
            assert_eq!(
                word(x, SEAT_FLAGS) & SEAT_BOARDING != 0,
                label.contains("_b_"),
                "{}: {label}",
                t.2
            );
        }
    }
    for (level, h1_name, h2_name) in PAIRS {
        let h1 = levels.entry(*level).or_insert_with(|| h1_level(level).unwrap());
        let t = h1
            .tags()
            .iter()
            .find(|t| t.name == *h1_name && t.group.0.to_be_bytes() == *b"vehi")
            .unwrap();
        let u = h1::Unit::read(h1, t).unwrap();
        let r = base.record(d, base.find(b"vehi", h2_name).unwrap()).unwrap();
        let Some(Val::Block(seats)) = r.at(VEHI_SEATS) else { panic!() };
        for s in &u.seats {
            let mode = h1_assets::models::names::map_name(&s.label).mode;
            let Some(x) = seats.iter().find(|x| string(x, "label", &strings) == mode) else {
                continue;
            };
            let h2 = word(x, SEAT_FLAGS);
            matched += 1;
            assert_eq!(s.flags & !H1_SEAT_FLAGS, 0, "{h1_name} {}: Halo 1 bits", s.label);
            assert_eq!(s.flags & SEAT_DRIVER, h2 & SEAT_DRIVER, "{h1_name} {}: driver", s.label);
            if s.flags & H1_SEAT_FLAGS == h2 & H1_SEAT_FLAGS {
                agree += 1;
            }
            println!("{h1_name} {}: {:#05x} vs {mode} {h2:#07x}", s.label, s.flags);
        }
    }
    println!("Halo 1's seat bits equal the counterpart's on {agree} of {matched} seats");
    assert!(matched >= 8 && 2 * agree > matched, "{agree} of {matched}");
}

/// The animations the engine's seat search asks the rider's graph for
/// under the seat's label (`0x000c7160` calls `0x0010f9b0` with each of the
/// five string IDs at `0x00467430`): a seat whose label has none of them
/// in the rider's graph is never entered.
const ENTER: [&str; 5] = ["enter", "enter_a", "enter_b", "enter_c", "enter_d"];

/// A graph's modes and, for each, every action name under it (any weapon
/// class and type).
fn modes(r: &Record, strings: &[Option<String>]) -> BTreeMap<String, HashSet<String>> {
    let mut out = BTreeMap::<String, HashSet<String>>::new();
    let Some(Val::Block(ms)) = r.at("modes") else { return out };
    for m in ms {
        let e = out.entry(string(m, "name", strings)).or_default();
        let Some(Val::Block(cs)) = m.get("classes") else { continue };
        for c in cs {
            let Some(Val::Block(ts)) = c.get("types") else { continue };
            for t in ts {
                let Some(Val::Block(xs)) = t.get("actions") else { continue };
                e.extend(xs.iter().map(|a| string(a, "name", strings)));
            }
        }
    }
    out
}

/// Whether `graph` lets a rider enter a seat labelled `label`.
fn enters(graph: &BTreeMap<String, HashSet<String>>, label: &str) -> bool {
    graph.get(label).is_some_and(|a| ENTER.iter().any(|e| a.contains(*e)))
}

/// A marker group of the converted model `groups` by `name`, with its
/// instance count.
fn instances(groups: &[Record], name: &str) -> usize {
    groups
        .iter()
        .find(|g| g.get("name") == Some(&Val::String(Str::Text(name.to_owned()))))
        .map_or(0, |g| match g.get("markers") {
            Some(Val::Block(m)) => m.len(),
            _ => 0,
        })
}

/// The converted graph of the converted unit `id`.
fn converted_graph(tree: &Tree, group: &[u8; 4], id: TagId) -> Option<BTreeMap<String, HashSet<String>>> {
    let r = defs::from_built(def(group), &local(tree, id)?.root).ok()?;
    let h = defs::from_built(def(b"hlmt"), &local(tree, reference(&r, "unit.obje.model")?)?.root).ok()?;
    let Some(Val::Datum(Target::Id(a))) = h.at("animation") else { return None };
    let g = defs::from_built(def(b"jmad"), &local(tree, *a)?.root).ok()?;
    Some(modes(&g, &[]))
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn every_seat_passes_the_engines_boarding_rule() {
    // The enter-seat search (`0x000c8bb0`) over each seat of each
    // vehicle, as the engine applies it to a rider:
    // - the seat's flags let the rider in (`0x000c8c87`): not closed to
    //   players nor to non-players, not a boarding seat (`0x000c92c0`),
    //   and a seat needing a driver is not the driver's;
    // - the entry marker (`+0xc`, `0x000c6fb0`) and the rider's marker
    //   (`+8`, `0x000c7160`) resolve through `0x000b8d30`: an empty name
    //   is the object's origin, a name the model lacks fails the seat;
    // - the entry tests (`0x000c9040`) compare the rider's distance and
    //   angles with the seat's `+0x98`, `+0x9c`, `+0xa0`, `+0xa4`: zero
    //   admits no one;
    // - the rider's graph has the seat's label as a mode with one of
    //   [`ENTER`] (`0x000c7160`).
    // The riders: each level's converted Halo 1 player (`cyborg`,
    // `cyborg_mp`), and on the multiplayer bases Halo 2's sandbox player
    // (`masterchief_mp`). Each seat whose label Halo 1's own player graph
    // has an enter animation for must take the converted player, and on
    // the sandboxes, where it is a driver's or gunner's, Halo 2's.
    let only = std::env::var("H1_LEVELS").ok();
    let mut sets: Vec<(&str, Vec<String>)> = vec![(
        "05a_deltaapproach",
        h1_map::disc::CAMPAIGN_LEVELS.iter().map(|s| s.to_string()).collect(),
    )];
    for mp in ["coagulation", "beavercreek"] {
        sets.push((
            mp,
            h1_convert::convert::MAPS
                .iter()
                .filter(|m| m.2 == mp)
                .map(|m| m.0.to_string())
                .collect(),
        ));
    }
    let d = def(b"vehi");
    let mut seats_checked = 0;
    let mut failures = Vec::new();
    for (base_name, levels) in sets {
        let mut base_map = h2_map(base_name);
        let base = Base::read(&mut base_map).unwrap();
        let strings = base_map.strings().to_vec();
        let multiplayer = base_name != "05a_deltaapproach";
        // Halo 2's sandbox player.
        let sandbox = multiplayer.then(|| {
            let id = base.find(b"bipd", "objects\\characters\\masterchief\\masterchief_mp").unwrap();
            let b = base.record(def(b"bipd"), id).unwrap();
            let h = base.record(def(b"hlmt"), reference(&b, "unit.obje.model").unwrap()).unwrap();
            let Some(Val::Datum(Target::Id(a))) = h.at("animation") else { panic!() };
            modes(&base.record(def(b"jmad"), *a).unwrap(), &strings)
        });
        for level in levels {
            if only.as_deref().is_some_and(|o| !o.split(',').any(|x| x == level)) {
                continue;
            }
            let Some(h1) = h1_level(&level) else { continue };
            let mut c = Converter::new(&h1, &base);
            // The level's Halo 1 player and its graph, converted.
            let mut players = Vec::new();
            for t in h1.tags().iter().filter(|t| {
                t.group.0.to_be_bytes() == *b"bipd" && t.name.rsplit('\\').next().is_some_and(|n| n.starts_with("cyborg"))
            }) {
                let u = h1::Unit::read(&h1, t).unwrap();
                let h1_graph =
                    h1_assets::models::graph_from_map(&h1, h1.tag(u.object.animation.unwrap()).unwrap(), None)
                        .unwrap()
                        .0;
                let id = c.object(t).unwrap();
                let g = converted_graph(&c.tree, b"bipd", id).unwrap_or_else(|| panic!("{level} {}: graph", t.name));
                players.push((t.name.clone(), h1_graph, g));
            }
            assert!(!players.is_empty(), "{level}: a cyborg");
            // The seatless props Halo 2 places as another kind (a10's
            // ring as scenery, b30's falling boxes as crates) have no seats.
            for t in h1.tags().iter().filter(|t| {
                t.group.0.to_be_bytes() == *b"vehi"
                    && h1_objects::scripted_props::replacement_group(&t.name).is_none()
            }) {
                let name = format!("{level} {}", t.name);
                let u = h1::Unit::read(&h1, t).unwrap();
                let id = c.object(t).unwrap_or_else(|e| panic!("{name}: {e}"));
                let r = defs::from_built(d, &local(&c.tree, id).unwrap().root).unwrap();
                let h = defs::from_built(def(b"hlmt"), &local(&c.tree, reference(&r, "unit.obje.model").unwrap()).unwrap().root).unwrap();
                let mode = defs::from_built(def(b"mode"), &local(&c.tree, reference(&h, "render_model").unwrap()).unwrap().root).unwrap();
                let Some(Val::Block(groups)) = mode.at("marker_groups") else { panic!() };
                let Some(Val::Block(seats)) = r.at(VEHI_SEATS) else { panic!() };
                for (k, (x, s)) in seats.iter().zip(&u.seats).enumerate() {
                    seats_checked += 1;
                    let mut fail = |why: String| failures.push(format!("{base_name}: {name} seat {k} {}: {why}", s.label));
                    assert_eq!(s.flags & !H1_SEAT_FLAGS, 0, "{name}: Halo 1 seat bits");
                    let f = word(x, SEAT_FLAGS);
                    if f & (SEAT_NOT_PLAYER | SEAT_NOT_NON_PLAYER | SEAT_BOARDING) != 0 {
                        fail(format!("flags {f:#x} keep riders out"));
                    }
                    if f & SEAT_NEEDS_DRIVER != 0 && f & SEAT_DRIVER != 0 {
                        fail(format!("flags {f:#x}: the driver's seat needs a driver"));
                    }
                    for field in ["entry_radius", "entry_marker_cone_angle", "entry_marker_facing_angle", "maximum_relative_velocity"] {
                        let v = f32::from_bits(word(x, field));
                        if v.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
                            fail(format!("{field} {v}"));
                        }
                    }
                    let marker = text(x, "seat_marker_name");
                    if !marker.is_empty() && instances(groups, &marker) == 0 {
                        fail(format!("rider marker {marker:?} not on the model"));
                    }
                    let entry = text(x, "entry_marker_name");
                    if !entry.is_empty() && instances(groups, &entry) == 0 {
                        fail(format!("entry marker {entry:?} not on the model"));
                    }
                    let label = text(x, "label");
                    for (who, h1_graph, g) in &players {
                        let h1_enters = h1_graph
                            .animations
                            .iter()
                            .any(|a| a.name.eq_ignore_ascii_case(&format!("{} enter", s.label)));
                        if h1_enters && !enters(g, &label) {
                            fail(format!("{who}'s graph has no {label}:enter"));
                        }
                    }
                    // Halo 2's sandbox player rides what Halo 1's player
                    // drives and guns; its graph has no Halo 1 passenger
                    // modes it lacks in Halo 2 (the scorpion's sides), a
                    // graph's matter, listed.
                    let h1_player = players.iter().any(|(_, h1_graph, _)| {
                        h1_graph
                            .animations
                            .iter()
                            .any(|a| a.name.eq_ignore_ascii_case(&format!("{} enter", s.label)))
                    });
                    if let Some(g) = &sandbox
                        && h1_player
                        && !enters(g, &label)
                    {
                        if f & (SEAT_DRIVER | SEAT_GUNNER) != 0 {
                            fail(format!("masterchief_mp's graph has no {label}:enter"));
                        } else {
                            println!("{base_name}: {name} seat {k}: masterchief_mp has no {label}:enter");
                        }
                    }
                    println!(
                        "{base_name}: {name} seat {k} {label}: flags {f:#x}, marker {marker:?} entry {entry:?}, radius {}",
                        f32::from_bits(word(x, "entry_radius"))
                    );
                }
            }
        }
    }
    for f in &failures {
        println!("FAIL {f}");
    }
    println!("{seats_checked} seats, {} failures", failures.len());
    assert!(seats_checked > 100, "{seats_checked} seats");
    assert!(failures.is_empty(), "{} seats fail the boarding rule", failures.len());
}

/// Lays a built tag out at `base` (blocks after their parents, aligned) so
/// the decoder can read it.
fn lay_out(b: &map::build::Block, base: u32) -> Vec<u8> {
    use map::build::{Block, FixupKind};
    fn place(b: &Block, out: &mut Vec<u8>, base: u32) -> u32 {
        let align = b.align.max(4) as usize;
        while out.len() % align != 0 {
            out.push(0);
        }
        let at = out.len();
        out.extend_from_slice(&b.bytes);
        for f in &b.fixups {
            let o = at + f.offset as usize;
            let (n, addr) = match &f.kind {
                FixupKind::Block { count, child } => {
                    if *count == 0 && child.bytes.is_empty() {
                        (0, 0)
                    } else {
                        (*count, place(child, out, base))
                    }
                }
                FixupKind::Data(child) => (child.bytes.len() as u32, place(child, out, base)),
                _ => continue,
            };
            out[o..o + 4].copy_from_slice(&n.to_le_bytes());
            out[o + 4..o + 8].copy_from_slice(&addr.to_le_bytes());
        }
        base + at as u32
    }
    let mut out = Vec::new();
    place(b, &mut out, base);
    out
}

/// (widest |y|, lowest z) of points.
fn reach(points: impl Iterator<Item = [f32; 3]>) -> (f32, f32) {
    points.fold((0.0f32, f32::INFINITY), |(y, z), p| {
        (y.max(p[1].abs()), z.min(p[2]))
    })
}

/// A converted vehicle's body is the body Havok needs for object
/// contacts (docs/games/h1/physics.md, "Havok interplay"): one enclosing
/// piece per collision node, the wheels and treads cut at the hull's
/// lowest point (`convert::held_wheels`), so it reaches no wider than Halo
/// 1's collision and exactly as low as its hull.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn the_body_holds_every_collision_node_wheels_above_the_hull() {
    use h1_objects::physics::Transform;
    let mut base_map = h2_map("coagulation");
    let base = Base::read(&mut base_map).unwrap();
    let h1 = h1_level("bloodgulch").unwrap();
    for name in ["vehicles\\scorpion\\scorpion_mp", "vehicles\\warthog\\warthog", "vehicles\\ghost\\ghost_mp"] {
        let t = h1
            .tags()
            .iter()
            .find(|t| t.name == name && t.group.0.to_be_bytes() == *b"vehi")
            .unwrap();
        let u = h1::Unit::read(&h1, t).unwrap();
        let model = h1_assets::models::model_from_map(
            &h1,
            h1.tag(u.object.model.unwrap()).unwrap(),
            &Default::default(),
        )
        .unwrap()
        .0;
        let world = h1_assets::models::mode::world_transforms(
            &model
                .nodes
                .iter()
                .map(|n| (n.parent, n.rotation, n.translation))
                .collect::<Vec<_>>(),
        );
        // Halo 1's collision in object space, and its hull's (every node but
        // the wheels and treads).
        let coll = h1::Collision::read(&h1, h1.tag(u.object.collision.unwrap()).unwrap()).unwrap();
        let phys = h1::Physics::read(&h1, h1.tag(u.object.physics.unwrap()).unwrap()).unwrap();
        let wheels = h1_objects::convert::wheel_nodes(&phys, &model.nodes);
        let mut pts = Vec::new();
        let mut hull = Vec::new();
        for (i, n) in coll.nodes.iter().enumerate() {
            let Some(src) = n.bsps.first() else { continue };
            let node = model
                .nodes
                .iter()
                .position(|m| m.name == n.name)
                .or((i < model.nodes.len()).then_some(i))
                .unwrap_or(0);
            let (r, t) = world[node];
            let m = Transform { r, t };
            let bsp = h1_convert::collision::convert(src).unwrap();
            pts.extend(bsp.vertices.iter().map(|v| m.point(v.point)));
            if !wheels.contains(&(node as i16)) {
                hull.extend(bsp.vertices.iter().map(|v| m.point(v.point)));
            }
        }
        let (coll_y, _) = reach(pts.into_iter());
        let (_, floor) = reach(hull.into_iter());

        let mut c = Converter::new(&h1, &base);
        let vid = c.object(t).unwrap();
        let r = read_back(local(&c.tree, vid).unwrap(), name);
        let h = defs::from_built(
            def(b"hlmt"),
            &reference(&r, "unit.obje.model")
                .and_then(|x| local(&c.tree, x))
                .unwrap()
                .root,
        )
        .unwrap();
        let built = reference(&h, "physics_model")
            .and_then(|x| local(&c.tree, x))
            .unwrap();
        const BASE: u32 = 0x8000_0000;
        let p = tags::collision::PhysicsModel::decode(&lay_out(&built.root, BASE), BASE).unwrap();
        assert!(p.validate().is_empty(), "{name}: {:?}", p.validate());
        let (y, z) = reach(p.polyhedra.iter().flat_map(|q| q.vertices.iter().copied()));
        let rep = c.tree.reports.iter().find(|x| x.source == name).unwrap();
        println!("{name}: Halo 1 widest {coll_y} lowest {floor}; built widest {y} lowest {z}; {:?}", rep.physics);
        let nodes = coll.nodes.iter().filter(|n| !n.bsps.is_empty()).count();
        assert!(p.polyhedra.len() <= nodes, "{name}: {} pieces for {nodes} collision nodes", p.polyhedra.len());
        assert!(y < coll_y + 0.01, "{name}: built widest {y}, Halo 1's {coll_y}");
        assert!((z - floor).abs() < 0.01, "{name}: built lowest {z}, Halo 1's hull {floor}");
    }
}

/// Every powered point's marker rides the root node, at Halo 1's mass
/// point position in the object's space: the converted Blood Gulch
/// ghost's three. A marker on a point's own node (the ghost's back point
/// "hull back seat" is on its seat, node 4) would move with the
/// animations that place that node.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn every_powered_point_rides_the_root_node() {
    let mut base_map = h2_map("coagulation");
    let base = Base::read(&mut base_map).unwrap();
    let h1 = h1_level("bloodgulch").unwrap();
    let t = h1
        .tags()
        .iter()
        .find(|t| t.name == "vehicles\\ghost\\ghost_mp" && t.group.0.to_be_bytes() == *b"vehi")
        .unwrap();
    let u = h1::Unit::read(&h1, t).unwrap();
    let phys = h1::Physics::read(&h1, h1.tag(u.object.physics.unwrap()).unwrap()).unwrap();
    let model = h1_assets::models::model_from_map(
        &h1,
        h1.tag(u.object.model.unwrap()).unwrap(),
        &Default::default(),
    )
    .unwrap()
    .0;
    let world = h1_assets::models::mode::world_transforms(
        &model
            .nodes
            .iter()
            .map(|n| (n.parent, n.rotation, n.translation))
            .collect::<Vec<_>>(),
    );
    let mut c = Converter::new(&h1, &base);
    let id = c.object(t).unwrap();
    let r = read_back(local(&c.tree, id).unwrap(), "ghost_mp");

    let h = defs::from_built(
        def(b"hlmt"),
        &reference(&r, "unit.obje.model")
            .and_then(|x| local(&c.tree, x))
            .unwrap()
            .root,
    )
    .unwrap();
    let mode = reference(&h, "render_model")
        .and_then(|x| local(&c.tree, x))
        .unwrap();
    let m = defs::from_built(def(b"mode"), &mode.root).unwrap();
    let Some(Val::Block(groups)) = m.at("marker_groups") else {
        panic!()
    };
    let powered: Vec<_> = phys.mass_points.iter().filter(|x| x.powered_mass_point >= 0).collect();
    assert_eq!(powered.len(), 3, "the ghost's powered points");
    for (k, mass) in powered.iter().enumerate() {
        let marker = h1_objects::coll::sid_name(&mass.name);
        let g = groups
            .iter()
            .find(|g| g.get("name") == Some(&Val::String(Str::Text(marker.clone()))))
            .unwrap_or_else(|| panic!("no marker {marker}"));
        let Some(Val::Block(ms)) = g.get("markers") else {
            panic!()
        };
        assert!(!ms.is_empty(), "{marker}");
        for x in ms {
            assert_eq!(x.get("node"), Some(&Val::Int(0)), "{marker}: node");
            let Some(Val::List(tr)) = x.get("translation") else {
                panic!("{marker}")
            };
            let tr: Vec<f32> = tr
                .iter()
                .map(|v| match v {
                    Val::Float(f) => *f,
                    v => panic!("{v:?}"),
                })
                .collect();
            let (rot, pos) = world[0];
            let at: [f32; 3] =
                std::array::from_fn(|a| pos[a] + (0..3).map(|j| rot[a][j] * tr[j]).sum::<f32>());
            let off = (0..3)
                .map(|a| (at[a] - mass.position[a]).powi(2))
                .sum::<f32>()
                .sqrt();
            assert!(
                off < 1e-3,
                "{marker}: at {at:?}, Halo 1 {:?}",
                mass.position
            );
            println!("ghost_mp powered[{k}] {marker}: node 0, at {at:?}");
        }
    }
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn scripted_flyers_keep_their_source_physics_and_lifeboat_loop() {
    let base = Base::read(&mut h2_map("05a_deltaapproach")).unwrap();
    for (level, name, ty, spheres, sounds) in [
        (
            "a10",
            "vehicles\\fighterbomber\\fighterbomber",
            3,
            18,
            false,
        ),
        ("a10", "vehicles\\lifepod\\lifepod", 5, 0, false),
        ("a30", "vehicles\\lifepod_entry\\lifepod_entry", 5, 0, true),
    ] {
        let h1 = h1_level(level).unwrap();
        let tag = h1.find(h1_map::Group::new(b"vehi"), name).unwrap();
        let unit = h1::Unit::read(&h1, tag).unwrap();
        let mut c = Converter::new(&h1, &base);
        let id = c.object(tag).unwrap();
        let object = read_back(local(&c.tree, id).unwrap(), name);
        assert_eq!(object.at("vehicle_type"), Some(&Val::Enum(ty)));
        let speed = f32_at(h1.tag_data(tag).unwrap(), 0x2f8) * 30.0;
        assert_eq!(
            object.bytes("maximum_forward_speed", 4),
            Some(speed.to_le_bytes().to_vec())
        );
        let model = reference(&object, "unit.obje.model").unwrap();
        let hlmt = read_back(local(&c.tree, model).unwrap(), name);
        let physics = reference(&hlmt, "physics_model").unwrap();
        let phmo = read_back(local(&c.tree, physics).unwrap(), name);
        let src_phys = h1.tag(unit.object.physics.unwrap()).unwrap();
        let src = h1::Physics::read(&h1, src_phys).unwrap();
        assert_eq!(phmo.at("mass"), Some(&Val::Float(src.mass)));
        assert_eq!(
            phmo.at("rigid_bodies[0].center_of_mass"),
            Some(&Val::floats(&src.center_of_mass))
        );
        let Some(Val::Block(shapes)) = phmo.at("spheres") else {
            panic!()
        };
        assert_eq!(shapes.len(), spheres);
        let Some(Val::Block(seats)) = object.at(VEHI_SEATS) else {
            panic!()
        };
        assert_eq!(seats.len(), unit.seats.len());
        if sounds {
            let path = "sound\\sfx\\vehicles\\lifeboat";
            let (k, lp) = c
                .tree
                .loops
                .iter()
                .enumerate()
                .find(|(_, l)| l.name == path)
                .unwrap();
            let Some(Val::Block(attachments)) = object.at("unit.obje.attachments") else {
                panic!()
            };
            assert!(
                attachments
                    .iter()
                    .any(|a| reference(a, "type") == Some(h1_objects::convert::looping(k)))
            );
            assert!(lp.notes.is_empty(), "{:?}", lp.notes);
            assert!(
                lp.tracks
                    .iter()
                    .flat_map(|t| t.sounds.iter().flatten())
                    .any(|sound| { lp.sounds.iter().any(|(path, _)| path == sound) })
            );
        } else {
            assert!(c.tree.loops.is_empty(), "{name}: only Halo 1's attachments");
        }
    }
}

/// Four of these torque values used to be relocated as shared-map resources.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn retail_jeep_gear_decodes_as_inline_torque_and_shift_parameters() {
    let mut map = h2_map("coagulation");
    let base = Base::read(&mut map).unwrap();
    let root = base
        .root(
            base.find(b"vehi", r"objects\vehicles\warthog\warthog")
                .unwrap(),
        )
        .unwrap();
    let bytes = base.element(&root, 0x268, 0x44, 1).unwrap().unwrap();
    let gear = def(b"vehi").child(VEHI_GEARS).unwrap();
    let record = defs::from_built(gear, &map::build::Block::new(bytes.clone())).unwrap();
    for (field, expected) in [
        ("drive_at_rest", 76500.0),
        ("drive_at_peak", 85500.0),
        ("drive_peak_fraction", 0.26),
        ("drive_exponent", 1.6),
        ("drive_at_limit", 20250.0),
        ("drive_at_double_limit", -36000.0),
        ("coast_at_rest", 0.0),
        ("coast_at_peak", -45000.0),
        ("coast_peak_fraction", 0.3),
        ("coast_exponent", 1.75),
        ("coast_at_limit", -54000.0),
        ("coast_at_double_limit", -135000.0),
        ("upshift_seconds", 0.2),
        ("upshift_fraction", 0.9),
        ("speed_ratio", 0.6),
        ("downshift_seconds", 0.1),
        ("downshift_fraction", 0.5),
    ] {
        let Some(Val::Float(value)) = record.get(field) else {
            panic!("{field}")
        };
        assert!((value - expected).abs() < 1e-5, "{field}: {value}");
    }
    let again = defs::to_built(gear, &record, &mut |_| None).unwrap();
    assert_eq!(again.bytes, bytes);
    assert!(again.fixups.is_empty());
}

/// Each Halo 1 vehicle of Blood Gulch is converted on both bases with no
/// drive of its Halo 2 counterpart: the drive fields are the definition's
/// defaults but the pose's speeds and wheel circumference, which are Halo
/// 1's, no friction or hover points, and Halo 1's seats.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn blood_gulch_vehicles_take_no_drive_on_both_bases() {
    let level = h1_level("bloodgulch").unwrap();
    let fresh = defs::default_record(def(b"vehi"));
    for base_name in ["coagulation", "05a_deltaapproach"] {
        let mut map = h2_map(base_name);
        let base = Base::read(&mut map).unwrap();
        let mut converter = Converter::new(&level, &base);
        for name in [
            r"vehicles\warthog\warthog",
            r"vehicles\ghost\ghost_mp",
            r"vehicles\scorpion\scorpion_mp",
            r"vehicles\banshee\banshee_mp",
        ] {
            let Some(source) = level
                .tags()
                .iter()
                .find(|t| t.name == name && t.group.0.to_be_bytes() == *b"vehi")
            else {
                continue;
            };
            let unit = h1::Unit::read(&level, source).unwrap();
            let id = converter.object(source).unwrap();
            let r = read_back(local(&converter.tree, id).unwrap(), name);
            for field in [
                "control",
                "steering_scale",
                "engine_moment",
                "ground_friction",
                "ground_depth",
                "anti_gravity_bank_lift",
                "vehicle_physics_radius",
            ] {
                assert_eq!(r.at(field), fresh.at(field), "{base_name} {name}: {field}");
            }
            // The pose's words are Halo 1's (`rebuild::VEHI_POSE_WORDS`).
            let data = level.tag_data(source).unwrap();
            for &(field, at, scale) in h1_objects::rebuild::VEHI_POSE_WORDS {
                let want = f32_at(data, at) * scale;
                assert_eq!(r.bytes(field, 4), Some(want.to_le_bytes().to_vec()), "{base_name} {name}: {field}");
            }
            for block in ["friction_points", "anti_gravity_points", "unit.powered_seats"] {
                assert!(
                    matches!(r.at(block), Some(Val::Block(b)) if b.is_empty())
                        || matches!(r.at(block), Some(Val::Unresolved { count: 0, .. })),
                    "{base_name} {name}: {block}"
                );
            }
            let Some(Val::Block(seats)) = r.at(VEHI_SEATS) else { panic!("{name}: seats") };
            assert_eq!(seats.len(), unit.seats.len(), "{base_name} {name}: Halo 1's seats");
        }
    }
}

/// The tag store converts a vehicle's `mode` as an asset, apart from the
/// vehicle; `vehicle_model_markers` gives the asset stage the markers the
/// object converter adds to it. On Blood Gulch every vehicle's model gets
/// one per powered mass point, named as its graph's suspension names it,
/// on node 0 at the point's Halo 1 position (the root
/// node's default rotation is the identity on all three).
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn the_store_model_gets_each_vehicles_point_markers() {
    let h1 = h1_level("bloodgulch").unwrap();
    let (markers, errors) = h1_objects::convert::vehicle_model_markers(&h1);
    assert!(errors.is_empty(), "{errors:?}");
    let mut vehicles = 0;
    for t in h1.tags().iter().filter(|t| t.group.0.to_be_bytes() == *b"vehi") {
        let u = h1::Unit::read(&h1, t).unwrap();
        let phys = h1::Physics::read(&h1, h1.tag(u.object.physics.unwrap()).unwrap()).unwrap();
        let want: Vec<_> = phys
            .mass_points
            .iter()
            .filter(|m| m.powered_mass_point >= 0)
            .collect();
        let got = &markers[&u.object.model.unwrap()];
        for m in &want {
            let name = h1_objects::coll::sid_name(&m.name);
            let marker = got
                .iter()
                .find(|g| g.name == name)
                .unwrap_or_else(|| panic!("{}: no marker {name}", t.name));
            assert!(!marker.instances.is_empty(), "{}: {name}", t.name);
            for i in &marker.instances {
                assert_eq!(i.node, 0, "{}: {name}", t.name);
            }
        }
        vehicles += usize::from(!want.is_empty());
    }
    assert!(vehicles >= 3, "{vehicles}");
}
