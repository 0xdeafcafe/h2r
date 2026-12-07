//! The trigger loop, the charge, the discharge and the heat latch against
//! hand-worked values (docs/games/h3/notes/2026-12-06-h3-weapons-slice-4.md).
//! Each test drives [`trigger::run`] over a [`WeaponDef`] it builds, with a
//! [`TriggerTick`] of the inputs and barrels, and reads the commands and the
//! state back. No tag or map is read, but for the tag-reader and the store
//! tests, which decode a weapon of zeros.

use std::sync::Arc;

use sim_objects::movement::MovementModel;
use sim_objects::weapon_steps::{
    BarrelNow, Cmd, Facts, HeatRule, Lock, LockFacts, NoHost, Pressed, TargetNow, TriggerOut, TriggerTick, WeaponStep,
    WeaponStepHost,
};
use sim_tags::formats::TagFormat;
use sim_tags::generated::{Weap, WeapBarrels, WeapH3Triggers, WeapTriggers};
use sim_tags::{Decode, Fault, TagBytes, TagLoc};
use sim_world::Store;

use super::def::{TriggerDef, WeaponDef, action, behavior, kind, overcharge};
use super::heat;
use super::state::{NO_LOCK, TriggerRec, WeaponState, bits, states};
use super::trigger::{LOCK_ON, ramp, run, ticks_of};
use super::{Halo3Weapon, NO_WEAPON};
use crate::H3Store;

const BARREL: BarrelNow = BarrelNow { state: 0, burst: 0, can_start: true };

fn near(a: f32, b: f32) {
    assert!((a - b).abs() <= 1e-6, "{a} is not {b}");
}

/// A weapon of one trigger.
fn weapon(weapon_kind: u16, t: TriggerDef) -> WeaponDef {
    WeaponDef { kind: weapon_kind, tracking: 0, triggers: vec![t], heat_per_round: vec![0.0, 1.0] }
}

/// A trigger on the first input driving barrels 0 and 1, charging for a
/// second and staying charged for two.
fn trigger(b: u16) -> TriggerDef {
    TriggerDef {
        input: 0,
        behavior: b,
        first: 0,
        second: 1,
        charging_time: 1.0,
        charged_time: 2.0,
        ..TriggerDef::default()
    }
}

fn laser() -> WeaponDef {
    weapon(kind::SPLASER, trigger(behavior::SPEW_CHARGE))
}

/// A tick at 30 a second with two barrels ready and nothing pressed.
fn tick() -> TriggerTick {
    TriggerTick { rate: 30, barrels: vec![BARREL; 2], ..TriggerTick::default() }
}

fn down(mut t: TriggerTick) -> TriggerTick {
    t.inputs[0] = Pressed { down: true, held: false };
    t
}

fn held(mut t: TriggerTick) -> TriggerTick {
    t.inputs[0] = Pressed { down: true, held: true };
    t
}

/// One tick; the loop's answer.
fn step(def: &WeaponDef, w: &mut WeaponState, t: &TriggerTick) -> TriggerOut {
    run(def, w, t).expect("the loop runs")
}

fn at(state: u8, countdown: i16, flags: u16) -> WeaponState {
    let mut w = WeaponState::new(1, 1);
    w.triggers[0] = TriggerRec { state, hold: 0, min_hold: 0, countdown, flags };
    w
}

fn req(barrel: i16) -> Cmd {
    Cmd::Request { barrel }
}

fn unlatch(barrel: i16) -> Cmd {
    Cmd::Unlatch { barrel }
}

// The numbers.

#[test]
fn a_time_in_seconds_is_ticks_by_a_fused_multiply_add_truncated_to_a_halfword() {
    // 30 x 1 + 0.5 = 30.5, 30 x 2 + 0.5 = 60.5, 30 x 0.25 + 0.5 = 8, 30 x 0.01 + 0.5 = 0.8,
    // 30 x 0.02 + 0.5 = 1.1; `fctiwz` truncates toward zero.
    assert_eq!(ticks_of(30, 1.0), 30);
    assert_eq!(ticks_of(30, 2.0), 60);
    assert_eq!(ticks_of(30, 0.25), 8);
    assert_eq!(ticks_of(30, 0.01), 0);
    assert_eq!(ticks_of(30, 0.02), 1);
    assert_eq!(ticks_of(30, 0.0), 0);
    assert_eq!(ticks_of(30, -1.0), -29, "-29.5 truncates to -29");
    assert_eq!(ticks_of(30, 0.5), 15, "15.5");
    assert_eq!(ticks_of(60, 1.0), 60);
}

#[test]
fn the_charge_amount_rises_by_the_drain_over_the_rate_and_clamps_to_0_and_1() {
    near(ramp(0.0, 0.3, 30), 0.01);
    near(ramp(0.5, 0.3, 30), 0.51);
    assert_eq!(ramp(0.995, 0.3, 30), 1.0, "1.005 is clamped");
    near(ramp(0.5, -3.0, 30), 0.4);
    assert_eq!(ramp(0.05, -3.0, 30), 0.0, "-0.05 is clamped");
    assert_eq!(ramp(0.0, 0.0, 30), 0.0);
    assert_eq!(ramp(1.0, 0.3, 30), 1.0);
}

// The Spartan laser: behaviour 6, type 7.

#[test]
fn the_laser_charges_while_pressed_and_discharges_when_released_charged() {
    let def = laser();
    let mut w = WeaponState::new(1, 1);

    // Idle and unpressed: a fresh press is needed, both barrels unlatched.
    let out = step(&def, &mut w, &tick());
    assert_eq!(out.commands, [unlatch(0), unlatch(1)]);
    assert!(!out.result);
    assert_eq!(w.triggers[0].flags, bits::REARM);

    // The press: a charge begins, for 1 s x 30 + 0.5 = 30 ticks; the fresh-press bit is spent.
    let out = step(&def, &mut w, &down(tick()));
    assert_eq!(out.commands, [Cmd::ChargeStarted { trigger: 0 }]);
    assert!(out.result);
    assert_eq!(w.triggers[0], TriggerRec { state: states::CHARGING, hold: 0, min_hold: 0, countdown: 30, flags: 0 });

    // Charging, still pressed: the countdown falls and the tracer barrel is requested.
    let out = step(&def, &mut w, &down(tick()));
    assert_eq!(out.commands, [req(0)]);
    assert_eq!(w.triggers[0].countdown, 29);

    // The countdown reaches 0: charged, for 2 s x 30 + 0.5 = 60 ticks; the unit is told (event 0xd).
    w.triggers[0].countdown = 1;
    let out = step(&def, &mut w, &down(tick()));
    assert_eq!(out.commands, [Cmd::ChargeDone { trigger: 0 }, Cmd::UnitEvent(0xd)]);
    assert_eq!(w.triggers[0].state, states::CHARGED);
    assert_eq!(w.triggers[0].countdown, 60);

    // Charged and held: nothing more happens, the countdown falls.
    let out = step(&def, &mut w, &down(tick()));
    assert!(out.commands.is_empty());
    assert!(out.result);
    assert_eq!(w.triggers[0].countdown, 59);

    // Released: the discharge effects, the beam barrel, the reset (and the laser's unit event 0).
    let out = step(&def, &mut w, &tick());
    assert_eq!(
        out.commands,
        [Cmd::Discharged { trigger: 0 }, req(1), Cmd::UnitEvent(0), Cmd::TriggerReset { trigger: 0 }]
    );
    assert_eq!(w.triggers[0], TriggerRec { countdown: 0, flags: 0, ..TriggerRec::default() });
}

