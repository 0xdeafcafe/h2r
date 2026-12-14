//! The eye wire's pacing: how many frames may be on the link without a
//! `RECEIVED`, and the bitrate the headset's reports steer
//! (docs/extensions/game/vr-head-look.md, "The eye wire"; the numbers'
//! reasoning in docs/extensions/game/notes/2026-12-07-eye-wire-protocol.md).

use std::collections::VecDeque;
use std::time::Duration;
use timeline::host_clock::Instant;

use crate::head_eyes::default_mbps;

/// Frames sent and not yet received: one on the link, one behind it.
pub const WINDOW: usize = 2;
/// A delta's one-way time past this (1.5 frames at 72 Hz) is the link falling behind.
pub const ONE_WAY_LIMIT: Duration = Duration::from_micros(20_833);
/// Allow brief decoder bursts. Older viewers include a GL polling
/// interval in this measurement, newer ones timestamp dequeue directly.
pub const DECODE_LIMIT: Duration = Duration::from_micros(11_111 + 13_889);
/// Samples over a limit before the rate steps down.
pub const OVERSTEP_FRAMES: u32 = 18;
/// Calm this long steps the rate back up.
pub const RECOVER: Duration = Duration::from_secs(1);
/// No receipt for the oldest frame this long: the headset is gone.
pub const STALLED: Duration = Duration::from_secs(2);
pub const MIN_MBPS: u32 = 20;

/// The window and the rate controller for one connection.
pub struct Pacer {
    /// Seq, when sent, whether a key picture.
    outstanding: VecDeque<(u64, Instant, bool)>,
    pub mbps: u32,
    /// The configured rate the stream climbs back to.
    target: u32,
    // RECEIVED and DONE are separate messages and may span different
    // frames. Neither can clear the other stage's streak.
    link_over: u32,
    decode_over: u32,
    healthy_receipts: u32,
    /// The last time the rate moved or a frame was over a limit.
    calm_since: Instant,
}

impl Pacer {
    pub fn new(now: Instant) -> Self {
        Self::with_target(default_mbps(), now)
    }

    pub fn with_target(target: u32, now: Instant) -> Self {
        Self { outstanding: VecDeque::with_capacity(WINDOW), mbps: target, target, link_over: 0, decode_over: 0, healthy_receipts: 0, calm_since: now }
    }

    pub fn room(&self) -> bool {
        self.outstanding.len() < WINDOW
    }

    pub fn in_flight(&self) -> usize {
        self.outstanding.len()
    }

    pub fn sent(&mut self, seq: u64, now: Instant, key: bool) {
        self.outstanding.push_back((seq, now, key));
    }

    /// `RECEIVED` for `seq`: it and every frame before it leave the window.
    /// When it was sent and whether it was a key; `None` for a seq not in
    /// the window.
    pub fn received(&mut self, seq: u64) -> Option<(Instant, bool)> {
        let at = self.outstanding.iter().position(|&(s, ..)| s == seq)?;
        let (_, sent, key) = self.outstanding[at];
        self.outstanding.drain(..=at);
        Some((sent, key))
    }

    pub fn stalled(&self, now: Instant) -> bool {
        self.outstanding.front().is_some_and(|&(_, sent, _)| now.duration_since(sent) >= STALLED)
    }

    /// One frame's measures: its one-way time (a key's burst is not the
    /// link's lateness, so `None` for keys) and the headset's decode time,
    /// when known. The new rate when this frame steps it down.
    pub fn observe(&mut self, one_way: Option<Duration>, decode: Option<Duration>, now: Instant) -> Option<u32> {
        let mut late = false;
        if let Some(time) = one_way {
            if time > ONE_WAY_LIMIT {
                self.link_over = self.link_over.saturating_add(1);
                late = true;
            } else {
                self.link_over = 0;
                self.healthy_receipts = self.healthy_receipts.saturating_add(1);
            }
        }
        if let Some(time) = decode {
            if time > DECODE_LIMIT {
                self.decode_over = self.decode_over.saturating_add(1);
                late = true;
            } else {
                self.decode_over = 0;
            }
        }
        if late {
            self.calm_since = now;
            self.healthy_receipts = 0;
        }
        if self.link_over.max(self.decode_over) < OVERSTEP_FRAMES || self.mbps <= MIN_MBPS {
            return None;
        }
        // One reduction even if both stages are slow together.
        self.link_over = 0;
        self.decode_over = 0;
        self.mbps = (self.mbps * 85 / 100).max(MIN_MBPS);
        Some(self.mbps)
    }

