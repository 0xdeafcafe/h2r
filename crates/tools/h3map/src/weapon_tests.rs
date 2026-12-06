//! Tests of the weapon readers: on invented tag memory, then on the owner's
//! disc (Guardian's weapons, projectiles and globals; the retail values of
//! `docs/rewrites/notes/2026-12-06-h3-weapons-research.md`, "Retail weapon
//! data" and "Grenades").

use crate::def;
use crate::tag::{TagMemory, read_root};
use crate::tests::image;
use crate::weapon::{Grenades, Projectile, Weapon, read_grenades, read_projectile, read_weapon};
use crate::{Error, FourCc, TagId, disc};

const BASE: u32 = 0x9000_0000;

fn fourcc(s: &str) -> FourCc {
    FourCc::new(s).unwrap()
}

struct Mem(Vec<u8>);

impl TagMemory for Mem {
    fn read_addr(&mut self, addr: u32, len: usize) -> crate::Result<Vec<u8>> {
        let bounds = || Error::Bounds { what: "test memory", offset: addr as u64, size: len as u64, limit: self.0.len() as u64 };
        let off = addr.checked_sub(BASE).ok_or_else(bounds)? as usize;
        self.0.get(off..off + len).map(<[u8]>::to_vec).ok_or_else(bounds)
    }
}

fn word(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

fn half(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_be_bytes());
}

fn float(b: &mut [u8], at: usize, v: f32) {
    word(b, at, v.to_bits());
}

/// A block field at `at`: its element count and the address of its elements.
fn block(b: &mut [u8], at: usize, count: u32, elements_at: usize) {
    word(b, at, count);
    word(b, at + 4, BASE + elements_at as u32);
}

/// A tag reference field at `at` naming the tag whose datum is `datum`.
fn tag_ref(b: &mut [u8], at: usize, datum: u32) {
    word(b, at + 12, datum);
}

