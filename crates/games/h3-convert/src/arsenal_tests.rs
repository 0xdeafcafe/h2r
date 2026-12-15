//! Unit tests on invented Halo 3 tag memory, and disc tests (the disc tier)
//! that convert Guardian's rifles, magnum, fragmentation grenade, the
//! assault rifle's firing effects and sounds, the beam rifle, fuel rod,
//! sentinel beam and a vehicle's unit weapon from `$H3_ISO`.

use std::collections::BTreeMap;

use h3_map::def::{GroupDef, Kind as H3Kind, StructDef as H3Def};
use h3_map::tag::{TagMemory, read_root};

use super::*;

// ---- invented tag memory -------------------------------------------------------

/// Tag memory: regions at addresses, zero everywhere else.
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

fn h3_group(code: &str) -> &'static GroupDef {
    h3_map::def::group(FourCc::new(code).unwrap()).unwrap_or_else(|| panic!("no Halo 3 {code} definition"))
}

fn h3_child<'a>(d: &'a H3Def, name: &str) -> &'a H3Def {
    let i = d.index(name).unwrap_or_else(|| panic!("Halo 3 {} has no {name}", d.name));
    match &d.fields[i].kind {
        H3Kind::Block(e) => e,
        _ => panic!("Halo 3 {}.{name} is not a block", d.name),
    }
}

/// One struct's bytes, big-endian, written by field name.
struct Bytes<'a> {
    def: &'a H3Def,
    b: Vec<u8>,
}

impl<'a> Bytes<'a> {
    fn new(def: &'a H3Def) -> Self {
        Self { def, b: vec![0; def.size as usize] }
    }

    fn at(&self, name: &str) -> usize {
        let i = self.def.index(name).unwrap_or_else(|| panic!("Halo 3 {} has no {name}", self.def.name));
        self.def.fields[i].offset as usize
    }

    fn u32(&mut self, name: &str, v: u32) -> &mut Self {
        let o = self.at(name);
        let i = self.def.index(name).unwrap();
        let w = self.def.fields[i].size as usize;
        let be = v.to_be_bytes();
        self.b[o..o + w].copy_from_slice(&be[4 - w..]);
        self
    }

    fn f32s(&mut self, name: &str, v: &[f32]) -> &mut Self {
        let o = self.at(name);
        for (k, x) in v.iter().enumerate() {
            self.b[o + 4 * k..o + 4 * k + 4].copy_from_slice(&x.to_be_bytes());
        }
        self
    }

    /// A block of `count` elements at `addr`.
    fn block(&mut self, name: &str, count: u32, addr: u32) -> &mut Self {
        let o = self.at(name);
        self.b[o..o + 4].copy_from_slice(&count.to_be_bytes());
        self.b[o + 4..o + 8].copy_from_slice(&addr.to_be_bytes());
        self
    }
}

const ROOT: u32 = 0x4000_0000;

fn read(code: &str, mem: &mut Mem, root: Vec<u8>) -> Struct {
    mem.0.insert(ROOT, root);
    read_root(mem, H3Id::new(0, 0), ROOT, h3_group(code)).unwrap().root
}

fn h2(group: &[u8; 4]) -> &'static StructDef {
    Defs::builtin().group(FourCC(*group)).unwrap()
}

fn h2_float(r: &Record, path: &str) -> f32 {
    match r.at(path) {
        Some(Val::Float(v)) => *v,
        other => panic!("{path}: {other:?}"),
    }
}

fn h2_floats(r: &Record, path: &str) -> Vec<f32> {
    match r.at(path) {
        Some(Val::List(l)) => l
            .iter()
            .map(|v| match v {
                Val::Float(x) => *x,
                other => panic!("{path}: {other:?}"),
            })
            .collect(),
        other => panic!("{path}: {other:?}"),
    }
}

