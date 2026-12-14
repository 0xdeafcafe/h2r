//! The object table the AI's entries keep between calls
//! (docs/engine/sim-objects/sim-rewrite-objects.md, "Reading the guest
//! again"): an entry takes the held table, brings it up to the guest in
//! place, runs on it, scatters what it changed and puts it back. The next
//! entry pays for what the guest wrote in between, not for the whole array.
//!
//! What the guest wrote comes from the runtime's write watch
//! ([`runtime::Guest::subscribe_writes`]): one subscription over the pages
//! the headers, the bitmap, the bodies and the block headers sit on,
//! drained at each entry. [`Pages`] lists the pages written, and the table
//! visits only the slots whose header, bitmap bit or body lies on one
//! ([`ObjectTable::resync_with`]): a slot the guest made, freed or gave
//! another salt wrote its header and bit, so it is always seen. A body on
//! a page no store reached since the table last read it is not read again.
//!
//! Every drain of every reader takes the next number of one process-wide
//! sequence, and a read stamps its table with the number of the drain it
//! followed ([`ObjectTable::read_at`]). A reader's pages hold every write
//! since its own previous drain, so they vouch for a table read at or after
//! that drain, by any reader ([`vouches`]): the table agreed with the guest
//! then, and every later write is in the pages. A table read before it (a
//! nested entry, a callout's guest code calling another entry, drains in
//! between and takes the outer one's table read earlier) is compared in
//! whole, never trusted. A memory that is not the runtime's (a test's) has no
//! watch, and every body is compared. Debug builds and
//! `H2_OBJECTS_COMPARE` check each in-place read against a whole import.
//!
//! [`ObjectReads`] is the reader over one watch: the entries' tables and
//! their callouts' reads ([`sync`], `sim_ai_host::take_stores`) share one,
//! and the world's callout seam (`crate::world::import_object_table_watched`)
//! has its own, so neither's drains break the other's vouch. The effects'
//! reader (`crate::effect_writes`) keeps a watch of its own over the same
//! machinery (`ObjectWrites::watch_span`, `Pages`).

use std::cell::{Cell, OnceCell};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

use guest_layout::entry::Cx;
use guest_layout::memory::GuestMemory;
use runtime::{DirtyRange, Guest, WatchId};
use sim_objects::heap::BLOCK_HEADER;
use sim_objects::store::{SharedObjects, lock_objects};
use sim_objects::{AnyWritten, ObjectTable, Unwritten, WrittenPages};

use crate::world::WORLD_READS;

/// The World lends its table to the synchronous part of a unit or biped
/// update. Every suspension publishes it, so even a nested entry uses the
/// same records. No memory or table lock crosses a guest call. Checkpoints
/// run at quiescent boundaries, with the table back in the store.
pub(crate) struct UpdateObjects {
    world: SharedObjects,
    active: Option<ObjectTable>,
}

impl UpdateObjects {
    pub(crate) fn new(cx: &Cx) -> Self {
        // A differential harness owns its memory and its own store. Never
        // put the harness's objects in the running game's World.
        let world = if cx.process_memory().is_some() { crate::world::objects() } else { SharedObjects::default() };
        Self::acquire(cx, world)
    }

    fn acquire(cx: &Cx, world: SharedObjects) -> Self {
        let mut update = Self { world, active: None };
        update.resume(cx);
        update
    }

    pub(crate) fn resume(&mut self, cx: &Cx) {
        assert!(self.active.is_none(), "object update already owns the table");
        self.active = Some(cx.write(|m| {
            // A nested native writer or a restored section may have dirty
            // slots. Publish them before draining the guest's writes.
            let mut reads = WORLD_READS.lock().unwrap_or_else(|e| e.into_inner());
            let mut table = lock_objects(&self.world);
            table.scatter_dirty_at(m, "object update entry").expect("object update: scatter pending changes");
            reads.sync(m, &mut table);
            assert_ne!(table.data_addr(), 0, "object update without an objects array");
            std::mem::take(&mut *table)
        }));
    }

