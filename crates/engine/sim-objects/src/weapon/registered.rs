//! The registered step's rules in the weapon update ([`crate::weapon_steps`];
//! docs/games/h3/weapons.md, "What Halo 2's update does not do"). Halo 2's
//! update runs every weapon; two places ask the registry for a rule Halo 2
//! has no field for: the heat handling ([`heat`], the overheat latch in
//! [`super::state`]) and the charge arm ([`charge`], in [`super::triggers`]).
//!
//! A weapon takes a step's rules when a registered step claims its
//! definition's format and the match's model enables it
//! ([`WeaponSteps::route`]); every other weapon, and every weapon in a match
//! with no registered step, takes Halo 2's rules and asks the host for
//! nothing but its format.

use guest_layout::Datum;
use std::sync::Arc;

use super::*;
use crate::movement::MovementModel;
use crate::weapon_steps::{BarrelNow, ChargeRule, HeatRule, WeaponStepHost};

/// Body offset of the first barrel's record, and a record's size.
const BARREL_BASE: u32 = 0x1a4;
const BARREL_STRIDE: u32 = 0x34;

/// A host seen as the seam's [`WeaponStepHost`].
struct View<'a, H: WeaponHost>(&'a mut H);

impl<H: WeaponHost> WeaponStepHost for View<'_, H> {
    fn store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        self.0.step_store(kind)
    }
    fn weapon(&mut self, weapon: u32) -> Option<Arc<sim_tags::generated::Weap>> {
        self.0.step_weapon(weapon)
    }
}

/// The model whose registered step's rules this weapon takes, if one does
/// (the shared router, [`crate::weapon_steps::step_for`]); a weapon with a
/// game's data under a model that does not enable it is a named gap.
fn model_of<H: WeaponHost>(host: &mut H, datum: Datum) -> Option<MovementModel> {
    let steps = host.weapon_steps();
    if !steps.has_steps() {
        return None;
    }
    let data = crate::bridge::home(host.format_of(datum.raw()));
    let model = host.movement_model();
    crate::weapon_steps::step_for(&steps, model, data, datum.raw()).map(|(model, _)| model)
}

/// The barrels' state bytes and burst counters as the heat rule reads them.
fn barrels_now(body: &ObjectRecord, def: &Definition) -> Vec<BarrelNow> {
    (0..def.barrel_count.max(0) as u32)
        .map(|i| {
            let at = BARREL_BASE + BARREL_STRIDE * i;
            BarrelNow { state: body.b8(at + 1), burst: body.b16(at + 6) as i16 }
        })
        .collect()
}

/// The registered step's overheat rule; Halo 2's (no latch) when no step
/// runs this weapon or the step is unported.
pub(super) fn heat<H: WeaponHost>(host: &mut H, body: &ObjectRecord, object: u32, def: &Definition) -> HeatRule {
    let datum = body.field(ObjectCore::DEFINITION);
    let Some(model) = model_of(host, datum) else {
        return HeatRule::default();
    };
    let barrels = barrels_now(body, def);
    let steps = host.weapon_steps();
    let Some(step) = steps.step(model) else {
        return HeatRule::default();
    };
    let answer = step.heat(object, &barrels, &mut View(&mut *host));
    crate::weapon_steps::ran(answer, model, datum.raw()).unwrap_or_default()
}

/// The registered step's rule for charge trigger `trigger`; Halo 2's arm
/// when no step runs this weapon or the step is unported.
pub(super) fn charge<H: WeaponHost>(host: &mut H, body: &ObjectRecord, object: u32, trigger: u32) -> ChargeRule {
    let datum = body.field(ObjectCore::DEFINITION);
    let Some(model) = model_of(host, datum) else {
        return ChargeRule::default();
    };
    let steps = host.weapon_steps();
    let Some(step) = steps.step(model) else {
        return ChargeRule::default();
    };
    let answer = step.charge(object, trigger as u16, &mut View(&mut *host));
    crate::weapon_steps::ran(answer, model, datum.raw()).unwrap_or_default()
}
