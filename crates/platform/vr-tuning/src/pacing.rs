//! How the eye stream keeps to its time: how many frames may be on their way
//! to the headset, when a late one steps the bitrate down, and when a calm
//! link steps it up again (docs/extensions/game/vr-head-look.md, "The eye
//! wire"; the numbers' reasoning in
//! docs/extensions/game/notes/2026-12-07-eye-wire-protocol.md).
//!
//! [`Pacing`] is the `pacing` section of the tuning, so a value is tried on
//! the running game with `vr.tuning.set`. [`Pacer`] is the controller itself:
//! no socket and no clock (every time is handed to it, counted from the
//! connection's start), so a test runs a minute of link in no time. The game's
//! connection is `game_vr::head_pose_server::eye_wire_serve`.

use std::collections::VecDeque;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The `pacing` section: every number the stream's sender goes by.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pacing {
    /// Frames on their way with no receipt: one on the link and one behind
    /// it. One alone never overlaps, and waits a round trip for each; more
    /// than two is delay the head has already moved on from.
    pub window: u32,
    /// A frame longer than this on the way is the link falling behind,
    /// milliseconds: one and a half frames at 72 a second.
    pub link_limit_ms: f32,
    /// A frame longer than this in the headset's decoder is the decoder
    /// falling behind, milliseconds.
    pub decode_limit_ms: f32,
    /// Frames in a row over a limit before the rate steps down, and frames
    /// under it before the rate may step up.
    pub over_frames: u32,
    /// What a step leaves of the rate, percent: down, and up.
    pub step_down_percent: u32,
    pub step_up_percent: u32,
    /// How long with no frame over a limit before a step up, seconds.
    pub calm_s: f32,
    /// The rate is never stepped below this, Mbit/s.
    pub min_mbps: u32,
    /// The rate a connection starts at and climbs back to, Mbit/s. 0 goes by
    /// the VR Resolution setting (`game_vr::head_eyes::default_mbps`).
    pub max_mbps: u32,
    /// This many encoded frames waiting for the link are too old to show:
    /// all of them go, and the encoder makes a picture that needs none.
    pub stale_frames: u32,
    /// The least time between two whole pictures asked of the encoder,
    /// milliseconds: each is a burst the link has to carry.
    pub key_gap_ms: f32,
}

impl Default for Pacing {
    fn default() -> Self {
        Self {
            window: 2,
            link_limit_ms: 20.833,
            decode_limit_ms: 25.0,
            over_frames: 18,
            step_down_percent: 85,
            step_up_percent: 105,
            calm_s: 1.0,
            min_mbps: 20,
            max_mbps: 0,
            stale_frames: 3,
            key_gap_ms: 100.0,
        }
    }
}

/// A number of the section, as a form shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// The key in the file and in `vr.tuning.set`.
    pub key: &'static str,
    pub name: &'static str,
    pub does: &'static str,
    pub unit: &'static str,
    pub ends: [f32; 2],
    /// A whole number.
    pub whole: bool,
}

impl Pacing {
    pub const ROWS: [Row; 11] = [
        row("window", "On the way at once", "Frames sent before the headset says it has the first of them", "frames", [1.0, 6.0], true),
        row("link_limit_ms", "Link is late over", "A frame longer than this on the way counts against the link", "ms", [4.0, 200.0], false),
        row("decode_limit_ms", "Decoder is late over", "A frame longer than this in the headset's decoder counts against it", "ms", [4.0, 200.0], false),
        row("over_frames", "Late frames before a step", "This many in a row lower the rate. As many on time are needed to raise it", "frames", [1.0, 240.0], true),
        row("step_down_percent", "A step down leaves", "What is left of the rate after a step down", "%", [50.0, 99.0], true),
        row("step_up_percent", "A step up makes", "What the rate becomes after a step up", "%", [101.0, 150.0], true),
        row("calm_s", "Calm before a step up", "How long nothing is late before the rate goes up", "s", [0.1, 30.0], false),
        row("min_mbps", "Lowest rate", "The picture is never squeezed below this", "Mbit/s", [5.0, 400.0], true),
        row("max_mbps", "Highest rate", "The rate it starts at and climbs back to. 0 goes by VR Resolution", "Mbit/s", [0.0, 400.0], true),
        row("stale_frames", "Too old to send", "This many encoded frames waiting are dropped, and a fresh picture is made", "frames", [2.0, 12.0], true),
        row("key_gap_ms", "Between whole pictures", "The least time from one whole picture to the next. Each is many times the size of the others", "ms", [0.0, 2000.0], false),
    ];

