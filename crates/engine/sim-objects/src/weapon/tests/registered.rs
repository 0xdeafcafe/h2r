//! The registered step's rules (`weapon/registered.rs`) in Halo 2's update:
//! a step that answers what it is told, a match that enables it or not, the
//! heat latch and the charge rule on Halo 2's charge arm.

use std::sync::{Arc, Mutex};

use super::*;
use crate::movement::MovementModel;
use crate::weapon_steps::{BarrelNow, ChargeRule, HeatRule, Unported, WeaponStep, WeaponStepHost, WeaponSteps};
use sim_tags::formats::TagFormat;

/// A step that answers what it is told and keeps what it was asked.
struct Scripted {
    heat: HeatRule,
    charge: ChargeRule,
    fail: Option<Unported>,
    barrels: Mutex<Vec<Vec<BarrelNow>>>,
    charges: Mutex<Vec<u16>>,
}

impl Scripted {
    fn new(heat: HeatRule, charge: ChargeRule, fail: Option<Unported>) -> Arc<Self> {
        Arc::new(Scripted { heat, charge, fail, barrels: Mutex::default(), charges: Mutex::default() })
    }
}

impl WeaponStep for Scripted {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }
    fn claims(&self, format: TagFormat) -> bool {
        format == TagFormat::Halo3
    }
    fn heat(&self, _: u32, barrels: &[BarrelNow], _: &mut dyn WeaponStepHost) -> Result<HeatRule, Unported> {
        self.barrels.lock().unwrap().push(barrels.to_vec());
        match self.fail {
            Some(why) => Err(why),
            None => Ok(self.heat),
        }
    }
    fn charge(&self, _: u32, trigger: u16, _: &mut dyn WeaponStepHost) -> Result<ChargeRule, Unported> {
        self.charges.lock().unwrap().push(trigger);
        match self.fail {
            Some(why) => Err(why),
            None => Ok(self.charge),
        }
    }
}

fn registry(step: &Arc<Scripted>) -> Option<Arc<WeaponSteps>> {
    let mut steps = WeaponSteps::default();
    steps.register(step.clone());
    Some(Arc::new(steps))
}

fn enabled(def: Definition, step: &Arc<Scripted>) -> Fake {
    Fake { def, steps: registry(step), model: MovementModel::Halo3, format: Some(TagFormat::Halo3), ..Default::default() }
}

// ---- the charge arm ------------------------------------------------------------

/// The trigger state record of trigger 0 (body `+20c`): the state byte, the
/// countdown word, the flag bits.
const STATE: u32 = 0x20c;
const COUNTDOWN: u32 = 0x20e;
const BITS: u32 = 0x210;
/// The flag bit that reads as a pressed input.
const FORCE_DOWN: u8 = 0x80;
/// Barrel 0's request byte (`+1a4 + 4`).
const BARREL_0: u32 = 0x1a8;

/// One charge trigger (behaviour 3) over barrels 0 and 1.
fn charger() -> Definition {
    let t = triggers::Trigger { idle: 3, first: 0, second: 1, ..Default::default() };
    Definition { barrel_count: 2, barrels: vec![barrels::Barrel::default(); 2], trigger_count: 1, triggers: vec![t], ..def() }
}

const SPEW_CHARGE: ChargeRule = ChargeRule { fresh_press: true, spew_while_charging: true };

fn charging(step: &Arc<Scripted>) -> (Fake, ObjectRecord) {
    let mut host = enabled(charger(), step);
    host.can_fire = true;
    let body = weapon();
    (host, body)
}

#[test]
fn a_fresh_press_rule_holds_a_press_that_was_not_let_go() {
    let step = Scripted::new(HeatRule::default(), SPEW_CHARGE, None);
    let (mut host, mut body) = charging(&step);
    body.put8(BITS, FORCE_DOWN);
    run(&mut host, &mut body);
    assert!(!host.calls.iter().any(|c| c.starts_with("can fire") || c.starts_with("fire")), "{:?}", host.calls);
    assert_eq!(*step.charges.lock().unwrap(), [0], "trigger 0 asked");
}