    pub(crate) fn publish(&mut self, cx: &Cx) {
        let table = self.active.as_mut().expect("object update suspended twice");
        if table.is_dirty() {
            cx.write(|m| {
                let mut reads = WORLD_READS.lock().unwrap_or_else(|e| e.into_inner());
                reads.publish_update(m, table);
            });
        }
        self.give_back();
    }

    fn give_back(&mut self) {
        if let Some(table) = self.active.take() {
            *lock_objects(&self.world) = table;
        }
    }

    #[cfg(test)]
    pub(crate) fn empty() -> Self {
        Self { world: SharedObjects::default(), active: Some(ObjectTable::default()) }
    }
}

impl Drop for UpdateObjects {
    fn drop(&mut self) {
        // Also return the store on early exit. A parked entry owns nothing.
        self.give_back();
    }
}

impl std::ops::Deref for UpdateObjects {
    type Target = ObjectTable;
    fn deref(&self) -> &ObjectTable {
        self.active.as_ref().expect("object update is suspended")
    }
}

impl std::ops::DerefMut for UpdateObjects {
    fn deref_mut(&mut self) -> &mut ObjectTable {
        self.active.as_mut().expect("object update is suspended")
    }
}

/// The entries' watch's owner name.
const OWNER: &str = "sim-ai entry objects";
const PAGE_SHIFT: u32 = 12;

/// Tables held at most: the outer entry's and a nested entry's.
const HELD: usize = 2;

/// The tables between entries and the reader over the guest's writes.
pub struct EntryObjects {
    held: Vec<ObjectTable>,
    reads: ObjectReads,
}

impl Default for EntryObjects {
    fn default() -> Self {
        Self { held: Vec::new(), reads: ObjectReads::new(OWNER) }
    }
}

static ENTRY_OBJECTS: LazyLock<Mutex<EntryObjects>> = LazyLock::new(Default::default);

fn lock() -> MutexGuard<'static, EntryObjects> {
    ENTRY_OBJECTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The object table an entry runs on, as the guest has it now.
pub fn take(m: &mut dyn GuestMemory) -> ObjectTable {
    lock().take(m)
}

/// The entry's table back, after its scatter: the next entry starts from it.
pub fn put(table: ObjectTable) {
    lock().put(table)
}

/// An entry's `table` read again after one of its callouts, over the
/// entries' watch: what the callee wrote is read, and a body on a page no
/// store reached is kept.
pub fn sync(m: &mut dyn GuestMemory, table: &mut ObjectTable) {
    lock().reads.sync(m, table)
}

impl EntryObjects {
    /// [`take`]: the freshest held table read again in place, with the
    /// watch's pages when it vouches for it; a whole import when none is
    /// held or the guest's array is another one.
    pub fn take(&mut self, m: &mut dyn GuestMemory) -> ObjectTable {
        let mut table = self.held.pop().unwrap_or_default();
        self.reads.sync(m, &mut table);
        table
    }

    /// [`put`]. A table with a write not scattered is read whole next time
    /// (`ObjectTable::resync_with` trusts no vouch for a dirty table).
    pub fn put(&mut self, table: ObjectTable) {
        self.held.push(table);
        if self.held.len() > HELD {
            self.held.remove(0);
        }
    }

    /// Whole imports made so far.
    pub fn imports(&self) -> u64 {
        self.reads.imports
    }

    /// Reads the write watch vouched for so far.
    pub fn vouched(&self) -> u64 {
        self.reads.vouched
    }

    /// Reads that found nothing to read so far ([`ObjectReads::skipped`]).
    pub fn skipped(&self) -> u64 {
        self.reads.skipped
    }
}

/// Reads of the entries' watch that found nothing to read so far.
pub fn skipped() -> u64 {
    lock().skipped()
}