    /// The next rate up after [`RECOVER`] with no frame over a limit: five
    /// percent more, to at most the configured rate.
    pub fn tick(&mut self, now: Instant) -> Option<u32> {
        if self.mbps >= self.target || self.healthy_receipts < OVERSTEP_FRAMES
            || now.saturating_duration_since(self.calm_since) < RECOVER
        {
            return None;
        }
        self.calm_since = now;
        self.healthy_receipts = 0;
        self.mbps = (self.mbps * 105 / 100).max(self.mbps + 1).min(self.target);
        Some(self.mbps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn a_receipt_frees_its_frame_and_those_before_it() {
        let now = Instant::now();
        let mut p = Pacer::with_target(150, now);
        p.sent(3, now, true);
        p.sent(4, now + MS, false);
        assert!(!p.room());
        assert_eq!(p.received(9), None, "not in the window");
        assert_eq!(p.received(4), Some((now + MS, false)));
        assert!(p.room());
        assert_eq!(p.in_flight(), 0);
    }

    #[test]
    fn a_silent_headset_stalls_the_window() {
        let now = Instant::now();
        let mut p = Pacer::with_target(150, now);
        p.sent(1, now, false);
        assert!(!p.stalled(now + STALLED - MS));
        assert!(p.stalled(now + STALLED));
    }

    #[test]
    fn persistent_pressure_steps_down_and_calm_steps_back_up() {
        let now = Instant::now();
        let mut p = Pacer::with_target(150, now);
        let slow = Some(ONE_WAY_LIMIT + MS);
        for _ in 1..OVERSTEP_FRAMES {
            assert_eq!(p.observe(slow, None, now), None);
        }
        assert_eq!(p.observe(slow, None, now), Some(127), "150 x 0.85");
        // A slow decode counts the same; an on-time frame resets the run.
        for _ in 1..OVERSTEP_FRAMES {
            p.observe(None, Some(DECODE_LIMIT + MS), now);
        }
        assert_eq!(p.observe(Some(MS), Some(MS), now), None);
        assert_eq!(p.observe(None, Some(DECODE_LIMIT + MS), now), None, "the run started over");
        // Calm for a second: five percent back up, never past the target.
        assert_eq!(p.tick(now + RECOVER), None, "silence is not a healthy link");
        for _ in 0..OVERSTEP_FRAMES { p.observe(Some(MS), None, now); }
        assert_eq!(p.tick(now + RECOVER - MS), None);
        assert_eq!(p.tick(now + RECOVER), Some(133));
        let mut at = now + RECOVER;
        for _ in 0..20 {
            for _ in 0..OVERSTEP_FRAMES { p.observe(Some(MS), None, at); }
            at += RECOVER;
            p.tick(at);
        }
        assert_eq!(p.mbps, 150);
        assert_eq!(p.tick(at + RECOVER), None);
    }

    #[test]
    fn interleaved_receipts_and_decoder_reports_keep_independent_streaks() {
        let now = Instant::now();
        for (link, decode) in [(MS * 25, MS * 10), (MS, MS * 30), (MS * 25, MS * 30)] {
            let mut p = Pacer::with_target(150, now);
            for _ in 0..OVERSTEP_FRAMES {
                p.observe(Some(link), None, now);
                p.observe(None, None, now); // no measurement, e.g. a key receipt
                p.observe(None, Some(decode), now);
            }
            assert_eq!(p.mbps, 127);
        }
    }

    #[test]
    fn a_refresh_of_output_polling_does_not_lower_picture_quality() {
        let now = Instant::now();
        let mut p = Pacer::with_target(150, now);
        for _ in 0..72 {
            p.observe(Some(MS * 5), None, now);
            p.observe(None, Some(MS * 21), now);
        }
        assert_eq!(p.mbps, 150);
    }

    #[test]
    fn the_rate_stops_at_the_floor() {
        let now = Instant::now();
        let mut p = Pacer::with_target(MIN_MBPS, now);
        for _ in 0..OVERSTEP_FRAMES * 2 {
            assert_eq!(p.observe(Some(Duration::from_secs(1)), None, now), None);
        }
        assert_eq!(p.mbps, MIN_MBPS);
    }
}