#[test]
fn a_laser_released_while_charging_fires_the_tracer_and_resets_unless_the_press_was_held() {
    let def = laser();
    let mut w = at(states::CHARGING, 10, 0);
    let out = step(&def, &mut w, &tick());
    assert_eq!(out.commands, [req(0), Cmd::UnitEvent(0), Cmd::TriggerReset { trigger: 0 }]);
    assert_eq!(w.triggers[0], TriggerRec { flags: bits::REARM, ..TriggerRec::default() });

    // A charge begun on a held press cancels instead: no shot, the bit dropped.
    let mut w = at(states::CHARGING, 10, bits::HELD_CHARGE);
    let out = step(&def, &mut w, &tick());
    assert_eq!(out.commands, [Cmd::UnitEvent(0), Cmd::TriggerReset { trigger: 0 }]);
    assert_eq!(w.triggers[0].flags, bits::REARM);
}

#[test]
fn a_held_press_charges_with_the_hold_bit_and_a_repeat_press_needs_a_fresh_one() {
    let def = laser();
    let mut w = at(states::IDLE, 0, bits::REARM);
    let out = step(&def, &mut w, &held(tick()));
    assert_eq!(out.commands, [Cmd::ChargeStarted { trigger: 0 }]);
    assert_eq!(w.triggers[0].flags, bits::HELD_CHARGE);

    // No fresh press: pressed and idle, nothing starts.
    let mut w = at(states::IDLE, 0, 0);
    let out = step(&def, &mut w, &down(tick()));
    assert!(out.commands.is_empty());
    assert_eq!(w.triggers[0].state, states::IDLE);
}

#[test]
fn a_charge_cannot_begin_while_the_second_barrel_fires_or_the_charge_is_full() {
    let def = laser();
    let mut busy = down(tick());
    busy.barrels[1].state = 1;
    let mut w = at(states::IDLE, 0, bits::REARM);
    let out = step(&def, &mut w, &busy);
    assert!(out.commands.is_empty(), "the beam barrel is firing");
    assert_eq!(w.triggers[0].state, states::IDLE);

    // A full charge: the fresh press fires the second barrel instead.
    let mut w = at(states::IDLE, 0, bits::REARM);
    w.charge = 1.0;
    let out = step(&def, &mut w, &down(tick()));
    assert_eq!(out.commands, [req(1)]);
}

#[test]
fn the_charge_is_not_full_while_a_heat_generating_barrel_is_in_its_burst() {
    // The laser at full charge, pressed afresh: full means the second barrel is requested.
    let def = laser();
    let mut w = at(states::IDLE, 0, bits::REARM);
    w.charge = 1.0;
    let mut bursting = down(tick());
    bursting.barrels[1].burst = 3;
    let out = step(&def, &mut w, &bursting);
    assert_eq!(out.commands, [Cmd::ChargeStarted { trigger: 0 }], "the burst's heat makes the charge not full");

    // Barrel 0 generates no heat: a burst there does not count.
    let mut w = at(states::IDLE, 0, bits::REARM);
    w.charge = 1.0;
    let mut tracer = down(tick());
    tracer.barrels[0].burst = 3;
    let out = step(&def, &mut w, &tracer);
    assert_eq!(out.commands, [req(1)]);

    // Another type is not affected by a burst.
    let other = weapon(kind::PLASMA_PISTOL, trigger(behavior::SPEW_CHARGE));
    let mut w = at(states::IDLE, 0, bits::REARM);
    w.charge = 1.0;
    let out = step(&other, &mut w, &bursting);
    assert_eq!(out.commands, [req(1)]);
}

// The charged state.

#[test]
fn a_charged_trigger_ramps_and_discharges_at_a_full_charge() {
    let mut t = trigger(behavior::CHARGE);
    t.drain_rate = 0.3;
    let def = weapon(4, t);
    let mut w = at(states::CHARGED, 100, 0);
    w.charge = 0.5;
    let out = step(&def, &mut w, &down(tick()));
    near(w.charge, 0.51);
    assert!(out.commands.is_empty());
    assert!(out.result);

    w.charge = 0.995;
    let out = step(&def, &mut w, &down(tick()));
    assert_eq!(w.charge, 1.0);
    assert_eq!(
        out.commands,
        [Cmd::Discharged { trigger: 0 }, req(1), Cmd::TriggerReset { trigger: 0 }],
        "a type other than 7 sends no unit event"
    );
    assert_eq!(w.triggers[0].state, states::IDLE);
}

#[test]
fn a_laser_at_a_full_charge_does_not_discharge_in_a_burst_and_a_held_charge_never_does() {
    let mut t = trigger(behavior::SPEW_CHARGE);
    t.drain_rate = 0.3;
    let def = weapon(kind::SPLASER, t);
    let mut bursting = down(tick());
    bursting.barrels[1].burst = 2;
    let mut w = at(states::CHARGED, 100, 0);
    w.charge = 0.995;
    let out = step(&def, &mut w, &bursting);
    assert_eq!(w.charge, 1.0);
    assert!(out.commands.is_empty());
    assert_eq!(w.triggers[0].state, states::CHARGED);

    let mut w = at(states::CHARGED, 100, bits::HELD_CHARGE);
    w.charge = 0.995;
    let out = step(&def, &mut w, &held(tick()));
    assert!(out.commands.is_empty(), "the ramp does not discharge a held charge");
    assert_eq!(w.charge, 1.0);
}

#[test]
fn a_blocked_charge_does_not_ramp() {
    let mut t = trigger(behavior::CHARGE);
    t.drain_rate = 0.3;
    let def = weapon(4, t);
    let mut w = at(states::CHARGED, 100, 0);
    w.charge = 0.5;
    let mut blocked = down(tick());
    blocked.facts = Facts { charge_blocked: true, ..Facts::default() };
    step(&def, &mut w, &blocked);
    assert_eq!(w.charge, 0.5);
}

#[test]
fn the_end_of_the_charged_time_is_the_overcharged_action() {
    let mut t = trigger(behavior::CHARGE);
    t.overcharged_action = overcharge::EXPLODE;
    let mut w = at(states::CHARGED, 1, 0);
    let out = step(&weapon(4, t), &mut w, &down(tick()));
    assert_eq!(out.commands, [Cmd::Exploded]);
    assert_eq!(w.triggers[0].state, states::CHARGED, "the explosion is the host's, the state stays");

    t.overcharged_action = overcharge::DISCHARGE;
    let mut w = at(states::CHARGED, 1, 0);
    let out = step(&weapon(4, t), &mut w, &down(tick()));
    assert_eq!(out.commands, [Cmd::Discharged { trigger: 0 }, req(1), Cmd::TriggerReset { trigger: 0 }]);

    t.overcharged_action = 0;
    let mut w = at(states::CHARGED, 1, 0);
    assert!(step(&weapon(4, t), &mut w, &down(tick())).commands.is_empty());
}

#[test]
fn a_discharge_with_a_spew_time_enters_the_spew_state_and_nothing_leaves_it() {
    let mut t = trigger(behavior::CHARGE);
    t.spew_time = 0.5;
    let def = weapon(4, t);
    let mut w = at(states::CHARGED, 50, 0);
    let out = step(&def, &mut w, &tick());
    assert_eq!(out.commands, [Cmd::Discharged { trigger: 0 }], "no barrel, no reset");
    assert_eq!(w.triggers[0].state, states::SPEW);
    assert_eq!(w.triggers[0].countdown, 15, "0.5 s x 30 + 0.5");
    for _ in 0..40 {
        step(&def, &mut w, &tick());
    }
    assert_eq!(w.triggers[0].state, states::SPEW, "the loop's switch has no case 4");
    assert_eq!(w.triggers[0].countdown, 0);
}

#[test]
fn a_sword_charge_strikes_when_held_and_discharged() {
    let def = weapon(6, TriggerDef { second: -1, ..trigger(behavior::SWORD_CHARGE) });
    let mut w = at(states::CHARGED, 50, 0);
    let mut released = tick();
    released.holder = true;
    let out = step(&def, &mut w, &released);
    assert_eq!(out.commands, [Cmd::Discharged { trigger: 0 }, Cmd::Strike { trigger: 0 }, Cmd::TriggerReset { trigger: 0 }]);

    let mut w = at(states::CHARGED, 50, 0);
    let out = step(&def, &mut w, &tick());
    assert_eq!(out.commands, [Cmd::Discharged { trigger: 0 }, Cmd::TriggerReset { trigger: 0 }], "no holder, no strike");
}