/// The process-wide drain sequence: every reader's drains take the next
/// number, so drains of different readers are ordered.
static DRAIN_SEQ: AtomicU64 = AtomicU64::new(0);

/// Whether a drain whose pages hold every write since drain `since` (this
/// reader's previous one; `None` when the subscription is new) vouches for
/// a store stamped `stamp`: the store agreed with the guest right after
/// drain `stamp`, of whichever reader, so every write since is in the pages
/// when `stamp` is at or after `since`.
pub(crate) fn vouches(since: Option<u64>, stamp: Option<u64>) -> bool {
    matches!((since, stamp), (Some(p), Some(s)) if s >= p)
}

/// A reader of object tables over one write watch: a table it read is
/// stamped with the drain it agrees with the guest at
/// ([`ObjectTable::set_read_at`]), and a later drain vouches for it while
/// no drain of this reader fell between ([`vouches`]).
pub struct ObjectReads {
    writes: ObjectWrites,
    /// Whole imports made, for the tests.
    imports: u64,
    /// Reads the watch vouched for, for the tests.
    vouched: u64,
    /// Reads that found the table current, so none was made.
    skipped: u64,
    /// The agent's counters for this reader (`profile.stores`), by `owner`.
    seam: &'static engine::store_stats::Seam,
}

impl ObjectReads {
    /// A reader whose subscription is named `owner`.
    pub fn new(owner: &'static str) -> Self {
        Self {
            writes: ObjectWrites::new(owner),
            imports: 0,
            vouched: 0,
            skipped: 0,
            seam: engine::store_stats::seam(owner, "watched", "slots"),
        }
    }

    /// `table` brought up to the guest: read again in place, the watch's
    /// pages vouching for what the guest left alone when the table was read
    /// at or after this watch's previous drain, else every body compared; a whole
    /// import in its place when the guest's array is another one. Leaves
    /// the table clean and stamped with this drain.
    pub fn sync(&mut self, m: &mut dyn GuestMemory, table: &mut ObjectTable) {
        let _t = self.seam.time();
        let listed = sim_objects::table::LISTED_SLOTS.load(Ordering::Relaxed);
        self.sync_in(m, table);
        // The slots a listed read visited; a read that compares every body counts none.
        let visited = sim_objects::table::LISTED_SLOTS.load(Ordering::Relaxed).wrapping_sub(listed);
        self.seam.items(visited, 0);
    }

    fn sync_in(&mut self, m: &mut dyn GuestMemory, table: &mut ObjectTable) {
        if m.machine().is_none() {
            self.seam.watched(false, 0);
            self.imports += u64::from(sync_table(&*m, table, &AnyWritten));
            table.set_read_at(None);
            return;
        }
        let g = m.machine_mut().expect("a memory with a machine lends it");
        let since = self.writes.drain(g);
        let vouched = vouches(since, table.read_at());
        // No page of the table's headers, bitmap, bodies or pool was written since the table
        // agreed with the guest (a write elsewhere in the watched span, another array between
        // them, is none): when the array and the allocation state are the table's too, there
        // is nothing to read, and the walk over the slots, the bitmap and the pool is not made.
        let current = vouched && {
            let guest: &Guest = g;
            let pages = Pages { writes: &self.writes, guest };
            table.is_current(guest as &dyn GuestMemory, &pages).unwrap_or(false)
        };
        let imported = if current {
            self.skipped += 1;
            self.seam.items(0, u64::from(table.len()));
            if cfg!(debug_assertions) || crate::world::objects_compare_on() {
                crate::world::assert_resync_is_import(&*g as &dyn GuestMemory, table);
            }
            false
        } else {
            let guest: &Guest = g;
            let pages = Pages { writes: &self.writes, guest };
            let unwritten: &dyn Unwritten = if vouched { &pages } else { &AnyWritten };
            sync_table(guest, table, unwritten)
        };
        self.imports += u64::from(imported);
        self.vouched += u64::from(vouched);
        self.seam.watched(vouched, self.writes.pages_written());
        table.index_for_watch();
        let at = self.writes.watch(g, table);
        table.set_read_at(at);
    }

