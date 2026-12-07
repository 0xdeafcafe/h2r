use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::head_eyes::default_mbps;

const MIN_MBPS: u32 = 20;
const WINDOW: usize = 3;
const LATE: Duration = Duration::from_millis(180);
const STALLED: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
pub struct Ack {
    pub ticket: u64,
    pub seq: u64,
    /// Milliseconds the headset's decoder took for unit `seq`, and from
    /// its arrival to its display, when the app reports them
    /// (`vr.stream.status` `stream.timing.client`).
    #[serde(default)]
    pub decode_ms: Option<f32>,
    #[serde(default)]
    pub display_ms: Option<f32>,
    /// What the app says about its own frames when it reports them: the
    /// rate it decodes at, the display's refresh, and the frames it
    /// showed and dropped so far (`vr.stream.status` `perf.transport`).
    #[serde(default)]
    pub fps: Option<f32>,
    #[serde(default)]
    pub display_hz: Option<f32>,
    #[serde(default)]
    pub displayed: Option<u64>,
    #[serde(default)]
    pub dropped: Option<u64>,
}

/// One receive window. Count the units this connection actually wrote;
/// ring sequence numbers can skip when the encoder has to catch up.
pub struct Window {
    outstanding: VecDeque<(u64, Instant)>,
    last_written: u64,
    pub mbps: u32,
}

impl Window {
    pub fn new() -> Self {
        Self {
            outstanding: VecDeque::with_capacity(WINDOW),
            last_written: 0,
            mbps: default_mbps(),
        }
    }

    pub fn room(&self) -> bool {
        self.outstanding.len() < WINDOW
    }

    pub fn idle(&self) -> bool {
        self.outstanding.is_empty()
    }

    pub fn sent(&mut self, seq: u64, now: Instant) {
        debug_assert!(self.room() && seq > self.last_written);
        self.last_written = seq;
        self.outstanding.push_back((seq, now));
    }

    pub fn ack(&mut self, seq: u64) {
        let Some(at) = self.outstanding.iter().position(|&(written, _)| written == seq) else {
            return;
        };
        self.outstanding.drain(..=at);
    }

    /// [`Self::ack`], and how long the acknowledged unit was outstanding
    /// (`None` when `seq` is not one of the window's).
    pub fn ack_at(&mut self, seq: u64, now: Instant) -> Option<Duration> {
        let sent = self.outstanding.iter().find(|&&(written, _)| written == seq).map(|&(_, at)| at);
        self.ack(seq);
        sent.map(|at| now.saturating_duration_since(at))
    }

    pub fn stalled(&self, now: Instant) -> bool {
        self.outstanding
            .front()
            .is_some_and(|&(_, sent)| now.duration_since(sent) >= STALLED)
    }

    pub fn rate_after_lag(&self, now: Instant) -> Option<u32> {
        // Changing ffmpeg's bitrate requires a fresh encoder. At the floor,
        // wait for room instead of restarting at the same rate.
        (self.mbps > MIN_MBPS && !self.room() && now.duration_since(self.outstanding[0].1) >= LATE)
            .then_some((self.mbps * 3 / 4).max(MIN_MBPS))
    }

    pub fn restarted(&mut self, mbps: u32) {
        debug_assert!(self.idle());
        self.mbps = mbps;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_valid_cumulative_ack_frees_only_the_units_through_it() {
        let now = Instant::now();
        let mut window = Window::new();
        for seq in [3, 5, 6] {
            window.sent(seq, now);
        }
        assert!(!window.room());
        window.ack(7);
        window.ack(4);
        assert!(!window.room());
        window.ack(5);
        assert_eq!(window.outstanding.iter().map(|unit| unit.0).collect::<Vec<_>>(), [6]);
        window.ack(3);
        assert!(!window.idle());
        window.ack(6);
        assert!(window.idle());
    }

    #[test]
    fn an_ack_reports_how_long_its_unit_was_out() {
        let now = Instant::now();
        let mut window = Window::new();
        window.sent(1, now);
        window.sent(2, now + Duration::from_millis(5));
        let at = now + Duration::from_millis(30);
        assert_eq!(window.ack_at(2, at), Some(Duration::from_millis(25)));
        assert!(window.idle());
        assert_eq!(window.ack_at(2, at), None);
    }

    #[test]
    fn a_full_late_window_cuts_rate_and_an_unresponsive_one_times_out() {
        let now = Instant::now();
        let mut window = Window::new();
        for seq in 1..=3 {
            window.sent(seq, now);
        }
        assert_eq!(window.rate_after_lag(now + LATE - Duration::from_millis(1)), None);
        // A late full window cuts the rate by a quarter (150 to 112).
        assert_eq!(window.rate_after_lag(now + LATE), Some(112));
        assert!(window.stalled(now + STALLED));
        window.ack(3);
        window.restarted(112);
        assert!(window.idle());
        assert_eq!(window.rate_after_lag(now + STALLED), None);
    }

    #[test]
    fn a_healthy_stream_keeps_its_bitrate() {
        let now = Instant::now();
        let mut window = Window::new();
        for i in 0..=30 {
            let time = now + Duration::from_secs(i);
            window.sent(i + 1, time);
            window.ack(i + 1);
            assert_eq!(window.rate_after_lag(time), None);
        }
        assert_eq!(window.mbps, default_mbps());
    }

    #[test]
    fn a_late_window_at_the_minimum_does_not_restart_the_encoder() {
        let now = Instant::now();
        let mut window = Window::new();
        window.restarted(MIN_MBPS);
        for seq in 1..=WINDOW as u64 {
            window.sent(seq, now);
        }
        assert_eq!(window.rate_after_lag(now + LATE), None);
        assert!(!window.room());
        assert!(window.stalled(now + STALLED));
        window.ack(WINDOW as u64);
        assert!(window.room());
    }
}
