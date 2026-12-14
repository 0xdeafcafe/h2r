//! Tests of the biped readers: on invented tag memory, then on the owner's
//! disc (the retail values of `docs/games/h3/notes/2026-12-06-h3-bipeds-research.md`,
//! "Retail data").

use crate::biped::{Biped, DamageInformation, Globals, ModelTarget, read_biped, read_damage_information, read_globals};
use crate::def;
use crate::tag::{TagMemory, read_root};
use crate::tests::image;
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

fn float(b: &mut [u8], at: usize, v: f32) {
    word(b, at, v.to_bits());
}

/// A block field at `at`: its element count and the address of its elements.
fn block(b: &mut [u8], at: usize, count: u32, elements_at: usize) {
    word(b, at, count);
    word(b, at + 4, BASE + elements_at as u32);
}

fn read(mem: &mut Mem, code: &str) -> crate::Tag {
    read_root(mem, TagId::new(0, 1), BASE, def::group(fourcc(code)).unwrap()).unwrap()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

/// An invented `bipd`: the root, then two pill shapes.
fn bipd_memory() -> Mem {
    let mut b = vec![0u8; 0x4e0 + 2 * 0x60];
    word(&mut b, 0x34 + 12, 0x0007_0012); // model: the datum of its tag reference
    float(&mut b, 0x194, 4.5); // stunned_movement_threshold
    float(&mut b, 0x30c, 1.25); // moving_turning_speed
    word(&mut b, 0x310, 0b101);
    float(&mut b, 0x318, 3.08);
    float(&mut b, 0x31c, 0.6);
    float(&mut b, 0x320, 0.1);
    float(&mut b, 0x324, 0.5);
    float(&mut b, 0x328, 3.8);
    float(&mut b, 0x32c, 10.0);
    float(&mut b, 0x334, 1.7);
    float(&mut b, 0x340, 0.25);
    float(&mut b, 0x370, 5.0);
    word(&mut b, 0x38c, 0x84);
    float(&mut b, 0x390, 0.725);
    float(&mut b, 0x394, 0.5);
    float(&mut b, 0x398, 0.175);
    float(&mut b, 0x39c, 125.0);
    word(&mut b, 0x3a0, 0x1234);
    block(&mut b, 0x3b8, 2, 0x4e0);
    float(&mut b, 0x3d0, 0.8727);
    float(&mut b, 0x3ec, 0.6428);
    float(&mut b, 0x404, 0.5);
    float(&mut b, 0x408, 0.25);
    float(&mut b, 0x40c, 2.0);
    float(&mut b, 0x420, 2.25);
    float(&mut b, 0x438, 0.5);
    word(&mut b, 0x43c, 1);
    Mem(b)
}

#[test]
fn a_biped_reads_its_movement_numbers_from_the_retail_offsets() {
    let mut mem = bipd_memory();
    let tag = read(&mut mem, "bipd");
    let b = Biped::from_tag(&tag).unwrap();
    assert!(near(b.moving_turning_speed, 1.25) && b.biped_flags == 0b101);
    assert!(near(b.jump_velocity, 3.08));
    assert!(near(b.maximum_soft_landing_time, 0.6) && near(b.maximum_hard_landing_time, 0.1));
    assert!(near(b.minimum_soft_landing_velocity, 0.5) && near(b.minimum_hard_landing_velocity, 3.8));
    assert!(near(b.maximum_hard_landing_velocity, 10.0) && b.death_hard_landing_velocity == 0.0);
    assert!(near(b.stun_duration, 1.7) && near(b.crouch_transition_time, 0.25) && near(b.crouch_transition_velocity, 5.0));
    assert!(near(b.stunned_movement_threshold, 4.5));
    assert_eq!(b.biped_flags_2, 0x84);
    assert!(near(b.height_standing, 0.725) && near(b.height_crouching, 0.5) && near(b.radius, 0.175) && near(b.mass, 125.0));
    assert_eq!(b.living_global_material_name, 0x1234);
    assert!(near(b.maximum_slope_angle, 0.8727) && near(b.cosine_maximum_slope_angle, 0.6428));
    assert!(near(b.airborne_reaction_time_scale, 0.5) && near(b.ground_adhesion_velocity_scale, 0.25) && near(b.gravity_scale, 2.0));
    assert!(near(b.maximum_velocity, 2.25) && near(b.crouch_velocity_modifier, 0.5) && b.flying_flags == 1);
    assert_eq!(b.pill_shapes, 2);
    assert_eq!(b.model, TagId(0x0007_0012));
}

#[test]
fn a_reader_refuses_another_group() {
    let mut mem = bipd_memory();
    let tag = read(&mut mem, "bipd");
    assert!(matches!(DamageInformation::from_tag(&tag), Err(Error::Invalid(_))));
    assert!(matches!(Globals::from_tag(&tag), Err(Error::Invalid(_))));
}

#[test]
fn damage_information_reads_vitality_stun_recharge_and_sections() {
    let mut b = vec![0u8; 0x188 + 0x100 + 0x44];
    block(&mut b, 0x88, 1, 0x188);
    let e = 0x188;
    float(&mut b, e + 0x28, 45.0);
    float(&mut b, e + 0x2c, 1.0);
    float(&mut b, e + 0x30, 10.0);
    float(&mut b, e + 0x34, 5.0);
    float(&mut b, e + 0x38, 0.5);
    float(&mut b, e + 0x7c, 70.0);
    float(&mut b, e + 0x84, 2.0);
    float(&mut b, e + 0x88, 5.0);
    float(&mut b, e + 0x8c, 2.0);
    float(&mut b, e + 0x90, 0.25);
    float(&mut b, e + 0xe0, 0.5);
    float(&mut b, e + 0xe4, 0.2);
    word(&mut b, e + 0x4, 0x55);
    word(&mut b, e + 0x80, 0x66);
    block(&mut b, e + 0xc4, 1, 0x288);
    word(&mut b, 0x288, 0x77);
    float(&mut b, 0x288 + 0x8, 1.0);
    float(&mut b, 0x288 + 0x30, 3.0);
    let tag = read(&mut Mem(b), "hlmt");
    let d = DamageInformation::from_tag(&tag).unwrap().unwrap();
    assert!(near(d.maximum_vitality, 45.0) && near(d.maximum_shield_vitality, 70.0));
    assert!(near(d.minimum_stun_damage, 1.0) && near(d.stun_time, 10.0) && near(d.recharge_time, 5.0) && near(d.recharge_fraction, 0.5));
    assert!(near(d.shield_minimum_stun_damage, 2.0) && near(d.shield_stun_time, 5.0) && near(d.shield_recharge_time, 2.0));
    assert!(near(d.shield_damaged_threshold, 0.25));
    assert!(near(d.shield_recharge_velocity, 0.5) && near(d.health_recharge_velocity, 0.2));
    assert_eq!((d.indirect_material, d.shield_material), (0x55, 0x66), "the indirect and shield material names");
    assert_eq!(d.sections.len(), 1);
    assert_eq!(d.sections[0].name, 0x77);
    assert!(near(d.sections[0].vitality_percentage, 1.0) && near(d.sections[0].stun_time, 3.0));
}

#[test]
fn a_model_s_targets_are_read_in_order() {
    let mut b = vec![0u8; 0x188 + 2 * 0x20];
    block(&mut b, 0x94, 2, 0x188);
    let e = 0x188;
    word(&mut b, e, 0x31);
    float(&mut b, e + 0x4, 0.35);
    float(&mut b, e + 0x8, 0.5);
    b[e + 0xc..e + 0xe].copy_from_slice(&1i16.to_be_bytes());
    b[e + 0xe..e + 0x10].copy_from_slice(&(-1i16).to_be_bytes());
    float(&mut b, e + 0x10, 2.0);
    word(&mut b, e + 0x18, 0b110);
    float(&mut b, e + 0x1c, 15.0);
    word(&mut b, e + 0x20, 0x32);
    let tag = read(&mut Mem(b), "hlmt");
    let t = ModelTarget::from_tag(&tag).unwrap();
    assert_eq!(t.len(), 2);
    assert_eq!((t[0].marker, t[0].damage_section_index, t[0].variant_index, t[0].lock_on_flags), (0x31, 1, -1, 0b110));
    assert!(near(t[0].size, 0.35) && near(t[0].cone_angle, 0.5) && near(t[0].targeting_relevance, 2.0) && near(t[0].lock_on_distance, 15.0));
    assert_eq!(t[1].marker, 0x32);
    let none = read(&mut Mem(vec![0u8; 0x188]), "hlmt");
    assert!(ModelTarget::from_tag(&none).unwrap().is_empty());
}

#[test]
fn a_model_without_damage_information_reads_none() {
    let tag = read(&mut Mem(vec![0u8; 0x188]), "hlmt");
    assert_eq!(DamageInformation::from_tag(&tag).unwrap(), None);
}

/// An invented `matg`: the root, then one element each of the player
/// information, player control and falling damage blocks, and a damage table
/// of one group with one armour modifier.
fn matg_memory() -> Mem {
    let (pi, pc, fd, dt, dg, am) = (0x554, 0x614, 0x69c, 0x714, 0x720, 0x730);
    let mut b = vec![0u8; 0x738];
    block(&mut b, 0x158, 1, pi);
    block(&mut b, 0x104, 1, pc);
    block(&mut b, 0x170, 1, fd);
    block(&mut b, 0xd4, 1, dt);
    float(&mut b, pi + 0x4, 2.25);
    float(&mut b, pi + 0x8, 2.0);
    float(&mut b, pi + 0xc, 2.0);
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
    Mem(b)
}

#[test]
fn globals_read_the_player_blocks() {
    let mut mem = matg_memory();
    let tag = read(&mut mem, "matg");
    let g = Globals::from_tag(&tag).unwrap();
    let p = &g.player_information;
    assert!(near(p.run_forward, 2.25) && near(p.run_backward, 2.0) && near(p.run_sideways, 2.0));
    assert!(near(p.run_acceleration, 9.6) && near(p.airborne_acceleration, 1.05));
    assert!(near(p.stun_movement_penalty, 0.8) && near(p.stun_turning_penalty, 0.7) && near(p.stun_jumping_penalty, 1.0));
    assert!(near(p.minimum_stun_time, 0.5) && near(p.maximum_stun_time, 3.0));
    assert_eq!(p.first_person_idle_time, (12.5, 37.0));
    assert_eq!(p.first_person_skip_fraction, 0.625);
    let c = &g.player_control;
    assert!(near(c.seconds_to_start, 4.0) && near(c.seconds_to_full_speed, 0.8));
    assert!(near(c.decay_rate, 2.0) && near(c.full_speed_multiplier, 1.0));
    let f = &g.falling_damage;
    assert_eq!(f.harmful_falling_distance, (6.0, 10.0));
    assert!(near(f.maximum_falling_distance, 14.0) && near(f.maximum_falling_velocity, 9.479));
    assert!(near(f.damage_velocity_bounds.0, 6.205) && near(f.damage_velocity_bounds.1, 8.011));
    assert_eq!(f.jumping_damage, TagId(0x0001_0002));
    assert_eq!(g.damage_tables.len(), 1);
    assert_eq!(g.damage_tables[0][0].name, 0x41);
    assert_eq!(g.damage_tables[0][0].armor_modifiers, [(0x42, 0.75)]);
}

#[test]
fn globals_need_the_player_blocks() {
    let tag = read(&mut Mem(vec![0u8; 0x554]), "matg");
    assert!(matches!(Globals::from_tag(&tag), Err(Error::Invalid(_))));
}

// The owner's disc.

const MP_MAPS: [&str; 11] =
    ["chill", "construct", "cyberdyne", "deadlock", "guardian", "isolation", "riverworld", "salvation", "shrine", "snowbound", "zanzibar"];

const SPARTAN: &str = "mp_masterchief\\mp_masterchief";
const ELITE: &str = "mp_elite\\mp_elite";

fn check_biped(b: &Biped, who: &str) {
    let ok = |name: &str, got: f32, want: f32| assert!((got - want).abs() < 1e-3, "{who}: {name} {got} != {want}");
    ok("jump_velocity", b.jump_velocity, 3.08);
    ok("maximum_soft_landing_time", b.maximum_soft_landing_time, 0.6);
    ok("maximum_hard_landing_time", b.maximum_hard_landing_time, 0.1);
    ok("minimum_soft_landing_velocity", b.minimum_soft_landing_velocity, 0.5);
    ok("minimum_hard_landing_velocity", b.minimum_hard_landing_velocity, 3.8);
    ok("maximum_hard_landing_velocity", b.maximum_hard_landing_velocity, 10.0);
    ok("death_hard_landing_velocity", b.death_hard_landing_velocity, 0.0);
    ok("stun_duration", b.stun_duration, 1.7);
    ok("standing_camera_height", b.standing_camera_height, 0.62);
    ok("crouching_camera_height", b.crouching_camera_height, 0.45);
    ok("camera_vertical_movement_scale", b.camera_vertical_movement_scale, 0.5);
    ok("crouch_transition_velocity", b.crouch_transition_velocity, 5.0);
    ok("height_standing", b.height_standing, 0.725);
    ok("height_crouching", b.height_crouching, 0.5);
    ok("radius", b.radius, 0.175);
    ok("mass", b.mass, 125.0);
    ok("maximum_slope_angle", b.maximum_slope_angle, 50f32.to_radians());
    ok("airborne_reaction_time_scale", b.airborne_reaction_time_scale, 0.0);
    ok("ground_adhesion_velocity_scale", b.ground_adhesion_velocity_scale, 0.0);
    ok("gravity_scale", b.gravity_scale, 0.0);
    assert_eq!(b.pill_shapes, 2, "{who}: pill_shapes");
}

fn check_damage(d: &DamageInformation, who: &str) {
    let ok = |name: &str, got: f32, want: f32| assert!((got - want).abs() < 1e-3, "{who}: {name} {got} != {want}");
    ok("maximum_vitality", d.maximum_vitality, 45.0);
    ok("maximum_shield_vitality", d.maximum_shield_vitality, 70.0);
    ok("recharge_time", d.recharge_time, 5.0);
    ok("shield_recharge_time", d.shield_recharge_time, 2.0);
    ok("health_recharge_velocity", d.health_recharge_velocity, 0.2);
    ok("shield_recharge_velocity", d.shield_recharge_velocity, 0.5);
    ok("stun_time", d.stun_time, 10.0);
    ok("shield_stun_time", d.shield_stun_time, 5.0);
}

fn check_globals(g: &Globals, who: &str) {
    let ok = |name: &str, got: f32, want: f32| assert!((got - want).abs() < 1e-3, "{who}: {name} {got} != {want}");
    let p = &g.player_information;
    ok("stun_movement_penalty", p.stun_movement_penalty, 0.8);
    ok("stun_turning_penalty", p.stun_turning_penalty, 0.8);
    ok("stun_jumping_penalty", p.stun_jumping_penalty, 1.0);
    ok("run_forward", p.run_forward, 2.25);
    ok("run_backward", p.run_backward, 2.0);
    ok("run_sideways", p.run_sideways, 2.0);
    ok("run_acceleration", p.run_acceleration, 9.6);
    ok("airborne_acceleration", p.airborne_acceleration, 1.05);
    let c = &g.player_control;
    ok("seconds_to_start", c.seconds_to_start, 4.0);
    ok("seconds_to_full_speed", c.seconds_to_full_speed, 0.8);
    ok("decay_rate", c.decay_rate, 2.0);
    ok("full_speed_multiplier", c.full_speed_multiplier, 1.0);
    let f = &g.falling_damage;
    ok("harmful from", f.harmful_falling_distance.0, 6.0);
    ok("harmful to", f.harmful_falling_distance.1, 10.0);
    ok("maximum_falling_distance", f.maximum_falling_distance, 14.0);
    ok("velocity from", f.damage_velocity_bounds.0, 6.205);
    ok("velocity to", f.damage_velocity_bounds.1, 8.011);
    ok("maximum_falling_velocity", f.maximum_falling_velocity, 9.479);
    assert_eq!(g.damage_tables.len(), 2, "{who}: damage tables");
    for t in &g.damage_tables {
        assert_eq!(t.len(), 21, "{who}: damage groups");
    }
}

/// The Spartan and the Elite of every multiplayer map: each `bipd` round
/// trips through its definition and holds the retail numbers, and so does the
/// damage information of the `hlmt` it names. The values are the same on every
/// map because each map is checked against the same ones.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_spartan_and_elite_bipeds_read_the_retail_values_on_every_multiplayer_map() {
    if image().is_none() {
        return;
    }
    for map in MP_MAPS {
        let mut m = disc::open_map(image().unwrap(), &format!("maps/{map}.map")).unwrap();
        for suffix in [SPARTAN, ELITE] {
            let id = m
                .tags_of_group(fourcc("bipd"))
                .into_iter()
                .find(|id| m.tag_name(*id).is_some_and(|n| n.ends_with(suffix)))
                .unwrap_or_else(|| panic!("{map}: no bipd {suffix}"));
            let who = format!("{map} {suffix}");
            let tag = m.read_typed(id).unwrap_or_else(|e| panic!("{who}: {e}"));
            let root_len = tag.def.root.size as usize;
            assert_eq!(tag.root_bytes().unwrap(), m.read_tag_addr(tag.addr, root_len).unwrap(), "{who}: root");
            for seg in tag.segments().unwrap() {
                assert!(m.read_tag_addr(seg.addr, seg.bytes.len()).unwrap() == seg.bytes, "{who}: segment at {:#x}", seg.addr);
            }
            let b = read_biped(&mut m, id).unwrap();
            check_biped(&b, &who);
            let d = read_damage_information(&mut m, b.model).unwrap().unwrap_or_else(|| panic!("{who}: no damage information"));
            check_damage(&d, &who);
        }
    }
}

/// The `matg` of every multiplayer map: the player blocks hold the retail
/// values and the tag round trips.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_globals_read_the_retail_player_blocks_on_every_multiplayer_map() {
    if image().is_none() {
        return;
    }
    for map in MP_MAPS {
        let mut m = disc::open_map(image().unwrap(), &format!("maps/{map}.map")).unwrap();
        let id = m.singleton(fourcc("matg")).unwrap();
        let tag = m.read_typed(id).unwrap_or_else(|e| panic!("{map}: {e}"));
        let root_len = tag.def.root.size as usize;
        assert_eq!(tag.root_bytes().unwrap(), m.read_tag_addr(tag.addr, root_len).unwrap(), "{map}: root");
        for seg in tag.segments().unwrap() {
            assert!(m.read_tag_addr(seg.addr, seg.bytes.len()).unwrap() == seg.bytes, "{map}: segment at {:#x}", seg.addr);
        }
        check_globals(&read_globals(&mut m).unwrap(), map);
    }
}
