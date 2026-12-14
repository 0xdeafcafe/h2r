//! `director-trace/1`: every row of a run, one JSON line each. `writer`
//! writes the file, `windows` closes the outcome and reaction windows,
//! `score` rates a run and `runs` is `director.rate` / `director.runs`.

mod runs;
mod score;
mod windows;
mod writer;

#[cfg(test)]
mod tests;

pub use runs::{rate, runs};
pub use score::of as score_of;
pub use windows::Windows;
pub use writer::{Writer, read_rows, run_id};

use serde::{Deserialize, Serialize};

use super::actions::{Reply, Source};
use super::gate::{Applied, Verdict};
use super::obs::Obs;
use super::plan::RoomPlan;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Row {
    Run(RunRow),
    Obs(Obs),
    Plan(PlanRow),
    Decision(DecisionRow),
    Gate(GateRow),
    Apply(ApplyRow),
    Outcome(WindowRow),
    Reaction(ReactionRow),
    Fallback(FallbackRow),
    Score(Score),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunRow {
    pub v: u8,
    pub run: String,
    pub started_unix: u64,
    pub studio_commit: String,
    pub game_commit: Option<String>,
    pub obs_v: u8,
    pub actions_v: u8,
    pub source: Source,
    pub model: Option<String>,
    pub prompt_sha256: Option<String>,
    pub catalogue_sha256: String,
    pub players: u8,
    pub difficulty: Option<u8>,
    pub usd_cap: f32,
    pub cadence_s: u16,
    /// `PaceTuning` and `GateTuning` as used.
    pub tuning: serde_json::Value,
    /// None in this build.
    pub film: Option<String>,
}

/// `reason`: "round 2", "start", "named".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanRow {
    pub tick: u64,
    pub plan: RoomPlan,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DecisionRow {
    pub id: u32,
    pub source: Source,
    pub model: Option<String>,
    pub obs_tick: u64,
    pub asked_ms: u64,
    pub replied_ms: u64,
    pub latency_ms: u32,
    /// "cadence", "death", "wave", "idle", "pace", "rule:<n>", "manual".
    pub trigger: String,
    pub tokens_in: u32,
    pub tokens_out: u32,
    pub cache_read: u32,
    pub cache_write: u32,
    pub usd: f32,
    pub reply: Reply,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GateRow {
    pub decision: u32,
    pub verdicts: Vec<Verdict>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApplyRow {
    pub decision: u32,
    pub index: u8,
    pub applied: Applied,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowRow {
    pub decision: u32,
    pub index: u8,
    /// 5, 15, 60.
    pub after_s: u16,
    pub pace: f32,
    pub pace_delta: f32,
    pub vitals_lost: f32,
    pub deaths: u8,
    pub kills: u16,
    pub lives_delta: i16,
    pub live_delta: i16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReactionRow {
    pub decision: u32,
    pub index: u8,
    /// For a spawn: `look_zone` was its zone, or `look_at` was Enemy.
    pub looked_3s: Option<bool>,
    /// Zone distance over 5 s.
    pub moved: Option<Moved>,
    pub died_2s: bool,
    pub idle_5s: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moved {
    Toward,
    Away,
    Stayed,
}

/// `why`: "timeout", "refusal", "no_key", "over_cap", "http <status>", "bad_reply".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FallbackRow {
    pub tick: u64,
    pub why: String,
    pub asked_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Score {
    pub v: u8,
    pub seconds: u32,
    /// Share of fighting seconds with |pace.now - target| <= 0.15.
    pub flow: f32,
    /// Shield 0 and hp under 0.5, alive 10 s later.
    pub close_calls: u16,
    pub deaths: u8,
    /// A death within 2 s of an applied action.
    pub cheap_deaths: u8,
    pub idle_s: u32,
    pub zones_visited: f32,
    pub stale: u16,
    pub refused: u16,
    pub fallbacks: u16,
    pub engine_errors: u16,
    pub usd: f32,
    pub rating: Option<Rating>,
    /// 0 with any cheap death; else
    /// 0.5*flow + 0.3*min(close_calls,6)/6 + 0.2*(1 - min(idle_s,120)/120).
    pub total: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rating {
    pub good: bool,
    pub feel: Option<Feel>,
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feel {
    Easy,
    Right,
    Hard,
}
