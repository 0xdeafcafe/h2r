//! The pace: one step a second for each living player, pure.
//!
//! `s = s * decay + vitals * lost + no_shield (shield 0) + near * min(near,
//! near_cap) + death (on the second of a death)`, kept in 0..1. `pace.now`
//! is the mean of `s` over the players; a dead player counts as 1.0 for 3 s.

use std::collections::{BTreeMap, VecDeque};

use super::PaceTuning;

/// Seconds a dead player counts as 1.0.
const DEAD_COUNTS_S: u8 = 3;

/// One player's second.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerIn {
    pub id: u8,
    pub alive: bool,
    /// Alive last second, not now.
    pub died_now: bool,
    /// Full bars lost this second; `None` when vitals are a gap.
    pub lost: Option<f32>,
    /// The shield reads 0.
    pub shield_zero: bool,
    /// Actors within the near radius.
    pub near: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub now: f32,
    pub avg_30s: f32,
    pub avg_120s: f32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Track {
    s: f32,
    dead_s: u8,
}

#[derive(Clone, Debug)]
pub struct PaceTracker {
    tuning: PaceTuning,
    players: BTreeMap<u8, Track>,
    h30: VecDeque<f32>,
    h120: VecDeque<f32>,
}

impl PaceTracker {
    pub fn new(tuning: PaceTuning) -> PaceTracker {
        PaceTracker {
            tuning,
            players: BTreeMap::new(),
            h30: VecDeque::new(),
            h120: VecDeque::new(),
        }
    }

    pub fn tuning(&self) -> &PaceTuning {
        &self.tuning
    }

    /// One second.
    pub fn step(&mut self, players: &[PlayerIn]) -> Reading {
        let t = self.tuning.clone();
        let mut sum = 0.0f32;
        let mut n = 0u32;
        for p in players {
            let tr = self.players.entry(p.id).or_default();
            if p.alive || p.died_now {
                let near = p.near.min(u16::from(t.near_cap));
                let mut s = tr.s * t.decay
                    + t.vitals * p.lost.unwrap_or(0.0).max(0.0)
                    + t.near * f32::from(near);
                if p.shield_zero {
                    s += t.no_shield;
                }
                if p.died_now {
                    s += t.death;
                }
                tr.s = s.clamp(0.0, 1.0);
            }
            if p.died_now {
                tr.dead_s = DEAD_COUNTS_S;
            }
            let value = if tr.dead_s > 0 {
                tr.dead_s -= 1;
                Some(1.0)
            } else if p.alive {
                Some(tr.s)
            } else {
                tr.s = 0.0;
                None
            };
            if let Some(v) = value {
                sum += v;
                n += 1;
            }
        }
        let now = if n == 0 {
            0.0
        } else {
            (sum / n as f32).clamp(0.0, 1.0)
        };
        push(&mut self.h30, 30, now);
        push(&mut self.h120, 120, now);
        Reading {
            now,
            avg_30s: mean(&self.h30),
            avg_120s: mean(&self.h120),
        }
    }
}

fn push(h: &mut VecDeque<f32>, cap: usize, v: f32) {
    if h.len() == cap {
        h.pop_front();
    }
    h.push_back(v);
}

fn mean(h: &VecDeque<f32>) -> f32 {
    if h.is_empty() {
        0.0
    } else {
        h.iter().sum::<f32>() / h.len() as f32
    }
}