fn le_f32(r: &Record, path: &str) -> f32 {
    let b = r.bytes(path, 4).unwrap_or_else(|| panic!("{path}: no bytes"));
    f32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

// ---- the tables ---------------------------------------------------------------

/// Every (Halo 2, Halo 3) pair of every table names a field in both games'
/// definitions, and a zeroed Halo 3 tag's value of each fits the Halo 2
/// field's kind: the conversion cannot fail on a name or a kind.
#[test]
fn every_table_pair_copies_between_fields_of_both_games() {
    let weap = h3_group("weap");
    let mut mem = Mem::default();
    let mut root = Bytes::new(&weap.root);
    root.block("magazines", 1, 0x100).block("new_triggers", 1, 0x1000).block("barrels", 1, 0x2000);
    let w = read("weap", &mut mem, root.b);
    let d = h2(b"weap");
    let mut r = defs::default_record(d);
    copy(&mut r, &w, WEAPON_FIELDS).unwrap();
    let mut m = defs::default_record(child(d, "magazines"));
    copy(&mut m, &w.block("magazines").unwrap()[0], MAGAZINE_FIELDS).unwrap();
    let mut t = defs::default_record(child(d, "triggers"));
    copy(&mut t, &w.block("new_triggers").unwrap()[0], TRIGGER_FIELDS).unwrap();
    let barrel = &w.block("barrels").unwrap()[0];
    let mut b = defs::default_record(child(d, "barrels"));
    copy(&mut b, barrel, BARREL_FIELDS).unwrap();
    for (h2p, h3p) in BARREL_RATES {
        put(&mut b, h2p, Num::Float(rate(float(barrel, h3p).unwrap()))).unwrap();
    }
    for (h2p, h3p) in MELEE_DAMAGE {
        assert!(matches!(r.at(h2p), Some(Val::Ref { .. })), "Halo 2 weap {h2p} is a reference");
        assert!(w.tag_ref(h3p).is_some(), "Halo 3 weap {h3p} is a reference");
    }

    let proj = h3_group("proj");
    let mut root = Bytes::new(&proj.root);
    root.block("material_responses", 1, 0x3000);
    let p = read("proj", &mut mem, root.b);
    let pd = h2(b"proj");
    let mut r = defs::default_record(pd);
    copy(&mut r, &p, PROJECTILE_FIELDS).unwrap();
    for (h2p, h3p) in PROJECTILE_DAMAGE {
        assert!(matches!(r.at(h2p), Some(Val::Ref { .. })), "Halo 2 proj {h2p} is a reference");
        assert!(p.tag_ref(h3p).is_some(), "Halo 3 proj {h3p} is a reference");
    }
    let mut e = defs::default_record(child(pd, "material_responses"));
    copy(&mut e, &p.block("material_responses").unwrap()[0], RESPONSE_ELEMENT_FIELDS).unwrap();

    let jpt = h3_group("jpt!");
    let mut root = Bytes::new(&jpt.root);
    root.block("player_responses", 1, 0x4000);
    let j = read("jpt!", &mut mem, root.b);
    let jd = h2(b"jpt!");
    let mut r = defs::default_record(jd);
    copy(&mut r, &j, DAMAGE_FIELDS).unwrap();
    let mut e = defs::default_record(child(jd, "player_responses"));
    copy(&mut e, &j.block("player_responses").unwrap()[0], RESPONSE_FIELDS).unwrap();
}

/// A barrel's rate of fire, error and second (dual wield) error profile land
/// at Halo 2's offsets, and its rates are the inverse of Halo 3's times.
#[test]
fn a_barrel_s_tuning_lands_at_halo_2_s_slots() {
    let weap = h3_group("weap");
    let bdef = h3_child(&weap.root, "barrels");
    let mut mem = Mem::default();
    let mut barrel = Bytes::new(bdef);
    barrel
        .f32s("rounds_per_second", &[9.0, 9.0])
        .f32s("acceleration_time", &[0.0])
        .f32s("acceleration_time_38", &[0.25])
        .f32s("acceleration_time_54", &[0.5])
        .f32s("deceleration_time_58", &[2.0])
        .f32s("minimum_error", &[0.01])
        .f32s("error_angle", &[0.02, 0.04])
        .f32s("minimum_error_7c", &[0.03])
        .f32s("error_angle_80", &[0.05, 0.07])
        .u32("projectiles_per_shot", 1)
        .u32("magazine_index", 0);
    mem.0.insert(0x2000, barrel.b);
    let mut root = Bytes::new(&weap.root);
    root.block("barrels", 1, 0x2000);
    let w = read("weap", &mut mem, root.b);
    let b3 = &w.block("barrels").unwrap()[0];
    let d = h2(b"weap");
    let mut b = defs::default_record(child(d, "barrels"));
    copy(&mut b, b3, BARREL_FIELDS).unwrap();
    for (h2p, h3p) in BARREL_RATES {
        put(&mut b, h2p, Num::Float(rate(float(b3, h3p).unwrap()))).unwrap();
    }
    assert_eq!(h2_floats(&b, "rounds_per_second"), [9.0, 9.0]);
    assert_eq!(h2_float(&b, "minimum_error"), 0.01);
    assert_eq!(h2_floats(&b, "error_angle"), [0.02, 0.04]);
    assert_eq!(le_f32(&b, "error_acceleration_time"), 0.25);
    assert_eq!(le_f32(&b, "dual_error_acceleration_time"), 0.5);
    assert_eq!(le_f32(&b, "dual_error_deceleration_time"), 2.0);
    assert_eq!(le_f32(&b, "runtime_dual_error_acceleration_rate"), 2.0, "the inverse of 0.5 seconds");
    assert_eq!(le_f32(&b, "runtime_dual_error_deceleration_rate"), 0.5, "the inverse of 2 seconds");
    assert_eq!(le_f32(&b, "dual_minimum_error"), 0.03);
    assert_eq!(h2_float(&b, "rate_of_fire_acceleration_rate"), 1000.0, "no time is 1000 per second");
    assert_eq!(h2_float(&b, "error_acceleration_rate"), 4.0);
}

/// The numbers Halo 2's weapon update fires a Halo 3 weapon by land in
/// Halo 2's fields (docs/games/h3/weapons.md, "Triggers"): the Spartan
/// laser's shape (the retail census, notes/2026-12-06-h3-weapons-research.md):
/// one spew-charge trigger, run as Halo 2's charge, charging 2.5 s, charged
/// 0, overcharged discharge, tracer barrel 0 and beam barrel 1; the beam's
/// heat fills the meter in one round; the tracking type Halo 2's aim reads.
#[test]
fn a_charging_weapon_s_numbers_land_in_halo_2_s_fields() {
    let weap = h3_group("weap");
    let mut mem = Mem::default();
    let mut trigger = Bytes::new(h3_child(&weap.root, "new_triggers"));
    trigger
        .u32("behavior", 6)
        .u32("primary_barrel_index", 0)
        .u32("secondary_barrel_index", 1)
        .f32s("charging_time", &[2.5])
        .f32s("charged_time", &[0.0])
        .u32("overcharged_action", 2);
    mem.0.insert(0x1000, trigger.b);
    let bdef = h3_child(&weap.root, "barrels");
    let mut tracer = Bytes::new(bdef);
    tracer.f32s("rounds_per_second", &[20.0, 20.0]);
    mem.0.insert(0x2000, tracer.b);
    let mut beam = Bytes::new(bdef);
    beam.f32s("rounds_per_second", &[30.0, 30.0]).f32s("heat_generated_per_round", &[1.0]);
    mem.0.insert(0x2000 + bdef.size, beam.b);
    let mut root = Bytes::new(&weap.root);
    root.u32("tracking_type", 1)
        .f32s("heat_recovery_threshold", &[0.1])
        .f32s("overheated_threshold", &[1.0])
        .f32s("overheated_heat_loss_per_second", &[1.0])
        .block("new_triggers", 1, 0x1000)
        .block("barrels", 2, 0x2000);
    let w = read("weap", &mut mem, root.b);
    let d = h2(b"weap");
    let mut r = defs::default_record(d);
    copy(&mut r, &w, WEAPON_FIELDS).unwrap();
    assert_eq!(r.at("tracking_type"), Some(&Val::Enum(1)), "Halo 2's tracking field");
    assert_eq!(h2_float(&r, "heat_recovery_threshold"), 0.1);
    assert_eq!(h2_float(&r, "overheated_threshold"), 1.0);
    assert_eq!(h2_float(&r, "overheated_heat_loss_per_second"), 1.0);
    let t3 = &w.block("new_triggers").unwrap()[0];
    let mut t = defs::default_record(child(d, "triggers"));
    copy(&mut t, t3, TRIGGER_FIELDS).unwrap();
    assert_eq!(trigger_behavior(int(t3, "behavior").unwrap()), (3, None), "Halo 2's charge arm");
    assert_eq!(h2_float(&t, "charging_time"), 2.5);
    assert_eq!(h2_float(&t, "charged_time"), 0.0);
    assert_eq!(t.at("overcharged_action"), Some(&Val::Enum(2)), "discharge");
    assert_eq!(t.at("primary_barrel_index"), Some(&Val::Int(0)));
    assert_eq!(t.at("secondary_barrel_index"), Some(&Val::Int(1)), "the beam fires on the discharge");
    let barrels = w.block("barrels").unwrap();
    let mut b = defs::default_record(child(d, "barrels"));
    copy(&mut b, &barrels[1], BARREL_FIELDS).unwrap();
    assert_eq!(h2_floats(&b, "rounds_per_second"), [30.0, 30.0]);
    assert_eq!(h2_float(&b, "heat_generated_per_round"), 1.0, "one round fills the meter");
}

/// A projectile's flight copies and its velocity change follows Halo 2's
/// rule; a damage effect's shake duration lands at Halo 2's `+0x8c`.
#[test]
fn a_projectile_s_flight_and_a_damage_s_shake_copy() {
    let mut mem = Mem::default();
    let mut root = Bytes::new(&h3_group("proj").root);
    root.f32s("initial_velocity", &[20.0])
        .f32s("final_velocity", &[40.0])
        .f32s("acceleration_range", &[2.0, 12.0])
        .f32s("air_gravity_scale", &[1.5])
        .f32s("maximum_range", &[300.0]);
    let p = read("proj", &mut mem, root.b);
    let mut r = defs::default_record(h2(b"proj"));
    copy(&mut r, &p, PROJECTILE_FIELDS).unwrap();
    assert_eq!(h2_float(&r, "initial_velocity"), 20.0);
    assert_eq!(h2_float(&r, "final_velocity"), 40.0);
    assert_eq!(h2_float(&r, "air_gravity_scale"), 1.5);
    assert_eq!(h2_float(&r, "maximum_range"), 300.0);
    let range = floats(&p, "acceleration_range").unwrap();
    assert_eq!(velocity_change(20.0, 40.0, [range[0], range[1]]), ([2.0, 12.0], 0.1));

    let mut root = Bytes::new(&h3_group("jpt!").root);
    root.f32s("shake_duration", &[0.75]).f32s("impulse_duration", &[0.5]).f32s("damage_lower_bound", &[10.0]);
    root.f32s("stun", &[0.25]).f32s("maximum_stun", &[0.75]);
    let j = read("jpt!", &mut mem, root.b);
    let mut r = defs::default_record(h2(b"jpt!"));
    copy(&mut r, &j, DAMAGE_FIELDS).unwrap();
    assert_eq!(h2_float(&r, "shake_duration"), 0.75);
    assert_eq!(h2_float(&r, "duration"), 0.5);
    assert_eq!(h2_float(&r, "damage_lower_bound"), 10.0);
    // Halo 3's stun words are Halo 2's own `stun` and `maximum_stun`.
    assert_eq!(h2_float(&r, "stun"), 0.25);
    assert_eq!(h2_float(&r, "maximum_stun"), 0.75);
}

/// Flag bits Halo 2 does not share are named by Halo 3's names.
#[test]
fn flag_bits_outside_the_shared_set_are_named() {
    let mut mem = Mem::default();
    let mut root = Bytes::new(&h3_group("weap").root);
    root.u32("weapon_flags", 1 | 1 << 13 | 1 << 22);
    let w = read("weap", &mut mem, root.b);
    let lost = flag_losses(&w, "weapon_flags", WEAPON_FLAGS_KEPT).unwrap();
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert!(!lost[0].starts_with("bit "), "bit 13 has a Halo 3 name: {lost:?}");
    assert_eq!(WEAPON_FLAGS_KEPT & (1 << 22 | 1 << 23), 1 << 22 | 1 << 23, "dual wield bits are kept");
}

/// The Halo 3 weapon fields Halo 2 lacks land in the extension's fields:
/// the whole flag words, the laser's weapon type, a trigger's behaviour
/// and lock-on times, a barrel's flag word and look-pitch error; the
/// record builds in Halo 3's format with the whole root.
/// Halo 3's aim assist reaches the fields Halo 2's aim-assist cone reads
/// (`weap +0x208..+0x218`, `1a50a0`): its magnetism is the pull at
/// `+0x210`, not the melee lunge's magnetism at `+0x19c`.
#[test]
fn a_weapon_s_aim_assist_lands_in_the_cone_fields() {
    let weap = h3_group("weap");
    let mut mem = Mem::default();
    let mut root = Bytes::new(&weap.root);
    root.f32s("autoaim_angle", &[0.05])
        .f32s("autoaim_range", &[18.0])
        .f32s("magnetism_angle", &[0.1])
        .f32s("magnetism_range", &[12.0])
        .f32s("deviation_angle", &[0.2]);
    let w = read("weap", &mut mem, root.b);
    let mut r = defs::default_record(h2(b"weap"));
    copy(&mut r, &w, WEAPON_FIELDS).unwrap();
    assert_eq!(h2_float(&r, "autoaim_angle"), 0.05);
    assert_eq!(h2_float(&r, "autoaim_range"), 18.0);
    assert_eq!(h2_float(&r, "aim_magnetism_angle"), 0.1);
    assert_eq!(h2_float(&r, "aim_magnetism_range"), 12.0);
    assert_eq!(h2_float(&r, "deviation_angle"), 0.2);
    assert_eq!(h2_float(&r, "magnetism_angle"), 0.0, "the lunge's magnetism is not the aim pull");
    assert_eq!(h2_float(&r, "magnetism_range"), 0.0);
}

#[test]
fn a_weapon_s_halo_3_fields_land_in_the_extension() {
    let weap = h3_group("weap");
    let mut mem = Mem::default();
    let mut trigger = Bytes::new(h3_child(&weap.root, "new_triggers"));
    trigger
        .u32("behavior", 6)
        .f32s("charged_drain_rate", &[0.5])
        .f32s("lock_on_hold_time", &[0.75])
        .f32s("lock_on_acquire_time", &[1.5])
        .f32s("lock_on_grace_time", &[0.25]);
    mem.0.insert(0x1000, trigger.b);
    let mut barrel = Bytes::new(h3_child(&weap.root, "barrels"));
    barrel
        .u32("flags", 1 << 14 | 1 << 18 | 1 << 2)
        .f32s("minimum_error_look_pitch_rate", &[0.5])
        .f32s("full_error_look_pitch_rate", &[1.0])
        .f32s("look_pitch_error_power", &[2.0])
        .u32("damage_effect_reporting_type", 21);
    mem.0.insert(0x2000, barrel.b);
    let mut root = Bytes::new(&weap.root);
    root.u32("weapon_flags", 1 << 22 | 1 << 18 | 1 << 30)
        .u32("weapon_secondary_flags", 0b101)
        .u32("weapon_type", 7)
        .u32("melee_damage_reporting_type", 25)
        .block("new_triggers", 1, 0x1000)
        .block("barrels", 1, 0x2000);
    let w = read("weap", &mut mem, root.b);
    let d = h2(b"weap");
    let mut r = defs::default_record(d);
    weapon_extension(&mut r, &w).unwrap();
    let mut t = defs::default_record(child(d, "h3_triggers"));
    trigger_extension(&mut t, &w.block("new_triggers").unwrap()[0]).unwrap();
    let mut b = defs::default_record(child(d, "h3_barrels"));
    barrel_extension(&mut b, &w.block("barrels").unwrap()[0]).unwrap();
    assert_eq!(r.at("h3_weapon_flags"), Some(&Val::Flags(1 << 22 | 1 << 18 | 1 << 30)), "the whole word, bit 30 included");
    assert_eq!(r.at("h3_secondary_flags"), Some(&Val::Flags(0b101)));
    assert_eq!(r.at("h3_weapon_type"), Some(&Val::Enum(7)), "the Spartan laser");
    assert_eq!(r.at("h3_melee_damage_reporting_type"), Some(&Val::Enum(25)));
    assert_eq!(t.at("behavior_h3"), Some(&Val::Enum(6)));
    assert_eq!(h2_float(&t, "charged_drain_rate"), 0.5);
    assert_eq!(h2_float(&t, "lock_on_hold_time"), 0.75);
    assert_eq!(h2_float(&t, "lock_on_acquire_time"), 1.5);
    assert_eq!(h2_float(&t, "lock_on_grace_time"), 0.25);
    assert_eq!(b.at("h3_barrel_flags"), Some(&Val::Flags(1 << 14 | 1 << 18 | 1 << 2)));
    assert_eq!(h2_float(&b, "minimum_error_look_pitch_rate"), 0.5);
    assert_eq!(h2_float(&b, "full_error_look_pitch_rate"), 1.0);
    assert_eq!(h2_float(&b, "look_pitch_error_power"), 2.0);
    assert_eq!(b.at("h3_damage_effect_reporting_type"), Some(&Val::Enum(21)));
    set(&mut r, "h3_triggers", Val::Block(vec![t])).unwrap();
    set(&mut r, "h3_barrels", Val::Block(vec![b])).unwrap();
    let root = built(d, &r).unwrap();
    assert_eq!(&root.bytes[0x31c..0x320], &tags::defs::EXTENSION_SIGNATURE.to_le_bytes(), "the h2ex signature");
}

/// A projectile's spike grenade, firebomb and conical spread blocks land
/// in the extension, `h3_blocks` saying which the source had; a projectile
/// with none writes zeros.
#[test]
fn a_projectile_s_grenade_blocks_land_in_the_extension() {
    let proj = h3_group("proj");
    let mut mem = Mem::default();
    let mut brute = Bytes::new(h3_child(&proj.root, "brute_grenade"));
    brute
        .f32s("minimum_angular_velocity", &[1.5])
        .f32s("drag_exponent", &[2.0])
        .f32s("attach_sample_radius", &[0.125])
        .f32s("attach_acceleration_damping", &[0.25]);
    mem.0.insert(0x2000, brute.b);
    let mut fire = Bytes::new(h3_child(&proj.root, "fire_bomb_grenade"));
    fire.f32s("projection_offset", &[1.0]);
    mem.0.insert(0x2100, fire.b);
    let mut cone = Bytes::new(h3_child(&proj.root, "conical_spread"));
    cone.u32("yaw_count", 5).u32("pitch_count", 3).f32s("distribution_exponent", &[1.5]).f32s("spread", &[0.2]);
    mem.0.insert(0x2200, cone.b);
    let mut root = Bytes::new(&proj.root);
    root.block("brute_grenade", 1, 0x2000).block("fire_bomb_grenade", 1, 0x2100).block("conical_spread", 1, 0x2200);
    let p = read("proj", &mut mem, root.b);
    let mut r = defs::default_record(h2(b"proj"));
    projectile_extension(&mut r, &p).unwrap();
    assert_eq!(r.at("h3_blocks"), Some(&Val::Flags(0b111)));
    assert_eq!(h2_float(&r, "brute_grenade_minimum_angular_velocity"), 1.5);
    assert_eq!(h2_float(&r, "brute_grenade_drag_exponent"), 2.0);
    assert_eq!(h2_float(&r, "brute_grenade_attach_sample_radius"), 0.125);
    assert_eq!(h2_float(&r, "brute_grenade_attach_acceleration_damping"), 0.25);
    assert_eq!(h2_float(&r, "fire_bomb_projection_offset"), 1.0);
    assert_eq!(r.at("conical_spread_yaw_count"), Some(&Val::Int(5)));
    assert_eq!(r.at("conical_spread_pitch_count"), Some(&Val::Int(3)));
    assert_eq!(h2_float(&r, "conical_spread_distribution_exponent"), 1.5);
    assert_eq!(h2_float(&r, "conical_spread_angle"), 0.2);

    let root = Bytes::new(&proj.root);
    let p = read("proj", &mut mem, root.b);
    let mut r = defs::default_record(h2(b"proj"));
    projectile_extension(&mut r, &p).unwrap();
    assert_eq!(r.at("h3_blocks"), Some(&Val::Flags(0)));
    assert_eq!(h2_float(&r, "brute_grenade_minimum_angular_velocity"), 0.0);
}

// ---- the value maps -------------------------------------------------------------

#[test]
fn halo_3_values_with_no_halo_2_counterpart_are_named() {
    assert_eq!(trigger_behavior(2), (2, None));
    // Halo 3's charge kinds run Halo 2's charge arm: spew-charge's extras are the step's rule
    // (the sidecar has the Halo 3 value), sword-charge's strike is named.
    assert_eq!(trigger_behavior(3), (3, None));
    assert_eq!(trigger_behavior(5), (5, None));
    assert_eq!(trigger_behavior(6), (3, None));
    assert_eq!(trigger_behavior(7).0, 3);
    assert!(trigger_behavior(7).1.is_some_and(|l| l.contains("strike")), "the sword's strike is named");
    assert!(trigger_behavior(8).1.is_some(), "an unnamed behaviour is named");
    assert_eq!(weapon_type(5), (5, None));
    assert_eq!(weapon_type(6), (0, None));
    assert_eq!(weapon_type(7), (0, None));
    assert!(weapon_type(10).1.is_some());
    assert_eq!(multiplayer_weapon_type(4), (4, None));
    assert!(multiplayer_weapon_type(3).1.is_some());
    assert_eq!(response(6), Some(6));
    assert_eq!(response(7), None);
    assert_eq!(powerup(0), Some((2, 60.0)));
    assert_eq!(powerup(1), Some((3, 45.0)));
    assert_eq!(powerup(2), None);
    assert_eq!(rate(0.25), 4.0);
    assert_eq!(rate(0.0), 1000.0);
    assert_eq!(velocity_change(5.0, 5.0, [0.0, 3.0]), ([0.0, 0.0], 1.0));
    assert_eq!(velocity_change(5.0, 9.0, [3.0, 3.0]), ([0.0, 0.0], 0.0));
}

#[test]
fn put_writes_in_the_kind_the_field_holds() {
    let d = h2(b"weap");
    let mut b = defs::default_record(child(d, "barrels"));
    put(&mut b, "shots_per_fire", Num::Ints(vec![1, 3])).unwrap();
    assert_eq!(b.at("shots_per_fire"), Some(&Val::List(vec![Val::Int(1), Val::Int(3)])));
    put(&mut b, "distribution_function", Num::Int(1)).unwrap();
    assert_eq!(b.at("distribution_function"), Some(&Val::Enum(1)));
    put(&mut b, "dual_error_angle_min", Num::Float(0.5)).unwrap();
    assert_eq!(le_f32(&b, "dual_error_angle_min"), 0.5);
    assert!(put(&mut b, "minimum_error", Num::Int(1)).is_err(), "an integer is not a float");
    assert!(put(&mut b, "no_such_field", Num::Int(1)).is_err());
}

#[test]
fn profile_only_weapons_exclude_world_placements_and_other_groups() {
    use crate::scenario::{Object, Placement, Profile, Source};

    let held = Object { group: "weap".into(), path: "units\\held".into() };
    let placed = Object { group: "weap".into(), path: "units\\placed".into() };
    let mut src = Source::default();
    src.profiles.push(Profile {
        primary: Some(placed.clone()),
        secondary: Some(held.clone()),
        grenades: [0; 4],
    });
    src.profiles.push(Profile {
        primary: Some(Object { group: "eqip".into(), path: held.path.clone() }),
        secondary: None,
        grenades: [0; 4],
    });
    src.placements.push(Placement { object: Some(placed), ..Placement::default() });
    assert_eq!(profile_only_weapons(&src, "halo3\\"), BTreeSet::from([held.key("halo3\\")]));
}

// ---- the disc -------------------------------------------------------------------

/// The Guardian set, or `None` (skipped) without a disc.
fn guardian_set() -> Option<MapSet<xiso::FileSlice<std::io::BufReader<std::fs::File>>>> {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return None;
    };
    Some(h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap())
}

