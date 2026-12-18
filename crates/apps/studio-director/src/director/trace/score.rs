//! `score::of`: the run's score from its rows.

use super::windows::deaths;
use super::{Row, Score};
use crate::director::gate::VerdictKind;
use crate::director::obs::{Obs, Phase};

/// Scores `rows`. Any `Score` rows in them are ignored; `rating` is None.
pub fn of(rows: &[Row]) -> Score {
    let mut s = Score {
        v: 1,
        seconds: 0,
        flow: 0.0,
        close_calls: 0,
        deaths: 0,
        cheap_deaths: 0,
        idle_s: 0,
        zones_visited: 0.0,
        stale: 0,
        refused: 0,
        fallbacks: 0,
        engine_errors: 0,
        turns: 0,
        skipped: 0,
        rating: None,
        total: 0.0,
    };
    let (mut fighting, mut in_flow) = (0u32, 0u32);
    let mut prev: Option<&Obs> = None;
    let mut last_obs_t = 0;
    let mut in_close = false;
    let mut close_times: Vec<u32> = Vec::new();
    let mut deaths_t: Vec<u32> = Vec::new();
    let mut apply_ts: Vec<u32> = Vec::new();
    let mut obs_all: Vec<&Obs> = Vec::new();
    for row in rows {
        match row {
            Row::Obs(o) => {
                s.seconds = s.seconds.max(o.t);
                last_obs_t = o.t;
                if o.phase == Phase::Fighting {
                    fighting += 1;
                    if (o.pace.now - o.pace.target).abs() <= 0.15 {
                        in_flow += 1;
                    }
                }
                let p = o.players.first();
                let close = p.is_some_and(|p| {
                    p.alive && p.shield == Some(0.0) && p.hp.is_some_and(|h| h < 0.5)
                });
                if close && !in_close {
                    close_times.push(o.t);
                }
                in_close = close;
                let idle = p.map_or(0, |p| p.idle);
                let before = prev.and_then(|q| q.players.first()).map_or(0, |p| p.idle);
                s.idle_s += if idle >= before { idle - before } else { idle };
                if let Some(q) = prev {
                    if deaths(o) > deaths(q) {
                        for _ in 0..deaths(o) - deaths(q) {
                            deaths_t.push(o.t);
                        }
                    }
                }
                s.deaths = s.deaths.max(deaths(o).min(255) as u8);
                if !o.zones.is_empty() {
                    s.zones_visited =
                        o.zones.iter().filter(|z| z.visited).count() as f32 / o.zones.len() as f32;
                }
                prev = Some(o);
                obs_all.push(o);
            }
            Row::Turn(_) => s.turns += 1,
            Row::Gate(g) => {
                for v in &g.verdicts {
                    match v.kind {
                        VerdictKind::Stale => s.stale += 1,
                        VerdictKind::Refused => s.refused += 1,
                        _ => {}
                    }
                }
            }
            Row::Apply(a) => {
                if a.applied.engine_error.is_some() {
                    s.engine_errors += 1;
                }
                apply_ts.push(last_obs_t);
            }
            Row::Fallback(f) if f.why == "skipped" => s.skipped += 1,
            Row::Fallback(_) => s.fallbacks += 1,
            _ => {}
        }
    }
    if fighting > 0 {
        s.flow = in_flow as f32 / fighting as f32;
    }
    // A close call counts when the player is alive 10 s later.
    s.close_calls = close_times
        .iter()
        .filter(|&&t| {
            obs_all
                .iter()
                .find(|o| o.t >= t + 10)
                .is_some_and(|o| o.players.first().is_some_and(|p| p.alive))
        })
        .count() as u16;
    // One cheap death per death within 2 s after an applied action.
    s.cheap_deaths = deaths_t
        .iter()
        .filter(|&&d| apply_ts.iter().any(|&a| d >= a && d - a <= 2))
        .count()
        .min(255) as u8;
    s.total = if s.cheap_deaths > 0 {
        0.0
    } else {
        0.5 * s.flow
            + 0.3 * f32::from(s.close_calls.min(6)) / 6.0
            + 0.2 * (1.0 - s.idle_s.min(120) as f32 / 120.0)
    };
    s
}
