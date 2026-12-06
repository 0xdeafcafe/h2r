//! Unit tests on invented Halo 3 tag memory, and disc tests (the disc tier)
//! that convert Guardian's rifles, magnum, fragmentation grenade, the
//! assault rifle's firing effects and sounds, the beam rifle, fuel rod,
//! sentinel beam and a vehicle's unit weapon from `$H3_ISO`.

use std::collections::BTreeMap;

use h3map::def::{GroupDef, Kind as H3Kind, StructDef as H3Def};
use h3map::tag::{TagMemory, read_root};

use super::*;

// ---- invented tag memory -------------------------------------------------------

/// Tag memory: regions at addresses, zero everywhere else.
#[derive(Default)]
struct Mem(BTreeMap<u32, Vec<u8>>);

impl TagMemory for Mem {
    fn read_addr(&mut self, addr: u32, len: usize) -> h3map::Result<Vec<u8>> {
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
    h3map::def::group(FourCc::new(code).unwrap()).unwrap_or_else(|| panic!("no Halo 3 {code} definition"))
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
    assert_eq!(le_f32(&b, "unknown_38"), 0.25);
    assert_eq!(le_f32(&b, "unknown_48"), 0.5);
    assert_eq!(le_f32(&b, "unknown_4c"), 2.0);
    assert_eq!(le_f32(&b, "unknown_50"), 2.0, "the inverse of 0.5 seconds");
    assert_eq!(le_f32(&b, "unknown_54"), 0.5, "the inverse of 2 seconds");
    assert_eq!(le_f32(&b, "unknown_70"), 0.03);
    assert_eq!(h2_float(&b, "rate_of_fire_acceleration_rate"), 1000.0, "no time is 1000 per second");
    assert_eq!(h2_float(&b, "error_acceleration_rate"), 4.0);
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

// ---- the value maps -------------------------------------------------------------

#[test]
fn halo_3_values_with_no_halo_2_counterpart_are_named() {
    assert_eq!(trigger_behavior(2), (2, None));
    assert_eq!(trigger_behavior(6).0, 0);
    assert!(trigger_behavior(7).1.is_some());
    assert_eq!(weapon_type(5), (5, None));
    assert_eq!(weapon_type(6).0, 0);
    assert!(weapon_type(7).1.is_some());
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
    put(&mut b, "unknown_74", Num::Float(0.5)).unwrap();
    assert_eq!(le_f32(&b, "unknown_74"), 0.5);
    assert!(put(&mut b, "minimum_error", Num::Int(1)).is_err(), "an integer is not a float");
    assert!(put(&mut b, "no_such_field", Num::Int(1)).is_err());
}

// ---- the disc -------------------------------------------------------------------

/// The Guardian set, or `None` (skipped) without a disc.
fn guardian_set() -> Option<MapSet<xiso::FileSlice<std::io::BufReader<std::fs::File>>>> {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return None;
    };
    Some(h3map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap())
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
/// H3_ISO=disc/halo3.iso H2_DISC=disc/halo2.iso cargo xtask test -p h3convert --disc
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
    assert_eq!(b.bytes.len(), 0xdc, "a Halo 3 jpt! ends before Halo 1's extension");
}
