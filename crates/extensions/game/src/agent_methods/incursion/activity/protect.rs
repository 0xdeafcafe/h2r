//! Only a real push towards the Marine can open a defense. The strike
//! ordinals survive changes of orders, including retaliation.
use super::{Point, State};
use serde::Serialize;

#[derive(Default, Serialize)]
pub(super) struct Defense {
    engaged: bool,
    failed: bool,
    attacker: Option<Point>,
    #[serde(skip)]
    dispatch: Option<Point>,
    #[serde(skip)]
    initial: Vec<(usize, f32)>,
}

#[cfg(any(feature = "rules", test))]
impl State {
    pub(super) fn protect(
        &mut self,
        detail: Option<(Point, Vec<(usize, Point)>, u8)>,
        player: Option<Point>,
        confirm: impl FnOnce(u8, u8) -> Option<bool>,
    ) -> bool {
        use super::super::distance2;
        let defense = self.defense.get_or_insert_with(Defense::default);
        if defense.failed {
            return false;
        }
        let Some((marine, attackers, total)) = detail else {
            defense.failed = true;
            defense.attacker = None;
            self.target = None;
            self.contested = false;
            self.occupied = false;
            return false;
        };
        self.target = Some(marine);
        self.occupied = player.is_some_and(|p| distance2(p, marine) <= 16. * 16.);
        let dispatch = *defense.dispatch.get_or_insert(marine);
        if defense.initial.is_empty() {
            if attackers.len() != usize::from(total) || !(2..=3).contains(&total) {
                defense.failed = true;
                return false;
            }
            defense.initial = attackers
                .iter()
                .map(|&(slot, p)| (slot, distance2(p, dispatch).sqrt()))
                .collect();
        }
        // Compare each survivor with its own start against a fixed point.
        // Walking up to a motionless defender cannot prove an assault.
        self.contested = attackers.iter().any(|&(i, at)| {
            distance2(at, marine) <= 16. * 16.
                && defense
                    .initial
                    .iter()
                    .any(|&(slot, start)| i == slot && start - distance2(at, dispatch).sqrt() >= 1.)
        });
        defense.engaged |= self.occupied && self.contested;
        defense.attacker = attackers
            .iter()
            .map(|&(_, p)| p)
            .min_by(|&a, &b| distance2(a, marine).total_cmp(&distance2(b, marine)));
        if attackers.is_empty() && (!self.occupied || !defense.engaged) {
            defense.failed = true;
            return false;
        }
        self.goal = u32::from(total);
        self.progress = self.goal - attackers.len() as u32;
        let earned = confirm(attackers.len() as u8, total);
        self.acknowledged = earned.is_some();
        attackers.is_empty() && earned == Some(true)
    }

    #[cfg(feature = "rules")]
    pub(super) fn protection_guidance(
        &self,
        pos: Option<Point>,
    ) -> Option<crate::hud_kit::IncursionObjective> {
        let defense = self.defense.as_ref()?;
        if defense.failed {
            return Some(crate::hud_kit::IncursionObjective {
                text: "Defense lost - Route open",
                targets: [None; 2],
                capture: None,
                merit: None,
            });
        }
        let text = if self.occupied {
            "Optional - Repel the strike team"
        } else {
            "Optional - Protect the Marine"
        };
        Some(crate::objective_hud::incursion(
            text,
            pos,
            ("Marine", self.target?),
            defense
                .attacker
                .filter(|_| self.occupied)
                .map(|p| ("Attacker", p)),
            Some((self.progress as i32, self.goal as i32)),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const HOME: Point = [0.; 3];
    fn detail(xs: &[f32]) -> Option<(Point, Vec<(usize, Point)>, u8)> {
        Some((
            HOME,
            xs.iter()
                .enumerate()
                .map(|(i, &x)| (11 + i, [x, 0., 0.]))
                .collect(),
            2,
        ))
    }

    #[test]
    fn protection_needs_a_real_push_a_living_marine_and_confirmation() {
        let mut s = State::default();
        for _ in 0..180 {
            assert!(!s.protect(detail(&[13., 23.]), Some(HOME), |_, _| Some(true)));
        }
        assert!(!s.contested);
        assert!(!s.protect(detail(&[11., 18.]), Some(HOME), |_, _| Some(false)));
        assert!(s.contested);
        assert!(!s.protect(detail(&[10.]), Some(HOME), |n, t| {
            assert_eq!((n, t), (1, 2));
            Some(false)
        }));
        assert_eq!((s.progress, s.goal), (1, 2));
        assert!(!s.protect(detail(&[]), Some(HOME), |_, _| None));
        assert!(!s.acknowledged);
        assert!(s.protect(detail(&[]), Some(HOME), |n, t| {
            assert_eq!((n, t), (0, 2));
            Some(true)
        }));
    }

    #[test]
    fn no_credit_for_old_bodies_lost_marine_remote_or_stationary_kills() {
        let mut missing = State::default();
        assert!(!missing.protect(detail(&[11.]), Some(HOME), |_, _| unreachable!()));
        for (marine, moved, local) in [
            (true, false, true),
            (true, true, false),
            (false, true, true),
        ] {
            let mut s = State::default();
            let player = Some(HOME);
            assert!(!s.protect(detail(&[14., 22.]), player, |_, _| Some(false)));
            if moved {
                assert!(!s.protect(detail(&[11., 18.]), player, |_, _| Some(false)));
            }
            if !marine {
                assert!(!s.protect(None, player, |_, _| unreachable!()));
            }
            let at = if local { player } else { Some([28., 0., 0.]) };
            assert!(!s.protect(detail(&[]), at, |_, _| unreachable!()));
            assert!(!s.protect(detail(&[]), player, |_, _| unreachable!()));
            assert!(s.defense.unwrap().failed);
        }
    }

    #[test]
    fn player_movement_and_a_marine_walking_uphill_do_not_count_as_an_attack() {
        let mut s = State::default();
        let mut guards = detail(&[19., 28.]).unwrap();
        assert!(!s.protect(Some(guards.clone()), Some(HOME), |_, _| Some(false)));
        guards.0 = [11., 0., 0.];
        assert!(!s.protect(Some(guards), Some([11., 0., 0.]), |_, _| Some(false)));
        assert!(s.occupied && !s.contested);
    }
}
