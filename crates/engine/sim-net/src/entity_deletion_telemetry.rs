//! Deletion status for an entity known to a replication view.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeletionFlags {
    pub tracked: bool,
    pub marked: bool,
}

pub trait DeletionView {
    type Error;

    fn entity_at(&mut self, slot: usize) -> Result<u32, Self::Error>;
    fn deletion_flags(&mut self, slot: usize) -> Result<DeletionFlags, Self::Error>;
}

/// A recycled slot has no status for the old ID. A tracked entity
/// reports whether a deletion is pending.
pub fn deletion_status<V: DeletionView>(
    view: &mut V,
    slot: usize,
    entity_id: u32,
) -> Result<Option<bool>, V::Error> {
    if view.entity_at(slot)? != entity_id {
        return Ok(None);
    }
    let flags = view.deletion_flags(slot)?;
    Ok(flags.tracked.then_some(flags.marked))
}
