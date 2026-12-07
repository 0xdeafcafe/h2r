//! The registered step's branches (`weapon/registered.rs`): a step that
//! answers what it is told, a match that enables it or not, and the heat
//! latch.

use std::sync::{Arc, Mutex};

use super::*;
use crate::movement::MovementModel;
use crate::weapon_steps::{
    BarrelNow, Cmd, HeatRule, TriggerOut, TriggerTick, Unported, WeaponStep, WeaponStepHost, WeaponSteps,
};
use sim_tags::formats::TagFormat;

/// A step that answers what it is told and keeps what it was asked.
struct Scripted {
    out: TriggerOut,
    heat: HeatRule,
    fail: Option<Unported>,
    seen: Mutex<Vec<TriggerTick>>,
    barrels: Mutex<Vec<Vec<BarrelNow>>>,
}

impl Scripted {
    fn new(out: TriggerOut, heat: HeatRule, fail: Option<Unported>) -> Arc<Self> {
        Arc::new(Scripted { out, heat, fail, seen: Mutex::default(), barrels: Mutex::default() })
    }
}

impl WeaponStep for Scripted {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }
    fn claims(&self, format: TagFormat) -> bool {
        format == TagFormat::Halo3
    }
    fn triggers(&self, _: u32, tick: &TriggerTick, _: &mut dyn WeaponStepHost) -> Result<TriggerOut, Unported> {
        self.seen.lock().unwrap().push(tick.clone());
        match self.fail {
            Some(why) => Err(why),
            None => Ok(self.out.clone()),
        }
    }
    fn heat(&self, _: u32, barrels: &[BarrelNow], _: &mut dyn WeaponStepHost) -> Result<HeatRule, Unported> {
        self.barrels.lock().unwrap().push(barrels.to_vec());
        match self.fail {
            Some(why) => Err(why),
            None => Ok(self.heat),
        }
    }
}

fn registry(step: &Arc<Scripted>) -> Option<Arc<WeaponSteps>> {
    let mut steps = WeaponSteps::default();
    steps.register(step.clone());
    Some(Arc::new(steps))
}

fn two_barrels(t: triggers::Trigger) -> Definition {
    Definition {
        barrel_count: 2,
        barrels: vec![barrels::Barrel::default(); 2],
        trigger_count: 1,
        triggers: vec![t],
        ..def()
    }
}

fn the_script() -> TriggerOut {
    TriggerOut { commands: vec![Cmd::Request { barrel: 1 }, Cmd::Unlatch { barrel: 0 }, Cmd::UnitEvent(7)], result: true, mirror: vec![] }
}

fn enabled(def: Definition, step: &Arc<Scripted>) -> Fake {
    Fake { def, steps: registry(step), model: MovementModel::Halo3, format: Some(TagFormat::Halo3), ..Default::default() }
}

#[test]
fn a_claimed_weapon_in_an_enabling_match_runs_the_step_and_not_halo_2_s_loop() {
    let step = Scripted::new(the_script(), HeatRule::default(), None);
    let t = triggers::Trigger { first: 0, second: 1, ..Default::default() };
    let mut host = enabled(two_barrels(t), &step);
    host.holder = u32::MAX;
    let mut body = weapon();
    body.put8(0x1a8, 0x41);
    let result = run(&mut host, &mut body);
    assert_eq!(result & 0xff, 1, "the step's result sets the byte");
    assert_eq!(body.b8(0x1a8), 0x01, "the latched bit of barrel 0 is cleared, its request bit untouched");
    assert_eq!(body.b8(0x1a8 + 0x34) & 1, 1, "barrel 1 is requested");
    assert_eq!(host.commands, [Cmd::UnitEvent(7)], "the others are the host's");
    assert!(!host.calls.iter().any(|c| c.starts_with("start") || c.starts_with("can fire")), "{:?}", host.calls);
    let seen = step.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].rate, 2, "the fake's tick is half a second");
    assert_eq!(seen[0].barrels.len(), 2);
    assert!(!seen[0].holder && !seen[0].not_ready);
}

#[test]
fn the_step_reads_the_inputs_and_the_barrels_from_the_body_and_the_frame() {
    let step = Scripted::new(TriggerOut::default(), HeatRule::default(), None);
    let t = triggers::Trigger { first: 0, second: 1, input: 0, ..Default::default() };
    let mut host = enabled(two_barrels(t), &step);
    host.start_ok = true;
    let mut body = weapon();
    // Barrel 1: state 1, burst counter 5 (`+1a4 + 34`, `+1`, `+6`).
    body.put8(0x1a4 + 0x34 + 1, 1);
    body.put16(0x1a4 + 0x34 + 6, 5);
    // Body `+16e` bit 1 is the first trigger's pressed input; bit 6 asks for
    // the alternate barrel.
    body.put8(FLAGS_16E, 2 | 0x40);
    run(&mut host, &mut body);
    let seen = step.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let tick = &seen[0];
    assert!(tick.inputs[0].down || tick.inputs[0].held, "{:?}", tick.inputs);
    assert!(tick.alt_barrel);
    assert_eq!(tick.barrels[0], BarrelNow { state: 0, burst: 0, can_start: true });
    assert_eq!(tick.barrels[1], BarrelNow { state: 1, burst: 5, can_start: true });
    assert!(host.calls.contains(&"start 0".to_string()) && host.calls.contains(&"start 1".to_string()));
}

