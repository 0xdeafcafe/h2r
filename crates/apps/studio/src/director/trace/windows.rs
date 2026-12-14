//! Outcome windows (5, 15, 60 s) and reaction rows, closed by later `Obs`.

use super::{Moved, ReactionRow, Row, WindowRow};
use crate::director::obs::{Look, Obs};

const AFTER_S: [u16; 3] = [5, 15, 60];
/// Zone distance change, in world units, that counts as moving.
const MOVE_WU: f32 = 5.0;

struct Open {
    decision: u32,
    index: u8,
    spawn_zone: Option<u8>,
    start_t: u32,
    base_pace: f32,
    base_deaths: u32,
    base_lives: i32,
    base_live: i32,
    prev_vitals: f32,
    vitals_lost: f32,
    kills: u16,
    looked: Option<bool>,
    start_dist: Option<f32>,
    died_2s: bool,
    last_deaths: u32,
    stage: usize,
}

#[derive(Default)]
pub struct Windows {
    open: Vec<Open>,
}

impl Windows {
    /// Opens the windows of one applied action at `at`, the newest `Obs`.
    /// `spawn_zone` is the zone of a spawn; None for any other verb.
    pub fn open(&mut self, decision: u32, index: u8, spawn_zone: Option<u8>, at: &Obs) {
        self.open.push(Open {
            decision,
            index,
            spawn_zone,
            start_t: at.t,
            base_pace: at.pace.now,
            base_deaths: deaths(at),
            base_lives: i32::from(at.team.lives),
            base_live: i32::from(at.threat.live),
            prev_vitals: vitals(at),
            vitals_lost: 0.0,
            kills: 0,
            looked: spawn_zone.map(|_| false),
            start_dist: spawn_zone.and_then(|z| zone_wu(at, z)),
            died_2s: false,
            last_deaths: deaths(at),
            stage: 0,
        });
    }

    pub fn pending(&self) -> usize {
        self.open.len()
    }

    /// Feeds one `Obs`; returns the `Outcome` and `Reaction` rows it closes.
    pub fn observe(&mut self, obs: &Obs) -> Vec<Row> {
        let mut out = Vec::new();
        for w in &mut self.open {
            if obs.t <= w.start_t {
                continue;
            }
            let age = obs.t - w.start_t;
            let v = vitals(obs);
            w.vitals_lost += (w.prev_vitals - v).max(0.0);
            w.prev_vitals = v;
            w.kills += obs.events.iter().filter(|e| e.starts_with("kill")).count() as u16;
            let d = deaths(obs);
            if d > w.last_deaths && age <= 2 {
                w.died_2s = true;
            }
            w.last_deaths = d;
            if let (Some(z), true) = (w.spawn_zone, age <= 3) {
                let p = obs.players.first();
                if p.is_some_and(|p| p.look_zone == Some(z) || p.look_at == Look::Enemy) {
                    w.looked = Some(true);
                }
            }
            while w.stage < AFTER_S.len() && age >= u32::from(AFTER_S[w.stage]) {
                out.push(Row::Outcome(WindowRow {
                    decision: w.decision,
                    index: w.index,
                    after_s: AFTER_S[w.stage],
                    pace: obs.pace.now,
                    pace_delta: obs.pace.now - w.base_pace,
                    vitals_lost: w.vitals_lost,
                    deaths: (d - w.base_deaths).min(255) as u8,
                    kills: w.kills,
                    lives_delta: (i32::from(obs.team.lives) - w.base_lives) as i16,
                    live_delta: (i32::from(obs.threat.live) - w.base_live) as i16,
                }));
                if w.stage == 0 {
                    let moved = w.spawn_zone.and_then(|z| {
                        let (a, b) = (w.start_dist?, zone_wu(obs, z)?);
                        Some(if b - a > MOVE_WU {
                            Moved::Away
                        } else if a - b > MOVE_WU {
                            Moved::Toward
                        } else {
                            Moved::Stayed
                        })
                    });
                    out.push(Row::Reaction(ReactionRow {
                        decision: w.decision,
                        index: w.index,
                        looked_3s: w.looked,
                        moved,
                        died_2s: w.died_2s,
                        idle_5s: obs.players.first().is_some_and(|p| p.idle >= 5),
                    }));
                }
                w.stage += 1;
            }
        }
        self.open.retain(|w| w.stage < AFTER_S.len());
        out
    }
}

/// Deaths summed over the players.
pub(super) fn deaths(obs: &Obs) -> u32 {
    obs.players.iter().map(|p| u32::from(p.deaths)).sum()
}

fn vitals(obs: &Obs) -> f32 {
    obs.players
        .iter()
        .map(|p| p.hp.unwrap_or(0.0) + p.shield.unwrap_or(0.0))
        .sum()
}

fn zone_wu(obs: &Obs, zone: u8) -> Option<f32> {
    obs.zones.iter().find(|z| z.id == zone).map(|z| z.player_wu)
}