#[test]
fn a_hold_charge_of_a_plasma_pistol_resets_on_release_or_when_overheated() {
    let def = weapon(kind::PLASMA_PISTOL, trigger(behavior::CHARGE));
    let reset = [Cmd::TriggerReset { trigger: 0 }];
    let mut w = at(states::CHARGED, 50, bits::HELD_CHARGE);
    assert_eq!(step(&def, &mut w, &tick()).commands, reset, "released");
    assert_eq!(w.triggers[0].flags, 0);

    let mut w = at(states::CHARGED, 50, bits::HELD_CHARGE);
    let mut pressed = held(tick());
    assert!(step(&def, &mut w, &pressed).commands.is_empty(), "held, cool: stays");
    pressed.overheated = true;
    let mut w = at(states::CHARGED, 50, bits::HELD_CHARGE);
    assert_eq!(step(&def, &mut w, &pressed).commands, reset, "held and overheated");

    // Another type ignores the overheat.
    let other = weapon(4, trigger(behavior::CHARGE));
    let mut w = at(states::CHARGED, 50, bits::HELD_CHARGE);
    assert!(step(&other, &mut w, &pressed).commands.is_empty());
}

// The idle arms.

#[test]
fn spew_requests_the_barrel_while_pressed_with_a_minimum_hold() {
    let def = weapon(4, trigger(behavior::SPEW));
    let mut w = WeaponState::new(1, 1);
    let mut pressed = down(tick());
    pressed.facts.min_hold_seconds = 0.2;
    let out = step(&def, &mut w, &pressed);
    assert_eq!(out.commands, [req(0)]);
    assert_eq!(w.triggers[0].flags, bits::SPEWING);
    assert_eq!(w.triggers[0].min_hold, 6, "0.2 s x 30 + 0.5 = 6.5");

    // The next tick: the hold counts down, the barrel is requested again.
    let out = step(&def, &mut w, &pressed);
    assert_eq!(out.commands, [req(0)]);
    assert_eq!(w.triggers[0].min_hold, 5);
    assert!(out.result);

    // Released: the bit is dropped and the barrel unlatched.
    let out = step(&def, &mut w, &tick());
    assert_eq!(out.commands, [unlatch(0)]);
    assert_eq!(w.triggers[0].flags, 0);
}

#[test]
fn spew_with_a_barrel_that_cannot_start_requests_nothing() {
    let def = weapon(4, trigger(behavior::SPEW));
    let mut w = at(states::IDLE, 0, bits::SPEWING);
    let mut pressed = down(tick());
    pressed.barrels[0].can_start = false;
    let out = step(&def, &mut w, &pressed);
    assert!(out.commands.is_empty());
    assert_eq!(w.triggers[0].flags, 0);
}

#[test]
fn a_spew_hold_is_a_byte_clamped_to_255() {
    let def = weapon(4, trigger(behavior::SPEW));
    let mut w = WeaponState::new(1, 1);
    let mut pressed = down(tick());
    pressed.facts.min_hold_seconds = 100.0;
    step(&def, &mut w, &pressed);
    assert_eq!(w.triggers[0].min_hold, 0xff);
}

#[test]
fn latch_requests_once_per_fresh_press() {
    let def = weapon(4, trigger(behavior::LATCH));
    let mut w = WeaponState::new(1, 1);
    assert_eq!(step(&def, &mut w, &tick()).commands, [unlatch(0)]);
    assert_eq!(w.triggers[0].flags, bits::REARM);
    assert_eq!(step(&def, &mut w, &down(tick())).commands, [req(0)]);
    assert_eq!(w.triggers[0].flags, 0);
    assert!(step(&def, &mut w, &down(tick())).commands.is_empty(), "held: no second request");
    assert_eq!(step(&def, &mut w, &tick()).commands, [unlatch(0)]);
}

#[test]
fn latch_zoom_picks_the_barrel_by_the_weapon_flag() {
    let def = weapon(4, trigger(behavior::LATCH_ZOOM));
    let mut w = WeaponState::new(1, 1);
    assert_eq!(step(&def, &mut w, &tick()).commands, [unlatch(0), unlatch(1)]);
    let mut w2 = w.clone();
    assert_eq!(step(&def, &mut w, &down(tick())).commands, [req(0)]);
    let mut alt = down(tick());
    alt.alt_barrel = true;
    assert_eq!(step(&def, &mut w2, &alt).commands, [req(1)]);
    assert_eq!(w2.triggers[0].flags, 0);
}

#[test]
fn the_charge_arm_begins_a_charge_and_unlatches_when_it_cannot() {
    let def = weapon(4, trigger(behavior::CHARGE));
    let mut w = WeaponState::new(1, 1);
    let out = step(&def, &mut w, &held(tick()));
    assert_eq!(out.commands, [Cmd::ChargeStarted { trigger: 0 }]);
    assert_eq!(w.triggers[0].state, states::CHARGING);
    assert_eq!(w.triggers[0].flags, bits::HELD_CHARGE);
    assert_eq!(w.triggers[0].countdown, 30);

    let mut busy = down(tick());
    busy.barrels[1].state = 1;
    let mut w = WeaponState::new(1, 1);
    assert_eq!(step(&def, &mut w, &busy).commands, [unlatch(0)]);
    assert_eq!(w.triggers[0].state, states::IDLE);
}

#[test]
fn a_charge_told_the_holder_when_it_begins() {
    let def = weapon(4, trigger(behavior::CHARGE));
    let mut w = WeaponState::new(1, 1);
    let mut held_by_a_unit = down(tick());
    held_by_a_unit.holder = true;
    let out = step(&def, &mut w, &held_by_a_unit);
    assert_eq!(out.commands, [Cmd::ChargeStarted { trigger: 0 }, Cmd::HolderCharging(true)]);
}

#[test]
fn a_charging_trigger_that_is_released_fires_its_barrel_and_a_forced_down_bit_reads_as_pressed() {
    let def = weapon(4, trigger(behavior::CHARGE));
    let mut w = at(states::CHARGING, 10, 0);
    let out = step(&def, &mut w, &tick());
    assert_eq!(out.commands, [req(0), Cmd::TriggerReset { trigger: 0 }]);
    assert_eq!(w.triggers[0].flags, bits::REARM);

    // The forced bit keeps the press: no release.
    let mut w = at(states::CHARGING, 10, bits::FORCE_DOWN);
    let out = step(&def, &mut w, &tick());
    assert!(out.commands.is_empty());
    assert_eq!(w.triggers[0].countdown, 9);
}

#[test]
fn a_weapon_that_is_not_ready_reads_its_inputs_as_released_and_the_melee_input_is_never_held() {
    let def = weapon(4, trigger(behavior::LATCH));
    let mut w = at(states::IDLE, 0, bits::REARM);
    let mut idle = down(tick());
    idle.not_ready = true;
    assert_eq!(step(&def, &mut w, &idle).commands, [unlatch(0)], "released");

    let mut melee = trigger(behavior::SPEW);
    melee.input = 2;
    let def = weapon(4, melee);
    let mut w = WeaponState::new(1, 1);
    let mut t = tick();
    t.inputs[2] = Pressed { down: false, held: true };
    let out = step(&def, &mut w, &t);
    assert_eq!(out.commands, [unlatch(0)], "held on input 2 reads as not held");
}

