//! The formulas against hand-worked values, the tag readers over synthetic
//! bytes, and the seam end to end. Every expected number is worked from the
//! XEX's operations (the addresses in `apply.rs` and `update.rs`), not from
//! the code under test.

use std::sync::Mutex;

use sim_objects::damage_steps::{AmountIn, DamageSteps, Phase, Scales, Section, Strike, Tick, TraitBlock, Vitals};
use sim_objects::movement::{Claim, Kind, MovementModel};
use sim_tags::formats::TagFormat;
use sim_tags::{Fault, TagBytes, TagLoc};

use super::apply::{BODY_FLOOR, amount, apply};
use super::numbers::{Effect, Group, Info, Material, Table, flag, h3_effect_flag, h3_flag, info_flag};
use super::update::{section_decay, update};
use super::{install_table, reset_table, table, table_in};
use crate::seam::register_damage_in;

/// The process-wide installed table is shared by the tests that use it.
static GLOBAL: Mutex<()> = Mutex::new(());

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
        indirect_material: 100,
        flags: 0,
        h3_flags: 0,
    }
}

fn strike(amount: f32) -> Strike {
    Strike {
        damage: 0,
        info: 0,
        h3_flags: 0,
        amount,
        hits_shield: true,
        hits_body: true,
        cannot_die: false,
        pass_through: false,
        shield_locked: false,
        invulnerable: false,
        shield_down: false,
        no_kill: false,
        material: -1,
        no_table: false,
        alt_table: false,
        section: None,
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

fn none() -> Table {
    Table::default()
}

/// A table of one material (`100`, armour names 50 and 51) and two damage
/// groups, `10` and `11`, sorted as the tool writes them.
fn table_of() -> Table {
    Table {
        materials: vec![Material { name: 100, general: 50, specific: 51 }],
        elements: vec![
            vec![
                Group { name: 10, modifiers: vec![(50, 0.5), (51, 1.5)] },
                Group { name: 11, modifiers: vec![(50, 2.0), (51, 3.0)] },
            ],
            vec![Group { name: 10, modifiers: vec![(50, 10.0)] }],
        ],
    }
}

fn amount_in(share: f32, multiplier: f32, bump: bool, seed: u32) -> AmountIn {
    AmountIn { damage: 0, share, multiplier, bump, seed }
}

#[test]
fn the_amount_blends_the_bounds_by_the_share_then_bumps_and_multiplies() {
    // Equal upper bounds: no draw, and the seed is not touched.
    // value 8; held = 0.5 * 8 = 4; blended = fma(1 - 0.5, 4, 4) = 6; 6 * 2.
    let e = Effect { lower_bound: 4.0, upper_bound: [8.0, 8.0], spike_bump: 1.0, ..Effect::default() };
    let r = amount(&e, &amount_in(0.5, 2.0, false, 7));
    assert_eq!((r.amount, r.seed), (12.0, 7));
    // The spike byte adds the bump before the multiplier: (6 + 1) * 2.
    assert_eq!(amount(&e, &amount_in(0.5, 2.0, true, 7)).amount, 14.0);
    // Share 0 is the lower bound whatever the upper is.
    assert_eq!(amount(&e, &amount_in(0.0, 1.0, false, 7)).amount, 4.0);
}

#[test]
fn bounds_that_differ_draw_from_the_stream_and_advance_it() {
    // 1 * 0x19660d + 0x3c6ef35f = 1015568748; its high half is 15496, scaled
    // by 0x37800080 (2^-16 (1 + 2^-16)) to 0.2364538; the value is
    // fma(0.2364538, 12 - 8, 8) = 8.945815; at full share the lower bound
    // has no weight.
    let e = Effect { lower_bound: 4.0, upper_bound: [8.0, 12.0], ..Effect::default() };
    let r = amount(&e, &amount_in(1.0, 1.0, false, 1));
    assert_eq!(r.seed, 1_015_568_748);
    close(r.amount, 8.945_815);
    // A NaN bound is not equal to itself, so it draws too.
    let nan = Effect { upper_bound: [f32::NAN, 1.0], ..e };
    assert_eq!(amount(&nan, &amount_in(1.0, 1.0, false, 1)).seed, 1_015_568_748);
}

#[test]
fn a_hit_the_shield_stops_leaves_the_body_alone_and_stuns_the_shield() {
    // 35 of a 70 point shield: points 35, removed 35 / 70; the shield takes
    // all of it, so nothing is left; 35 > 5, so int(30 * 5 + 0.5) = 150.
    let r = apply(&info(), &Effect::default(), &none(), &strike(35.0), full());
    close(r.vitals.shield, 0.5);
    assert_eq!((r.vitals.body, r.vitals.body_stun, r.vitals.shield_stun), (1.0, 0, 150));
    close(r.shield_removed, 0.5);
    assert_eq!((r.body_hit, r.body_removed, r.remaining), (0.0, 0.0, 0.0));
    assert!(!r.shield_depleted && !r.killed && !r.shield_lock);
}

#[test]
fn a_stopping_shield_passes_the_amount_on_only_for_a_pass_through_record() {
    // Byte `+0x69` set: the shield does not take its share off the
    // remainder, so the body takes all 35 (35 / 45) and stuns 30 * 10 + 0.5.
    let s = Strike { pass_through: true, ..strike(35.0) };
    let r = apply(&info(), &Effect::default(), &none(), &s, full());
    close(r.vitals.shield, 0.5);
    close(r.vitals.body, 1.0 - 35.0 / 45.0);
    close(r.body_hit, 35.0 / 45.0);
    assert_eq!((r.vitals.body_stun, r.remaining), (300, 0.0));
}

#[test]
fn a_hit_under_the_minimum_stun_damage_does_not_stun_unless_it_is_an_emp_pass() {
    let r = apply(&info(), &Effect::default(), &none(), &strike(3.0), full());
    close(r.vitals.shield, 1.0 - 3.0 / 70.0);
    assert_eq!(r.vitals.shield_stun, 0);
    // The EMP stuns only when the record passes through (`0x82339ab8`'s
    // neighbour, the third arm of the stun test).
    let emp = Effect { side_effect: 3, ..Effect::default() };
    assert_eq!(apply(&info(), &emp, &none(), &strike(1.0), full()).vitals.shield_stun, 0);
    let pass = Strike { pass_through: true, ..strike(1.0) };
    assert_eq!(apply(&info(), &emp, &none(), &pass, full()).vitals.shield_stun, 150);
}

#[test]
fn a_depleted_shield_hands_its_overflow_to_the_body_and_the_stun_is_not_stacked() {
    // Half a shield is 35 points; of 62.5, the overflow is
    // fma(1/1, 0.392857 * 70, 0) = 27.5 for the body.
    let v = Vitals { shield: 0.5, ..full() };
    let r = apply(&info(), &Effect::default(), &none(), &strike(62.5), v);
    assert_eq!(r.vitals.shield, 0.0);
    close(r.shield_removed, 62.5 / 70.0);
    close(r.vitals.body, 1.0 - 27.5 / 45.0);
    close(r.body_hit, 27.5 / 45.0);
    assert_eq!((r.vitals.shield_stun, r.vitals.body_stun), (150, 300));
    assert!(r.shield_depleted && !r.killed);
    // The stun of `0x7fff` is permanent.
    let v = Vitals { shield_stun: 0x7fff, ..v };
    assert_eq!(apply(&info(), &Effect::default(), &none(), &strike(62.5), v).vitals.shield_stun, 0x7fff);
    // A shield already down (flag bit 3) is not a new depletion; one whose
    // information makes the depletion permanent locks the recharge.
    assert!(!apply(&info(), &Effect::default(), &none(), &Strike { shield_down: true, ..strike(62.5) }, v).shield_depleted);
    let permanent = info().with_h3_flags(h3_flag::SHIELD_DEPLETION_IS_PERMANENT);
    assert!(apply(&permanent, &Effect::default(), &none(), &strike(62.5), v).shield_lock);
}

#[test]
fn an_empty_shield_is_depleted_again_and_stuns_for_what_it_could_not_take() {
    // `0x82339ab8`'s surroundings: with the shield at zero nothing is taken,
    // the whole 50 is the body's, and the stun test's second arm (shield
    // zero, remainder above 0.0001) stuns it.
    let v = Vitals { shield: 0.0, ..full() };
    let r = apply(&info(), &Effect::default(), &none(), &strike(50.0), v);
    assert_eq!((r.vitals.shield, r.vitals.shield_stun, r.shield_depleted), (0.0, 150, true));
    // The body: 50 / 45 is more than it has. The body is not clamped, it is
    // killed (45 * body <= 0).
    close(r.vitals.body, 1.0 - 50.0 / 45.0);
    assert!(r.killed);
    assert_eq!(r.vitals.body_stun, 300);
}

#[test]
fn a_body_that_cannot_die_stops_at_the_floor_and_lives() {
    let v = Vitals { shield: 0.0, ..full() };
    let r = apply(&info(), &Effect::default(), &none(), &Strike { cannot_die: true, ..strike(50.0) }, v);
    assert_eq!((r.vitals.body, r.killed), (BODY_FLOOR, false));
    // The definition's own flag does the same, and a body above the floor is
    // left as it is.
    let flagged = Info { flags: info_flag::CANNOT_DIE_FROM_DAMAGE, ..info() };
    let r = apply(&flagged, &Effect::default(), &none(), &strike(50.0), v);
    assert_eq!((r.vitals.body, r.killed), (BODY_FLOOR, false));
    close(apply(&flagged, &Effect::default(), &none(), &strike(9.0), v).vitals.body, 1.0 - 9.0 / 45.0);
    // The kill check can be skipped (the record's bit 15).
    let skip = Strike { no_kill: true, ..strike(50.0) };
    assert!(!apply(&info(), &Effect::default(), &none(), &skip, v).killed);
}

#[test]
fn the_resistance_trait_divides_by_its_band_unless_the_effect_ignores_it() {
    let with = |r: f32| Strike { scales: Scales { resistance: Some(r), ..Scales::default() }, ..strike(35.0) };
    // k = 1 / 2: 17.5 of 70.
    close(apply(&info(), &Effect::default(), &none(), &with(2.0), full()).vitals.shield, 0.75);
    // At or above 1000 nothing lands; at or under 0.0001 the trait is not read.
    assert_eq!(apply(&info(), &Effect::default(), &none(), &with(1000.0), full()).vitals.shield, 1.0);
    close(apply(&info(), &Effect::default(), &none(), &with(0.0001), full()).vitals.shield, 0.5);
    let ignores = Effect { h3_flags: h3_effect_flag::IGNORES_DAMAGE_RESISTANCE, ..Effect::default() };
    close(apply(&info(), &ignores, &none(), &with(2.0), full()).vitals.shield, 0.5);
    // The body takes the same factor: 20 of 45 over 2.
    let none_left = Vitals { shield: 0.0, ..full() };
    let s = Strike { hits_shield: false, ..with(2.0) };
    close(apply(&info(), &Effect::default(), &none(), &Strike { amount: 20.0, ..s }, none_left).vitals.body, 1.0 - 10.0 / 45.0);
}

#[test]
fn the_difficulty_scales_the_maxima_unless_the_damage_is_falling() {
    let scaled = Scales { shield: 2.0, body: 2.0, ..Scales::default() };
    let s = Strike { scales: scaled, ..strike(35.0) };
    // The shield's maximum is 140: 35 is a quarter.
    close(apply(&info(), &Effect::default(), &none(), &s, full()).vitals.shield, 0.75);
    // Falling is not scaled: half of 70.
    let falling = Effect { category: 1, ..Effect::default() };
    close(apply(&info(), &falling, &none(), &s, full()).vitals.shield, 0.5);
    // The body's maximum is 90.
    let s = Strike { hits_shield: false, ..s };
    close(apply(&info(), &Effect::default(), &none(), &s, full()).vitals.body, 1.0 - 35.0 / 90.0);
}

#[test]
fn the_table_is_the_product_of_the_armours_found_under_the_damage_names_found() {
    let t = table_of();
    // 10: 0.5 then 1.5 (0.75); 11: 2.0 then 3.0 (4.5 in all).
    assert_eq!(t.modifier(false, [10, 11], [50, 51]), 4.5);
    assert_eq!(t.modifier(false, [10, 12], [50, 51]), 0.75);
    assert_eq!(t.modifier(false, [10, 11], [50, 99]), 1.0);
    assert_eq!(t.modifier(false, [12, 13], [50, 51]), 1.0);
    // The second element is the variant's.
    assert_eq!(t.modifier(true, [10, 11], [50, 51]), 10.0);
    assert_eq!(none().modifier(false, [10, 11], [50, 51]), 1.0);
    assert_eq!(t.material(0), Some(&Material { name: 100, general: 50, specific: 51 }));
    assert_eq!((t.material(1), t.material(-1)), (None, None));
    assert_eq!(t.material_named(100), t.material(0));
}

#[test]
fn the_search_is_retails_halving_over_sorted_names() {
    // Seven groups, each found, and the names between them not.
    let names = [3u32, 5, 8, 13, 21, 34, 55];
    let t = Table {
        materials: vec![],
        elements: vec![names.iter().map(|&n| Group { name: n, modifiers: vec![(7, n as f32)] }).collect()],
    };
    for n in names {
        assert_eq!(t.modifier(false, [n, 1000], [7, 7]), n as f32 * n as f32, "{n}");
    }
    for n in [0, 4, 9, 20, 56] {
        assert_eq!(t.modifier(false, [n, n], [7, 7]), 1.0, "{n}");
    }
}

#[test]
fn the_shield_and_body_read_their_materials_from_the_table() {
    let t = table_of();
    // The shield's material is the information's (100): general 10 and
    // specific 12 give 0.5 * 1.5 = 0.75, so 26.25 of 70 land.
    let e = Effect { general: 10, specific: 12, ..Effect::default() };
    close(apply(&info(), &e, &t, &strike(35.0), full()).vitals.shield, 1.0 - 26.25 / 70.0);
    // The body's is the record's material (the index), else the
    // information's indirect one: 9 * 4.5 = 40.5 of 45.
    let both = Effect { general: 10, specific: 11, ..Effect::default() };
    let none_left = Vitals { shield: 0.0, ..full() };
    let s = Strike { hits_shield: false, ..strike(9.0) };
    close(apply(&info(), &both, &t, &s, none_left).vitals.body, 1.0 - 40.5 / 45.0);
    close(apply(&info(), &both, &t, &Strike { material: 0, ..s }, none_left).vitals.body, 1.0 - 40.5 / 45.0);
    // An index outside the block, or a record that skips the table, has no
    // modifier.
    close(apply(&info(), &both, &t, &Strike { material: 5, ..s }, none_left).vitals.body, 1.0 - 9.0 / 45.0);
    close(apply(&info(), &both, &t, &Strike { no_table: true, ..s }, none_left).vitals.body, 1.0 - 9.0 / 45.0);
    // The variant's element.
    close(apply(&info(), &e, &t, &Strike { alt_table: true, ..strike(3.5) }, full()).vitals.shield, 1.0 - 3.5 * 10.0 / 70.0);
}

#[test]
fn the_effects_flags_and_the_strikes_gates_pick_what_takes_the_hit() {
    // Only hurts shields: 98 against 70 leaves 28, which nobody takes.
    let e = Effect { flags: flag::ONLY_HURTS_SHIELDS, ..Effect::default() };
    let r = apply(&info(), &e, &none(), &strike(98.0), full());
    assert_eq!((r.vitals.body, r.vitals.shield, r.shield_depleted), (1.0, 0.0, true));
    close(r.remaining, 28.0);
    // Skips shields: the body takes all of it.
    let e = Effect { flags: flag::SKIPS_SHIELDS, ..Effect::default() };
    let r = apply(&info(), &e, &none(), &strike(35.0), full());
    close(r.vitals.body, 1.0 - 35.0 / 45.0);
    assert_eq!(r.vitals.shield, 1.0);
    // The strike's own gates.
    let r = apply(&info(), &Effect::default(), &none(), &Strike { hits_shield: false, ..strike(35.0) }, full());
    assert_eq!(r.vitals.shield, 1.0);
    let r = apply(&info(), &Effect::default(), &none(), &Strike { hits_body: false, ..strike(98.0) }, full());
    assert_eq!(r.vitals.body, 1.0);
    // A definition with no shield has nothing for the shield step.
    let bare = Info { maximum_shield_vitality: 0.0, ..info() };
    let r = apply(&bare, &Effect::default(), &none(), &strike(9.0), full());
    assert_eq!(r.vitals.shield, 1.0);
}

#[test]
fn the_objects_flags_the_matchs_rule_and_the_definitions_flag_cut_the_hit() {
    // Flag bit 5: the shield is not touched and the body is left nothing.
    let r = apply(&info(), &Effect::default(), &none(), &Strike { shield_locked: true, ..strike(98.0) }, full());
    assert_eq!((r.vitals.shield, r.vitals.body, r.remaining), (1.0, 1.0, 0.0));
    // Flag bit 8: the shield passes it all, and the body takes none of it.
    let v = Vitals { shield: 0.5, ..full() };
    let r = apply(&info(), &Effect::default(), &none(), &Strike { invulnerable: true, ..strike(98.0) }, v);
    assert_eq!((r.vitals.shield, r.vitals.body, r.body_hit), (0.5, 1.0, 0.0));
    // A match rule that spares the object (resistance applies).
    let none_left = Vitals { shield: 0.0, ..full() };
    let immune = Strike { hits_shield: false, scales: Scales { immune: true, ..Scales::default() }, ..strike(30.0) };
    assert_eq!(apply(&info(), &Effect::default(), &none(), &immune, none_left).vitals.body, 1.0);
    // Only damaged by explosives: a `detonates_explosives` effect hurts.
    let sturdy = Info { flags: info_flag::ONLY_DAMAGED_BY_EXPLOSIVES, ..info() };
    let s = Strike { hits_shield: false, ..strike(9.0) };
    assert_eq!(apply(&sturdy, &Effect::default(), &none(), &s, none_left).vitals.body, 1.0);
    let blast = Effect { flags: flag::DETONATES_EXPLOSIVES, ..Effect::default() };
    close(apply(&sturdy, &blast, &none(), &s, none_left).vitals.body, 1.0 - 9.0 / 45.0);
}

#[test]
fn a_section_that_absorbs_body_damage_takes_the_hit_and_the_body_loses_nothing() {
    let none_left = Vitals { shield: 0.0, ..full() };
    let section = Section { vitality: 0.5, absorbs_body_damage: true };
    let s = Strike { hits_shield: false, section: Some(section), ..strike(9.0) };
    let r = apply(&info(), &Effect::default(), &none(), &s, none_left);
    // What was asked is reported, what was lost is not, and the amount
    // is whole: 9 - 0.
    close(r.body_hit, 9.0 / 45.0);
    assert_eq!((r.body_removed, r.vitals.body, r.remaining), (0.0, 1.0, 9.0));
    let open = Section { absorbs_body_damage: false, ..section };
    let r = apply(&info(), &Effect::default(), &none(), &Strike { section: Some(open), ..s }, none_left);
    close(r.body_removed, 9.0 / 45.0);
}

#[test]
fn the_body_stuns_by_the_blocks_time_when_the_player_has_a_block() {
    let block = TraitBlock {
        recharge_fraction: 1.0,
        body_stun_time: 2.0,
        shield_stun_time: 1.0,
        health_recharge_velocity: 0.0,
        shield_recharge_velocity: 0.0,
    };
    let scales = Scales { block: Some(block), recharge_rate: Some(2.0), ..Scales::default() };
    let none_left = Vitals { shield: 0.0, ..full() };
    // Body: int(30 * 2 + 0.5) = 60. Shield (empty, so stunned for the
    // remainder): 1 s over the recharge trait 2 is 0.5 s: int(15.5) = 15.
    let r = apply(&info(), &Effect::default(), &none(), &Strike { scales, ..strike(20.0) }, none_left);
    assert_eq!((r.vitals.body_stun, r.vitals.shield_stun), (60, 15));
}

fn tick() -> Tick {
    Tick {
        info: 0,
        h3_flags: 0,
        dt: 1.0 / 30.0,
        ticks: 30.0,
        scales: Scales::default(),
        stun_holds: false,
        dead: false,
        locked: false,
        overshield: false,
        charging: false,
        body_charging: false,
        hold_charge: false,
        mode2: false,
    }
}

#[test]
fn a_stunned_shield_counts_down_unless_the_timers_hold_or_it_is_permanent() {
    let v = Vitals { shield: 0.5, shield_stun: 3, ..full() };
    let r = update(&info(), &Tick { charging: true, ..tick() }, v);
    assert_eq!((r.shield, r.vitals.shield_stun, r.vitals.shield, r.charging), (Phase::Stunned, 2, 0.5, false));
    let r = update(&info(), &Tick { stun_holds: true, ..tick() }, v);
    assert_eq!((r.shield, r.vitals.shield_stun), (Phase::Stunned, 3));
    let r = update(&info(), &tick(), Vitals { shield_stun: 0x7fff, ..v });
    assert_eq!(r.vitals.shield_stun, 0x7fff);
}

#[test]
fn the_shield_recharges_by_velocity_traits_and_difficulty_up_to_its_ceiling() {
    // 0.5 * 1 * (1 / 30) a tick, with the recharge effect started.
    let v = Vitals { shield: 0.5, ..full() };
    let r = update(&info(), &tick(), v);
    assert_eq!((r.shield, r.charging, r.recharge_effect), (Phase::Charging, true, true));
    close(r.vitals.shield, 0.5 + 0.5 / 30.0);
    // A recharge already under way does not start its effect again.
    assert!(!update(&info(), &Tick { charging: true, ..tick() }, v).recharge_effect);
    // The rate trait doubles it and the difficulty halves that again.
    let scales = Scales { recharge_rate: Some(2.0), recharge: 0.5, ..Scales::default() };
    close(update(&info(), &Tick { scales, ..tick() }, v).vitals.shield, 0.5 + 0.5 / 30.0);
    let scales = Scales { recharge_rate: Some(2.0), ..Scales::default() };
    close(update(&info(), &Tick { scales, ..tick() }, v).vitals.shield, 0.5 + 1.0 / 30.0);
    // The player's block replaces the definition's velocity.
    let block = TraitBlock {
        recharge_fraction: 1.0,
        body_stun_time: 0.0,
        shield_stun_time: 0.0,
        health_recharge_velocity: 0.0,
        shield_recharge_velocity: 3.0,
    };
    let scales = Scales { block: Some(block), ..Scales::default() };
    close(update(&info(), &Tick { scales, ..tick() }, v).vitals.shield, 0.5 + 3.0 / 30.0);
    // Nearly full: it reaches one and is done; at one there is nothing to do.
    let r = update(&info(), &Tick { charging: true, ..tick() }, Vitals { shield: 0.99, ..full() });
    assert_eq!((r.shield, r.vitals.shield, r.charging), (Phase::Done, 1.0, false));
    let r = update(&info(), &tick(), full());
    assert_eq!((r.shield, r.charging), (Phase::Idle, false));
    // A paused match whose bit 11 is set keeps the shield charging at its ceiling.
    let r = update(&info(), &Tick { stun_holds: true, hold_charge: true, ..tick() }, Vitals { shield: 0.99, ..full() });
    assert!(r.charging);
}

#[test]
fn the_recharge_effect_of_a_flagged_definition_starts_only_from_an_empty_shield() {
    let i = info().with_h3_flags(h3_flag::SHIELD_RECHARGE_PLAYS_ONLY_WHEN_EMPTY);
    assert!(!update(&i, &tick(), Vitals { shield: 0.5, ..full() }).recharge_effect);
    assert!(update(&i, &tick(), Vitals { shield: 0.0, ..full() }).recharge_effect);
}

#[test]
fn a_dead_or_locked_object_does_not_recharge_its_shield_and_regrows_only_if_flagged() {
    let v = Vitals { shield: 0.5, body: 0.5, ..full() };
    let dead = Tick { dead: true, ..tick() };
    let r = update(&info(), &dead, v);
    assert_eq!((r.shield, r.body, r.vitals), (Phase::Idle, Phase::Idle, v));
    let r = update(&info().with_h3_flags(h3_flag::HEALTH_REGROWS_WHILE_DEAD), &dead, v);
    assert_eq!((r.shield, r.body), (Phase::Idle, Phase::Charging));
    assert_eq!(update(&info(), &Tick { locked: true, ..tick() }, v).shield, Phase::Idle);
}

#[test]
fn a_mode_2_shield_above_its_ceiling_decays_and_an_overshield_charges() {
    // Decay: 2 / (30 * 90) a tick, to the ceiling at the last.
    let t = Tick { mode2: true, ..tick() };
    let r = update(&info(), &t, Vitals { shield: 1.5, ..full() });
    assert_eq!(r.shield, Phase::Draining);
    close(r.vitals.shield, 1.5 - 2.0 / 2700.0);
    assert_eq!(update(&info(), &t, Vitals { shield: 1.0004, ..full() }).vitals.shield, 1.0);
    // Outside mode 2 nothing decays.
    assert_eq!(update(&info(), &tick(), Vitals { shield: 1.5, ..full() }).shield, Phase::Idle);
    // The player's shield trait is the ceiling and the overshield twice it.
    let t = Tick { mode2: true, scales: Scales { shield_cap: Some(2.0), ..Scales::default() }, ..tick() };
    close(update(&info(), &t, Vitals { shield: 3.0, ..full() }).vitals.shield, 3.0 - 4.0 / 2700.0);
    // Charging the overshield: 2 / (30 * 2) a tick, to ceiling 3 (2 + 1).
    let t = Tick { overshield: true, ..tick() };
    let r = update(&info(), &t, Vitals { shield: 1.0, ..full() });
    assert_eq!((r.shield, r.overshield, r.charging), (Phase::Overcharging, true, true));
    close(r.vitals.shield, 1.0 + 2.0 / 60.0);
    let r = update(&info(), &t, Vitals { shield: 2.99, ..full() });
    assert_eq!((r.vitals.shield, r.overshield, r.charging), (3.0, false, false));
}

#[test]
fn a_negative_recharge_trait_drains_a_full_shield_in_mode_2() {
    let t = Tick { mode2: true, scales: Scales { recharge_rate: Some(-1.0), ..Scales::default() }, ..tick() };
    let r = update(&info(), &t, full());
    assert_eq!((r.shield, r.charging), (Phase::Charging, false));
    close(r.vitals.shield, 1.0 - 0.5 / 30.0);
}

#[test]
fn the_body_regenerates_to_the_recharge_fraction_after_its_stun() {
    let v = Vitals { body: 0.5, ..full() };
    let r = update(&info(), &tick(), v);
    assert_eq!((r.body, r.body_charging), (Phase::Charging, true));
    close(r.vitals.body, 0.5 + 0.2 / 30.0);
    // The ceiling is the fraction: 0.6 here; past it the body is clamped to it.
    let i = Info { recharge_fraction: 0.6, ..info() };
    let r = update(&i, &tick(), Vitals { body: 0.598, ..full() });
    assert_eq!((r.body, r.vitals.body, r.body_charging), (Phase::Done, 0.6, false));
    assert_eq!(update(&i, &tick(), Vitals { body: 0.7, ..full() }).body, Phase::Idle);
    // A stun counts down first and leaves the body alone, unless the timers hold.
    let r = update(&info(), &tick(), Vitals { body: 0.5, body_stun: 4, ..full() });
    assert_eq!((r.body, r.vitals.body_stun, r.vitals.body), (Phase::Stunned, 3, 0.5));
    assert_eq!(update(&info(), &Tick { stun_holds: true, ..tick() }, Vitals { body: 0.5, body_stun: 4, ..full() }).vitals.body_stun, 4);
    // The difficulty scales it; a velocity of zero or a maximum of zero has none.
    let scales = Scales { recharge: 2.0, ..Scales::default() };
    close(update(&info(), &Tick { scales, ..tick() }, v).vitals.body, 0.5 + 0.4 / 30.0);
    assert_eq!(update(&Info { health_recharge_velocity: 0.0, ..info() }, &tick(), v).body, Phase::Idle);
    assert_eq!(update(&Info { maximum_vitality: 0.0, ..info() }, &tick(), v).body, Phase::Idle);
    let bare = Info { maximum_shield_vitality: 0.0, ..info() };
    assert_eq!(update(&bare, &tick(), Vitals { shield: 0.5, ..full() }).shield, Phase::Idle);
}

#[test]
fn a_section_regrows_by_the_fused_step() {
    // dt * rate = 1/30 * 3 = 0.1; fma(0.1, 255, 0.5) = 26.00000039; int 26.
    assert_eq!(section_decay(200, 1.0 / 30.0, 3.0), 174);
    assert_eq!(section_decay(20, 1.0 / 30.0, 3.0), 0);
    assert_eq!(section_decay(26, 1.0 / 30.0, 3.0), 0);
}

/// Tag bytes at a base address, in Halo 3's format.
struct Mem {
    bytes: Vec<u8>,
}

impl Mem {
    const BASE: u32 = 0x1000;
    const INFO: u32 = 0x1000;
    const JPT: u32 = 0x1400;
    /// The `matg` of the reader tests.
    const MATG: u32 = 0x1000;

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
        m.u32(Mem::INFO, 0x4, 100);
        m.u32(Mem::INFO, 0x0, 3);
        for (offset, v) in [(0x1c, 35.0), (0x20, 35.0), (0x24, 35.0), (0x34, 0.4), (0x38, 0.8), (0xd8, 0.25)] {
            m.f32(Mem::JPT, offset, v);
        }
        m.u32(Mem::JPT, 0x14, flag::ONLY_HURTS_SHIELDS);
        m.u32(Mem::JPT, 0x50, 10);
        m.u32(Mem::JPT, 0x54, 11);
        m.u32(Mem::JPT, 0xcc, h3_effect_flag::IGNORES_DAMAGE_RESISTANCE);
        m.bytes[(Mem::JPT - Mem::BASE) as usize + 0x10] = 3;
        m.bytes[(Mem::JPT - Mem::BASE) as usize + 0x12] = 1;
        m
    }

    /// A `matg` at [`Mem::MATG`] with [`table_of`]'s first element's two
    /// groups and its one material.
    fn matg() -> Mem {
        let mut m = Mem::new();
        // damage_table: one element at 0x1400, its groups at 0x1500.
        m.u32(Mem::MATG, 0xd0, 1);
        m.u32(Mem::MATG, 0xd4, 0x1400);
        m.u32(0x1400, 0, 2);
        m.u32(0x1400, 4, 0x1500);
        // damage_groups: 0xc each; their modifiers at 0x1600 and 0x1620.
        for (g, (name, count, at)) in [(10, 2, 0x1600), (11, 2, 0x1620)].into_iter().enumerate() {
            let e = 0x1500 + 0xc * g as u32;
            m.u32(e, 0, name);
            m.u32(e, 4, count);
            m.u32(e, 8, at);
        }
        for (at, mods) in [(0x1600, [(50, 0.5), (51, 1.5)]), (0x1620, [(50, 2.0), (51, 3.0)])] {
            for (i, (name, k)) in mods.into_iter().enumerate() {
                m.u32(at + 8 * i as u32, 0, name);
                m.f32(at + 8 * i as u32, 4, k);
            }
        }
        // materials: one of 0xb4 bytes at 0x1700.
        m.u32(Mem::MATG, 0x150, 1);
        m.u32(Mem::MATG, 0x154, 0x1700);
        m.u32(0x1700, 0, 100);
        m.u32(0x1700, 0x10, 50);
        m.u32(0x1700, 0x14, 51);
        m
    }
}

impl TagBytes for Mem {
    fn tag_count(&self) -> u32 {
        1
    }
    fn locate(&self, index: u16) -> Result<Option<TagLoc>, Fault> {
        Ok((index == 0).then_some(TagLoc { datum: 0xe000_0000, group: *b"matg", address: Mem::MATG }))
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
    assert_eq!((e.side_effect, e.category, e.flags, e.h3_flags), (3, 1, flag::ONLY_HURTS_SHIELDS, h3_effect_flag::IGNORES_DAMAGE_RESISTANCE));
    assert_eq!((e.lower_bound, e.upper_bound, e.spike_bump, e.stun, e.maximum_stun), (35.0, [35.0, 35.0], 0.25, 0.4, 0.8));
    assert_eq!((e.general, e.specific), (10, 11));
    assert!(e.emp() && e.falling() && e.only_hurts_shields() && !e.skips_shields() && e.ignores_damage_resistance());
    assert!(Info::read(&m, 0x9000).is_err());
}

#[test]
fn the_materials_and_the_damage_table_read_from_the_globals_bytes() {
    let _g = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    let m = Mem::matg();
    let t = Table::read(&m, Mem::MATG).unwrap();
    assert_eq!(t.materials, vec![Material { name: 100, general: 50, specific: 51 }]);
    assert_eq!(t.elements, vec![table_of().elements[0].clone()]);
    assert_eq!(t.modifier(false, [10, 11], [50, 51]), 4.5);
    // The source's own `matg` is found by its group, in Halo 3's format.
    assert_eq!(Table::load(&m).unwrap(), Some((Mem::MATG, t.clone())));
    // A hit installs it from the source once, and a map load forgets it.
    reset_table();
    assert_eq!(*table(), Table::default());
    assert_eq!(*table_in(&m), t);
    assert_eq!(*table(), t);
    reset_table();
    // Bytes that are not there are a fault, and no `matg` is no table.
    assert!(Table::read(&m, 0x9000).is_err());
}

#[test]
fn the_registered_step_claims_halo_3_bipeds_and_runs_a_hit_from_the_tags() {
    let _g = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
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
    reset_table();
    let hit = Strike { damage: Mem::JPT, info: Mem::INFO, ..strike(35.0) };
    let r = step.apply(&tags, &hit, full()).unwrap();
    close(r.vitals.shield, 0.5);
    assert_eq!(r.vitals.shield_stun, 150);

    // The globals' table, read from the source's `matg`, modifies it: the
    // `matg` of this source is the one `Mem` places at 0x1000, which is
    // also the information. Install one by hand instead: 10 halves it.
    install_table(Table {
        materials: vec![Material { name: 100, general: 50, specific: 51 }],
        elements: vec![vec![Group { name: 10, modifiers: vec![(50, 0.5)] }]],
    });
    let r = step.apply(&tags, &hit, full()).unwrap();
    reset_table();
    close(r.vitals.shield, 0.75);

    // The amount reads the effect: 35 to 35, share 1, no bump.
    let out = step.amount(&tags, &AmountIn { damage: Mem::JPT, share: 1.0, multiplier: 2.0, bump: true, seed: 5 }).unwrap();
    // (0 * 35 + 35) + the bump 0.25, times 2.
    assert_eq!((out.amount, out.seed), (70.5, 5));

    // A recharge reads the information and runs the tick.
    let r = step.recharge(&tags, &Tick { info: Mem::INFO, ..tick() }, Vitals { shield: 0.5, ..full() }).unwrap();
    close(r.vitals.shield, 0.5 + 0.5 / 30.0);

    // Bytes that are not there are a named gap, not a panic.
    assert!(step.apply(&tags, &Strike { damage: 0x9000, ..hit }, full()).is_err());
    assert!(step.amount(&tags, &AmountIn { damage: 0x9000, share: 1.0, multiplier: 1.0, bump: false, seed: 0 }).is_err());
    assert!(step.recharge(&tags, &Tick { info: 0x9000, ..tick() }, full()).is_err());
}
