//! Multiplayer decisions. The host supplies observations, teammates exchange
//! sightings, and each mind keeps its own memory across lives in the match.

mod map;
mod personality;
pub(crate) mod radio;
pub mod supplies;

pub(crate) use personality::Behavior;
use personality::Mood;
pub use personality::{MoodView, Personality};
use radio::{Call, Voice};

use crate::brain::{Me, Order, Perception, Seen, Vec3};
use crate::cache::MapData;
use crate::emote::Kill;
use crate::mind::{EYE, Skill};
use crate::objective::Goal;
use crate::tactics;

pub(crate) fn distance(a: Vec3, b: Vec3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The decisions' sense of the fight for a skill, untuned.
pub fn base_awareness(skill: Skill) -> f32 {
    match skill {
        Skill::Easy => 0.3,
        Skill::Normal => 0.65,
        Skill::Heroic => 0.85,
        Skill::Legendary => 1.0,
    }
}

/// The decisions' sense of the fight for a skill, with the thinking
/// brain's tuning over it when it has one ([`crate::tuning`]).
pub(crate) fn awareness(skill: Skill) -> f32 {
    let base = base_awareness(skill);
    match crate::tuning::current() {
        Some(t) => t.awareness(base),
        None => base,
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Posture {
    #[default]
    Normal,
    Withdraw,
    Press,
}

#[derive(Clone, Debug)]
pub struct Decisions {
    pub personality: Personality,
    pub posture: Posture,
    mood: Mood,
    voice: Voice,
    pub(crate) map: map::MapMemory,
    pub(crate) inbox: Vec<Call>,
    pub(crate) report: Option<Call>,
    // The latest living roster survives the frame in which a teammate dies.
    mates: Vec<u32>,
    team: Option<i16>,
    trade: Option<(u32, Vec3, u32)>,
    last_shield: Option<f32>,
    hit: Option<u32>,
    withdrew: Option<u32>,
    /// An outside order a rules script gave this bot
    /// (docs/formats/rules/rules-world-api.md, "Bots"): the bot's goal while it
    /// stands. It survives a death; only `bot_free` clears it.
    order: Option<Order>,
}

impl Decisions {
    pub fn new(seed: u64) -> Self {
        Self::for_skill(seed, Skill::Normal)
    }

    pub(crate) fn for_skill(seed: u64, skill: Skill) -> Self {
        Self {
            personality: Personality::for_skill(seed, skill),
            mood: Mood::default(),
            voice: Voice::default(),
            posture: Posture::Normal,
            map: Default::default(),
            inbox: Vec::new(),
            report: None,
            mates: Vec::new(),
            team: None,
            trade: None,
            last_shield: None,
            hit: None,
            withdrew: None,
            order: None,
        }
    }

    pub fn mood(&self) -> MoodView {
        self.mood.view()
    }

    pub(crate) fn behavior(&self) -> Behavior {
        Behavior {
            personality: self.personality,
            mood: self.mood(),
        }
    }

    /// Gives the bot an outside order, or frees it (`None`)
    /// (docs/formats/rules/rules-world-api.md, "Bots").
    pub fn set_order(&mut self, order: Option<Order>) {
        self.order = order;
    }

    /// The outside order this bot plays to, if one stands.
    pub fn order(&self) -> Option<Order> {
        self.order
    }

    /// The goal the outside order asks, when one stands and its target has
    /// a living unit.
    pub(crate) fn ordered_goal(&self, p: &Perception) -> Option<Goal> {
        self.order.and_then(|o| o.goal(&p.others))
    }

    pub(crate) fn advance_mood(&mut self, tick: u32) {
        self.mood.advance(tick, self.personality);
    }

    /// Called before consuming this frame's roster, including while dead.
    /// A kill feed identifies the killer but never gives a firing position.
    pub(crate) fn hear(&mut self, p: &Perception, kills: &[Kill]) -> bool {
        let Some((id, team)) = p.observations.player else {
            return false;
        };
        self.mood.hear(p, id, kills, self.personality);
        let mut changed = false;
        for k in kills {
            self.map.timers.forget_holder(k.victim);
            if self
                .trade
                .is_some_and(|(killer, _, since)| k.victim == killer && k.tick >= since)
            {
                self.trade = None;
            }
            let Some(at) = k.at else { continue };
            if p.tick.wrapping_sub(k.tick) >= map::HOT_TICKS {
                continue;
            }
            let mate = p.teams && self.team == Some(team) && self.mates.contains(&k.victim);
            if id == k.victim || mate {
                self.map.death(at, k.tick);
                changed = true;
                if mate
                    && !k.betrayal
                    && let Some(killer) = k.attacker.filter(|&a| a != k.victim)
                {
                    self.trade = Some((killer, at, k.tick));
                }
            }
        }
        changed
    }

    pub(crate) fn observe(&mut self, p: &Perception, me: Me, map: Option<&MapData>) {
        self.team = Some(me.team);
        self.mates.clear();
        self.mates.extend(
            p.others
                .iter()
                .filter(|o| p.teams && o.team == me.team)
                .map(|o| o.id),
        );
        if self.last_shield.is_some_and(|old| old - me.shield > 0.02) {
            self.hit = Some(p.tick);
        }
        self.last_shield = Some(me.shield);
        self.map.observe(p, me, map);
    }

    pub(crate) fn hear_supplies(&mut self, calls: &[radio::SupplyCall], tick: u32) {
        for c in calls {
            self.map.timers.hear(c.item, c.present, c.tick, tick);
        }
    }

    pub(crate) fn supply_reports(&mut self, p: &Perception) -> Vec<radio::SupplyCall> {
        let Some((sender, team)) = p.observations.player.filter(|_| p.teams && p.me.is_some())
        else {
            return vec![];
        };
        self.map
            .timers
            .reports(p.tick)
            .into_iter()
            .map(|(item, present)| radio::SupplyCall {
                sender,
                team,
                item,
                present,
                tick: p.tick,
            })
            .collect()
    }

    pub(crate) fn disengaging(&self, tick: u32) -> bool {
        self.withdrew.is_some_and(|t| tick.wrapping_sub(t) < 90)
    }

    pub(crate) fn died(&mut self, tick: u32) {
        self.trade = None;
        self.report = None;
        self.voice = Voice::default();
        self.mood.favored_duel = None;
        self.hit = None;
        self.last_shield = None;
        self.withdrew = None;
        self.posture = Posture::Normal;
        self.map.unobserved(tick);
    }

    pub(crate) fn decide(&mut self, f: &Fight<'_>, current: Option<u32>) -> Intent {
        let eye = [f.me.position[0], f.me.position[1], f.me.position[2] + EYE];
        let chosen =
            tactics::choose_weighted(f.seen, eye, f.me.aim, current, |o| f.target_weight(self, o));
        self.posture = chosen.map_or(Posture::Normal, |o| f.posture(self, o));
        if self.posture == Posture::Withdraw {
            self.withdrew = Some(f.p.tick);
        }
        self.read_duel(f, chosen);
        let call = f
            .p
            .observations
            .player
            .filter(|_| f.p.teams)
            .zip(chosen)
            .map(|((sender, team), o)| Call {
                sender,
                team,
                target: o.id,
                at: o.position,
                tick: f.p.tick,
                help: f.me.shield < 0.4 || self.hit.is_some_and(|t| f.p.tick.wrapping_sub(t) < 30),
            });
        self.report = self.voice.report(call, self.behavior().radio_interval());
        let (support, trail) = if chosen.is_none() && f.goal.is_none() {
            f.support(self)
        } else {
            (None, None)
        };
        Intent {
            chosen,
            anchor: chosen.and_then(|o| f.leash(o, self.personality)),
            support,
            trail,
        }
    }

    fn read_duel(&mut self, f: &Fight<'_>, chosen: Option<Seen>) {
        let Some(o) = chosen else { return };
        if f.seen.len() != 1
            || f.engaged(o)
            || f.p.others.iter().any(|mate| {
                f.p.teams && mate.team == f.me.team && distance(mate.position, o.position) < 10.0
            })
        {
            self.mood.favored_duel = None;
            return;
        }
        if self.mood.favored_duel.is_some_and(|(id, _)| id != o.id) {
            self.mood.favored_duel = None;
        }
        let ready = f.me.arms.and_then(|a| a.held).is_some_and(|g| {
            let d = distance(f.me.position, o.position);
            let reach = g.reach();
            g.ready() && ((reach.fire.0..=reach.fire.1).contains(&d) || d < reach.lunge)
        });
        if ready
            && f.contact(o.id)
                .and_then(|r| r.shield)
                .is_some_and(|s| f.me.shield - s >= 0.30)
        {
            self.mood.favored_duel = Some((o.id, f.p.tick));
        }
    }
}

pub(crate) struct Intent {
    pub chosen: Option<Seen>,
    pub anchor: Option<(Vec3, f32)>,
    /// A teammate's fight to join (a call or a trade), or, regrouping,
    /// the nearest teammate.
    pub support: Option<Vec3>,
    /// The lower-slot teammate this bot moves with when it has nothing
    /// of its own to do (`mind::strategy`, after its own leads).
    pub trail: Option<Vec3>,
}

fn clear(map: Option<&MapData>, mut a: Vec3, mut b: Vec3) -> bool {
    a[2] += EYE;
    b[2] += EYE;
    map.is_none_or(|m| m.walls.clear(a, b))
}

fn facing(from: Vec3, aim: Vec3, to: Vec3, cosine: f32) -> bool {
    let d = distance(from, to);
    d > 0.01 && (0..3).map(|i| aim[i] * (to[i] - from[i])).sum::<f32>() > cosine * d
}

/// Only enemies in the mind's own view enter target selection.
pub(crate) struct Fight<'a> {
    pub p: &'a Perception,
    pub me: Me,
    pub seen: &'a [Seen],
    pub skill: Skill,
    pub goal: Option<Goal>,
    pub map: Option<&'a MapData>,
}

impl Fight<'_> {
    fn contact(&self, id: u32) -> Option<&crate::brain::Contact> {
        self.p.observations.contacts.iter().find(|c| c.id == id)
    }

    /// An opponent committed to another fight. In FFA both participants
    /// must be in view. A teammate may instead call for help directly.
    fn engaged(&self, o: Seen) -> bool {
        let Some(read) = self.contact(o.id) else {
            return false;
        };
        let mut opponents = self
            .p
            .others
            .iter()
            .filter(|other| other.id != o.id && (!self.p.teams || other.team != o.team));
        opponents.any(|other| {
            if !(self.p.teams && other.team == self.me.team)
                && !self.seen.iter().any(|v| v.id == other.id)
            {
                return false;
            }
            let Some(r) = self.contact(other.id) else {
                return false;
            };
            distance(other.position, o.position) < 18.0
                && facing(o.position, read.aim, other.position, 0.93)
                && (r.shield.is_some_and(|s| s < 0.55)
                    || facing(other.position, r.aim, o.position, 0.93))
                && clear(self.map, o.position, other.position)
        })
    }

    fn oddball(&self) -> bool {
        self.p
            .objective
            .as_ref()
            .is_some_and(|o| o.game == crate::objective::Game::Oddball)
    }

    /// Holding the hill or a territory, or on the ball carrier itself:
    /// people stay in that fight one enemy longer before backing off.
    fn standing_firm(&self, o: Seen) -> bool {
        use crate::objective::Game;
        match (self.goal, self.p.objective.as_ref().map(|ob| ob.game)) {
            (Some(Goal::Hold(..)), Some(Game::Koth | Game::Territories)) => true,
            (Some(Goal::Hunt(id, _)), Some(Game::Oddball)) => id == o.id,
            _ => false,
        }
    }

    fn opening(&self, o: Seen, traits: Personality) -> bool {
        self.contact(o.id).is_some_and(|r| {
            r.empty_magazine
                || r.shield
                    .is_some_and(|s| s < (0.18 + 0.30 * traits.aggression) * awareness(self.skill))
        }) || self.engaged(o)
    }

    fn target_weight(&self, d: &Decisions, o: Seen) -> f32 {
        let traits = d.personality;
        if matches!(self.goal, Some(Goal::Hunt(id, _)) if id == o.id) {
            return 0.15;
        }
        let team = (0.65 + traits.teamwork) * awareness(self.skill);
        let mut claimed = 0;
        for c in d.inbox.iter().filter(|c| c.target == o.id) {
            if c.help && distance(self.me.position, c.at) < 24.0 {
                return 1.0 / (1.0 + 4.0 * team);
            }
            // The lower slot holds a shared target. Higher slots peel off
            // when there is a comparable alternative, preventing oscillation.
            if self.p.tick.wrapping_sub(c.tick) <= radio::MAX_REPORT_INTERVAL
                && self
                    .p
                    .observations
                    .player
                    .is_some_and(|(id, _)| id > c.sender)
            {
                claimed += 1;
            }
        }
        if self.p.teams
            && d.trade.is_some_and(|(killer, at, t)| {
                killer == o.id
                    && self.p.tick.wrapping_sub(t) < 90
                    && distance(self.me.position, at) < 22.0
            })
        {
            return 1.0 / (1.0 + 5.0 * team);
        }
        let mut weight = 1.0 + 4.0 * team * claimed as f32;
        if self.seen.len() > 1
            && self
                .p
                .objective
                .as_ref()
                .is_some_and(|objective| objective.in_hill(o.id, o.position))
        {
            weight /= 1.0 + 3.0 * awareness(self.skill);
        }
        if d.map.holder(o.id) {
            weight /= 1.0 + awareness(self.skill);
        }
        // An Oddball escort screens: the enemy closing on our carrier first.
        if let Some(Goal::Escort(at)) = self.goal
            && self.oddball()
            && distance(o.position, at) < 12.0
        {
            weight /= 1.0 + (0.5 + traits.teamwork) * awareness(self.skill);
        }
        if self.opening(o, traits) {
            weight /= 1.0 + (0.8 + traits.aggression) * awareness(self.skill);
        }
        if d.behavior().wants_revenge(o.id) {
            weight *= 0.55;
        }
        weight
    }

    fn posture(&self, d: &Decisions, o: Seen) -> Posture {
        // The Juggernaut is built to take on everyone: it never backs off.
        if self.p.objective.as_ref().is_some_and(|g| g.am_juggernaut()) {
            return Posture::Press;
        }
        let behavior = d.behavior();
        let traits = behavior.personality;
        let drive = behavior.drive();
        let sense = awareness(self.skill);
        let radius = 8.0 + 12.0 * sense;
        let enemies = self
            .seen
            .iter()
            .filter(|e| distance(e.position, self.me.position) <= radius)
            .filter(|e| !self.p.objective.as_ref().is_some_and(|ob| ob.unarmed(e.id)))
            .count();
        let friends = self
            .p
            .others
            .iter()
            .filter(|a| {
                self.p.teams
                    && a.team == self.me.team
                    && distance(a.position, self.me.position) < radius
                    && clear(self.map, self.me.position, a.position)
            })
            .count();
        let margin = (if sense + 0.5 * traits.caution - 0.25 * traits.aggression - drive >= 0.65 {
            1
        } else {
            2
        }) + usize::from(self.standing_firm(o) && traits.objective_focus * sense >= 0.4);
        // In FFA a mutually engaged pair is an opening, until a third enemy joins.
        let distracted_pair =
            !self.p.teams && enemies == 2 && self.me.shield >= 0.65 && self.engaged(o);
        // A target with its shield down is a kill to take, not a reason
        // to leave, unless the odds are worse than one extra enemy.
        let finishing = self.me.shield >= 0.5
            && self.opening(o, traits)
            && enemies <= friends + margin + 1;
        if enemies > friends + margin && !distracted_pair && !finishing {
            return Posture::Withdraw;
        }
        if behavior.fear() > 0.28 && friends == 0 && self.me.shield < 0.86 {
            return Posture::Withdraw;
        }
        let opening = self.opening(o, traits) && sense + traits.aggression + drive > 0.72;
        let bold =
            behavior.wants_revenge(o.id) || (drive > 0.18 && traits.aggression + drive > 0.69);
        let shield_to_press = (0.55 - 0.35 * drive).clamp(0.38, 0.70);
        if self.me.shield >= shield_to_press && (opening || bold) {
            Posture::Press
        } else {
            Posture::Normal
        }
    }

    /// Between fights: a teammate's fight to join or, regrouping, the
    /// nearest teammate (`.0`); else the lower-slot teammate to move with
    /// (`.1`), which the mind takes only after its own leads.
    fn support(&self, d: &Decisions) -> (Option<Vec3>, Option<Vec3>) {
        let Some((id, team)) = self.p.observations.player.filter(|_| self.p.teams) else {
            return (None, None);
        };
        let regroup = d.disengaging(self.p.tick) || d.behavior().fear() > 0.28;
        let reach = (12.0 + 20.0 * d.personality.teamwork) * (0.5 + awareness(self.skill));
        if !regroup
            && let Some(c) = d
                .inbox
                .iter()
                .filter(|c| distance(self.me.position, c.at) < reach)
                .min_by_key(|c| (!c.help, self.p.tick.wrapping_sub(c.tick), c.sender))
        {
            return (Some(c.at), None);
        }
        if !regroup
            && let Some((_, at, tick)) = d.trade
            && self.p.tick.wrapping_sub(tick) < 90
            && distance(self.me.position, at) < reach
        {
            return (Some(at), None);
        }
        let Some(mate) = self
            .p
            .others
            .iter()
            .filter(|o| o.team == team && (o.id < id || regroup))
            .min_by(|a, b| {
                distance(self.me.position, a.position)
                    .total_cmp(&distance(self.me.position, b.position))
            })
        else {
            return (None, None);
        };
        let gap = if regroup {
            3.0
        } else {
            10.0 + 9.0 * (1.0 - d.personality.teamwork)
        };
        let far = (distance(self.me.position, mate.position) > gap).then_some(mate.position);
        if regroup { (far, None) } else { (None, far) }
    }

    fn leash(&self, target: Seen, traits: Personality) -> Option<(Vec3, f32)> {
        let goal = self.goal?;
        if self.p.objective.as_ref().is_some_and(|o| {
            matches!(
                o.game,
                crate::objective::Game::Koth | crate::objective::Game::Territories
            )
        }) {
            return match goal {
                Goal::Go(at) => Some((at, 0.0)),
                Goal::Hold(at, r) => Some((at, r)),
                _ => None,
            };
        }
        // A loose ball (or its spawn): straight for it, shooting on the way.
        if let Goal::Go(at) = goal
            && self.oddball()
        {
            return Some((at, 0.0));
        }
        let radius = 4.0 + 8.0 * (1.0 - traits.objective_focus * awareness(self.skill));
        match goal {
            Goal::Escort(at)
                if distance(at, target.position) > radius
                    || distance(at, self.me.position) > radius =>
            {
                Some((at, crate::mind::ESCORT_RANGE))
            }
            Goal::Hold(at, r)
                if distance(target.position, at) > r || distance(self.me.position, at) > r =>
            {
                Some((at, r))
            }
            Goal::Hunt(id, at) if id != target.id => Some((at, 0.0)),
            Goal::Go(at)
                if distance(target.position, at) > radius
                    && (distance(target.position, self.me.position) > radius
                        || distance(target.position, at) > distance(self.me.position, at)) =>
            {
                Some((at, 0.0))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
