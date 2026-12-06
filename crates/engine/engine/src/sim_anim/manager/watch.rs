//! Invalidation shared by derived animation tables held across segments.
use runtime::watch::DirtyRange;
use runtime::{Guest, WatchId};

#[derive(Default)]
pub(super) struct Watch {
    sim_epoch: u64,
    subscription: Option<((u64, u64), WatchId)>,
    /// The last [`Watch::drain`]'s written pages, kept between drains.
    written: Vec<DirtyRange>,
}

/// What [`Watch::drain`] found since the previous call.
pub(super) enum Drained<'a> {
    /// Nothing watched was written: every held value stands.
    Clean,
    /// These pages (ascending, in the folded view `0x80000000 | pa`) were
    /// written: a value read from one of them is stale, any other stands.
    Written(&'a [DirtyRange]),
    /// The subscription is new (first use, another layout or sim epoch, a
    /// full table): nothing held stands.
    Reset,
}

impl Watch {
    pub(super) fn refresh(
        &mut self,
        ram: &mut Guest,
        owner_name: &'static str,
        full: bool,
    ) -> (WatchId, bool) {
        if let Some(id) = self.current(ram, full)
            && !ram.has_dirty(id)
        {
            return (id, false);
        }
        (self.resubscribe(ram, owner_name), true)
    }

    /// [`Watch::refresh`] for a table whose values each sit on one page:
    /// written pages are drained and named, so the table drops only the
    /// values on them and the subscription (with every page it watches) is
    /// kept. Resubscribing on every write cost a subscriber's two bitmaps,
    /// the watch's union rebuilt on the unsubscribe and again on each page
    /// watched afresh, and every value read again (docs/rewrites/sim-anim/
    /// animation-manager.md, "Graph lookup").
    pub(super) fn drain(
        &mut self,
        ram: &mut Guest,
        owner_name: &'static str,
        full: bool,
    ) -> (WatchId, Drained<'_>) {
        if let Some(id) = self.current(ram, full) {
            if !ram.has_dirty(id) {
                return (id, Drained::Clean);
            }
            if ram.take_dirty_into(id, &mut self.written).is_ok() {
                return (id, Drained::Written(&self.written));
            }
        }
        (self.resubscribe(ram, owner_name), Drained::Reset)
    }

    /// The subscription, while it still stands for the guest's layout and
    /// the sim epoch it was made in, and the table is not full.
    fn current(&self, ram: &Guest, full: bool) -> Option<WatchId> {
        let (old, id) = self.subscription?;
        (old == ram.write_watch_epoch() && self.sim_epoch == sim_core::epoch::SIM.get() && !full)
            .then_some(id)
    }

    fn resubscribe(&mut self, ram: &mut Guest, owner_name: &'static str) -> WatchId {
        let epoch = ram.write_watch_epoch();
        for (id, owner) in ram.write_watch_owners() {
            if owner == owner_name {
                ram.unsubscribe_writes(id);
            }
        }
        let id = ram.subscribe_writes(owner_name);
        self.sim_epoch = sim_core::epoch::SIM.get();
        self.subscription = Some((epoch, id));
        id
    }
}

/// Whether folded address `at` lies on one of `written` (ascending,
/// disjoint, as [`Guest::take_dirty_into`] gives them).
pub(super) fn written_at(written: &[DirtyRange], at: u32) -> bool {
    let i = written.partition_point(|r| u64::from(r.addr) + u64::from(r.len) <= u64::from(at));
    written.get(i).is_some_and(|r| r.addr <= at)
}
