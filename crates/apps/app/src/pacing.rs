//! Frame pacing: keeping guest time in step with the wall clock.
//!
//! The kernel counts guest work and idle advances in 100 ns ticks. Its
//! periodic vblank source runs at 60 Hz on that logical clock. A fast host
//! can reach a guest deadline in less wall time than the interval it spans.
//!
//! [`Pacer`] closes that gap without touching the kernel. The guest thread
//! reports the guest clock between scheduler slices, and the pacer compares
//! guest time elapsed against wall time elapsed:
//!
//! * guest ahead by more than `max_lead`: sleep the difference (normal case
//!   on a fast host; this is what makes 60 Hz look like 60 Hz);
//! * guest behind by more than `max_lag` (a slow host, a breakpoint, a long
//!   load): rebase, so the game slows down rather than fast-forwarding later
//!   to catch up. The rebase forgives all but half the allowance
//!   ([`rebase_keep`]): guest time moves in jumps (an idle advance to the
//!   next vblank deadline takes no wall time), so a rebase to zero lag in
//!   the middle of a frame would read the frame's next jump as a lead and
//!   sleep a game that is behind real time;
//! * otherwise run.
//!
//! [`PacePolicy::Scaled`] holds guest time to a fixed multiple of wall time
//! instead (`h2 play --speed X`): `X` guest seconds a wall second. Guest time
//! stays the one clock the game reads; the speed only sets how fast it runs.
//!
//! [`VBlank`] expresses display-refresh arithmetic in the same tick units.

use std::time::Duration;

/// Kernel clock rate: 100 ns ticks (`KeQueryPerformanceFrequency` in the
/// kernel HLE reports this, not the retail 733 MHz TSC rate).
pub const TICKS_PER_SECOND: u64 = 10_000_000;

/// Converts guest ticks to a duration.
pub fn ticks_to_duration(ticks: u64) -> Duration {
    Duration::from_nanos(ticks.saturating_mul(100))
}

/// Converts a duration to guest ticks (truncating).
pub fn duration_to_ticks(d: Duration) -> u64 {
    (d.as_nanos() / 100).min(u64::MAX as u128) as u64
}

/// A display refresh rate as an exact fraction (fields per second).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VBlank {
    /// Numerator of the rate in Hz.
    pub num: u64,
    /// Denominator of the rate in Hz.
    pub den: u64,
}

impl VBlank {
    /// NTSC-M, 60000/1001 (59.94) Hz: the North American retail console.
    pub const NTSC: VBlank = VBlank {
        num: 60_000,
        den: 1001,
    };
    /// PAL-60 / an even 60 Hz.
    pub const HZ60: VBlank = VBlank { num: 60, den: 1 };
    /// PAL-50.
    pub const PAL50: VBlank = VBlank { num: 50, den: 1 };

    /// Vertical blanks completed by guest time `ticks` (the first at time 0).
    pub fn count_at(self, ticks: u64) -> u64 {
        ((ticks as u128 * self.num as u128) / (TICKS_PER_SECOND as u128 * self.den as u128)) as u64
    }

    /// Guest time of vertical blank number `n`, rounded up to a whole tick.
    pub fn time_of(self, n: u64) -> u64 {
        (n as u128 * TICKS_PER_SECOND as u128 * self.den as u128).div_ceil(self.num as u128) as u64
    }

    /// Guest time of the first vertical blank strictly after `ticks`.
    pub fn next_after(self, ticks: u64) -> u64 {
        self.time_of(self.count_at(ticks) + 1)
    }

    /// One refresh period.
    pub fn period(self) -> Duration {
        Duration::from_nanos((1_000_000_000u128 * self.den as u128 / self.num as u128) as u64)
    }
}

