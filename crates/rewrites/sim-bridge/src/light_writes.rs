//! The lights table read again after a callout over the runtime's write
//! watch (docs/rewrites/sim-world/sim-world-design.md, "The lights import"):
//! a whole import of the guest's lights array is made only when the guest
//! may have written the array's header, elements or bitmap since the table
//! last agreed with it. Most callouts that declare the lights (the effect
//! event clock, which makes a light part only now and then) write none.
//!
//! What the guest wrote comes from one subscription over the array's span
//! ([`LightTable::read_span`]), drained at each read and folded as for the
//! objects (`crate::object_writes`). The pages vouch for a table read at or
//! after this watch's previous drain, which the table carries
//! ([`LightTable::read_at`], `crate::object_writes::vouches`); a table with
//! a Rust write not scattered, one decoded from a save, and one a whole
//! import made outside this reader are read whole. A memory that is not the
//! runtime's (a test's) has no watch, and every read is a whole import.
//! Debug builds check each kept table against a whole import.

use std::sync::{LazyLock, Mutex};

use guest_layout::memory::GuestMemory;
use runtime::Guest;
use sim_objects::lights::LightTable;
use sim_objects::store::{import_lights_with, lock_lights};
use sim_objects::{AnyWritten, Unwritten};

use crate::object_writes::{ObjectWrites, Pages, vouches};

/// A reader of the lights table over one write watch.
pub struct LightReads {
    writes: ObjectWrites,
    /// Whole imports made, for the tests.
    imports: u64,
    /// Reads the watch vouched for, for the tests.
    vouched: u64,
    /// The agent's counters for this reader (`profile.stores`), by `owner`.
    seam: &'static engine::store_stats::Seam,
}

impl LightReads {
    /// A reader whose subscription is named `owner`.
    pub fn new(owner: &'static str) -> Self {
        Self { writes: ObjectWrites::new(owner), imports: 0, vouched: 0, seam: engine::store_stats::seam(owner, "watched", "") }
    }

    /// `lights` brought up to the guest: kept when the watch vouches that
    /// the array is as the table read it, else a whole import. Leaves the
    /// table stamped with this drain.
    pub fn sync(&mut self, m: &mut dyn GuestMemory, lights: &Mutex<LightTable>) {
        let _t = self.seam.time();
        let mut held = lock_lights(lights);
        if m.machine().is_none() {
            self.seam.watched(false, 0);
            self.imports += u64::from(import_lights_with(&*m, &mut held, &AnyWritten));
            held.set_read_at(None);
            return;
        }
        let g = m.machine_mut().expect("a memory with a machine lends it");
        let since = self.writes.drain(g);
        let vouched = vouches(since, held.read_at());
        let imported = {
            let guest: &Guest = g;
            let pages = Pages::new(&self.writes, guest);
            let unwritten: &dyn Unwritten = if vouched { &pages } else { &AnyWritten };
            import_lights_with(guest as &dyn GuestMemory, &mut held, unwritten)
        };
        self.imports += u64::from(imported);
        self.vouched += u64::from(vouched);
        self.seam.watched(vouched, self.writes.pages_written());
        let at = self.writes.watch_span(g, held.read_span());
        held.set_read_at(at);
    }

    /// Whole imports made so far.
    pub fn imports(&self) -> u64 {
        self.imports
    }

    /// Reads the write watch vouched for so far.
    pub fn vouched(&self) -> u64 {
        self.vouched
    }
}

/// The world's reads of the lights table (`crate::world::import_callout`,
/// `crate::world::import_stores`), over their own write watch.
static WORLD_READS: LazyLock<Mutex<LightReads>> = LazyLock::new(|| Mutex::new(LightReads::new("sim-world lights")));

/// [`LightReads::sync`] over the world's watch.
pub fn import_watched(m: &mut dyn GuestMemory, lights: &Mutex<LightTable>) {
    WORLD_READS.lock().unwrap_or_else(|e| e.into_inner()).sync(m, lights);
}

#[cfg(test)]
#[path = "light_writes_tests.rs"]
mod tests;
