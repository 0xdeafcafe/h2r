//! Translate decision-layer priorities into the existing pad and navigation actions.

use super::*;
use crate::brain::Me;
use crate::decisions::{Intent, supplies::Trip};

impl Mind {
    pub(super) fn decide(
        &mut self,
        p: &Perception,
        me: Me,
        seen: &[Seen],
        map: Option<&MapData>,
    ) -> (Option<Goal>, Intent) {
        // An outside order (rules-world-api.md, "Bots") is the goal while
        // it stands, in place of the co-op campaign's, Firefight's, a
        // script's goals' and the objective's.
        // A co-op Clanker's (crate::coop) holds it around the people it
        // assists; Firefight's (crate::firefight) near its home base.
        let weights = self.profile_weights();
        let coop = self.coop.plan(p, &me, weights);
        let firefight = self.firefight.plan(p, &me, weights, seen);
        let ordered = self.decisions.ordered_goal(p).or(coop).or(firefight);
        let goal = ordered.or_else(|| {
            // A rules script's places for the bot's team are its objective
            // while there are any (objective::script), planned as a retail
            // objective's are.
            let temper = objective::Temper::from(self.decisions.personality);
            if let Some(g) = objective::script::plan(&p.goals, &me, &p.others, p.teams, temper) {
                return Some(g);
            }
            let o = p.objective.as_ref()?;
            let others = juggernaut_quarry(o, seen, &p.others);
            // Flags and bombs out of view are remembered or presumed at
            // their spawn (objective::belief): the plan works from that.
            let lean = objective::Lean::of(&self.decisions.personality);
            let sees = |at: Vec3| crate::perceive::in_view(me, at, CHEST, map);
            match self.objective_belief.know(o, &me, p.tick, lean, &sees) {
                Some((known, outlook)) => {
                    let goal = objective::plan_with(
                        &known,
                        &me,
                        others,
                        p.teams,
                        &outlook,
                        objective::Temper::from(self.decisions.personality),
                    );
                    let take = matches!(goal, Some(Goal::Go(at))
                        if known.items.iter().any(|i| i.carrier.is_none() && i.position == at));
                    self.objective_belief
                        .pursue(goal, take, me.position, self.stuck.repaths, p.tick);
                    goal
                }
                None => objective::plan_with(
                    o,
                    &me,
                    others,
                    p.teams,
                    &objective::Outlook::default(),
                    objective::Temper::from(self.decisions.personality),
                ),
            }
        });
        // Once a tick: a repeated frame returns the last pad before this.
        if let Some(map) = map {
            self.decisions.map.familiarize(
                map,
                p.tick,
                crate::decisions::awareness(self.skill),
                self.decisions.personality.caution,
            );
        }
        self.decisions.observe(p, me, map);
        let mut intent = self.decisions.decide(
            &Fight {
                p,
                me,
                seen,
                skill: self.skill,
                goal,
                map,
            },
            self.target.map(|(id, _)| id),
        );
        if goal.is_none()
            && intent.chosen.is_some()
            && !self.recovering
            && self.decisions.posture != Posture::Withdraw
            && let Some(pad) = self.decisions.map.due(me, p.tick, self, map, Trip::Contest)
        {
            intent.anchor = Some((pad, crate::nav::REACHED));
        }
        (goal, intent)
    }

    pub(super) fn choose_activity(
        &mut self,
        p: &Perception,
        me: Me,
        goal: Option<Goal>,
        intent: &Intent,
        calm: bool,
        map: Option<&MapData>,
    ) {
        if self.decisions.posture == Posture::Press && !self.fight.wants_cover {
            // Close to the near end of the usable band, even with a power gun.
            let (near, far) = self.fight.band;
            self.fight.band.1 = (near + 1.5).min(far);
        }
        self.doing = match (intent.chosen, self.kit, goal) {
            (_, _, Some(Goal::Carry(at))) => Doing::Carry(at),
            (_, _, Some(Goal::Keep)) => Doing::Keep,
            (_, Kit::Seek(pk) | Kit::Dual(pk), _) => Doing::Rearm(pk.position),
            (Some(o), _, _) => Doing::Fight(o.id),
            (None, _, Some(g)) => Doing::Play(g),
            _ => self.between_fights(p, me, intent.support, intent.trail, calm, map),
        };
    }