/// How guest time is held to the wall clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PacePolicy {
    /// Never sleep (headless runs, traces, benchmarks).
    Unpaced,
    /// Hold guest time to wall time.
    RealTime {
        /// Guest time may run this far ahead before the guest thread sleeps.
        max_lead: Duration,
        /// Guest time may fall this far behind before the pacer rebases. A
        /// rebase leaves half of it standing ([`rebase_keep`]).
        max_lag: Duration,
    },
    /// Hold guest time to `speed` times wall time. The allowances are in
    /// wall time, as for [`RealTime`](Self::RealTime). Build it with
    /// [`PacePolicy::scaled`], which gives `RealTime` itself at 1.
    Scaled {
        /// Guest seconds per wall second (finite, above 0, not 1).
        speed: f64,
        max_lead: Duration,
        max_lag: Duration,
    },
}

impl PacePolicy {
    /// Real time with a 2 ms lead allowance and a 100 ms lag allowance.
    pub const REAL_TIME: PacePolicy = PacePolicy::RealTime {
        max_lead: Duration::from_millis(2),
        max_lag: Duration::from_millis(100),
    };

    /// Slowest and fastest [`scaled`](Self::scaled) speeds.
    pub const MIN_SPEED: f64 = 0.125;
    pub const MAX_SPEED: f64 = 8.0;

    /// Guest time at `speed` times wall time, with [`REAL_TIME`](Self::REAL_TIME)'s
    /// allowances. 1 is `REAL_TIME` itself, so real-time play takes one path
    /// whatever the flag says. `None` outside [`MIN_SPEED`](Self::MIN_SPEED)
    /// ..= [`MAX_SPEED`](Self::MAX_SPEED) or not finite.
    pub fn scaled(speed: f64) -> Option<PacePolicy> {
        if !(Self::MIN_SPEED..=Self::MAX_SPEED).contains(&speed) {
            return None;
        }
        if speed == 1.0 {
            return Some(Self::REAL_TIME);
        }
        let PacePolicy::RealTime { max_lead, max_lag } = Self::REAL_TIME else {
            unreachable!()
        };
        Some(PacePolicy::Scaled { speed, max_lead, max_lag })
    }

    /// Guest seconds per wall second the pacer holds: 1 for real time, the
    /// scale for [`Scaled`](Self::Scaled), `None` unpaced (the host's speed,
    /// which only a measurement can tell).
    pub fn speed(&self) -> Option<f64> {
        match *self {
            PacePolicy::Unpaced => None,
            PacePolicy::RealTime { .. } => Some(1.0),
            PacePolicy::Scaled { speed, .. } => Some(speed),
        }
    }
}

impl Default for PacePolicy {
    fn default() -> Self {
        PacePolicy::REAL_TIME
    }
}

/// The lag a rebase leaves standing: half the lag allowance (50 ms at
/// [`PacePolicy::REAL_TIME`]).
///
/// Guest time moves in jumps the wall clock does not see: the kernel
/// charges work as it runs, then advances to the next vblank deadline when
/// every thread is idle (`kernel/src/threads.rs`, "idle: clock to
/// deadline"), up to two 60 Hz fields in a 30 Hz frame. A rebase lands
/// wherever the lag crossed the allowance, mostly mid-frame. Rebased to
/// zero lag, the rest of that frame's jumps read as a lead of up to a frame
/// and the guest thread slept although the game was behind real time, once
/// every few frames for as long as it stayed slow. Half the allowance
/// covers those jumps, so a guest behind real time never sleeps; a guest
/// that recovers runs at most that far ahead before it sleeps again, within
/// what `max_lag` already lets it make up.
pub fn rebase_keep(max_lag: Duration) -> Duration {
    max_lag / 2
}

/// What the guest thread should do now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaceAction {
    /// Keep running.
    Run,
    /// Guest is ahead: sleep this long, then continue.
    Sleep(Duration),
    /// Guest fell behind by `lag`; the pacer rebased and forgave all of it
    /// but [`rebase_keep`].
    Rebased { lag: Duration },
}

/// Counters for the status line and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaceStats {
    /// Sleeps requested.
    pub sleeps: u64,
    /// Total sleep requested.
    pub slept: Duration,
    /// Rebases after falling behind.
    pub rebases: u64,
    /// Largest lag a rebase met.
    pub worst_lag: Duration,
}

