//! What one match came to, out of the report it left
//! (docs/apps/studio/playtest.md, "What a match leaves"): its end, its
//! scores, its players and the digest of its state. Where they went and who
//! killed whom is the match's trace ([`sim_bench::spatial`]).

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};
use sim_bench::metrics::{KillKind, MatchResult, Winner};
use sim_bench::spatial::{Event, Trace, dist};

use super::JobId;

/// A longer step between two samples than a player can walk is a new life
/// or a teleport, world units.
const STEP: f32 = 4.0;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Player {
    pub index: u8,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub team: Option<i32>,
    #[serde(default)]
    pub score: i32,
    #[serde(default)]
    pub kills: i32,
    #[serde(default)]
    pub deaths: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
struct Wall {
    #[serde(default)]
    speedup: f64,
    #[serde(default)]
    footprint_mib: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Digest {
    digest: String,
}

/// The lines of a report that are read here. The rest is left in the file.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Outcome {
    pub result: MatchResult,
    #[serde(default)]
    pub ticks: u64,
    #[serde(default)]
    pub game_seconds: f64,
    #[serde(default)]
    pub players: Vec<Player>,
    #[serde(default)]
    wall: Wall,
    #[serde(default)]
    state_digest_v1: Option<Digest>,
}

impl Outcome {
    pub fn read(report: &Value) -> Result<Outcome, String> {
        Outcome::deserialize(report).map_err(|e| format!("the match's report: {e}"))
    }

    /// Game seconds to a second on the clock, while the match itself played.
    pub fn speed(&self) -> Option<f64> {
        (self.wall.speedup > 0.0).then_some(self.wall.speedup)
    }

    /// The memory its process held at the end, in bytes, where the system
    /// says.
    pub fn footprint(&self) -> Option<u64> {
        self.wall.footprint_mib.map(|m| m << 20)
    }

    /// One digest over every tick's state: two matches with one digest went
    /// the same way.
    pub fn digest(&self) -> Option<&str> {
        self.state_digest_v1.as_ref().map(|d| d.digest.as_str())
    }

    /// The scores in a line: the teams', else the best two players'.
    pub fn score(&self) -> String {
        let mut all: Vec<i64> = if self.result.teams.is_empty() {
            self.players.iter().map(|p| i64::from(p.score)).collect()
        } else {
            self.result.teams.iter().map(|t| t.score).collect()
        };
        all.sort_unstable_by(|a, b| b.cmp(a));
        all.truncate(2);
        all.iter().map(i64::to_string).collect::<Vec<_>>().join(" to ")
    }

    fn winner(&self) -> Value {
        match &self.result.winner {
            Some(Winner::Player(p)) => json!({"player": p}),
            Some(Winner::Team(t)) => json!({"team": t}),
            None => Value::Null,
        }
    }
}

/// How far everybody walked, world units: nothing in a match where nobody
/// could move.
pub fn walked(trace: &Trace) -> f32 {
    let mut last = BTreeMap::new();
    let mut far = 0.0;
    for e in &trace.events {
        if let Event::Sample { player, at, .. } = e
            && let Some(was) = last.insert(*player, at.pos)
        {
            far += Some(dist(was, at.pos)).filter(|d| *d < STEP).unwrap_or(0.0);
        }
    }
    far
}

/// A match in short.
pub fn short(job: &JobId, trace: &Trace, outcome: Option<&Outcome>) -> Value {
    let kills = trace.count(|e| matches!(e, Event::Kill { .. }));
    json!({
        "match": job.id(),
        "game_type": job.game_type,
        "seed": job.seed,
        "swapped": job.swapped,
        "seconds": trace.header.seconds(),
        "ticks": trace.header.end_tick.saturating_sub(trace.header.start_tick),
        "deaths": kills,
        "walked": walked(trace),
        "end": outcome.map(|o| o.result.end.name()),
        "winner": outcome.map(Outcome::winner),
        "teams": outcome.map(|o| json!(o.result.teams)),
        "speed": outcome.and_then(Outcome::speed),
        "digest": outcome.and_then(Outcome::digest),
    })
}

/// A match whole: who played, and each death with its place, in the order
/// they came. A death's `at` is what `playtest.watch` takes.
pub fn whole(job: &JobId, trace: &Trace, outcome: Option<&Outcome>) -> Value {
    let mut out = short(job, trace, outcome);
    out["players"] = outcome.map_or(Value::Null, |o| {
        o.players
            .iter()
            .map(|p| json!({"player": p.index, "name": p.name, "team": p.team, "score": p.score, "kills": p.kills, "deaths": p.deaths}))
            .collect()
    });
    let start = trace.header.start_tick;
    let kind = |k: KillKind| match k {
        KillKind::Kill => "kill",
        KillKind::Suicide => "suicide",
        KillKind::Betrayal => "betrayal",
        KillKind::World => "world",
    };
    out["events"] = trace
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Kill { tick, killer, victim, kind: how } => Some(json!({
                "at": tick.saturating_sub(start) as f32 / sim_bench::spatial::TICK_RATE,
                "tick": tick,
                "kind": kind(*how),
                "killer": killer.map(|k| k.player),
                "victim": victim.player,
                "place": victim.at.map(|p| p.pos),
                "from": killer.and_then(|k| k.at).map(|p| p.pos),
            })),
            _ => None,
        })
        .collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::playtest::fake;

    #[test]
    fn a_report_says_who_won_how_fast_and_which_way_it_went() {
        let o = Outcome::read(&fake::report()).unwrap();
        assert_eq!((o.score(), o.digest()), ("25 to 18".into(), Some("00ff00ff00ff00ff")));
        assert_eq!((o.speed(), o.footprint()), (Some(15.0), Some(900 << 20)));
        assert!(Outcome::read(&json!({"ticks": 3})).is_err(), "a report with no result");
    }

    /// What a report lacks is null, never a number.
    #[test]
    fn a_match_with_no_report_still_has_its_trace() {
        let job = JobId { game_type: "slayer".into(), seed: 3, swapped: true };
        let trace = fake::trace(&job, 2, false);
        let v = whole(&job, &trace, None);
        assert_eq!((&v["match"], &v["deaths"], &v["seconds"]), (&json!("slayer-s3-swapped"), &json!(2), &json!(120.0)));
        assert_eq!((&v["speed"], &v["digest"], &v["players"]), (&Value::Null, &Value::Null, &Value::Null));
        assert_eq!(v["events"][0]["place"], json!([3.0, 1.0, 0.0]));
        assert_eq!(v["walked"], json!(0.0));
    }

    #[test]
    fn a_step_too_long_to_walk_is_not_walked() {
        let place = |x: f32| sim_bench::spatial::Place { pos: [x, 0.0, 0.0], poly: None };
        let events = [0.0, 1.0, 3.0, 90.0, 91.0].into_iter().enumerate();
        let events = events.map(|(n, x)| Event::Sample { tick: n as u32 * 6, player: 0, at: place(x), yaw: 0.0, pitch: 0.0 }).collect();
        assert_eq!(walked(&Trace { events, ..Default::default() }), 4.0);
    }
}
