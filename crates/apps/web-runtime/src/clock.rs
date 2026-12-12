//! The host's two clocks, as the page gives them. `Instant::now` and
//! `SystemTime::now` panic on wasm32-unknown-unknown, so nothing in the
//! browser build reads them: the page's `performance.now()` and
//! `Date.now()` come in as imports ([`PageClock`]).
//!
//! Neither drives the game. The kernel's logical clock does
//! (crates/runtime/kernel/src/clock.rs); the wall clock only seeds the boot
//! epoch (`KeQuerySystemTime`) and FATX timestamps, and the monotonic clock
//! times steps and feeds the timeline.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// NT file time (100 ns since 1601) at the Unix epoch.
pub const UNIX_TO_NT_100NS: u64 = 116_444_736_000_000_000;

/// NT time for `wall_unix_ns` nanoseconds since the Unix epoch.
pub fn nt_time_100ns(wall_unix_ns: u64) -> u64 {
    UNIX_TO_NT_100NS + wall_unix_ns / 100
}

pub trait HostClock {
    /// Nanoseconds on a clock that never goes back.
    fn monotonic_ns(&self) -> u64;
    /// Nanoseconds since the Unix epoch.
    fn wall_unix_ns(&self) -> u64;
}

/// A clock the caller sets: for tests, and for replays that fix the epoch.
#[derive(Debug, Default)]
pub struct ManualClock {
    monotonic: AtomicU64,
    wall: AtomicU64,
}

impl ManualClock {
    pub fn new(monotonic_ns: u64, wall_unix_ns: u64) -> Self {
        Self {
            monotonic: AtomicU64::new(monotonic_ns),
            wall: AtomicU64::new(wall_unix_ns),
        }
    }
    /// Move both clocks on by `ns`.
    pub fn advance(&self, ns: u64) {
        self.monotonic.fetch_add(ns, Relaxed);
        self.wall.fetch_add(ns, Relaxed);
    }
}

impl HostClock for ManualClock {
    fn monotonic_ns(&self) -> u64 {
        self.monotonic.load(Relaxed)
    }
    fn wall_unix_ns(&self) -> u64 {
        self.wall.load(Relaxed)
    }
}

/// The page's clocks: `h2rt.now_ms` (`performance.now()`) and
/// `h2rt.wall_ms` (`Date.now()`), both in milliseconds as doubles.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[derive(Debug, Default, Clone, Copy)]
pub struct PageClock;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl HostClock for PageClock {
    fn monotonic_ns(&self) -> u64 {
        // SAFETY: a plain import with no arguments.
        ms_to_ns(unsafe { crate::host::now_ms() })
    }
    fn wall_unix_ns(&self) -> u64 {
        // SAFETY: as above.
        ms_to_ns(unsafe { crate::host::wall_ms() })
    }
}

/// The page's clocks as the host clock the code shared with the native
/// host reads (`timeline::host_clock`: the simulation's tick ledger, the
/// sound phase's time and seed, the lightmap load), where std's would
/// panic. The page's entry makes it before the machine and its feature plan
/// (`h2rt_init`).
#[cfg(all(feature = "machine", target_arch = "wasm32", target_os = "unknown"))]
impl PageClock {
    pub fn install_host_clock() {
        timeline::host_clock::install(timeline::host_clock::Source {
            monotonic_ns: || PageClock.monotonic_ns(),
            wall_unix_ns: || PageClock.wall_unix_ns(),
        });
    }
}

/// Milliseconds as the page gives them to whole nanoseconds; a negative or
/// non-finite value (a broken clock) is zero.
pub fn ms_to_ns(ms: f64) -> u64 {
    if ms.is_finite() && ms > 0.0 { (ms * 1e6) as u64 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_clock_converts_milliseconds_and_refuses_nonsense() {
        assert_eq!(ms_to_ns(1.5), 1_500_000);
        assert_eq!(ms_to_ns(-3.0), 0);
        assert_eq!(ms_to_ns(f64::NAN), 0);
        // 2026-01-01T00:00:00Z.
        assert_eq!(nt_time_100ns(1_767_225_600 * 1_000_000_000), 134_116_992_000_000_000);
        let c = ManualClock::new(5, 7);
        c.advance(10);
        assert_eq!((c.monotonic_ns(), c.wall_unix_ns()), (15, 17));
    }
}
