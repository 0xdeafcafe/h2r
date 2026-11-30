//! The host's monotonic and wall clocks, for code that runs on the native
//! host and in the browser alike: the simulation's tick ledger
//! (`engine::sim_tick`), the sound phase's time and the sound seed
//! (`sim_bridge::sim_sound`), the lightmap store's load time
//! (docs/runtime/web-runtime/web-runtime.md, "The host clock").
//!
//! `std::time::Instant::now` and `SystemTime::now` panic on
//! wasm32-unknown-unknown. Natively [`Instant`] is std's `Instant` and
//! [`since_unix_epoch`] reads `SystemTime`, so host timings are std's to
//! the nanosecond. On wasm32 both read the [`Source`] the web runtime
//! installs at boot (`web_runtime::clock::PageClock`: the page's
//! `performance.now()` and `Date.now()`); before one is installed the
//! monotonic clock is [`crate::now_ns`]'s cell and the wall clock reads 0.
//!
//! Neither clock drives the game: the kernel's logical clock does. These
//! time host work and seed what retail seeds from `time(0)`.

use std::ops::{Add, Sub};
use std::time::Duration;

/// A point on the host's monotonic clock: std's `Instant` natively, the
/// installed [`Source`]'s nanoseconds on wasm32. The methods are the
/// subset of std's the simulation uses, with std's saturating meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant(imp::Raw);

impl Instant {
    /// Now on the host's monotonic clock.
    #[inline]
    pub fn now() -> Instant {
        Instant(imp::now())
    }

    /// The time from `earlier` to this point; zero when `earlier` is later.
    #[inline]
    pub fn saturating_duration_since(&self, earlier: Instant) -> Duration {
        imp::since(self.0, earlier.0)
    }

    /// As [`Instant::saturating_duration_since`], which std's is too.
    #[inline]
    pub fn duration_since(&self, earlier: Instant) -> Duration {
        self.saturating_duration_since(earlier)
    }

    /// The time since this point.
    #[inline]
    pub fn elapsed(&self) -> Duration {
        Instant::now().saturating_duration_since(*self)
    }

    /// The time from `earlier` to this point; `None` when `earlier` is later.
    #[inline]
    pub fn checked_duration_since(&self, earlier: Instant) -> Option<Duration> {
        (*self >= earlier).then(|| self.saturating_duration_since(earlier))
    }

    /// `d` after this point; `None` past the clock's range.
    #[inline]
    pub fn checked_add(&self, d: Duration) -> Option<Instant> {
        imp::checked_add(self.0, d).map(Instant)
    }

    /// `d` before this point; `None` before the clock's earliest reading.
    #[inline]
    pub fn checked_sub(&self, d: Duration) -> Option<Instant> {
        imp::checked_sub(self.0, d).map(Instant)
    }
}

impl std::ops::AddAssign<Duration> for Instant {
    #[inline]
    fn add_assign(&mut self, d: Duration) {
        *self = *self + d;
    }
}

impl std::ops::SubAssign<Duration> for Instant {
    #[inline]
    fn sub_assign(&mut self, d: Duration) {
        *self = *self - d;
    }
}

impl Add<Duration> for Instant {
    type Output = Instant;

    #[inline]
    fn add(self, d: Duration) -> Instant {
        Instant(imp::add(self.0, d))
    }
}

impl Sub<Duration> for Instant {
    type Output = Instant;

    /// `d` before this point; this point when that is before the clock's
    /// earliest reading (where std's would panic).
    #[inline]
    fn sub(self, d: Duration) -> Instant {
        Instant(imp::sub(self.0, d))
    }
}

impl Sub<Instant> for Instant {
    type Output = Duration;

    #[inline]
    fn sub(self, earlier: Instant) -> Duration {
        self.saturating_duration_since(earlier)
    }
}

/// The host's wall clock as the time since the Unix epoch; zero when it
/// reads before the epoch, or on wasm32 before a [`Source`] is installed.
pub fn since_unix_epoch() -> Duration {
    imp::since_unix_epoch()
}