/// The tag of `group` whose name ends `\<leaf>`.
fn find<R: Read + Seek>(set: &MapSet<R>, group: &str, leaf: &str) -> H3Id {
    let m = &set.main;
    m.tags_of_group(FourCc::new(group).unwrap())
        .into_iter()
        .find(|id| m.tag_name(*id).is_some_and(|n| n.rsplit('\\').next() == Some(leaf)))
        .unwrap_or_else(|| panic!("no {group} named {leaf} on Guardian"))
}

/// The written tag of `key`'s group and path as a Halo 2 record.
fn record(o: &Object, group: &[u8; 4], path: &str) -> Record {
    let out = o
        .tags
        .iter()
        .find(|t| t.key.group == FourCC(*group) && t.key.path == path)
        .unwrap_or_else(|| panic!("no {path} written"));
    defs::from_built(h2(group), &out.root).unwrap()
}

/// Guardian's assault rifle, battle rifle and magnum convert with their
/// model chain, projectiles and damage; every tag lays out for the store;
/// the rate of fire, magazine, projectile speed and damage are Halo 3's.
///
/// ```sh
/// H3_ISO=disc/halo3.iso H2_DISC=disc/halo2.iso cargo xtask test -p h3_convert --disc
/// ```
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_s_rifles_and_magnum_convert_with_halo_3_tuning() {
    let Some(mut set) = guardian_set() else { return };
    let halo2 = crate::tests::disc_halo2_globals();
    for leaf in ["assault_rifle", "battle_rifle", "magnum"] {
        let id = find(&set, "weap", leaf);
        let src = set.main.read_typed(id).unwrap();
        let o = convert_item(&mut set, id, "halo3\\", &halo2, ItemKind::Weapon).unwrap();
        assert_eq!(o.tags[0].key, o.key, "{leaf}: the weapon first");
        for t in &o.tags {
            t.to_store().unwrap_or_else(|e| panic!("{leaf}: {} does not lay out: {e}", t.key));
        }
        for g in [b"hlmt", b"mode", b"proj", b"jpt!"] {
            assert!(o.tags.iter().any(|t| t.key.group == FourCC(*g)), "{leaf}: no {} written", String::from_utf8_lossy(g));
        }
        let w = record(&o, b"weap", &o.key.path);
        assert_eq!(w.at("item.obje.object_type"), Some(&Val::Enum(WEAPON_TYPE)));
        let b3 = &src.root.block("barrels").unwrap()[0];
        let Some(Val::Block(barrels)) = w.at("barrels") else { panic!("{leaf}: no barrels") };
        assert_eq!(h2_floats(&barrels[0], "rounds_per_second"), floats(b3, "rounds_per_second").unwrap(), "{leaf}: rate of fire");
        let m3 = &src.root.block("magazines").unwrap()[0];
        let Some(Val::Block(mags)) = w.at("magazines") else { panic!("{leaf}: no magazines") };
        assert_eq!(mags[0].at("rounds_loaded_maximum"), Some(&Val::Int(int(m3, "rounds_loaded_maximum").unwrap())), "{leaf}: magazine");
        // The barrel's projectile: Halo 3's speed.
        let p3 = reference(b3, "projectile", "proj").unwrap().expect("a projectile");
        let pkey = h3_key(&set.main, p3, "halo3\\").unwrap();
        let p = record(&o, b"proj", &pkey.path);
        let ps = set.main.read_typed(p3).unwrap();
        assert_eq!(h2_float(&p, "initial_velocity"), float(&ps.root, "initial_velocity").unwrap(), "{leaf}: projectile speed");
        assert_eq!(p.at("object.object_type"), Some(&Val::Enum(PROJECTILE_TYPE)));
        // Its impact damage: Halo 3's bounds.
        if let Some(j3) = reference(&ps.root, "impact_damage", "jpt!").unwrap() {
            let jkey = h3_key(&set.main, j3, "halo3\\").unwrap();
            let j = record(&o, b"jpt!", &jkey.path);
            let js = set.main.read_typed(j3).unwrap();
            assert_eq!(h2_float(&j, "damage_lower_bound"), float(&js.root, "damage_lower_bound").unwrap(), "{leaf}: damage");
        }
        // The first-person view names the Spartan's graph at the key the
        // biped step stores (its Halo 3 path), and the HUD the HUD step's.
        let Some(Val::Block(fp)) = w.at("first_person") else { panic!("{leaf}: no first_person") };
        assert!(!fp.is_empty(), "{leaf}: no Spartan first-person element");
        let named: Vec<TagKey> = (0xfc00_0000u32..).map_while(|i| o.tags[0].refs.key(TagId(i)).cloned()).collect();
        let graphs: Vec<&TagKey> = named.iter().filter(|k| k.group == FourCC(*b"jmad")).collect();
        assert!(
            graphs.iter().any(|k| k.path.starts_with(&format!("halo3\\{FIRST_PERSON_GRAPHS}"))),
            "{leaf}: no Spartan graph named: {graphs:?}"
        );
        assert!(
            named.iter().any(|k| k.group == FourCC(*b"nhdt") && k.path.ends_with(HUD_SUFFIX)),
            "{leaf}: no HUD named"
        );
        eprintln!("{leaf}: {} tags, {} losses", o.tags.len(), o.losses.len());
        for (k, l) in &o.losses {
            eprintln!("  {k}: {l}");
        }
    }
}

/// A deployable `eqip` keeps its kind and the tag's numbers in the
/// extension past the retail root: the duration, charges and radius, the
/// mine's times, and the flags; a block the tag leaves empty reads as zeros.
#[test]
fn a_deployable_eqip_carries_its_kind_and_numbers_in_the_extension() {
    let eqip = h3_group("eqip");
    let mut mem = Mem::default();
    let mut root = Bytes::new(&eqip.root);
    root.u32("charges", 2)
        .f32s("duration", &[12.0])
        .f32s("danger_radius", &[1.5])
        .u32("equipment_flags", 5)
        .block("proximity_mine", 1, 0x100);
    let mut mine = Bytes::new(h3_child(&eqip.root, "proximity_mine"));
    mine.f32s("arm_time", &[2.0]).f32s("self_destruct_time", &[30.0]).f32s("trigger_time", &[0.5]).f32s("trigger_velocity", &[1.0]);
    mem.0.insert(0x100, mine.b);
    let s = read("eqip", &mut mem, root.b);
    let mut r = defs::default_record(h2(b"eqip"));
    deployable_extension(&mut r, &s, Deployable::TripMine).unwrap();
    assert_eq!(r.at("h3_equipment_kind"), Some(&Val::Int(4)));
    assert_eq!(r.at("h3_charges"), Some(&Val::Int(2)));
    for (name, want) in [
        ("h3_duration", 12.0),
        ("h3_danger_radius", 1.5),
        ("h3_arm_time", 2.0),
        ("h3_self_destruct_time", 30.0),
        ("h3_trigger_time", 0.5),
        ("h3_trigger_velocity", 1.0),
        ("h3_noise_radius", 0.0),
        ("h3_flash_radius", 0.0),
        ("h3_spawn_radius", 0.0),
        ("h3_shield_ceiling_scale", 0.0),
    ] {
        assert_eq!(h2_float(&r, name), want, "{name}");
    }
    assert_eq!(r.at("h3_equipment_flags"), Some(&Val::Flags(5)));
}

/// The instant cover's spawner names the object it makes (any group); a
/// tag with no spawner, or a null reference, names none.
#[test]
fn a_spawner_names_the_object_it_spawns() {
    let eqip = h3_group("eqip");
    let none = {
        let mut mem = Mem::default();
        let root = Bytes::new(&eqip.root);
        read("eqip", &mut mem, root.b)
    };
    assert_eq!(spawned_object(&none).unwrap(), None, "no spawner block");

    let spawner = h3_child(&eqip.root, "spawner");
    let with = |group: [u8; 4], datum: u32| {
        let mut mem = Mem::default();
        let mut root = Bytes::new(&eqip.root);
        root.block("spawner", 1, 0x100);
        let mut e = Bytes::new(spawner);
        let at = e.at("spawned_object");
        e.b[at..at + 4].copy_from_slice(&group);
        e.b[at + 12..at + 16].copy_from_slice(&datum.to_be_bytes());
        mem.0.insert(0x100, e.b);
        read("eqip", &mut mem, root.b)
    };
    assert_eq!(spawned_object(&with(*b"bloc", 0xffff_ffff)).unwrap(), None, "a null reference");
    assert_eq!(spawned_object(&with(*b"bloc", 0x0001_0002)).unwrap(), Some(H3Id(0x0001_0002)));
}

#[test]
fn the_sandbox_roles_name_the_deployables_and_their_collections() {
    let roles = [
        ("equipment.bubble.shield", 1),
        ("equipment.power.drain", 2),
        ("equipment.regenerator", 3),
        ("equipment.trip.mine", 4),
        ("equipment.grav.lift", 5),
        ("equipment.flare", 6),
        ("equipment.jammer", 7),
        ("equipment.instant.cover", 8),
        ("equipment.custom.powerup", 9),
    ];
    for (role, code) in roles {
        assert_eq!(Deployable::of_role(role).map(Deployable::code), Some(code), "{role}");
    }
    assert_eq!(Deployable::of_role("equipment.grenade.frag"), None);
    assert_eq!(Deployable::of_role("equipment.over.shield"), None);
    assert!(Deployable::TripMine.deployed() && !Deployable::CustomPowerup.deployed());
    let item = TagKey::new(FourCC(*b"eqip"), "halo3\\objects\\equipment\\jammer_equipment\\jammer_equipment");
    assert_eq!(
        collection_key("halo3\\", &item),
        TagKey::new(FourCC(*b"itmc"), "halo3\\multiplayer\\equipment\\jammer_equipment")
    );
}

/// Guardian's fragmentation grenade converts as Halo 2's grenade pickup
/// (powerup type 6, grenade type 0) with its world model.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_s_frag_grenade_converts_as_a_halo_2_grenade() {
    let Some(mut set) = guardian_set() else { return };
    let halo2 = crate::tests::disc_halo2_globals();
    let id = find(&set, "eqip", "frag_grenade");
    let o = convert_item(&mut set, id, "halo3\\", &halo2, ItemKind::Equipment(EquipmentKind::Grenade(0))).unwrap();
    for t in &o.tags {
        t.to_store().unwrap_or_else(|e| panic!("{} does not lay out: {e}", t.key));
    }
    let e = record(&o, b"eqip", &o.key.path);
    assert_eq!(e.at("item.obje.object_type"), Some(&Val::Enum(EQUIPMENT_TYPE)));
    assert_eq!(e.at("powerup_type"), Some(&Val::Int(i64::from(POWERUP_GRENADE))));
    assert_eq!(e.at("grenade_type"), Some(&Val::Int(0)));
    assert!(o.tags.iter().any(|t| t.key.group == FourCC(*b"mode")), "the world model is written");
    assert!(convert_item(&mut set, id, "halo3\\", &halo2, ItemKind::Weapon).is_err(), "an eqip is not a weapon");
}

/// With a sound store, Guardian's assault rifle fires Halo 3's effects:
/// it names a written `effe`, each written effect plays at least one part,
/// and every sound it names went through the store. Without one, the same
/// weapon converts and names why its sounds are missing.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_s_assault_rifle_fires_halo_3_s_effects_and_sounds() {
    let Some(mut set) = guardian_set() else { return };
    let halo2 = crate::tests::disc_halo2_globals();
    let id = find(&set, "weap", "assault_rifle");
    let mut stored: Vec<TagKey> = Vec::new();
    let mut store = |set: &mut MapSet<_>, sid: H3Id| -> std::result::Result<TagKey, String> {
        let k = h3_key(&set.main, sid, "halo3\\").map_err(|e| e.to_string())?;
        stored.push(k.clone());
        Ok(k)
    };
    let o = convert_item_with(&mut set, id, "halo3\\", &halo2, ItemKind::Weapon, Some(&mut store)).unwrap();
    assert!(!stored.is_empty(), "no sound reached the store");
    assert!(stored.iter().all(|k| k.group == FourCC(*b"snd!")), "{stored:?}");
    let effects: Vec<_> = o.tags.iter().filter(|t| t.key.group == FourCC(*b"effe")).collect();
    assert!(!effects.is_empty(), "no effect written");
    for t in &o.tags {
        t.to_store().unwrap_or_else(|e| panic!("{} does not lay out: {e}", t.key));
    }
    for t in &effects {
        let r = defs::from_built(h2(b"effe"), &t.root).unwrap();
        let Some(Val::Block(events)) = r.at("events") else { panic!("{}: no events", t.key) };
        let parts: usize = events
            .iter()
            .map(|e| match e.at("parts") {
                Some(Val::Block(p)) => p.len(),
                _ => 0,
            })
            .sum();
        assert!(parts > 0, "{}: written with no part", t.key);
    }
    let named: Vec<TagKey> = (0xfc00_0000u32..).map_while(|i| o.tags[0].refs.key(TagId(i)).cloned()).collect();
    assert!(named.iter().any(|k| k.group == FourCC(*b"effe")), "the rifle names no effect: {named:?}");
    let o = convert_item(&mut set, id, "halo3\\", &halo2, ItemKind::Weapon).unwrap();
    assert!(o.losses.iter().any(|(_, l)| l.contains("no sound store given")), "{:?}", o.losses);
}

