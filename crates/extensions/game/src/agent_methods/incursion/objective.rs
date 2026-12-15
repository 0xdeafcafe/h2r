//! Only the local player's living unit can advance a control. A patrol's
//! presence, destination and outcome have no bearing on capture.
use super::{CAPTURE_RADIUS, HOLD, Plan, Point, Zone, within};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Sequence {
    #[default]
    Single,
    Relay,
    Either,
}

pub(super) struct Objective {
    pub current: Zone,
    pub secured: Vec<Zone>,
    pub held: u32,
    holder: Option<u32>,
}

impl Objective {
    pub fn new(current: Zone) -> Self {
        Self {
            current,
            secured: Vec::new(),
            held: 0,
            holder: None,
        }
    }

    pub fn complete(&self) -> bool {
        self.held == HOLD
    }

    /// Returns the newly secured zone, if any. Commit the final tick only
    /// after the guest accepts the reward so a failed write cannot open a gate.
    pub fn advance(
        &mut self,
        plan: &Plan,
        player: Option<(u32, Point)>,
        award: impl FnOnce() -> Result<(), String>,
    ) -> Result<Option<Zone>, String> {
        if self.complete() {
            return Ok(None);
        }
        let holding = player.and_then(|(unit, at)| {
            let inside = |zone| within(at, plan.point(zone), CAPTURE_RADIUS);
            if inside(self.current) {
                Some((unit, self.current))
            } else if plan.sequence == Sequence::Either && inside(self.current.other()) {
                Some((unit, self.current.other()))
            } else {
                None
            }
        });
        let Some((unit, zone)) = holding else {
            self.holder = None;
            self.held = 0;
            return Ok(None);
        };
        if self.holder != Some(unit) || self.current != zone {
            self.holder = Some(unit);
            self.current = zone;
            self.held = 0;
        }
        if self.held + 1 < HOLD {
            self.held += 1;
            return Ok(None);
        }
        if plan.sequence == Sequence::Relay && self.secured.is_empty() {
            self.current = zone.other();
            self.held = 0;
            self.holder = None;
        } else {
            award()?;
            self.held = HOLD;
        }
        self.secured.push(zone);
        Ok(Some(zone))
    }

    #[cfg(feature = "rules")]
    pub fn guidance(&self, plan: &Plan, pos: Option<Point>) -> crate::hud_kit::IncursionObjective {
        let (text, at, alternative) = if self.complete() {
            ("Proceed to the exit", ("Exit", plan.exit), None)
        } else {
            let text = match (plan.sequence, self.current) {
                (Sequence::Single, Zone::Yard) => "Hold the yard control",
                (Sequence::Single, Zone::Deck) => "Hold the upper deck control",
                (Sequence::Either, _) => "Hold the yard or upper deck",
                (Sequence::Relay, Zone::Yard) if self.secured.is_empty() => {
                    "1 of 2 - Hold the yard"
                }
                (Sequence::Relay, Zone::Deck) if self.secured.is_empty() => {
                    "1 of 2 - Hold the upper deck"
                }
                (Sequence::Relay, Zone::Yard) => "2 of 2 - Hold the yard",
                (Sequence::Relay, Zone::Deck) => "2 of 2 - Hold the upper deck",
            };
            let target = |zone| {
                let label = match zone {
                    Zone::Yard => "Yard",
                    Zone::Deck => "Upper deck",
                };
                (label, plan.point(zone))
            };
            let other = (plan.sequence == Sequence::Either).then(|| target(self.current.other()));
            (text, target(self.current), other)
        };
        crate::objective_hud::incursion(
            text,
            pos,
            at,
            alternative,
            (!self.complete()).then_some((self.held as i32, HOLD as i32)),
        )
    }
}