/// The host's wall clock as a `SystemTime`, for code that keeps one (file
/// stamps, seeds): `SystemTime::now` natively, the installed [`Source`]'s
/// wall clock on wasm32 (the epoch before one is installed).
pub fn system_now() -> std::time::SystemTime {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        std::time::SystemTime::now()
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        std::time::UNIX_EPOCH + since_unix_epoch()
    }
}

/// The clocks the browser's host gives (wasm32 only): nanoseconds on a
/// clock that never goes back, and nanoseconds since the Unix epoch.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub monotonic_ns: fn() -> u64,
    pub wall_unix_ns: fn() -> u64,
}

/// Makes `source` the host clock (wasm32 only). A later call replaces it.
/// The monotonic readings must not go back across the change.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub fn install(source: Source) {
    imp::install(source);
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod imp {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    pub type Raw = std::time::Instant;

    #[inline]
    pub fn now() -> Raw {
        std::time::Instant::now()
    }

    #[inline]
    pub fn since(later: Raw, earlier: Raw) -> Duration {
        later.saturating_duration_since(earlier)
    }

    #[inline]
    pub fn add(at: Raw, d: Duration) -> Raw {
        at + d
    }

    #[inline]
    pub fn sub(at: Raw, d: Duration) -> Raw {
        at.checked_sub(d).unwrap_or(at)
    }

    #[inline]
    pub fn checked_add(at: Raw, d: Duration) -> Option<Raw> {
        at.checked_add(d)
    }

    #[inline]
    pub fn checked_sub(at: Raw, d: Duration) -> Option<Raw> {
        at.checked_sub(d)
    }

    pub fn since_unix_epoch() -> Duration {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO)
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod imp {
    use std::sync::Mutex;
    use std::time::Duration;

    use super::Source;

    /// Nanoseconds on the monotonic clock.
    pub type Raw = u64;

    static SOURCE: Mutex<Option<Source>> = Mutex::new(None);

    fn source() -> Option<Source> {
        *SOURCE.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn install(source: Source) {
        *SOURCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(source);
    }

    #[inline]
    pub fn now() -> Raw {
        source().map_or_else(crate::now_ns, |s| (s.monotonic_ns)())
    }

    #[inline]
    pub fn since(later: Raw, earlier: Raw) -> Duration {
        Duration::from_nanos(later.saturating_sub(earlier))
    }

    #[inline]
    pub fn add(at: Raw, d: Duration) -> Raw {
        at.saturating_add(u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
    }

    #[inline]
    pub fn sub(at: Raw, d: Duration) -> Raw {
        at.saturating_sub(u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
    }

    #[inline]
    pub fn checked_add(at: Raw, d: Duration) -> Option<Raw> {
        at.checked_add(u64::try_from(d.as_nanos()).ok()?)
    }

    #[inline]
    pub fn checked_sub(at: Raw, d: Duration) -> Option<Raw> {
        at.checked_sub(u64::try_from(d.as_nanos()).ok()?)
    }

    pub fn since_unix_epoch() -> Duration {
        source().map_or(Duration::ZERO, |s| Duration::from_nanos((s.wall_unix_ns)()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The host clock keeps std's time: spans add, saturate and never go
    /// back, and the wall clock is past the epoch.
    #[test]
    fn the_host_clock_is_std_on_the_host() {
        let t = Instant::now();
        let later = t + Duration::from_millis(16);
        assert_eq!(later.saturating_duration_since(t), Duration::from_millis(16));
        assert_eq!(later - t, Duration::from_millis(16));
        assert_eq!(t.saturating_duration_since(later), Duration::ZERO, "an earlier point saturates");
        assert!(Instant::now() >= t);
        assert!(t.elapsed() <= Instant::now().saturating_duration_since(t));
        // 2026-01-01T00:00:00Z.
        assert!(since_unix_epoch().as_secs() > 1_767_225_600);
    }
}
