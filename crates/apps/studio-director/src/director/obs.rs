//! `obs/1`: what the Director sees once a second.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::gate::VerdictKind;

mod build;
mod pace;
#[cfg(test)]
mod tests;

pub use build::{Builder, Catalogue, GameLink, Inputs, MAX_CALLS};
pub use pace::{PaceTracker, PlayerIn, Reading};

/// One sample of the paired game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Obs {
    /// 1.
    pub v: u8,
    /// Seconds since the run started.
    pub t: u32,
    /// `firefight.state`'s tick of this sample.
    pub tick: u64,
    pub phase: Phase,
    pub set: u8,
    pub round: u8,
    pub wave: u8,
    /// The room plan in force.
    pub plan: String,
    pub team: TeamObs,
    /// 1 in this build, at most 4.
    pub players: Vec<PlayerObs>,
    /// Every kit zone, in kit order, at most 12.
    pub zones: Vec<ZoneObs>,
    pub threat: Threat,
    pub pace: Pace,
    pub budget: Budget,
    /// Newest last, at most 4.
    pub last: Vec<LastAction>,
    /// Since the last sample, at most 8, each at most 60 bytes.
    pub events: Vec<String>,
    /// What could not be read: "vitals", "ai", "classes", "perf".
    pub gaps: Vec<String>,
}

/// `Director::phase`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Warmup,
    Spawning,
    Fighting,
    Cleanup,
    Intermission,
    Bonus,
    Done,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TeamObs {
    pub lives: u16,
    pub score: u32,
    pub alive: u8,
    pub down: u8,
    pub skulls: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerObs {
    pub id: u8,
    pub alive: bool,
    /// 0..1; None with gap "vitals".
    pub hp: Option<f32>,
    pub shield: Option<f32>,
    /// Nearest kit zone.
    pub zone: u8,
    /// Distance to it.
    pub zone_wu: f32,
    /// Distance to the team's base.
    pub base_wu: f32,
    /// Fixed class word; None on foot.
    pub vehicle: Option<String>,
    /// Fixed class word.
    pub weapon: Option<String>,
    /// World units a second, mean of 5 s.
    pub speed: f32,
    /// Vitals lost in 10 s, in full bars (0..2+).
    pub hit_10s: f32,
    pub deaths: u8,
    pub since_death: u32,
    /// Seconds with speed under 0.3 and no vitals lost.
    pub idle: u32,
    /// The zone within 20 degrees of the aim vector, nearest by angle.
    pub look_zone: Option<u8>,
    pub look_at: Look,
    /// World position; None when the game gave none. `open_place` is
    /// refused while a live player has none.
    #[serde(default)]
    pub pos: Option<[f32; 3]>,
}

/// Enemy: an actor within 10 degrees of the aim vector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    Enemy,
    Zone,
    Sky,
    Away,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoneObs {
    pub id: u8,
    /// Nearest player.
    pub player_wu: f32,
    /// `player_wu` over that player's reference speed.
    pub reach_s: f32,
    /// Live enemies whose nearest zone this is.
    pub actors: u16,
    pub looked_30s: bool,
    /// A player within 15 wu at any time this run.
    pub visited: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Threat {
    /// Director's own counts.
    pub live: u16,
    pub cap: u16,
    pub reserve: u16,
    pub allies: u16,
    /// Live actors in slots the director filled.
    pub mine: u16,
    /// Empty with gap "classes".
    pub by_class: BTreeMap<String, u16>,
    /// Actors whose combat status is a fighting one.
    pub engaging: u16,
    pub nearest_wu: Option<f32>,
    /// Actors more than 80 wu from every player.
    pub far: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pace {
    /// 0..1 each.
    pub now: f32,
    pub avg_30s: f32,
    pub avg_120s: f32,
    /// The plan's, for this wave.
    pub target: f32,
    pub kills_30s: u16,
    pub since_kill: u32,
    pub since_spawn: u32,
    pub since_action: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Budget {
    /// cap - live - allies.
    pub actors_free: u16,
    /// The plan's points not yet spent this round.
    pub threat_left: u16,
    pub actions_left_10s: u8,
    /// Pushes left of `max_turns`; 0 when no session runs.
    pub turns_left: u16,
    pub frame_ms_p99: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LastAction {
    pub verb: String,
    pub tick: u64,
    pub gate: VerdictKind,
    pub out: Option<String>,
}

/// The pace step's weights and radii (one step a second for each living
/// player, `s` kept in 0..1): tuning values, not facts about the game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaceTuning {
    /// Half life of 10 s.
    pub decay: f32,
    /// Per full bar of vitals lost this second.
    pub vitals: f32,
    /// Added while the shield is 0.
    pub no_shield: f32,
    /// Per actor near, up to `near_cap`.
    pub near: f32,
    pub near_cap: u8,
    /// Added on the second of a death.
    pub death: f32,
    /// Radius of "near" on foot.
    pub near_foot_wu: f32,
    /// Radius of "near" in a vehicle.
    pub near_vehicle_wu: f32,
}

impl Default for PaceTuning {
    fn default() -> Self {
        PaceTuning {
            decay: 0.933,
            vitals: 0.60,
            no_shield: 0.10,
            near: 0.015,
            near_cap: 8,
            death: 0.25,
            near_foot_wu: 20.0,
            near_vehicle_wu: 40.0,
        }
    }
}

/// The paired player at a single game tick, in world coordinates.
#[derive(Debug)]
pub struct Sample {
    pub tick: u64,
    pub pos: Option<[f32; 3]>,
    pub in_vehicle: bool,
    pub dead: bool,
}
