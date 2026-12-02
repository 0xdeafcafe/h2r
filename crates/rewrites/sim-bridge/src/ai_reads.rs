//! The AI's pools the entries and the world's callout seam read, kept between calls while the guest
//! leaves them alone (docs/rewrites/sim-ai/ai-boundary.md, "Two copies, one
//! state"): an entry's crossing in reads each pool's header, bitmap and
//! salts again, and a pool whose bytes no store reached since the last
//! entry read it is kept as held ([`sim_ai::Ai::refresh_with`]). What the
//! guest wrote comes from a write watch over every pool's array, as for the
//! objects (`crate::object_writes`). The blocks and words are read every
//! time.
//!
//! The watch vouches for a store only when it was read at the watch's
//! previous drain, which the store carries (`Ai::watched`): a nested entry
//! drains in between, and the outer entry's store is then read whole. A
//! memory that is not the runtime's (a test's) has no watch, and every
//! pool is read.

use std::sync::atomic::Ordering;
use std::sync::{LazyLock, Mutex, MutexGuard};

use guest_layout::memory::GuestMemory;
use runtime::Guest;
use sim_ai::Ai;
use sim_ai::guest::{ImportError, POOLS_KEPT, POOLS_READ};
use sim_objects::{AnyWritten, Unwritten};

use crate::object_writes::{NEXT_READER, ObjectWrites, Pages};

/// A reader of the AI store over one write watch.
pub struct AiReads {
    id: u32,
    writes: ObjectWrites,
    /// Crossings the watch vouched for, for the tests.
    vouched: u64,
    /// The agent's counters for this reader (`profile.stores`), by `owner`.
    seam: &'static engine::store_stats::Seam,
}

impl AiReads {
    pub fn new(owner: &'static str) -> Self {
        Self {
            id: NEXT_READER.fetch_add(1, Ordering::Relaxed),
            writes: ObjectWrites::new(owner),
            vouched: 0,
            seam: engine::store_stats::seam(owner, "watched", "pools"),
        }
    }

    /// `ai` brought up to the guest: [`Ai::refresh_with`] the watch's
    /// pages when the store was read at this watch's previous drain, else
    /// [`Ai::refresh`]. Leaves the store stamped with this drain.
    pub fn refresh(&mut self, m: &mut dyn GuestMemory, ai: &mut Ai) -> Result<(), ImportError> {
        let _t = self.seam.time();
        let (kept, read) = (POOLS_KEPT.load(Ordering::Relaxed), POOLS_READ.load(Ordering::Relaxed));
        let r = self.refresh_in(m, ai);
        let kept = POOLS_KEPT.load(Ordering::Relaxed).wrapping_sub(kept);
        self.seam.items(POOLS_READ.load(Ordering::Relaxed).wrapping_sub(read), kept);
        r
    }

    fn refresh_in(&mut self, m: &mut dyn GuestMemory, ai: &mut Ai) -> Result<(), ImportError> {
        let Some(g) = m.machine_mut() else {
            self.seam.watched(false, 0);
            ai.watched.read_at = None;
            return ai.refresh(&*m);
        };
        let since = self.writes.drain(g);
        let vouched = since.is_some() && ai.watched.read_at == since.map(|n| (self.id, n));
        ai.watched.read_at = None;
        {
            let guest: &Guest = g;
            let pages = Pages::new(&self.writes, guest);
            let unwritten: &dyn Unwritten = if vouched { &pages } else { &AnyWritten };
            ai.refresh_with(guest as &dyn GuestMemory, unwritten)?;
        }
        self.vouched += u64::from(vouched);
        self.seam.watched(vouched, self.writes.pages_written());
        let at = self.writes.watch_span(g, ai.read_span());
        ai.watched.read_at = at.map(|n| (self.id, n));
        Ok(())
    }

    /// Crossings the watch vouched for so far.
    pub fn vouched(&self) -> u64 {
        self.vouched
    }
}

/// The entries' reads ([`crate::sim_ai_entries`]).
static ENTRY_AI: LazyLock<Mutex<AiReads>> = LazyLock::new(|| Mutex::new(AiReads::new("sim-ai entry pools")));

fn lock() -> MutexGuard<'static, AiReads> {
    ENTRY_AI.lock().unwrap_or_else(|e| e.into_inner())
}

/// [`AiReads::refresh`] over the entries' watch.
pub fn refresh(m: &mut dyn GuestMemory, ai: &mut Ai) -> Result<(), ImportError> {
    lock().refresh(m, ai)
}

/// The world's reads after a callout (`crate::world::import_callout`): the
/// AI row's callouts read the store back after each guest call.
static CALLOUT_AI: LazyLock<Mutex<AiReads>> = LazyLock::new(|| Mutex::new(AiReads::new("sim-world ai")));

/// [`AiReads::refresh`] over the callout seam's watch.
pub fn refresh_callout(m: &mut dyn GuestMemory, ai: &mut Ai) -> Result<(), ImportError> {
    CALLOUT_AI.lock().unwrap_or_else(|e| e.into_inner()).refresh(m, ai)
}

#[cfg(test)]
#[path = "ai_reads_tests.rs"]
mod tests;