#[test]
fn a_barrel_that_is_firing_is_not_unlatched_and_an_absent_one_is_not_requested() {
    let def = weapon(4, trigger(behavior::LATCH));
    let mut w = WeaponState::new(1, 1);
    let mut firing = tick();
    firing.barrels[0].state = 1;
    assert!(step(&def, &mut w, &firing).commands.is_empty());

    let none = weapon(4, TriggerDef { first: -1, ..trigger(behavior::LATCH) });
    let mut w = at(states::IDLE, 0, bits::REARM);
    assert!(step(&none, &mut w, &down(tick())).commands.is_empty());
}

// Latch autofire (arm 2) and its input.

fn autofire() -> WeaponDef {
    let t = TriggerDef {
        autofire_time: 0.1,
        autofire_throw: 0.5,
        primary_action: action::FIRE,
        secondary_action: action::FIRE,
        ..trigger(behavior::LATCH_AUTOFIRE)
    };
    weapon(4, t)
}

#[test]
fn autofire_counts_ticks_of_a_steady_press_then_fires_once() {
    let def = autofire();
    let mut w = WeaponState::new(1, 1);
    w.phase = 1;
    w.prev = 2;
    // The threshold is 0.1 s x 30 + 0.5 = 3.5, 3 ticks; the throw is 127 (0.5 x 255).
    let mut outs = Vec::new();
    for _ in 0..4 {
        w.shots = 2;
        outs.push(step(&def, &mut w, &held(tick())).commands);
    }
    assert!(outs[0].is_empty() && outs[1].is_empty(), "idle counter 1, 2");
    assert_eq!(outs[2], [req(0)], "the counter reaches 3: the first shot");
    assert!(outs[3].is_empty(), "the shot bit is up: no second");
    assert_eq!(w.triggers[0].flags, bits::FIRST_SHOT);
    assert_eq!(w.idle, 4);
    assert_eq!((w.shots, w.prev), (0, 2));
}

#[test]
fn an_autofire_release_clears_the_shot_bits_and_unlatches_both_barrels() {
    let def = autofire();
    let mut w = at(states::IDLE, 0, bits::FIRST_SHOT);
    w.phase = 1;
    w.prev = 2;
    // The count fell to 0 with the phase rising: the edge, then released.
    let out = step(&def, &mut w, &tick());
    assert_eq!(out.commands, [unlatch(0), unlatch(1)]);
    assert_eq!(w.triggers[0].flags, 0);
    assert_eq!((w.phase, w.edge, w.idle, w.prev), (-1, 2, 0, 0));
}

#[test]
fn an_autofire_with_no_counted_presses_unlatches_on_release_and_charges_on_a_hold() {
    let mut t = autofire();
    t.triggers[0].secondary_action = action::CHARGE;
    let mut w = at(states::IDLE, 0, bits::FIRST_SHOT | bits::SECOND_SHOT);
    assert_eq!(step(&t, &mut w, &tick()).commands, [unlatch(0), unlatch(1)]);
    assert_eq!(w.triggers[0].flags, 0);

    let mut w = WeaponState::new(1, 1);
    let out = step(&t, &mut w, &held(tick()));
    assert_eq!(out.commands, [Cmd::ChargeStarted { trigger: 0 }]);
    assert_eq!(w.triggers[0].flags, bits::HELD_CHARGE);
}

#[test]
fn the_autofire_idle_counter_is_a_signed_byte_and_wraps() {
    let def = autofire();
    let mut w = WeaponState::new(1, 1);
    w.phase = 1;
    w.prev = 2;
    w.shots = 2;
    w.idle = 127;
    step(&def, &mut w, &held(tick()));
    assert_eq!(w.idle, -128, "127 + 1 is stored as a signed byte");
    assert!(w.triggers[0].flags == 0, "-128 is below the threshold: no shot");
}

#[test]
fn not_ready_zeroes_the_autofire_counters() {
    let def = autofire();
    let mut w = WeaponState::new(1, 1);
    (w.shots, w.prev, w.phase) = (3, 4, 1);
    let mut idle = held(tick());
    idle.not_ready = true;
    step(&def, &mut w, &idle);
    assert_eq!((w.shots, w.prev, w.phase), (0, 0, 0));
}

#[test]
fn a_released_charge_fires_by_the_cancelled_throw_and_a_cancel_resets_with_event_0() {
    // Behaviour 2: counts decide (the cancelled throw is 0 here).
    let mut def = autofire();
    def.kind = 4;
    // prev 5, current 0: 0 < 5 - 0, so the release discharges.
    let mut w = at(states::CHARGED, 40, 0);
    w.prev = 5;
    let out = step(&def, &mut w, &tick());
    assert_eq!(out.commands, [Cmd::Discharged { trigger: 0 }, req(1), Cmd::TriggerReset { trigger: 0 }]);
    assert_eq!((w.shots, w.prev), (0, 0));

    // prev 0, current 3: 3 - 0 < 0 is false, and neither counts are 0: the release cancels.
    let mut w = at(states::CHARGED, 40, 0);
    w.shots = 3;
    let out = step(&def, &mut w, &tick());
    assert_eq!(out.commands, [Cmd::TriggerReset { trigger: 0 }, Cmd::UnitEvent(0)]);
    assert_eq!(w.phase, -1);
    assert_eq!(w.prev, w.shots, "behaviour 2 copies the count");
}

// Lock-on (slice 5): `0x8234e510`, `0x8234e608`, `0x8234e498`, `0x82351028`,
// `0x82351120` and the arms and states of `0x820fe428` that call them.

const T_OK: TargetNow = TargetNow { exists: true, notifiable: true, dead: false };
const MISSILE: Lock = Lock { handle: 9, marker: 2, target: T_OK };

/// A player holding a weapon whose lock was refreshed this second, on a
/// live target.
fn lf() -> LockFacts {
    LockFacts { player: true, fresh: true, current: T_OK, from_holder: None, from_owner: None }
}

fn with(mut t: TriggerTick, f: LockFacts) -> TriggerTick {
    t.lock = Some(f);
    t
}

/// A trigger with the missile pod's times: hold 3 s, acquire 0.5 s, grace
/// 1 s (30 a second: 90, 15 and 30 ticks).
fn aimed(b: u16) -> WeaponDef {
    let t = TriggerDef { lock_hold: 3.0, lock_acquire: 0.5, lock_grace: 1.0, ..trigger(b) };
    let mut def = weapon(4, t);
    def.tracking = 1;
    def
}

/// A weapon state in a lock state with the lock on target 9, marker 2.
fn on_target(state: u8, countdown: i16, flags: u16) -> WeaponState {
    let mut w = at(state, countdown, flags);
    (w.lock, w.marker) = (9, 2);
    w
}

fn warn(mode: u8) -> Cmd {
    Cmd::TargetWarn { handle: 9, mode }
}

#[test]
fn the_lock_on_pieces_are_named_gaps_without_the_hosts_facts() {
    let mut w = WeaponState::new(1, 1);
    let rocket = weapon(4, trigger(behavior::LATCH_ROCKETLAUNCHER));
    assert_eq!(run(&rocket, &mut w, &tick()), Err(LOCK_ON));

    let mut tracking = weapon(4, trigger(behavior::LATCH));
    tracking.tracking = 1;
    assert_eq!(run(&tracking, &mut w, &tick()), Err(LOCK_ON));
    tracking.tracking = 2;
    assert!(run(&tracking, &mut w, &tick()).is_ok(), "plasma tracking is not the human lock-on");

    for state in [states::TRACKING, states::ACQUIRING, states::LOCKED, states::SEVEN] {
        let mut w = at(state, 0, 0);
        assert_eq!(run(&weapon(4, trigger(behavior::LATCH)), &mut w, &tick()), Err(LOCK_ON), "state {state}");
    }

    let mut w = on_target(0, 0, 0);
    assert_eq!(run(&weapon(4, trigger(behavior::LATCH)), &mut w, &tick()), Err(LOCK_ON), "a stored lock");

    let mut t = autofire();
    t.triggers[0].primary_action = action::TRACK;
    let mut w = WeaponState::new(1, 1);
    w.phase = 1;
    w.prev = 2;
    let mut last = Ok(TriggerOut::default());
    for _ in 0..4 {
        w.shots = 2;
        last = run(&t, &mut w, &held(tick()));
    }
    assert_eq!(last, Err(LOCK_ON), "the first shot's action is track");
}

