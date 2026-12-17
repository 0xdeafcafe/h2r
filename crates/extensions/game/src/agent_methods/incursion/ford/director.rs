//! Proposals only. A visit records where the player has been. It never
//! completes an objective, grants a reward or reserves a live encounter.
use super::{Point, pace::Tier};
use serde_json::{Value, json};

struct Site {
    name: &'static str,
    survey: &'static str,
    approach: Point,
    anchor: Point,
    fork: Point,
    objectives: [&'static str; 3],
}

// Fold Cascade seed 73, scripts/incursion/fold/ai.go approach and first
// post, metres / 3.048. The fork uses a road bend from pass.go so looking
// across the ravine is distinguishable from taking the north crossing.
const SITES: [Site; 2] = [
    Site {
        name: "wall_complex",
        survey: "73-road0-11-1",
        approach: [44.638, -16.085, 1.312],
        anchor: [44.759, -14.778, 1.294],
        fork: [8.858, -7.218, 0.656],
        objectives: [
            "breach_defended_gate",
            "eliminate_guard_captain",
            "raid_defended_controls",
        ],
    },
    Site {
        name: "relic_temple",
        survey: "73-road1-11--1",
        approach: [55.060, 17.601, 1.476],
        anchor: [55.349, 16.321, 1.384],
        fork: [-6.890, 4.593, -0.236],
        objectives: [
            "clear_guard_group",
            "recover_and_extract_relic",
            "recover_and_extract_relic",
        ],
    },
];
const ALL: u8 = (1 << SITES.len()) - 1;
const SWITCH_TICKS: u64 = 15;

#[derive(Default)]
pub(super) struct Director {
    previous: Option<(u64, Point)>,
    motion: [f32; 2],
    heading: [f32; 2],
    tier: Tier,
    seed: u64,
    cleared: bool,
    // The host may restore visit history or mask out a rejected layout
    // before observing. Bits are listed alongside each candidate in view().
    pub(super) visited: u8,
    pub(super) unavailable: u8,
    scores: [f32; SITES.len()],
    selected: Option<usize>,
    challenger: Option<(usize, u64)>,
}

fn direction(x: f32, y: f32) -> [f32; 2] {
    let len = x.hypot(y);
    if !len.is_finite() || len < 0.001 {
        return [0.; 2];
    }
    [x / len, y / len]
}

impl Director {
    fn eligible(&self) -> u8 {
        ALL & !(self.visited | self.unavailable)
    }

    pub(super) fn observe(
        &mut self,
        tick: u64,
        at: Point,
        forward: Point,
        tier: Tier,
        seed: u64,
        cleared: bool,
    ) {
        if at.iter().any(|v| !v.is_finite()) {
            self.previous = None;
            self.challenger = None;
            self.selected = None;
            self.motion = [0.; 2];
            return;
        }
        self.cleared = cleared;
        self.seed = seed;
        self.tier = tier;
        self.heading = direction(forward[0], forward[1]);

        // Smooth horizontal travel over a few ticks. Ignore discontinuities
        // and teleports, and let movement outweigh a glance over the shoulder.
        let previous = self.previous.replace((tick, at));
        if let Some((last, p)) = previous
            && tick > last
            && tick - last <= 5
            && (at[0] - p[0]).hypot(at[1] - p[1]) <= (tick - last) as f32
        {
            let dt = (tick - last) as f32;
            for i in 0..2 {
                self.motion[i] += ((at[i] - p[i]) / dt - self.motion[i]) * (1. - 0.8_f32.powf(dt));
            }
        } else {
            self.motion = [0.; 2];
            self.challenger = None;
        }
        let travel = direction(self.motion[0], self.motion[1]);
        let moving = (self.motion[0].hypot(self.motion[1]) / 0.04).min(1.);
        let mut best = None;
        for (i, site) in SITES.iter().enumerate() {
            let [x, y, z] = std::array::from_fn(|j| site.anchor[j] - at[j]);
            let range = x.hypot(y).hypot(z);
            if range <= 3. {
                self.visited |= 1 << i;
            }
            // Follow the fork near the ford. Further east use the approach
            // bearing and the bank the player actually chose.
            let fork = at[0] < 0. && at[1] < 3.;
            let goal = if fork { site.fork } else { site.approach };
            let bank = if !fork && at[1] * site.approach[1] > 0. {
                0.14
            } else {
                0.
            };
            let d = direction(goal[0] - at[0], goal[1] - at[1]);
            let alignment = |v: [f32; 2]| d[0] * v[0] + d[1] * v[1];
            let fit = match (tier, i) {
                (Tier::Hard, 0) | (Tier::Easy, 1) => 0.08,
                _ => 0.,
            };
            // Stable variation only breaks close calls. Never roll per tick.
            let salt = (seed ^ i as u64).wrapping_mul(0x9e3779b97f4a7c15);
            let bias = (salt >> 56) as f32 / 255. * 0.04;
            self.scores[i] = 0.6 * moving * alignment(travel)
                + 0.3 * alignment(self.heading)
                + 0.2 / (1. + range / 40.)
                + fit
                + bank
                + bias;
            if self.eligible() & (1 << i) != 0
                && best.is_none_or(|j| self.scores[i] > self.scores[j])
            {
                best = Some(i);
            }
        }
        // A disappearing candidate is replaced immediately. Otherwise the
        // alternative must lead for half a second, even after the ford clears.
        if let (Some(old), Some(new)) = (self.selected, best)
            && self.eligible() & (1 << old) != 0
        {
            if self.scores[new] <= self.scores[old] + 0.10 {
                self.challenger = None;
                return;
            }
            match self.challenger {
                Some((i, start)) if i == new && tick - start >= SWITCH_TICKS => {}
                Some((i, _)) if i == new => return,
                _ => {
                    self.challenger = Some((new, tick));
                    return;
                }
            }
        }
        self.selected = best;
        self.challenger = None;
    }

