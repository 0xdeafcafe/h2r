//! The game owns the encounter. The agent owns the region receipt and
//! runs its bounded guest calls at the same boundary as other sim edits.
use super::{Call, Cx, Outcome, PendingCall, Shared};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Default)]
struct Publication {
    epoch: u64,
    tick: u64,
    latest: u64,
    first: u64,
}

impl Publication {
    fn advance(&mut self, epoch: u64, tick: u64, retained_walk: bool) -> u64 {
        self.latest = self.latest.wrapping_add(1).max(1);
        if !retained_walk || self.epoch != epoch || self.latest == 1 {
            self.first = self.latest;
        }
        self.epoch = epoch;
        self.tick = tick;
        self.latest
    }
}

static REGION: Mutex<Publication> = Mutex::new(Publication { epoch: 0, tick: 0, latest: 0, first: 0 });

/// Only a successful world.region.set may advance this counter. The
/// receipt of the final web removal supersedes the main publication.
pub fn incursion_commit(epoch: u64, map_tick: u64, retained_walk: bool) -> u64 {
    REGION.lock().unwrap_or_else(|e| e.into_inner()).advance(epoch, map_tick, retained_walk)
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
        if !receipt.matches(*r) || ctx.at.map_ticks < r.tick {
            return Err("unacknowledged or stale Incursion region commit".into());
        }
        Ok(receipt)
    }

    fn matches(&self, r: Publication) -> bool {
        self.commit == r.latest && self.continues(r)
    }

    // Existing jobs also verify their own site and walk generation on use.
    // A new job must bind the latest nonce even on a retained walk.
    fn continues(&self, r: Publication) -> bool {
        self.commit != 0 && (r.first..=r.latest).contains(&self.commit)
            && r.epoch == self.epoch && self.same_map()
    }

    pub fn current(&self) -> bool {
        self.continues(*REGION.lock().unwrap_or_else(|e| e.into_inner()))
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
        let mut p = Publication { latest: 10, ..Default::default() };
        p.advance(5, 23, false);
        let bound = p;
        assert!(r.matches(p));
        assert!(!r.matches(Publication { epoch: 4, ..p }));
        p.advance(5, 24, true);
        assert!(r.continues(p));
        assert!(!r.matches(p));
        p.advance(5, 25, true);
        assert!(r.continues(p));
        assert!(!r.matches(p));
        p.advance(5, 26, false);
        p.advance(5, 27, true);
        assert!(!r.continues(p));
        assert!(r.same_map());
        r.lifetime.store(6, Ordering::Release);
        assert!(!r.same_map());
        assert!(!r.matches(bound));
    }
}
