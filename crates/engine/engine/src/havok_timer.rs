//! Havok's timer stream (docs/engine/sim-havok/havok-step.md, "Timer
//! stream"): while its head `[0x480154]` is below its end `[0x480158]`,
//! retail appends a record at each timed point of the step,
//!
//! ```text
//! [head]     = tag        (a pointer to the point's name)
//! [head + 4] = rdtsc      (the low word; edx is dropped)
//! head      += 12         (the word at + 8 is left as it was)
//! ```
//!
//! and the island solve one `{0x4153f4, (f32) [island + 0x18]}` of 8
//! bytes. With the head at the end (the game's state) nothing is written.
//!
//! The time is the guest's counter ([`Cx::tsc`], the one generated code's
//! `rdtsc` reads), which may not be read inside a memory closure: its
//! clock takes the kernel lock, which comes before guest memory. So a
//! port's machine writes the tag and moves the head inside its closure
//! ([`record`]), and its driver stamps the times as soon as the closure
//! returns ([`stamp`]), in the order the records were made, before any
//! guest code runs: the guest sees the same words as after retail's
//! records. A context with no counter (a harness's memory) leaves the time
//! word as it was and logs the gap once.
use std::cell::RefCell;

use guest_layout::entry::Cx;
use guest_layout::memory::{GuestMemory, MemFault};

pub const HEAD: u32 = 0x0048_0154;
pub const END: u32 = 0x0048_0158;
/// A record's bytes.
pub const RECORD: u32 = 12;

thread_local! {
    /// The time words of the records made since the last [`stamp`], first
    /// first. A machine runs inside its driver's closure on the driver's
    /// thread, so the list is the driver's.
    static PENDING: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// Whether the stream takes records: its head below its end (unsigned).
pub fn open(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    Ok(m.u32(HEAD)? < m.u32(END)?)
}

/// A record of `tag` when the stream is open: the tag written, the head
/// moved on, the time word left for [`stamp`]. `true` when written.
pub fn record(m: &mut dyn GuestMemory, tag: u32) -> Result<bool, MemFault> {
    let (head, end) = (m.u32(HEAD)?, m.u32(END)?);
    if head >= end {
        return Ok(false);
    }
    m.set_u32(head, tag)?;
    m.set_u32(HEAD, head.wrapping_add(RECORD))?;
    PENDING.with(|p| p.borrow_mut().push(head.wrapping_add(4)));
    Ok(true)
}

/// An 8-byte record `{tag, value}` when the stream is open, no time in it
/// (the island solve's count).
pub fn value(m: &mut dyn GuestMemory, tag: u32, value: u32) -> Result<(), MemFault> {
    let (head, end) = (m.u32(HEAD)?, m.u32(END)?);
    if head >= end {
        return Ok(());
    }
    m.set_u32(head, tag)?;
    m.set_u32(head.wrapping_add(4), value)?;
    m.set_u32(HEAD, head.wrapping_add(8))
}

/// Whether records wait for their time.
pub fn pending() -> bool {
    PENDING.with(|p| !p.borrow().is_empty())
}

/// The times of the records made since the last stamp, each read from
/// the guest's counter in turn and its low word stored. Call it with no
/// memory closure open, after every closure that runs a machine that
/// records. The low word of the last time stored, which is retail's eax
/// after a record; `None` when none was stored.
pub fn stamp(cx: &Cx) -> Result<Option<u32>, MemFault> {
    let words = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
    let mut last = None;
    for at in words {
        let Some(t) = cx.tsc() else {
            logging::gap!(
                (),
                "physics.timer_stream: the timer stream is on in a context without the guest's counter; its records keep their old time words"
            );
            return Ok(last);
        };
        cx.write(|m| m.set_u32(at, t as u32))?;
        last = Some(t as u32);
    }
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::entry::{Mem, Regs};
    use guest_layout::testing::FakeGuest;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Counted(Mutex<FakeGuest>, AtomicU64);

    impl Mem for Counted {
        fn with(&self, f: &mut dyn FnMut(&mut dyn GuestMemory)) {
            self.0.with(f)
        }
        fn tsc(&self) -> Option<u64> {
            Some(self.1.fetch_add(0x1_0000_0040, Ordering::Relaxed))
        }
    }

    /// Two records while open, the third finds the stream full; the times
    /// go in after, in order, low words only, and the last is returned.
    #[test]
    fn records_take_their_tags_then_their_times_in_order() {
        let mut g = FakeGuest::new();
        g.map(0x1000, 0x100);
        g.put_u32(HEAD, 0x1000).put_u32(END, 0x1018).put_u32(0x1008, 0xaaaa);
        let cx = Cx::new(Counted(Mutex::new(g), AtomicU64::new(0x2_0000_0100)), Regs::default());
        let made = cx.write(|m| -> Result<[bool; 3], MemFault> { Ok([record(m, 0x41_2ac8)?, record(m, 0x41_2ab8)?, record(m, 0x41_29fc)?]) });
        assert_eq!(made, Ok([true, true, false]));
        assert!(pending());
        assert_eq!(stamp(&cx), Ok(Some(0x140)));
        assert!(!pending());
        let words = cx.read(|m| (0..7).map(|i| m.u32(0x1000 + 4 * i).unwrap()).collect::<Vec<_>>());
        assert_eq!(words, [0x41_2ac8, 0x100, 0xaaaa, 0x41_2ab8, 0x140, 0, 0]);
        assert_eq!(cx.read(|m| m.u32(HEAD)), Ok(0x1018));
    }

    /// No counter: the tag and head are written, the time word kept.
    #[test]
    fn without_a_counter_the_time_word_is_kept() {
        let mut g = FakeGuest::new();
        g.map(0x1000, 0x100);
        g.put_u32(HEAD, 0x1000).put_u32(END, 0x1100).put_u32(0x1004, 7);
        let cx = Cx::new(Mutex::new(g), Regs::default());
        assert_eq!(cx.write(|m| record(m, 0x41_5028)), Ok(true));
        // A gap: a panic under `H2_GAPS=panic`, which test runs set.
        let stamped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| stamp(&cx)));
        if !logging::gap::panics() {
            assert_eq!(stamped.ok(), Some(Ok(None)));
        }
        assert_eq!(cx.read(|m| m.u32(0x1004)), Ok(7));
        assert!(!pending());
    }
}