    /// A typed update changes fields on existing records. When we still
    /// have the very same watch and no guest store intervened, the body
    /// baselines are current. Mute only this watch for those writes. Other
    /// readers (AI, physics, save) still observe them. A simultaneous
    /// guest edit requires the ordinary three-way merge.
    fn publish_update(&mut self, m: &mut dyn GuestMemory, table: &mut ObjectTable) {
        if let Some(g) = m.machine_mut()
            && let Some(w) = &self.writes.watch
            && w.epoch == (g.write_watch_epoch(), sim_core::epoch::SIM.get())
            && vouches(self.writes.last, table.read_at())
            && let (Some((a, b)), Some((lo, hi))) = (w.span, table.read_span())
            && a <= lo && hi <= b && !g.has_dirty(w.id)
            && table.agrees_with(&*g as &dyn GuestMemory).unwrap_or(false)
            && let Ok(result) = g.writes_unreported(w.id, |g| table.publish_bodies(g as &mut dyn GuestMemory))
            && result.expect("object update: publish body edits")
        {
            // Treat the muted writes as a drain. Another table may have
            // been read by a different watch between this reader's last
            // drain and this update. This watch cannot vouch for it.
            self.writes.last = Some(DRAIN_SEQ.fetch_add(1, Ordering::Relaxed) + 1);
            table.set_read_at(self.writes.last);
            return;
        }
        table.scatter_dirty_at(m, "object update").expect("object update: scatter changed slots");
    }

    /// Whole imports made so far.
    pub fn imports(&self) -> u64 {
        self.imports
    }

    /// Reads the write watch vouched for so far.
    pub fn vouched(&self) -> u64 {
        self.vouched
    }

    /// Reads that found the table current, so no slot, bitmap word or block was read: the
    /// watch found no page written and the array and its allocation state are the table's
    /// ([`ObjectTable::is_current`]).
    pub fn skipped(&self) -> u64 {
        self.skipped
    }
}

