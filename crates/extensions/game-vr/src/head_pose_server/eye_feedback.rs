//! The eye wire's pacing on the game's clock: [`vr_tuning::pacing::Pacer`]
//! keeps the window and the rate, and this hands it the times and the tuning
//! in force (docs/extensions/game/vr-head-look.md, "The eye wire").

use std::time::Duration;

use timeline::host_clock::Instant;
use vr_tuning::{Pacing, pacing};

use crate::head_eyes::{default_mbps, rate_by_resolution};

/// The window and the rate controller for one connection.
pub struct Pacer {
    began: Instant,
    inner: pacing::Pacer,
}

impl Pacer {
    pub fn new(now: Instant) -> Self {
        Self { began: now, inner: pacing::Pacer::new(vr_tuning::get().pacing, default_mbps()) }
    }

    fn at(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.began)
    }

    /// The numbers it goes by.
    pub fn pacing(&self) -> &Pacing {
        self.inner.pacing()
    }

    /// Takes the tuning in force up when it is not the one it goes by. The
    /// rate to hold at once, when the highest one came down.
    pub fn follow(&mut self) -> Option<u32> {
        let by = vr_tuning::get().pacing;
        if by == *self.inner.pacing() {
            return None;
        }
        self.inner.go_by(by, by.target_mbps(rate_by_resolution()))
    }

    pub fn mbps(&self) -> u32 {
        self.inner.mbps
    }

    pub fn room(&self) -> bool {
        self.inner.room()
    }

    pub fn in_flight(&self) -> usize {
        self.inner.in_flight()
    }

    pub fn sent(&mut self, seq: u64, now: Instant, key: bool) {
        self.inner.sent(seq, self.at(now), key);
    }

    /// The headset has `seq`: when it was sent and whether it was a key.
    pub fn received(&mut self, seq: u64) -> Option<(Instant, bool)> {
        self.inner.received(seq).map(|(sent, key)| (self.began + sent, key))
    }

    pub fn stalled(&self, now: Instant) -> bool {
        self.inner.stalled(self.at(now))
    }

    pub fn observe(&mut self, one_way: Option<Duration>, decode: Option<Duration>, now: Instant) -> Option<u32> {
        self.inner.observe(one_way, decode, self.at(now))
    }

    pub fn tick(&mut self, now: Instant) -> Option<u32> {
        self.inner.tick(self.at(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_comes_back_with_the_time_it_was_sent_at() {
        let now = Instant::now();
        let mut p = Pacer::new(now);
        let later = now + Duration::from_millis(7);
        p.sent(3, now, true);
        p.sent(4, later, false);
        assert!(!p.room());
        assert_eq!(p.received(4), Some((later, false)));
        p.sent(5, later, false);
        assert!(p.stalled(later + pacing::STALLED));
        assert_eq!(p.in_flight(), 1);
    }
}
