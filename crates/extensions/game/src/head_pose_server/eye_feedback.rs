use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::head_eyes::DEFAULT_IMMERSIVE_MBPS;

const MIN_MBPS: u32 = 20;
const MAX_MBPS: u32 = 100;
const WINDOW: usize = 3;
const LATE: Duration = Duration::from_millis(180);
const STALLED: Duration = Duration::from_secs(2);
const RAISE_AFTER: Duration = Duration::from_secs(8);
const RECEIPT_GAP: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub(super) struct Ack {
    pub ticket: u64,
    pub seq: u64,
}

/// One receive window. Count the units this connection actually wrote;
/// ring sequence numbers can skip when the encoder has to catch up.
pub(super) struct Window {
    outstanding: VecDeque<(u64, Instant)>,
    last_written: u64,
    last_acked: u64,
    last_receipt: Option<Instant>,
    healthy_since: Option<Instant>,
    pub mbps: u32,
}

impl Window {
    pub fn new() -> Self {
        Self {
            outstanding: VecDeque::with_capacity(WINDOW),
            last_written: 0,
            last_acked: 0,
            last_receipt: None,
            healthy_since: None,
            mbps: DEFAULT_IMMERSIVE_MBPS,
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

    pub fn ack(&mut self, seq: u64, now: Instant) {
        if seq <= self.last_acked || seq > self.last_written {
            return;
        }
        let Some(at) = self.outstanding.iter().position(|&(written, _)| written == seq) else {
            return;
        };
        let late = now.duration_since(self.outstanding[0].1) >= LATE;
        let interrupted = self.last_receipt.replace(now)
            .is_none_or(|last| now.duration_since(last) > RECEIPT_GAP);
        self.outstanding.drain(..=at);
        self.last_acked = seq;
        if late {
            self.healthy_since = None;
        } else if interrupted {
            self.healthy_since = Some(now);
        } else {
            self.healthy_since.get_or_insert(now);
        }
    }

    pub fn stalled(&self, now: Instant) -> bool {
        self.outstanding
            .front()
            .is_some_and(|&(_, sent)| now.duration_since(sent) >= STALLED)
    }

    pub fn rate_change(&mut self, now: Instant) -> Option<u32> {
        if !self.room() && now.duration_since(self.outstanding[0].1) >= LATE {
            self.healthy_since = None;
            return Some((self.mbps * 3 / 4).max(MIN_MBPS));
        }
        if self.mbps < MAX_MBPS
            && self.healthy_since.is_some_and(|since| now.duration_since(since) >= RAISE_AFTER)
            && self.last_receipt.is_some_and(|at| now.duration_since(at) <= RECEIPT_GAP)
        {
            return Some((self.mbps + 5).min(MAX_MBPS));
        }
        None
    }

    pub fn restarted(&mut self, mbps: u32) {
        debug_assert!(self.idle());
        self.mbps = mbps;
        self.healthy_since = None;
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
        window.ack(7, now);
        window.ack(4, now);
        assert!(!window.room());
        window.ack(5, now);
        assert_eq!(window.outstanding.iter().map(|unit| unit.0).collect::<Vec<_>>(), [6]);
        window.ack(3, now);
        assert!(!window.idle());
        window.ack(6, now);
        assert!(window.idle());
    }

    #[test]
    fn a_full_late_window_cuts_rate_and_an_unresponsive_one_times_out() {
        let now = Instant::now();
        let mut window = Window::new();
        for seq in 1..=3 {
            window.sent(seq, now);
        }
        assert_eq!(window.rate_change(now + LATE - Duration::from_millis(1)), None);
        assert_eq!(window.rate_change(now + LATE), Some(45));
        assert!(window.stalled(now + STALLED));
        window.ack(3, now + LATE);
        window.restarted(45);
        assert!(window.idle());
        assert_eq!(window.rate_change(now + RAISE_AFTER), None);
    }

    #[test]
    fn timely_receipts_raise_rate_slowly() {
        let now = Instant::now();
        let mut window = Window::new();
        for i in 0..=8 {
            let time = now + Duration::from_secs(i);
            window.sent(i + 1, time);
            window.ack(i + 1, time);
        }
        assert_eq!(window.rate_change(now + RAISE_AFTER), Some(65));
        window.restarted(65);
        assert_eq!(window.rate_change(now + RAISE_AFTER), None);
    }
}
