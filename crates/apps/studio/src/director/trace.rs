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
use super::gate::{Applied, Verdict, VerdictKind};
use super::obs::Obs;
use super::plan::RoomPlan;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Row {
    Run(RunRow),
    Obs(Obs),
    Plan(PlanRow),
    Push(PushRow),
    Decision(DecisionRow),
    Gate(GateRow),
    Apply(ApplyRow),
    Turn(TurnRow),
    Session(SessionRow),
    Words(WordsRow),
    Outcome(WindowRow),
    Reaction(ReactionRow),
    Place(PlaceRow),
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
    /// Off, Policy, Rush or Scripted.
    pub source: Source,
    /// "claude" or "codex"; None unless Rush.
    pub agent: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The Rush session's UUID.
    pub session: Option<String>,
    /// The first message.
    pub first_sha256: Option<String>,
    pub catalogue_sha256: String,
    pub players: u8,
    pub difficulty: Option<u8>,
    pub max_turns: u16,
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

/// One message pushed to the brain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PushRow {
    pub id: u32,
    pub tick: u64,
    pub sent_ms: u64,
    /// "cadence", "death", "wave", "idle", "pace", "plan".
    pub trigger: String,
    /// Sent into a turn under way.
    pub mid_turn: bool,
    pub bytes: u32,
    /// The text itself is rebuilt from the Obs row at `tick`.
    pub text_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DecisionRow {
    pub id: u32,
    pub source: Source,
    /// The push it answers; None for Policy and Manual.
    pub push: Option<u32>,
    /// The tick of that push's observation.
    pub obs_tick: u64,
    pub asked_ms: u64,
    pub replied_ms: u64,
    /// Push sent, call arrived.
    pub latency_ms: u32,
    /// The push's, or "rule:<n>", "manual".
    pub trigger: String,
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
pub struct TurnRow {
    pub push: u32,
    pub ended_ms: u64,
    pub length_ms: u32,
    /// `director.act` calls in the turn.
    pub acts: u8,
    pub approvals: u8,
    pub denials: u8,
    /// The turn's last words, at most 300 bytes.
    pub reply: String,
    pub interrupted: bool,
}

/// The Rush session of the run, written once it has started; the `Run`
/// row is written before it does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRow {
    pub session: String,
}

/// One entry of a turn, as `rush session read --json` gave it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordItem {
    /// Run milliseconds, clamped to the turn.
    pub at_ms: u64,
    /// Rush's `who`: "assistant", "tool", "user".
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
}

/// What the model said and called in the turn that answered `push`: the
/// items, or why the read failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordsRow {
    pub push: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<WordItem>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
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

/// One place or Director terrain judged: `open_place` and `director.terrain`
/// with `apply` from the Director's socket each write one, besides their
/// usual rows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaceRow {
    /// The place's id, or the terrain's prefix.
    pub id: String,
    pub cells: usize,
    pub source: Source,
    /// `ok`, or `refused` (also an apply the game failed).
    pub verdict: VerdictKind,
    /// Empty for `ok`; at most 120 bytes.
    pub reason: String,
}

/// `why`: "turn_timeout", "send_failed", "session_gone", "out_of_turns", "no_account".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FallbackRow {
    pub tick: u64,
    pub why: String,
    pub push: Option<u32>,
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
    pub turns: u16,
    pub skipped: u16,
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