/// Maps guest time onto wall time. Pure: the caller supplies both clocks.
#[derive(Clone, Debug)]
pub struct Pacer {
    policy: PacePolicy,
    /// Guest ticks and wall time at the last (re)base.
    origin: Option<(u64, Duration)>,
    stats: PaceStats,
}

impl Pacer {
    pub fn new(policy: PacePolicy) -> Self {
        Self {
            policy,
            origin: None,
            stats: PaceStats::default(),
        }
    }

    pub fn policy(&self) -> PacePolicy {
        self.policy
    }

    pub fn stats(&self) -> PaceStats {
        self.stats
    }

    /// Forget the origin (after a pause, a reset or a load). The next call
    /// to [`decide`](Self::decide) rebases without counting a lag.
    pub fn reset(&mut self) {
        self.origin = None;
    }

    /// Decide given the guest clock (`guest_ticks`, 100 ns) and wall time
    /// since any fixed point (`wall`).
    pub fn decide(&mut self, guest_ticks: u64, wall: Duration) -> PaceAction {
        let (speed, max_lead, max_lag) = match self.policy {
            PacePolicy::Unpaced => return PaceAction::Run,
            PacePolicy::RealTime { max_lead, max_lag } => (None, max_lead, max_lag),
            PacePolicy::Scaled { speed, max_lead, max_lag } => (Some(speed), max_lead, max_lag),
        };
        let Some((g0, w0)) = self.origin else {
            self.origin = Some((guest_ticks, wall));
            return PaceAction::Run;
        };
        if guest_ticks < g0 || wall < w0 {
            // A clock went backwards (guest reset, new machine): start over.
            self.origin = Some((guest_ticks, wall));
            return PaceAction::Run;
        }
        // Guest time elapsed, as the wall time it is due to take.
        let guest = guest_to_wall(ticks_to_duration(guest_ticks - g0), speed);
        let real = wall - w0;
        if guest > real + max_lead {
            let d = guest - real;
            self.stats.sleeps += 1;
            self.stats.slept += d;
            return PaceAction::Sleep(d);
        }
        if real > guest + max_lag {
            let lag = real - guest;
            // `wall - w0 > max_lag`, so `wall` exceeds the keep.
            self.origin = Some((guest_ticks, wall - rebase_keep(max_lag)));
            self.stats.rebases += 1;
            self.stats.worst_lag = self.stats.worst_lag.max(lag);
            return PaceAction::Rebased { lag };
        }
        PaceAction::Run
    }
}

/// The wall time `guest` (guest time elapsed) takes at `speed`; real time
/// (`None`) takes it as it is, untouched by any arithmetic.
fn guest_to_wall(guest: Duration, speed: Option<f64>) -> Duration {
    match speed {
        None => guest,
        // Whole nanoseconds, rounded: exact for any span under 104 days.
        Some(s) => Duration::from_nanos((guest.as_nanos() as f64 / s).round() as u64),
    }
}

/// Smoothed rate of some event (frames, presents), for the title bar.
#[derive(Clone, Debug, Default)]
pub struct RateMeter {
    window_start: Option<Duration>,
    count: u64,
    rate: f64,
}

impl RateMeter {
    /// Records one event at `now`; returns the rate when a window of at
    /// least `every` closes.
    pub fn tick(&mut self, now: Duration, every: Duration) -> Option<f64> {
        self.count += 1;
        self.sample(now, every)
    }

    /// Closes the window at `now` if it is `every` long, without counting.
    pub fn sample(&mut self, now: Duration, every: Duration) -> Option<f64> {
        let start = *self.window_start.get_or_insert(now);
        let span = now.saturating_sub(start);
        if span >= every && !span.is_zero() {
            self.rate = self.count as f64 / span.as_secs_f64();
            self.count = 0;
            self.window_start = Some(now);
            return Some(self.rate);
        }
        None
    }

    /// The last closed window's rate.
    pub fn rate(&self) -> f64 {
        self.rate
    }
}

/// A rate over a sliding window of the last `span`, from a running total
/// sampled at irregular times. Meant for slow producers: at 1.4 frames a
/// second, a one-second window reads 0, 1 or 2; five seconds reads 1.4.
#[derive(Clone, Debug)]
pub struct WindowedRate {
    span: Duration,
    /// (time, running total), oldest first.
    samples: std::collections::VecDeque<(Duration, u64)>,
}

