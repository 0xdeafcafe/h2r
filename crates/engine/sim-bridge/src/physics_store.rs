//! The World owns the Havok heap and its write subscription together.
//! Until the remaining physics callbacks stop writing the arena, only
//! pages changed since this store's last successful read need refreshing.
//! See docs/engine/sim-world/sim-world.md, "The physics heap".

use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};

use guest_layout::memory::GuestMemory;
use sim_havok::heap::{BASE_GLOBAL, HEADER, HEAP_SIZE, Heap};
use sim_objects::{Unwritten, WrittenPages};
use sim_world::{RestoreError, Store, kind};

use crate::object_writes::{ObjectWrites, Pages, vouches};

pub(crate) static WATCH_HEAP: AtomicBool = AtomicBool::new(true);

const BLOCK: u32 = HEADER + HEAP_SIZE;

pub struct PhysicsStore {
    heap: Heap,
    writes: ObjectWrites,
    read_at: Option<u64>,
}

impl PhysicsStore {
    pub fn new(heap: Heap) -> Self {
        Self {
            heap,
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
            let copied = refresh(&mut self.heap, m, None);
            seam.watched(false, 0);
            seam.items(copied as u64, 0);
            return copied;
        };
        let known = vouches(self.writes.drain(g), stamp);
        let pages = Pages::new(&self.writes, g);
        let dirty = if known { pages.written_pages() } else { None };
        let copied = refresh(&mut self.heap, g, dirty);
        let span = self
            .heap
            .base()
            .checked_sub(HEADER)
            .and_then(|lo| Some((lo, lo.checked_add(BLOCK)?)));
        self.read_at = self.writes.watch_block(g, span);
        let kept = self.heap.bytes.len() - copied;
        seam.watched(kept != 0, self.writes.pages_written());
        seam.items(copied as u64, kept as u64);
        copied
    }
}

/// Let the heap validate its header on every refresh. Only an exact match
/// with the previous block can reuse bytes, even if a new allocation lies
/// entirely inside the watch's span.
fn refresh(heap: &mut Heap, m: &dyn GuestMemory, dirty: Option<WrittenPages<'_>>) -> usize {
    let previous = heap.base().checked_sub(HEADER);
    let mut copied = 0;
    let ok = heap.import_in_place(|at, buf| {
        if buf.len() != BLOCK as usize {
            return m.read(at, buf).ok();
        }
        if let Some(pages) = dirty.filter(|p| Some(at) == previous && p.covers(at, BLOCK)) {
            // Clip the first and last pages to the eight-byte header and
            // partial tail. Read consecutive pages in a single operation.
            let mut ranges = pages.ranges().peekable();
            while let Some((lo, mut hi)) = ranges.next() {
                while let Some((_, next)) = ranges.next_if(|&(start, _)| start == hi) {
                    hi = next;
                }
                let (lo, hi) = (lo.max(at), hi.min(at + BLOCK));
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
    assert!(
        ok.is_some(),
        "physics: the Havok heap at [{BASE_GLOBAL:#x}] is unreadable or not retail's size"
    );
    copied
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
        Ok(Box::new(Heap::decode(version, body)?))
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
