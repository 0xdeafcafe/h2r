//! The envelope's close without a second import (docs/rewrites/sim-bridge/sim-rewrite-tick.md,
//! "The phase stores"): the open reads the players and the game records from the guest, and the
//! close, the tick's last step, read them again for what the guest wrote since. When the guest
//! wrote none of the bytes the open read them from, that read finds what the world holds, so it
//! is not made.
//!
//! The open notes every span the players' and the game's imports read ([`Reads`], over the
//! import's own memory), and after its last import arms a write watch over them ([`arm`]). The
//! close drains the watch ([`vouches`]): the stores are kept when the previous drain was the open's
//! (so the pages are every write since), the watch covers the spans and none of their pages was
//! written. A memory that is not the runtime's (a test's) has no watch and the close imports;
//! so does a close whose open armed nothing (a fault, a nested open).

use std::cell::RefCell;
use std::sync::{LazyLock, Mutex, MutexGuard};

use guest_layout::memory::{GuestMemory, MemFault};
use sim_objects::Unwritten;

use crate::object_writes::{ObjectWrites, Pages};

const PAGE_SHIFT: u32 = 12;
/// The watch's owner name (`profile.stores`).
const OWNER: &str = "envelope close";

/// Guest memory read-only, noting every span read.
pub struct Reads<'a> {
    inner: &'a dyn GuestMemory,
    spans: RefCell<Vec<(u32, u32)>>,
}

impl<'a> Reads<'a> {
    pub fn new(inner: &'a dyn GuestMemory) -> Self {
        Self { inner, spans: RefCell::new(Vec::new()) }
    }

    /// The pages the reads touched, as page-aligned `(address, length)` runs.
    pub fn into_spans(self) -> Vec<(u32, u32)> {
        pages(self.spans.into_inner())
    }

    fn note(&self, addr: u32, len: usize) {
        if len != 0 {
            self.spans.borrow_mut().push((addr, u32::try_from(len).unwrap_or(u32::MAX)));
        }
    }
}

impl GuestMemory for Reads<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        self.note(addr, buf.len());
        self.inner.read(addr, buf)
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        Err(MemFault { addr, len: data.len() as u32, write: true })
    }

    fn read_plain(&self, addr: u32, buf: &mut [u8]) -> bool {
        let plain = self.inner.read_plain(addr, buf);
        if plain {
            self.note(addr, buf.len());
        }
        plain
    }
}

/// The page runs `spans` fall on, sorted and joined where they touch.
fn pages(spans: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    let mut runs: Vec<(u64, u64)> = spans
        .into_iter()
        .map(|(a, len)| (u64::from(a) >> PAGE_SHIFT, (u64::from(a) + u64::from(len) - 1) >> PAGE_SHIFT))
        .collect();
    runs.sort_unstable();
    let mut joined: Vec<(u64, u64)> = Vec::new();
    for (first, last) in runs {
        match joined.last_mut() {
            Some(prev) if first <= prev.1 + 1 => prev.1 = prev.1.max(last),
            _ => joined.push((first, last)),
        }
    }
    joined
        .into_iter()
        .filter(|&(_, last)| last < 1 << (32 - PAGE_SHIFT))
        .map(|(first, last)| ((first << PAGE_SHIFT) as u32, ((last - first + 1) << PAGE_SHIFT) as u32))
        .collect()
}

/// What the open read, and the watch over it.
struct EnvelopeWatch {
    writes: ObjectWrites,
    /// The spans the open's imports read, before the open arms them.
    opened: Vec<(u32, u32)>,
    /// The spans the watch covers, once armed.
    spans: Vec<(u32, u32)>,
    /// The watch's drain at the arm.
    armed: Option<u64>,
}

static WATCH: LazyLock<Mutex<EnvelopeWatch>> = LazyLock::new(|| {
    Mutex::new(EnvelopeWatch { writes: ObjectWrites::new(OWNER), opened: Vec::new(), spans: Vec::new(), armed: None })
});

fn lock() -> MutexGuard<'static, EnvelopeWatch> {
    WATCH.lock().unwrap_or_else(|e| e.into_inner())
}

/// The open's first import read `spans` (page runs). Nothing is armed until [`arm`], and a
/// close with nothing armed imports.
pub fn note_open(spans: Vec<(u32, u32)>) {
    let mut w = lock();
    w.armed = None;
    w.spans.clear();
    w.opened = spans;
}

/// The open's last import read `spans` too: watch both, from now. Called with the memory the
/// stores were last read from, after that read.
pub fn arm(m: &mut dyn GuestMemory, spans: Vec<(u32, u32)>) {
    let mut w = lock();
    let mut all = std::mem::take(&mut w.opened);
    all.extend(spans);
    let all = pages(all);
    w.armed = None;
    let Some(g) = m.machine_mut() else { return };
    let (Some(lo), Some(hi)) =
        (all.iter().map(|s| s.0).min(), all.iter().map(|s| u64::from(s.0) + u64::from(s.1)).max().and_then(|h| u32::try_from(h).ok()))
    else {
        return;
    };
    w.writes.drain(g);
    w.writes.watch_span(g, Some((lo, hi)));
    w.armed = w.writes.last_drain();
    w.spans = all;
}

/// Whether the guest wrote none of the armed spans since the open armed them, so the close need
/// not read them: the armed state is used up either way.
pub fn vouches(m: &mut dyn GuestMemory) -> bool {
    let mut w = lock();
    let Some(armed) = w.armed.take() else { return false };
    let Some(g) = m.machine_mut() else { return false };
    let since = w.writes.drain(g);
    if since != Some(armed) {
        return false;
    }
    let guest: &runtime::Guest = g;
    let pages = Pages::new(&w.writes, guest);
    w.spans.iter().all(|&(a, len)| pages.unwritten(a, len))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    /// Reads are noted as the pages they fall on, joined where they touch, and a write is refused.
    #[test]
    fn reads_are_noted_as_page_runs() {
        let mem = FlatMemory::new(0x1000, 0x10000);
        let mut reads = Reads::new(&mem);
        let mut b = [0u8; 8];
        reads.read(0x1ffc, &mut b).unwrap();
        reads.read(0x3000, &mut b[..4]).unwrap();
        reads.read(0x2000, &mut b).unwrap();
        reads.read(0x9000, &mut b[..1]).unwrap();
        reads.read(0x9fff, &mut b[..1]).unwrap();
        assert!(reads.write(0x1000, &[1]).is_err());
        assert_eq!(reads.into_spans(), vec![(0x1000, 0x3000), (0x9000, 0x1000)]);
    }

    /// A read the memory refuses is still a read of those bytes: the span is noted and the fault returned.
    #[test]
    fn a_refused_read_is_noted_and_faults() {
        let mem = FlatMemory::new(0x1000, 0x1000);
        let reads = Reads::new(&mem);
        assert!(reads.read(0x8000, &mut [0u8; 4]).is_err());
        assert_eq!(reads.into_spans(), vec![(0x8000, 0x1000)]);
    }

    /// A memory with no write watch (a test's) vouches for nothing, and a close with nothing armed does not either.
    #[test]
    fn without_a_watch_the_close_imports() {
        let mut mem = FlatMemory::new(0x1000, 0x10000);
        assert!(!vouches(&mut mem));
        note_open(vec![(0x1000, 0x1000)]);
        arm(&mut mem, vec![(0x2000, 0x1000)]);
        assert!(!vouches(&mut mem), "no machine, no watch");
        assert!(!vouches(&mut mem), "and the armed state is used up");
    }
}