/// `table` read again in place, `unwritten` vouching for what the guest
/// left alone, or replaced by a whole import (`true`) when the guest's
/// array is another one, or none was read into it yet.
fn sync_table(m: &dyn GuestMemory, table: &mut ObjectTable, unwritten: &dyn Unwritten) -> bool {
    if matches!(table.resync_with(m, unwritten), Ok(true)) {
        if cfg!(debug_assertions) || crate::world::objects_compare_on() {
            crate::world::assert_resync_is_import(m, table);
        }
        return false;
    }
    *table = match ObjectTable::import(m) {
        Ok(Some(t)) => t,
        Ok(None) | Err(sim_objects::ImportError::Fault(_)) => ObjectTable::default(),
        Err(e) => panic!("objects: the guest's objects array is corrupt: {e:?}"),
    };
    true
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

/// What [`Pages`] knows of a virtual page, from the last drain.
const UNKNOWN: u8 = 0;
const CLEAN: u8 = 1;
const WRITTEN: u8 = 2;

/// The write watch over the bodies and block headers, and the pages the
/// last drain found written.
pub(crate) struct ObjectWrites {
    owner: &'static str,
    watch: Option<Watch>,
    /// This reader's last drain, in the process-wide sequence: a read right
    /// after it is stamped with it.
    last: Option<u64>,
    ranges: Vec<DirtyRange>,
    /// Physical pages written, one bit each, from the last drain.
    written: Vec<u64>,
    /// The last drain found no page written.
    clean: bool,
    /// Each virtual page of the watched span, from `memo_base`: [`UNKNOWN`]
    /// until [`Pages`] first asks, then [`CLEAN`] or [`WRITTEN`], so a page
    /// many bodies and block headers share is folded once per drain.
    memo: Vec<Cell<u8>>,
    memo_base: u32,
    /// The virtual pages of the watched span the last drain found written,
    /// sorted, made when [`Pages`] is first asked to list them.
    listed: OnceCell<Vec<u32>>,
}

impl ObjectWrites {
    pub(crate) fn new(owner: &'static str) -> Self {
        Self {
            owner,
            watch: None,
            last: None,
            ranges: Vec::new(),
            written: Vec::new(),
            clean: false,
            memo: Vec::new(),
            memo_base: 0,
            listed: OnceCell::new(),
        }
    }

    /// Take the pages written since the last drain. `Some(n)`: they are
    /// every write since drain `n` (this reader's previous, in the
    /// process-wide sequence). `None`: the subscription is new (none, or
    /// the guest's layout or the sim moved), and vouches for nothing.
    pub(crate) fn drain(&mut self, g: &mut Guest) -> Option<u64> {
        let seq = DRAIN_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
        let previous = self.last.replace(seq);
        self.listed.take();
        let epoch = (g.write_watch_epoch(), sim_core::epoch::SIM.get());
        if let Some(w) = &self.watch
            && w.epoch == epoch
            && g.take_dirty_into(w.id, &mut self.ranges).is_ok()
        {
            self.clean = self.ranges.is_empty();
            if self.clean {
                return previous;
            }
            self.written.fill(0);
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
            self.memo.clear();
            if let Some((lo, hi)) = w.span {
                self.memo_base = lo >> PAGE_SHIFT;
                let pages = ((hi - 1) >> PAGE_SHIFT) - self.memo_base + 1;
                self.memo.resize(pages as usize, Cell::new(UNKNOWN));
            }
            return previous;
        }
        self.clean = false;
        self.written.fill(0);
        self.memo.clear();
        self.ranges.clear();
        for (id, owner) in g.write_watch_owners() {
            if owner == self.owner {
                g.unsubscribe_writes(id);
            }
        }
        self.watch = Some(Watch { id: g.subscribe_writes(self.owner), epoch, span: None });
        None
    }

    /// The number of this reader's last drain in the process-wide sequence, `None` before one.
    pub(crate) fn last_drain(&self) -> Option<u64> {
        self.last
    }

    /// Pages the last drain found written, anywhere the watch covers.
    pub(crate) fn pages_written(&self) -> u64 {
        self.ranges.iter().map(|r| u64::from(r.len >> PAGE_SHIFT)).sum()
    }

    /// After a read of `table`: watch the span its bodies and block headers
    /// sit on (the object memory pool's region, and every body), when it is
    /// not watched yet. The drain the table is vouched at, `None` with no
    /// subscription.
    fn watch(&mut self, g: &mut Guest, table: &ObjectTable) -> Option<u64> {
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
        // The headers, the bitmap and every body as the read found them.
        if let Some((lo, hi)) = table.read_span() {
            take(lo, hi);
        }
        self.watch_span(g, span)
    }

    /// A single movable allocation has no other live spans. Retire the
    /// previous pages on relocation or release instead of watching the
    /// entire gap between two unrelated addresses. Called just after a
    /// drain, under the same guest borrow as the full read of a new block.
    pub(crate) fn watch_block(&mut self, g: &mut Guest, span: Option<(u32, u32)>) -> Option<u64> {
        let watch = self.watch.as_mut()?;
        if watch.span.is_some() && watch.span != span {
            g.unsubscribe_writes(watch.id);
            watch.id = g.subscribe_writes(self.owner);
            watch.span = None;
        }
        self.watch_span(g, span)
    }

    /// After a read: watch `span` (`[lo, hi)`), when it is not watched yet,
    /// widening the watched span to cover it. The drain the read is
    /// vouched at, `None` with no subscription.
    pub(crate) fn watch_span(&mut self, g: &mut Guest, span: Option<(u32, u32)>) -> Option<u64> {
        let w = self.watch.as_mut()?;
        let at = self.last;
        let Some((lo, hi)) = span.filter(|(lo, hi)| lo < hi) else { return at };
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
pub(crate) struct Pages<'a> {
    writes: &'a ObjectWrites,
    guest: &'a Guest,
}

impl<'a> Pages<'a> {
    /// `writes`' last drain, its pages folded through `guest`.
    pub(crate) fn new(writes: &'a ObjectWrites, guest: &'a Guest) -> Self {
        Self { writes, guest }
    }
}

impl Unwritten for Pages<'_> {
    fn written_pages(&self) -> Option<WrittenPages<'_>> {
        let (lo, hi) = self.writes.watch.as_ref()?.span?;
        let pages = self.writes.listed.get_or_init(|| self.list(lo, hi));
        Some(WrittenPages { span: (lo, hi), pages })
    }

    fn unwritten(&self, addr: u32, len: u32) -> bool {
        let Some((lo, hi)) = self.writes.watch.as_ref().and_then(|w| w.span) else { return false };
        let Some(end) = addr.checked_add(len) else { return false };
        if len == 0 || addr < lo || end > hi {
            return false;
        }
        if self.writes.clean {
            return true;
        }
        (addr >> PAGE_SHIFT..=(end - 1) >> PAGE_SHIFT).all(|page| {
            let at = page.checked_sub(self.writes.memo_base);
            let Some(memo) = at.and_then(|i| self.writes.memo.get(i as usize)) else {
                return self.page_unwritten(page);
            };
            match memo.get() {
                CLEAN => true,
                WRITTEN => false,
                _ => {
                    let clean = self.page_unwritten(page);
                    memo.set(if clean { CLEAN } else { WRITTEN });
                    clean
                }
            }
        })
    }
}

