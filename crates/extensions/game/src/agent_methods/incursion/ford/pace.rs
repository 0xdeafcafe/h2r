//! One visit to the ford. A guard loss is evidence of progress nearby,
//! without attributing the defeat to any particular combatant.
use serde::Serialize;

const SECOND: u64 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Decision {
    Hold,
    Reinforce,
    Relief,
}

#[derive(Default, Serialize)]
pub(super) struct Pace {
    reinforcement_requested: bool,
    #[serde(skip)]
    reserve_allowed: bool,
    relieved: bool,
    // Slow average of missing vitality across observed contact, including
    // earlier approaches. A retreat or a missing sample cannot heal it.
    strain: f32,
    steady_since: Option<u64>,
    danger_since: Option<u64>,
    first_loss: Option<u64>,
    #[serde(skip)]
    previous: Option<(u64, f32, f32)>,
    #[serde(skip)]
    defeats: usize,
}

impl Pace {
    // Ford owns the deadline and placement. Once a pending request loses
    // eligibility, recovery cannot revive it during the same visit.
    pub(super) fn reserve_allowed(&self) -> bool {
        self.reserve_allowed && !self.relieved
    }

    // Sample every tick, including when outside contact. "near" means in
    // reach of a surviving guard. Defeats are cumulative for this visit.
    pub(super) fn observe(
        &mut self,
        tick: u64,
        shield: f32,
        health: f32,
        near: bool,
        defeats: usize,
    ) -> Decision {
        use Decision::*;
        if self.relieved {
            return Hold;
        }
        let first = self.defeats == 0 && defeats == 1;
        self.defeats = self.defeats.max(defeats);
        let valid = near && shield.is_finite() && health.is_finite() && health > 0.;
        let previous = self
            .previous
            .take()
            .filter(|&(last, _, _)| tick > last && tick - last <= 5);
        if !valid || previous.is_none() {
            self.reserve_allowed = false;
            self.first_loss = None;
            self.steady_since = None;
            self.danger_since = None;
        }
        if !valid {
            return Hold;
        }
        let shield = shield.clamp(0., 1.);
        let health = health.min(1.);
        self.previous = Some((tick, shield, health));
        let Some((last, old_shield, old_health)) = previous else {
            return Hold;
        };
        // Six seconds of observed contact halve the influence of old damage.
        // A brief shield recovery alone should not trigger a counter-group.
        let deficit = 1. - shield.min(health);
        let weight = 1. - 0.5_f32.powf((tick - last) as f32 / (6 * SECOND) as f32);
        self.strain += (deficit - self.strain) * weight;
        let hit = old_shield - shield > 0.001 || old_health - health > 0.001;
        let steady = shield >= 0.7 && health >= 0.85 && !hit;
        self.reserve_allowed &= steady && defeats == 1;
        if shield <= 0.2 || (health <= 0.35 && shield <= 0.45) {
            // Merely arriving with a low shield never earns relief. Start
            // the clock only on a measured loss while close to the detail.
            if hit {
                self.danger_since.get_or_insert(tick);
            }
            if self.danger_since.is_some_and(|t| tick - t >= 2 * SECOND) {
                self.relieved = true;
                return Relief;
            }
        } else {
            self.danger_since = None;
        }

        if self.reinforcement_requested || self.defeats > 1 {
            return Hold;
        }
        if !steady {
            self.steady_since = None;
            self.first_loss = None;
            return Hold;
        }
        let since = *self
            .steady_since
            .get_or_insert(if old_shield >= 0.7 && old_health >= 0.85 {
                last
            } else {
                tick
            });
        if first && self.strain < 0.18 {
            self.first_loss = Some(tick);
        }
        if self.first_loss.is_some_and(|t| tick - t <= 2 * SECOND)
            && tick - since >= SECOND
            && self.strain < 0.18
        {
            self.reinforcement_requested = true;
            self.reserve_allowed = defeats == 1;
            return Reinforce;
        }
        Hold
    }
}

#[cfg(test)]
mod tests {
    use super::{Decision::*, *};

