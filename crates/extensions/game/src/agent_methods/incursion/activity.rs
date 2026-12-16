//! Translate a verified roster into a rules sample. The same volume drives
//! capture and the game-type marker. The script owns progress across ticks.
use super::{Plan, Point, Sequence};
use crate::markers_world::{self, IncursionKind as Kind, IncursionMarker as Marker};
use serde::{Deserialize, Serialize};

#[derive(Debug, Copy, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Activity {
    Hill,
    Territory,
    Officer,
    Stores,
}

impl Activity {
    pub fn compatible(self, plan: &Plan) -> bool {
        plan.optional_challenge()
            && plan.squad_size >= 6
            && plan.sequence
                == if self == Self::Territory {
                    Sequence::Either
                } else {
                    Sequence::Single
                }
    }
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

#[derive(Default, Serialize)]
pub(super) struct State {
    pub progress: u32,
    pub goal: u32,
    pub occupied: bool,
    pub contested: bool,
    pub target: Option<Point>,
    pub flag: bool,
    pub acknowledged: bool,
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

    pub fn show_flag(&mut self, plan: &Plan, home: u8, at: Point) -> Marker {
        self.flag = true;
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

    #[cfg(feature = "rules")]
    pub fn sample(
        &mut self,
        task: Activity,
        plan: &Plan,
        crew: &super::native::Native,
        player: Option<Point>,
        defenders: &[Point],
    ) -> bool {
        use crate::rules::feature::{incursion_control, incursion_target};
        let result = match task {
            Activity::Hill | Activity::Territory => {
                let territory = task == Activity::Territory;
                let marker = area(plan, territory);
                if !self.published {
                    markers_world::publish_incursion(vec![marker]);
                    self.published = true;
                }
                self.target = Some(marker.at);
                self.occupied = player.is_some_and(|at| marker.contains(at));
                self.contested = defenders
                    .iter()
                    .any(|&at| super::distance2(at, marker.at) <= 24. * 24.);
                let alive = defenders.len() as u8;
                incursion_control(
                    plan.index,
                    territory,
                    self.occupied,
                    self.contested,
                    alive,
                    plan.squad_size - alive,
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
        let (text, label, at) = if self.flag {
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
