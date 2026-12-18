//! Translate a verified roster into a rules sample. The host checks the
//! living operator's mapped Action input after the script confirms the kill.
use super::{Plan, Point, Sequence};
use crate::markers_world::{self, IncursionKind as Kind, IncursionMarker as Marker};
use serde::{Deserialize, Serialize};

mod protect;

#[derive(Debug, Copy, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Activity {
    Hill,
    Territory,
    Officer,
    Stores,
    Protect,
    Controls,
    Relic,
}

impl super::Encounter {
    // The first active tick knows whether a relay registered a real flag.
    // A pickup or award on that tick takes precedence over this invitation.
    pub(super) fn challenge_cue(&self, started: bool, flag: bool) -> Option<&'static str> {
        if !started || self.stopped || self.complete() || !self.plan.optional_challenge() {
            return None;
        }
        Some(match self.plan.activity {
            Some(Activity::Hill) => "Route open. Defeat two guards from the hill for Merit.",
            Some(Activity::Territory) => "Route open. Hold territory as two guards fall for Merit.",
            Some(Activity::Officer) => "Route open. Kill the marked officer for Merit.",
            Some(Activity::Stores) => "Route open. Defeat the guards assigned to stores for Merit.",
            Some(Activity::Protect) => "Route open. Protect the Marine from the strike team for Merit.",
            Some(Activity::Controls) => {
                "Route open. Kill the officer and use the controls for Merit."
            }
            Some(Activity::Relic) => "Route open. Carry the relic back to the yard for Merit.",
            None => match self.plan.sequence {
                Sequence::Single => "Route open. Clear the garrison and secure the deck for Merit.",
                Sequence::Either => "Route open. Clear the garrison and extract for Merit.",
                Sequence::Relay if flag => "Route open. Return the flag to the yard for Merit.",
                Sequence::Relay => "Route open. Clear guards and deliver the intel for Merit.",
            },
        })
    }
}

impl Activity {
    pub fn compatible(self, plan: &Plan) -> bool {
        plan.optional_challenge()
            && plan.squad_size >= 6
            && match self {
                Self::Territory => plan.sequence == Sequence::Either,
                Self::Protect => {
                    plan.deck[1].abs() == 56.
                        && plan.squad_size >= 12
                        && plan.sequence == Sequence::Single
                        && plan.objective == super::Zone::Deck
                }
                Self::Relic => {
                    plan.deck[1].abs() == 56.
                        && plan.sequence == Sequence::Relay
                        && plan.objective == super::Zone::Deck
                        && plan.intel.is_some()
                }
                Self::Controls => {
                    plan.deck[1].abs() == 48.
                        && plan.sequence == Sequence::Single
                        && plan.objective == super::Zone::Deck
                }
                _ => plan.sequence == Sequence::Single,
            }
    }
}

// sim_seats::builder::publish copies the mapped interaction word into
// the local control block +8 each tick. The script action latch is sticky
// and would let a single press operate a console much later.
#[cfg(any(feature = "rules", test))]
pub(super) fn action_held(m: &dyn guest_layout::GuestMemory, b: super::Body) -> bool {
    use crate::touch_glue::{PC_HEADER, PLAYER_CONTROL};
    let Some(block) = m
        .u32(PLAYER_CONTROL)
        .ok()
        .filter(|&p| p != 0)
        .and_then(|p| p.checked_add(PC_HEADER))
    else {
        return false;
    };
    // body() selects local user zero. A vehicle cannot operate the console.
    b.body.parent(m).ok() == Some(None)
        && m.u32(block).ok() == Some(b.unit)
        && block
            .checked_add(8)
            .and_then(|at| m.u16(at).ok())
            .is_some_and(|flags| flags & 1 != 0)
}

fn area(plan: &Plan, territory: bool) -> Marker {
    let site = plan.native.and_then(|n| n.site).unwrap_or(plan.index as u8);
    let [x, y, z] = plan.deck;
    Marker {
        kind: if territory {
            Kind::Territory(site - 1)
        } else {
            Kind::Hill
        },
        at: [x - 5., y, z],
        radius: 4.,
        team: None,
    }
}