impl WindowedRate {
    pub fn new(span: Duration) -> Self {
        Self {
            span,
            samples: Default::default(),
        }
    }

    /// Records the running `total` at `now` and returns the rate over the
    /// last `span` (or since the first sample, if that is shorter). 0 until
    /// two samples are apart in time.
    pub fn record(&mut self, now: Duration, total: u64) -> f64 {
        self.samples.push_back((now, total));
        // Keep one sample at or before the window start as the reference.
        while self.samples.len() > 2 && self.samples[1].0 + self.span <= now {
            self.samples.pop_front();
        }
        let (t0, n0) = self.samples[0];
        let dt = now.saturating_sub(t0);
        if dt.is_zero() {
            return 0.0;
        }
        total.saturating_sub(n0) as f64 / dt.as_secs_f64()
    }

    /// Events in the window (for counters such as dropped frames).
    pub fn count(&self) -> u64 {
        match (self.samples.front(), self.samples.back()) {
            (Some(a), Some(b)) => b.1.saturating_sub(a.1),
            _ => 0,
        }
    }
}

/// What the shell reports to [`observe_frames`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FrameEvent {
    /// A new frame reached the window; the shell's clock when it did.
    Shown(Duration),
    /// Frames the game made that never reached the window, over the run.
    Dropped(u64),
}

static OBSERVER: std::sync::OnceLock<Box<dyn Fn(FrameEvent) + Send + Sync>> = std::sync::OnceLock::new();

/// Hands the shell's frame events to `f` (the play session's summary,
/// docs/apps/cli/play-session.md). The first caller wins.
pub fn observe_frames(f: impl Fn(FrameEvent) + Send + Sync + 'static) {
    let _ = OBSERVER.set(Box::new(f));
}

/// The shell's report of one event to whatever [`observe_frames`] set.
pub fn observed(event: FrameEvent) {
    if let Some(f) = OBSERVER.get() {
        f(event);
    }
}

/// How evenly new frames reached the window over the last `span`: the
/// interval before each, as the shell's redraw drew it. A rate alone hides
/// jitter (30 frames a second with one held for 100 ms still reads near
/// 30); the spread shows it.
#[derive(Clone, Debug)]
pub struct ShownSpread {
    span: Duration,
    last: Option<Duration>,
    /// (when shown, the interval before it), oldest first.
    intervals: std::collections::VecDeque<(Duration, Duration)>,
}

/// [`ShownSpread::spread`]: frames a second and interval percentiles, ms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spread {
    pub fps: f64,
    pub p50_ms: f64,
    pub p99_ms: f64,
    /// The longest interval, including the one still open at the reading
    /// (a stall shows while it lasts).
    pub max_ms: f64,
    /// The game's frames that never reached the window over the shell's
    /// status window (the title's `dropped`); [`ShownSpread`] leaves it 0
    /// and the shell fills it.
    pub dropped: u64,
}

impl ShownSpread {
    pub fn new(span: Duration) -> Self {
        Self { span, last: None, intervals: Default::default() }
    }

    /// A new frame reached the window at `now`.
    pub fn shown(&mut self, now: Duration) {
        if let Some(last) = self.last.replace(now) {
            self.intervals.push_back((now, now.saturating_sub(last)));
        }
        self.forget(now);
    }

    fn forget(&mut self, now: Duration) {
        while self.intervals.front().is_some_and(|&(at, _)| at + self.span <= now) {
            self.intervals.pop_front();
        }
    }

