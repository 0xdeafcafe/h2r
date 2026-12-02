//! The effects table read again after a callout over the runtime's write
//! watch (docs/rewrites/sim-world/sim-world-design.md, "The effects import"):
//! the array header and the bitmap are read every time, and an element is
//! read only when the guest may have written it since the table last agreed
//! with the guest.
//!
//! What the guest wrote comes from one subscription over the elements'
//! span (`[data, data + capacity * stride)`, [`EffectTable::elements_span`]),
//! drained at each read, the pages folded as for the objects
//! (`crate::object_writes`). The pages vouch for a table only when it was
//! read at the drain just before this one, which the table carries
//! ([`EffectTable::read_at`]); a decoded or newly imported table carries
//! none and is read whole. A table with a Rust write not scattered is read
//! whole too ([`EffectTable::resync_with`]). A memory that is not the
//! runtime's (a test's) has no watch, and every element is read. Debug
//! builds check each in-place read against a whole import.

use std::sync::atomic::Ordering;
use std::sync::{LazyLock, Mutex};

use guest_layout::memory::GuestMemory;
use runtime::Guest;
use sim_effects::table::{self, EffectTable};
use sim_objects::{AnyWritten, Unwritten};

use crate::object_writes::{NEXT_READER, ObjectWrites, Pages};

/// A reader of the effects table over one write watch: a table it read is
/// stamped with the drain it agrees with the guest at, and the next drain
/// vouches for it when the stamp is that drain's.
pub struct EffectReads {
    id: u32,
    writes: ObjectWrites,
    /// Whole imports made, for the tests.
    imports: u64,
    /// Reads the watch vouched for, for the tests.
    vouched: u64,
    /// The agent's counters for this reader (`profile.stores`), by `owner`.
    seam: &'static engine::store_stats::Seam,
}

impl EffectReads {
    /// A reader whose subscription is named `owner`.
    pub fn new(owner: &'static str) -> Self {
        Self {
            id: NEXT_READER.fetch_add(1, Ordering::Relaxed),
            writes: ObjectWrites::new(owner),
            imports: 0,
            vouched: 0,
            seam: engine::store_stats::seam(owner, "watched", ""),
        }
    }

    /// `effects` brought up to the guest: read again in place, the watch's
    /// pages vouching for the elements the guest left alone when the table
    /// was read at this watch's previous drain, else every element read; a
    /// whole import in its place when the guest's array is another one.
    /// Leaves the table clean and stamped with this drain.
    pub fn sync(&mut self, m: &mut dyn GuestMemory, effects: &Mutex<EffectTable>) {
        let _t = self.seam.time();
        let mut held = table::lock(effects);
        if m.machine().is_none() {
            self.seam.watched(false, 0);
            self.imports += u64::from(table::import_with(&*m, &mut held, &AnyWritten));
            held.set_read_at(None);
            return;
        }
        let g = m.machine_mut().expect("a memory with a machine lends it");
        let since = self.writes.drain(g);
        let vouched = since.is_some() && held.read_at() == since.map(|n| (self.id, n));
        let imported = {
            let guest: &Guest = g;
            let pages = Pages::new(&self.writes, guest);
            let unwritten: &dyn Unwritten = if vouched { &pages } else { &AnyWritten };
            table::import_with(guest as &dyn GuestMemory, &mut held, unwritten)
        };
        self.imports += u64::from(imported);
        self.vouched += u64::from(vouched);
        self.seam.watched(vouched, self.writes.pages_written());
        let at = self.writes.watch_span(g, held.elements_span());
        held.set_read_at(at.map(|n| (self.id, n)));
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

/// The world's reads of the effects table after a callout
/// (`crate::world::import_callout`), over their own write watch.
static WORLD_READS: LazyLock<Mutex<EffectReads>> = LazyLock::new(|| Mutex::new(EffectReads::new("sim-world effects")));

/// [`EffectReads::sync`] over the world's watch.
pub fn import_watched(m: &mut dyn GuestMemory, effects: &Mutex<EffectTable>) {
    WORLD_READS.lock().unwrap_or_else(|e| e.into_inner()).sync(m, effects);
}

#[cfg(test)]
#[path = "effect_writes_tests.rs"]
mod tests;