#[test]
fn a_tracking_weapons_latch_takes_the_holders_lock_for_a_player() {
    let def = aimed(behavior::LATCH);
    let mut w = WeaponState::new(1, 1);
    let out = step(&def, &mut w, &with(tick(), LockFacts { from_holder: Some(MISSILE), ..lf() }));
    assert_eq!(out.commands, [unlatch(0), Cmd::TrackIndicator]);
    assert!(out.result);
    assert_eq!((w.lock, w.marker), (9, 2));
    // `0x8234e510`: state 6 for the hold time, 3 s x 30 + 0.5 = 90.
    assert_eq!(w.triggers[0], TriggerRec { state: states::LOCKED, hold: 0, min_hold: 0, countdown: 90, flags: bits::REARM });

    // A holder that is not a player acquires nothing, and the update does not ask for a next tick.
    let mut w = WeaponState::new(1, 1);
    let facts = LockFacts { player: false, from_holder: Some(MISSILE), ..lf() };
    let out = step(&def, &mut w, &with(tick(), facts));
    assert_eq!(out.commands, [unlatch(0)]);
    assert!(!out.result);
    assert_eq!((w.lock, w.triggers[0].state), (NO_LOCK, states::IDLE));

    // A player with nothing to acquire: the update asks for the next tick (`0x820fe800`).
    let mut w = WeaponState::new(1, 1);
    let out = step(&def, &mut w, &with(tick(), lf()));
    assert_eq!(out.commands, [unlatch(0)]);
    assert!(out.result);
    assert_eq!(w.triggers[0].state, states::IDLE);
}

#[test]
fn a_locked_latch_counts_down_warns_the_target_and_a_player_loses_the_lock_at_zero() {
    let def = aimed(behavior::LATCH);
    let mut w = on_target(states::LOCKED, 3, 0);
    let out = step(&def, &mut w, &with(tick(), lf()));
    assert_eq!(out.commands, [unlatch(0), warn(4)]);
    assert_eq!(w.triggers[0], TriggerRec { state: states::LOCKED, hold: 0, min_hold: 0, countdown: 2, flags: bits::REARM });

    // The countdown reaches 0 on this tick: the player's lock goes, the trigger idles.
    let mut w = on_target(states::LOCKED, 1, 0);
    let out = step(&def, &mut w, &with(tick(), lf()));
    assert_eq!(out.commands, [unlatch(0), warn(4)]);
    assert_eq!((w.lock, w.triggers[0].state, w.triggers[0].countdown), (NO_LOCK, states::IDLE, 0));

    // A holder that is not a player keeps the state at 0.
    let mut w = on_target(states::LOCKED, 1, 0);
    step(&def, &mut w, &with(tick(), LockFacts { player: false, ..lf() }));
    assert_eq!((w.lock, w.triggers[0].state, w.triggers[0].countdown), (9, states::LOCKED, 0));

    // A fresh lock from the owner restarts the hold time.
    let mut w = on_target(states::LOCKED, 5, 0);
    let fresh = Lock { handle: 11, marker: 4, ..MISSILE };
    let out = step(&def, &mut w, &with(tick(), LockFacts { from_owner: Some(fresh), ..lf() }));
    assert_eq!(out.commands, [unlatch(0), Cmd::TrackIndicator, Cmd::TargetWarn { handle: 11, mode: 4 }]);
    assert_eq!((w.lock, w.marker, w.triggers[0].countdown), (11, 4, 90));

    // The held press with a fresh-press bit fires the first barrel.
    let mut w = on_target(states::LOCKED, 5, bits::REARM);
    let out = step(&def, &mut w, &down(with(tick(), lf())));
    assert_eq!(out.commands, [req(0), warn(4)]);
    assert_eq!(w.triggers[0].flags, 0);
}

#[test]
fn a_lock_on_a_target_that_is_gone_is_dropped() {
    let def = aimed(behavior::LATCH);
    for current in [TargetNow { exists: false, ..T_OK }, TargetNow { dead: true, ..T_OK }] {
        let mut w = on_target(states::LOCKED, 30, 0);
        let out = step(&def, &mut w, &with(tick(), LockFacts { current, ..lf() }));
        assert_eq!(out.commands, [unlatch(0)], "no warning for a lock gone");
        assert_eq!((w.lock, w.triggers[0].state, w.triggers[0].countdown), (NO_LOCK, states::IDLE, 0));
    }

    // A target that is alive but dies this tick through the owner's lock.
    let mut w = on_target(states::LOCKED, 30, 0);
    let dying = Lock { handle: 11, target: TargetNow { dead: true, ..T_OK }, ..MISSILE };
    let facts = LockFacts { from_owner: Some(dying), ..lf() };
    let out = step(&def, &mut w, &with(tick(), facts));
    assert_eq!(out.commands, [unlatch(0), Cmd::TrackIndicator, Cmd::TargetWarn { handle: 11, mode: 4 }]);
    assert_eq!((w.triggers[0].state, w.triggers[0].countdown), (states::IDLE, 0));
}

#[test]
fn a_locked_trigger_that_is_not_a_latch_fires_the_second_barrel_on_release() {
    let def = aimed(behavior::SPEW);
    let mut w = on_target(states::LOCKED, 10, 0);
    let out = step(&def, &mut w, &with(tick(), lf()));
    assert_eq!(out.commands, [req(1), Cmd::TriggerReset { trigger: 0 }]);
    assert_eq!(w.triggers[0], TriggerRec::default());
    assert_eq!(w.lock, 9, "a reset keeps the weapon's lock");

    // Pressed, or a weapon not ready: the lock holds.
    let mut w = on_target(states::LOCKED, 10, 0);
    let out = step(&def, &mut w, &down(with(tick(), lf())));
    assert_eq!(out.commands, [warn(4)]);
    let mut w = on_target(states::LOCKED, 10, 0);
    let mut busy = with(tick(), lf());
    busy.not_ready = true;
    let out = step(&def, &mut w, &busy);
    assert_eq!(out.commands, [warn(4)]);
}

#[test]
fn the_rocket_launcher_arm_counts_a_grace_and_goes_to_acquiring_on_a_held_lock() {
    let def = aimed(behavior::LATCH_ROCKETLAUNCHER);
    // A fresh press, barrel 0 ready, a held lock: the grace 1 s x 30 + 0.5 = 30 ticks in the hold byte.
    let mut w = on_target(0, 0, bits::REARM);
    let out = step(&def, &mut w, &down(with(tick(), lf())));
    assert_eq!(out.commands, [Cmd::TrackIndicator]);
    assert!(out.result);
    // Acquiring for 0.5 s x 30 + 0.5 = 15; the press bit is cleared, the grace bit stays.
    let flags = bits::REARM | bits::LOCK_GRACE;
    assert_eq!(w.triggers[0], TriggerRec { state: states::ACQUIRING, hold: 30, min_hold: 0, countdown: 15, flags });

    // No held lock (stale): the press bit stays and nothing else happens.
    let mut w = on_target(0, 0, bits::REARM);
    let out = step(&def, &mut w, &down(with(tick(), LockFacts { fresh: false, ..lf() })));
    assert!(out.commands.is_empty());
    let flags = bits::REARM | bits::LOCK_GRACE | bits::LOCK_PRESSED;
    assert_eq!(w.triggers[0], TriggerRec { state: states::IDLE, hold: 30, min_hold: 0, countdown: 0, flags });

    // The next press tick counts the grace down.
    let out = step(&def, &mut w, &down(with(tick(), LockFacts { fresh: false, ..lf() })));
    assert!(out.commands.is_empty());
    assert_eq!(w.triggers[0].hold, 29);

    // Released inside the grace: a player fires barrel 0 (the request without the fresh-press
    // bit change); the lock bits clear and a fresh press is owed; both barrels unlatch.
    let out = step(&def, &mut w, &with(tick(), LockFacts { fresh: false, ..lf() }));
    assert_eq!(out.commands, [req(0), unlatch(0), unlatch(1)]);
    assert_eq!(w.triggers[0].flags, bits::REARM);
    assert_eq!(w.triggers[0].hold, 29, "the hold byte is left");

    // Released with the grace spent: no shot.
    let mut w = on_target(0, 0, bits::LOCK_PRESSED);
    let out = step(&def, &mut w, &with(tick(), lf()));
    assert_eq!(out.commands, [unlatch(0), unlatch(1)]);
}