    /// The value of a row, by its key.
    pub fn value(&self, key: &str) -> Option<f32> {
        Some(match key {
            "window" => self.window as f32,
            "link_limit_ms" => self.link_limit_ms,
            "decode_limit_ms" => self.decode_limit_ms,
            "over_frames" => self.over_frames as f32,
            "step_down_percent" => self.step_down_percent as f32,
            "step_up_percent" => self.step_up_percent as f32,
            "calm_s" => self.calm_s,
            "min_mbps" => self.min_mbps as f32,
            "max_mbps" => self.max_mbps as f32,
            "stale_frames" => self.stale_frames as f32,
            "key_gap_ms" => self.key_gap_ms,
            _ => return None,
        })
    }

    /// This with one row set, checked.
    pub fn with(mut self, key: &str, v: f32) -> Result<Self, String> {
        let whole = v.round().max(0.0) as u32;
        match key {
            "window" => self.window = whole,
            "link_limit_ms" => self.link_limit_ms = v,
            "decode_limit_ms" => self.decode_limit_ms = v,
            "over_frames" => self.over_frames = whole,
            "step_down_percent" => self.step_down_percent = whole,
            "step_up_percent" => self.step_up_percent = whole,
            "calm_s" => self.calm_s = v,
            "min_mbps" => self.min_mbps = whole,
            "max_mbps" => self.max_mbps = whole,
            "stale_frames" => self.stale_frames = whole,
            "key_gap_ms" => self.key_gap_ms = v,
            _ => return Err(format!("no pacing value {key:?}: {}", Self::ROWS.map(|r| r.key).join(", "))),
        }
        self.check()?;
        Ok(self)
    }

    pub fn check(&self) -> Result<(), String> {
        for r in Self::ROWS {
            let v = self.value(r.key).unwrap_or(f32::NAN);
            let [lo, hi] = r.ends;
            if !(v.is_finite() && (lo..=hi).contains(&v)) {
                return Err(format!("pacing.{} must be in {lo}..{hi}, not {v}", r.key));
            }
        }
        if self.max_mbps != 0 && self.max_mbps < self.min_mbps {
            return Err(format!("pacing.max_mbps {} is below min_mbps {}", self.max_mbps, self.min_mbps));
        }
        Ok(())
    }

    /// The rate a connection climbs back to; `by_resolution` is what the VR
    /// Resolution setting asks for.
    pub fn target_mbps(&self, by_resolution: u32) -> u32 {
        if self.max_mbps == 0 { by_resolution } else { self.max_mbps }
    }
}

const fn row(key: &'static str, name: &'static str, does: &'static str, unit: &'static str, ends: [f32; 2], whole: bool) -> Row {
    Row { key, name, does, unit, ends, whole }
}

/// No receipt for the oldest frame this long: the headset is gone.
pub const STALLED: Duration = Duration::from_secs(2);

/// The window and the rate controller of one connection. Every time is since
/// the connection began.
pub struct Pacer {
    by: Pacing,
    /// Seq, when sent, whether a key picture.
    outstanding: VecDeque<(u64, Duration, bool)>,
    pub mbps: u32,
    /// The configured rate the stream climbs back to.
    target: u32,
    // A receipt and a decode are told of apart and may be of different
    // frames. Neither clears the other's streak.
    link_over: u32,
    decode_over: u32,
    healthy_receipts: u32,
    /// The last time the rate moved or a frame was over a limit.
    calm_since: Duration,
}

impl Pacer {
    /// A connection that starts at `target` Mbit/s.
    pub fn new(by: Pacing, target: u32) -> Self {
        Self {
            by,
            outstanding: VecDeque::with_capacity(by.window as usize),
            mbps: target,
            target,
            link_over: 0,
            decode_over: 0,
            healthy_receipts: 0,
            calm_since: Duration::ZERO,
        }
    }

    pub fn pacing(&self) -> &Pacing {
        &self.by
    }

