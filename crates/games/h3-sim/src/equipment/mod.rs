//! Halo 3's deployable equipment as a native sim system
//! (docs/games/h3/equipment.md), the step `sim-objects` asks for an item of a
//! match whose equipment is in Halo 3's format and whose movement model
//! enables it ([`sim_objects::equipment_steps`]).
//!
//! | Module | Holds |
//! |---|---|
//! | [`params`] | the kinds and a converted `eqip`'s numbers (its extension area) |
//! | [`rules`] | what a use deploys and what each kind asks of the world each tick |
//! | [`state`] | what the `H3` store keeps for a deployed item |
//! | [`slot`] | what the `H3` store keeps for a unit's equipment slot |
//!
//! The kind comes from the sandbox role the converter ran under
//! (`h3_convert::arsenal::Deployable`); the numbers are the tag's where it
//! has them. The host's part, named in the doc's "Gaps": the use input and
//! the unit's held charges, spawning the item's object, calling [`Halo3Equipment::tick`]
//! for it, answering `near`, and applying each [`sim_objects::equipment_steps::Action`]
//! (`sim_bridge::sim_equipment`).

use sim_objects::equipment_steps::{Action, Deploy, EquipmentStep, EquipmentStepHost, Held, Item, Refused, Unported, Use};
use sim_objects::movement::MovementModel;
use sim_tags::formats::TagFormat;

use crate::H3Store;

pub mod params;
pub mod rules;
pub mod slot;
pub mod state;

#[cfg(test)]
mod tests;

pub use params::{Kind, Params};
pub use slot::Slot;
pub use state::ItemState;

/// The step's gap when the host has no `H3` store.
pub const NO_STORE: Unported = "the host holds no H3 store";
/// The step's gap when a deployed item's definition is no Halo 3 deployable.
pub const NOT_HALO_3: Unported = "the item's definition carries no Halo 3 equipment kind";

/// Halo 3's equipment. The match's model is Halo 3's (the sandbox's key, as
/// the weapons' and grenades' steps).
pub struct Halo3Equipment;

fn store(host: &mut dyn EquipmentStepHost) -> Result<&mut H3Store, Unported> {
    host.store(crate::store::KIND)
        .and_then(|s| s.as_any_mut())
        .and_then(|a| a.downcast_mut::<H3Store>())
        .ok_or(NO_STORE)
}

impl EquipmentStep for Halo3Equipment {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }

    fn claims(&self, format: TagFormat) -> bool {
        crate::lookup::has_data(format)
    }

    fn deployable(&self, format: TagFormat, word: &dyn Fn(u32) -> u32) -> bool {
        Params::read(format, word).is_some_and(|p| p.kind.deployable())
    }

    fn deploy(
        &self,
        format: TagFormat,
        word: &dyn Fn(u32) -> u32,
        request: &Use,
        _host: &mut dyn EquipmentStepHost,
    ) -> Result<Result<Deploy, Refused>, Unported> {
        Ok(match Params::read(format, word) {
            Some(p) => rules::deploy(&p, request),
            None => Err(Refused::NotDeployable),
        })
    }

    fn deployed(
        &self,
        format: TagFormat,
        word: &dyn Fn(u32) -> u32,
        item: &Item,
        host: &mut dyn EquipmentStepHost,
    ) -> Result<(), Unported> {
        let p = Params::read(format, word).ok_or(NOT_HALO_3)?;
        store(host)?.start_equipment(ItemState::new(item.handle, p.kind, item.owner));
        Ok(())
    }

    fn tick(
        &self,
        format: TagFormat,
        word: &dyn Fn(u32) -> u32,
        item: &Item,
        host: &mut dyn EquipmentStepHost,
    ) -> Result<Vec<Action>, Unported> {
        let Some(p) = Params::read(format, word) else {
            return Ok(Vec::new());
        };
        // An item the step did not see deploy is a pickup lying on the
        // ground: it does nothing.
        let Some(mut state) = store(host)?.equipment(item.handle).copied() else {
            return Ok(Vec::new());
        };
        // The owner is the step's own record of who deployed it; the host's
        // `item.owner` is a best-effort read.
        let item = Item { owner: state.owner, ..*item };
        let near = host.near(item.owner, item.position, rules::reach(&p));
        let actions = rules::tick(&p, &mut state, &item, &near);
        store(host)?.set_equipment(state);
        Ok(actions)
    }

    fn forget(&self, item: u32, host: &mut dyn EquipmentStepHost) {
        if let Ok(h3) = store(host) {
            h3.remove_equipment(item);
            h3.clear_slot(item);
        }
    }

    fn attached(&self, item: u32, object: u32, host: &mut dyn EquipmentStepHost) {
        if let Ok(h3) = store(host) {
            if let Some(mut state) = h3.equipment(item).copied() {
                state.child = object;
                h3.set_equipment(state);
            }
        }
    }

    fn children(&self, item: u32, host: &mut dyn EquipmentStepHost) -> Vec<u32> {
        let Ok(h3) = store(host) else { return Vec::new() };
        h3.equipment(item).map(|s| s.child).filter(|c| *c != state::NO_CHILD).into_iter().collect()
    }

    fn pickup(
        &self,
        format: TagFormat,
        word: &dyn Fn(u32) -> u32,
        unit: u32,
        definition: u32,
        host: &mut dyn EquipmentStepHost,
    ) -> Result<Result<Held, Refused>, Unported> {
        let Some(p) = Params::read(format, word).filter(|p| p.kind.deployable()) else {
            return Ok(Err(Refused::NotDeployable));
        };
        let h3 = store(host)?;
        if h3.slot(unit).is_some() {
            return Ok(Err(Refused::Holding));
        }
        let held = Held { definition, charges: p.charges.max(1) };
        h3.set_slot(unit, held);
        Ok(Ok(held))
    }

    fn held(&self, unit: u32, host: &mut dyn EquipmentStepHost) -> Result<Option<Held>, Unported> {
        Ok(store(host)?.slot(unit).map(Slot::held))
    }

    fn spent(&self, unit: u32, charges: i16, host: &mut dyn EquipmentStepHost) -> Result<(), Unported> {
        let h3 = store(host)?;
        if let Some(slot) = h3.slot(unit).copied() {
            h3.set_slot(unit, Held { definition: slot.definition, charges });
        }
        Ok(())
    }
}