// Original garrison slots stay fixed throughout a visit. A dead actor can
// leave the scene entirely or slide into the marker later. Only a transition
// from a living contestant to a casualty establishes a local loss.
#[derive(Default, Serialize)]
pub(super) struct Contest {
    #[serde(skip)]
    near: [bool; agent::hot::region::MAX_DEFENDERS + 1],
    local_losses: u8,
}

#[cfg(any(feature = "rules", test))]
impl Contest {
    pub(super) fn sample(
        &mut self,
        at: Point,
        defenders: impl Iterator<Item = (usize, bool, Point)>,
    ) -> bool {
        let mut next = [false; agent::hot::region::MAX_DEFENDERS + 1];
        for (i, alive, position) in defenders {
            if alive {
                next[i] = super::distance2(at, position) <= 24. * 24.;
            } else if self.near[i] {
                self.local_losses += 1;
            }
        }
        self.near = next;
        self.near.contains(&true)
    }
}

#[derive(Default, Serialize)]
pub(super) struct State {
    #[serde(skip_serializing_if = "Option::is_none")]
    contest: Option<Contest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    defense: Option<protect::Defense>,
    pub progress: u32,
    pub goal: u32,
    pub occupied: bool,
    pub contested: bool,
    pub target: Option<Point>,
    pub flag: bool,
    pub acknowledged: bool,
    pub unlocked: bool,
    pub pursuit_requested: bool,
    #[serde(skip)]
    operator: Option<(u32, u64)>,
    #[serde(skip)]
    published: bool,
}

impl State {
    pub fn clear(&mut self) {
        if self.published {
            markers_world::publish_incursion(Vec::new());
            self.published = false;
        }
    }

    pub fn show_flag(&mut self, plan: &Plan, home: u8, at: Point, physical: bool) -> Marker {
        self.flag = physical;
        self.target = Some(at);
        let yard = Marker {
            kind: Kind::FlagReturn,
            at: plan.yard,
            team: Some(home),
            radius: super::CAPTURE_RADIUS,
        };
        if !self.published {
            let stand = Marker {
                kind: Kind::FlagStand,
                at: plan.intel.expect("verified stores"),
                team: Some(u8::from(home == 0)),
                radius: 1.2,
            };
            markers_world::publish_incursion(vec![stand, yard]);
            self.published = true;
        }
        yard
    }

    // Losing the carrier resets the delivery leg. Repeated pickups cannot
    // summon more pursuit or make progress past a confirmed extraction.
    pub fn relic(&mut self, secured: &[super::Zone], yard: Point) -> bool {
        self.progress = secured.len() as u32;
        self.goal = 2;
        if !secured.is_empty() {
            self.target = Some(yard);
        }
        if secured == [super::Zone::Deck] && !self.pursuit_requested {
            self.pursuit_requested = true;
            return true;
        }
        false
    }

    #[cfg(any(feature = "rules", test))]
    fn controls(
        &mut self,
        deck: Point,
        officer: Option<Point>,
        confirmed: Option<bool>,
        player: Option<Point>,
        defenders: &[Point],
        action: Option<(u32, u64)>,
    ) -> bool {
        self.acknowledged = confirmed.is_some();
        self.unlocked = officer.is_none() && confirmed == Some(true);
        self.target = Some(officer.unwrap_or(deck));
        self.occupied = player.is_some_and(|at| super::within(at, deck, 1.2));
        self.contested = defenders
            .iter()
            .any(|&at| super::within(at, deck, super::CAPTURE_RADIUS));
        self.goal = 30;
        let Some((unit, tick)) =
            action.filter(|_| self.unlocked && self.occupied && !self.contested)
        else {
            self.operator = None;
            self.progress = 0;
            return false;
        };
        if self.operator != Some((unit, tick)) {
            self.progress = if self
                .operator
                .is_some_and(|(id, t)| id == unit && t.checked_add(1) == Some(tick))
            {
                (self.progress + 1).min(self.goal)
            } else {
                1
            };
            self.operator = Some((unit, tick));
        }
        self.progress == self.goal
    }

