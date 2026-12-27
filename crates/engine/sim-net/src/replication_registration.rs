//! Registration order for the game's simulation entity and event types.

use crate::tuning::{ENTITY_TYPES, EVENT_TYPES};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registration {
    Entity(usize),
    Event(usize),
    Counts { entities: usize, events: usize },
}

pub fn register_types<E>(mut apply: impl FnMut(Registration) -> Result<(), E>) -> Result<(), E> {
    for index in 0..ENTITY_TYPES {
        apply(Registration::Entity(index))?;
    }
    // Breakable surface damage is registered after the unit pickup event.
    for index in (0..2).chain(3..10).chain([2]).chain(10..EVENT_TYPES) {
        apply(Registration::Event(index))?;
    }
    apply(Registration::Counts {
        entities: ENTITY_TYPES,
        events: EVENT_TYPES,
    })
}
