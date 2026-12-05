//! The frame step's guest reads outside its `FrameWorld` snapshot
//! (docs/rewrites/sim-bridge/sim-render-split.md, "The read census";
//! `render.census` in docs/extensions/agent/agent-api-render-checks.md).
//!
//! A render reader that runs over `render_bridge::sim_view::SimOwned`
//! reads the sim's objects and players from the frame's own copy of the
//! sim's tables; every other address falls back to guest memory. Each
//! fallback read is noted here ([`note`]) with the frame-ledger step open
//! on the reading thread ([`crate::frame_ledger::current_step`]) and the
//! region of guest memory it hit ([`Region`]). The totals are kept since
//! the last [`reset`], with the frames the ledger began in that span, so a
//! row divided by `frames` is that step's reads in a frame.
//!
//! These are the reads that tie a reader to the game thread: a reader
//! that moves to the render thread has to take what it reads by value in
//! the sealed scene instead. A read on any thread other than the frame's
//! (the render thread) is counted apart ([`Census::off_thread`]); the goal
//! there is zero.
//!
//! Cost: two relaxed atomic adds a read; with pages armed ([`arm_pages`])
//! also a short lock.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::frame_ledger::{STEPS, Step, current_step};

/// Where a guest read landed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Region {
    /// The executable's image: code, data and the engine's globals
    /// (`0x00010000`..[`IMAGE_END`]).
    Image,
    /// The game-state arena: [`ARENA_LEN`] bytes behind the base word at
    /// [`ARENA_POINTER`], the block checkpoints save and the tick writes.
    Arena,
    /// Contiguous memory read through `0x80000000`: the map's resident
    /// geometry and vertex streams.
    Physical,
    /// Anything else: the map's tag data and the heaps.
    Other,
}

/// Every region, in [`Region`]'s order.
pub const REGIONS: [Region; 4] = [Region::Image, Region::Arena, Region::Physical, Region::Other];

impl Region {
    pub const fn name(self) -> &'static str {
        match self {
            Region::Image => "image",
            Region::Arena => "arena",
            Region::Physical => "physical",
            Region::Other => "other",
        }
    }
}

/// The end of the executable's image as the census classifies it.
pub const IMAGE_END: u32 = 0x0060_0000;
/// The game-state arena's base word (`lockstep::SimRegion::HALO2`).
pub const ARENA_POINTER: u32 = 0x004e_6080;
/// The game-state arena's length.
pub const ARENA_LEN: u32 = 0x003f_e000;

/// The region `addr` lies in, with the arena at `arena` (its base word's
/// value; `None` when it did not read).
pub fn region_of(addr: u32, arena: Option<u32>) -> Region {
    if let Some(base) = arena.filter(|&b| b != 0)
        && addr.wrapping_sub(base) < ARENA_LEN
    {
        return Region::Arena;
    }
    if (0x0001_0000..IMAGE_END).contains(&addr) {
        Region::Image
    } else if addr >= 0x8000_0000 {
        Region::Physical
    } else {
        Region::Other
    }
}

/// One counter per (step or none, region): reads and bytes.
const ROWS: usize = (STEPS.len() + 1) * REGIONS.len();

struct Counters {
    reads: [AtomicU64; ROWS],
    bytes: [AtomicU64; ROWS],
    off_thread: AtomicU64,
    frames: AtomicU64,
}

#[allow(clippy::declare_interior_mutable_const)]
const ZERO: AtomicU64 = AtomicU64::new(0);

static COUNTERS: Counters = Counters {
    reads: [ZERO; ROWS],
    bytes: [ZERO; ROWS],
    off_thread: ZERO,
    frames: ZERO,
};

static PAGES_ARMED: AtomicBool = AtomicBool::new(false);
static PAGES: Mutex<Option<HashMap<u32, u64>>> = Mutex::new(None);

fn row(step: Option<Step>, region: Region) -> usize {
    let s = step.map_or(STEPS.len(), |s| s as usize);
    let r = REGIONS.iter().position(|&x| x == region).unwrap_or(0);
    s * REGIONS.len() + r
}

