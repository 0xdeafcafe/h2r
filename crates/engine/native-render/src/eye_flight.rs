//! The cap on headset eye frames the GPU has in flight
//! (docs/extensions/game/vr-head-look.md, "Eye frames in flight"). The
//! render thread records an eye frame far faster than a big stereo draw
//! finishes on the GPU, and every queued frame holds its upload arena and
//! command buffers. [`Renderer::draw`](crate::renderer::Renderer::draw)
//! takes a [`Ticket`] before it walks the eyes and hands it to the queue's
//! submitted-work-done callback; with [`CAP`] tickets out it skips the eye
//! walk instead (the present shows the last eyes again), counted by
//! [`note_skipped`]. Pure: no GPU here.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Eye frames the GPU may have queued or running at once.
pub const CAP: usize = 2;

/// How long a draw at the cap waits for a place before it skips its eye
/// walk. A walk's GPU time is about a headset frame (13.9 ms at 72 Hz) at
/// most, so a place is nearly always free within this; a draw that waited
/// is a frame the headset gets instead of one the cap threw away.
pub const WAIT: Duration = Duration::from_millis(8);

/// The wait between looks at the count while a draw waits.
const NAP: Duration = Duration::from_micros(250);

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

    /// [`Self::try_begin`], and at the cap a look again after `settle` (a
    /// device poll: wgpu runs a queue's submitted-work-done callbacks, which
    /// give the tickets back, only when the device is polled, so a finished
    /// frame's ticket can be out until the next submit) and then a wait of up
    /// to `budget`, settling every [`NAP`]. `None` when no place came free.
    pub fn begin_within(&self, budget: Duration, mut settle: impl FnMut()) -> Option<Ticket> {
        if let Some(ticket) = self.try_begin() {
            return Some(ticket);
        }
        let until = Instant::now() + budget;
        loop {
            settle();
            if let Some(ticket) = self.try_begin() {
                WAITED.fetch_add(1, Ordering::Relaxed);
                return Some(ticket);
            }
            if Instant::now() >= until {
                return None;
            }
            std::thread::sleep(NAP);
        }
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
/// Draws that found the cap full and got a place after waiting, since the
/// last [`take_waited`].
static WAITED: AtomicU64 = AtomicU64::new(0);

/// Draws that waited at the cap and then drew, since the last call.
pub fn take_waited() -> u64 {
    WAITED.swap(0, Ordering::Relaxed)
}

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
    fn a_full_cap_looks_again_after_the_settle_and_gets_the_place() {
        let flight = InFlight::new(1);
        let mut held = Some(flight.try_begin().unwrap());
        let mut settles = 0;
        // The poll runs the callback that gives the ticket back.
        let got = flight.begin_within(Duration::from_millis(500), || {
            settles += 1;
            drop(held.take());
        });
        assert!(got.is_some(), "the finished frame's place came after a poll");
        assert_eq!(settles, 1);
    }

    #[test]
    fn a_full_cap_waits_for_a_place_up_to_the_budget_and_then_skips() {
        let flight = InFlight::new(1);
        let _out = flight.try_begin().unwrap();
        let start = Instant::now();
        assert!(flight.begin_within(Duration::from_millis(20), || {}).is_none());
        assert!(start.elapsed() >= Duration::from_millis(20), "it waited its budget");
        // A place freed from another thread within the budget is taken.
        let flight = InFlight::new(1);
        let out = flight.try_begin().unwrap();
        let giver = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(10));
            drop(out);
        });
        assert!(flight.begin_within(Duration::from_secs(5), || {}).is_some());
        giver.join().unwrap();
    }

    #[test]
    fn a_free_place_costs_no_settle_and_no_wait() {
        let flight = InFlight::new(2);
        let _a = flight.try_begin().unwrap();
        assert!(flight.begin_within(Duration::ZERO, || panic!("no settle needed")).is_some());
    }

    #[test]
    fn tickets_report_how_long_they_were_out() {
        take_held();
        let flight = InFlight::new(1);
        let ticket = flight.try_begin().unwrap();
        std::thread::sleep(Duration::from_millis(5));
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