#[test]
fn a_fresh_press_begins_the_charge_and_spends_the_bit() {
    let step = Scripted::new(HeatRule::default(), SPEW_CHARGE, None);
    let (mut host, mut body) = charging(&step);
    body.put8(BITS, FORCE_DOWN | 1);
    run(&mut host, &mut body);
    assert!(host.calls.contains(&"fire 0".to_string()), "{:?}", host.calls);
    assert_eq!(body.b8(BITS) & 1, 0, "the next charge needs another press");
}

#[test]
fn a_released_trigger_owes_a_fresh_press() {
    let step = Scripted::new(HeatRule::default(), SPEW_CHARGE, None);
    let (mut host, mut body) = charging(&step);
    run(&mut host, &mut body);
    assert_eq!(body.b8(BITS) & 1, 1);
    assert!(host.calls.contains(&"stop 0".to_string()), "Halo 2's stop: {:?}", host.calls);
}

#[test]
fn halo_2_s_charge_arm_charges_on_a_held_press() {
    // No step claims the weapon: no fresh press is needed.
    let step = Scripted::new(HeatRule::default(), SPEW_CHARGE, None);
    let (mut host, mut body) = charging(&step);
    host.format = Some(TagFormat::Halo2);
    body.put8(BITS, FORCE_DOWN);
    run(&mut host, &mut body);
    assert!(host.calls.contains(&"fire 0".to_string()), "{:?}", host.calls);
    assert!(step.charges.lock().unwrap().is_empty(), "the step is not asked");
}

#[test]
fn a_held_charge_marks_the_first_barrel_every_tick_with_the_spew_rule() {
    let step = Scripted::new(HeatRule::default(), SPEW_CHARGE, None);
    let (mut host, mut body) = charging(&step);
    body.put8(STATE, 1);
    body.put16(COUNTDOWN, 5);
    body.put8(BITS, FORCE_DOWN);
    run(&mut host, &mut body);
    assert_eq!(body.b8(STATE), 1, "still charging");
    assert_eq!(body.b16(COUNTDOWN), 4);
    // The barrel loop runs after the triggers in the same update, and with
    // `can_fire` it starts the marked barrel and clears its request bit
    // (`ff1b8`), so the mark is seen as the barrel firing.
    assert!(host.calls.contains(&"102fb0 0".to_string()), "the tracer is requested: {:?}", host.calls);
}

#[test]
fn a_held_charge_marks_nothing_on_halo_2_s_arm() {
    let step = Scripted::new(HeatRule::default(), ChargeRule::default(), None);
    let (mut host, mut body) = charging(&step);
    body.put8(STATE, 1);
    body.put16(COUNTDOWN, 5);
    body.put8(BITS, FORCE_DOWN);
    run(&mut host, &mut body);
    assert_eq!(body.b8(BARREL_0) & 1, 0);
    assert!(!host.calls.contains(&"102fb0 0".to_string()), "{:?}", host.calls);
}

#[test]
fn a_charge_let_go_early_fires_the_first_barrel_resets_and_owes_a_fresh_press() {
    let step = Scripted::new(HeatRule::default(), SPEW_CHARGE, None);
    let (mut host, mut body) = charging(&step);
    body.put8(STATE, 1);
    body.put16(COUNTDOWN, 5);
    run(&mut host, &mut body);
    assert_eq!((body.b8(STATE), body.b16(COUNTDOWN)), (0, 0), "reset");
    // The barrel loop consumes the request in the same update (see above).
    assert!(host.calls.contains(&"102fb0 0".to_string()), "Halo 2's early release fires the first barrel: {:?}", host.calls);
    assert_eq!(body.b8(BITS) & 1, 1);
}

/// An unported answer is a named gap; outside tests Halo 2's arm runs.
#[test]
#[should_panic(expected = "weapon (definition 0xffffffff): no sidecar")]
fn an_unported_charge_rule_leaves_halo_2_s_arm_to_run() {
    let step = Scripted::new(HeatRule::default(), SPEW_CHARGE, Some("no sidecar"));
    let (mut host, mut body) = charging(&step);
    body.put8(BITS, FORCE_DOWN);
    run(&mut host, &mut body);
}

