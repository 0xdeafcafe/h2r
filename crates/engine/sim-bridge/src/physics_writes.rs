//! Incremental reads of the world's Havok snapshot. Only the guest mutates
//! the running heap. A restore or a full import outside this reader breaks
//! the chain even if the allocation is at the same address.

use crate::object_writes::{ObjectWrites, Pages};
use guest_layout::memory::GuestMemory;
use runtime::Guest;
use sim_havok::heap::{GLOBALS, HEADER, HEAP_SIZE, Heap};
use sim_objects::Unwritten;
use std::sync::{
    LazyLock, Mutex,
    atomic::{AtomicBool, Ordering},
};

pub(crate) static ENABLED: AtomicBool = AtomicBool::new(true);
static READER: LazyLock<Mutex<Reader>> = LazyLock::new(|| Mutex::new(Reader::new()));

struct Reader {
    writes: ObjectWrites,
    start: Option<u32>,
}

impl Reader {
    fn new() -> Self {
        Self {
            writes: ObjectWrites::new("world physics heap"),
            start: None,
        }
    }

    fn import(&mut self, m: &mut dyn GuestMemory, heap: &mut Heap, enabled: bool) -> Option<usize> {
        let previous = self.start.take();
        let Some(g) = m.machine_mut().filter(|g| enabled && !g.has_trap()) else {
            heap.import_in_place(|at, buf| m.read(at, buf).ok())?;
            return Some(heap_bytes(heap));
        };
        let valid = self.writes.drain(g).is_some();
        let pages = Pages::new(&self.writes, g);
        let mut copied = 0;
        heap.import_in_place(|at, buf| {
            if at == GLOBALS {
                return g.read_bytes(at, buf, 1).ok();
            }
            let end = at.checked_add(buf.len() as u32)?;
            // watch_span may have failed to arm or may cover an older,
            // larger allocation. Require coverage of the entire current heap.
            if valid
                && previous == Some(at)
                && let Some(dirty) = pages.written_pages()
                && dirty.span.0 <= at
                && end <= dirty.span.1
            {
                copied = refresh(g, at, buf, dirty.pages)?;
            } else {
                g.read_bytes(at, buf, 1).ok()?;
                copied = buf.len();
            }
            Some(())
        })?;
        if heap.base() != 0 {
            let lo = heap.base().checked_sub(HEADER)?;
            let hi = heap.base().checked_add(HEAP_SIZE)?;
            self.writes.watch_span(g, Some((lo, hi)))?;
            self.start = Some(lo);
        }
        debug_assert_eq!(
            Heap::import(|at, buf| g.read_bytes(at, buf, 1).ok()).as_ref(),
            Some(&*heap)
        );
        Some(copied)
    }
}

fn heap_bytes(heap: &Heap) -> usize {
    if heap.base() == 0 {
        0
    } else {
        (HEADER + HEAP_SIZE) as usize
    }
}

// Coalesce adjacent dirty pages, clipping the first and last to the allocation.
fn refresh(g: &Guest, start: u32, buf: &mut [u8], mut pages: &[u32]) -> Option<usize> {
    let mut copied = 0;
    while let Some((&first, rest)) = pages.split_first() {
        pages = rest;
        let mut last = first;
        while pages.first() == Some(&(last + 1)) {
            last += 1;
            pages = &pages[1..];
        }
        let lo = (first << 12).max(start);
        let hi = (last << 12)
            .saturating_add(4096)
            .min(start + buf.len() as u32);
        if lo < hi {
            let slice = &mut buf[(lo - start) as usize..(hi - start) as usize];
            g.read_bytes(lo, slice, 1).ok()?;
            copied += slice.len();
        }
    }
    Some(copied)
}

// Callers hold the heap lock before taking the reader lock.
pub(crate) fn invalidate() {
    READER.lock().unwrap_or_else(|p| p.into_inner()).start = None;
}

pub(crate) fn import(m: &mut dyn GuestMemory, heap: &mut Heap) {
    let mut reader = READER.lock().unwrap_or_else(|p| p.into_inner());
    let bytes = reader
        .import(m, heap, ENABLED.load(Ordering::Relaxed))
        .unwrap_or_else(|| {
            panic!("physics: the Havok heap at [{GLOBALS:#x}] is unreadable or not retail's size")
        });
    engine::seam_static!("world import physics", "read", "bytes")
        .items(bytes as u64, (heap_bytes(heap) - bytes) as u64);
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::guest::Permissions;

    const BASE: u32 = 0x0100_1000;
    fn fixture() -> (Guest, Reader, Heap) {
        let mut g = Guest::new();
        g.map(GLOBALS & !4095, 4096, 0, Permissions::RW).unwrap();
        g.map(BASE - 4096, 0x107000, 4096, Permissions::RW).unwrap();
        g.map(0x0300_0000, 4096, 8192, Permissions::RW).unwrap();
        g.write(GLOBALS, &BASE.to_le_bytes()).unwrap();
        g.write(BASE - HEADER, &HEAP_SIZE.to_le_bytes()).unwrap();
        (g, Reader::new(), Heap::default())
    }

    #[test]
    fn watched_reads_match_full_import_across_aliases_and_partial_pages() {
        let (mut g, mut reader, mut heap) = fixture();
        let full = (HEAP_SIZE + HEADER) as usize;
        assert_eq!(reader.import(&mut g, &mut heap, true), Some(full));
        assert_eq!(reader.import(&mut g, &mut heap, true), Some(0));
        for addr in [
            GLOBALS + 4,
            BASE - 1,
            0x0300_0000,
            BASE + 4096,
            BASE + HEAP_SIZE - 1,
        ] {
            g.write(addr, &[42]).unwrap();
        }
        assert_eq!(
            reader.import(&mut g, &mut heap, true),
            Some(8 + 8192 + 0x470)
        );
        assert_eq!(Some(heap), Heap::import(|a, b| g.read_bytes(a, b, 1).ok()));
    }

    #[test]
    fn disabled_watch_and_reallocation_restart_the_chain_and_validate_the_header() {
        let (mut g, mut reader, mut heap) = fixture();
        let full = (HEAP_SIZE + HEADER) as usize;
        for enabled in [true, false, true] {
            assert_eq!(reader.import(&mut g, &mut heap, enabled), Some(full));
        }
        g.write(GLOBALS, &0u32.to_le_bytes()).unwrap();
        assert_eq!(reader.import(&mut g, &mut heap, true), Some(0));
        g.write(GLOBALS, &BASE.to_le_bytes()).unwrap();
        assert_eq!(reader.import(&mut g, &mut heap, true), Some(full));
        g.write(BASE - HEADER, &[0]).unwrap();
        assert_eq!(reader.import(&mut g, &mut heap, true), None);
    }
}