std::thread_local! {
    static FRAME_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// This thread runs the frame step: reads on it are the frame's, reads on
/// any other thread count as [`Census::off_thread`] too.
pub fn mark_frame_thread() {
    FRAME_THREAD.with(|t| t.set(true));
}

/// A frame began (`frame_ledger::begin_frame`).
pub(crate) fn frame() {
    COUNTERS.frames.fetch_add(1, Ordering::Relaxed);
}

/// A guest read of `len` bytes at `addr` that the frame's snapshot did not
/// answer, the arena's base word reading `arena`.
pub fn note(addr: u32, len: usize, arena: Option<u32>) {
    let region = region_of(addr, arena);
    let r = row(current_step(), region);
    COUNTERS.reads[r].fetch_add(1, Ordering::Relaxed);
    COUNTERS.bytes[r].fetch_add(len as u64, Ordering::Relaxed);
    if !FRAME_THREAD.with(std::cell::Cell::get) {
        COUNTERS.off_thread.fetch_add(1, Ordering::Relaxed);
    }
    if PAGES_ARMED.load(Ordering::Relaxed) {
        let mut pages = PAGES.lock().unwrap_or_else(|e| e.into_inner());
        *pages.get_or_insert_with(HashMap::new).entry(addr & !0xfff).or_default() += 1;
    }
}

/// Keeps a count of reads per 4 KiB page from now on (`true`), or stops
/// (`false`). The pages counted so far stay until [`reset`].
pub fn arm_pages(on: bool) {
    PAGES_ARMED.store(on, Ordering::Relaxed);
}

/// One step's reads of one region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The frame-ledger step's row name (`frame_ledger::Step::name`), or
    /// `none` for a read outside every step.
    pub step: &'static str,
    pub region: Region,
    pub reads: u64,
    pub bytes: u64,
}

/// The census since the last [`reset`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Census {
    /// Frames the ledger began in the span.
    pub frames: u64,
    /// The rows with a read, in step order then region order.
    pub rows: Vec<Row>,
    /// Reads made on a thread other than the frame step's.
    pub off_thread: u64,
    /// While pages are armed: the most-read pages, most first, at most
    /// `top` of them.
    pub pages: Vec<(u32, u64)>,
    pub pages_armed: bool,
}

impl Census {
    /// Every row's reads.
    pub fn reads(&self) -> u64 {
        self.rows.iter().map(|r| r.reads).sum()
    }
}

/// The census so far, with at most `top` pages.
pub fn snapshot(top: usize) -> Census {
    let mut rows = Vec::new();
    let steps = STEPS.iter().map(|s| (Some(*s), s.name())).chain(std::iter::once((None, "none")));
    for (step, name) in steps {
        for region in REGIONS {
            let r = row(step, region);
            let reads = COUNTERS.reads[r].load(Ordering::Relaxed);
            if reads == 0 {
                continue;
            }
            rows.push(Row { step: name, region, reads, bytes: COUNTERS.bytes[r].load(Ordering::Relaxed) });
        }
    }
    let mut pages: Vec<(u32, u64)> = PAGES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|p| p.iter().map(|(&a, &n)| (a, n)).collect())
        .unwrap_or_default();
    pages.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    pages.truncate(top);
    Census {
        frames: COUNTERS.frames.load(Ordering::Relaxed),
        rows,
        off_thread: COUNTERS.off_thread.load(Ordering::Relaxed),
        pages,
        pages_armed: PAGES_ARMED.load(Ordering::Relaxed),
    }
}

/// Starts the census again: every count, the frames and the pages.
pub fn reset() {
    for c in COUNTERS.reads.iter().chain(&COUNTERS.bytes) {
        c.store(0, Ordering::Relaxed);
    }
    COUNTERS.off_thread.store(0, Ordering::Relaxed);
    COUNTERS.frames.store(0, Ordering::Relaxed);
    *PAGES.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_fall_in_their_regions() {
        let arena = Some(0x8100_0000);
        assert_eq!(region_of(0x004b_9ee4, arena), Region::Image);
        assert_eq!(region_of(0x8100_0010, arena), Region::Arena);
        assert_eq!(region_of(0x8100_0000 + ARENA_LEN, arena), Region::Physical, "past the arena");
        assert_eq!(region_of(0x8000_1000, None), Region::Physical);
        assert_eq!(region_of(0x0070_0000, arena), Region::Other);
        assert_eq!(region_of(0x0000_1000, Some(0)), Region::Other, "a zero base is no arena");
    }

    #[test]
    fn a_read_is_counted_under_the_open_step_and_its_region() {
        // The census is the process's; this test reads its own rows by
        // difference, as other tests may note reads too.
        let at = |step: &str, region: Region| {
            snapshot(0).rows.iter().find(|r| r.step == step && r.region == region).map_or((0, 0), |r| (r.reads, r.bytes))
        };
        let before = at("draw_view", Region::Image);
        let none = at("none", Region::Other);
        mark_frame_thread();
        {
            let _t = crate::frame_ledger::time(Step::DrawView);
            note(0x004b_0000, 4, None);
            note(0x004b_0004, 2, None);
        }
        note(0x0070_0000, 1, None);
        let after = at("draw_view", Region::Image);
        assert_eq!((after.0 - before.0, after.1 - before.1), (2, 6));
        assert_eq!(at("none", Region::Other).0 - none.0, 1, "outside every step");
    }

    #[test]
    fn a_read_off_the_frame_thread_is_counted_apart() {
        let before = snapshot(0).off_thread;
        std::thread::spawn(|| note(0x004b_0000, 4, None)).join().unwrap();
        assert!(snapshot(0).off_thread > before);
    }
}