    /// Go by `by` from here on, and climb to `target`. The rate to hold at
    /// once, when the old one is above it.
    pub fn go_by(&mut self, by: Pacing, target: u32) -> Option<u32> {
        self.by = by;
        self.target = target;
        (self.mbps > target).then(|| {
            self.mbps = target;
            target
        })
    }

    pub fn room(&self) -> bool {
        self.outstanding.len() < self.by.window as usize
    }

    pub fn in_flight(&self) -> usize {
        self.outstanding.len()
    }

    pub fn sent(&mut self, seq: u64, now: Duration, key: bool) {
        self.outstanding.push_back((seq, now, key));
    }

    /// The headset has `seq`: it and every frame before it leave the window.
    /// When it was sent and whether it was a key; `None` for a seq not in the
    /// window.
    pub fn received(&mut self, seq: u64) -> Option<(Duration, bool)> {
        let at = self.outstanding.iter().position(|&(s, ..)| s == seq)?;
        let (_, sent, key) = self.outstanding[at];
        self.outstanding.drain(..=at);
        Some((sent, key))
    }

    pub fn stalled(&self, now: Duration) -> bool {
        self.outstanding.front().is_some_and(|&(_, sent, _)| now.saturating_sub(sent) >= STALLED)
    }

    /// One frame's measures: its time on the way (a key's burst is not the
    /// link's lateness, so `None` for keys) and the headset's decode time,
    /// when known. The new rate when this frame steps it down.
    pub fn observe(&mut self, link: Option<Duration>, decode: Option<Duration>, now: Duration) -> Option<u32> {
        let over = |time: Duration, limit_ms: f32| time > Duration::from_micros((limit_ms * 1000.0).round() as u64);
        let mut late = false;
        if let Some(time) = link {
            if over(time, self.by.link_limit_ms) {
                self.link_over = self.link_over.saturating_add(1);
                late = true;
            } else {
                self.link_over = 0;
                self.healthy_receipts = self.healthy_receipts.saturating_add(1);
            }
        }
        if let Some(time) = decode {
            if over(time, self.by.decode_limit_ms) {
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
        if self.link_over.max(self.decode_over) < self.by.over_frames || self.mbps <= self.by.min_mbps {
            return None;
        }
        // One step even if both are slow together.
        self.link_over = 0;
        self.decode_over = 0;
        self.mbps = (self.mbps * self.by.step_down_percent / 100).max(self.by.min_mbps);
        Some(self.mbps)
    }

    /// The next rate up after `calm_s` with no frame over a limit, to at most
    /// the configured rate.
    pub fn tick(&mut self, now: Duration) -> Option<u32> {
        if self.mbps >= self.target
            || self.healthy_receipts < self.by.over_frames
            || now.saturating_sub(self.calm_since) < Duration::from_secs_f32(self.by.calm_s)
        {
            return None;
        }
        self.calm_since = now;
        self.healthy_receipts = 0;
        self.mbps = (self.mbps * self.by.step_up_percent / 100).max(self.mbps + 1).min(self.target);
        Some(self.mbps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);
    const NOW: Duration = Duration::from_secs(60);
    const SLOW_LINK: Duration = Duration::from_micros(21_833);
    const SLOW_DECODE: Duration = Duration::from_millis(26);
    const CALM: Duration = Duration::from_secs(1);

    fn pacer(mbps: u32) -> Pacer {
        Pacer { calm_since: NOW, ..Pacer::new(Pacing::default(), mbps) }
    }

    #[test]
    fn the_defaults_pass_and_every_row_reads_and_writes_its_own_value() {
        let d = Pacing::default();
        assert_eq!(d.check(), Ok(()));
        for r in Pacing::ROWS {
            let to = r.ends[1];
            let set = Pacing { max_mbps: 400, ..d }.with(r.key, to).unwrap();
            assert_eq!(set.value(r.key), Some(to), "{}", r.key);
            assert!(d.with(r.key, r.ends[1] + 1.0).unwrap_err().contains(&format!("pacing.{}", r.key)));
        }
        assert!(d.with("windows", 2.0).unwrap_err().starts_with("no pacing value"));
        assert!(Pacing { min_mbps: 100, max_mbps: 50, ..d }.check().unwrap_err().contains("below min_mbps"));
        assert_eq!((d.target_mbps(96), Pacing { max_mbps: 200, ..d }.target_mbps(96)), (96, 200));
    }

    #[test]
    fn a_receipt_frees_its_frame_and_those_before_it() {
        let mut p = pacer(150);
        p.sent(3, NOW, true);
        p.sent(4, NOW + MS, false);
        assert!(!p.room());
        assert_eq!(p.received(9), None, "not in the window");
        assert_eq!(p.received(4), Some((NOW + MS, false)));
        assert!(p.room());
        assert_eq!(p.in_flight(), 0);
    }

    #[test]
    fn a_silent_headset_stalls_the_window() {
        let mut p = pacer(150);
        p.sent(1, NOW, false);
        assert!(!p.stalled(NOW + STALLED - MS));
        assert!(p.stalled(NOW + STALLED));
    }

    #[test]
    fn persistent_pressure_steps_down_and_calm_steps_back_up() {
        let mut p = pacer(150);
        let frames = Pacing::default().over_frames;
        for _ in 1..frames {
            assert_eq!(p.observe(Some(SLOW_LINK), None, NOW), None);
        }
        assert_eq!(p.observe(Some(SLOW_LINK), None, NOW), Some(127), "150 x 0.85");
        // A slow decode counts the same; an on-time frame resets the run.
        for _ in 1..frames {
            p.observe(None, Some(SLOW_DECODE), NOW);
        }
        assert_eq!(p.observe(Some(MS), Some(MS), NOW), None);
        assert_eq!(p.observe(None, Some(SLOW_DECODE), NOW), None, "the run started over");
        // Calm for a second: five percent back up, never past the target.
        assert_eq!(p.tick(NOW + CALM), None, "silence is not a healthy link");
        for _ in 0..frames {
            p.observe(Some(MS), None, NOW);
        }
        assert_eq!(p.tick(NOW + CALM - MS), None);
        assert_eq!(p.tick(NOW + CALM), Some(133));
        let mut at = NOW + CALM;
        for _ in 0..20 {
            for _ in 0..frames {
                p.observe(Some(MS), None, at);
            }
            at += CALM;
            p.tick(at);
        }
        assert_eq!(p.mbps, 150);
        assert_eq!(p.tick(at + CALM), None);
    }

    #[test]
    fn receipts_and_decoder_reports_between_each_other_keep_their_own_streaks() {
        for (link, decode) in [(MS * 25, MS * 10), (MS, MS * 30), (MS * 25, MS * 30)] {
            let mut p = pacer(150);
            for _ in 0..Pacing::default().over_frames {
                p.observe(Some(link), None, NOW);
                p.observe(None, None, NOW); // no measurement, e.g. a key receipt
                p.observe(None, Some(decode), NOW);
            }
            assert_eq!(p.mbps, 127);
        }
    }

    #[test]
    fn a_decoder_read_once_a_refresh_does_not_lower_the_picture() {
        let mut p = pacer(150);
        for _ in 0..72 {
            p.observe(Some(MS * 5), None, NOW);
            p.observe(None, Some(MS * 21), NOW);
        }
        assert_eq!(p.mbps, 150);
    }

    #[test]
    fn the_rate_stops_at_the_floor() {
        let mut p = pacer(20);
        for _ in 0..Pacing::default().over_frames * 2 {
            assert_eq!(p.observe(Some(Duration::from_secs(1)), None, NOW), None);
        }
        assert_eq!(p.mbps, 20);
    }

    #[test]
    fn a_change_while_it_runs_holds_from_the_next_frame() {
        let mut p = pacer(150);
        p.sent(1, NOW, false);
        assert!(p.room());
        assert_eq!(p.go_by(Pacing { window: 1, over_frames: 2, ..Pacing::default() }, 150), None);
        assert!(!p.room(), "one is on the way already");
        p.observe(Some(SLOW_LINK), None, NOW);
        assert_eq!(p.observe(Some(SLOW_LINK), None, NOW), Some(127));
        assert_eq!(p.go_by(Pacing::default(), 100), Some(100), "never above the new highest");
        assert_eq!(p.go_by(Pacing::default(), 150), None, "a higher one is climbed to");
        assert_eq!(p.mbps, 100);
    }
}
