//! The local policy: a plan's rules, once a second, and the triggers that
//! decide when a brain is asked. Pure over the observation.

use std::collections::{BTreeMap, BTreeSet};

use super::actions::Action;
use super::obs::{Obs, Phase};
use super::plan::{Plan, ZoneWord};

/// Seconds between two asks, at the least.
pub const ASK_GAP_S: u32 = 3;
/// Seconds of idling that asks at once.
const IDLE_ASK_S: u32 = 6;
/// Pace this far off the target asks, after `PACE_ASK_S`.
const PACE_OFF: f32 = 0.25;
const PACE_ASK_S: u32 = 3;

/// What the rules remember: for how long each holds and when each fired.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    held: Vec<u32>,
    fired: Vec<Option<u32>>,
}

impl Policy {
    pub fn new() -> Policy {
        Policy::default()
    }

    /// Forget everything (a new plan came into force).
    pub fn reset(&mut self) {
        self.held.clear();
        self.fired.clear();
    }

    /// One second: the first rule that holds long enough and is off its
    /// cooldown fires; its action, with a zone word resolved, comes back
    /// with the rule's number. `reach_s` and `min_wu` are the gate's.
    pub fn step(
        &mut self,
        plan: &Plan,
        obs: &Obs,
        reach_s: f32,
        min_wu: f32,
    ) -> Option<(usize, Action)> {
        let rules = &plan.plan.rules;
        self.held.resize(rules.len(), 0);
        self.fired.resize(rules.len(), None);
        let mut pick = None;
        for (i, rule) in rules.iter().enumerate() {
            if holds(&rule.when, obs) {
                self.held[i] += 1;
            } else {
                self.held[i] = 0;
            }
            if pick.is_some() || self.held[i] < u32::from(rule.when.for_s).max(1) {
                continue;
            }
            if let Some(at) = self.fired[i]
                && obs.t < at + u32::from(rule.cooldown_s)
            {
                continue;
            }
            let mut action = rule.then.clone();
            if let Some(word) = plan.zones.get(i).copied().flatten() {
                let Some(zone) = resolve(word, obs, reach_s, min_wu) else {
                    continue;
                };
                if let Action::SpawnSquad { zone: z, .. } = &mut action {
                    *z = zone;
                }
            }
            pick = Some((i, action));
        }
        if let Some((i, _)) = &pick {
            self.fired[*i] = Some(obs.t);
        }
        pick
    }
}

/// A plan names classes the map's kit may not carry (a built-in kit has the
/// Elite alone). A rule's squad of a missing class becomes the kit's class
/// nearest in cost (the cheaper on a tie), with the count scaled so the
/// squad costs no more than the rule asked; at least one. An action that
/// names a class the kit has, or no class, comes back unchanged.
pub fn fit_class(
    action: Action,
    classes: &BTreeSet<String>,
    cost: &BTreeMap<String, u16>,
) -> Action {
    let Action::SpawnSquad { class, count, zone, arrival, weapon_tier } = action else {
        return action;
    };
    if classes.contains(&class) || classes.is_empty() {
        return Action::SpawnSquad { class, count, zone, arrival, weapon_tier };
    }
    let of = |c: &str| cost.get(c).copied().unwrap_or(1).max(1);
    let asked = of(&class);
    let Some(fit) = classes
        .iter()
        .min_by_key(|c| (of(c).abs_diff(asked), of(c)))
        .cloned()
    else {
        return Action::SpawnSquad { class, count, zone, arrival, weapon_tier };
    };
    let scaled = u16::from(count) * asked / of(&fit);
    Action::SpawnSquad {
        class: fit,
        count: u8::try_from(scaled.max(1)).unwrap_or(u8::MAX),
        zone,
        arrival,
        weapon_tier,
    }
}

fn holds(w: &super::plan::When, obs: &Obs) -> bool {
    if w.phase.is_some_and(|p| p != obs.phase) {
        return false;
    }
    if w.pace_under.is_some_and(|x| obs.pace.now >= x) {
        return false;
    }
    if w.pace_over.is_some_and(|x| obs.pace.now <= x) {
        return false;
    }
    if let Some(n) = w.idle_s
        && !obs.players.first().is_some_and(|p| p.idle >= n)
    {
        return false;
    }
    true
}

/// A zone word against `Obs::zones`; `None` when no zone suits.
pub fn resolve(word: ZoneWord, obs: &Obs, reach_s: f32, min_wu: f32) -> Option<u8> {
    let passing = |z: &&super::obs::ZoneObs| z.reach_s >= reach_s && z.player_wu >= min_wu;
    let least =
        |a: &&super::obs::ZoneObs, b: &&super::obs::ZoneObs| a.reach_s.total_cmp(&b.reach_s);
    match word {
        ZoneWord::Far => obs
            .zones
            .iter()
            .max_by(|a, b| a.reach_s.total_cmp(&b.reach_s))
            .map(|z| z.id),
        ZoneWord::Near => obs.zones.iter().filter(passing).min_by(least).map(|z| z.id),
        ZoneWord::Unseen => obs
            .zones
            .iter()
            .filter(|z| !z.looked_30s)
            .filter(passing)
            .min_by(least)
            .map(|z| z.id),
    }
}

/// When a brain is asked: every `cadence_s` in `spawning` or `fighting`,
/// at once on a death, a new wave, 6 s idle, or pace 0.25 off target for
/// 3 s; never within 3 s of the last ask.
#[derive(Clone, Debug, Default)]
pub struct Triggers {
    deaths: Option<u32>,
    wave: Option<(u8, u8, u8)>,
    last_ask: Option<u32>,
    idle_latched: bool,
    off_s: u32,
    pace_latched: bool,
    pending: Option<&'static str>,
}

impl Triggers {
    pub fn new() -> Triggers {
        Triggers::default()
    }

    /// The second's trigger, if one fired and the gap allows an ask.
    pub fn check(&mut self, obs: &Obs, cadence_s: u16) -> Option<&'static str> {
        let deaths: u32 = obs.players.iter().map(|p| u32::from(p.deaths)).sum();
        if self.deaths.is_some_and(|d| deaths > d) {
            self.pending = Some("death");
        }
        self.deaths = Some(deaths);
        let wave = (obs.set, obs.round, obs.wave);
        if self.wave.is_some_and(|w| w != wave) {
            self.pending = Some("wave");
        }
        self.wave = Some(wave);
        let idle = obs.players.first().is_some_and(|p| p.idle >= IDLE_ASK_S);
        if idle && !self.idle_latched {
            self.pending.get_or_insert("idle");
        }
        self.idle_latched = idle;
        if (obs.pace.now - obs.pace.target).abs() >= PACE_OFF {
            self.off_s += 1;
            if self.off_s >= PACE_ASK_S && !self.pace_latched {
                self.pace_latched = true;
                self.pending.get_or_insert("pace");
            }
        } else {
            self.off_s = 0;
            self.pace_latched = false;
        }
        if self.last_ask.is_some_and(|t| obs.t < t + ASK_GAP_S) {
            return None;
        }
        let live = matches!(obs.phase, Phase::Spawning | Phase::Fighting);
        let due = live
            && self
                .last_ask
                .is_none_or(|t| obs.t >= t + u32::from(cadence_s));
        let fired = self.pending.take().or(due.then_some("cadence"));
        if fired.is_some() {
            self.last_ask = Some(obs.t);
        }
        fired
    }
}