/// The Halo 3 weapons the sandbox gains rows for (beam rifle, fuel rod,
/// sentinel beam) convert on Guardian with their world models, and the
/// Mongoose's horn converts as a unit weapon.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_s_new_rows_and_a_unit_weapon_convert() {
    let Some(mut set) = guardian_set() else { return };
    let halo2 = crate::tests::disc_halo2_globals();
    for leaf in ["beam_rifle", "flak_cannon", "sentinel_gun"] {
        let id = find(&set, "weap", leaf);
        let o = convert_item(&mut set, id, "halo3\\", &halo2, ItemKind::Weapon).unwrap_or_else(|e| panic!("{leaf}: {e}"));
        for t in &o.tags {
            t.to_store().unwrap_or_else(|e| panic!("{leaf}: {} does not lay out: {e}", t.key));
        }
        assert!(o.tags.iter().any(|t| t.key.group == FourCC(*b"mode")), "{leaf}: no world model");
    }
    let horn = find(&set, "weap", "mongoose_horn");
    let o = convert_item(&mut set, horn, "halo3\\", &halo2, ItemKind::UnitWeapon).unwrap();
    assert_eq!(o.tags[0].key.group, FourCC(*b"weap"));
    for t in &o.tags {
        t.to_store().unwrap_or_else(|e| panic!("{} does not lay out: {e}", t.key));
    }
}

#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs"]
fn disc_campaign_profiles_keep_their_own_items_and_model_references() {
    let Some(path) = crate::tests::iso_path() else { return };
    let halo2 = crate::tests::disc_halo2_globals();
    let prefix = "halo3\\";
    for (stem, profile, leaf, unit_only) in [
        ("070_waste", "gs_profile", "monitor_welder", true),
        ("110_hc", "chief_initial", "shotgun", false),
    ] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), stem).unwrap();
        let scenario = set.main.singleton(FourCc::new("scnr").unwrap()).unwrap();
        let tag = set.main.read_typed(scenario).unwrap();
        let src = crate::scenario::read(&set.main, &tag.root, set.main.tag_name(scenario).unwrap()).unwrap();
        let profiles = tag.root.block("player_starting_profile").unwrap();
        let index = profiles.iter().position(|p| p.text("name").as_deref() == Some(profile)).unwrap();
        let primary = src.profiles[index].primary.as_ref().unwrap();
        assert_eq!(primary.name(), leaf);
        let key = primary.key(prefix);
        let id = reference(&profiles[index], "primary_weapon", "weap").unwrap().unwrap();
        let held = profile_only_weapons(&src, prefix).contains(&key);
        assert_eq!(held, unit_only);
        let kind = if held { ItemKind::UnitWeapon } else { ItemKind::Weapon };
        let output = convert_item(&mut set, id, prefix, &halo2, kind).unwrap();
        assert_eq!(output.key, key);
        assert_eq!(output.tags[0].key, key);
        for item in &output.tags {
            item.to_store().unwrap_or_else(|e| panic!("{stem}: {}: {e}", item.key));
        }
        let built = record(&output, b"weap", &key.path);
        let model = built.at("item.obje.model").unwrap();
        if unit_only {
            assert!(matches!(model, Val::Ref { target: Target::Null, .. }));
            let refusal = convert_item(&mut set, id, prefix, &halo2, ItemKind::Weapon).unwrap_err();
            assert!(refusal.to_string().contains("no model (hlmt)"));
        } else {
            assert!(matches!(model, Val::Ref { target: Target::Id(_), .. }));
            assert!(output.tags.iter().any(|t| t.key.group == FourCC(*b"mode")));
        }
    }
}

// ---- the damage effect's Halo 3 fields ----------------------------------------------

/// Halo 3's flag bit 11 and bits 16 to 22 are the extension's bits 0 to 7;
/// the bits Halo 2 names are not.
#[test]
fn a_damage_effect_s_extra_flag_bits_are_the_extension_s() {
    assert_eq!(h3_damage_flags(1 << 11), 0b1);
    assert_eq!(h3_damage_flags(1 << 16 | 1 << 22), 0b1000_0010);
    assert_eq!(h3_damage_flags(1 << 14 | 1 << 1), 0, "forces_hard_ping and the headshot bit are Halo 2's");
    assert_eq!(DAMAGE_FLAGS_KEPT & DAMAGE_FLAGS_EXTENDED, 0);
}

/// Every Halo 2 `jpt!` field the damage conversion writes exists, the
/// extension's included, and a Halo 3 record writes them in Halo 3's
/// format (the `jpt!·h3` marker).
#[test]
fn the_damage_conversion_s_fields_are_in_halo_2_s_definition() {
    let d = h2(b"jpt!");
    let mut r = defs::default_record(d);
    for (h2p, _) in DAMAGE_FIELDS {
        assert!(r.at(h2p).is_some(), "Halo 2 jpt! has no {h2p}");
    }
    put(&mut r, "damage_flags", Num::Int(0x4002)).unwrap();
    put(&mut r, "h3_flags", Num::Int(0b11)).unwrap();
    put(&mut r, "h3_area_of_effect_spike_radius", Num::Float(0.15)).unwrap();
    put(&mut r, "h3_area_of_effect_spike_damage_bump", Num::Float(0.25)).unwrap();
    set(&mut r, "h3_custom_response_label", Val::text("label")).unwrap();
    let b = defs::to_built_as(d, &r, tags::repo::TagFormat::Halo3, &mut |_| None).unwrap();
    assert_eq!(b.bytes.len(), 0x114, "a Halo 3 jpt! ends before Halo 1's extension");
}

// ---- the Halo 3 weapon kinds (docs/games/h3/weapon-sim.md, slice 3) ---------------

type DiscSet = MapSet<xiso::FileSlice<std::io::BufReader<std::fs::File>>>;

/// The first of Guardian and Valhalla (riverworld) whose map holds a `weap` named `leaf`,
/// and the weapon's tag id; `None` (skipped) without a disc.
fn weapon_on_disc(leaf: &str) -> Option<(DiscSet, H3Id)> {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return None;
    };
    let found = weapon_on_maps(&path, leaf, &["guardian", "riverworld"]);
    assert!(found.is_some(), "no weap named {leaf} on Guardian or Valhalla");
    found
}

/// The first of `maps` that has a weapon named `leaf`, opened.
fn weapon_on_maps(path: &std::path::Path, leaf: &str, maps: &[&str]) -> Option<(DiscSet, H3Id)> {
    for &map in maps {
        let Ok(set) = h3_map::disc::open_set(|| std::fs::File::open(path).map(std::io::BufReader::new), map) else {
            continue;
        };
        let m = &set.main;
        let found = m
            .tags_of_group(FourCc::new("weap").unwrap())
            .into_iter()
            .find(|id| m.tag_name(*id).is_some_and(|n| n.rsplit('\\').next() == Some(leaf)));
        if let Some(id) = found {
            return Some((set, id));
        }
    }
    None
}

/// The converted weapon as the store holds it: every tag lays out, the weapon
/// and its projectiles are in Halo 3's format (`·h3`), and none of the losses
/// the extension clears is named any more.
fn convert_halo_3_weapon(set: &mut DiscSet, id: H3Id, leaf: &str) -> Object {
    let halo2 = crate::tests::disc_halo2_globals();
    let o = convert_item(set, id, "halo3\\", &halo2, ItemKind::Weapon).unwrap_or_else(|e| panic!("{leaf}: {e}"));
    for t in &o.tags {
        let stored = t.to_store().unwrap_or_else(|e| panic!("{leaf}: {} does not lay out: {e}", t.key));
        if t.key.group == FourCC(*b"weap") || t.key.group == FourCC(*b"proj") {
            assert_eq!(stored.tag.tree().unwrap().format, tags::repo::TagFormat::Halo3, "{leaf}: {} is ·h3", t.key);
        }
    }
    for (k, l) in &o.losses {
        let cleared = l.starts_with("weapon flags")
            || (l.starts_with("barrel") && l.contains("flags Halo 2 has no bit for"))
            || l.contains("look-pitch error has no Halo 2 field")
            || l.contains("trigger behaviour")
            || (l.starts_with("weapon type") && l.contains("has no Halo 2 value"))
            || (l.starts_with("trigger") && l.contains("no Halo 2 slot"))
            || l.contains("Halo 3 melee kinds")
            || l.contains("Halo 2's projectile has no such block");
        assert!(!cleared, "{leaf}: {k}: {l}");
    }
    o
}

fn blocks(r: &Record, path: &str) -> Vec<Record> {
    match r.at(path) {
        Some(Val::Block(b)) => b.clone(),
        other => panic!("{path}: {other:?}"),
    }
}

/// The Spartan laser: weapon type 7 and trigger behaviour 6 in the
/// extension (the retail bytes hold the nearest values), the drain rate,
/// flag words and per-barrel fields as the Halo 3 tag has them, and its
/// beam projectile on the instantaneous path.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_spartan_laser_carries_its_halo_3_kinds() {
    let Some((mut set, id)) = weapon_on_disc("spartan_laser") else { return };
    let src = h3_map::weapon::read_weapon(&mut set.main, id).unwrap();
    let o = convert_halo_3_weapon(&mut set, id, "spartan_laser");
    let w = record(&o, b"weap", &o.key.path);
    assert_eq!(src.weapon_type, 7, "the Halo 3 tag says the laser");
    assert_eq!(w.at("h3_weapon_type"), Some(&Val::Enum(7)));
    assert_eq!(w.at("weapon_type"), Some(&Val::Int(0)), "retail: undefined");
    assert_eq!(w.at("h3_weapon_flags"), Some(&Val::Flags(src.weapon_flags)));
    assert_eq!(w.at("h3_secondary_flags"), Some(&Val::Flags(src.weapon_secondary_flags)));
    assert_eq!(w.at("h3_melee_damage_reporting_type"), Some(&Val::Enum(src.melee_damage_reporting_type)));
    let (triggers, sidecar) = (blocks(&w, "triggers"), blocks(&w, "h3_triggers"));
    assert_eq!(sidecar.len(), src.triggers.len(), "one sidecar element per trigger");
    assert_eq!(triggers.len(), src.triggers.len());
    let beam = src.triggers.iter().position(|t| t.behavior == 6).expect("a spew-charge trigger");
    assert_eq!(sidecar[beam].at("behavior_h3"), Some(&Val::Enum(6)));
    assert_eq!(triggers[beam].at("behavior"), Some(&Val::Enum(3)), "Halo 2's charge arm runs it");
    for (i, t) in src.triggers.iter().enumerate() {
        assert_eq!(h2_float(&sidecar[i], "charged_drain_rate"), t.charged_drain_rate, "trigger {i}");
        assert_eq!(h2_float(&triggers[i], "charging_time"), t.charging_time, "trigger {i}: Halo 2's field of the same meaning");
        assert_eq!(h2_float(&triggers[i], "charged_time"), t.charged_time, "trigger {i}");
        assert_eq!(h2_float(&triggers[i], "spew_time"), t.spew_time, "trigger {i}");
        assert_eq!(triggers[i].at("overcharged_action"), Some(&Val::Enum(t.overcharged_action)), "trigger {i}");
    }
    // Retail: charging 2.5 s, charged 0, overcharged action 2 (discharge): Halo 2's state 2 discharges
    // at once and fires the second barrel, the beam.
    let t = &src.triggers[beam];
    assert!(t.charging_time > 0.0, "the laser charges");
    assert_eq!((t.charged_time, t.overcharged_action), (0.0, 2), "the charge discharges at once: {t:?}");
    assert_eq!(w.at("tracking_type"), Some(&Val::Enum(src.tracking_type)), "Halo 2's tracking field");
    let named = |r: &Record, p: &str| matches!(r.at(p), Some(Val::Ref { target: Target::Id(_), .. }));
    for (i, t) in src.triggers.iter().enumerate() {
        assert_eq!(!t.discharge_damage_effect.is_none(), named(&sidecar[i], "discharge_damage_effect"), "trigger {i}: discharge damage");
        // A damage response (`drdf`), a group Halo 2 lacks: left null, named.
        assert!(!named(&sidecar[i], "charging_continuous_damage_response"), "trigger {i}");
        if !t.charging_continuous_damage_response.is_none() {
            assert!(
                o.losses.iter().any(|(_, l)| l.starts_with("charging_continuous_damage_response") && l.contains("drdf")),
                "trigger {i}: the charging damage response is named"
            );
        }
    }
    let (barrels, h3_barrels) = (blocks(&w, "barrels"), blocks(&w, "h3_barrels"));
    assert_eq!(h3_barrels.len(), src.barrels.len());
    assert_eq!(barrels.len(), src.barrels.len());
    for (i, b) in src.barrels.iter().enumerate() {
        assert_eq!(h3_barrels[i].at("h3_barrel_flags"), Some(&Val::Flags(b.flags)), "barrel {i}: the whole flag word");
        assert_eq!(h3_barrels[i].at("h3_damage_effect_reporting_type"), Some(&Val::Enum(b.damage_effect_reporting_type)));
        assert_eq!(h2_float(&barrels[i], "heat_generated_per_round"), b.heat_generated_per_round, "barrel {i}: heat in Halo 2's field");
        assert_eq!(h2_float(&barrels[i], "age_generated_per_round"), b.age_generated_per_round, "barrel {i}: age in Halo 2's field");
    }
    // The beam is a projectile on the instantaneous path (docs/games/h3/weapon-sim.md, choice 7).
    let beam_proj = src.barrels.iter().map(|b| b.projectile).find(|p| !p.is_none()).expect("a barrel projectile");
    let p3 = h3_map::weapon::read_projectile(&mut set.main, beam_proj).unwrap();
    assert_eq!(p3.projectile_flags & (1 << 5), 1 << 5, "the beam travels instantaneously");
    let pkey = h3_key(&set.main, beam_proj, "halo3\\").unwrap();
    assert!(o.tags.iter().any(|t| t.key == pkey), "the beam projectile is converted with the weapon");
}

