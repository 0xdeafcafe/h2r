//! The rules Halo 3's weapons add to Halo 2's update, over invented tag
//! data: the type-7 heat latch and spew-charge's charge rule. The tags are
//! `weap`s of zeros with the fields set by hand.

use std::sync::Arc;

use sim_objects::movement::MovementModel;
use sim_objects::weapon_steps::{BarrelNow, ChargeRule, HeatRule, NoHost, Route, WeaponStep, WeaponStepHost, WeaponSteps};
use sim_tags::formats::TagFormat;
use sim_tags::generated::{Weap, WeapBarrels, WeapH3Triggers, WeapTriggers};
use sim_tags::{Decode, Fault, TagBytes, TagLoc};
use sim_world::Store;

use super::heat::{self, kind};
use super::{Halo3Weapon, NO_WEAPON, charge};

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

/// A laser as the converter writes it: one trigger on Halo 2's charge arm
/// with spew-charge in its sidecar, a tracer barrel with no heat and a beam
/// barrel whose round fills the meter, type 7 in the extension.
fn laser_tag() -> Weap {
    let mut weap = Weap::decode(&Zeros, 0).expect("a weapon of zeros decodes");
    let mut t = WeapTriggers::decode(&Zeros, 0).unwrap();
    t.behavior = 3;
    t.primary_barrel_index = 0;
    t.secondary_barrel_index = 1;
    let mut h = WeapH3Triggers::decode(&Zeros, 0).unwrap();
    h.behavior_h3 = charge::SPEW_CHARGE;
    let (mut b0, mut b1) = (WeapBarrels::decode(&Zeros, 0).unwrap(), WeapBarrels::decode(&Zeros, 0).unwrap());
    b0.heat_generated_per_round = 0.0;
    b1.heat_generated_per_round = 1.0;
    weap.triggers = vec![t];
    weap.h3_triggers = vec![h];
    weap.barrels = vec![b0, b1];
    weap.h3_weapon_type = kind::SPLASER;
    weap
}

struct Host(Option<Arc<Weap>>);

impl WeaponStepHost for Host {
    fn store(&mut self, _: u16) -> Option<&mut dyn Store> {
        None
    }
    fn weapon(&mut self, _: u32) -> Option<Arc<Weap>> {
        self.0.clone()
    }
}

fn barrel(state: u8, burst: i16) -> BarrelNow {
    BarrelNow { state, burst }
}

// The heat latch.

#[test]
fn the_laser_latches_its_heat_while_a_heat_generating_barrel_bursts() {
    let heat_per_round = [0.0, 1.0];
    // Barrel 1 generates heat: firing, or a burst counter, latches.
    let r = heat::rule(kind::SPLASER, &heat_per_round, &[barrel(0, 0), barrel(1, 0)]);
    assert_eq!(r, HeatRule { latched: true, clears_hold: true });
    assert!(heat::rule(kind::SPLASER, &heat_per_round, &[barrel(0, 0), barrel(0, 4)]).latched);
    // Idle barrels do not.
    assert!(!heat::rule(kind::SPLASER, &heat_per_round, &[barrel(0, 0), barrel(0, 0)]).latched);
    // Barrel 0 generates none.
    assert!(!heat::rule(kind::SPLASER, &heat_per_round, &[barrel(1, 4), barrel(0, 0)]).latched);
    // Another type never latches.
    assert!(!heat::rule(4, &heat_per_round, &[barrel(1, 4), barrel(1, 4)]).latched);
}

#[test]
fn the_hold_bit_is_cleared_for_a_plasma_pistol_and_the_laser() {
    assert!(heat::rule(kind::PLASMA_PISTOL, &[], &[]).clears_hold);
    assert!(heat::rule(kind::SPLASER, &[], &[]).clears_hold);
    assert!(!heat::rule(4, &[], &[]).clears_hold);
}

#[test]
fn the_step_answers_the_heat_rule_from_the_tag() {
    let mut host = Host(Some(Arc::new(laser_tag())));
    let step = Halo3Weapon;
    assert_eq!(step.heat(1, &[barrel(0, 0), barrel(1, 0)], &mut host), Ok(HeatRule { latched: true, clears_hold: true }));
    assert_eq!(step.heat(1, &[barrel(0, 0); 2], &mut host), Ok(HeatRule { latched: false, clears_hold: true }));
    // A weapon of a type Halo 2 has (the rifle, 0) takes Halo 2's rule.
    let mut rifle = laser_tag();
    rifle.h3_weapon_type = 0;
    let mut host = Host(Some(Arc::new(rifle)));
    assert_eq!(step.heat(1, &[barrel(1, 1); 2], &mut host), Ok(HeatRule::default()));
}

// The charge rule.

#[test]
fn spew_charge_needs_a_fresh_press_and_fires_its_first_barrel_while_charging() {
    let rule = charge::rule(&laser_tag(), 0).unwrap();
    assert_eq!(rule, ChargeRule { fresh_press: true, spew_while_charging: true });
    // A trigger past the weapon's has none.
    assert_eq!(charge::rule(&laser_tag(), 1), Ok(ChargeRule::default()));
}

#[test]
fn every_other_behaviour_is_halo_2_s_charge_arm() {
    for b in [0, 1, 2, 3, 4, 5, 7] {
        let mut weap = laser_tag();
        weap.h3_triggers[0].behavior_h3 = b;
        assert_eq!(charge::rule(&weap, 0), Ok(ChargeRule::default()), "behaviour {b}");
    }
}

#[test]
fn a_weapon_with_triggers_and_no_sidecar_is_unported() {
    let mut weap = laser_tag();
    weap.h3_triggers.clear();
    assert_eq!(charge::rule(&weap, 0), Err(charge::NO_SIDECAR));
    weap.triggers.clear();
    assert_eq!(charge::rule(&weap, 0), Ok(ChargeRule::default()), "no triggers: nothing to add");
}

#[test]
fn the_step_answers_the_charge_rule_from_the_tag() {
    let mut host = Host(Some(Arc::new(laser_tag())));
    assert_eq!(Halo3Weapon.charge(1, 0, &mut host), Ok(ChargeRule { fresh_press: true, spew_while_charging: true }));
}

// The step.

#[test]
fn the_step_is_unported_without_a_weapon_record() {
    let step = Halo3Weapon;
    assert_eq!(step.heat(1, &[], &mut NoHost), Err(NO_WEAPON));
    assert_eq!(step.charge(1, 0, &mut NoHost), Err(NO_WEAPON));
}

#[test]
fn the_registry_holds_the_weapon_step_under_halo_3() {
    let step = Halo3Weapon;
    assert_eq!(step.model(), MovementModel::Halo3);
    assert!(step.claims(TagFormat::Halo3) && !step.claims(TagFormat::Halo2) && !step.claims(TagFormat::Halo1));
    let mut steps = WeaponSteps::default();
    crate::seam::register_weapons_in(&mut steps);
    assert_eq!(steps.route(MovementModel::Halo3, TagFormat::Halo3), Route::Registered(MovementModel::Halo3));
    assert_eq!(steps.route(MovementModel::Halo2, TagFormat::Halo3), Route::Gap(MovementModel::Halo2));
    assert_eq!(steps.route(MovementModel::Halo3, TagFormat::Halo2), Route::Halo2);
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