    /// With no one to fight and no objective: in order, recover shields,
    /// regroup after backing off, the bot's own lead (hold the angle, then
    /// chase), a teammate's fight, a tracker dot, supplies, a sound or a
    /// guess, moving
    /// with a teammate, a firing position, roaming.
    fn between_fights(
        &self,
        p: &Perception,
        me: Me,
        support: Option<Vec3>,
        trail: Option<Vec3>,
        calm: bool,
        map: Option<&MapData>,
    ) -> Doing {
        let last = self.last_seen.map(|(_, at, _)| at);
        if self.recovering
            && let Some(at) = last
        {
            return Doing::Recover(at);
        }
        let support = support.filter(|at| !self.stuck.blocked(*at, p.tick));
        let behavior = self.decisions.behavior();
        let disengaging = self.decisions.disengaging(p.tick);
        // Fear alone sends a bot off only while its shield is not back.
        let afraid = behavior.fear() > 0.28;
        if disengaging || afraid {
            if let Some(at) = support {
                return Doing::Support(at);
            }
            if let Some(at) = last
                && (disengaging || me.shield < SHIELD_BACK)
            {
                return Doing::Recover(at);
            }
        }
        // Its own fight first: the corner it lost the target round, then
        // the chase. A teammate's call does not pull it off a fresh lead.
        if let Some((id, at, tick)) = self.last_seen
            && !behavior.wants_revenge(id)
            && p.tick.wrapping_sub(tick) < behavior.hold_ticks()
        {
            return Doing::HoldAngle(at);
        }
        if let Some((_, at, seen)) = self.last_seen {
            // A distant, old sighting is less likely to pay for a long chase.
            let confidence = 1.0 - p.tick.wrapping_sub(seen) as f32 / MEMORY_TICKS as f32;
            let travel = len(sub(at, me.position)) * 6.0 / MEMORY_TICKS as f32;
            if confidence > travel.min(0.65) {
                return Doing::Chase(at);
            }
        }
        if let Some(at) = support {
            return Doing::Support(at);
        }
        // A dot on the tracker (mind::tracker) before supplies, a firing
        // position or roaming: go and see who it is.
        if let Some(at) = self
            .tracker
            .goal(me.position, p.tick)
            .filter(|at| !self.stuck.blocked(*at, p.tick))
        {
            return Doing::Support(at);
        }
        if calm
            && self.kit == Kit::Fine
            && let Some(at) = self.decisions.map.due(me, p.tick, self, map, Trip::Search)
        {
            return Doing::Supply(at);
        }
        // Loose grenades are collected by walking across them. A short
        // detour is worth taking when this hand's stock is zero or one.
        if calm && self.kit == Kit::Fine && let Some(arms) = me.arms
            && let Some((at, _)) = p.observations.ground_grenades.iter()
                .filter(|(at, kind)| {
                    (0..=1).contains(&arms.grenades[kind.index()])
                        && len(sub(*at, me.position)) <= arms::TOP_UP_RANGE
                        && !self.stuck.blocked(*at, p.tick)
                })
                .min_by(|(a, _), (b, _)| {
                    len(sub(*a, me.position)).total_cmp(&len(sub(*b, me.position)))
                })
        {
            return Doing::Supply(*at);
        }
        if let Some((at, heard)) = self.search {
            let confidence = 1.0 - p.tick.wrapping_sub(heard) as f32 / MEMORY_TICKS as f32;
            if confidence > 0.35
                && len(sub(me.position, at)) > 1.0
                && !self.stuck.blocked(at, p.tick)
            {
                return Doing::Support(at);
            }
        }
        // Moving with the team: only when the teammate has got well ahead,
        // and only once nothing of its own is left to do.
        if let Some(at) = trail.filter(|at| !self.stuck.blocked(*at, p.tick)) {
            return Doing::Support(at);
        }
        if calm && let Some(map) = map {
            let range = me
                .arms
                .and_then(|a| a.held)
                .filter(|g| g.ready())
                .map(|g| g.role());
            let sense = crate::decisions::awareness(self.skill);
            let long = matches!(range, Some(arms::Role::Sniper | arms::Role::Precise));
            if long || p.observations.ahead {
                let personality = self.decisions.personality;
                let interest = range.map_or(0., |role| personality.weapon_interest(role));
                let reach = if long {
                    8.0 + (40.0 + 10.0 * interest) * sense
                } else {
                    7.0
                };
                let position_weight =
                    10.0 + 16.0 * sense + 5.0 * interest + 4.0 * personality.wait_weight();
                let known = (map.places.vantages.len() as f32 * sense).ceil() as usize;
                let worth = |v: &crate::places::Vantage| {
                    (v.score + 0.2 * self.experience.firing_position(v.at)) * position_weight
                        - len(sub(v.at, me.position))
                            * (1.0 - 0.4 * self.decisions.personality.caution)
                };
                if let Some(&v) = map
                    .places
                    .vantages
                    .iter()
                    .take(known)
                    .filter(|v| {
                        len(sub(v.at, me.position)) <= reach
                            && !self.stuck.blocked(v.at, p.tick)
                            && !self.decisions.map.hot(v.at, p.tick, 3.0)
                    })
                    .max_by(|a, b| worth(a).total_cmp(&worth(b)))
                {
                    return Doing::Vantage(v);
                }
            }
        }
        Doing::Roam
    }

