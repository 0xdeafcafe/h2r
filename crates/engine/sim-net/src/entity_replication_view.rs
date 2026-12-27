//! Pending entity work for a replication view.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PendingEntities {
    pub creations: i32,
    pub updates: i32,
    pub deletions: i32,
}

/// A disabled view does not inspect its pending queues.
pub fn has_data_to_transmit<E>(
    enabled: bool,
    pending: impl FnOnce() -> Result<PendingEntities, E>,
) -> Result<bool, E> {
    if !enabled {
        return Ok(false);
    }
    let pending = pending()?;
    Ok(pending.creations != 0 || pending.updates != 0 || pending.deletions != 0)
}

/// The pending work associated with a live entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveEntityWork {
    pub deleting: bool,
    pub dirty_fields: u32,
}

pub const LIVE_ENTITY_STATE: u16 = 3;

pub trait EntityDirtyView {
    type Error;

    fn row_state(&mut self) -> Result<u16, Self::Error>;
    fn live_work(&mut self) -> Result<LiveEntityWork, Self::Error>;
    fn pending_update_fields(&mut self, work: LiveEntityWork) -> u32;
    fn pending_update_count(&mut self) -> Result<u32, Self::Error>;
    fn set_pending_update_count(&mut self, previous: u32, count: u32) -> Result<(), Self::Error>;
    fn live_dirty_fields(&mut self) -> Result<u32, Self::Error>;
    fn inactive_dirty_fields(&mut self) -> Result<u32, Self::Error>;
    fn set_live_dirty_fields(&mut self, fields: u32) -> Result<(), Self::Error>;
    fn set_inactive_dirty_fields(&mut self, fields: u32) -> Result<(), Self::Error>;
}

/// Add the dirty fields to a row. A live entity enters the update queue
/// when its previous dirty mask was empty and it has no pending deletion.
pub fn set_entity_dirty<V: EntityDirtyView>(view: &mut V, fields: u32) -> Result<(), V::Error> {
    if view.row_state()? != LIVE_ENTITY_STATE {
        let existing = view.inactive_dirty_fields()?;
        return view.set_inactive_dirty_fields(existing | fields);
    }
    let work = view.live_work()?;
    let existing = if work.deleting {
        work.dirty_fields
    } else {
        if view.pending_update_fields(work) == 0 {
            let count = view.pending_update_count()?;
            view.set_pending_update_count(count, count.wrapping_add(1))?;
        }
        view.live_dirty_fields()?
    };
    view.set_live_dirty_fields(existing | fields)
}
