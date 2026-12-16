//! Where the output thread's host calls spend their time
//! (docs/platform/dsound/dsound.md, "Output thread timing").
//!
//! Each host call the output thread makes ([`Hle::do_work`], the realtime
//! render) is split into three windows, in microseconds:
//!
//! - `lock_wait`: waiting for the guest memory, `DirectSound` and arena locks;
//! - `prepare`: holding them, doing the call's work on guest buffers;
//! - `completion`: after they are released, delivering events and queuing
//!   callbacks.
//!
//! A window keeps its last [`WINDOW`] samples in a ring, so a report is
//! the recent past and reading it resets nothing.
//!
//! [`Hle::do_work`]: crate::register::Hle::do_work

use std::cell::Cell;
use std::sync::Mutex;

/// Samples a window keeps: about 5 s of 5 ms wakes.
pub const WINDOW: usize = 1024;

thread_local! {
    static ON_OUTPUT_THREAD: Cell<bool> = const { Cell::new(false) };
}

/// Marks the calling thread as the output thread: only its host calls are
/// timed.
#[cfg(any(test, all(feature = "playback", not(all(target_arch = "wasm32", target_os = "unknown")))))]
pub(crate) fn mark_output_thread() {
    ON_OUTPUT_THREAD.with(|c| c.set(true));
}

/// The calling thread is the output thread.
pub(crate) fn on_output_thread() -> bool {
    ON_OUTPUT_THREAD.with(Cell::get)
}

/// One window's report, microseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowStats {
    /// Samples in the window (at most [`WINDOW`]).
    pub count: u32,
    pub p50_us: u32,
    pub p95_us: u32,
    pub max_us: u32,
}

/// The last [`WINDOW`] samples of one measurement.
#[derive(Clone, Debug)]
pub struct Window {
    ring: Vec<u32>,
    next: usize,
}

impl Default for Window {
    fn default() -> Self {
        Self { ring: Vec::with_capacity(WINDOW), next: 0 }
    }
}

impl Window {
    pub fn push(&mut self, us: u32) {
        if self.ring.len() < WINDOW {
            self.ring.push(us);
        } else {
            self.ring[self.next] = us;
            self.next = (self.next + 1) % WINDOW;
        }
    }

    /// Nearest-rank p50 and p95 and the maximum of the samples held.
    pub fn stats(&self) -> WindowStats {
        if self.ring.is_empty() {
            return WindowStats::default();
        }
        let mut sorted = self.ring.clone();
        sorted.sort_unstable();
        let n = sorted.len();
        // Nearest rank: the smallest sample with at least `pct`% at or below it.
        let rank = |pct: usize| sorted[(n * pct).div_ceil(100).max(1) - 1];
        WindowStats {
            count: n as u32,
            p50_us: rank(50),
            p95_us: rank(95),
            max_us: sorted[n - 1],
        }
    }
}

/// The three windows of the output thread's host calls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioTiming {
    pub lock_wait: WindowStats,
    pub prepare: WindowStats,
    pub completion: WindowStats,
}

/// Recorder for the three windows; one lock per recorded call.
#[derive(Default)]
pub struct AudioTimes {
    windows: Mutex<[Window; 3]>,
}

impl AudioTimes {
    /// Records one call's three durations, in microseconds.
    pub fn record(&self, lock_wait_us: u64, prepare_us: u64, completion_us: u64) {
        let clamp = |v: u64| v.min(u64::from(u32::MAX)) as u32;
        let mut w = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        w[0].push(clamp(lock_wait_us));
        w[1].push(clamp(prepare_us));
        w[2].push(clamp(completion_us));
    }

    pub fn read(&self) -> AudioTiming {
        let w = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        AudioTiming {
            lock_wait: w[0].stats(),
            prepare: w[1].stats(),
            completion: w[2].stats(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_window_reads_zero() {
        assert_eq!(Window::default().stats(), WindowStats::default());
    }

    #[test]
    fn percentiles_are_nearest_rank_over_the_samples() {
        let mut w = Window::default();
        for v in (1..=100).rev() {
            w.push(v);
        }
        assert_eq!(
            w.stats(),
            WindowStats { count: 100, p50_us: 50, p95_us: 95, max_us: 100 }
        );
        let mut one = Window::default();
        one.push(7);
        assert_eq!(one.stats(), WindowStats { count: 1, p50_us: 7, p95_us: 7, max_us: 7 });
    }

    #[test]
    fn a_full_window_drops_its_oldest_samples() {
        let mut w = Window::default();
        w.push(9_000_000);
        for _ in 0..WINDOW {
            w.push(10);
        }
        let s = w.stats();
        assert_eq!(s.count as usize, WINDOW);
        assert_eq!(s.max_us, 10, "the spike left the window");
        w.push(500);
        assert_eq!(w.stats().max_us, 500);
    }

    #[test]
    fn the_recorder_keeps_the_three_windows_apart() {
        let t = AudioTimes::default();
        t.record(21_170, 300, 40);
        t.record(5, 100, 60);
        let r = t.read();
        assert_eq!(r.lock_wait.max_us, 21_170);
        assert_eq!(r.prepare.max_us, 300);
        assert_eq!(r.completion.max_us, 60);
        assert_eq!(r.completion.count, 2);
        t.record(u64::MAX, 0, 0);
        assert_eq!(t.read().lock_wait.max_us, u32::MAX);
    }

    #[test]
    fn only_a_marked_thread_is_the_output_thread() {
        assert!(!on_output_thread());
        std::thread::spawn(|| {
            mark_output_thread();
            assert!(on_output_thread());
        })
        .join()
        .unwrap();
        assert!(!on_output_thread());
    }
}
