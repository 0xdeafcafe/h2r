//! The formulas against hand-worked values, the tag readers over synthetic
//! bytes, and the seam end to end.

use sim_objects::damage_steps::{DamageSteps, Phase, Scales, Strike, Tick, Vitals};
use sim_objects::movement::{Claim, Kind, MovementModel};
use sim_tags::formats::TagFormat;
use sim_tags::{Fault, TagBytes, TagLoc};

use super::apply::{BODY_FLOOR, amount, apply, draw};
use super::numbers::{Effect, Group, Info, Table, flag, h3_effect_flag};
use super::update::update;
use super::install_table;
use crate::seam::register_damage_in;

/// The retail multiplayer biped's numbers: 45 body, 70 shield, 5 s shield
/// stun, 10 s body stun, recharge velocities 0.5 and 0.2.
fn info() -> Info {
    Info {
        maximum_vitality: 45.0,
        minimum_stun_damage: 10.0,
        stun_time: 10.0,
        recharge_fraction: 1.0,
        maximum_shield_vitality: 70.0,
        shield_minimum_stun_damage: 5.0,
        shield_stun_time: 5.0,
        shield_recharge_velocity: 0.5,
        health_recharge_velocity: 0.2,
        shield_material: 100,
        indirect_material: 200,
        flags: 0,
        h3_flags: 0,
    }
}

fn strike(amount: f32) -> Strike {
    Strike {
        damage: 0,
        info: 0,
        amount,
        hits_shield: true,
        hits_body: true,
        cannot_die: false,
        body_armour: u32::MAX,
        ticks: 30.0,
        scales: Scales::default(),
    }
}

fn full() -> Vitals {
    Vitals { body: 1.0, shield: 1.0, body_stun: 0, shield_stun: 0 }
}

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-4, "{a} is not {b}");
}

#[test]
fn the_amount_blends_the_bounds_by_the_scale_then_adds_and_multiplies() {
    let e = Effect { lower_bound: 4.0, upper_bound: [8.0, 8.0], ..Effect::default() };
    // (0.5 * 8 + 0.5 * 4 + 1) * 2.
    assert_eq!(amount(&e, 0.5, 0.9, 1.0, 2.0), 14.0);
    // Bounds that differ pick by the draw: 8 + 0.25 * 4 = 9, at full scale.
    let e = Effect { lower_bound: 4.0, upper_bound: [8.0, 12.0], ..Effect::default() };
    assert_eq!(amount(&e, 1.0, 0.25, 0.0, 1.0), 9.0);
    assert_eq!(amount(&e, 0.0, 0.25, 0.0, 1.0), 4.0);
}

#[test]
fn the_draw_is_the_streams_next_word_and_its_high_half_over_65536() {
    // 1 * 0x19660d + 0x3c6ef35f = 1015568748; its high half is 15496.
    assert_eq!(draw(1), (1_015_568_748, 15496.0 / 65536.0));
}

#[test]
fn a_hit_the_shield_stops_leaves_the_body_and_stuns_the_shield() {
    let r = apply(&info(), &Effect::default(), &Table::default(), &strike(35.0), full());
    assert_eq!(r.vitals, Vitals { body: 1.0, shield: 0.5, body_stun: 0, shield_stun: 150 });
    assert_eq!((r.shield_removed, r.body_removed), (0.5, 0.0));
    assert!(!r.shield_depleted && !r.killed);
}

#[test]
fn a_hit_under_the_minimum_stun_damage_does_not_stun() {
    let r = apply(&info(), &Effect::default(), &Table::default(), &strike(3.0), full());
    close(r.vitals.shield, 1.0 - 3.0 / 70.0);
    assert_eq!(r.vitals.shield_stun, 0);
    // The EMP stuns whatever its amount.
    let emp = Effect { side_effect: 3, ..Effect::default() };
    let r = apply(&info(), &emp, &Table::default(), &strike(1.0), full());
    assert_eq!(r.vitals.shield_stun, 150);
}

#[test]
fn what_the_shield_does_not_stop_goes_to_the_body() {
    // Half a shield is 35 points; of 62.5, 27.5 reach the body.
    let v = Vitals { shield: 0.5, ..full() };
    let r = apply(&info(), &Effect::default(), &Table::default(), &strike(62.5), v);
    close(r.vitals.body, 1.0 - 27.5 / 45.0);
    assert_eq!(r.vitals.shield, 0.0);
    assert!(r.shield_depleted && !r.killed);
    close(r.shield_removed, 0.5);
    close(r.body_removed, 27.5 / 45.0);
    // Both stun: the shield for emptying, the body for 27.5 over 10.
    assert_eq!((r.vitals.shield_stun, r.vitals.body_stun), (150, 300));
}

