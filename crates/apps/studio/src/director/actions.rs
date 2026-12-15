//! `actions/1`: the verbs a plan, the local policy, a model or
//! `director.act` may use.

use serde::{Deserialize, Serialize};

/// One answer to one observation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub based_on_tick: u64,
    pub plan: String,
    /// 0..=3.
    pub actions: Vec<Action>,
    /// At most 160 bytes.
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verb", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Wait {
        reason: String,
    },
    SpawnSquad {
        class: String,
        count: u8,
        zone: u8,
        arrival: Arrive,
        weapon_tier: u8,
    },
    SendSquad {
        slot: u8,
        at: SendAt,
    },
    WithdrawSquad {
        slot: u8,
    },
    SetSkull {
        id: agent_proto::firefight::Skull,
        on: bool,
    },
    /// 1..=3.
    GiveLives {
        add: u8,
    },
    BringBack {
        player: u8,
    },
    /// 20..=90.
    BonusRound {
        seconds: u16,
    },
    /// Plans and `director.act` only, never a model.
    Jump {
        round: u8,
        wave: u8,
    },
    SetSun {
        yaw: Option<f32>,
        pitch: Option<f32>,
        scale: Option<f32>,
        seconds: u16,
    },
    /// Opens a place of the map's bank (`director/places.rs`) in the paired
    /// game: live terrain, never near a player.
    OpenPlace {
        place: String,
    },
}

impl Action {
    /// The verb's wire name.
    pub fn verb(&self) -> &'static str {
        match self {
            Action::Wait { .. } => "wait",
            Action::SpawnSquad { .. } => "spawn_squad",
            Action::SendSquad { .. } => "send_squad",
            Action::WithdrawSquad { .. } => "withdraw_squad",
            Action::SetSkull { .. } => "set_skull",
            Action::GiveLives { .. } => "give_lives",
            Action::BringBack { .. } => "bring_back",
            Action::BonusRound { .. } => "bonus_round",
            Action::Jump { .. } => "jump",
            Action::SetSun { .. } => "set_sun",
            Action::OpenPlace { .. } => "open_place",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arrive {
    Foot,
    Pod,
    Ship,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendAt {
    Players,
    Base,
}

/// Who made a decision, or who a run leaves it to: a run is `Off`,
/// `Policy`, `Rush` or `Scripted`; a decision is any but `Off`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Off,
    Policy,
    Rush,
    Scripted,
    Manual,
}
