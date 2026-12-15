//! The World owns the Havok heap and its write subscription together.
//! Until the remaining physics callbacks stop writing the arena, only
//! pages changed since this store's last successful read need refreshing.
//! See docs/engine/sim-world/sim-world.md, "The physics heap".

use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};

use guest_layout::memory::GuestMemory;
use sim_havok::heap::{BASE_GLOBAL, HEADER, Heap, ImportError};
use sim_havok::mem::ClassPages;
use sim_objects::{Unwritten, WrittenPages};
use sim_world::{RestoreError, Store, kind};

use crate::object_writes::{ObjectWrites, Pages, vouches};

pub(crate) static WATCH_HEAP: AtomicBool = AtomicBool::new(true);

pub struct PhysicsStore {
    heap: Heap,
    /// The page limit whose heap size the store takes besides retail's:
    /// the one `0x146b30` reserves at.
    limit: ClassPages,
    writes: ObjectWrites,
    read_at: Option<u64>,
}

impl PhysicsStore {
    /// A store at the game's page limit
    /// (`sim_physics_components::LIMITS`, as `0x146b30` reserves).
    pub fn new(heap: Heap) -> Self {
        let limits = crate::sim_physics_components::limits(crate::sim_physics_components::LIMITS);
        Self::with_limit(heap, ClassPages::new(limits.heap_pages))
    }

    pub fn with_limit(heap: Heap, limit: ClassPages) -> Self {
        Self {
            heap,
            limit,
            writes: ObjectWrites::new("sim-world physics"),
            read_at: None,
        }
    }

    pub fn heap(&self) -> &Heap {
        &self.heap
    }

    /// Refresh the globals and the reserved block. Count only block bytes
    /// in the returned copy volume. The seven globals are always read.
    pub(crate) fn import(&mut self, m: &mut dyn GuestMemory) -> usize {
        self.import_with_watch(m, WATCH_HEAP.load(Ordering::Relaxed))
    }

    fn import_with_watch(&mut self, m: &mut dyn GuestMemory, enabled: bool) -> usize {
        let seam = engine::seam_static!("world import physics", "watched", "bytes");
        let _timer = seam.time();
        let stamp = self.read_at.take();
        let Some(g) = m.machine_mut().filter(|_| enabled) else {
            let copied = refresh(&mut self.heap, self.limit, m, None).unwrap_or(0);
            seam.watched(false, 0);
            seam.items(copied as u64, 0);
            return copied;
        };
        let known = vouches(self.writes.drain(g), stamp);
        let pages = Pages::new(&self.writes, g);
        let dirty = if known { pages.written_pages() } else { None };
        let copied = refresh(&mut self.heap, self.limit, g, dirty);
        let span = self
            .heap
            .base()
            .checked_sub(HEADER)
            .and_then(|lo| Some((lo, lo.checked_add(self.heap.bytes.len() as u32)?)));
        // A refused refresh keeps the last heap and no read stamp: the
        // next refresh reads the whole block.
        if copied.is_some() {
            self.read_at = self.writes.watch_block(g, span);
        }
        let copied = copied.unwrap_or(0);
        let kept = self.heap.bytes.len() - copied;
        seam.watched(kept != 0, self.writes.pages_written());
        seam.items(copied as u64, kept as u64);
        copied
    }
}

/// Let the heap validate its header on every refresh. Only an exact match
/// with the previous block (its address and its length) can reuse bytes,
/// even if a new allocation lies entirely inside the watch's span.
///
/// A header whose size `limit` does not take, or a heap with a page that
/// faults, is refused by name: a `gap`, logged once, the heap kept as it
/// was (the import probes every page before it changes the heap) and
/// `None`.
fn refresh(heap: &mut Heap, limit: ClassPages, m: &dyn GuestMemory, dirty: Option<WrittenPages<'_>>) -> Option<usize> {
    let previous = heap.base().checked_sub(HEADER).map(|at| (at, heap.bytes.len()));
    let mut copied = 0;
    let read = heap.import_in_place(limit, |at, buf| {
        // The globals and the header's 8 bytes are read whole and not
        // counted; the block is the one read longer than the header at
        // the base.
        if at == sim_havok::heap::GLOBALS || buf.len() <= HEADER as usize {
            return m.read(at, buf).ok();
        }
        let len = buf.len() as u32;
        if let Some(pages) = dirty.filter(|p| previous == Some((at, buf.len())) && p.covers(at, len)) {
            // Clip the first and last pages to the eight-byte header and
            // partial tail. Read consecutive pages in a single operation.
            let mut ranges = pages.ranges().peekable();
            while let Some((lo, mut hi)) = ranges.next() {
                while let Some((_, next)) = ranges.next_if(|&(start, _)| start == hi) {
                    hi = next;
                }
                let (lo, hi) = (lo.max(at), hi.min(at + len));
                if lo < hi {
                    m.read(lo, &mut buf[(lo - at) as usize..(hi - at) as usize])
                        .ok()?;
                    copied += (hi - lo) as usize;
                }
            }
        } else {
            m.read(at, buf).ok()?;
            copied = buf.len();
        }
        Some(())
    });
    match read {
        Ok(()) => Some(copied),
        Err(ImportError::Size(size)) => {
            logging::warn_once!(
                target: "gap",
                "physics: the Havok heap at [{BASE_GLOBAL:#x}] names {size:#x} bytes, neither retail's {:#x} nor the page limit's {:#x}; the store keeps its last heap",
                sim_havok::heap::HEAP_SIZE,
                limit.heap_bytes()
            );
            None
        }
        Err(e) => {
            logging::warn_once!(
                target: "gap",
                "physics: the Havok heap at [{BASE_GLOBAL:#x}] is unreadable ({e:?}); the store keeps its last heap"
            );
            None
        }
    }
}

impl Store for PhysicsStore {
    fn kind(&self) -> u16 {
        kind::PHYSICS
    }
    fn version(&self) -> u16 {
        Heap::VERSION
    }
    fn encode(&self) -> Vec<u8> {
        self.heap.encode()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(Heap::decode(version, body, self.limit)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        self.heap = *state.downcast::<Heap>().expect("decoded physics store");
        self.read_at = None;
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

#[cfg(test)]
#[path = "physics_store_tests.rs"]
mod tests;
