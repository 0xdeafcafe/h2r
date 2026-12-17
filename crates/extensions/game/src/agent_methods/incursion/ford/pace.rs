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
        if shield < 0.7 || health < 0.85 || hit {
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
            return Reinforce;
        }
        Hold
    }
}

#[cfg(test)]
mod tests {
    use super::{Decision::*, *};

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
