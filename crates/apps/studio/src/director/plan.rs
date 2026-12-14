//! Room plans: the types, and the six files in `assets/director/plans/`
//! compiled in.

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

/// A zone a rule names by role instead of by number; `policy::step`
/// resolves it against the observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneWord {
    /// The largest `reach_s`.
    Far,
    /// The smallest `reach_s` a spawn on foot may use.
    Near,
    /// The smallest passing `reach_s` among the zones not looked at in 30 s.
    Unseen,
}

impl ZoneWord {
    pub fn word(self) -> &'static str {
        match self {
            ZoneWord::Far => "far",
            ZoneWord::Near => "near",
            ZoneWord::Unseen => "unseen",
        }
    }

    fn parse(s: &str) -> Option<ZoneWord> {
        Some(match s {
            "far" => ZoneWord::Far,
            "near" => ZoneWord::Near,
            "unseen" => ZoneWord::Unseen,
            _ => return None,
        })
    }
}

/// A plan as the files hold it: the [`RoomPlan`], and for each rule the
/// zone word its `then` named (the action holds 0 there until resolved).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub plan: RoomPlan,
    pub zones: Vec<Option<ZoneWord>>,
}

impl Plan {
    /// Reads one plan file.
    pub fn parse(text: &str) -> Result<Plan, String> {
        let mut v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let mut zones = Vec::new();
        if let Some(rules) = v.get_mut("rules").and_then(|r| r.as_array_mut()) {
            for rule in rules {
                let mut word = None;
                if let Some(then) = rule.get_mut("then").and_then(|t| t.as_object_mut())
                    && let Some(w) = then.get("zone").and_then(|z| z.as_str())
                {
                    word = Some(
                        ZoneWord::parse(w)
                            .ok_or_else(|| format!("zone {w:?} is not far, near or unseen"))?,
                    );
                    then.insert("zone".into(), serde_json::json!(0));
                }
                zones.push(word);
            }
        }
        let plan: RoomPlan = serde_json::from_value(v).map_err(|e| e.to_string())?;
        if plan.note.len() > 200 {
            return Err(format!("{}: the note is over 200 bytes", plan.id));
        }
        Ok(Plan { plan, zones })
    }

    /// The plan as `director.plans` lists it: the rules keep their zone words.
    pub fn to_json(&self) -> serde_json::Value {
        let mut v = serde_json::to_value(&self.plan).unwrap_or_default();
        if let Some(rules) = v.get_mut("rules").and_then(|r| r.as_array_mut()) {
            for (rule, word) in rules.iter_mut().zip(&self.zones) {
                if let (Some(w), Some(then)) = (word, rule.get_mut("then")) {
                    then["zone"] = serde_json::json!(w.word());
                }
            }
        }
        v
    }
}

const FILES: [&str; 6] = [
    include_str!("../../assets/director/plans/open-field-1.json"),
    include_str!("../../assets/director/plans/open-field-2.json"),
    include_str!("../../assets/director/plans/open-field-3.json"),
    include_str!("../../assets/director/plans/open-field-4.json"),
    include_str!("../../assets/director/plans/open-field-5.json"),
    include_str!("../../assets/director/plans/open-field-6.json"),
];

/// The six plans, in file order.
pub fn load() -> Vec<Plan> {
    FILES
        .iter()
        .map(|t| Plan::parse(t).unwrap_or_else(|e| panic!("a built-in plan does not parse: {e}")))
        .collect()
}
