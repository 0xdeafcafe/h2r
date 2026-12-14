//! The gate: an [`Action`](super::actions::Action) is checked
//! ([`Gate::judge`]), mapped to one game call and sent ([`apply`]), and
//! read back ([`apply::confirm`]). `judge` never calls the game.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use super::actions::{Action, Reply, Source};
use super::obs::{Obs, Phase};
use super::plan::RoomPlan;

pub mod apply;
mod checks;
pub mod slots;
#[cfg(test)]
mod tests;

pub use apply::GameLink;
pub use slots::Slots;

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
            stale_ticks: 300,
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

/// What the loaded kit holds (`firefight::Limits` and `firefight.kit`).
#[derive(Clone, Debug, PartialEq)]
pub struct Catalogue {
    pub classes: BTreeSet<String>,
    pub zones: BTreeSet<u8>,
    /// The ceiling of a squad's `count`.
    pub max_count: u8,
    /// `weapon_tier` runs `0..=max_tier`.
    pub max_tier: u8,
}

/// One action's verdict, with the action as it will be sent (`count`
/// clipped); `None` when refused or stale, and for nothing to send.
#[derive(Clone, Debug, PartialEq)]
pub struct Judged {
    pub verdict: Verdict,
    pub action: Option<Action>,
}

/// The checks, and what they remember between replies.
pub struct Gate {
    pub catalogue: Catalogue,
    pub tuning: GateTuning,
    /// The slots the director filled; the loop `refresh`es it each sample.
    pub slots: Slots,
    /// `(tick, phase, round, wave)` of the latest samples.
    seen: VecDeque<(u64, Phase, u8, u8)>,
    /// Ticks of the actions accepted in the last 10 s.
    recent: VecDeque<u64>,
    skulls: Vec<(agent_proto::firefight::Skull, u64)>,
    /// `(set, round)` of the last accepted `give_lives`.
    lives_round: Option<(u8, u8)>,
}

impl Gate {
    pub fn new(catalogue: Catalogue, tuning: GateTuning) -> Self {
        Gate {
            catalogue,
            tuning,
            slots: Slots::new(),
            seen: VecDeque::new(),
            recent: VecDeque::new(),
            skulls: Vec::new(),
            lives_round: None,
        }
    }

    /// Check a reply against the observation it was made for. One verdict
    /// for each action, in order. Does not call the game.
    pub fn judge(
        &mut self,
        reply: &Reply,
        obs: &Obs,
        plan: &RoomPlan,
        source: Source,
    ) -> Vec<Verdict> {
        self.judge_actions(reply, obs, plan, source)
            .into_iter()
            .map(|j| j.verdict)
            .collect()
    }

    /// `judge`, with each action as it should be sent.
    pub fn judge_actions(
        &mut self,
        reply: &Reply,
        obs: &Obs,
        plan: &RoomPlan,
        source: Source,
    ) -> Vec<Judged> {
        checks::judge(self, reply, obs, plan, source)
    }

    /// Judge, then send what passed and fill `applied`. The one place the
    /// gate calls the game.
    pub fn run(
        &mut self,
        link: &mut dyn GameLink,
        reply: &Reply,
        obs: &Obs,
        plan: &RoomPlan,
        source: Source,
    ) -> Vec<Verdict> {
        let judged = self.judge_actions(reply, obs, plan, source);
        let mut out = Vec::with_capacity(judged.len());
        for Judged {
            mut verdict,
            action,
        } in judged
        {
            if let Some(action) = action
                && !matches!(action, Action::Wait { .. })
            {
                verdict.applied = Some(apply::send(link, &action, &mut self.slots));
            }
            out.push(verdict);
        }
        out
    }
}