#[test]
fn the_rocket_launcher_arm_of_a_holder_that_is_not_a_player_fires_the_second_barrel() {
    let def = aimed(behavior::LATCH_ROCKETLAUNCHER);
    let mut w = WeaponState::new(1, 1);
    w.triggers[0].flags = bits::REARM;
    let out = step(&def, &mut w, &down(with(tick(), LockFacts { player: false, ..lf() })));
    assert_eq!(out.commands, [req(1)]);
    assert_eq!(w.triggers[0].hold, 30);
    assert_eq!(w.triggers[0].flags, bits::LOCK_GRACE | bits::LOCK_PRESSED, "the fresh press is spent");

    // The grace byte saturates at 255: 10 s x 30 + 0.5 = 300.
    let mut long = aimed(behavior::LATCH_ROCKETLAUNCHER);
    long.triggers[0].lock_grace = 10.0;
    let mut w = WeaponState::new(1, 1);
    w.triggers[0].flags = bits::REARM;
    step(&long, &mut w, &down(with(tick(), lf())));
    assert_eq!(w.triggers[0].hold, 255);

    // Barrel 0 not ready: the press does nothing, whichever barrel the trigger drives.
    let mut w = WeaponState::new(1, 1);
    w.triggers[0].flags = bits::REARM;
    let mut t = down(with(tick(), lf()));
    t.barrels[0].can_start = false;
    let out = step(&def, &mut w, &t);
    assert!(out.commands.is_empty());
    assert_eq!(w.triggers[0].flags, bits::REARM);
}

#[test]
fn acquiring_keeps_a_held_lock_locks_at_the_countdown_s_end_and_idles_a_lost_one() {
    let def = aimed(behavior::LATCH_ROCKETLAUNCHER);
    let mut w = on_target(states::ACQUIRING, 3, 0);
    w.triggers[0].hold = 5;
    let out = step(&def, &mut w, &down(with(tick(), lf())));
    assert_eq!(out.commands, [warn(2)], "the target is told it is tracked");
    assert_eq!(w.triggers[0], TriggerRec { state: states::ACQUIRING, hold: 4, min_hold: 0, countdown: 2, flags: 0 });

    // The countdown reaches 0: locked for the hold time.
    let mut w = on_target(states::ACQUIRING, 1, 0);
    let out = step(&def, &mut w, &down(with(tick(), lf())));
    assert_eq!(out.commands, [Cmd::TrackIndicator, warn(2)]);
    assert_eq!((w.triggers[0].state, w.triggers[0].countdown), (states::LOCKED, 90));

    // A stale lock ends the state without a reset effect.
    let mut w = on_target(states::ACQUIRING, 3, bits::REARM);
    let out = step(&def, &mut w, &down(with(tick(), LockFacts { fresh: false, ..lf() })));
    assert!(out.commands.is_empty());
    assert_eq!(w.triggers[0], TriggerRec { state: states::IDLE, hold: 0, min_hold: 0, countdown: 0, flags: bits::REARM });

    // A target that is not of a warned type is not told.
    let mut w = on_target(states::ACQUIRING, 3, 0);
    let quiet = TargetNow { notifiable: false, ..T_OK };
    let out = step(&def, &mut w, &down(with(tick(), LockFacts { current: quiet, ..lf() })));
    assert!(out.commands.is_empty());

    // Released: the rocket launcher fires barrel 0 and resets; a latch with the grace spent only resets.
    let mut w = on_target(states::ACQUIRING, 3, 0);
    let out = step(&def, &mut w, &with(tick(), lf()));
    assert_eq!(out.commands, [req(0), Cmd::TriggerReset { trigger: 0 }]);
    assert_eq!(w.triggers[0], TriggerRec::default());
    let latch = aimed(behavior::LATCH);
    let mut w = on_target(states::ACQUIRING, 3, 0);
    let out = step(&latch, &mut w, &with(tick(), lf()));
    assert_eq!(out.commands, [Cmd::TriggerReset { trigger: 0 }]);
}

#[test]
fn tracking_waits_for_a_held_lock_and_fires_on_release_by_its_grace() {
    let def = aimed(behavior::LATCH);
    // Held and pressed: acquiring for 15 ticks when the lock is held; nothing without it.
    let mut w = on_target(states::TRACKING, 0, 0);
    w.triggers[0].hold = 2;
    let out = step(&def, &mut w, &down(with(tick(), lf())));
    assert_eq!(out.commands, [Cmd::TrackIndicator]);
    assert_eq!(w.triggers[0], TriggerRec { state: states::ACQUIRING, hold: 1, min_hold: 0, countdown: 15, flags: 0 });
    let mut w = WeaponState::new(1, 1);
    w.triggers[0].state = states::TRACKING;
    let out = step(&def, &mut w, &down(with(tick(), lf())));
    assert!(out.commands.is_empty());
    assert_eq!(w.triggers[0].state, states::TRACKING);

    // Released with the grace left: barrel 0 fires, the trigger resets.
    let mut w = WeaponState::new(1, 1);
    w.triggers[0] = TriggerRec { state: states::TRACKING, hold: 3, min_hold: 0, countdown: 0, flags: bits::REARM };
    let out = step(&def, &mut w, &with(tick(), lf()));
    assert_eq!(out.commands, [req(0), Cmd::TriggerReset { trigger: 0 }]);
    assert_eq!(w.triggers[0], TriggerRec { hold: 3, ..TriggerRec::default() });

    // The grace spent: only the reset. State 7 never fires.
    for (state, hold) in [(states::TRACKING, 0), (states::SEVEN, 3)] {
        let mut w = WeaponState::new(1, 1);
        w.triggers[0] = TriggerRec { state, hold, min_hold: 0, countdown: 0, flags: 0 };
        let out = step(&def, &mut w, &with(tick(), lf()));
        assert_eq!(out.commands, [Cmd::TriggerReset { trigger: 0 }], "state {state}");
    }

    // The rocket launcher always fires, whatever the grace.
    let rocket = aimed(behavior::LATCH_ROCKETLAUNCHER);
    let mut w = WeaponState::new(1, 1);
    w.triggers[0].state = states::TRACKING;
    let out = step(&rocket, &mut w, &with(tick(), lf()));
    assert_eq!(out.commands, [req(0), Cmd::TriggerReset { trigger: 0 }]);
}