    #[test]
    fn a_pending_reserve_needs_unbroken_contact_until_placement() {
        for interruption in [
            None,
            Some((0.99, 1., true, 1)),
            Some((1., 0.99, true, 1)),
            Some((1., 1., false, 1)),
            Some((f32::NAN, 1., true, 1)),
            Some((1., 1., true, 2)),
        ] {
            let mut p = Pace::default();
            let request = SECOND;
            let check = request + 2 * SECOND;
            for t in 0..=request + 3 * SECOND {
                let normal = (1., 1., true, usize::from(t >= request));
                let (shield, health, near, defeats) = if t == check {
                    interruption.unwrap_or(normal)
                } else {
                    normal
                };
                let decision = p.observe(t, shield, health, near, defeats);
                assert_eq!(decision, if t == request { Reinforce } else { Hold });
                assert_eq!(
                    p.reserve_allowed(),
                    t >= request && (t < check || interruption.is_none()),
                    "tick {t}, interruption {interruption:?}"
                );
            }
        }
    }

    #[test]
    fn a_gap_in_observations_cancels_the_pending_reserve() {
        let mut p = Pace::default();
        for t in 0..SECOND {
            assert_eq!(p.observe(t, 1., 1., true, 0), Hold);
        }
        assert_eq!(p.observe(SECOND, 1., 1., true, 1), Reinforce);
        assert!(p.reserve_allowed());
        for t in SECOND + 6..=4 * SECOND {
            assert_eq!(p.observe(t, 1., 1., true, 1), Hold);
            assert!(!p.reserve_allowed());
        }
    }

    #[test]
    fn only_a_fresh_nearby_loss_can_raise_pressure_once() {
        let mut p = Pace::default();
        for t in 0..120 {
            let expected = if t == SECOND { Reinforce } else { Hold };
            assert_eq!(p.observe(t, 1., 1., true, usize::from(t >= 10)), expected);
        }
        for t in 120..300 {
            assert_eq!(p.observe(t, 1., 1., true, 2), Hold);
        }
        for (near, count) in [(false, 1), (true, 2)] {
            let mut p = Pace::default();
            for t in 0..200 {
                let defeats = if t < 50 { 0 } else { count };
                assert_eq!(p.observe(t, 1., 1., near || t != 50, defeats), Hold);
            }
        }
    }

    #[test]
    fn idle_or_interrupted_danger_never_pays() {
        let mut p = Pace::default();
        for t in 0..300 {
            assert_eq!(p.observe(t, 0.1, 0.3, true, 0), Hold);
        }
        for t in 300..450 {
            let shield = if t == 300 { 1. } else { 0.1 };
            assert_eq!(p.observe(t, shield, 1., t != 345, 0), Hold);
        }
        assert_eq!(p.observe(451, 1., 1., true, 0), Hold);
        assert_eq!(p.observe(452, 0., 1., true, 0), Hold);
        assert_eq!(p.observe(700, 0., 1., true, 0), Hold);
        assert_eq!(p.observe(701, f32::NAN, 1., true, 0), Hold);
    }

    #[test]
    fn sustained_damage_can_ease_pressure_once_and_rules_out_later_escalation() {
        for pressured in [false, true] {
            let mut p = Pace::default();
            for t in 0..300 {
                let defeats = usize::from(t >= if pressured { 35 } else { 200 });
                let expected = match t {
                    35 if pressured => Reinforce,
                    110 => Relief,
                    _ => Hold,
                };
                let shield = if (50..140).contains(&t) { 0.15 } else { 1. };
                assert_eq!(p.observe(t, shield, 1., true, defeats), expected);
                assert_eq!(p.reserve_allowed(), pressured && (35..50).contains(&t));
            }
        }
    }

    #[test]
    fn recent_strain_survives_a_short_recovery() {
        let mut p = Pace::default();
        for t in 0..300 {
            let shield = if t < 180 { 0.35 } else { 1. };
            assert_eq!(p.observe(t, shield, 1., true, usize::from(t >= 220)), Hold);
        }
    }
}