    #[cfg(feature = "rules")]
    pub fn sample(
        &mut self,
        task: Activity,
        plan: &Plan,
        crew: &super::native::Native,
        player: Option<Point>,
        defenders: &[Point],
        action: Option<(u32, u64)>,
    ) -> bool {
        use crate::rules::feature::{incursion_control, incursion_target};
        let result = match task {
            Activity::Protect => {
                return self.protect(crew.defense(), player, |remaining, total| {
                    incursion_target(plan.index, remaining, total)
                });
            }
            Activity::Controls => {
                let officer = crew.officer();
                let confirmed = incursion_target(plan.index, u8::from(officer.is_some()), 1);
                return self.controls(plan.deck, officer, confirmed, player, defenders, action);
            }
            Activity::Relic => return false, // The carrier route owns both relic legs.
            Activity::Hill | Activity::Territory => {
                let territory = task == Activity::Territory;
                let marker = area(plan, territory);
                if !self.published {
                    markers_world::publish_incursion(vec![marker]);
                    self.published = true;
                }
                self.target = Some(marker.at);
                self.occupied = player.is_some_and(|at| marker.contains(at));
                let contest = self.contest.get_or_insert_with(Contest::default);
                self.contested = crew.contest(contest, marker.at);
                let alive = defenders.len() as u8;
                incursion_control(
                    plan.index,
                    territory,
                    self.occupied,
                    self.contested,
                    alive,
                    crew.assigned() - alive,
                    contest.local_losses,
                )
            }
            Activity::Officer | Activity::Stores => {
                let (remaining, total) = if task == Activity::Officer {
                    self.target = crew.officer();
                    (u8::from(self.target.is_some()), 1)
                } else {
                    let intent = plan.native.expect("verified native plan");
                    let site = intent.site.unwrap_or(plan.index as u8);
                    if self.target.is_none() {
                        self.target =
                            agent::hot::region::environment::route(site, plan.deck[1] as i32)
                                .and_then(|route| route.intel.last().copied());
                    }
                    let total = (0..usize::from(plan.squad_size))
                        .filter(|&i| agent::hot::region::defender_surface(i) == 4)
                        .count();
                    (crew.stores_alive() as u8, total as u8)
                };
                incursion_target(plan.index, remaining, total)
                    .map(|won| (u32::from(total - remaining), u32::from(total), won))
            }
        };
        self.acknowledged = result.is_some();
        let Some((progress, goal, earned)) = result else {
            return false;
        };
        self.progress = progress;
        self.goal = goal;
        earned && player.is_some()
    }

