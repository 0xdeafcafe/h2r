//! One visit to the ford. Guard losses show progress without attributing
//! the defeats to any particular combatant. Ford owns wave timing and delivery.
use serde::Serialize;

const SECOND: u64 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Decision {
    Hold,
    Reinforce,
    Relief,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in super::super) enum Tier {
    Easy,
    #[default]
    Normal,
    Hard,
}

#[derive(Default, Serialize)]
pub(in super::super) struct Pace {
    tier: Tier,
    earned: bool,
    reinforcement_requested: bool,
    relieved: bool,
    defeats: usize,
    first_loss: Option<u64>,
    // Recent damage decays faster than accumulated exposure to low vitality.
    pressure: f32,
    strain: f32,
    steady_since: Option<u64>,
    danger_since: Option<u64>,
    progress_at: Option<u64>,
    #[serde(skip)]
    previous: Option<(u64, f32, f32)>,
}

impl Pace {
    pub(in super::super) fn tier(&self) -> Tier {
        self.tier
    }

    // A later injury can change the inbound wave without revoking a delivery.
    pub(super) fn earned(&self) -> bool {
        self.earned
    }

    pub(in super::super) fn observe(
        &mut self,
        tick: u64,
        shield: f32,
        health: f32,
        near: bool,
        defeats: usize,
    ) -> Decision {
        let progress = defeats > self.defeats;
        self.defeats = self.defeats.max(defeats);
        self.sample(tick, shield, health, near, progress);

        // A double kill, simultaneous hit or missing player sample must not
        // swallow the wave. Relief can follow on the next tick of danger.
        if self.defeats > 0 && !self.reinforcement_requested {
            self.first_loss = Some(tick);
            self.reinforcement_requested = true;
            return Decision::Reinforce;
        }
        if !self.relieved && self.danger_since.is_some_and(|t| tick - t >= 2 * SECOND) {
            self.relieved = true;
            return Decision::Relief;
        }
        Decision::Hold
    }