#[test]
fn a_body_with_nothing_left_is_killed_and_a_body_that_cannot_die_keeps_a_floor() {
    let none = Vitals { shield: 0.0, ..full() };
    let r = apply(&info(), &Effect::default(), &Table::default(), &strike(50.0), none);
    assert_eq!((r.vitals.body, r.killed, r.shield_depleted), (0.0, true, false));
    assert_eq!(r.body_removed, 1.0);

    let r = apply(&info(), &Effect::default(), &Table::default(), &Strike { cannot_die: true, ..strike(50.0) }, none);
    assert_eq!((r.vitals.body, r.killed), (BODY_FLOOR, false));
}

#[test]
fn damage_resistance_divides_the_hit_unless_the_effect_ignores_it() {
    let s = Strike { scales: Scales { resistance: 2.0, ..Scales::default() }, ..strike(35.0) };
    let r = apply(&info(), &Effect::default(), &Table::default(), &s, full());
    assert_eq!(r.vitals.shield, 0.75);
    let ignores = Effect { h3_flags: h3_effect_flag::IGNORES_DAMAGE_RESISTANCE, ..Effect::default() };
    let r = apply(&info(), &ignores, &Table::default(), &s, full());
    assert_eq!(r.vitals.shield, 0.5);
}

#[test]
fn the_difficulty_scales_the_maxima_the_fractions_are_of() {
    let s = Strike { scales: Scales { shield: 2.0, body: 2.0, ..Scales::default() }, ..strike(35.0) };
    // The shield's maximum is 140: 35 is a quarter.
    let r = apply(&info(), &Effect::default(), &Table::default(), &s, full());
    assert_eq!(r.vitals.shield, 0.75);
    // With no shield the body's is 90: 35 is 35 / 90.
    let r = apply(&info(), &Effect::default(), &Table::default(), &s, Vitals { shield: 0.0, ..full() });
    close(r.vitals.body, 1.0 - 35.0 / 90.0);
}

#[test]
fn the_damage_table_multiplies_the_groups_modifiers_for_the_armour() {
    let table = Table {
        armours: vec![100, 101],
        groups: vec![Group { name: 10, modifiers: vec![0.5, 1.5] }, Group { name: 11, modifiers: vec![2.0, 3.0] }],
    };
    assert_eq!(table.modifier(10, 11, 100), 1.0);
    assert_eq!(table.modifier(10, 11, 101), 4.5);
    // A group or an armour the table lacks counts as one.
    assert_eq!(table.modifier(12, 11, 101), 3.0);
    assert_eq!(table.modifier(10, 11, 102), 1.0);
    assert_eq!(Table::default().modifier(10, 11, 100), 1.0);

    // The shield's material is the information's: half the damage lands.
    let e = Effect { general: 10, specific: 12, ..Effect::default() };
    let r = apply(&info(), &e, &table, &strike(35.0), full());
    assert_eq!(r.vitals.shield, 0.75);
    // The body's is the information's indirect material unless the strike names one.
    let none = Vitals { shield: 0.0, ..full() };
    let both = Effect { general: 10, specific: 11, ..Effect::default() };
    let r = apply(&Info { indirect_material: 101, ..info() }, &both, &table, &strike(9.0), none);
    close(r.vitals.body, 1.0 - 9.0 * 4.5 / 45.0);
    let r = apply(&info(), &both, &table, &Strike { body_armour: 101, ..strike(9.0) }, none);
    close(r.vitals.body, 1.0 - 9.0 * 4.5 / 45.0);
}

#[test]
fn the_effects_flags_and_the_strikes_gates_pick_what_takes_the_hit() {
    // Only hurts shields: the overflow past the shield is lost.
    let e = Effect { flags: flag::ONLY_HURTS_SHIELDS, ..Effect::default() };
    let r = apply(&info(), &e, &Table::default(), &strike(98.0), full());
    assert_eq!((r.vitals.body, r.vitals.shield, r.shield_depleted), (1.0, 0.0, true));
    // Skips shields: the body takes all of it.
    let e = Effect { flags: flag::SKIPS_SHIELDS, ..Effect::default() };
    let r = apply(&info(), &e, &Table::default(), &strike(35.0), full());
    close(r.vitals.body, 1.0 - 35.0 / 45.0);
    assert_eq!(r.vitals.shield, 1.0);
    // The strike's own gates, for a hit the instance said the shield or the body skips.
    let r = apply(&info(), &Effect::default(), &Table::default(), &Strike { hits_shield: false, ..strike(35.0) }, full());
    assert_eq!(r.vitals.shield, 1.0);
    let r = apply(&info(), &Effect::default(), &Table::default(), &Strike { hits_body: false, ..strike(98.0) }, full());
    assert_eq!(r.vitals.body, 1.0);
}