    #[cfg(feature = "rules")]
    pub fn guidance(
        &self,
        plan: &Plan,
        pos: Option<Point>,
        carrying: bool,
    ) -> Option<crate::hud_kit::IncursionObjective> {
        if plan.activity == Some(Activity::Protect) {
            return self.protection_guidance(pos);
        }
        let (text, label, at) = if plan.activity == Some(Activity::Relic) {
            if carrying {
                ("Optional - Extract the relic", "Extraction", plan.yard)
            } else if self.flag {
                ("Optional - Take the relic", "Relic", self.target?)
            } else if self.contested {
                ("Optional - Clear the relic guards", "Relic", self.target?)
            } else {
                (
                    "Optional - Press Action to take relic",
                    "Relic",
                    self.target?,
                )
            }
        } else if self.flag {
            if carrying {
                ("Optional - Return the flag", "Return", plan.yard)
            } else {
                ("Optional - Take the flag", "Flag", self.target?)
            }
        } else {
            let (text, label) = match plan.activity? {
                Activity::Hill => ("Optional - Fight inside the hill", "Hill"),
                Activity::Territory => ("Optional - Fight for control", "Territory"),
                Activity::Officer => ("Optional - Eliminate the officer", "Officer"),
                Activity::Stores => ("Optional - Clear the stores", "Stores"),
                Activity::Controls if !self.unlocked => {
                    ("Optional - Defeat the officer", "Officer")
                }
                Activity::Controls if self.contested => {
                    ("Optional - Clear the controls", "Controls")
                }
                Activity::Controls => ("Optional - Hold Action to activate", "Controls"),
                Activity::Protect | Activity::Relic => unreachable!("dedicated guidance above"),
            };
            (text, label, self.target.unwrap_or(plan.deck))
        };
        let meter = (self.goal > 0).then_some((self.progress as i32, self.goal as i32));
        Some(crate::objective_hud::incursion(
            text,
            pos,
            (label, at),
            None,
            meter,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Objective, Zone, body};
    use super::*;
    use agent::hot::region::{environment, profile};
    use serde_json::json;

    #[test]
    fn a_distant_casualty_cannot_borrow_a_local_guards_contest() {
        let at = [630., 56., 10.];
        let edge = [606., 56., 10.];
        let outside = [605., 56., 10.];
        let mut fight = Contest::default();
        let mut observe = |rows: [(usize, bool, Point); 3]| {
            (fight.sample(at, rows.into_iter()), fight.local_losses)
        };
        assert_eq!(observe([(1, true, at), (2, true, outside), (3, true, edge)]), (true, 0));
        // A body carried into the radius cannot score. The third guard retreats.
        assert_eq!(observe([(1, true, at), (2, false, at), (3, true, outside)]), (true, 0));
        assert_eq!(observe([(1, true, at), (2, false, at), (3, false, outside)]), (true, 0));
        // The last contestant falls and slides out of the radius.
        for _ in 0..3 {
            assert_eq!(observe([(1, false, outside), (2, false, at), (3, false, outside)]), (false, 1));
        }
    }

    fn site(offset: i32, task: Activity) -> Plan {
        let route = environment::route(1, offset).unwrap();
        let (turn, floor, rise) = profile(offset).unwrap();
        let foot = 224. + turn;
        let mut plan: Plan = serde_json::from_value(json!({
            "epoch":1, "index":1, "activity":task, "traversal":true, "squad_size":6,
            "target":"yard", "objective":"deck", "exit":[480,0,4],
            "yard":route.outbound[0], "deck":route.outbound.last().unwrap(),
            "to_deck":route.outbound, "native":{
                "commit":4, "generation":1, "start":[foot+1.,offset,floor],
                "deck":[foot+52.,offset,floor+rise]
            }
        }))
        .unwrap();
        if task == Activity::Relic {
            plan.sequence = Sequence::Relay;
            plan.intel = route.intel.last().copied();
            plan.guide_walk = Some(route.intel);
        }
        if task == Activity::Protect {
            plan.squad_size = 12;
        }
        plan
    }

    #[test]
    fn optional_start_names_the_activity_and_fits_the_native_message() {
        use super::super::Encounter;
        use Activity::*;

        for (task, action) in [
            (Hill, "Defeat two guards from the hill"),
            (Territory, "Hold territory as two guards fall"),
            (Officer, "Kill the marked officer"),
            (Stores, "Defeat the guards assigned to stores"),
            (Protect, "Protect the Marine from the strike team"),
            (Controls, "Kill the officer and use the controls"),
            (Relic, "Carry the relic back to the yard"),
        ] {
            let mut plan = site(if task == Controls { -48 } else { 56 }, task);
            if task == Territory {
                plan.sequence = Sequence::Either;
            }
            assert!(task.compatible(&plan));
            assert_eq!(plan.start_cue(), None);
            let encounter = Encounter::new(plan, 1, 0);
            for flag in [false, true] {
                let cue = encounter.challenge_cue(true, flag).unwrap();
                assert_eq!(cue, format!("Route open. {action} for Merit."));
                crate::hud_kit::note_fits(0, cue).unwrap();
            }
        }
    }

    #[test]
    fn optional_sequence_cue_uses_the_live_pickup_only_on_activation() {
        use super::super::{Encounter, HOLD};

        for (sequence, flag, action) in [
            (
                Sequence::Single,
                false,
                "Clear the garrison and secure the deck",
            ),
            (Sequence::Either, false, "Clear the garrison and extract"),
            (Sequence::Relay, true, "Return the flag to the yard"),
            (Sequence::Relay, false, "Clear guards and deliver the intel"),
        ] {
            let mut plan = site(
                -56,
                if sequence == Sequence::Relay {
                    Activity::Relic
                } else {
                    Activity::Officer
                },
            );
            plan.sequence = sequence;
            plan.activity = None;
            assert_eq!(plan.start_cue(), None);
            let mut encounter = Encounter::new(plan, 1, 0);
            assert_eq!(encounter.challenge_cue(false, flag), None);
            let cue = encounter.challenge_cue(true, flag).unwrap();
            assert_eq!(cue, format!("Route open. {action} for Merit."));
            crate::hud_kit::note_fits(0, cue).unwrap();
            encounter.stopped = true;
            assert_eq!(encounter.challenge_cue(true, flag), None);
            encounter.stopped = false;
            encounter.objective.held = HOLD;
            assert_eq!(encounter.challenge_cue(true, flag), None);
        }
    }

    #[test]
    fn required_traversal_and_pilot_keep_their_start_cues() {
        let mut plan = site(56, Activity::Officer);
        plan.activity = None;
        plan.deck[1] = 23.;
        assert_eq!(plan.start_cue(), Some("Incursion. Securing the crossing."));
        plan.native = None;
        assert_eq!(plan.start_cue(), Some("Incursion traversal. No patrols."));
        plan.traversal = false;
        assert_eq!(plan.start_cue(), Some("Patrol inbound to the yard"));
        plan.target = Zone::Deck;
        assert_eq!(plan.start_cue(), Some("Patrol inbound to the upper deck"));
    }

    #[cfg(feature = "rules")]
    #[test]
    fn both_banks_require_the_right_route_and_first_objective() {
        for sign in [-1, 1] {
            for (offset, task) in [(48, Activity::Controls), (56, Activity::Relic)] {
                let mut p = site(sign * offset, task);
                p.check().unwrap();
                p.objective = Zone::Yard;
                assert!(p.check().is_err());
                p.objective = Zone::Deck;
                p.sequence = Sequence::Either;
                assert!(p.check().is_err());
            }
        }
        let mut p = site(56, Activity::Relic);
        p.intel = Some(p.deck);
        assert!(p.check().is_err());
        p.intel = None;
        assert!(p.check().is_err());
        assert!(site(48, Activity::Relic).check().is_err());
        assert!(site(56, Activity::Controls).check().is_err());
    }

    #[cfg(feature = "rules")]
    #[test]
    fn a_physical_relic_tracks_the_drop_and_requests_pursuit_on_first_carry_only() {
        let p = site(-56, Activity::Relic);
        let pickup = p.intel.unwrap();
        let dropped = [pickup[0] - 4., pickup[1], pickup[2]];
        let yard = Marker {
            kind: Kind::FlagReturn,
            at: p.yard,
            team: Some(0),
            radius: super::super::CAPTURE_RADIUS,
        };
        let mut goal = Objective::new(Zone::Deck);
        let mut s = State {
            flag: true,
            ..State::default()
        };
        for (i, (at, ours)) in [
            (pickup, false),
            (pickup, true),
            (dropped, true),
            (dropped, false),
            (dropped, true),
            (p.yard, true),
        ]
        .into_iter()
        .enumerate()
        {
            s.target = Some(at);
            goal.advance_flag(Some((1, at)), ours, yard, || Ok(()))
                .unwrap();
            assert_eq!(s.relic(&goal.secured, p.yard), i == 1);
            if !goal.complete() {
                let cue = s.guidance(&p, Some(at), !goal.secured.is_empty()).unwrap();
                let target = cue.targets[0].unwrap();
                assert_eq!(target.at, if ours { p.yard } else { at });
                assert_eq!(target.label, if ours { "Extraction" } else { "Relic" });
            }
        }
        assert!(goal.complete());
        assert!(s.pursuit_requested);
    }

    #[cfg(feature = "rules")]
    #[test]
    fn controls_hud_switches_from_the_officer_to_the_console() {
        let p = site(48, Activity::Controls);
        let mut s = State::default();
        s.controls(p.deck, Some(p.yard), Some(false), Some(p.deck), &[], None);
        let cue = s.guidance(&p, Some(p.deck), false).unwrap();
        assert_eq!(cue.targets[0].unwrap().at, p.yard);
        s.controls(p.deck, None, Some(true), Some(p.deck), &[], Some((1, 1)));
        let cue = s.guidance(&p, Some(p.deck), false).unwrap();
        assert_eq!(cue.targets[0].unwrap().at, p.deck);
        assert!(cue.text.contains("Hold Action"));
        assert!(cue.capture.is_some());
    }

    #[test]
    fn action_uses_the_mapped_button_and_current_on_foot_unit() {
        use crate::touch_glue::{PC_HEADER, PLAYER_CONTROL};
        let (mut m, human, _) = super::super::tests::roster(None);
        let b = body(&m, None).unwrap();
        let block = 0x30000 + PC_HEADER;
        m.put_u32(PLAYER_CONTROL, 0x30000)
            .put_u32(0x30004, 1)
            .put_u32(block, b.unit)
            .put_u16(block + 8, 2);
        assert!(!action_held(&m, b));
        m.put_u16(block + 8, 1);
        assert!(action_held(&m, b));
        m.put_u32(block, b.unit ^ (1 << 16));
        assert!(!action_held(&m, b));
        m.put_u32(block, b.unit);
        human
            .set_parent(&mut m, Some(guest_layout::DatumHandle(0x1234_0002)))
            .unwrap();
        assert!(!action_held(&m, b));
    }

    #[test]
    fn controls_require_the_officer_receipt_and_one_uninterrupted_action_hold() {
        let mut s = State::default();
        let deck = [100., 48., -0.5];
        for t in 0..90 {
            let press = Some((1, t));
            assert!(!s.controls(deck, Some(deck), Some(false), Some(deck), &[], press));
            assert!(!s.controls(deck, None, None, Some(deck), &[], press));
            assert!(!s.controls(deck, None, Some(true), Some(deck), &[], None));
            assert!(!s.controls(deck, None, Some(true), Some(deck), &[deck], press));
            assert!(!s.controls(deck, None, Some(true), Some([100., 48., -4.]), &[], press));
        }
        assert_eq!(s.progress, 0);
        let mut press =
            |unit, tick| s.controls(deck, None, Some(true), Some(deck), &[], Some((unit, tick)));
        for t in 90..119 {
            assert!(!press(1, t));
            assert!(!press(1, t));
        }
        assert!(!press(2, 119));
        for t in 121..150 {
            assert!(!press(2, t));
        }
        assert!(press(2, 150));
        assert_eq!(s.progress, s.goal);
    }

    #[test]
    fn fallback_relic_requires_action_then_the_same_carrier_and_requests_pursuit_once() {
        let p = site(56, Activity::Relic);
        let pickup = p.intel.unwrap();
        let yard = Marker {
            kind: Kind::FlagReturn,
            at: p.yard,
            team: Some(0),
            radius: super::super::CAPTURE_RADIUS,
        };
        let mut goal = Objective::new(Zone::Deck);
        let mut state = State::default();
        let never = || panic!("unexpected reward");
        let at = Some((1, pickup));
        assert!(!goal.relic_carrier(&p, at, false, false));
        assert!(!goal.relic_carrier(&p, at, true, true));
        assert!(!goal.relic_carrier(&p, Some((1, p.yard)), true, false));
        assert!(goal.relic_carrier(&p, at, true, false));
        goal.advance_flag(at, true, yard, never).unwrap();
        assert!(state.relic(&goal.secured, p.yard));
        assert_eq!(state.progress, 1);
        let next = Some((2, p.yard));
        assert!(!goal.relic_carrier(&p, next, false, false));
        goal.advance_flag(next, false, yard, never).unwrap();
        assert!(!state.relic(&goal.secured, p.yard));
        assert_eq!(state.progress, 0);
        let again = Some((2, pickup));
        assert!(goal.relic_carrier(&p, again, true, false));
        goal.advance_flag(again, true, yard, never).unwrap();
        assert!(!state.relic(&goal.secured, p.yard));
        assert!(goal.relic_carrier(&p, next, false, true));
        assert!(
            goal.advance_flag(next, true, yard, || Err("failed award".into()))
                .is_err()
        );
        assert!(!goal.complete());
        assert_eq!(
            goal.advance_flag(next, true, yard, || Ok(())).unwrap(),
            Some(Zone::Yard)
        );
        assert!(!state.relic(&goal.secured, p.yard));
        assert_eq!(state.progress, 2);
        assert!(goal.complete());
    }
}