#[test]
fn a_match_that_does_not_enable_the_step_or_a_format_it_does_not_claim_runs_halo_2() {
    for (model, format) in [(MovementModel::Halo3, TagFormat::Halo2)] {
        let step = Scripted::new(the_script(), HeatRule::default(), None);
        let t = triggers::Trigger { first: 1, second: 0xffff, ..Default::default() };
        let mut host = enabled(two_barrels(t), &step);
        host.model = model;
        host.format = Some(format);
        host.start_ok = true;
        let mut body = weapon();
        body.put8(0x210, 0x80);
        run(&mut host, &mut body);
        assert!(step.seen.lock().unwrap().is_empty(), "{model} {format:?}");
        assert!(host.calls.contains(&"start 1".to_string()), "Halo 2's loop ran: {:?}", host.calls);
        assert!(host.commands.is_empty());
    }
}

/// Another game's weapon under a model that does not enable it is a named
/// gap (a test run panics on every gap, `H2_GAPS=panic`).
#[test]
#[should_panic(expected = "the weapon has another game's data and the match's movement model does not enable it")]
fn another_game_s_weapon_under_a_model_that_does_not_enable_it_is_a_gap() {
    let step = Scripted::new(the_script(), HeatRule::default(), None);
    let t = triggers::Trigger { first: 1, second: 0xffff, ..Default::default() };
    let mut host = enabled(two_barrels(t), &step);
    host.model = MovementModel::Halo2;
    host.format = Some(TagFormat::Halo3);
    run(&mut host, &mut weapon());
}

/// An unported answer is a named gap; outside tests Halo 2's loop runs.
#[test]
#[should_panic(expected = "weapon (definition 0xffffffff): lock-on")]
fn an_unported_step_leaves_halo_2_s_loop_to_run() {
    let step = Scripted::new(the_script(), HeatRule::default(), Some("lock-on"));
    let t = triggers::Trigger { first: 1, second: 0xffff, ..Default::default() };
    let mut host = enabled(two_barrels(t), &step);
    host.start_ok = true;
    let mut body = weapon();
    body.put8(0x210, 0x80);
    run(&mut host, &mut body);
    assert_eq!(step.seen.lock().unwrap().len(), 1, "the step was asked");
    assert!(host.calls.contains(&"start 1".to_string()), "{:?}", host.calls);
    assert!(host.commands.is_empty());
}

fn hot(rule: HeatRule) -> (Fake, ObjectRecord, Arc<Scripted>) {
    let step = Scripted::new(TriggerOut::default(), rule, None);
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

#[test]
fn the_lock_facts_are_halo_2_s_owner_test_and_owner_link_for_a_player_holder() {
    use crate::weapon_steps::{Lock, LockFacts, TargetNow};
    let step = Scripted::new(TriggerOut::default(), HeatRule::default(), None);
    let t = triggers::Trigger { first: 0, second: 1, ..Default::default() };
    let mut host = enabled(two_barrels(t), &step);
    host.holder = 0x0001_0001;
    host.owner = 0x8001_0003;
    host.test_ok = true;
    host.test_word = 0x8001_0009;
    host.link_marker = 5;
    let mut body = weapon();
    // The weapon's holder handle is read when the flag bit says it is held.
    body.put8(FLAGS_12C, 1);
    body.put32(CHARGE_HANDLE, 0x8001_0004);
    run(&mut host, &mut body);
    let seen = step.seen.lock().unwrap();
    let got = seen.last().unwrap().lock.expect("a lock-on host answers the facts");
    let target = TargetNow { exists: true, ..Default::default() };
    let lock = Lock { handle: 0x8001_0009, marker: 5, target };
    assert_eq!(got, LockFacts { player: true, fresh: true, current: target, from_holder: Some(lock), from_owner: Some(lock) });
    assert!(host.calls.iter().any(|c| c.starts_with("owner test")) && host.calls.contains(&"owner link".to_string()));
}

#[test]
fn a_lock_that_halo_2_s_callees_do_not_hold_is_no_target_and_a_non_player_asks_nothing() {
    use crate::weapon_steps::LockFacts;
    let step = Scripted::new(TriggerOut::default(), HeatRule::default(), None);
    let t = triggers::Trigger { first: 0, second: 1, ..Default::default() };
    // A player with no lock: the callees answer no.
    let mut host = enabled(two_barrels(t), &step);
    host.holder = 0x0001_0001;
    host.owner = 0x8001_0003;
    run(&mut host, &mut weapon());
    assert_eq!(
        step.seen.lock().unwrap().last().unwrap().lock,
        Some(LockFacts { player: true, ..Default::default() })
    );
    // An AI's weapon (no player): the facts are the default and no callee runs.
    let mut host = enabled(two_barrels(t), &step);
    host.holder = u32::MAX;
    host.owner = 0x8001_0003;
    host.test_ok = true;
    run(&mut host, &mut weapon());
    assert_eq!(step.seen.lock().unwrap().last().unwrap().lock, Some(LockFacts::default()));
    assert!(!host.calls.iter().any(|c| c.starts_with("owner test") || c == "owner link"), "{:?}", host.calls);
}

#[test]
fn the_step_s_lock_states_land_in_halo_2_s_trigger_record() {
    let out = TriggerOut { mirror: vec![(6, 90), (0, 0)], ..Default::default() };
    let step = Scripted::new(out, HeatRule::default(), None);
    let t = triggers::Trigger { first: 0, second: 1, ..Default::default() };
    let mut host = enabled(two_barrels(t), &step);
    let mut body = weapon();
    body.put8(0x20c + 12, 5);
    run(&mut host, &mut body);
    assert_eq!((body.b8(0x20c), body.b16(0x20c + 2)), (6, 90), "locked, with its countdown, where Halo 2's HUD reads it");
    assert_eq!(body.b8(0x20c + 12), 0, "a trigger that left its lock state is cleared");
}
