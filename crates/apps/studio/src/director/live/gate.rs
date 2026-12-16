//! The only model inputs. A decision names a real observation, including
//! when a newer sample arrived while the model was thinking. The game
//! worker checks the same stamp again immediately before acting.

use super::place::{Design, Exit, MAX_INDEX};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Zone {
    Yard,
    Deck,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Sequence {
    #[default]
    Single,
    Relay,
    Either,
}

/// Matches the Incursion variant's two two-bit options. A missing choice
/// leaves that decision to the Director.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct MenuOptions {
    objectives: Option<Sequence>,
    exits: Option<Exit>,
}

impl TryFrom<u32> for MenuOptions {
    type Error = &'static str;

    fn try_from(bits: u32) -> Result<Self, Self::Error> {
        let objectives = match bits & 3 {
            0 => None,
            1 => Some(Sequence::Single),
            2 => Some(Sequence::Relay),
            _ => Some(Sequence::Either),
        };
        let exits = match bits >> 2 {
            0 => None,
            1 => Some(Exit::Tunnel),
            2 => Some(Exit::Pass),
            _ => return Err("unsupported Incursion variant options"),
        };
        Ok(Self { objectives, exits })
    }
}

impl MenuOptions {
    pub(super) fn director_objectives(self) -> bool {
        self.objectives.is_none()
    }

    pub(super) fn apply(self, index: u32, plan: &mut Plan, section: Option<[u8; 3]>) {
        if let Some(sequence) = self.objectives {
            plan.sequence = sequence;
        }
        if index < MAX_INDEX
            && let Some(exit) = self.exits
        {
            plan.design.exit = exit;
            plan.design.section = if exit == Exit::Tunnel { section } else { None };
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    pub design: Design,
    pub squad_size: u8,
    pub target: Zone,
    pub objective: Zone,
    #[serde(default)]
    pub sequence: Sequence,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            design: Design::default(),
            squad_size: 2,
            target: Zone::Yard,
            objective: Zone::Deck,
            sequence: Sequence::Single,
        }
    }
}

impl Plan {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=4).contains(&self.squad_size) {
            return Err("squad_size must be 1..4".into());
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Action {
    Plan(Plan),
    Redirect { target: Zone },
    Wait {},
}

#[derive(Debug, Deserialize)]
pub(super) struct Request {
    pub run: String,
    pub epoch: u64,
    pub revision: u64,
    pub observation: u64,
    pub reason: String,
    #[serde(flatten)]
    pub action: Action,
}

pub(super) struct Decision {
    pub id: u64,
    pub source: &'static str,
    pub request: Request,
    pub obs_tick: u64,
    pub visit: Option<u64>,
}

impl Decision {
    pub fn fresh(&self, revision: u64, tick: u64) -> Result<(), String> {
        if self.request.revision != revision {
            return Err("stale plan revision".into());
        }
        if tick.saturating_sub(self.obs_tick) > 90 * 30 {
            return Err("observation expired".into());
        }
        Ok(())
    }
}

struct Stamp {
    id: u64,
    tick: u64,
    visit: Option<u64>,
    can_plan: bool,
    can_redirect: bool,
}

#[derive(Default)]
pub(super) struct Gate {
    // Observation id and tick for this revision only. At five samples per
    // second this fits the entire 90-second reply window.
    available: VecDeque<Stamp>,
    revision: u64,
    pub queued: Option<Decision>,
    next_id: u64,
}

impl Gate {
    pub fn retire(&mut self, revision: u64) -> Option<Decision> {
        self.available.clear();
        self.revision = revision;
        self.queued.take()
    }

    pub fn observe(
        &mut self,
        id: u64,
        revision: u64,
        tick: u64,
        visit: Option<u64>,
        can_plan: bool,
        can_redirect: bool,
    ) {
        if revision != self.revision {
            self.retire(revision);
        }
        if self.available.len() >= 451 {
            self.available.pop_front();
        }
        self.available.push_back(Stamp {
            id,
            tick,
            visit,
            can_plan,
            can_redirect,
        });
    }

    pub fn submit(
        &mut self,
        source: &'static str,
        input: &Value,
        current: &Value,
    ) -> Result<u64, String> {
        let request: Request = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;
        if request.run != current["run"] || request.epoch != current["epoch"] {
            return Err("different Incursion run or map epoch".into());
        }
        if request.revision != self.revision {
            return Err("stale plan revision".into());
        }
        if request.reason.trim().is_empty() || request.reason.len() > 400 {
            return Err("reason must contain 1..400 bytes".into());
        }
        if self.queued.is_some() {
            return Err("a decision is already waiting for the next game sample".into());
        }
        let pos = self
            .available
            .iter()
            .position(|s| s.id == request.observation)
            .ok_or("unknown or already answered observation for this plan revision")?;
        let stamp = &self.available[pos];
        if let Some(id) = stamp.visit
            && (current["visit"]["id"] != id || !current["visit"]["response"].is_null())
        {
            return Err("visit ended or already answered".into());
        }
        match &request.action {
            Action::Plan(plan) => {
                if !input["design"].is_object() {
                    return Err("design must be an object".into());
                }
                if !stamp.can_plan || current["can_plan"] != true {
                    return Err("no unpublished destination".into());
                }
                plan.validate()?;
            }
            Action::Redirect { target } => {
                let encounter = &current["encounter"];
                if !stamp.can_redirect
                    || stamp.visit.is_none()
                    || current["can_redirect"] != true
                    || current["traversal"] == true
                    || !encounter["pending_target"].is_null()
                    || encounter["target"] == serde_json::json!(target)
                    || current["visit"]["zone"] != serde_json::json!(target)
                {
                    return Err("no fresh local patrol redirect for this zone".into());
                }
            }
            _ => {}
        }
        let decision = Decision {
            id: self.next_id + 1,
            request,
            source,
            obs_tick: stamp.tick,
            visit: stamp.visit,
        };
        decision.fresh(
            self.revision,
            current["tick"].as_u64().ok_or("missing game tick")?,
        )?;
        self.available.remove(pos);
        self.next_id = decision.id;
        self.queued = Some(decision);
        Ok(self.next_id)
    }
}
