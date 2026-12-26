//! Join requirements, creation data and parent links for replicated objects.

use crate::tags::{IdWire, NO_ENTITY};

/// Only objects in this source class can be omitted from a join when depleted.
pub const OPTIONAL_WHEN_DEPLETED: u8 = 2;

/// Vehicles and their turrets share the same join requirement. Other source
/// classes never need their damage state inspected.
pub fn required_to_join<E>(source: u8, depleted: impl FnOnce() -> Result<bool, E>) -> Result<bool, E> {
    Ok(source != OPTIONAL_WHEN_DEPLETED || !depleted()?)
}

/// The entity's object binding and the parent in its creation record.
/// The two can be absent independently.
pub trait TurretLinks {
    type Error;

    fn bind_object(&mut self, object: u32) -> Result<(), Self::Error>;
    fn parent(&mut self) -> Result<u32, Self::Error>;
    fn set_parent(&mut self, slot: u32, id: u32) -> Result<(), Self::Error>;
}

/// Refresh the back reference before rotating the parent's four-bit salt.
/// Unlike allocating an entity, rotation allows the salt to wrap to zero.
pub fn rotate_turret_indices<L: TurretLinks>(object: u32, links: &mut L) -> Result<(), L::Error> {
    if object != u32::MAX {
        links.bind_object(object)?;
    }
    let parent = links.parent()?;
    if parent != NO_ENTITY {
        let slot = parent & ((1 << IdWire::RETAIL.index_bits) - 1);
        let salt = (parent >> 28) + 1;
        links.set_parent(slot, (salt << 28) | slot)?;
    }
    Ok(())
}

/// Item and device creation share a record. Publish each field before
/// sampling the next one, including when input and output overlap.
pub trait CreationData {
    type Error;

    fn clear(&mut self) -> Result<(), Self::Error>;
    fn definition(&mut self) -> Result<u32, Self::Error>;
    fn placement(&mut self) -> Result<i16, Self::Error>;
    fn equipment(&mut self) -> Result<u8, Self::Error>;
    fn object_word_24(&mut self) -> Result<u32, Self::Error>;

    fn set_definition(&mut self, tag: u32) -> Result<(), Self::Error>;
    fn set_placement(&mut self, index: i32) -> Result<(), Self::Error>;
    fn set_equipment(&mut self, index: u8) -> Result<(), Self::Error>;
    fn set_object_word(&mut self, value: u32) -> Result<(), Self::Error>;
}

/// The scenario placement expands to a signed word so the missing index
/// stays -1. The equipment index occupies only one byte of its cleared word.
pub fn build_creation_data<C: CreationData>(data: &mut C) -> Result<(), C::Error> {
    data.clear()?;
    let definition = data.definition()?;
    data.set_definition(definition)?;
    let placement = data.placement()?;
    data.set_placement(i32::from(placement))?;
    let equipment = data.equipment()?;
    data.set_equipment(equipment)?;
    let extra = data.object_word_24()?;
    data.set_object_word(extra)
}