#[test]
fn the_track_action_begins_tracking_and_a_non_players_second_shot_locks() {
    let mut def = autofire();
    def.triggers[0].primary_action = action::TRACK;
    let mut w = WeaponState::new(1, 1);
    w.phase = 1;
    w.prev = 2;
    let mut outs = Vec::new();
    for _ in 0..3 {
        w.shots = 2;
        outs.push(step(&def, &mut w, &held(with(tick(), lf()))).commands);
    }
    // `0x8234e498`: the first shot's track is state 3 with no countdown, the indicator on.
    assert_eq!(outs[2], [Cmd::TrackIndicator]);
    assert_eq!(w.triggers[0], TriggerRec { state: states::TRACKING, hold: 0, min_hold: 0, countdown: 0, flags: bits::FIRST_SHOT });

    // The second shot (a count of 200 from an edge of 0 is past the throw) by a holder that is
    // not a player goes straight to the hold: 3 s x 30 + 0.5 = 90.
    let mut def = autofire();
    def.triggers[0].secondary_action = action::TRACK;
    def.triggers[0].lock_hold = 3.0;
    let facts = LockFacts { player: false, ..lf() };
    let mut w = WeaponState::new(1, 1);
    w.phase = 1;
    w.prev = 200;
    let mut outs = Vec::new();
    for _ in 0..3 {
        w.shots = 200;
        outs.push(step(&def, &mut w, &held(with(tick(), facts))).commands);
    }
    assert_eq!(outs[2], [Cmd::TrackIndicator]);
    assert_eq!(w.triggers[0].state, states::LOCKED);
    assert_eq!(w.triggers[0].countdown, 90);

    // A player's second shot tracks.
    let mut w = WeaponState::new(1, 1);
    w.phase = 1;
    w.prev = 200;
    for _ in 0..3 {
        w.shots = 200;
        step(&def, &mut w, &held(with(tick(), lf())));
    }
    assert_eq!((w.triggers[0].state, w.triggers[0].countdown), (states::TRACKING, 0));
}

#[test]
fn a_time_of_the_sidecar_reads_into_the_ticks() {
    // 0.5 x 30 + 0.5 = 15.5 and 3 x 30 + 0.5 = 90.5 truncate; a zero acquire time (the missile pod's)
    // is 0 ticks, so a lock that is held goes straight on to locked on the next tick.
    assert_eq!(ticks_of(30, 0.5), 15);
    assert_eq!(ticks_of(30, 3.0), 90);
    assert_eq!(ticks_of(30, 0.0), 0);
    let def = aimed(behavior::LATCH_ROCKETLAUNCHER);
    let mut quick = def.clone();
    quick.triggers[0].lock_acquire = 0.0;
    let mut w = WeaponState::new(1, 1);
    w.lock = 9;
    w.triggers[0].flags = bits::REARM;
    step(&quick, &mut w, &down(with(tick(), lf())));
    assert_eq!((w.triggers[0].state, w.triggers[0].countdown), (states::ACQUIRING, 0));
    step(&quick, &mut w, &down(with(tick(), lf())));
    assert_eq!((w.triggers[0].state, w.triggers[0].countdown), (states::LOCKED, 90));
}

#[test]
fn a_state_that_does_not_match_the_definition_is_refused() {
    let mut w = WeaponState::new(1, 2);
    assert!(run(&laser(), &mut w, &tick()).is_err());
}

// The heat latch.

#[test]
fn the_laser_latches_its_heat_while_a_heat_generating_barrel_bursts() {
    let heat_per_round = [0.0, 1.0];
    let burst = |state, burst| BarrelNow { state, burst, can_start: false };
    // Barrel 1 generates heat: firing, or a burst counter, latches.
    let r = heat::rule(kind::SPLASER, &heat_per_round, &[burst(0, 0), burst(1, 0)]);
    assert_eq!(r, HeatRule { latched: true, clears_hold: true });
    assert!(heat::rule(kind::SPLASER, &heat_per_round, &[burst(0, 0), burst(0, 4)]).latched);
    // Idle barrels do not.
    assert!(!heat::rule(kind::SPLASER, &heat_per_round, &[burst(0, 0), burst(0, 0)]).latched);
    // Barrel 0 generates none.
    assert!(!heat::rule(kind::SPLASER, &heat_per_round, &[burst(1, 4), burst(0, 0)]).latched);
    // Another type never latches.
    assert!(!heat::rule(4, &heat_per_round, &[burst(1, 4), burst(1, 4)]).latched);
}

#[test]
fn the_hold_bit_is_cleared_for_a_plasma_pistol_and_the_laser() {
    assert!(heat::rule(kind::PLASMA_PISTOL, &[], &[]).clears_hold);
    assert!(heat::rule(kind::SPLASER, &[], &[]).clears_hold);
    assert!(!heat::rule(4, &[], &[]).clears_hold);
}

// The step, over a weapon read from a tag.

struct Zeros;

impl TagBytes for Zeros {
    fn tag_count(&self) -> u32 {
        0
    }
    fn locate(&self, _: u16) -> Result<Option<TagLoc>, Fault> {
        Ok(None)
    }
    fn read(&self, _: u32, buf: &mut [u8]) -> Result<(), Fault> {
        buf.fill(0);
        Ok(())
    }
}

/// A laser read as the tag holds it: Halo 2's trigger and barrel fields, the
/// sidecar and the extension's type.
fn laser_tag() -> Weap {
    let mut weap = Weap::decode(&Zeros, 0).expect("a weapon of zeros decodes");
    let mut t = WeapTriggers::decode(&Zeros, 0).unwrap();
    t.behavior = 3; // the retail byte keeps the nearest Halo 2 value
    t.primary_barrel_index = 0;
    t.secondary_barrel_index = 1;
    t.charging_time = 1.0;
    t.charged_time = 2.0;
    t.overcharged_action = 2;
    t.spew_time = 0.0;
    t.autofire_time = 0.1;
    t.autofire_throw = 0.5;
    t.secondary_action = 1;
    t.primary_action = 2;
    t.flags = 1;
    t.input = 1;
    let mut h = WeapH3Triggers::decode(&Zeros, 0).unwrap();
    h.behavior_h3 = 6;
    h.charged_drain_rate = 0.25;
    (h.lock_on_hold_time, h.lock_on_acquire_time, h.lock_on_grace_time) = (3.0, 0.5, 1.0);
    let (mut b0, mut b1) = (WeapBarrels::decode(&Zeros, 0).unwrap(), WeapBarrels::decode(&Zeros, 0).unwrap());
    b0.heat_generated_per_round = 0.0;
    b1.heat_generated_per_round = 0.7;
    weap.triggers = vec![t];
    weap.h3_triggers = vec![h];
    weap.barrels = vec![b0, b1];
    weap.h3_weapon_type = 7;
    weap.tracking_type = 1;
    weap
}

#[test]
fn a_definition_reads_the_retail_trigger_fields_and_the_sidecar() {
    let def = WeaponDef::read(&laser_tag()).expect("the sidecar is there");
    assert_eq!((def.kind, def.tracking), (7, 1));
    assert_eq!(def.heat_per_round, [0.0, 0.7]);
    let t = def.triggers[0];
    assert_eq!(t.behavior, 6, "the sidecar's value, not the retail byte's 3");
    assert_eq!((t.input, t.first, t.second, t.flags), (1, 0, 1, 1));
    assert_eq!((t.charging_time, t.charged_time, t.drain_rate), (1.0, 2.0, 0.25));
    assert_eq!((t.lock_hold, t.lock_acquire, t.lock_grace), (3.0, 0.5, 1.0));
    assert_eq!((t.overcharged_action, t.secondary_action, t.primary_action), (2, 1, 2));
    assert_eq!((t.autofire_time, t.autofire_throw, t.spew_time, t.cancelled_throw), (0.1, 0.5, 0.0, 0));
}

#[test]
fn a_weapon_with_triggers_and_no_sidecar_has_no_halo_3_extension() {
    let mut weap = laser_tag();
    weap.h3_triggers.clear();
    assert!(WeaponDef::read(&weap).is_err());
    weap.triggers.clear();
    assert!(WeaponDef::read(&weap).is_ok(), "no triggers: nothing to run");
}

struct Host {
    weap: Option<Arc<Weap>>,
    store: H3Store,
}

impl WeaponStepHost for Host {
    fn store(&mut self, k: u16) -> Option<&mut dyn Store> {
        (k == crate::store::KIND).then_some(&mut self.store as &mut dyn Store)
    }
    fn weapon(&mut self, _: u32) -> Option<Arc<Weap>> {
        self.weap.clone()
    }
}

