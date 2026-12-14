//! Room plans (types only; the files in `assets/director/plans/` come
//! with a later slice).

use serde::{Deserialize, Serialize};

use super::actions::Action;
use super::obs::Phase;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomPlan {
    pub id: String,
    /// At most 200 bytes: the mood, shown to the model.
    pub note: String,
    /// One a wave.
    pub pace_target: [f32; 5],
    /// A round.
    pub threat_points: u16,
    /// What the model may use under this plan.
    pub verbs: Vec<String>,
    pub skulls: Vec<agent_proto::firefight::Skull>,
    /// A `SetSun` applied when the plan comes into force.
    pub sun: Option<Action>,
    /// The local policy.
    pub rules: Vec<Rule>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub when: When,
    pub then: Action,
    pub cooldown_s: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct When {
    pub phase: Option<Phase>,
    pub pace_under: Option<f32>,
    pub pace_over: Option<f32>,
    pub for_s: u16,
    pub idle_s: Option<u32>,
}
