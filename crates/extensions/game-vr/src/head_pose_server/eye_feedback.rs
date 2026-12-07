use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::head_eyes::default_mbps;

const MIN_MBPS: u32 = 20;
const WINDOW: usize = 3;
const LATE: Duration = Duration::from_millis(180);
const STALLED: Duration = Duration::from_secs(2);
/// A key unit is a 1 to 2 MB burst: its own send time is not the link's
/// lateness, so a window led by one is late only past `LATE` plus this.
const KEY_GRACE: Duration = Duration::from_millis(300);
/// On-time acks in a row, over this long, earn a step back up toward the
/// configured rate.
const RECOVER: Duration = Duration::from_secs(3);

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
    /// Sequence, when written, and whether the unit is a key picture.
    outstanding: VecDeque<(u64, Instant, bool)>,
    last_written: u64,
    pub mbps: u32,
    /// The configured rate the stream climbs back to.
    target: u32,
    /// When the current run of on-time acks began; any late ack ends it.
    calm_since: Option<Instant>,
}

impl Window {
    pub fn new() -> Self {
        Self {
            outstanding: VecDeque::with_capacity(WINDOW),
            last_written: 0,
            mbps: default_mbps(),
            target: default_mbps(),
            calm_since: None,
        }
    }

    pub fn room(&self) -> bool {
        self.outstanding.len() < WINDOW
    }

    pub fn idle(&self) -> bool {
        self.outstanding.is_empty()
    }

    pub fn sent(&mut self, seq: u64, now: Instant, key: bool) {
        debug_assert!(self.room() && seq > self.last_written);
        self.last_written = seq;
        self.outstanding.push_back((seq, now, key));
    }

    pub fn ack(&mut self, seq: u64) {
        let Some(at) = self.outstanding.iter().position(|&(written, ..)| written == seq) else {
            return;
        };
        self.outstanding.drain(..=at);
    }

    /// [`Self::ack`], and how long the acknowledged unit was outstanding
    /// (`None` when `seq` is not one of the window's).
    pub fn ack_at(&mut self, seq: u64, now: Instant) -> Option<Duration> {
        let sent = self.outstanding.iter().find(|&&(written, ..)| written == seq).map(|&(_, at, key)| (at, key));
        self.ack(seq);
        let (at, key) = sent?;
        let rtt = now.saturating_duration_since(at);
        // A key unit's round trip says nothing about the link either way.
        if !key {
            if rtt >= LATE {
                self.calm_since = None;
            } else {
                self.calm_since.get_or_insert(now);
            }
        }
        Some(rtt)
    }

    pub fn stalled(&self, now: Instant) -> bool {
        self.outstanding
            .front()
            .is_some_and(|&(_, sent, _)| now.duration_since(sent) >= STALLED)
    }

    pub fn rate_after_lag(&self, now: Instant) -> Option<u32> {
        // Changing ffmpeg's bitrate requires a fresh encoder. At the floor,
        // wait for room instead of restarting at the same rate.
        if self.mbps <= MIN_MBPS || self.room() {
            return None;
        }
        let &(_, sent, key) = self.outstanding.front()?;
        let late = if key { LATE + KEY_GRACE } else { LATE };
        (now.duration_since(sent) >= late).then_some((self.mbps * 3 / 4).max(MIN_MBPS))
    }

    /// The next rate up once acks have come on time for [`RECOVER`] and the
    /// stream is under its configured rate: a quarter more, to at most it.
    pub fn rate_after_calm(&self, now: Instant) -> Option<u32> {
        let since = self.calm_since?;
        (self.mbps < self.target && now.saturating_duration_since(since) >= RECOVER)
            .then(|| (self.mbps * 5 / 4).max(self.mbps + 1).min(self.target))
    }

    pub fn restarted(&mut self, mbps: u32) {
        debug_assert!(self.idle());
        self.mbps = mbps;
        self.calm_since = None;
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
            window.sent(seq, now, false);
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
        window.sent(1, now, false);
        window.sent(2, now + Duration::from_millis(5), false);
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
            window.sent(seq, now, false);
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
    fn a_key_units_own_send_time_is_not_lateness() {
        let now = Instant::now();
        let mut window = Window::new();
        window.sent(1, now, true);
        window.sent(2, now, false);
        window.sent(3, now, false);
        assert_eq!(window.rate_after_lag(now + LATE), None);
        assert_eq!(window.rate_after_lag(now + LATE + KEY_GRACE - Duration::from_millis(1)), None);
        assert_eq!(window.rate_after_lag(now + LATE + KEY_GRACE), Some(112));
    }

    #[test]
    fn a_calm_run_steps_the_rate_back_up_to_the_configured_one() {
        let now = Instant::now();
        let mut window = Window::new();
        let target = window.mbps;
        window.restarted(target * 3 / 4);
        let mut seq = 0;
        let mut at = now;
        // Acks come in 20 ms after their write, every 100 ms.
        let mut tick = |window: &mut Window, at: &mut Instant| {
            seq += 1;
            window.sent(seq, *at, false);
            *at += Duration::from_millis(20);
            window.ack_at(seq, *at);
            *at += Duration::from_millis(80);
        };
        while at < now + RECOVER - Duration::from_millis(200) {
            tick(&mut window, &mut at);
            assert_eq!(window.rate_after_calm(at), None);
        }
        while window.rate_after_calm(at).is_none() {
            tick(&mut window, &mut at);
        }
        let up = window.rate_after_calm(at).unwrap();
        assert!(up > window.mbps && up <= target);
        window.restarted(up);
        assert_eq!(window.rate_after_calm(at), None, "a restart begins a new run");
        // Steps keep coming until the configured rate, then stop.
        for _ in 0..8 {
            let begin = at;
            while at < begin + RECOVER + Duration::from_millis(200) {
                tick(&mut window, &mut at);
            }
            if let Some(next) = window.rate_after_calm(at) {
                window.restarted(next);
            }
        }
        assert_eq!(window.mbps, target);
        for _ in 0..40 {
            tick(&mut window, &mut at);
        }
        assert_eq!(window.rate_after_calm(at), None);
    }

    #[test]
    fn a_late_ack_ends_the_calm_run_and_a_key_unit_neither_starts_nor_ends_it() {
        let now = Instant::now();
        let mut window = Window::new();
        window.restarted(60);
        window.sent(1, now, false);
        window.ack_at(1, now + Duration::from_millis(10));
        let later = now + RECOVER + Duration::from_secs(1);
        assert!(window.rate_after_calm(later).is_some());
        window.sent(2, later, false);
        window.ack_at(2, later + LATE);
        assert_eq!(window.rate_after_calm(later + LATE + RECOVER), None);
        window.sent(3, later + LATE, true);
        window.ack_at(3, later + LATE + Duration::from_millis(500));
        assert_eq!(window.rate_after_calm(later + Duration::from_secs(60)), None, "a key unit does not start a run");
    }

    #[test]
    fn a_healthy_stream_keeps_its_bitrate() {
        let now = Instant::now();
        let mut window = Window::new();
        for i in 0..=30 {
            let time = now + Duration::from_secs(i);
            window.sent(i + 1, time, false);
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
            window.sent(seq, now, false);
        }
        assert_eq!(window.rate_after_lag(now + LATE), None);
        assert!(!window.room());
        assert!(window.stalled(now + STALLED));
        window.ack(WINDOW as u64);
        assert!(window.room());
    }
}