    /// The spread at `now`; `None` while the window holds no interval.
    pub fn spread(&mut self, now: Duration) -> Option<Spread> {
        self.forget(now);
        if self.intervals.is_empty() {
            return None;
        }
        let mut ms: Vec<f64> = self.intervals.iter().map(|(_, d)| d.as_secs_f64() * 1e3).collect();
        ms.sort_unstable_by(f64::total_cmp);
        // Nearest rank.
        let rank = |p: f64| ms[((p / 100.0 * ms.len() as f64).ceil() as usize).clamp(1, ms.len()) - 1];
        let open = self.last.map_or(0.0, |last| now.saturating_sub(last).as_secs_f64() * 1e3);
        let total: f64 = ms.iter().sum();
        Some(Spread {
            fps: if total > 0.0 { ms.len() as f64 * 1e3 / total } else { 0.0 },
            p50_ms: rank(50.0),
            p99_ms: rank(99.0),
            max_ms: ms[ms.len() - 1].max(open),
            dropped: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 30 frames a second with one held for 100 ms: the rate stays near
    /// 30, the spread names the hitch; a stall shows in `max` while it
    /// lasts, and old intervals leave the window.
    #[test]
    fn shown_spread_names_a_hitch_the_rate_hides() {
        let mut s = ShownSpread::new(Duration::from_secs(5));
        let mut t = Duration::ZERO;
        assert_eq!(s.spread(t), None);
        for i in 0..90 {
            t += Duration::from_micros(if i == 45 { 100_000 } else { 33_333 });
            s.shown(t);
        }
        let sp = s.spread(t).unwrap();
        assert!((sp.fps - 29.4).abs() < 0.2, "{sp:?}");
        assert!((sp.p50_ms - 33.3).abs() < 0.1, "{sp:?}");
        assert!((sp.max_ms - 100.0).abs() < 0.1, "{sp:?}");
        // 88 even intervals and one long: under 100, p99 is the last.
        assert!((sp.p99_ms - 100.0).abs() < 0.1, "{sp:?}");
        // Nothing new for 400 ms: the open interval is the max.
        assert!((s.spread(t + Duration::from_millis(400)).unwrap().max_ms - 400.0).abs() < 0.1);
        // Five seconds later the window is empty.
        assert_eq!(s.spread(t + Duration::from_secs(5)), None);
    }

    #[test]
    fn windowed_rate_reads_slow_producers_steadily() {
        // 1.4 events a second, sampled once a second: a 1 s window would
        // read 1 or 2 (or 0 when an event takes longer); 5 s reads 1.4.
        let mut w = WindowedRate::new(Duration::from_secs(5));
        let mut readings = Vec::new();
        for sec in 0..=20u64 {
            let total = sec * 14 / 10;
            readings.push(w.record(Duration::from_secs(sec), total));
        }
        for r in &readings[6..] {
            assert!((r - 1.4).abs() < 0.25, "{readings:?}");
        }
        assert_eq!(readings[0], 0.0);
    }

    #[test]
    fn windowed_rate_forgets_old_bursts_and_counts_the_window() {
        let mut w = WindowedRate::new(Duration::from_secs(5));
        w.record(Duration::from_secs(0), 0);
        w.record(Duration::from_secs(1), 300); // a burst
        for sec in 2..=12u64 {
            w.record(Duration::from_secs(sec), 300);
        }
        assert_eq!(w.record(Duration::from_secs(13), 300), 0.0);
        assert_eq!(w.count(), 0);
        w.record(Duration::from_secs(14), 303);
        assert_eq!(w.count(), 3);
    }

    const MS: u64 = 10_000; // ticks per millisecond

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn tick_conversions() {
        assert_eq!(ticks_to_duration(TICKS_PER_SECOND), Duration::from_secs(1));
        assert_eq!(duration_to_ticks(ms(16)), 16 * MS);
        assert_eq!(ticks_to_duration(u64::MAX), Duration::from_nanos(u64::MAX));
    }

    #[test]
    fn vblank_ntsc() {
        let v = VBlank::NTSC;
        assert_eq!(v.count_at(0), 0);
        // One NTSC field is 166833.33 ticks.
        assert_eq!(v.count_at(166_833), 0);
        assert_eq!(v.count_at(166_834), 1);
        assert_eq!(v.time_of(1), 166_834);
        assert_eq!(v.next_after(0), 166_834);
        assert_eq!(v.next_after(166_834), v.time_of(2));
        // 60000/1001 fields per second: 59 complete fields after one second.
        assert_eq!(v.count_at(TICKS_PER_SECOND), 59);
        assert_eq!(v.count_at(1001 * TICKS_PER_SECOND), 60_000);
        assert_eq!(v.period(), Duration::from_nanos(16_683_333));
    }

    #[test]
    fn vblank_round_trip() {
        for v in [VBlank::NTSC, VBlank::HZ60, VBlank::PAL50] {
            for n in [0, 1, 2, 59, 60, 61, 12_345, 1_000_000] {
                assert_eq!(v.count_at(v.time_of(n)), n, "{v:?} n={n}");
                assert_eq!(
                    v.count_at(v.time_of(n).saturating_sub(1)),
                    n.saturating_sub(1),
                    "{v:?} n={n}"
                );
            }
        }
    }

    #[test]
    fn unpaced_never_sleeps() {
        let mut p = Pacer::new(PacePolicy::Unpaced);
        assert_eq!(p.decide(0, ms(0)), PaceAction::Run);
        assert_eq!(p.decide(1000 * MS, ms(0)), PaceAction::Run);
    }

    #[test]
    fn guest_ahead_sleeps_the_lead() {
        let mut p = Pacer::new(PacePolicy::REAL_TIME);
        assert_eq!(p.decide(5 * MS, ms(100)), PaceAction::Run); // origin
        // Guest jumped one 60 Hz frame (16.67 ms) while 1 ms of wall passed.
        assert_eq!(
            p.decide(5 * MS + 166_667, ms(101)),
            PaceAction::Sleep(Duration::from_nanos(15_666_700))
        );
        // After sleeping, wall caught up: run.
        assert_eq!(p.decide(5 * MS + 166_667, ms(117)), PaceAction::Run);
        assert_eq!(p.stats().sleeps, 1);
    }

    #[test]
    fn small_leads_are_allowed() {
        let mut p = Pacer::new(PacePolicy::REAL_TIME);
        p.decide(0, ms(0));
        assert_eq!(p.decide(2 * MS, ms(0)), PaceAction::Run);
        assert!(matches!(p.decide(3 * MS, ms(0)), PaceAction::Sleep(_)));
    }

    #[test]
    fn falling_behind_rebases_instead_of_bursting() {
        let mut p = Pacer::new(PacePolicy::REAL_TIME);
        p.decide(0, ms(0));
        // Slow host: 300 ms of wall for 16 ms of guest.
        assert_eq!(
            p.decide(16 * MS, ms(300)),
            PaceAction::Rebased { lag: ms(284) }
        );
        // The rebase leaves half the allowance (50 ms) standing: a frame's
        // jump of guest time 1 ms later is still behind wall time, so no
        // sleep.
        assert_eq!(p.decide(33 * MS, ms(301)), PaceAction::Run);
        // A guest that runs fast again makes up those 50 ms and no more,
        // not the 284 ms it lost: 60 ms of guest against 51 ms of wall is
        // a sleep.
        assert_eq!(p.decide(76 * MS, ms(301)), PaceAction::Sleep(ms(9)));
        assert_eq!(p.stats().rebases, 1);
        assert_eq!(p.stats().worst_lag, ms(284));
    }

    /// A 30 Hz guest on a host slower than real time: each frame charges
    /// its work in slices as the wall clock runs, then idles to the next
    /// two 60 Hz vblank deadlines in jumps that take no wall time (the
    /// kernel's idle advance). However the frame time sits against the
    /// 33.3 ms budget, and wherever in the frame a rebase lands, the guest
    /// thread never sleeps: the game is behind real time throughout. A
    /// rebase to zero lag slept here after every rebase that landed late in
    /// a frame's work.
    #[test]
    fn a_guest_behind_real_time_never_sleeps() {
        let v = VBlank::HZ60;
        for frame_ms in [34u64, 36, 40, 45, 60, 72, 90, 150] {
            let mut p = Pacer::new(PacePolicy::REAL_TIME);
            let (mut guest, mut wall) = (0u64, Duration::ZERO);
            p.decide(guest, wall);
            let slices = 6u64;
            for _ in 0..600 {
                for _ in 0..slices {
                    // 1.5 ms of guest work a slice, 9 ms a frame.
                    guest += 15 * MS / 10;
                    wall += Duration::from_micros(frame_ms * 1000 / slices);
                    assert!(!matches!(p.decide(guest, wall), PaceAction::Sleep(_)), "{frame_ms} ms");
                }
                for _ in 0..2 {
                    guest = v.next_after(guest);
                    assert!(!matches!(p.decide(guest, wall), PaceAction::Sleep(_)), "{frame_ms} ms");
                }
            }
            assert_eq!(p.stats().sleeps, 0, "{frame_ms} ms");
            if frame_ms >= 36 {
                assert!(p.stats().rebases > 0, "{frame_ms} ms");
            }
        }
    }

    /// The same frame loop on a host faster than real time is held to the
    /// vblanks exactly as before: it sleeps off each frame's lead, never
    /// rebases, and wall time ends within the lead allowance of guest time.
    #[test]
    fn a_held_30hz_frame_loop_sleeps_its_remainder() {
        let v = VBlank::HZ60;
        for frame_ms in [5u64, 15, 25, 31] {
            let mut p = Pacer::new(PacePolicy::REAL_TIME);
            let (mut guest, mut wall) = (0u64, Duration::ZERO);
            p.decide(guest, wall);
            for _ in 0..600 {
                for _ in 0..6 {
                    guest += 15 * MS / 10;
                    wall += Duration::from_micros(frame_ms * 1000 / 6);
                    if let PaceAction::Sleep(d) = p.decide(guest, wall) {
                        wall += d;
                    }
                }
                for _ in 0..2 {
                    guest = v.next_after(guest);
                    if let PaceAction::Sleep(d) = p.decide(guest, wall) {
                        wall += d;
                    }
                }
            }
            let target = ticks_to_duration(guest);
            assert!(wall + ms(2) >= target && wall <= target + ms(1), "{frame_ms}: {wall:?} {target:?}");
            assert_eq!(p.stats().rebases, 0, "{frame_ms} ms");
            assert!(p.stats().sleeps >= 600, "{frame_ms} ms");
        }
    }

    #[test]
    fn moderate_lag_is_absorbed() {
        let mut p = Pacer::new(PacePolicy::REAL_TIME);
        p.decide(0, ms(0));
        assert_eq!(p.decide(0, ms(50)), PaceAction::Run);
        // The guest then catches up within the allowance without a sleep.
        assert_eq!(p.decide(51 * MS, ms(50)), PaceAction::Run);
    }

    #[test]
    fn reset_and_backwards_clocks_rebase_silently() {
        let mut p = Pacer::new(PacePolicy::REAL_TIME);
        p.decide(100 * MS, ms(0));
        p.reset();
        assert_eq!(p.decide(100 * MS, ms(10_000)), PaceAction::Run);
        assert_eq!(p.decide(0, ms(10_001)), PaceAction::Run);
        assert_eq!(p.stats().rebases, 0);
    }

    #[test]
    fn simulated_60hz_loop_tracks_wall_time() {
        // A guest that renders instantly and waits for the next NTSC field,
        // under a host that sleeps exactly what it is told.
        let mut p = Pacer::new(PacePolicy::REAL_TIME);
        let v = VBlank::NTSC;
        let mut guest = 0u64;
        let mut wall = Duration::ZERO;
        let mut origin = None;
        for _ in 0..600 {
            guest = v.next_after(guest);
            wall += Duration::from_micros(300); // host work per frame
            origin.get_or_insert((guest, wall));
            if let PaceAction::Sleep(d) = p.decide(guest, wall) {
                wall += d;
            }
        }
        // 599 fields of 16.683 ms after the first; wall stays within the lead allowance.
        let (g0, w0) = origin.unwrap();
        let target = ticks_to_duration(guest - g0) + w0;
        assert!(target > Duration::from_secs(9), "{target:?}");
        assert!(
            wall + ms(2) >= target && wall <= target + ms(1),
            "wall {wall:?} target {target:?}"
        );
        assert_eq!(p.stats().rebases, 0);
    }

    #[test]
    fn scaled_one_is_real_time_itself() {
        assert_eq!(PacePolicy::scaled(1.0), Some(PacePolicy::REAL_TIME));
        assert_eq!(PacePolicy::REAL_TIME.speed(), Some(1.0));
        assert_eq!(PacePolicy::Unpaced.speed(), None);
        for bad in [0.0, -1.0, 0.1, 9.0, f64::NAN, f64::INFINITY] {
            assert_eq!(PacePolicy::scaled(bad), None, "{bad}");
        }
    }

    /// The 1.0 path is bit-identical: a `Scaled` built by hand at speed 1
    /// (which `scaled` never makes) decides exactly as `REAL_TIME` over a
    /// sweep of leads, lags, rebases and resets.
    #[test]
    fn a_speed_of_one_decides_exactly_as_real_time() {
        let mut real = Pacer::new(PacePolicy::REAL_TIME);
        let mut one = Pacer::new(PacePolicy::Scaled {
            speed: 1.0,
            max_lead: ms(2),
            max_lag: ms(100),
        });
        let mut guest = 0u64;
        let mut wall = Duration::ZERO;
        let mut x = 0x9e37_79b9u64;
        for i in 0..20_000u64 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            guest += x % 400_000;
            wall += Duration::from_nanos((x >> 20) % 45_000_000);
            if i % 997 == 0 {
                real.reset();
                one.reset();
            }
            assert_eq!(real.decide(guest, wall), one.decide(guest, wall), "step {i}");
        }
        assert_eq!(real.stats(), one.stats());
        assert!(real.stats().sleeps > 0 && real.stats().rebases > 0);
    }

    #[test]
    fn a_fixed_scale_maps_guest_time_onto_wall_time() {
        let mut p = Pacer::new(PacePolicy::scaled(2.0).unwrap());
        p.decide(0, ms(0));
        // 100 ms of guest time is due 50 ms of wall time in.
        assert_eq!(p.decide(100 * MS, ms(10)), PaceAction::Sleep(ms(40)));
        assert_eq!(p.decide(100 * MS, ms(50)), PaceAction::Run);
        let mut p = Pacer::new(PacePolicy::scaled(0.5).unwrap());
        p.decide(0, ms(0));
        assert_eq!(p.decide(100 * MS, ms(10)), PaceAction::Sleep(ms(190)));
        // Behind by more than the lag allowance, in wall time: rebase.
        let mut p = Pacer::new(PacePolicy::scaled(4.0).unwrap());
        p.decide(0, ms(0));
        assert_eq!(p.decide(400 * MS, ms(201)), PaceAction::Rebased { lag: ms(101) });
    }

    #[test]
    fn a_scaled_60hz_loop_runs_at_its_speed() {
        for speed in [0.5, 1.5, 2.0, 3.0] {
            let mut p = Pacer::new(PacePolicy::scaled(speed).unwrap());
            let v = VBlank::HZ60;
            let (mut guest, mut wall) = (0u64, Duration::ZERO);
            p.decide(guest, wall);
            for _ in 0..600 {
                guest = v.next_after(guest);
                wall += Duration::from_micros(300);
                if let PaceAction::Sleep(d) = p.decide(guest, wall) {
                    wall += d;
                }
            }
            // Ten guest seconds take 10 / speed wall seconds, within the lead.
            let target = ticks_to_duration(guest).div_f64(speed);
            assert!(wall + ms(2) >= target && wall <= target + ms(1), "{speed}: {wall:?} {target:?}");
            assert_eq!(p.stats().rebases, 0);
        }
    }

    #[test]
    fn rate_meter() {
        let mut m = RateMeter::default();
        assert_eq!(m.tick(ms(0), ms(1000)), None);
        for i in 1..60 {
            assert_eq!(m.tick(ms(i * 1000 / 60), ms(1000)), None);
        }
        let r = m.tick(ms(1000), ms(1000)).unwrap();
        assert!((r - 61.0).abs() < 1e-9, "{r}");
        assert_eq!(m.sample(ms(1500), ms(1000)), None);
        assert_eq!(m.sample(ms(2000), ms(1000)), Some(0.0));
    }
}