fn read(mem: &mut Mem, code: &str) -> crate::Tag {
    read_root(mem, TagId::new(0, 1), BASE, def::group(fourcc(code)).unwrap()).unwrap()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

/// An invented `weap`: the root, one trigger (the laser's) and two barrels.
fn weap_memory() -> Mem {
    let (trig, barrels) = (0x500, 0x500 + 0x90);
    let mut b = vec![0u8; barrels + 2 * 0x134];
    word(&mut b, 0x1ac, 0x8000_0800);
    word(&mut b, 0x1b0, 1);
    tag_ref(&mut b, 0x26c, 0x11);
    tag_ref(&mut b, 0x27c, 0x12);
    tag_ref(&mut b, 0x2cc, 0x13);
    tag_ref(&mut b, 0x2ec, 0x14);
    tag_ref(&mut b, 0x2fc, 0x15);
    tag_ref(&mut b, 0x30c, 0x16);
    tag_ref(&mut b, 0x31c, 0x17);
    tag_ref(&mut b, 0x32c, 0x18);
    b[0x33c] = 21;
    half(&mut b, 0x406, 7);
    half(&mut b, 0x408, 1);
    block(&mut b, 0x450, 1, trig);
    block(&mut b, 0x45c, 2, barrels);
    half(&mut b, trig + 0x6, 6);
    float(&mut b, trig + 0x1c, 2.5);
    half(&mut b, trig + 0x24, 2);
    half(&mut b, trig + 0x26, 1);
    float(&mut b, trig + 0x2c, 0.4);
    tag_ref(&mut b, trig + 0x50, 0x21);
    float(&mut b, trig + 0x60, 0.03);
    tag_ref(&mut b, trig + 0x64, 0x22);
    tag_ref(&mut b, trig + 0x74, 0x23);
    float(&mut b, trig + 0x84, 3.0);
    float(&mut b, trig + 0x88, 0.25);
    float(&mut b, trig + 0x8c, 1.0);
    word(&mut b, barrels, 1 << 18);
    word(&mut b, barrels + 0x134, (1 << 15) | (1 << 18));
    let second = barrels + 0x134;
    float(&mut b, second + 0x48, 0.5);
    float(&mut b, second + 0x4c, 1.5);
    float(&mut b, second + 0x50, 2.0);
    b[second + 0x94] = 21;
    tag_ref(&mut b, second + 0x98, 0x31);
    float(&mut b, second + 0xe4, 1.0);
    float(&mut b, second + 0xe8, 0.05);
    Mem(b)
}

#[test]
fn a_weapon_reads_its_halo3_fields_from_the_retail_offsets() {
    let tag = read(&mut weap_memory(), "weap");
    let w = Weapon::from_tag(&tag).unwrap();
    assert_eq!((w.weapon_flags, w.weapon_secondary_flags), (0x8000_0800, 1));
    assert_eq!((w.weapon_type, w.tracking_type, w.melee_damage_reporting_type), (7, 1, 21));
    assert_eq!(w.combo_melee[0], (TagId(0x11), TagId(0x12)));
    assert_eq!(w.lunge_melee.0, TagId(0x13));
    assert_eq!(w.empty_melee, (TagId(0x14), TagId(0x15)));
    assert_eq!(w.clang_melee, (TagId(0x16), TagId(0x17)));
    assert_eq!(w.clang_effect, TagId(0x18));
    assert_eq!(w.triggers.len(), 1);
    let t = &w.triggers[0];
    assert_eq!((t.behavior, t.overcharged_action, t.cancelled_trigger_throw), (6, 2, 1));
    assert!(near(t.charging_time, 2.5) && near(t.spew_time, 0.4) && near(t.charged_drain_rate, 0.03));
    assert_eq!((t.charging_continuous_damage_response, t.discharge_effect, t.discharge_damage_effect), (TagId(0x21), TagId(0x22), TagId(0x23)));
    assert!(near(t.lock_on_hold_time, 3.0) && near(t.lock_on_acquire_time, 0.25) && near(t.lock_on_grace_time, 1.0));
    assert_eq!(w.barrels.len(), 2);
    assert_eq!(w.barrels[0].flags, 1 << 18);
    let b = &w.barrels[1];
    assert_eq!(b.flags, (1 << 15) | (1 << 18));
    assert!(near(b.minimum_error_look_pitch_rate, 0.5) && near(b.full_error_look_pitch_rate, 1.5) && near(b.look_pitch_error_power, 2.0));
    assert_eq!((b.damage_effect_reporting_type, b.projectile), (21, TagId(0x31)));
    assert!(near(b.heat_generated_per_round, 1.0) && near(b.age_generated_per_round, 0.05));
}

/// An invented `proj`: the root with the three Halo 3 blocks, one element each.
fn proj_memory(blocks: bool) -> Mem {
    let (brute, bomb, cone) = (0x2a0, 0x2d0, 0x2d4);
    let mut b = vec![0u8; cone + 0xc];
    word(&mut b, 0xf8, 1 << 5);
    tag_ref(&mut b, 0x158, 0x41);
    if blocks {
        block(&mut b, 0x27c, 1, brute);
        block(&mut b, 0x288, 1, bomb);
        block(&mut b, 0x294, 1, cone);
        float(&mut b, brute + 0x8, 6.0);
        float(&mut b, brute + 0xc, 0.5);
        float(&mut b, brute + 0x1c, 0.1);
        float(&mut b, brute + 0x2c, 0.9);
        float(&mut b, bomb, 1.0);
        half(&mut b, cone, 3);
        half(&mut b, cone + 2, 5);
        float(&mut b, cone + 4, 2.0);
        float(&mut b, cone + 8, 0.1309);
    }
    Mem(b)
}

#[test]
fn a_projectile_reads_its_halo3_blocks() {
    let p = Projectile::from_tag(&read(&mut proj_memory(true), "proj")).unwrap();
    assert_eq!(p.projectile_flags, 1 << 5);
    assert_eq!(p.detonation_damage, TagId(0x41));
    let g = p.brute_grenade.unwrap();
    assert!(near(g.spin_angular_velocity, 6.0) && near(g.angular_damping, 0.5));
    assert!(near(g.attach_sample_radius, 0.1) && near(g.attach_acceleration_damping, 0.9));
    assert_eq!(p.fire_bomb_projection_offset, Some(1.0));
    let c = p.conical_spread.unwrap();
    assert_eq!((c.yaw_count, c.pitch_count), (3, 5));
    assert!(near(c.distribution_exponent, 2.0) && near(c.spread, 0.1309));
}

#[test]
fn a_projectile_without_the_blocks_reads_none() {
    let p = Projectile::from_tag(&read(&mut proj_memory(false), "proj")).unwrap();
    assert_eq!((p.brute_grenade, p.fire_bomb_projection_offset, p.conical_spread), (None, None, None));
}

/// An invented `matg` with four grenade slots.
fn matg_memory() -> Mem {
    let at = 0x554;
    let mut b = vec![0u8; at + 4 * 0x44];
    block(&mut b, 0x11c, 4, at);
    for i in 0..4usize {
        let e = at + i * 0x44;
        half(&mut b, e, [2, 2, 1, 3][i]);
        tag_ref(&mut b, e + 0x4, 0x100 * (i as u32 + 1) + 1);
        tag_ref(&mut b, e + 0x24, 0x100 * (i as u32 + 1) + 2);
        tag_ref(&mut b, e + 0x34, 0x100 * (i as u32 + 1) + 3);
    }
    Mem(b)
}

#[test]
fn globals_read_four_grenade_slots_in_order() {
    let g = Grenades::from_tag(&read(&mut matg_memory(), "matg")).unwrap();
    assert_eq!(g.slots.len(), 4);
    assert_eq!(g.slots.iter().map(|s| s.maximum_count).collect::<Vec<_>>(), [2, 2, 1, 3]);
    assert_eq!(g.slots[2].throwing_effect, TagId(0x301));
    assert_eq!(g.slots[2].equipment, TagId(0x302));
    assert_eq!(g.slots[3].projectile, TagId(0x403));
}

#[test]
fn a_reader_refuses_another_group() {
    let tag = read(&mut proj_memory(false), "proj");
    assert!(matches!(Weapon::from_tag(&tag), Err(Error::Invalid(_))));
    assert!(matches!(Grenades::from_tag(&tag), Err(Error::Invalid(_))));
    let tag = read(&mut weap_memory(), "weap");
    assert!(matches!(Projectile::from_tag(&tag), Err(Error::Invalid(_))));
}

// The owner's disc.

const GUARDIAN: &str = "maps/guardian.map";

/// A typed tag's root and segments are the bytes the map holds.
fn assert_round_trips<R: std::io::Read + std::io::Seek>(m: &mut crate::H3Map<R>, id: TagId, who: &str) {
    let tag = m.read_typed(id).unwrap_or_else(|e| panic!("{who}: {e}"));
    let root_len = tag.def.root.size as usize;
    assert_eq!(tag.root_bytes().unwrap(), m.read_tag_addr(tag.addr, root_len).unwrap(), "{who}: root");
    for seg in tag.segments().unwrap() {
        assert!(m.read_tag_addr(seg.addr, seg.bytes.len()).unwrap() == seg.bytes, "{who}: segment at {:#x}", seg.addr);
    }
}

/// Every `weap` of Guardian and Valhalla (riverworld) round trips through its
/// definition and reads; the Spartan laser, plasma pistol and missile pod
/// (on Valhalla only) hold the retail numbers.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_weapons_read_the_retail_values() {
    if image().is_none() {
        return;
    }
    let mut seen = [false; 3];
    for map in [GUARDIAN, "maps/riverworld.map"] {
    let mut m = disc::open_map(image().unwrap(), map).unwrap();
    let ids = m.tags_of_group(fourcc("weap"));
    assert!(!ids.is_empty(), "{map} has weapons");
    for id in ids {
        let name = m.tag_name(id).unwrap_or_default().to_owned();
        assert_round_trips(&mut m, id, &name);
        let w = read_weapon(&mut m, id).unwrap_or_else(|e| panic!("{name}: {e}"));
        if name.ends_with("\\spartan_laser") {
            seen[0] = true;
            assert_eq!((w.weapon_type, w.tracking_type), (7, 1), "{name}");
            assert_eq!(w.triggers.len(), 1, "{name}");
            let t = &w.triggers[0];
            assert_eq!((t.behavior, t.overcharged_action), (6, 2), "{name}");
            assert!(near(t.charging_time, 2.5), "{name}: charging_time {}", t.charging_time);
            assert_eq!(w.barrels.len(), 2, "{name}");
            assert!(w.barrels[1].flags & (1 << 15) != 0 && w.barrels[1].flags & (1 << 18) != 0, "{name}");
            assert!(near(w.barrels[1].heat_generated_per_round, 1.0), "{name}");
            assert_eq!((w.weapon_flags, w.weapon_secondary_flags), (0x8000_0800, 1), "{name}");
        } else if name.ends_with("\\plasma_pistol") {
            seen[1] = true;
            assert_eq!((w.weapon_type, w.tracking_type), (3, 2), "{name}");
            assert_eq!(w.triggers[0].behavior, 2, "{name}");
            assert!(near(w.triggers[0].charging_time, 0.8) && near(w.triggers[0].charged_drain_rate, 0.03), "{name}");
        } else if name.ends_with("\\missile_pod") {
            seen[2] = true;
            let t = &w.triggers[0];
            assert!(near(t.lock_on_hold_time, 3.0) && near(t.lock_on_acquire_time, 0.0) && near(t.lock_on_grace_time, 1.0), "{name}");
        }
    }
    }
    assert_eq!(seen, [true; 3], "the laser, the plasma pistol and the missile pod are on Guardian or Valhalla");
}

