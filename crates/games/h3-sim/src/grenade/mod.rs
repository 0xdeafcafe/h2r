//! Halo 3's four grenade slots as a native sim system
//! (docs/games/h3/weapon-sim.md, "Grenade slots", slice 6), the step
//! `sim-objects` asks for a unit of a match whose globals are in Halo 3's
//! format and whose movement model enables it ([`sim_objects::grenade_steps`]).
//!
//! | Module | Holds |
//! |---|---|
//! | [`slots`] | the rules: the cycle, the pickup, the throw, the release, the death drop, the loadout, over a unit's [`Slots`] and the match's grenade [`Table`] |
//! | [`state`] | what the `H3` store keeps for a unit: the counts of slots 2 and 3 and the throw in flight |
//!
//! Slots 0 and 1, the selected byte and the wanted byte stay in the Halo 2
//! unit body (choice 5); the host passes them as [`Held`] and writes the
//! answer's slots back. The globals' grenade table is `matg`'s `h3_grenades`
//! block (choice 4, [`sim_tags::grenade`]). Events 14 and 22 carry the slot
//! in two bits for every match (choice 6, `sim-net`'s `events.rs`).
//!
//! Open, named in the slice 6 note: the XEX's own select, decrement and
//! release spawn were not located, so the rules marked D in [`slots`] are
//! this port's; the host wiring of the pickup, the throw and the drop (the
//! guest's code today) and the spawn at the release are the live bridge's.

use sim_objects::grenade_steps::{
    Dropped, GrenadeStep, GrenadeStepHost, Held, Loadout, Pickup, PICKUP_FLAG, Refused, Release, Slots, ThrowCtx,
    ThrowStart, Unported,
};
use sim_objects::movement::MovementModel;
use sim_tags::formats::TagFormat;

use crate::H3Store;

pub mod slots;
pub mod state;

#[cfg(test)]
mod tests;

pub use slots::Table;
pub use state::GrenadeState;

/// The step's gap when the host has no grenade table for the match.
pub const NO_TABLE: Unported = "the host holds no h3_grenades table for the match's globals";
/// The step's gap when the host has no `H3` store.
pub const NO_STORE: Unported = "the host holds no H3 store";

/// One answer of the step, for the agent API's capture
/// ([`sim_objects::steps::trace`]; `probe.weapon`'s `commands`).
fn note(unit: u32, what: impl FnOnce() -> String) {
    sim_objects::steps::trace("grenade", unit, what);
}

/// Tells the HUD the counts of slots 2 and 3 ([`sim_objects::hud_aux`]): the
/// render thread cannot reach the store they live in.
fn publish(unit: u32, high: [i8; 2]) {
    sim_objects::hud_aux::publish_high(unit, high);
}

/// Halo 3's grenades. The match's model is Halo 3's (the sandbox's key, as
/// the weapons' step).
pub struct Halo3Grenade;

/// The table and the store of a call: the table is read first, so its borrow
/// of the host ends before the store's begins.
fn parts(host: &mut dyn GrenadeStepHost) -> Result<(Table, &mut H3Store), Unported> {
    let grenades = host.grenades().ok_or(NO_TABLE)?;
    let table = Table::of(&grenades);
    let store = host
        .store(crate::store::KIND)
        .and_then(|s| s.as_any_mut())
        .and_then(|a| a.downcast_mut::<H3Store>())
        .ok_or(NO_STORE)?;
    Ok((table, store))
}

impl GrenadeStep for Halo3Grenade {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }

    fn claims(&self, format: TagFormat) -> bool {
        crate::lookup::has_data(format)
    }

    fn pick(&self, unit: u32, want: i16, third: i16, held: Held, host: &mut dyn GrenadeStepHost) -> Result<u16, Unported> {
        let (table, store) = parts(host)?;
        let high = store.grenade(unit).map_or([0; 2], |g| g.high);
        let slot = slots::pick(&Slots::join(held, high), &table, want, third);
        note(unit, || format!("pick {slot:#x} (want {want}, third {third})"));
        Ok(slot)
    }

    fn pickup(
        &self,
        unit: u32,
        item: u32,
        held: Held,
        host: &mut dyn GrenadeStepHost,
    ) -> Result<Option<Pickup>, Unported> {
        let (table, store) = parts(host)?;
        let state = store.grenade_mut(unit);
        let Some((slot, next)) = slots::pickup(&Slots::join(held, state.high), &table, item) else {
            note(unit, || format!("pickup of {item:#x} refused"));
            return Ok(None);
        };
        note(unit, || format!("pickup of {item:#x} fills slot {slot}"));
        state.high = next.high();
        publish(unit, state.high);
        Ok(Some(Pickup { slot, slots: next, flags: PICKUP_FLAG }))
    }

    fn start(
        &self,
        unit: u32,
        ctx: ThrowCtx,
        held: Held,
        host: &mut dyn GrenadeStepHost,
    ) -> Result<Result<ThrowStart, Refused>, Unported> {
        let (table, store) = parts(host)?;
        let state = store.grenade_mut(unit);
        let answer = slots::start(&Slots::join(held, state.high), &table, ctx);
        note(unit, || format!("throw start {answer:?}"));
        if let Ok(throw) = &answer {
            // A throw that never released (the animation was cut short) is
            // replaced by the new one.
            state.throwing = throw.slot as i8;
        }
        Ok(answer)
    }

    fn release(
        &self,
        unit: u32,
        slot: u8,
        ctx: ThrowCtx,
        held: Held,
        host: &mut dyn GrenadeStepHost,
    ) -> Result<Option<Release>, Unported> {
        let (table, store) = parts(host)?;
        let state = store.grenade_mut(unit);
        if state.throwing != slot as i8 {
            // A release with no start of that slot.
            note(unit, || format!("release of slot {slot} with no start"));
            return Ok(None);
        }
        state.throwing = state::NO_THROW;
        let out = slots::release(&Slots::join(held, state.high), &table, usize::from(slot), ctx.unlimited);
        note(unit, || format!("release {out:?}"));
        if let Some(r) = &out {
            state.high = r.slots.high();
            publish(unit, state.high);
        }
        Ok(out)
    }

    fn drops(&self, unit: u32, held: Held, host: &mut dyn GrenadeStepHost) -> Result<(Vec<Dropped>, Slots), Unported> {
        let (table, store) = parts(host)?;
        let state = store.grenade_mut(unit);
        let (items, next) = slots::drops(&Slots::join(held, state.high), &table);
        note(unit, || format!("drops {items:?}"));
        state.high = next.high();
        state.throwing = state::NO_THROW;
        publish(unit, state.high);
        Ok((items, next))
    }

    fn loadout(&self, unit: u32, load: Loadout, held: Held, host: &mut dyn GrenadeStepHost) -> Result<Slots, Unported> {
        let (table, store) = parts(host)?;
        let state = store.grenade_mut(unit);
        let next = slots::loadout(&Slots::join(held, state.high), &table, load);
        note(unit, || format!("loadout {next:?}"));
        state.high = next.high();
        state.throwing = state::NO_THROW;
        publish(unit, state.high);
        Ok(next)
    }

    fn forget(&self, unit: u32, host: &mut dyn GrenadeStepHost) {
        if let Some(store) =
            host.store(crate::store::KIND).and_then(|s| s.as_any_mut()).and_then(|a| a.downcast_mut::<H3Store>())
        {
            store.remove_grenades(unit);
        }
        sim_objects::hud_aux::forget(unit);
    }
}