fn tick() -> Tick {
    Tick { info: 0, dt: 1.0 / 30.0, scales: Scales::default(), stun_holds: false }
}

#[test]
fn a_stunned_shield_counts_down_and_holds_when_the_timers_hold() {
    let v = Vitals { shield: 0.5, shield_stun: 3, ..full() };
    let r = update(&info(), &tick(), v);
    assert_eq!((r.shield, r.vitals.shield_stun, r.vitals.shield), (Phase::Stunned, 2, 0.5));
    let r = update(&info(), &Tick { stun_holds: true, ..tick() }, v);
    assert_eq!((r.shield, r.vitals.shield_stun), (Phase::Stunned, 3));
}

#[test]
fn the_shield_recharges_by_velocity_traits_and_difficulty_and_stops_at_one() {
    let v = Vitals { shield: 0.5, ..full() };
    let r = update(&info(), &tick(), v);
    assert_eq!(r.shield, Phase::Charging);
    close(r.vitals.shield, 0.5 + 0.5 / 30.0);
    // The rate trait doubles it and the difficulty halves it again.
    let scales = Scales { recharge_rate: 2.0, recharge: 0.5, ..Scales::default() };
    let r = update(&info(), &Tick { scales, ..tick() }, v);
    close(r.vitals.shield, 0.5 + 0.5 / 30.0);
    let scales = Scales { recharge_rate: 2.0, ..Scales::default() };
    close(update(&info(), &Tick { scales, ..tick() }, v).vitals.shield, 0.5 + 1.0 / 30.0);
    // Nearly full: it reaches one and is done; at one, or above, there is nothing to do.
    let r = update(&info(), &tick(), Vitals { shield: 0.99, ..full() });
    assert_eq!((r.shield, r.vitals.shield), (Phase::Done, 1.0));
    assert_eq!(update(&info(), &tick(), full()).shield, Phase::Idle);
    let over = update(&info(), &tick(), Vitals { shield: 1.5, ..full() });
    assert_eq!((over.shield, over.vitals.shield), (Phase::Idle, 1.5));
}

#[test]
fn the_body_regenerates_to_the_recharge_fraction_after_its_stun() {
    let v = Vitals { body: 0.5, ..full() };
    let r = update(&info(), &tick(), v);
    assert_eq!(r.body, Phase::Charging);
    close(r.vitals.body, 0.5 + 0.2 / 30.0);
    // The ceiling is the fraction: 0.6 here.
    let i = Info { recharge_fraction: 0.6, ..info() };
    let r = update(&i, &tick(), Vitals { body: 0.598, ..full() });
    assert_eq!((r.body, r.vitals.body), (Phase::Done, 0.6));
    assert_eq!(update(&i, &tick(), Vitals { body: 0.7, ..full() }).body, Phase::Idle);
    // A stun counts down first and leaves the body alone.
    let r = update(&info(), &tick(), Vitals { body: 0.5, body_stun: 4, ..full() });
    assert_eq!((r.body, r.vitals.body_stun, r.vitals.body), (Phase::Stunned, 3, 0.5));
    // No maximum, nothing to regenerate.
    assert_eq!(update(&Info { maximum_vitality: 0.0, ..info() }, &tick(), v).body, Phase::Idle);
    let bare = Info { maximum_shield_vitality: 0.0, ..info() };
    assert_eq!(update(&bare, &tick(), Vitals { shield: 0.5, ..full() }).shield, Phase::Idle);
}

/// Tag bytes at a base address, in Halo 3's format.
struct Mem {
    bytes: Vec<u8>,
}

impl Mem {
    const BASE: u32 = 0x1000;
    const INFO: u32 = 0x1000;
    const JPT: u32 = 0x1400;

    fn new() -> Mem {
        Mem { bytes: vec![0; 0x1000] }
    }

    fn at(&mut self, address: u32, offset: usize) -> &mut [u8] {
        let i = (address - Mem::BASE) as usize + offset;
        &mut self.bytes[i..i + 4]
    }

    fn f32(&mut self, address: u32, offset: usize, v: f32) {
        self.at(address, offset).copy_from_slice(&v.to_le_bytes());
    }

    fn u32(&mut self, address: u32, offset: usize, v: u32) {
        self.at(address, offset).copy_from_slice(&v.to_le_bytes());
    }

