//! The object table the AI's entries keep between calls
//! (docs/rewrites/sim-objects/sim-rewrite-objects.md, "Reading the guest
//! again"): an entry takes the held table, brings it up to the guest in
//! place, runs on it, scatters what it changed and puts it back. The next
//! entry pays for what the guest wrote in between, not for the whole array.
//!
//! What the guest wrote comes from the runtime's write watch
//! ([`runtime::Guest::subscribe_writes`]): one subscription over the pages
//! the bodies and block headers sit on, drained at each entry. A body on a
//! page no store reached since the table last read it is not read again;
//! every other body is read and compared ([`ObjectTable::resync_with`]).
//! The headers, the bitmap and the allocation state are read every time (a
//! few bulk reads), so a slot the guest made, freed or gave another salt
//! is always seen.
//!
//! The pages vouch for a table only when it was read at the drain just
//! before this one: a nested entry (a callout's guest code calling another
//! entry) drains in between, and a table read before that drain is then
//! compared in whole, never trusted. A memory that is not the runtime's
//! (a test's) has no watch, and every body is compared. Debug builds and
//! `H2_OBJECTS_COMPARE` check each in-place read against a whole import.

use std::sync::{LazyLock, Mutex, MutexGuard};

use guest_layout::memory::GuestMemory;
use runtime::{DirtyRange, Guest, WatchId};
use sim_objects::heap::BLOCK_HEADER;
use sim_objects::{AnyWritten, ObjectTable, Unwritten};

/// The watch's owner name.
const OWNER: &str = "sim-ai entry objects";
const PAGE_SHIFT: u32 = 12;

/// Tables held at most: the outer entry's and a nested entry's.
const HELD: usize = 2;

/// A table an entry holds, and the drain it agrees with the guest at
/// (`None`: no drain vouches for it).
struct Held {
    table: ObjectTable,
    at: Option<u64>,
}

/// The tables between entries and the watch over the guest's writes.
#[derive(Default)]
pub struct EntryObjects {
    held: Vec<Held>,
    writes: ObjectWrites,
    /// Whole imports made, for the tests.
    imports: u64,
    /// Reads the watch vouched for, for the tests.
    vouched: u64,
}

static ENTRY_OBJECTS: LazyLock<Mutex<EntryObjects>> = LazyLock::new(Default::default);

fn lock() -> MutexGuard<'static, EntryObjects> {
    ENTRY_OBJECTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The object table an entry runs on, as the guest has it now, and the drain
/// to [`put`] it back with.
pub fn take(m: &mut dyn GuestMemory) -> (ObjectTable, Option<u64>) {
    lock().take(m)
}

/// The entry's table back, after its scatter: the next entry starts from it.
pub fn put(table: ObjectTable, at: Option<u64>) {
    lock().put(table, at)
}

impl EntryObjects {
    /// [`take`]: the freshest held table read again in place, with the
    /// watch's pages when it vouches for it; a whole import when none is
    /// held or the guest's array is another one.
    pub fn take(&mut self, m: &mut dyn GuestMemory) -> (ObjectTable, Option<u64>) {
        let held = self.held.pop();
        if m.machine().is_none() {
            let (table, imported) = sync(&*m, held.map(|h| h.table), &AnyWritten);
            self.imports += u64::from(imported);
            return (table, None);
        }
        let g = m.machine_mut().expect("a memory with a machine lends it");
        let since = self.writes.drain(g);
        let vouched = held.as_ref().is_some_and(|h| h.at.is_some() && h.at == since);
        let (table, imported) = {
            let guest: &Guest = g;
            let pages = Pages { writes: &self.writes, guest };
            let unwritten: &dyn Unwritten = if vouched { &pages } else { &AnyWritten };
            sync(guest, held.map(|h| h.table), unwritten)
        };
        self.imports += u64::from(imported);
        self.vouched += u64::from(vouched);
        let at = self.writes.watch(g, &table);
        (table, at)
    }

