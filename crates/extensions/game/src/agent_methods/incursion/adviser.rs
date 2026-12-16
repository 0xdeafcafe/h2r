//! Latest verified cue for a local adviser. Polling status never produces a cue.
use super::{Sequence, Zone};
use serde::Serialize;

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Event {
    RosterReady,
    AreaClear,
    IntelTaken,
    IntelLost,
    SiteComplete,
    ExpeditionComplete,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub(super) struct Cue {
    tick: u64,
    event: Event,
    zone: Zone,
    sequence: Sequence,
}

impl super::Encounter {
    pub(super) fn advise(
        &mut self,
        tick: u64,
        started: bool,
        clear: bool,
        carrying: bool,
        secured: bool,
    ) {
        use Event::*;
        let event = if secured && self.complete() {
            if self.plan.index == 4 && !self.plan.optional_challenge() {
                ExpeditionComplete
            } else {
                SiteComplete
            }
        } else if secured {
            IntelTaken
        } else if carrying && self.objective.secured.is_empty() {
            IntelLost
        } else if started {
            RosterReady
        } else if clear && self.advice.is_some_and(|c| c.event == RosterReady) {
            AreaClear
        } else {
            return;
        };
        self.advice = Some(Cue {
            tick,
            event,
            zone: self.objective.current,
            sequence: self.plan.sequence,
        });
    }
}