/// The plasma pistol: its charging trigger (retail behaviour 2, latch
/// autofire, both games' value) keeps Halo 2's value,
/// its charge times in Halo 2's fields and the drain rate in the sidecar.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_plasma_pistol_charges_in_halo_2_s_fields() {
    let Some((mut set, id)) = weapon_on_disc("plasma_pistol") else { return };
    let src = h3_map::weapon::read_weapon(&mut set.main, id).unwrap();
    let o = convert_halo_3_weapon(&mut set, id, "plasma_pistol");
    let w = record(&o, b"weap", &o.key.path);
    let (triggers, sidecar) = (blocks(&w, "triggers"), blocks(&w, "h3_triggers"));
    let charge = src.triggers.iter().position(|t| t.charging_time > 0.0).expect("a charging trigger");
    let b = src.triggers[charge].behavior;
    assert!(b <= 5, "a behaviour both games have: {b}");
    assert_eq!(sidecar[charge].at("behavior_h3"), Some(&Val::Enum(b)));
    assert_eq!(triggers[charge].at("behavior"), Some(&Val::Enum(b)), "retail keeps the behaviour");
    let t = &src.triggers[charge];
    // Retail: charging 0.8 s, charged 0 (it fires on release), drain 0.03.
    assert!(t.charging_time > 0.0, "the pistol charges: {t:?}");
    assert_eq!(h2_float(&triggers[charge], "charging_time"), t.charging_time);
    assert_eq!(h2_float(&triggers[charge], "charged_time"), t.charged_time);
    assert_eq!(h2_float(&sidecar[charge], "charged_drain_rate"), t.charged_drain_rate);
    assert_eq!(w.at("weapon_type"), Some(&Val::Int(i64::from(src.weapon_type))), "retail type keeps Halo 2's range");
    assert_eq!(w.at("h3_weapon_type"), Some(&Val::Enum(src.weapon_type)));
}

/// The missile pod: the lock-on hold, acquire and grace times in the
/// trigger sidecar, as the Halo 3 tag has them.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_missile_pod_carries_its_lock_on_times() {
    let Some((mut set, id)) = weapon_on_disc("missile_pod") else { return };
    let src = h3_map::weapon::read_weapon(&mut set.main, id).unwrap();
    let o = convert_halo_3_weapon(&mut set, id, "missile_pod");
    let w = record(&o, b"weap", &o.key.path);
    let sidecar = blocks(&w, "h3_triggers");
    assert_eq!(sidecar.len(), src.triggers.len());
    let mut locks = 0;
    for (i, t) in src.triggers.iter().enumerate() {
        assert_eq!(h2_float(&sidecar[i], "lock_on_hold_time"), t.lock_on_hold_time, "trigger {i}");
        assert_eq!(h2_float(&sidecar[i], "lock_on_acquire_time"), t.lock_on_acquire_time, "trigger {i}");
        assert_eq!(h2_float(&sidecar[i], "lock_on_grace_time"), t.lock_on_grace_time, "trigger {i}");
        // Retail: hold 3 s, acquire 0 (at once), grace 1 s.
        if t.lock_on_hold_time > 0.0 {
            locks += 1;
        }
    }
    assert!(locks > 0, "a trigger of the missile pod locks on: {:?}", src.triggers);
    // Halo 2's update aims and guides it: the tracking type in Halo 2's field (retail: 1), each
    // trigger's behaviour a value Halo 2's loop runs (retail: latch).
    assert_eq!(src.tracking_type, 1, "the missile pod tracks");
    assert_eq!(w.at("tracking_type"), Some(&Val::Enum(src.tracking_type)), "Halo 2's tracking field");
    let triggers = blocks(&w, "triggers");
    for (i, t) in src.triggers.iter().enumerate() {
        assert!(t.behavior <= 5, "trigger {i}: a behaviour both games have: {t:?}");
        assert_eq!(triggers[i].at("behavior"), Some(&Val::Enum(t.behavior)), "trigger {i}");
    }
}

/// The rocket launcher: its tracking type and trigger behaviours land in
/// Halo 2's fields, which Halo 2's update reads for its lock-on.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_rocket_launcher_tracks_by_halo_2_s_fields() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let maps = ["guardian", "riverworld", "cyberdyne", "zanzibar", "deadlock", "chill", "construct"];
    let Some((mut set, id)) = weapon_on_maps(&path, "rocket_launcher", &maps) else {
        eprintln!("skipped: no rocket_launcher on {maps:?}");
        return;
    };
    let src = h3_map::weapon::read_weapon(&mut set.main, id).unwrap();
    let o = convert_halo_3_weapon(&mut set, id, "rocket_launcher");
    let w = record(&o, b"weap", &o.key.path);
    assert_eq!(w.at("tracking_type"), Some(&Val::Enum(src.tracking_type)), "Halo 2's tracking field");
    assert_eq!(w.at("weapon_type"), Some(&Val::Int(5)), "both games' rocket launcher type");
    let triggers = blocks(&w, "triggers");
    assert_eq!(triggers.len(), src.triggers.len());
    for (i, t) in src.triggers.iter().enumerate() {
        assert!(t.behavior <= 5, "trigger {i}: a behaviour both games have: {t:?}");
        assert_eq!(triggers[i].at("behavior"), Some(&Val::Enum(t.behavior)), "trigger {i}");
    }
}

/// The grenade table on Guardian and Valhalla (riverworld): four slots in the `matg`
/// extension, the first two also in Halo 2's block, the pickups converted
/// as grenades of their slot's type and the spike and firebomb projectiles
/// carrying their blocks; counts as the Halo 3 `matg` has them.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_grenade_table_converts_on_guardian_and_riverworld() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let halo2 = crate::tests::disc_halo2_globals();
    for map in ["guardian", "riverworld"] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), map).unwrap();
        let src = h3_map::weapon::read_grenades(&mut set.main).unwrap();
        assert_eq!(src.slots.len(), 4, "{map}");
        let sheet = crate::player_globals::convert_globals(&mut set, "halo3\\", &halo2).unwrap_or_else(|e| panic!("{map}: {e}"));
        for t in &sheet.tags {
            t.to_store().unwrap_or_else(|e| panic!("{map}: {} does not lay out: {e}", t.key));
        }
        let matg = sheet.tags.iter().find(|t| t.key.group == FourCC(*b"matg")).expect("the matg sheet");
        let m = defs::from_built(h2(b"matg"), &matg.root).unwrap();
        let table = blocks(&m, "h3_grenades");
        let retail = blocks(&m, "grenades");
        assert_eq!(table.len(), 2, "{map}: the extension holds slots 2 and 3");
        assert_eq!(retail.len(), 2, "{map}: Halo 2's block holds slots 0 and 1");
        let slot_of = |k: usize| if k < 2 { &retail[k] } else { &table[k - 2] };
        let key_of = |v: Option<&Val>| match v {
            Some(Val::Ref { target: Target::Id(id), .. }) => matg.refs.key(*id).cloned(),
            _ => None,
        };
        for (k, slot) in src.slots.iter().enumerate() {
            assert_eq!(slot_of(k).at("maximum_count"), Some(&Val::Int(slot.maximum_count)), "{map} slot {k}: count");
            let eq = key_of(slot_of(k).at("equipment"))
                .unwrap_or_else(|| panic!("{map} slot {k}: pickup not converted: {:?}", sheet.losses));
            let pr = key_of(slot_of(k).at("projectile"))
                .unwrap_or_else(|| panic!("{map} slot {k}: projectile not converted: {:?}", sheet.losses));
            let e = record(&sheet, b"eqip", &eq.path);
            assert_eq!(e.at("grenade_type"), Some(&Val::Int(k as i64)), "{map} slot {k}: pickup type");
            assert_eq!(e.at("powerup_type"), Some(&Val::Int(i64::from(POWERUP_GRENADE))));
            let p = record(&sheet, b"proj", &pr.path);
            let block_bit = match k {
                2 => 0b001, // the spike grenade's brute_grenade block
                3 => 0b010, // the firebomb's fire_bomb_grenade block
                _ => 0,
            };
            let Some(Val::Flags(have)) = p.at("h3_blocks") else { panic!("{map} slot {k}: h3_blocks") };
            assert_eq!(have & block_bit, block_bit, "{map} slot {k}: the projectile's grenade block");
            if k < 2 {
                assert_eq!(retail[k].at("maximum_count"), Some(&Val::Int(slot.maximum_count)), "{map} slot {k}: Halo 2's count");
                assert_eq!(key_of(retail[k].at("projectile")), Some(pr), "{map} slot {k}: Halo 2's projectile");
                assert_eq!(key_of(retail[k].at("equipment")), Some(eq), "{map} slot {k}: Halo 2's pickup");
            }
        }
        // A throwing effect that only plays a sound is written once the
        // import gives a sound store; without one its slot stays empty, named.
        assert!(
            (0..4).any(|k| key_of(slot_of(k).at("throwing_effect")).is_some())
                || sheet.losses.iter().any(|(k, l)| &k.group.0 == b"effe" && l.contains("no part Halo 2 plays")),
            "{map}: a throwing effect converted or named: {:?}",
            sheet.losses
        );
        eprintln!("{map}: {} tags, {} losses", sheet.tags.len(), sheet.losses.len());
    }
}

/// Every shader a grenade table's render models name is among the table's
/// `materials`, the keys the import stores shaders for: the claymore's and
/// firebomb's models are reached only through the table, and a model stored
/// naming a shader nothing stores is a hole.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_grenade_table_reports_the_shaders_its_models_name() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let halo2 = crate::tests::disc_halo2_globals();
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "chill").unwrap();
    let sheet = crate::player_globals::convert_globals(&mut set, "halo3\\", &halo2).unwrap();
    let mut named = 0;
    for t in sheet.tags.iter().filter(|t| t.key.group == FourCC(*b"mode")) {
        for k in (0xfc00_0000u32..).map_while(|i| t.refs.key(TagId(i)).cloned()) {
            named += 1;
            assert!(sheet.materials.contains(&k), "{} names {k}, which the sheet's materials omit", t.key);
        }
    }
    assert!(named > 0, "no grenade model names a shader");
    for leaf in ["claymore_grenade", "firebomb_grenade"] {
        assert!(sheet.materials.iter().any(|k| k.path.contains(leaf)), "no {leaf} shader among {:?}", sheet.materials);
    }
}

/// Guardian's weapons carry their world model's graph: each `weap` whose
/// `hlmt` names a `jmad` writes it as a Halo 2 `jmad` the `hlmt` names,
/// and none names "not converted" for its graph.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_weapons_carry_their_world_graph() {
    let Some(mut set) = guardian_set() else { return };
    let halo2 = crate::tests::disc_halo2_globals();
    for leaf in ["assault_rifle", "battle_rifle", "magnum", "shotgun", "sniper_rifle", "rocket_launcher"] {
        let id = find(&set, "weap", leaf);
        let o = convert_item(&mut set, id, "halo3\\", &halo2, ItemKind::Weapon).unwrap();
        for t in &o.tags {
            t.to_store().unwrap_or_else(|e| panic!("{} does not lay out: {e}", t.key));
        }
        let graph = o.tags.iter().find(|t| t.key.group == FourCC(*b"jmad"));
        let graph = graph.unwrap_or_else(|| panic!("{leaf}: no graph written: {:?}", o.losses));
        let hlmt = o.tags.iter().find(|t| t.key.group == FourCC(*b"hlmt")).expect("an hlmt");
        let named: Vec<TagKey> = (0xfc00_0000u32..).map_while(|i| hlmt.refs.key(TagId(i)).cloned()).collect();
        assert!(named.contains(&graph.key), "{leaf}: the hlmt does not name {}: {named:?}", graph.key);
        let lost: Vec<_> = o.losses.iter().filter(|(_, w)| w.contains("graph is not converted")).collect();
        assert!(lost.is_empty(), "{leaf}: {lost:?}");
    }
}

/// The Halo 2 `foot` kinds, sound entries and effect entries take the
/// fields [`Cx::foot`] writes, and the tag builds: a sound and an effect by
/// material, with the effect's secondary.
#[test]
fn a_halo_2_foot_takes_sounds_and_effects_by_material() {
    let d = h2(b"foot");
    let kd = child(d, "effects");
    let (sd, ed) = (child(kd, "sounds"), child(kd, "effects"));
    let mut refs = Refs::new();
    let snd = TagKey::new(FourCC(*b"snd!"), "halo3\\sound\\step");
    let fx = TagKey::new(FourCC(*b"effe"), "halo3\\fx\\dust");
    let mut s = defs::default_record(sd);
    set(&mut s, "sound", Val::tag(FourCC(*b"snd!"), refs.id(&snd))).unwrap();
    set(&mut s, "material", Val::text("dirt")).unwrap();
    put(&mut s, "material_index", Num::Int(7)).unwrap();
    let mut e = defs::default_record(ed);
    set(&mut e, "effect", Val::tag(FourCC(*b"effe"), refs.id(&fx))).unwrap();
    set(&mut e, "secondary_effect", Val::tag(FourCC(*b"effe"), refs.id(&fx))).unwrap();
    set(&mut e, "material", Val::text("dirt")).unwrap();
    put(&mut e, "material_index", Num::Int(7)).unwrap();
    let mut k = defs::default_record(kd);
    set(&mut k, "sounds", Val::Block(vec![s])).unwrap();
    set(&mut k, "effects", Val::Block(vec![e])).unwrap();
    let mut r = defs::default_record(d);
    set(&mut r, "effects", Val::Block(vec![k])).unwrap();
    built(d, &r).unwrap();
}

