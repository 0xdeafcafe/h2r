//! The game owns the encounter. The agent owns the region receipt and
//! runs its bounded guest calls at the same boundary as other sim edits.
use super::{Call, Cx, Outcome, PendingCall, Shared};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static REGION: Mutex<(u64, u64, u64)> = Mutex::new((0, 0, 0));

/// Only a successful world.region.set may advance this counter. The
/// receipt of the final web removal supersedes the main publication.
pub fn incursion_commit(epoch: u64, map_tick: u64) -> u64 {
    let mut r = REGION.lock().unwrap_or_else(|e| e.into_inner());
    *r = (epoch, map_tick, r.2.wrapping_add(1).max(1));
    r.2
}

#[derive(Clone)]
pub struct IncursionRegion {
    epoch: u64,
    pub map_epoch: u64,
    pub commit: u64,
    lifetime: Arc<AtomicU64>,
}

impl IncursionRegion {
    pub fn bind(ctx: &mut crate::GameCtx<'_>, commit: u64) -> Result<Self, String> {
        let receipt = Self {
            epoch: ctx.edit_epoch(),
            map_epoch: ctx.map_epoch,
            commit,
            lifetime: ctx.edit_lifetime(),
        };
        let r = REGION.lock().unwrap_or_else(|e| e.into_inner());
        if !receipt.matches(*r) || ctx.at.map_ticks < r.1 {
            return Err("unacknowledged or stale Incursion region commit".into());
        }
        Ok(receipt)
    }

    fn matches(&self, (epoch, _, commit): (u64, u64, u64)) -> bool {
        commit != 0 && self.commit == commit && epoch == self.epoch && self.same_map()
    }

    pub fn current(&self) -> bool {
        self.matches(*REGION.lock().unwrap_or_else(|e| e.into_inner()))
    }

    // Cleanup can follow the next commit but must never cross an edit epoch.
    pub fn same_map(&self) -> bool {
        self.lifetime.load(Ordering::Acquire) == self.epoch
    }
}

type Task = Pin<Box<dyn Future<Output = Outcome> + Send>>;

/// In-process only. No RPC encodes a callback or selects a guest entry.
#[derive(Clone)]
pub struct IncursionCall(Arc<dyn Fn(Cx, u32) -> Task + Send + Sync>);

impl IncursionCall {
    pub(super) fn run(&self, cx: Cx, scratch: u32) -> Task {
        (self.0)(cx, scratch)
    }
}

impl std::fmt::Debug for IncursionCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("IncursionCall")
    }
}

impl PartialEq for IncursionCall {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

pub fn submit_incursion<F, Fut>(queue: &Shared, execute: F) -> Result<PendingCall, String>
where
    F: Fn(Cx, u32) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Outcome> + Send + 'static,
{
    let job = IncursionCall(Arc::new(move |cx, scratch| Box::pin(execute(cx, scratch))));
    super::submit(queue, Call::Incursion(job))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_last_ack_can_place_and_cleanup_cannot_cross_epochs() {
        let r = IncursionRegion {
            epoch: 5,
            map_epoch: 2,
            commit: 11,
            lifetime: Arc::new(AtomicU64::new(5)),
        };
        assert!(r.matches((5, 23, 11)));
        assert!(!r.matches((5, 23, 12)));
        assert!(!r.matches((4, 23, 11)));
        assert!(r.same_map());
        r.lifetime.store(6, Ordering::Release);
        assert!(!r.same_map());
        assert!(!r.matches((5, 23, 11)));
    }
}