    fn sample(&mut self, tick: u64, shield: f32, health: f32, near: bool, progress: bool) {
        let valid = shield.is_finite() && health.is_finite() && health > 0.;
        let previous = self
            .previous
            .take()
            .filter(|&(last, _, _)| tick > last && tick - last <= 5);
        if !valid || !near || previous.is_none() {
            self.steady_since = None;
            self.danger_since = None;
            self.progress_at = None;
        }
        if !valid {
            self.tier = Tier::Easy;
            return;
        }

        let shield = shield.clamp(0., 1.);
        let health = health.min(1.);
        let mut hit = false;
        if near {
            self.previous = Some((tick, shield, health));
            if let Some((last, old_shield, old_health)) = previous {
                let elapsed = (tick - last) as f32 / SECOND as f32;
                let damage = (old_shield - shield).max(0.) + (old_health - health).max(0.);
                hit = damage > 0.001;
                // Half-lives of one and six seconds of observed contact.
                // Neither a retreat nor missing samples count as recovery.
                self.pressure = (self.pressure * 0.5_f32.powf(elapsed) + damage).min(1.);
                let deficit = 1. - shield.min(health);
                self.strain += (deficit - self.strain) * (1. - 0.5_f32.powf(elapsed / 6.));
            }
        }

        if shield <= 0.2 || (health <= 0.35 && shield <= 0.45) {
            // Merely arriving with depleted shields never earns a boost.
            if hit {
                self.danger_since.get_or_insert(tick);
            }
        } else {
            self.danger_since = None;
        }

        // Separate entry and exit thresholds keep the wave stable while
        // shields recharge. A large hit cuts the difficulty immediately.
        let hurting =
            shield <= 0.45 || health <= 0.6 || self.pressure >= 0.45 || self.strain >= 0.32;
        let recovering = self.tier == Tier::Easy
            && (shield < 0.55 || health < 0.7 || self.pressure > 0.25 || self.strain > 0.24);
        self.tier = if hurting || recovering {
            Tier::Easy
        } else {
            Tier::Normal
        };
        if !near
            || hit
            || shield < 0.7
            || health < 0.85
            || self.pressure >= 0.15
            || self.strain >= 0.18
        {
            self.steady_since = None;
            self.progress_at = None;
            return;
        }
        let since = *self.steady_since.get_or_insert(tick);
        if progress {
            self.progress_at = Some(tick);
        }
        // A quick opening loss can count once we have a second of evidence.
        // Standing around after an old loss cannot earn a weapon.
        if tick - since >= SECOND {
            if self.progress_at.is_some_and(|t| tick - t <= 2 * SECOND) {
                self.earned = true;
            }
            if self.earned {
                self.tier = Tier::Hard;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Decision::*, Tier::*, *};

    #[test]
    fn first_loss_always_schedules_one_wave_even_if_both_guards_fall() {
        for defeats in [1, 2] {
            for (shield, health, near) in [
                (1., 1., true),
                (0.1, 0.2, true),
                (1., 1., false),
                (0., 0., false),
                (f32::NAN, 1., true),
            ] {
                let mut p = Pace::default();
                assert_eq!(p.observe(0, shield, health, near, defeats), Reinforce);
                assert_eq!(p.first_loss, Some(0));
                for t in 1..=90 {
                    assert_eq!(p.observe(t, shield, health, near, defeats), Hold);
                }
                assert_eq!(p.observe(91, 1., 1., true, 0), Hold);
                assert_eq!(p.observe(92, 1., 1., true, 4), Hold);
                assert_eq!(p.first_loss, Some(0));
            }
        }
    }

    #[test]
    fn a_quick_opening_clear_needs_one_second_of_continuous_contact_to_earn() {
        for interrupted in [false, true] {
            let mut p = Pace::default();
            assert_eq!(p.observe(0, 1., 1., true, 2), Reinforce);
            for t in 1..=90 {
                let near = !interrupted || t != 10;
                assert_eq!(p.observe(t, 1., 1., near, 2), Hold);
                assert_eq!(p.earned(), t >= SECOND && !interrupted);
            }
            let status = serde_json::to_value(&p).unwrap();
            assert_eq!(status["tier"], if interrupted { "normal" } else { "hard" });
            assert_eq!(status["earned"], !interrupted);
            assert_eq!(status["reinforcement_requested"], true);
            assert_eq!(status["defeats"], 2);
        }
    }

    #[test]
    fn inbound_wave_tracks_damage_and_recovery_without_revoking_a_weapon() {
        let mut p = Pace::default();
        for t in 0..SECOND {
            assert_eq!(p.observe(t, 1., 1., true, 0), Hold);
            assert!(!p.earned());
        }
        assert_eq!(p.observe(SECOND, 1., 1., true, 2), Reinforce);
        assert_eq!(p.tier(), Hard);
        assert!(p.earned());
        assert_eq!(p.observe(31, 0.95, 1., true, 2), Hold);
        assert_eq!(p.tier(), Normal);
        assert_eq!(p.observe(32, 0.4, 1., true, 2), Hold);
        assert_eq!(p.tier(), Easy);
        for t in 33..=180 {
            assert_eq!(p.observe(t, 1., 1., true, 2), Hold);
            assert!(p.earned());
            if t == 33 {
                assert_eq!(p.tier(), Easy);
            }
            if t == 90 {
                assert_eq!(p.tier(), Normal);
            }
        }
        assert_eq!(p.tier(), Hard);
    }

    #[test]
    fn simultaneous_hit_and_progress_reduce_difficulty_without_idle_payout() {
        let mut p = Pace::default();
        for t in 0..90 {
            assert_eq!(p.observe(t, 1., 1., true, 0), Hold);
            assert_eq!(p.tier(), Normal);
        }
        assert_eq!(p.observe(90, 0.1, 1., true, 1), Reinforce);
        assert_eq!(p.tier(), Easy);
        for t in 91..300 {
            assert_eq!(p.observe(t, 1., 1., true, 1), Hold);
            assert!(!p.earned());
        }
        assert_eq!(p.tier(), Normal);
        assert_eq!(p.observe(300, 1., 1., true, 2), Hold);
        assert!(p.earned());
        assert_eq!(p.tier(), Hard);
    }

    #[test]
    fn relief_is_once_per_visit_and_never_swallows_the_wave() {
        for first in [32, 61, 90] {
            let mut p = Pace::default();
            for t in 0..240 {
                let shield = if t == 0 || t == 120 { 1. } else { 0.1 };
                let expected = if t == first {
                    Reinforce
                } else if t == 61 + u64::from(first == 61) {
                    Relief
                } else {
                    Hold
                };
                assert_eq!(
                    p.observe(t, shield, 1., true, usize::from(t >= first)),
                    expected
                );
                assert!(!p.earned());
            }
            assert!(p.relieved);
            assert_eq!(p.tier(), Easy);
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
    fn strain_outlasts_a_short_recovery_and_a_contact_gap() {
        let mut p = Pace::default();
        for t in 0..=180 {
            assert_eq!(p.observe(t, 0.35, 1., true, 0), Hold);
        }
        let strain = p.strain;
        assert!(strain > 0.32);
        for t in 181..300 {
            assert_eq!(p.observe(t, 1., 1., false, 0), Hold);
        }
        assert_eq!(p.strain, strain);
        for t in 300..340 {
            assert_eq!(p.observe(t, 1., 1., true, 0), Hold);
        }
        assert_eq!(p.observe(340, 1., 1., true, 1), Reinforce);
        assert_eq!(p.tier(), Easy);
        assert!(!p.earned());
    }
}