    /// The retail biped's information at [`Mem::INFO`] and a `jpt!` with a
    /// 35 point bound, a general and a specific damage and the extension's
    /// flags at [`Mem::JPT`].
    fn retail() -> Mem {
        let mut m = Mem::new();
        let numbers = [(0x28, 45.0), (0x2c, 10.0), (0x30, 10.0), (0x38, 1.0), (0x8c, 70.0), (0x94, 5.0), (0x98, 5.0), (0xd0, 0.5), (0xd4, 0.2)];
        for (offset, v) in numbers {
            m.f32(Mem::INFO, offset, v);
        }
        m.u32(Mem::INFO, 0x90, 100);
        m.u32(Mem::INFO, 0x4, 200);
        m.u32(Mem::INFO, 0x0, 3);
        for (offset, v) in [(0x1c, 35.0), (0x20, 35.0), (0x24, 35.0), (0x34, 0.4), (0x38, 0.8)] {
            m.f32(Mem::JPT, offset, v);
        }
        m.u32(Mem::JPT, 0x14, flag::ONLY_HURTS_SHIELDS);
        m.u32(Mem::JPT, 0x50, 10);
        m.u32(Mem::JPT, 0x54, 11);
        m.u32(Mem::JPT, 0xcc, h3_effect_flag::IGNORES_DAMAGE_RESISTANCE);
        m.bytes[(Mem::JPT - Mem::BASE) as usize + 0x10] = 3;
        m
    }
}

impl TagBytes for Mem {
    fn tag_count(&self) -> u32 {
        0
    }
    fn locate(&self, _: u16) -> Result<Option<TagLoc>, Fault> {
        Ok(None)
    }
    fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), Fault> {
        let end = at as usize + buf.len();
        if at < Mem::BASE || end > Mem::BASE as usize + self.bytes.len() {
            return Err(Fault::Read { at, len: buf.len() as u32 });
        }
        buf.copy_from_slice(&self.bytes[(at - Mem::BASE) as usize..end - Mem::BASE as usize]);
        Ok(())
    }
    fn format_at(&self, _: u32) -> TagFormat {
        TagFormat::Halo3
    }
}

#[test]
fn the_information_and_the_effect_read_from_the_tags_bytes() {
    let m = Mem::retail();
    assert_eq!(Info::read(&m, Mem::INFO).unwrap(), Info { flags: 3, ..info() });
    let e = Effect::read(&m, Mem::JPT).unwrap();
    assert_eq!((e.side_effect, e.flags, e.h3_flags), (3, flag::ONLY_HURTS_SHIELDS, h3_effect_flag::IGNORES_DAMAGE_RESISTANCE));
    assert_eq!((e.lower_bound, e.upper_bound, e.stun, e.maximum_stun), (35.0, [35.0, 35.0], 0.4, 0.8));
    assert_eq!((e.general, e.specific), (10, 11));
    assert!(e.emp() && e.only_hurts_shields() && !e.skips_shields() && e.ignores_damage_resistance());
    assert!(Info::read(&m, 0x9000).is_err());
}

#[test]
fn the_registered_step_claims_halo_3_bipeds_and_runs_a_hit_from_the_tags() {
    let mut steps = DamageSteps::default();
    let m = MovementModel::Halo3;
    assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo3), Claim::NoStep);
    register_damage_in(&mut steps);
    assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo3), Claim::Has);
    assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo2), Claim::Lacks);
    assert_eq!(steps.claim(m, Kind::Vehicle, TagFormat::Halo3), Claim::NotServed);
    assert_eq!(steps.claim(MovementModel::Halo2, Kind::Biped, TagFormat::Halo3), Claim::NoStep);

    // The retail `jpt!` above only hurts shields, ignores resistance and is
    // an EMP; 35 points are half the shield.
    let step = steps.for_model(m).unwrap();
    let tags = Mem::retail();
    let hit = Strike { damage: Mem::JPT, info: Mem::INFO, ..strike(35.0) };
    let r = step.apply(&tags, &hit, full()).unwrap();
    assert_eq!(r.vitals.shield, 0.5);
    assert_eq!(r.vitals.shield_stun, 150);

    // The damage table the globals install modifies it: general 10 halves
    // it against the shield's material, 100.
    install_table(Table { armours: vec![100], groups: vec![Group { name: 10, modifiers: vec![0.5] }] });
    let r = step.apply(&tags, &hit, full()).unwrap();
    install_table(Table::default());
    assert_eq!(r.vitals.shield, 0.75);

    // A recharge reads the information and runs the tick.
    let r = step.recharge(&tags, &Tick { info: Mem::INFO, ..tick() }, Vitals { shield: 0.5, ..full() }).unwrap();
    close(r.vitals.shield, 0.5 + 0.5 / 30.0);

    // Bytes that are not there are a named gap, not a panic.
    assert!(step.apply(&tags, &Strike { damage: 0x9000, ..hit }, full()).is_err());
    assert!(step.recharge(&tags, &Tick { info: 0x9000, ..tick() }, full()).is_err());
}
