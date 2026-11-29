//! Invalidation shared by derived animation tables held across segments.
use runtime::{Guest, WatchId};

#[derive(Default)]
pub(super) struct Watch {
    sim_epoch: u64,
    subscription: Option<((u64, u64), WatchId)>,
}

impl Watch {
    pub(super) fn refresh(
        &mut self,
        ram: &mut Guest,
        owner_name: &'static str,
        full: bool,
    ) -> (WatchId, bool) {
        let epoch = ram.write_watch_epoch();
        let sim_epoch = sim_core::epoch::SIM.get();
        if let Some((old, id)) = self.subscription
            && old == epoch
            && self.sim_epoch == sim_epoch
            && !full
            && !ram.has_dirty(id)
        {
            return (id, false);
        }
        for (id, owner) in ram.write_watch_owners() {
            if owner == owner_name {
                ram.unsubscribe_writes(id);
            }
        }
        let id = ram.subscribe_writes(owner_name);
        self.sim_epoch = sim_epoch;
        self.subscription = Some((epoch, id));
        (id, true)
    }
}
