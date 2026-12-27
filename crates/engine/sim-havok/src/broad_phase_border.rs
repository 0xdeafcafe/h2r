//! Halo's listener on the broad phase's border: what happens when a collidable
//! stops touching it (`0x00278a70`).

use crate::halo::callback::{PropertyList, search_properties};
use crate::halo::contact_filter::OWNER;

/// The collidable kind whose owner is an entity.
const ENTITY: u32 = 1;
/// An entity that belongs to no physics component.
const NO_COMPONENT: u32 = u32::MAX;
/// The component flag that says a body of it touches the border.
const TOUCHES_BORDER: u32 = 0x1000;

/// The collidable of a removal event. Its properties are its entity's.
pub trait LeavingCollidable: PropertyList {
    fn kind_is(&mut self, kind: u32) -> Result<bool, Self::Error>;
    /// Selects the owning entity. False when there is none.
    fn open_entity(&mut self) -> Result<bool, Self::Error>;
    /// The entity names no component, so the first one is taken.
    fn take_first_component(&mut self);
    /// Selects the component the low half of `component` indexes and reads its flags.
    fn component_flags(&mut self, component: u32) -> Result<u32, Self::Error>;
    /// Stores the selected component's flags.
    fn store_component_flags(&mut self, flags: u32) -> Result<(), Self::Error>;
}

/// The component of an entity that leaves the border no longer touches it.
/// An entity without the component property clears component 0, as retail does.
pub fn collidable_left_border<C: LeavingCollidable>(collidable: &mut C) -> Result<(), C::Error> {
    if !collidable.kind_is(ENTITY)? || !collidable.open_entity()? {
        return Ok(());
    }
    let component = match search_properties(collidable, OWNER)? {
        Some(NO_COMPONENT) => return Ok(()),
        Some(component) => component,
        None => {
            collidable.take_first_component();
            0
        }
    };
    let flags = collidable.component_flags(component)?;
    collidable.store_component_flags(flags & !TOUCHES_BORDER)
}