#[test]
fn the_step_runs_the_loop_over_the_tag_and_keeps_the_state_in_the_store() {
    let mut host = Host { weap: Some(Arc::new(laser_tag())), store: H3Store::new() };
    let step = Halo3Weapon;
    assert_eq!(step.model(), MovementModel::Halo3);
    assert!(step.claims(TagFormat::Halo3) && !step.claims(TagFormat::Halo2) && !step.claims(TagFormat::Halo1));
    // The trigger reads input 1: press it. The first tick arms, the second charges.
    let mut t = tick();
    t.inputs[1] = Pressed { down: true, held: false };
    let idle = step.triggers(0x8001_0002, &tick(), &mut host).unwrap();
    assert_eq!(idle.commands, [unlatch(0), unlatch(1)]);
    let out = step.triggers(0x8001_0002, &t, &mut host).unwrap();
    assert_eq!(out.commands, [Cmd::ChargeStarted { trigger: 0 }]);
    let saved = host.store.weapon(0x8001_0002).expect("the weapon has state");
    assert_eq!(saved.triggers[0].state, states::CHARGING);
    assert_eq!(saved.triggers[0].countdown, 30);
}

#[test]
fn an_unported_loop_leaves_the_store_as_it_was() {
    let mut weap = laser_tag();
    weap.h3_triggers[0].behavior_h3 = 5;
    let mut host = Host { weap: Some(Arc::new(weap)), store: H3Store::new() };
    let step = Halo3Weapon;
    assert_eq!(step.triggers(1, &tick(), &mut host), Err(LOCK_ON));
    assert_eq!(host.store.weapon(1), Some(&WeaponState::new(1, 1)), "created at rest, not advanced");
}

#[test]
fn the_step_is_unported_without_a_weapon_record_a_store_or_a_matching_sidecar() {
    let step = Halo3Weapon;
    assert_eq!(step.triggers(1, &tick(), &mut NoHost), Err(NO_WEAPON));
    assert_eq!(step.heat(1, &[], &mut NoHost), Err(NO_WEAPON));
    let no_store = Host { weap: Some(Arc::new(laser_tag())), store: H3Store::new() };
    struct Bare(Host);
    impl WeaponStepHost for Bare {
        fn store(&mut self, _: u16) -> Option<&mut dyn Store> {
            None
        }
        fn weapon(&mut self, w: u32) -> Option<Arc<Weap>> {
            self.0.weapon(w)
        }
    }
    let mut bare = Bare(no_store);
    assert_eq!(step.triggers(1, &tick(), &mut bare), Err(super::NO_STORE));
}

#[test]
fn the_step_answers_the_heat_rule_from_the_tag() {
    let mut host = Host { weap: Some(Arc::new(laser_tag())), store: H3Store::new() };
    let step = Halo3Weapon;
    let barrels = [BarrelNow { state: 0, burst: 0, can_start: false }, BarrelNow { state: 1, burst: 0, can_start: false }];
    assert_eq!(step.heat(1, &barrels, &mut host), Ok(HeatRule { latched: true, clears_hold: true }));
    let idle = [BarrelNow::default(); 2];
    assert_eq!(step.heat(1, &idle, &mut host), Ok(HeatRule { latched: false, clears_hold: true }));
}

// The store.

#[test]
fn a_weapon_state_is_kept_by_handle_started_at_rest_and_restarted_when_its_trigger_count_changes() {
    let mut s = H3Store::new();
    assert!(s.weapon(7).is_none());
    s.weapon_mut(7, 2).charge = 0.5;
    assert_eq!(s.weapon(7).unwrap().triggers.len(), 2);
    assert_eq!(s.weapon_mut(7, 2).charge, 0.5, "kept");
    assert_eq!(s.weapon_mut(7, 1).charge, 0.0, "a different count restarts it");
    assert_eq!(s.weapons().count(), 1);
    s.remove(7);
    assert!(s.weapon(7).is_none());
}

fn charged(handle: u32) -> WeaponState {
    let mut w = WeaponState::new(handle, 2);
    w.charge = 0.75;
    (w.shots, w.prev, w.edge, w.phase, w.idle) = (1, 2, 3, -1, -5);
    (w.lock, w.marker) = (0x0005_0007, 3);
    w.triggers[0] = TriggerRec { state: 2, hold: 3, min_hold: 4, countdown: -2, flags: 0x41 };
    w
}

fn world_with(weapons: impl IntoIterator<Item = WeaponState>) -> sim_world::World {
    let mut s = H3Store::new();
    for w in weapons {
        s.weapons.insert(w.handle, w);
    }
    let mut world = sim_world::World::new(7);
    world.attach(Box::new(s)).unwrap();
    world
}

#[test]
fn a_save_restores_the_weapons_byte_equal_and_the_hash_covers_them() {
    let world = world_with([charged(3), charged(9)]);
    let saved = world.save();
    let mut back = sim_world::World::new(7);
    back.attach(Box::new(H3Store::new())).unwrap();
    back.restore_into(&saved).unwrap();
    assert_eq!(back.save(), saved);
    assert_eq!(back.get::<H3Store>().weapon(9), Some(&charged(9)));

    let mut other = charged(3);
    other.triggers[1].countdown = 1;
    assert_ne!(world_with([other, charged(9)]).save(), saved);
}

#[test]
fn a_section_with_weapons_out_of_order_or_a_bad_weapon_is_refused() {
    let s = H3Store::new();
    let body = |a: u32, b: u32| {
        let mut w = sim_world::Writer::new();
        w.u32(0);
        w.u32(2);
        charged(a).write(&mut w);
        charged(b).write(&mut w);
        w.u32(0);
        w.u32(0);
        w.finish()
    };
    assert!(s.decode(crate::store::VERSION, &body(4, 5)).is_ok());
    assert!(s.decode(crate::store::VERSION, &body(5, 4)).is_err());
    assert!(s.decode(crate::store::VERSION, &body(4, 4)).is_err());

    let mut too_many = WeaponState::new(1, 1);
    too_many.triggers = vec![TriggerRec::default(); super::state::MAX_TRIGGERS + 1];
    let mut w = sim_world::Writer::new();
    w.u32(0);
    w.u32(1);
    too_many.write(&mut w);
    w.u32(0);
    assert!(s.decode(crate::store::VERSION, &w.finish()).is_err());

    let mut bad = WeaponState::new(1, 1);
    bad.charge = 2.0;
    let mut w = sim_world::Writer::new();
    w.u32(0);
    w.u32(1);
    bad.write(&mut w);
    w.u32(0);
    assert!(s.decode(crate::store::VERSION, &w.finish()).is_err(), "a charge past 1");
}

#[test]
fn the_registry_holds_the_weapon_step_under_halo_3() {
    let mut steps = sim_objects::weapon_steps::WeaponSteps::default();
    crate::seam::register_weapons_in(&mut steps);
    assert_eq!(steps.route(MovementModel::Halo3, TagFormat::Halo3), sim_objects::weapon_steps::Route::Registered(MovementModel::Halo3));
    assert_eq!(steps.route(MovementModel::Halo2, TagFormat::Halo3), sim_objects::weapon_steps::Route::Gap(MovementModel::Halo2));
    assert_eq!(steps.route(MovementModel::Halo3, TagFormat::Halo2), sim_objects::weapon_steps::Route::Halo2);
}

#[test]
fn a_lock_state_is_mirrored_for_halo_2_s_trigger_record_and_other_states_are_not() {
    let def = aimed(behavior::LATCH_ROCKETLAUNCHER);
    let mut w = on_target(0, 0, bits::REARM);
    let out = step(&def, &mut w, &down(with(tick(), lf())));
    assert_eq!(out.mirror, vec![(states::ACQUIRING, 15)], "the acquiring state and its countdown reach Halo 2's reader");
    let mut idle = at(states::IDLE, 0, 0);
    assert_eq!(step(&def, &mut idle, &tick()).mirror, vec![(0, 0)]);
}