    /// [`put`]. A table with a write not scattered is not vouched for.
    pub fn put(&mut self, table: ObjectTable, at: Option<u64>) {
        let at = at.filter(|_| !table.is_dirty());
        self.held.push(Held { table, at });
        if self.held.len() > HELD {
            self.held.remove(0);
        }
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

/// `held` read again in place, `unwritten` vouching for what the guest left
/// alone, or a whole import in its place (`true`) when none is held or the
/// guest's array is another one.
fn sync(m: &dyn GuestMemory, held: Option<ObjectTable>, unwritten: &dyn Unwritten) -> (ObjectTable, bool) {
    if let Some(mut t) = held
        && matches!(t.resync_with(m, unwritten), Ok(true))
    {
        if cfg!(debug_assertions) || crate::world::objects_compare_on() {
            crate::world::assert_resync_is_import(m, &t);
        }
        return (t, false);
    }
    let table = match ObjectTable::import(m) {
        Ok(Some(t)) => t,
        Ok(None) | Err(sim_objects::ImportError::Fault(_)) => ObjectTable::default(),
        Err(e) => panic!("sim-ai entry: the guest's objects array is corrupt: {e:?}"),
    };
    (table, true)
}

/// One subscription to the guest's writes on the objects' pages.
struct Watch {
    id: WatchId,
    /// [`Guest::write_watch_epoch`] and the sim epoch when subscribed: a
    /// change means other pages back the same addresses, or the guest was
    /// put back, and the subscription starts over.
    epoch: ((u64, u64), u64),
    /// The virtual span watched, from the drain after it was set.
    span: Option<(u32, u32)>,
}

/// The write watch over the bodies and block headers, and the pages the
/// last drain found written.
#[derive(Default)]
struct ObjectWrites {
    watch: Option<Watch>,
    /// Drains so far: a table read right after drain `n` is vouched for by
    /// drain `n + 1`'s pages.
    drains: u64,
    ranges: Vec<DirtyRange>,
    /// Physical pages written, one bit each, from the last drain.
    written: Vec<u64>,
}

impl ObjectWrites {
    /// Take the pages written since the last drain. `Some(n)`: they are
    /// every write since drain `n`. `None`: the subscription is new (none,
    /// or the guest's layout or the sim moved), and vouches for nothing.
    fn drain(&mut self, g: &mut Guest) -> Option<u64> {
        let since = self.drains;
        self.drains += 1;
        self.written.fill(0);
        let epoch = (g.write_watch_epoch(), sim_core::epoch::SIM.get());
        if let Some(w) = &self.watch
            && w.epoch == epoch
            && g.take_dirty_into(w.id, &mut self.ranges).is_ok()
        {
            for r in &self.ranges {
                let first = (r.addr & 0x7fff_ffff) >> PAGE_SHIFT;
                for page in first..first + (r.len >> PAGE_SHIFT) {
                    let word = page as usize / 64;
                    if self.written.len() <= word {
                        self.written.resize(word + 1, 0);
                    }
                    self.written[word] |= 1 << (page % 64);
                }
            }
            return Some(since);
        }
        for (id, owner) in g.write_watch_owners() {
            if owner == OWNER {
                g.unsubscribe_writes(id);
            }
        }
        self.watch = Some(Watch { id: g.subscribe_writes(OWNER), epoch, span: None });
        None
    }

    /// After a read of `table`: watch the span its bodies and block headers
    /// sit on (the object memory pool's region, and every body), when it is
    /// not watched yet. The drain the table is vouched at, `None` with no
    /// subscription.
    fn watch(&mut self, g: &mut Guest, table: &ObjectTable) -> Option<u64> {
        let w = self.watch.as_mut()?;
        let at = Some(self.drains);
        let mut span: Option<(u32, u32)> = None;
        let mut take = |lo: u32, hi: u32| {
            if lo < hi {
                span = Some(span.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
            }
        };
        let (base, size) = table.heap().region();
        take(base, base.saturating_add(size));
        let (low, high) = (table.heap().lowest(), table.heap().highest());
        if low != 0 {
            take(low, high.saturating_add(BLOCK_HEADER));
        }
        for (_, r) in table.iter() {
            if r.body_addr != 0 && !r.body.is_empty() {
                take(r.body_addr, r.body_addr.saturating_add(r.body.len() as u32));
            }
        }
        let Some((lo, hi)) = span else { return at };
        if w.span.is_some_and(|(a, b)| a <= lo && hi <= b) {
            return at;
        }
        let union = w.span.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi)));
        for (a, b) in [union, (lo, hi)] {
            if g.watch_virtual_read(w.id, a, (b - a) as usize).is_ok() {
                w.span = Some((a, b));
                return at;
            }
        }
        at
    }
}

/// The last drain's pages, as [`Unwritten`]: a range is unwritten when it
/// lies in the watched span and none of its pages was written.
struct Pages<'a> {
    writes: &'a ObjectWrites,
    guest: &'a Guest,
}

impl Unwritten for Pages<'_> {
    fn unwritten(&self, addr: u32, len: u32) -> bool {
        let Some((lo, hi)) = self.writes.watch.as_ref().and_then(|w| w.span) else { return false };
        let Some(end) = addr.checked_add(len) else { return false };
        if len == 0 || addr < lo || end > hi {
            return false;
        }
        (addr >> PAGE_SHIFT..=(end - 1) >> PAGE_SHIFT).all(|page| {
            let Some(folded) = self.guest.fold_address(page << PAGE_SHIFT) else { return false };
            let p = ((folded & 0x7fff_ffff) >> PAGE_SHIFT) as usize;
            self.writes.written.get(p / 64).is_none_or(|w| w & (1 << (p % 64)) == 0)
        })
    }
}

#[cfg(test)]
#[path = "object_writes_tests.rs"]
mod tests;