impl Pages<'_> {
    /// The virtual pages of `[lo, hi)` whose physical page the last drain
    /// found written: each drained range is taken back through the
    /// mappings the span lies in, so the cost is the written ranges, not
    /// the span's pages.
    fn list(&self, lo: u32, hi: u32) -> Vec<u32> {
        let mut pages = Vec::new();
        if self.writes.clean {
            return pages;
        }
        let maps = self.guest.mappings();
        let first = maps.partition_point(|m| u64::from(m.virtual_start) + u64::from(m.len) <= u64::from(lo));
        for m in &maps[first..] {
            if m.virtual_start >= hi {
                break;
            }
            // The part of the span this mapping backs, virtual and physical.
            let (va, vb) = (m.virtual_start.max(lo), (u64::from(m.virtual_start) + u64::from(m.len)).min(u64::from(hi)) as u32);
            if va >= vb {
                continue;
            }
            let pa = m.physical_start + (va - m.virtual_start);
            let pb = pa + (vb - va);
            for r in &self.writes.ranges {
                let (ra, rb) = (r.addr & 0x7fff_ffff, (r.addr & 0x7fff_ffff).saturating_add(r.len));
                let (a, b) = (ra.max(pa), rb.min(pb));
                if a < b {
                    let (a, b) = (va + (a - pa), va + (b - pa));
                    pages.extend(a >> PAGE_SHIFT..=(b - 1) >> PAGE_SHIFT);
                }
            }
        }
        pages.sort_unstable();
        pages.dedup();
        pages
    }

    /// Whether the physical page behind virtual page `page` was not written
    /// since the last drain.
    fn page_unwritten(&self, page: u32) -> bool {
        let Some(folded) = self.guest.fold_address(page << PAGE_SHIFT) else { return false };
        let p = ((folded & 0x7fff_ffff) >> PAGE_SHIFT) as usize;
        self.writes.written.get(p / 64).is_none_or(|w| w & (1 << (p % 64)) == 0)
    }
}

#[cfg(test)]
#[path = "object_writes_tests.rs"]
mod tests;