    pub(crate) fn hear_deaths(
        &mut self,
        p: &Perception,
        kills: &[crate::emote::Kill],
        map: Option<&MapData>,
    ) {
        for k in kills {
            if !k.betrayal
                && k.attacker.is_some_and(|id| {
                    Some(id) == p.observations.player.map(|(own, _)| own) && id != k.victim
                })
            {
                self.experience.own_kill(k.victim, k.tick);
            }
            self.fight.forget(k.victim);
            if self
                .last_seen
                .is_some_and(|(id, _, seen)| id == k.victim && reached(k.tick, seen))
            {
                // The kill feed retires the old contact. Look towards a
                // plausible distant spawn, with no knowledge of the actual spawn.
                if let (Some(me), Some(map)) = (p.me, map) {
                    self.search = map
                        .places
                        .starts
                        .iter()
                        .filter(|&&at| !crate::perceive::in_view(me, at, CHEST, Some(map)))
                        .max_by(|a, b| {
                            len(sub(**a, me.position)).total_cmp(&len(sub(**b, me.position)))
                        })
                        .map(|&at| (at, k.tick));
                    // The guess is a roam sighting too: the short search
                    // window runs out long before the walk (or the drive)
                    // across a large map gets there, and the next fight is
                    // likeliest where the respawn lands.
                    if let Some(&(at, _)) = self.search.as_ref() {
                        self.roam.saw(at, k.tick);
                    }
                }
                self.last_seen = None;
                self.tracks.remove(&k.victim);
            }
        }
        if self.decisions.hear(p, kills) {
            self.follower = None;
        }
    }

    pub(super) fn carrier_threat_changed(&mut self, tick: u32) -> bool {
        let threat = if matches!(self.doing, Doing::Carry(_)) {
            self.last_seen
                .filter(|(_, _, t)| tick.wrapping_sub(*t) < 90)
                .map(|(_, at, _)| at)
                .or_else(|| {
                    self.decisions
                        .inbox
                        .iter()
                        .min_by_key(|c| (tick.wrapping_sub(c.tick), c.sender))
                        .map(|c| c.at)
                })
        } else {
            None
        };
        self.decisions.map.new_route_threat(threat)
    }

    /// Keeping the ball: shelter from the threat, else away from it. One
    /// at arm's length is charged and looked at, and returned for the mind
    /// to melee (the buttons' timing, mind::pad).
    pub(super) fn keep_ball(
        &mut self,
        at: Vec3,
        seen: &[Seen],
        tick: u32,
        map: Option<&MapData>,
        bodies: &[Vec3],
        pad: &mut HostPadState,
    ) -> (Option<Vec3>, Option<Walk>, Option<Seen>) {
        let near = seen
            .iter()
            .map(|o| (*o, len(sub(o.position, at))))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((foe, _)) = near.filter(|(_, d)| *d < MELEE_RANGE * 1.3) {
            let to = sub(foe.position, at);
            let flat = to[0].hypot(to[1]).max(1e-6);
            return (
                Some(up(foe.position, CHEST)),
                Some(Walk::straight([to[0] / flat, to[1] / flat])),
                Some(foe),
            );
        }
        let threat = near.map(|(o, _)| o.position).or_else(|| {
            self.last_seen
                .filter(|(_, _, t)| tick.wrapping_sub(*t) < 90)
                .map(|(_, p, _)| p)
        });
        let walk = if let Some(spot) = self.decisions.map.shelter(at, threat, tick, map) {
            if len(sub(spot, at)) <= crate::nav::REACHED {
                None
            } else {
                self.go(at, spot, tick, map, pad, bodies)
            }
        } else {
            near.filter(|(_, d)| *d < KEEP_AWAY)
                .and_then(|(foe, _)| self.away(at, foe.position, map, bodies))
        };
        (None, walk, None)
    }
}

/// Whom a Juggernaut plan may pick from. Everyone else sees the Juggernaut
/// by its waypoint, so a hunter goes for it wherever it is; the Juggernaut
/// itself has no marks on the others and hunts only those in its view.
fn juggernaut_quarry<'a>(
    o: &objective::Objective,
    seen: &'a [Seen],
    others: &'a [Seen],
) -> &'a [Seen] {
    if o.game == objective::Game::Juggernaut && o.am_juggernaut() {
        seen
    } else {
        others
    }
}