/// A projectile's impact effects go in its `foot` at Halo 2's kind `15 + response word`, per
/// material, for the first and the potential word; a word Halo 2 has no impact arm for places
/// none, and no placed effect writes no `foot`.
#[test]
fn a_projectiles_impact_effects_fill_the_foot_kind_of_their_response_word() {
    let fx = |n: &str| TagKey::new(FourCC(*b"effe"), format!("halo3\\fx\\{n}"));
    let hit = |material: &str, index: i16, words: [i64; 2], n: &str| ImpactEffect { material: material.into(), index, words, effect: fx(n) };
    assert!(impact_foot(&[]).unwrap().is_none());
    assert!(impact_foot(&[hit("dirt", 7, [6, 6], "dust")]).unwrap().is_none());
    let (root, refs) = impact_foot(&[hit("dirt", 7, [0, 3], "dust"), hit("stone", 9, [2, 2], "spark")]).unwrap().unwrap();
    let r = defs::from_built(h2(b"foot"), &root).unwrap();
    let Some(Val::Block(kinds)) = r.at("effects") else { panic!("foot kinds") };
    assert_eq!(kinds.len(), FOOT_KINDS);
    let filled: Vec<(usize, usize)> = kinds
        .iter()
        .enumerate()
        .filter_map(|(i, k)| match k.at("effects") {
            Some(Val::Block(e)) if !e.is_empty() => Some((i, e.len())),
            _ => None,
        })
        .collect();
    assert_eq!(filled, [(15, 1), (17, 1), (18, 1)]);
    assert!(refs.key(TagId(0xfc00_0000)).is_some());
}

// ---- first person: one slot per character -----------------------------------------

/// A Halo 2 `first_person` element whose graph is the datum `n`.
fn fp_element(n: u32) -> Record {
    let ed = child(def(b"weap"), "first_person");
    let mut x = defs::default_record(ed);
    x.set("animations", Val::tag(FourCC(*b"jmad"), TagId(n))).unwrap();
    x
}

fn fp_graph(r: &Record) -> Val {
    r.at("animations").cloned().expect("a graph")
}

/// Halo 3's rifles, magnum and others name one first-person element (the
/// Spartan's): the Elite's slot (Halo 2 index 1) takes it, else Halo 2 ends
/// the Elite's first person (`weapon_model_index` past the block) and its
/// arms draw at rest.
#[test]
fn a_weapon_with_one_first_person_element_serves_the_elite_too() {
    let slots = character_slots(vec![Some(fp_element(7))]);
    assert_eq!(slots.len(), 2);
    assert_eq!(fp_graph(&slots[0]), fp_graph(&slots[1]));
}

/// Two elements stay the Spartan's, then the Elite's.
#[test]
fn a_weapon_with_both_first_person_elements_keeps_each_in_its_slot() {
    let slots = character_slots(vec![Some(fp_element(7)), Some(fp_element(8))]);
    assert_eq!(slots.len(), 2);
    assert_eq!(fp_graph(&slots[0]), fp_graph(&fp_element(7)));
    assert_eq!(fp_graph(&slots[1]), fp_graph(&fp_element(8)));
}

/// A missing element no longer shifts the other into the wrong slot.
#[test]
fn a_first_person_element_with_no_graph_does_not_shift_the_slots() {
    let slots = character_slots(vec![None, Some(fp_element(8))]);
    assert_eq!(slots.len(), 2);
    assert_eq!(fp_graph(&slots[0]), fp_graph(&fp_element(8)));
    assert_eq!(fp_graph(&slots[1]), fp_graph(&fp_element(8)));
    let slots = character_slots(vec![Some(fp_element(7)), None]);
    assert_eq!(fp_graph(&slots[1]), fp_graph(&fp_element(7)));
}

/// A vehicle's weapon names no graph at all: no first person.
#[test]
fn a_weapon_with_no_first_person_graph_has_no_slots() {
    assert!(character_slots(vec![None, None]).is_empty());
    assert!(character_slots(Vec::new()).is_empty());
}

/// Halo 2's compiled particle stems from the Halo 2 disc's `beavercreek.map`
/// (`$H2_DISC`, else `disc/halo2.iso`), for the disc tier.
fn disc_particle_shaders() -> Vec<h1_objects::particles::ParticleShader> {
    use std::io::{BufReader, Cursor};
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let disc = std::env::var_os("H2_DISC").map(std::path::PathBuf::from).unwrap_or_else(|| {
        [here.join("../../../disc/halo2.iso"), here.join("../../../../../../disc/halo2.iso")]
            .into_iter()
            .find(|p| p.exists())
            .expect("the Halo 2 disc: set H2_DISC")
    });
    let mut iso = xiso::Xiso::open(BufReader::new(std::fs::File::open(&disc).unwrap())).unwrap();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.rsplit(['/', '\\']).next().is_some_and(|f| f.eq_ignore_ascii_case("beavercreek.map")))
        .expect("beavercreek.map on the Halo 2 disc");
    let bytes = iso.read(&e).unwrap();
    let mut map = ::map::Map::from_reader(Cursor::new(bytes)).unwrap();
    let base = h1_objects::base::Base::read(&mut map).unwrap();
    h1_objects::particles::particle_shaders(&base).unwrap()
}

/// `convert_refs` given Halo 2's particle stems plans each effect's particle
/// systems: an effect that names particle systems is left with none planned
/// when given no stems ("particle systems left out"), and given the stems
/// has none left out for want of them.
#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs ($H3_ISO, $H2_DISC)"]
fn disc_convert_refs_with_particles_plans_the_particle_systems() {
    let Some(mut set) = guardian_set() else { return };
    let halo2 = crate::tests::disc_halo2_globals();
    let shaders = disc_particle_shaders();
    let effe = FourCc::new("effe").unwrap();
    let ids = set.main.tags_of_group(effe);
    let owner = TagKey::new(FourCC(*b"matg"), "halo3\\globals\\globals");
    let mut checked = 0;
    for id in ids {
        let without = convert_refs(&mut set, "halo3\\", &halo2, None, &owner, &[(effe, id)], None);
        if !without.losses.iter().any(|(_, l)| l.contains("particle systems left out")) {
            continue;
        }
        let with = convert_refs(&mut set, "halo3\\", &halo2, None, &owner, &[(effe, id)], Some(&shaders));
        assert!(
            !with.losses.iter().any(|(_, l)| l.contains("particle systems left out: no Halo 2 particle stems")),
            "{id:?}: still left out with the stems: {:?}",
            with.losses
        );
        checked += 1;
        if checked == 20 {
            break;
        }
    }
    assert!(checked > 0, "no effect on Guardian names a particle system");
}

/// With a sound store, the player globals sheet's grenade throwing effects
/// (a sound and nothing else) are written: the sounds go through the store
/// and no effect is left with "no sound store given".
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_player_globals_store_the_grenade_throwing_sounds() {
    let Some(mut set) = guardian_set() else { return };
    let halo2 = crate::tests::disc_halo2_globals();
    let mut stored: Vec<TagKey> = Vec::new();
    let mut store = |set: &mut MapSet<_>, sid: H3Id| -> std::result::Result<TagKey, String> {
        let k = h3_key(&set.main, sid, "halo3\\").map_err(|e| e.to_string())?;
        stored.push(k.clone());
        Ok(k)
    };
    let sheet = crate::player_globals::convert_globals_with(&mut set, "halo3\\", &halo2, Some(&mut store), None).unwrap();
    assert!(!stored.is_empty(), "no throwing sound reached the store");
    assert!(
        sheet.losses.iter().all(|(_, l)| !l.contains("no sound store given")),
        "a sound was left unstored: {:?}",
        sheet.losses
    );
    assert!(sheet.tags.iter().any(|t| t.key.group == FourCC(*b"effe")), "no throwing effect written");
}

/// Narrows launches the same leg twice at separate markers. Keep both
/// launches but export one solid moving model and its shader dependencies.
#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs ($H3_ISO, $H2_DISC)"]
fn disc_narrows_debris_keeps_its_body_and_rejects_unrepresentable_launches() {
    let Some(path) = crate::tests::iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "chill").unwrap();
    let halo2 = crate::tests::disc_halo2_globals();
    let group = FourCc::new("effe").unwrap();
    let owner = TagKey::new(FourCC(*b"scnr"), r"halo3\levels\multi\chill\chill");
    let mut read = |path: &str| {
        let id = set.main.find_tag(path, group).unwrap();
        convert_refs(&mut set, "halo3\\", &halo2, None, &owner, &[(group, id)], None)
    };
    let legs = read(r"objects\gear\human\industrial\sawhorse\spawn_legs");
    assert!(legs.keys[0].is_some(), "{:?}", legs.losses);
    for tag in &legs.tags {
        tag.to_store().unwrap_or_else(|e| panic!("{}: {e}", tag.key));
    }
    for group in [b"bloc", b"hlmt", b"mode", b"coll", b"phmo"] {
        assert_eq!(legs.tags.iter().filter(|t| &t.key.group.0 == group).count(), 1, "{group:?}");
    }
    let shader = crate::shader::chart_key(
        "halo3\\", r"objects\gear\human\industrial\shaders\sawhorse", crate::shader::Chart::None,
    );
    assert!(legs.materials.contains(&shader), "expected {shader}, got {:?}", legs.materials);
    let effect = legs.tags.iter().find(|t| &t.key.group.0 == b"effe").unwrap();
    let leg = legs.tags.iter().find(|t| &t.key.group.0 == b"bloc").unwrap();
    assert!(leg.key.path.ends_with(r"\garbage\sawhorse_leg"));
    let r = defs::from_built(h2(b"effe"), &effect.root).unwrap();
    let Some(Val::Block(events)) = r.at("events") else { panic!("events") };
    let Some(Val::Block(parts)) = events[0].at("parts") else { panic!("parts") };
    assert_eq!(parts.len(), 2);
    for (index, part) in parts.iter().enumerate() {
        assert_eq!(part.at("location"), Some(&Val::Int(index as i64)));
        assert_eq!(part.at("type_group"), Some(&Val::Int(u32::from_be_bytes(*b"obje").into())));
        let Some(Val::Ref { target: Target::Id(id), .. }) = part.at("reference") else { panic!("reference") };
        assert_eq!(effect.refs.key(*id), Some(&leg.key));
    }
    let physics = legs.tags.iter().find(|t| &t.key.group.0 == b"phmo").unwrap();
    let body = physics.root.fixups.iter().find_map(|f| match &f.kind {
        map::build::FixupKind::Block { count: 1, child } if f.offset == 0x38 => Some(&child.bytes),
        _ => None,
    }).expect("one rigid body");
    assert_eq!(u16::from_le_bytes(body[0x1a..0x1c].try_into().unwrap()), 2);
    // Source phmo rigid_bodies[0] + 0x5c. The root preserves its exact
    // mass. Integrating the convex pieces from density rounds by one ULP.
    let mass = 0x40c6_037f_u32;
    assert_eq!(u32::from_le_bytes(physics.root.bytes[4..8].try_into().unwrap()), mass);
    assert!(u32::from_le_bytes(body[0x3c..0x40].try_into().unwrap()).abs_diff(mass) <= 1);

    let cover = read(r"objects\equipment\instantcover\fx\destruction\garbage_spawn");
    assert!(cover.keys[0].is_some(), "{:?}", cover.losses);
    assert_eq!(cover.tags.iter().filter(|t| &t.key.group.0 == b"bloc").count(), 2);
    assert_eq!(cover.losses.iter().filter(|(_, why)| why.contains("relative_offset")).count(), 2);
    let stand = read(r"objects\vehicles\shade\fx\destruction\trans_stand_destroyed");
    assert!(stand.keys[0].is_none());
    assert!(stand.tags.is_empty());
    assert!(stand.losses.iter().any(|(_, why)| why.contains("velocity_orientation")));
}

/// Guardian's Spartan laser: its tracer (0.04 s) and firing (0.45 s)
/// effects each play a projectile that carries the beam's contrail, the
/// first-person twin of each beam left out, the beam's length 120, its
/// bitmap the stored `fx\contrails\_bitmaps\beam`, and the laser's colour the
/// palette gradient's red (docs/games/h3/notes/2026-12-11-beam-effect-scenery-evidence.md).
#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs ($H3_ISO, $H2_DISC)"]
fn disc_guardian_s_spartan_laser_beams_become_contrails_on_a_projectile() {
    let Some(mut set) = guardian_set() else { return };
    let halo2 = crate::tests::disc_halo2_globals();
    let effe = FourCc::new("effe").unwrap();
    let owner = TagKey::new(FourCC(*b"matg"), "halo3\\globals\\globals");
    for (leaf, ms) in [("firing_tracer", 40), ("firing", 450)] {
        let path = format!("objects\\weapons\\support_high\\spartan_laser\\fx\\{leaf}");
        let id = set.main.find_tag(&path, effe).unwrap();
        let c = convert_refs(&mut set, "halo3\\", &halo2, None, &owner, &[(effe, id)], None);
        assert!(c.keys[0].is_some(), "{leaf}: {:?}", c.losses);
        let carriers: Vec<&Out> = c.tags.iter().filter(|t| &t.key.group.0 == b"proj").collect();
        assert_eq!(carriers.len(), 1, "{leaf}: the third-person beam only");
        assert!(carriers[0].key.path.ends_with(&format!("_carrier_{ms}ms")), "{}", carriers[0].key);
        let conts: Vec<&Out> = c.tags.iter().filter(|t| &t.key.group.0 == b"cont").collect();
        assert_eq!(conts.len(), 1, "{leaf}");
        assert_eq!(conts[0].root.bytes.len(), 0xf0);
        let speed = f32::from_le_bytes(carriers[0].root.bytes[0x17c..0x180].try_into().unwrap());
        assert_eq!(speed, 120.0 / crate::effects::BEAM_FLIGHT, "{leaf}: a beam of length 120");
        assert!(
            conts[0].refs.key(map::TagId(0xfc00_0000)).is_some_and(|k| k.path == "halo3\\fx\\contrails\\_bitmaps\\beam"),
            "{leaf}: {:?}",
            conts[0].refs.key(map::TagId(0xfc00_0000))
        );
        assert!(c.losses.iter().any(|(_, l)| l.contains("first person only")), "{leaf}: {:?}", c.losses);
    }
}