/// Another game's weapon under a model that does not enable it is a named
/// gap (a test run panics on every gap, `H2_GAPS=panic`).
#[test]
#[should_panic(expected = "the weapon has another game's data and the match's movement model does not enable it")]
fn another_game_s_weapon_under_a_model_that_does_not_enable_it_is_a_gap() {
    let step = Scripted::new(HeatRule::default(), SPEW_CHARGE, None);
    let (mut host, mut body) = charging(&step);
    host.model = MovementModel::Halo2;
    body.put8(BITS, FORCE_DOWN);
    run(&mut host, &mut body);
}

// ---- the heat latch -------------------------------------------------------------

fn hot(rule: HeatRule) -> (Fake, ObjectRecord, Arc<Scripted>) {
    let step = Scripted::new(rule, ChargeRule::default(), None);
    let mut host = enabled(Definition { heat_limit: 1.0, heat_floor: 0.0, cool: 1.0, ..def() }, &step);
    host.ticks = 5;
    let mut body = weapon();
    body.putf(HEAT, 2.0);
    (host, body, step)
}

#[test]
fn a_latched_heat_neither_overheats_nor_cools() {
    let (mut host, mut body, step) = hot(HeatRule { latched: true, clears_hold: false });
    run(&mut host, &mut body);
    assert_eq!(body.bf(HEAT), 2.0);
    assert_eq!(body.b8(FLAGS_16C) & 2, 0);
    assert!(!host.calls.iter().any(|c| c.starts_with("overheat")), "{:?}", host.calls);
    assert_eq!(step.barrels.lock().unwrap().len(), 1, "asked once, at the limit");
}

#[test]
fn the_heat_rule_reads_the_barrels_from_the_body() {
    let step = Scripted::new(HeatRule::default(), ChargeRule::default(), None);
    let mut host = enabled(Definition { heat_limit: 1.0, cool: 1.0, ..charger() }, &step);
    let mut body = weapon();
    body.putf(HEAT, 2.0);
    // Barrel 1: state 1, burst counter 5 (`+1a4 + 34`, `+1`, `+6`).
    body.put8(0x1a4 + 0x34 + 1, 1);
    body.put16(0x1a4 + 0x34 + 6, 5);
    run(&mut host, &mut body);
    let seen = step.barrels.lock().unwrap();
    assert_eq!(seen[0], [BarrelNow { state: 0, burst: 0 }, BarrelNow { state: 1, burst: 5 }]);
}

#[test]
fn an_unlatched_heat_runs_halo_2_s_overheat_and_cools() {
    let (mut host, mut body, _) = hot(HeatRule::default());
    run(&mut host, &mut body);
    assert_eq!(body.b8(FLAGS_16C) & 2, 2);
    assert_eq!(body.bf(HEAT), 1.5, "2 - 0.5 x 1, as without a step");
    assert!(host.calls.contains(&"overheat 0xe".to_string()));
}

#[test]
fn a_rule_that_clears_the_hold_bit_skips_the_overheat_state_call() {
    let (mut host, mut body, _) = hot(HeatRule { latched: false, clears_hold: true });
    body.put8(FLAGS_16C, 0x28);
    run(&mut host, &mut body);
    assert_eq!(body.b8(FLAGS_16C) & 0x0a, 0x02, "overheated, hold cleared");
    assert!(!host.calls.contains(&"overheat 0xe".to_string()), "{:?}", host.calls);
}

#[test]
fn heat_below_the_limit_asks_the_step_nothing() {
    let (mut host, mut body, step) = hot(HeatRule { latched: true, clears_hold: false });
    body.putf(HEAT, 0.5);
    run(&mut host, &mut body);
    assert!(step.barrels.lock().unwrap().is_empty());
    assert_eq!(body.bf(HEAT), 0.0, "0.5 - 0.5 x 1: it cools");
}
