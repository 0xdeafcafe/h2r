//! Reuse a physical place after the initial expansion. A fresh encounter
//! owns its own serial, but never another copy of the ground, trees or loot.
use super::{Ahead, Place, Plan, Prepared, Run, Sample, Value};
use crate::director::live::{creative::policy, place::MAX_INDEX};

pub(super) struct Site {
    pub place: Place,
    pub plan: Plan,
    // Preserve the original walk generation even after unrelated edits.
    pub receipt: Value,
}

impl Run {
    /// A return needs a different bank of ground and a player coming
    /// along the road, clear of the spawn floor. Crossing a seam and
    /// immediately turning back cannot churn the roster.
    pub(super) fn revisit(&mut self, seed: u32, sample: &Sample) -> bool {
        if self.index < MAX_INDEX
            || self.native_encounter.is_none()
            || self.awaiting_crew.is_some()
            || sample.dead
            || sample.tick.saturating_sub(self.activated) < 30 * 15
        {
            return false;
        }
        let Some([x, y, _]) = sample.pos else {
            return false;
        };
        let Some(slot) = self.visited.iter().position(|old| {
            let from_entry = x - old.place.entry[0];
            (28. ..=192.).contains(&from_entry)
                && y.abs() <= 14.
                && super::approaching_post(
                    sample.pos,
                    sample.dead,
                    sample.in_vehicle,
                    old.place.to_deck[old.place.to_deck.len() - 4],
                )
                && (x - old.place.deck[0]).hypot(y - old.place.deck[1]) > 36.
                && old.plan.design.environment.is_some()
        }) else {
            return false;
        };
        let Some(director) = self.director.as_ref() else {
            return false;
        };
        let Site {
            place,
            mut plan,
            receipt,
        } = self.visited.swap_remove(slot);
        // Keep the installed routes, taking only the task from a fresh
        // proposal. Respect the owner's objective choice on every visit.
        let (choice, _) = policy::propose_with_menu(
            seed ^ self.index.rotate_left(13),
            MAX_INDEX,
            director.signals(),
            &director.history,
            0,
            director.menu,
            self.current.as_ref().map(|p| p.sequence),
        );
        plan.sequence = choice.sequence;
        plan.target = choice.target;
        plan.objective = choice.objective;
        self.ahead = Some(Ahead {
            next: Prepared {
                place,
                plan,
                source: "return",
                decision: None,
            },
            counts: receipt,
            total: self.journey_counts,
            spare: None,
            settled_commit: Some(self.latest_commit),
        });
        true
    }
}