/// A deployable reaches Halo 2's grenade pickup, where the host's equipment
/// slot takes it by the extension's kind; the custom powerup keeps its own
/// powerup type.
#[test]
fn a_deployable_is_picked_up_by_the_grenade_pickup() {
    assert_eq!(DEPLOYABLE_PICKUP, (POWERUP_GRENADE, 0, 0.0));
    assert_eq!(DEPLOYABLE_PICKUP.0, 6, "retail's grenade powerup type");
    assert_ne!(CUSTOM_POWERUP.0, POWERUP_GRENADE);
}

/// The battle rifle's projectile attaches its `fx\projectile` effect, whose
/// `cntl` part is a contrail system of 150 profiles a second living 0.15 s:
/// the converted projectile attaches one Halo 2 `cont` at the effect's
/// marker (docs/games/h3/weapons.md, "Contrails").
#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs ($H3_ISO, $H2_DISC)"]
fn disc_guardian_s_battle_rifle_projectile_attaches_its_contrail() {
    let Some(mut set) = guardian_set() else { return };
    let halo2 = crate::tests::disc_halo2_globals();
    let id = find(&set, "weap", "battle_rifle");
    let c = convert_item(&mut set, id, "halo3\\", &halo2, ItemKind::Weapon).unwrap();
    let path = "halo3\\objects\\weapons\\rifle\\battle_rifle\\fx\\projectile";
    let conts: Vec<&Out> = c.tags.iter().filter(|t| &t.key.group.0 == b"cont" && t.key.path == path).collect();
    assert_eq!(conts.len(), 1, "{:?}", c.losses);
    let rate = f32::from_le_bytes(conts[0].root.bytes[0x4..0x8].try_into().unwrap());
    assert_eq!(rate, 150.0);
    assert!(c.losses.iter().any(|(_, l)| l.starts_with("contrail drawn as a Halo 2 contrail")), "{:?}", c.losses);
}

#[test]
fn projectile_trail_scales_require_a_unique_supported_export_without_substitution() {
    let mut data = vec![0; vehicle_functions::H3_HEADER_LEN];
    data[8..12].copy_from_slice(&1f32.to_be_bytes());
    let valid = FunctionSource {
        import: "projectile_attach".into(),
        export: "attached".into(),
        data,
        ..Default::default()
    };
    assert!(check_trail_scale(&[], "").is_ok());
    assert!(check_trail_scale(&[], "attached").is_err());
    assert!(check_trail_scale(std::slice::from_ref(&valid), "attached").is_ok());
    assert!(check_trail_scale(&[valid.clone(), valid.clone()], "attached").is_err());
    for bad in [
        FunctionSource { data: vec![8], ..valid.clone() },
        FunctionSource { import: "wingtip_contrail".into(), ..valid.clone() },
        FunctionSource { flags: 0x10, ..valid.clone() },
        FunctionSource { turn_off_with: "gate".into(), ..valid.clone() },
        FunctionSource { scale_by: "multiplier".into(), ..valid },
    ] {
        assert!(check_trail_scale(&[bad], "attached").is_err());
    }
}

/// A standalone effect cannot play a cont. Its owner must carry the actual
/// references and drive them with the source function, where present.
#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs ($H3_ISO, $H2_DISC)"]
fn disc_projectile_trail_scales_and_narrows_owners() {
    use tags::effects::function::Function;

    let Some(path) = crate::tests::iso_path() else { return };
    let halo2 = crate::tests::disc_halo2_globals();
    for map in ["chill", "riverworld"] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), map).unwrap();
        let cases: &[(&str, usize, &str, &str, &str)] = if map == "chill" {
            &[
                ("hornet_bullet", 1, "root", "", ""),
                ("machinegun_turret_bullet", 1, "root", "", ""),
                ("assault_rifle_bullet", 1, "root", "", ""),
                ("battle_rifle_bullet", 1, "root", "", ""),
                ("carbine_slug", 2, "root", "", ""),
                ("sniper_bullet", 3, "root", "", ""),
                ("beam_rifle_beam", 3, "root", "", ""),
                ("needler_shard", 1, "root", "attached", "projectile_attach"),
            ]
        } else {
            &[("missile_pod_missile", 1, "exhaust", "exhaust_trail", "acceleration_range")]
        };
        for &(leaf, count, marker, scale, import) in cases {
            let id = find(&set, "proj", leaf);
            let mut cx = reference_context(&mut set, "halo3\\", &halo2, None, None);
            let key = cx.projectile(id).unwrap_or_else(|e| panic!("{leaf}: {e}"));
            let tag = cx.tags.iter().find(|t| t.key == key).unwrap();
            tag.to_store().unwrap();
            let r = defs::from_built(h2(b"proj"), &tag.root).unwrap();
            let Some(Val::Block(attachments)) = r.at("object.attachments") else { panic!("{leaf}") };
            assert_eq!(attachments.len(), count, "{leaf}: {:?}", cx.losses);
            for a in attachments {
                assert_eq!(a.at("marker"), Some(&Val::text(marker)), "{leaf}");
                assert_eq!(a.at("primary_scale"), Some(&Val::text(scale)), "{leaf}");
                let Some(Val::Ref { target: Target::Id(id), .. }) = a.at("type") else { panic!("{leaf}") };
                let trail = tag.refs.key(*id).expect("attachment key");
                assert_eq!(trail.group, FourCC(*b"cont"));
                cx.tags.iter().find(|t| &t.key == trail).expect("trail tag").to_store().unwrap();
            }
            let Some(Val::Block(functions)) = r.at("object.functions") else { panic!("{leaf}") };
            if scale.is_empty() {
                assert!(functions.is_empty(), "{leaf}");
                continue;
            }
            assert_eq!(functions.len(), 1);
            let f = &functions[0];
            assert_eq!(f.at("import_name"), Some(&Val::text(import)));
            assert_eq!(f.at("output"), Some(&Val::text(scale)));
            let Some(Val::Data(data)) = f.at("default_function") else { panic!("{leaf}") };
            let curve = Function::parse(data).unwrap();
            let samples = [0.0, 0.25, 1.0].map(|x| curve.evaluate(x, 0.0));
            if scale == "attached" {
                assert_eq!(samples, [1.0, 0.75, 0.0]);
                let effect = cx.set.main.find_tag(r"objects\weapons\pistol\needler\fx\projectile", FourCc::new("effe").unwrap()).unwrap();
                assert!(cx.effect(effect).unwrap().is_none());
                for reason in ["part cntl left out", "part ltvl left out", NO_PART] {
                    assert!(cx.losses.iter().any(|(_, why)| why.contains(reason)), "{reason}: {:?}", cx.losses);
                }
            } else {
                assert_eq!(samples, [0.0, 0.25, 1.0]);
                assert_eq!(f.at("flags"), Some(&Val::Flags(4)));
            }
        }
    }
}

/// A vehicle collection holds its one vehicle at the weight 1, under the
/// converter's `multiplayer` folder; the player response's functions are
/// Halo 2 fields.
#[test]
fn a_vehicle_collection_holds_one_vehicle_and_the_response_functions_are_fields() {
    let item = TagKey::new(FourCC(*b"vehi"), "objects\\vehicles\\c_turret_ap\\c_turret_ap");
    let out = vehicle_collection("halo3\\", &item).unwrap();
    assert_eq!(out.key, TagKey::new(FourCC(*b"vehc"), "halo3\\multiplayer\\vehicles\\c_turret_ap"));
    assert_eq!(out.refs.key(TagId(0xfc00_0000)), Some(&item), "its one entry names the turret (the first stand-in datum)");
    let jpt = def(b"jpt!");
    let responses = child(jpt, "player_responses");
    for name in RESPONSE_FUNCTIONS {
        assert!(responses.field(name).is_some(), "{name}");
    }
}

