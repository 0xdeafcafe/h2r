//! The gate's verdicts and tuning (types only; the checks come with the
//! gate).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    /// The action's place in the reply.
    pub index: u8,
    pub kind: VerdictKind,
    /// The check that decided; `Confirm` for an Ok.
    pub check: Check,
    /// One sentence, at most 120 bytes; empty for Ok.
    pub reason: String,
    pub applied: Option<Applied>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerdictKind {
    Ok,
    Clipped,
    Refused,
    Stale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Check {
    Shape = 1,
    Ids = 2,
    Stale = 3,
    EngineBudget = 4,
    DirectorBudget = 5,
    Reach = 6,
    Confirm = 9,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Applied {
    /// `CommandReply::appended.tick`.
    pub tick: u64,
    /// `CommandReply::appended.seq`; None for `render.sun`.
    pub seq: Option<u32>,
    pub method: String,
    pub slot: Option<u8>,
    /// Filled by confirm from `State::errors` or `placements_unseen`.
    pub engine_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GateTuning {
    pub stale_ticks: u64,
    pub actions_per_10s: u8,
    /// Per skull.
    pub skull_gap_s: u32,
    pub reach_s: f32,
    pub min_wu: f32,
    pub foot_wu_s: f32,
    pub vehicle_wu_s: f32,
    /// Over it, no spawn.
    pub frame_ms_p99: f32,
    pub class_cost: BTreeMap<String, u16>,
}

impl Default for GateTuning {
    fn default() -> Self {
        GateTuning {
            stale_ticks: 90,
            actions_per_10s: 3,
            skull_gap_s: 45,
            reach_s: 4.0,
            min_wu: 12.0,
            foot_wu_s: 2.5,
            vehicle_wu_s: 12.0,
            frame_ms_p99: 20.0,
            class_cost: [
                ("grunt", 1),
                ("jackal", 2),
                ("drone", 2),
                ("elite", 4),
                ("brute", 5),
                ("hunter", 8),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
        }
    }
}