    pub(super) fn site(&self) -> Option<&'static str> {
        self.selected.map(|i| SITES[i].name)
    }

    pub(super) fn within_range(&self, at: Point) -> bool {
        self.selected
            .is_some_and(|i| super::distance2(at, SITES[i].approach) <= 20. * 20.)
    }

    pub(super) fn view(&self) -> Value {
        let proposal = self.selected.map(|i| {
            let site = &SITES[i];
            let objective = site.objectives[match self.tier {
                Tier::Easy => 0,
                Tier::Normal => 1,
                Tier::Hard => 2,
            }];
            json!({"site":self.site(), "survey":site.survey, "anchor_wu":site.anchor,
                "approach_wu":site.approach, "objective":objective, "tier":self.tier})
        });
        let candidates: [_; SITES.len()] = std::array::from_fn(|i| {
            json!({
                "site":SITES[i].name, "bit":1 << i, "score":self.scores[i],
            })
        });
        json!({
            "live":false, "tentative":!self.cleared, "proposal":proposal,
            "tick":self.previous.map(|p| p.0), "seed":self.seed, "tier":self.tier,
            "position_wu":self.previous.map(|p| p.1), "forward_xy":self.heading,
            "motion_wu_per_tick":self.motion, "available_mask":ALL & !self.unavailable,
            "visited_mask":self.visited, "eligible_mask":self.eligible(), "candidates":candidates,
            "challenger":self.challenger.map(|(i, since)| json!({"site":SITES[i].name,"since":since})),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FORD: Point = [-9., -12., 1.];
    const EAST: Point = [1., 0., 0.];
    const NORTH: Point = [0., 1., 0.];

    #[test]
    fn a_glance_does_not_redirect_the_proposal_but_a_sustained_turn_can() {
        let mut d = Director::default();
        d.observe(0, FORD, EAST, Tier::Normal, 73, false);
        assert_eq!(d.view()["proposal"]["site"], "wall_complex");
        assert_eq!(d.view()["tentative"], true);
        for t in 1..=SWITCH_TICKS {
            d.observe(t, FORD, NORTH, Tier::Normal, 73, true);
            assert_eq!(d.selected, Some(0));
        }
        d.observe(SWITCH_TICKS + 1, FORD, NORTH, Tier::Normal, 73, true);
        assert_eq!(d.view()["proposal"]["site"], "relic_temple");
        assert_eq!(d.view()["tentative"], false);
        assert_eq!(d.view()["live"], false);
    }

    #[test]
    fn sustained_travel_outweighs_looking_back_across_the_fork() {
        let mut d = Director::default();
        for t in 0..=45 {
            let at = [-9., -12. + t as f32 * 0.08, 1.];
            d.observe(t, at, EAST, Tier::Hard, 73, false);
        }
        assert_eq!(d.selected, Some(1));
        assert_eq!(
            d.view()["proposal"]["objective"],
            "recover_and_extract_relic"
        );
        d.observe(46, FORD, EAST, Tier::Easy, 73, true);
        assert_eq!(d.motion, [0.; 2]);
        assert_eq!(d.view()["proposal"]["objective"], "clear_guard_group");
    }

    #[test]
    fn rejected_layouts_and_visited_ground_are_excluded_without_a_payout() {
        let mut d = Director::default();
        d.unavailable = 1;
        d.observe(0, FORD, EAST, Tier::Hard, 73, false);
        assert_eq!(d.selected, Some(1));
        d.observe(1, SITES[1].anchor, EAST, Tier::Easy, 73, false);
        assert_eq!(d.visited, 2);
        assert_eq!(d.eligible(), 0);
        assert!(d.view()["proposal"].is_null());
        d.unavailable = 0;
        d.observe(2, FORD, NORTH, Tier::Hard, 73, true);
        assert_eq!(d.view()["proposal"]["objective"], "raid_defended_controls");
        d.observe(3, SITES[0].anchor, NORTH, Tier::Hard, 73, true);
        assert_eq!(d.visited, ALL);
        assert_eq!(d.selected, None);
    }

    #[test]
    fn a_missing_sample_breaks_a_turn_and_replay_is_deterministic() {
        let mut a = Director::default();
        let mut b = Director::default();
        for d in [&mut a, &mut b] {
            d.observe(0, FORD, EAST, Tier::Normal, 77, false);
            d.observe(1, FORD, NORTH, Tier::Normal, 77, false);
            d.observe(30, FORD, NORTH, Tier::Normal, 77, false);
            assert_eq!(d.selected, Some(0));
            d.observe(31, [f32::NAN; 3], NORTH, Tier::Normal, 77, false);
            assert!(d.view()["proposal"].is_null());
            d.observe(32, FORD, EAST, Tier::Easy, 77, true);
            assert_eq!(d.view()["proposal"]["objective"], "breach_defended_gate");
        }
        assert_eq!(a.view(), b.view());
    }
}