/// One `drdf` class's bytes.
fn drdf_class(set: impl FnOnce(&mut Bytes<'_>)) -> Vec<u8> {
    let g = h3_group("drdf");
    let mut b = Bytes::new(h3_child(&g.root, "classes"));
    set(&mut b);
    b.b
}

fn drdf_classes(classes: Vec<Vec<u8>>) -> Vec<Struct> {
    let g = h3_group("drdf");
    let mut mem = Mem::default();
    let mut root = Bytes::new(&g.root);
    root.block("classes", classes.len() as u32, 0x1000);
    mem.0.insert(0x1000, classes.concat());
    let s = read("drdf", &mut mem, root.b);
    s.block("classes").unwrap().to_vec()
}

/// A damage response's classes are Halo 2 player responses (flash and
/// rumble), its camera numbers fill a damage effect that has none, and what
/// Halo 2 has no field for is named.
#[test]
fn a_damage_response_becomes_player_responses_and_the_effects_camera() {
    let all = drdf_class(|b| {
        b.u32("type", 2)
            .u32("flags", 1)
            .u32("screen_flash_type", 0)
            .u32("priority", 1)
            .u32("fade_function", 2)
            .f32s("duration", &[0.5])
            .f32s("maximum_intensity", &[0.8])
            .f32s("flash_color", &[1.0, 0.2, 0.3, 0.4])
            .f32s("low_frequency_vibration_duration", &[1.5])
            .f32s("motion_blur_duration", &[0.3])
            .f32s("camera_impulse_duration", &[0.2])
            .f32s("pushback", &[0.1]);
    });
    let shielded = drdf_class(|b| {
        b.u32("type", 0).u32("screen_flash_type", 3).f32s("duration", &[1.0]).f32s("camera_impulse_duration", &[0.4]);
    });
    let empty = drdf_class(|b| {
        b.u32("type", 1);
    });
    let classes = drdf_classes(vec![all, shielded, empty]);
    let jd = h2(b"jpt!");
    let rd = child(jd, "player_responses");

    let mut r = defs::default_record(jd);
    let (out, lost) = damage_response_classes(&mut r, rd, &classes, false).unwrap();
    assert_eq!(out.len(), 2, "the empty class is no response");
    assert_eq!(out[0].at("response_type"), Some(&Val::Enum(2)));
    assert_eq!(out[0].at("type"), Some(&Val::Enum(1)), "add is lighten");
    assert_eq!(out[0].at("priority"), Some(&Val::Enum(1)));
    assert_eq!(h2_float(&out[0], "duration"), 0.5);
    assert_eq!(h2_float(&out[0], "maximum_intensity"), 0.8);
    assert_eq!(h2_floats(&out[0], "color"), vec![1.0, 0.2, 0.3, 0.4]);
    assert_eq!(h2_float(&out[0], "low_frequency_vibration_duration"), 1.5);
    assert_eq!(out[1].at("response_type"), Some(&Val::Enum(0)));
    assert_eq!(out[1].at("type"), Some(&Val::Enum(2)), "double multiply is nearest darken");
    // The All class's camera is the effect's; the shielded class's is a second set.
    assert_eq!(h2_float(&r, "duration"), 0.2);
    assert_eq!(h2_float(&r, "pushback"), 0.1);
    let lost = lost.join("\n");
    assert!(lost.contains("motion blur: Halo 2 has none"), "{lost}");
    assert!(lost.contains("ignore_on_no_damage"), "{lost}");
    assert!(lost.contains("screen flash double_multiply"), "{lost}");
    assert!(lost.contains("camera impulse and shake of the shielded class"), "{lost}");
    assert!(!lost.contains("directional flash"), "{lost}");

    // An effect with its own camera keeps it.
    let mut r = defs::default_record(jd);
    let (_, lost) = damage_response_classes(&mut r, rd, &classes, true).unwrap();
    assert_eq!(h2_float(&r, "duration"), 0.0);
    assert!(lost.iter().any(|l| l.contains("the damage effect's own are kept")), "{lost:?}");
}

/// The directional flash is carried in the `jpt!`'s Halo 3 extension:
/// `impact_bullet_slow`'s two classes (V midship `drdf`), each in its own
/// slot, the shape once; a later `all` class does not replace them; a
/// response with no flashing class carries zeros.
#[test]
fn a_damage_response_s_directional_flash_is_carried_per_slot() {
    let class = |ty: u32, colour: &[f32]| {
        drdf_class(|b| {
            b.u32("type", ty)
                .u32("directional_flash_fade_function", 3)
                .f32s("directional_flash_duration", &[0.5])
                .f32s("size", &[0.35])
                .f32s("inner_scale", &[0.4])
                .f32s("outer_scale", &[0.05])
                .f32s("directional_flash_flash_color", colour);
        })
    };
    let all = drdf_class(|b| {
        b.u32("type", 2).f32s("directional_flash_duration", &[2.0]).f32s("size", &[0.9]).f32s("directional_flash_flash_color", &[1.0, 1.0, 1.0, 1.0]);
    });
    let classes = drdf_classes(vec![class(0, &[0.5, 0.0, 0.5, 0.75]), class(1, &[0.5, 0.9, 0.0, 0.0]), all]);
    let jd = h2(b"jpt!");
    let mut r = defs::default_record(jd);
    let lost = directional_flash(&mut r, &classes).unwrap();
    assert_eq!(h2_floats(&r, "h3_directional_flash_duration"), [0.5, 0.5], "an all class does not replace a slot's own");
    assert_eq!(r.at("h3_directional_flash_fade_shielded"), Some(&Val::Enum(3)));
    assert_eq!(r.at("h3_directional_flash_fade_unshielded"), Some(&Val::Enum(3)));
    assert_eq!(h2_float(&r, "h3_directional_flash_size"), 0.35);
    assert_eq!(h2_float(&r, "h3_directional_flash_inner_scale"), 0.4);
    assert_eq!(h2_float(&r, "h3_directional_flash_outer_scale"), 0.05);
    assert_eq!(h2_floats(&r, "h3_directional_flash_shielded_color"), [0.5, 0.0, 0.5, 0.75]);
    assert_eq!(h2_floats(&r, "h3_directional_flash_unshielded_color"), [0.5, 0.9, 0.0, 0.0]);
    assert!(lost.iter().any(|l| l.contains("the first's are kept")), "{lost:?}");
    let b = defs::to_built_as(jd, &r, tags::repo::TagFormat::Halo3, &mut |_| None).unwrap();
    assert_eq!(&b.bytes[0xdc..0xe0], &0.5f32.to_le_bytes(), "the shielded duration at +0xdc");

    let mut r = defs::default_record(jd);
    let none = drdf_classes(vec![drdf_class(|b| {
        b.u32("type", 2).f32s("size", &[0.5]);
    })]);
    assert!(directional_flash(&mut r, &none).unwrap().is_empty());
    assert_eq!(h2_floats(&r, "h3_directional_flash_duration"), [0.0, 0.0], "no flashing class, no glow");
    assert_eq!(h2_float(&r, "h3_directional_flash_size"), 0.0);
}

/// An effect that names a damage response: the response's classes come
/// first, so Halo 2's pick of the first response of a hit's class takes
/// theirs, and the effect's own keep their rumble but lose their flash.
#[test]
fn a_damage_responses_classes_come_before_the_effects_own_flashless_responses() {
    let rd = child(h2(b"jpt!"), "player_responses");
    let mut own = defs::default_record(rd);
    put(&mut own, "response_type", Num::Int(1)).unwrap();
    put(&mut own, "type", Num::Int(1)).unwrap();
    put(&mut own, "duration", Num::Float(0.75)).unwrap();
    put(&mut own, "maximum_intensity", Num::Float(0.5)).unwrap();
    put(&mut own, "low_frequency_vibration_duration", Num::Float(0.1)).unwrap();
    let mut class = defs::default_record(rd);
    put(&mut class, "response_type", Num::Int(2)).unwrap();
    put(&mut class, "duration", Num::Float(0.6)).unwrap();
    let mut responses = vec![own];
    assert!(responses_with_classes(&mut responses, vec![class]).unwrap());
    assert_eq!(responses.len(), 2);
    assert_eq!(responses[0].at("response_type"), Some(&Val::Enum(2)), "the class first");
    assert_eq!(h2_float(&responses[0], "maximum_intensity"), 0.0, "Halo 3's own flash intensity");
    assert_eq!(responses[1].at("type"), Some(&Val::Enum(0)));
    assert_eq!(h2_float(&responses[1], "duration"), 0.0);
    assert_eq!(h2_float(&responses[1], "maximum_intensity"), 0.0);
    assert_eq!(h2_float(&responses[1], "low_frequency_vibration_duration"), 0.1, "the rumble stays");

    let mut quiet = vec![defs::default_record(rd)];
    assert!(!responses_with_classes(&mut quiet, Vec::new()).unwrap(), "nothing to clear");
}

/// A weapon's firing damage names a damage response: it becomes a Halo 2 damage effect of no
/// damage that holds the shot's shake, rumble and flash.
#[test]
fn a_damage_response_is_a_damage_effect_of_no_damage() {
    let all = drdf_class(|b| {
        b.u32("type", 2)
            .u32("screen_flash_type", 0)
            .f32s("duration", &[0.5])
            .f32s("maximum_intensity", &[0.8])
            .f32s("low_frequency_vibration_duration", &[1.5])
            .f32s("camera_impulse_duration", &[0.2])
            .f32s("pushback", &[0.1]);
    });
    let (r, lost) = damage_response_effect(&drdf_classes(vec![all])).unwrap();
    let Some(Val::Block(responses)) = r.at("player_responses") else { panic!("player responses") };
    assert_eq!(responses.len(), 1);
    assert_eq!(h2_float(&responses[0], "low_frequency_vibration_duration"), 1.5);
    assert_eq!(h2_float(&responses[0], "maximum_intensity"), 0.8);
    assert_eq!(h2_float(&r, "duration"), 0.2, "the camera impulse is the effect's");
    assert_eq!(h2_float(&r, "pushback"), 0.1);
    assert_eq!(h2_floats(&r, "radius"), [0.0, 0.0], "radius");
    assert_eq!(h2_float(&r, "damage_lower_bound"), 0.0, "damage_lower_bound");
    assert_eq!(h2_floats(&r, "damage_upper_bound"), [0.0, 0.0], "damage_upper_bound");
    assert!(lost.is_empty(), "{lost:?}");
}

#[test]
fn a_flash_blend_maps_to_halo_2_s_nearest_type() {
    let exact: Vec<bool> = (0..7).map(|k| flash_type(k).1).collect();
    assert_eq!(exact, vec![true, true, true, false, true, false, false]);
    assert_eq!((0..7).map(|k| flash_type(k).0).collect::<Vec<_>>(), vec![1, 2, 6, 2, 3, 1, 5]);
}

/// A pickup takes Halo 2's own tags where Halo 2 has the same thing: the
/// frag and plasma grenades their sound and detonation effect, the blue
/// powerup the camouflage's pickup sound; the red and blue powerups draw
/// Halo 2's models; the spike, firebomb and custom pickups have none.
#[test]
fn a_pickup_takes_halo_2_s_own_tags_where_halo_2_has_the_same_thing() {
    let frag = halo2_stand(EquipmentKind::Grenade(0), None);
    assert_eq!(frag.pickup_sound, Some("sound\\weapons\\frag_grenade\\frag_ammo"));
    assert_eq!(frag.detonation_effect, Some("effects\\impact\\explosion_small\\frag_grenade\\airborne_detonation"));
    let plasma = halo2_stand(EquipmentKind::Grenade(1), None);
    assert_eq!(plasma.pickup_sound, Some("sound\\weapons\\plasma_grenade\\grenade_plas_ammo"));
    assert!(plasma.detonation_effect.is_some_and(|p| p.ends_with("plasma_grenade\\equipment_detonation")));
    assert_eq!(halo2_stand(EquipmentKind::Powerup, Some(1)).pickup_sound, Some("sound\\game_sfx\\multiplayer\\pickup_invis"));
    // Halo 2's over shield has no pickup sound of its own, so Halo 3's stays.
    assert_eq!(halo2_stand(EquipmentKind::Powerup, Some(0)), Halo2Stand::default());
    for k in [
        EquipmentKind::Grenade(2),
        EquipmentKind::Grenade(3),
        EquipmentKind::Deployable(Deployable::CustomPowerup),
        EquipmentKind::Deployable(Deployable::Jammer),
    ] {
        assert_eq!(halo2_stand(k, None), Halo2Stand::default(), "{k:?}");
    }
    assert_eq!(halo2_model(Some(0)), Some("objects\\powerups\\over_shield\\over_shield"));
    assert_eq!(halo2_model(Some(1)), Some("objects\\powerups\\active_camouflage\\active_camouflage"));
    assert_eq!(halo2_model(None), None);
    assert_eq!(powerup(0), Some((2, 60.0)));
    assert_eq!(powerup(1), Some((3, 45.0)));
    assert_eq!(powerup(2), None);
}

#[test]
fn library_export_keeps_conversion_failures_and_panics_separate_from_losses() {
    assert_eq!(library_export(|| Ok(())), Ok(()));
    assert_eq!(library_export(|| Err(invalid("bad effect"))), Err("library export: bad effect".into()));
    assert_eq!(library_export(|| panic!("bad effect")), Err("library export: the conversion panicked".into()));
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_unplayable_library_effects_remain_named_losses() {
    let path = crate::tests::iso_path().expect("set H3_ISO");
    for (map, group, name, why) in [
        ("guardian", *b"effe", r"halo3\objects\weapons\pistol\needler\fx\projectile", NO_PART),
        ("construct", *b"foot", r"halo3\fx\material_effects\objects\characters\sentinel_constructor", "no sound or effect Halo 2 plays"),
    ] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), map).unwrap();
        let key = TagKey::new(FourCC(group), name);
        let library = effect_library(&mut set, "halo3\\", &[], None, None, |k| k != &key);
        assert!(library.errors.is_empty(), "{map}: {:?}", library.errors);
        assert!(library.losses.iter().any(|(k, w)| k == &key && w.contains(why)), "{map}: {:?}", library.losses);
        assert!(!library.tags.iter().any(|out| out.key == key));
    }
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_exports_standalone_lights_and_lenses_without_scenario_roots() {
    let mut set = guardian_set().expect("set H3_ISO");
    let prefix = "halo3\\";
    let mut expected = BTreeSet::new();
    for group in ["lens", "ligh"] {
        for id in set.main.tags_of_group(FourCc::new(group).unwrap()) {
            expected.insert(h3_key(&set.main, id, prefix).unwrap());
        }
    }
    assert!(expected.len() > 100);
    let first = expected.iter().find(|key| key.group == FourCC(*b"ligh")).unwrap().clone();
    expected.remove(&first);
    let converted = effect_library(&mut set, prefix, &[], None, None, |k| !expected.contains(k));
    assert!(converted.errors.is_empty(), "{:?}", converted.errors);
    let mut keys = BTreeSet::new();
    for tag in converted.tags {
        assert!(keys.insert(tag.key.clone()), "duplicate {}", tag.key);
        tag.to_store().unwrap_or_else(|e| panic!("{}: {e}", tag.key));
    }
    assert!(!keys.contains(&first), "an already exported light was converted twice");
    assert_eq!(keys, expected);
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_equipment_body_is_not_a_second_pickup() {
    let mut set = guardian_set().expect("set H3_ISO");
    let globals = crate::tests::disc_halo2_globals();
    let kind = ItemKind::Equipment(EquipmentKind::Uncharged);
    let id = find(&set, "eqip", "bubbleshield");
    let o = convert_item(&mut set, id, "halo3\\", &globals, kind).unwrap();
    let body = record(&o, b"eqip", &o.key.path);
    assert_eq!(body.at("powerup_type"), Some(&Val::Int(0)));
    assert_eq!(body.at("h3_equipment_kind"), Some(&Val::Int(0)));
    assert!(!o.tags.iter().any(|t| t.key.group == FourCC(*b"itmc")));
    let pickup = find(&set, "eqip", "bubbleshield_equipment");
    assert!(matches!(convert_item(&mut set, pickup, "halo3\\", &globals, kind), Err(Error::EquipmentRoleRequired(_))));
}

#[test]
fn control_room_beam_cannot_override_a_world_placement() {
    use crate::scenario::{Object, Placement, Source};
    let prefix = "halo3\\";
    let [beam, overloaded, standard] = control_room_gear(prefix);
    let mut src = Source::default();
    let held = campaign_unit_weapons(&src, prefix, [beam.clone()]);
    assert_eq!(held, BTreeSet::from([beam.clone()]));
    assert_ne!(overloaded, standard);
    let object = Object { group: "weap".into(), path: beam.path.strip_prefix(prefix).unwrap().into() };
    src.placements.push(Placement { object: Some(object), ..Placement::default() });
    assert!(campaign_unit_weapons(&src, prefix, [beam]).is_empty());
}

#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs"]
fn disc_control_room_gear_preserves_the_beam_and_both_laser_tags() {
    let Some(path) = crate::tests::iso_path() else { return };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "120_halo").unwrap();
    let halo2 = crate::tests::disc_halo2_globals();
    let prefix = "halo3\\";
    let scenario = set.main.singleton(FourCc::new("scnr").unwrap()).unwrap();
    let tag = set.main.read_typed(scenario).unwrap();
    let src = crate::scenario::read(&set.main, &tag.root, set.main.tag_name(scenario).unwrap()).unwrap();
    let weapons = tag.root.block("weapon_palette").unwrap();
    let gear = control_room_gear(prefix);
    let held = campaign_unit_weapons(&src, prefix, [gear[0].clone()]);
    for (key, index) in gear.into_iter().zip([17, 14, 0]) {
        let id = reference(&weapons[index], "weapon", "weap").unwrap().unwrap();
        assert_eq!(h3_key(&set.main, id, prefix).unwrap(), key);
        // The normal laser is also the johnson_swap profile primary.
        // It has a sandbox role and therefore stays on the pickup path.
        assert_eq!(held.contains(&key), index != 14);
        let unit = index == 17;
        let kind = if unit { ItemKind::UnitWeapon } else { ItemKind::Weapon };
        let output = convert_item(&mut set, id, prefix, &halo2, kind).unwrap_or_else(|e| panic!("{key}: {e}"));
        assert_eq!(output.key, key);
        for item in &output.tags {
            item.to_store().unwrap_or_else(|e| panic!("{}: {e}", item.key));
        }
        let root = record(&output, b"weap", &key.path);
        assert_eq!(blocks(&root, "barrels").len(), if unit { 1 } else { 2 });
        assert!(output.tags.iter().any(|t| t.key.group == FourCC(*b"proj")));
        let model = root.at("item.obje.model").unwrap();
        if unit {
            assert!(matches!(model, Val::Ref { target: Target::Null, .. }));
            assert!(convert_item(&mut set, id, prefix, &halo2, ItemKind::Weapon).is_err());
        } else {
            assert!(matches!(model, Val::Ref { target: Target::Id(_), .. }));
            assert_eq!(root.at("h3_weapon_type"), Some(&Val::Enum(7)));
        }
    }
}

#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs"]
fn disc_guardian_multiplayer_cover_keeps_its_spawner() {
    let mut set = guardian_set().expect("set H3_ISO");
    let materials = crate::materials::read_globals(&mut set.main).unwrap();
    let globals = crate::materials::globals(&crate::tests::disc_halo2_globals(), &materials);
    let id = find(&set, "eqip", "instantcover_equipment_mp");
    let kind = ItemKind::Equipment(EquipmentKind::Deployable(Deployable::InstantCover));
    let cover = convert_item(&mut set, id, "halo3\\", &globals, kind).unwrap();
    let body = record(&cover, b"eqip", &cover.key.path);
    assert_eq!(body.at("h3_equipment_kind"), Some(&Val::Int(8)));
    assert!(matches!(body.at("h3_spawned_object"), Some(Val::Ref { target: Target::Id(_), .. })), "{:?}", cover.losses);
    assert!(cover.tags.iter().any(|t| t.key == collection_key("halo3\\", &cover.key)));
    for tag in &cover.tags {
        tag.to_store().unwrap_or_else(|e| panic!("{}: {e}", tag.key));
    }
}
