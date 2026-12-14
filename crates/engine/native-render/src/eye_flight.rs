//! The cap on headset eye frames the GPU has in flight
//! (docs/extensions/game/vr-head-look.md, "Eye frames in flight"). The
//! render thread records an eye frame far faster than a big stereo draw
//! finishes on the GPU, and every queued frame holds its upload arena and
//! command buffers. [`Renderer::draw`](crate::renderer::Renderer::draw)
//! takes a [`Ticket`] before it walks the eyes and hands it to the queue's
//! submitted-work-done callback; with [`CAP`] tickets out it skips the eye
//! walk instead (the present shows the last eyes again), counted by
//! [`note_skipped`]. The draw never waits for a place: every
//! `Queue::submit` polls the device and runs the callbacks that are due
//! (wgpu-core `Queue::submit`), so a finished walk's ticket is back by the
//! render thread's next submit. Pure: no GPU here.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use timeline::host_clock::Instant;

/// Eye frames the GPU may have queued or running at once.
pub const CAP: usize = 2;

/// The count of eye frames submitted and not yet finished on the GPU.
#[derive(Clone, Debug)]
pub struct InFlight {
    cap: usize,
    count: Arc<AtomicUsize>,
}

/// One eye frame's place under the cap, given back when dropped (by the
/// queue's submitted-work-done callback, once the GPU finished the frame).
#[derive(Debug)]
pub struct Ticket {
    count: Arc<AtomicUsize>,
    taken: Instant,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.count.fetch_sub(1, Ordering::AcqRel);
        let held_us = u64::try_from(self.taken.elapsed().as_micros()).unwrap_or(u64::MAX);
        HELD_N.fetch_add(1, Ordering::Relaxed);
        HELD_SUM_US.fetch_add(held_us, Ordering::Relaxed);
        HELD_MAX_US.fetch_max(held_us, Ordering::Relaxed);
    }
}

impl Default for InFlight {
    fn default() -> Self {
        Self::new(CAP)
    }
}

impl InFlight {
    /// A count that lets `cap` frames out at once (at least one).
    pub fn new(cap: usize) -> Self {
        Self { cap: cap.max(1), count: Arc::default() }
    }

    /// A place for one more frame, or `None` with the cap's frames out.
    pub fn try_begin(&self) -> Option<Ticket> {
        self.count
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| (n < self.cap).then_some(n + 1))
            .ok()
            .map(|_| Ticket { count: self.count.clone(), taken: Instant::now() })
    }

    /// Frames out now.
    pub fn in_flight(&self) -> usize {
        self.count.load(Ordering::Acquire)
    }
}

/// Eye frames skipped at the cap since the last [`take_skipped`], and in all.
static SKIPPED: AtomicU64 = AtomicU64::new(0);
static SKIPPED_TOTAL: AtomicU64 = AtomicU64::new(0);

/// Tickets given back since the last [`take_held`]: their count, total and
/// longest time out, in microseconds. A ticket held far past the GPU stage
/// is a late callback.
static HELD_N: AtomicU64 = AtomicU64::new(0);
static HELD_SUM_US: AtomicU64 = AtomicU64::new(0);
static HELD_MAX_US: AtomicU64 = AtomicU64::new(0);
/// How long tickets were out since the last call: `(count, mean ms, max ms)`.
pub fn take_held() -> (u64, f32, f32) {
    let n = HELD_N.swap(0, Ordering::Relaxed);
    let sum = HELD_SUM_US.swap(0, Ordering::Relaxed);
    let max = HELD_MAX_US.swap(0, Ordering::Relaxed);
    let mean = if n == 0 { 0.0 } else { sum as f32 / n as f32 / 1e3 };
    (n, mean, max as f32 / 1e3)
}

/// Counts one eye frame skipped at the cap.
pub fn note_skipped() {
    SKIPPED.fetch_add(1, Ordering::Relaxed);
    SKIPPED_TOTAL.fetch_add(1, Ordering::Relaxed);
}

/// Eye frames skipped since the last call (the `head eyes` latency window's).
pub fn take_skipped() -> u64 {
    SKIPPED.swap(0, Ordering::Relaxed)
}

/// Eye frames skipped since launch.
pub fn skipped_total() -> u64 {
    SKIPPED_TOTAL.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cap_lets_two_frames_out_and_a_finished_one_makes_room() {
        let flight = InFlight::new(CAP);
        let first = flight.try_begin().expect("room for the first");
        let second = flight.try_begin().expect("room for the second");
        assert_eq!(flight.in_flight(), 2);
        assert!(flight.try_begin().is_none(), "a third waits on the GPU");
        assert_eq!(flight.in_flight(), 2, "a refused frame takes no place");
        drop(first);
        assert_eq!(flight.in_flight(), 1);
        let third = flight.try_begin().expect("the finished frame's place");
        assert!(flight.try_begin().is_none());
        drop((second, third));
        assert_eq!(flight.in_flight(), 0);
    }

    #[test]
    fn tickets_report_how_long_they_were_out() {
        take_held();
        let flight = InFlight::new(1);
        let ticket = flight.try_begin().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        drop(ticket);
        let (n, mean, max) = take_held();
        assert!(n >= 1 && mean >= 0.0 && max >= 5.0, "{n} {mean} {max}");
    }

    #[test]
    fn a_ticket_given_back_on_another_thread_frees_its_place() {
        let flight = InFlight::new(1);
        let ticket = flight.try_begin().unwrap();
        assert!(flight.try_begin().is_none());
        std::thread::spawn(move || drop(ticket)).join().unwrap();
        assert!(flight.try_begin().is_some());
    }

    #[test]
    fn a_cap_of_zero_still_lets_one_frame_out() {
        let flight = InFlight::new(0);
        let _one = flight.try_begin().expect("one");
        assert!(flight.try_begin().is_none());
    }

    #[test]
    fn skipped_frames_are_taken_per_window_and_kept_in_all() {
        let before = skipped_total();
        take_skipped();
        note_skipped();
        note_skipped();
        assert!(take_skipped() >= 2);
        assert!(skipped_total() >= before + 2);
    }
}
