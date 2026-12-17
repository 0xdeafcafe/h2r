//! Native objectives depend on the verified defender roster. The historical
//! pilot and empty traversal keep their timed controls.
use super::{CAPTURE_RADIUS, HOLD, Plan, Point, Zone, within};
use serde::{Deserialize, Serialize};

// Covers the checked landing and its ramp crest, excluding the yard below.
const SWEEP_RADIUS: f32 = 15.;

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

    fn pickup(&self, plan: &Plan) -> Point {
        plan.intel.unwrap_or_else(|| plan.point(self.current))
    }

    fn intel_available(&self, plan: &Plan, defenders: &[Point]) -> bool {
        plan.sequence == Sequence::Relay
            && self.secured.is_empty()
            && !defenders.iter().any(|&at| within(at, self.pickup(plan), CAPTURE_RADIUS))
    }

    /// Called only after a successful active roster sample. A native relay
    /// stores the carrier's salted unit handle so a respawn cannot deliver it.
    pub fn advance_native(
        &mut self,
        plan: &Plan,
        player: Option<(u32, Point)>,
        defenders: &[Point],
        award: impl FnOnce() -> Result<(), String>,
    ) -> Result<Option<Zone>, String> {
        if self.complete() {
            return Ok(None);
        }
        if self.holder.is_some() && self.holder != player.map(|(unit, _)| unit) {
            self.holder = None;
            self.current = plan.objective;
            self.secured.clear();
        }
        let Some((unit, at)) = player else {
            return Ok(None);
        };
        // A flank can win the pickup. Delivery and all other rewards still
        // require the entire roster to be clear.
        if !defenders.is_empty() && !self.intel_available(plan, defenders) {
            return Ok(None);
        }
        let reached = |zone| within(at, plan.point(zone), CAPTURE_RADIUS);
        let zone = match plan.sequence {
            Sequence::Single if within(at, plan.deck, SWEEP_RADIUS) => Zone::Deck,
            Sequence::Single => return Ok(None),
            Sequence::Either if reached(self.current.other()) => self.current.other(),
            Sequence::Relay if self.secured.is_empty() => {
                let radius = if plan.intel.is_some() { 1.2 } else { CAPTURE_RADIUS };
                if !within(at, self.pickup(plan), radius) { return Ok(None); }
                let pickup = self.current;
                self.holder = Some(unit);
                self.secured.push(pickup);
                self.current = pickup.other();
                return Ok(Some(pickup));
            }
            _ if !reached(self.current) => return Ok(None),
            _ => self.current,
        };
        award()?;
        self.current = zone;
        self.secured.push(zone);
        self.held = HOLD;
        Ok(Some(zone))
    }

    pub fn notification(&self, native: bool, zone: Zone) -> &'static str {
        match (native, self.complete(), zone) {
            (true, true, _) => "Objective complete. Overshield online.",
            (true, false, Zone::Yard) => "Intel recovered. Deliver to the upper deck.",
            (true, false, Zone::Deck) => "Intel recovered. Deliver to the yard.",
            (false, true, _) => "Control secured. Overshield online.",
            (false, false, Zone::Yard) => "Yard secured. Hold the upper deck.",
            (false, false, Zone::Deck) => "Upper deck secured. Hold the yard.",
        }
    }

    // Follow only the local leg of the verified walk. A player on the
    // original ramp, a different floor or a flank keeps the final marker.
    #[cfg(any(test, feature = "rules"))]
    pub(super) fn turn(plan: &Plan, pos: Option<Point>) -> Option<(&'static str, Point)> {
        let walk = plan.guide_walk.as_deref()?;
        let p = pos?;
        let (leg, d, at_end) = walk
            .windows(2)
            .enumerate()
            .map(|(i, pair)| {
                let [a, b] = [pair[0], pair[1]];
                let dot: f32 = (0..3).map(|k| (p[k] - a[k]) * (b[k] - a[k])).sum();
                let t = (dot / super::distance2(a, b)).clamp(0., 1.);
                let q = std::array::from_fn(|k| a[k] + t * (b[k] - a[k]));
                (i, super::distance2(p, q), t >= 1.)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        let label = if plan.sequence == Sequence::Relay {
            "Stores"
        } else {
            "Ramp"
        };
        if d > 1.5 * 1.5 {
            // The island's dismount is on the pier, off the main road.
            if plan.optional_challenge() && plan.yard[1] != 0. {
                let approaching = p[0] < plan.yard[0] && p[1].abs() <= 3.;
                let on_pier = (p[0] - plan.yard[0]).abs() <= 1.5
                    && p[1] * plan.yard[1].signum() <= plan.yard[1].abs()
                    && p[1] * plan.yard[1].signum() >= -1.5
                    && (p[2] - plan.yard[2]).abs() <= 1.5;
                return (approaching || on_pier).then_some(("Pier", plan.yard));
            }
            // A straight approach down the road meets the foot of the
            // ramp or loading turn side-on, outside the diagonal guide.
            if (plan.yard[0]..=walk[1][0] + 0.55).contains(&p[0])
                && p[1].abs() <= 1.5 && (p[2] - plan.yard[2]).abs() <= 1.5
            {
                return Some((label, walk[1]));
            }
            return (p[0] < plan.yard[0] && p[1].abs() <= 3.).then_some(("Yard", plan.yard));
        }
        let next = leg + 1 + usize::from(at_end || super::distance2(p, walk[leg + 1]) <= 0.55 * 0.55);
        (next < walk.len() - 1).then(|| (label, walk[next]))
    }

    #[cfg(feature = "rules")]
    pub fn native_guidance(
        &self,
        plan: &Plan,
        pos: Option<Point>,
        defenders: &[Point],
    ) -> crate::hud_kit::IncursionObjective {
        let optional = plan.optional_challenge();
        if optional && self.complete() {
            // The award notification is transient. Keep only the Merit
            // counter so the player can explore without a compulsory exit.
            return crate::hud_kit::IncursionObjective {
                merit: None,
                text: "",
                targets: [None; 2],
                capture: None,
            };
        }
        let cue = |ordinary, challenge| if optional { challenge } else { ordinary };
        let origin = pos.unwrap_or(plan.deck);
        let turn = Self::turn(plan, pos);
        let pickup = turn.unwrap_or(("Intel", self.pickup(plan)));
        let ascent = turn.unwrap_or(("Upper deck", plan.deck));
        let (text, at, alternative) = if self.complete() {
            ("Proceed to the exit", ("Exit", plan.exit), None)
        } else if let Some(&nearest) = defenders
            .iter()
            .min_by(|&&a, &&b| super::distance2(origin, a).total_cmp(&super::distance2(origin, b)))
        {
            if defenders.len() > 2 && plan.native.is_some() {
                let (text, marker) = match plan.sequence {
                    Sequence::Relay if self.secured.is_empty() => (
                        cue(
                            "Breach the stores - take the intel",
                            "Optional - Take the intel",
                        ),
                        pickup,
                    ),
                    Sequence::Relay => (
                        cue(
                            "Protect the intel - secure the route",
                            "Optional - Clear the defenders",
                        ),
                        match self.current {
                            Zone::Yard => ("Yard", plan.yard),
                            Zone::Deck => ("Upper deck", plan.deck),
                        },
                    ),
                    Sequence::Single => (
                        cue("Secure the upper deck", "Optional - Secure the upper deck"),
                        ascent,
                    ),
                    Sequence::Either => (
                        cue(
                            "Clear the extraction zone",
                            "Optional - Clear the defenders",
                        ),
                        ("Yard", plan.yard),
                    ),
                };
                return crate::objective_hud::incursion(text, pos, marker, None, None);
            }
            let text = if self.intel_available(plan, defenders) {
                return crate::objective_hud::incursion(
                    cue(
                        "Flank the defenders - take the intel",
                        "Optional - Take the intel",
                    ),
                    pos,
                    pickup,
                    Some(("Defender", nearest)),
                    None,
                );
            } else if !self.secured.is_empty() {
                cue(
                    "Protect the intel - clear the defenders",
                    "Optional - Clear the defenders",
                )
            } else if defenders.len() == 1 {
                cue(
                    "Eliminate the last defender",
                    "Optional - Defeat the last defender",
                )
            } else {
                cue("Eliminate the defenders", "Optional - Clear the defenders")
            };
            (text, ("Defender", nearest), None)
        } else {
            match plan.sequence {
                Sequence::Relay if self.secured.is_empty() => (
                    cue("Recover the intel", "Optional - Recover the intel"),
                    pickup,
                    None,
                ),
                Sequence::Relay => {
                    let label = if self.current == Zone::Yard {
                        "Yard"
                    } else {
                        "Upper deck"
                    };
                    (
                        cue("Deliver the intel", "Optional - Deliver the intel"),
                        (label, plan.point(self.current)),
                        None,
                    )
                }
                Sequence::Either => (
                    cue(
                        "Reach either extraction point",
                        "Optional - Reach the yard or deck",
                    ),
                    ("Yard", plan.yard),
                    Some(("Upper deck", plan.deck)),
                ),
                Sequence::Single => (
                    cue("Sweep the upper deck", "Optional - Sweep the upper deck"),
                    ascent,
                    None,
                ),
            }
        };
        crate::objective_hud::incursion(text, pos, at, alternative, None)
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

impl Objective {
    // Without a registered flag, the stores route supplies a virtual carry.
    // Require a deliberate pickup and bind it to the same salted unit as a
    // normal intel relay. Extraction can outrun surviving pursuit.
    #[cfg(any(feature = "rules", test))]
    pub fn relic_carrier(
        &self,
        plan: &Plan,
        player: Option<(u32, Point)>,
        action: bool,
        contested: bool,
    ) -> bool {
        player.is_some_and(|(unit, at)| {
            self.holder == Some(unit)
                || (self.holder.is_none() && action && !contested
                    && within(at, self.pickup(plan), 1.2))
        })
    }

    pub fn finish(&mut self, zone: Zone, award: impl FnOnce() -> Result<(), String>) -> Result<Option<Zone>, String> {
        if self.complete() { return Ok(None); }
        award()?;
        self.current = zone;
        self.secured.push(zone);
        self.held = HOLD;
        Ok(Some(zone))
    }

    pub fn advance_flag(
        &mut self,
        player: Option<(u32, Point)>,
        carrying: bool,
        yard: crate::markers_world::IncursionMarker,
        award: impl FnOnce() -> Result<(), String>,
    ) -> Result<Option<Zone>, String> {
        if self.complete() { return Ok(None); }
        let Some((unit, at)) = player.filter(|_| carrying) else {
            self.holder = None;
            self.current = Zone::Deck;
            self.secured.clear();
            return Ok(None);
        };
        if self.holder != Some(unit) {
            self.holder = Some(unit);
            self.current = Zone::Yard;
            self.secured = vec![Zone::Deck];
            return Ok(Some(Zone::Deck));
        }
        if yard.contains(at) { self.finish(Zone::Yard, award) } else { Ok(None) }
    }
}

#[test]
fn flag_return_requires_a_live_carrier_and_the_correct_floor() {
    use crate::markers_world::{IncursionMarker, IncursionKind};
    let home = [1.,2.,3.];
    let yard = IncursionMarker { kind: IncursionKind::FlagReturn, at: home, team: Some(0), radius: 3. };
    let mut o = Objective::new(Zone::Deck);
    let never = || panic!("unexpected reward");
    assert_eq!(o.advance_flag(Some((1, home)), false, yard, never).unwrap(), None);
    assert_eq!(o.advance_flag(Some((1, home)), true, yard, never).unwrap(), Some(Zone::Deck));
    o.advance_flag(None, true, yard, never).unwrap();
    assert!(o.secured.is_empty());
    o.advance_flag(Some((2, home)), true, yard, never).unwrap();
    o.advance_flag(Some((2, home)), false, yard, never).unwrap();
    assert!(o.secured.is_empty());
    o.advance_flag(Some((2, home)), true, yard, never).unwrap();
    o.advance_flag(Some((3, home)), true, yard, never).unwrap();
    o.advance_flag(Some((3, [1.,2.,1.])), true, yard, never).unwrap();
    assert!(!o.complete());
    assert_eq!(o.advance_flag(Some((3, home)), true, yard, || Ok(())).unwrap(), Some(Zone::Yard));
    assert_eq!(o.advance_flag(Some((3, home)), true, yard, never).unwrap(), None);
}
