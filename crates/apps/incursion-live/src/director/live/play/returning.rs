//! Reuse a physical place after the initial expansion. A fresh encounter
//! owns its own serial, but never another copy of the ground, trees or loot.
use super::{Ahead, NativeEncounter, Place, Plan, Prepared, Run, Sample, Value, approaching_post};
use crate::director::live::{creative::policy, place::MAX_INDEX, watch::MAX_GAP};

pub(super) struct Site {
    pub place: Place,
    pub plan: Plan,
    // Preserve the original walk generation even after unrelated edits.
    pub receipt: Value,
}

// Passed directly to the first read after retirement. Pausing, dying or
// losing that read leaves no latched permission to activate a distant site.
pub(super) struct Approach {
    visit: u32,
    site: u32,
    generation: u64,
    tick: u64,
    at: [f32; 3],
}

fn on_road(place: &Place, [x, y, _]: [f32; 3]) -> bool {
    (28. ..=192.).contains(&(x - place.entry[0]))
        && y.abs() <= 14.
        && (x - place.deck[0]).hypot(y - place.deck[1]) > 36.
}

impl Site {
    fn approach(&self, visit: u32, sample: &Sample) -> Option<Approach> {
        let at = sample.pos?;
        if self.plan.design.environment.is_none() || !on_road(&self.place, at) {
            return None;
        }
        // The Marine stands between the turn and the seam, one unit
        // farther east than the route marker.
        let walk = &self.receipt["walk"];
        let post = serde::Deserialize::deserialize(&walk["start"]).ok()?;
        if !approaching_post(sample.pos, sample.dead, sample.in_vehicle, post) {
            return None;
        }
        Some(Approach {
            visit,
            site: walk["index"].as_u64()?.try_into().ok()?,
            generation: walk["generation"].as_u64()?,
            tick: sample.tick,
            at,
        })
    }
}

pub(super) fn ready(
    place: &Place,
    owned: &NativeEncounter,
    sample: &Sample,
    approach: Option<Approach>,
) -> bool {
    let Some(at @ [x, y, z]) = sample.pos.filter(|_| !sample.dead) else {
        return false;
    };
    // A westbound car can pass the threshold, or dismount, while the
    // old encounter retires. Only carry that approach across one valid
    // movement sample, using the same speed and gap as island crossings.
    if let Some(a) = approach {
        let [u, v, w] = a.at;
        let dt = sample.tick.saturating_sub(a.tick);
        if (a.visit, a.site, a.generation) != (owned.index, owned.site, owned.generation) {
            return false;
        }
        if (1..=MAX_GAP).contains(&dt)
            && (x - u).hypot(y - v).hypot(z - w) <= dt as f32 * 1.5 + 0.5
            && (place.entry[0]..=place.exit[0]).contains(&x)
            && (x - place.deck[0]).hypot(y - place.deck[1]) > 36.
        {
            return true;
        }
    }
    on_road(place, at)
        && approaching_post(
            sample.pos,
            sample.dead,
            sample.in_vehicle,
            owned.landings[0],
        )
}

impl Run {
    /// A return needs a different bank of ground and a player coming
    /// along the road, clear of the spawn floor. Crossing a seam and
    /// immediately turning back cannot churn the roster.
    pub(super) fn revisit(&mut self, seed: u32, sample: &Sample) -> Option<Approach> {
        if self.index < MAX_INDEX
            || self.extraction.is_some()
            || self.native_encounter.is_none()
            || self.awaiting_crew.is_some()
            || sample.dead
            || sample.tick.saturating_sub(self.activated) < 30 * 15
        {
            return None;
        }
        let (slot, approach) = self
            .visited
            .iter()
            .enumerate()
            .find_map(|(slot, old)| Some((slot, old.approach(self.index + 1, sample)?)))?;
        let director = self.director.as_ref()?;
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
        Some(approach)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{Design, Environment, Exit, Kind, Side, build};
    use serde_json::json;

    #[test]
    fn island_return_uses_the_bound_post_and_survives_a_westbound_dismount() {
        for side in [Side::North, Side::South] {
            let design = Design {
                environment: Some(Environment::Island),
                kind: Kind::Shore,
                side,
                shape: Some([128; 8]),
                exit: Exit::Pass,
                ..Default::default()
            };
            let place = build(2, &design).unwrap();
            let post: [f32; 3] = serde::Deserialize::deserialize(
                &place.report["checks"]["native_corridor"]["start"],
            )
            .unwrap();
            assert_eq!(post[0], 607.);
            let site = Site {
                place,
                plan: Plan {
                    design,
                    ..Plan::default()
                },
                receipt: json!({"walk":{"index":2, "generation":30, "start":post}}),
            };
            let owned = NativeEncounter {
                index: 5,
                site: 2,
                generation: 30,
                commit: 53,
                landings: vec![post],
                placement: None,
                roster: None,
            };
            let driver = |x| Sample {
                tick: 600,
                pos: Some([x, 0., 4.]),
                in_vehicle: true,
                dead: false,
            };
            // The old turn is x=606. At 562.5 the Marine is still out of range.
            assert!(site.approach(5, &driver(562.5)).is_none());
            let approach = || site.approach(5, &driver(563.)).unwrap();
            let mut fresh = Sample {
                tick: 606,
                ..driver(561.)
            };
            for riding in [true, false] {
                fresh.in_vehicle = riding;
                assert!(ready(&site.place, &owned, &fresh, Some(approach())));
                assert!(!ready(&site.place, &owned, &fresh, None));
            }
            for wrong in [
                Approach {
                    visit: 6,
                    ..approach()
                },
                Approach {
                    site: 1,
                    ..approach()
                },
                Approach {
                    generation: 29,
                    ..approach()
                },
            ] {
                assert!(!ready(&site.place, &owned, &fresh, Some(wrong)));
            }
            for invalid in [
                Sample {
                    dead: true,
                    ..fresh
                },
                Sample { pos: None, ..fresh },
                Sample {
                    tick: 601 + MAX_GAP,
                    ..fresh
                },
                Sample {
                    pos: Some([535., 0., 4.]),
                    ..fresh
                },
                Sample {
                    tick: 640,
                    pos: Some([865., 0., 4.]),
                    ..fresh
                },
                Sample {
                    tick: 640,
                    pos: Some([608., 381., 2.5]),
                    ..fresh
                },
            ] {
                assert!(!ready(&site.place, &owned, &invalid, Some(approach())));
                assert!(!ready(&site.place, &owned, &invalid, None));
            }
            // A new local approach after a pause needs no old evidence.
            assert!(ready(&site.place, &owned, &driver(563.), None));
        }
    }
}
