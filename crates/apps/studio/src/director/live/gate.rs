//! The only model inputs. A decision names a real observation, including
//! when a newer sample arrived while the model was thinking. The game
//! worker checks the same stamp again immediately before acting.

use super::place::Design;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Zone {
    Yard,
    Deck,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    pub design: Design,
    pub squad_size: u8,
    pub target: Zone,
    pub objective: Zone,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            design: Design::default(),
            squad_size: 2,
            target: Zone::Yard,
            objective: Zone::Deck,
        }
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

#[derive(Default)]
pub(super) struct Gate {
    // Observation id and tick for this revision only. At five samples per
    // second this fits the entire 90-second reply window.
    available: VecDeque<(u64, u64)>,
    revision: u64,
    pub queued: Option<Decision>,
    next_id: u64,
}

impl Gate {
    pub fn observe(&mut self, id: u64, revision: u64, tick: u64) {
        if revision != self.revision {
            self.available.clear();
            self.revision = revision;
        }
        if self.available.len() >= 451 {
            self.available.pop_front();
        }
        self.available.push_back((id, tick));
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
            .position(|&(id, _)| id == request.observation)
            .ok_or("unknown or already answered observation for this plan revision")?;
        match &request.action {
            Action::Plan(plan) => {
                if current["can_plan"] != true {
                    return Err("no unpublished destination".into());
                }
                if !(1..=4).contains(&plan.squad_size) {
                    return Err("squad_size must be 1..4".into());
                }
            }
            Action::Redirect { .. } if current["can_redirect"] != true => {
                return Err("no active squad to redirect".into());
            }
            _ => {}
        }
        let decision = Decision {
            id: self.next_id + 1,
            request,
            source,
            obs_tick: self.available[pos].1,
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