/// Every `proj` of Guardian round trips and reads; the spike grenade, the
/// firebomb and the pellet fan each have their block on some projectile.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_projectiles_read_their_grenade_blocks() {
    if image().is_none() {
        return;
    }
    let mut m = disc::open_map(image().unwrap(), GUARDIAN).unwrap();
    let (mut brute, mut bomb, mut cone, mut beam) = (0, 0, 0, None);
    for id in m.tags_of_group(fourcc("proj")) {
        let name = m.tag_name(id).unwrap_or_default().to_owned();
        assert_round_trips(&mut m, id, &name);
        let p = read_projectile(&mut m, id).unwrap_or_else(|e| panic!("{name}: {e}"));
        brute += usize::from(p.brute_grenade.is_some());
        if let Some(offset) = p.fire_bomb_projection_offset {
            bomb += 1;
            assert!(near(offset, 1.0), "{name}: projection_offset {offset}");
        }
        if let Some(c) = p.conical_spread {
            cone += 1;
            assert_eq!(c.yaw_count * c.pitch_count, 15, "{name}: the pellet fan is 3 by 5");
        }
        if name.ends_with("\\spartan_laser_beam") {
            beam = Some(p.projectile_flags & (1 << 5) != 0);
        }
    }
    assert!(brute >= 1 && bomb >= 1 && cone >= 1, "brute {brute}, firebomb {bomb}, spread {cone}");
    assert_eq!(beam, Some(true), "the laser's beam is on Guardian and travels instantaneously");
}

/// Guardian's `matg` round trips and holds four grenade slots, each carrying 2.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_globals_hold_four_grenade_slots() {
    if image().is_none() {
        return;
    }
    let mut m = disc::open_map(image().unwrap(), GUARDIAN).unwrap();
    let id = m.singleton(fourcc("matg")).unwrap();
    assert_round_trips(&mut m, id, "guardian matg");
    let g = read_grenades(&mut m).unwrap();
    assert_eq!(g.slots.len(), 4);
    for (i, s) in g.slots.iter().enumerate() {
        assert_eq!(s.maximum_count, 2, "slot {i}");
        assert!(!s.equipment.is_none(), "slot {i}: equipment");
        assert!(!s.projectile.is_none(), "slot {i}: projectile");
    }
}
