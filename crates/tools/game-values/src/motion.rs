//! What the values of a jump, a fall and a shield come to.
//!
//! The globals hold a fall twice: the distances (6, 10 and 14 on the disc)
//! and the speeds something lands at (6.205, 8.011 and 9.479). The game
//! reads the speeds (`crates/engine/sim-objects/src/biped/post/probe.rs`),
//! and nothing that reads the distances is known. The pairs agree for a
//! gravity of 3.208, but the world falls at [`GRAVITY`], so a drop reaches
//! those speeds after 4.6, 7.7 and 10.8 units. All of this is worked out
//! from the numbers; docs/apps/studio/globals-editor.md says how to measure
//! it in a game.

/// How fast the world pulls, in world units a second squared (the float at
/// `0x4455d8`; docs/engine/sim-objects/object-update-bodies-units.md).
pub const GRAVITY: f32 = 4.171_259_4;

/// How many points a curve is drawn with.
const POINTS: usize = 48;

/// How high someone gets who leaves the ground at `speed`.
pub fn jump_height(speed: f32) -> f32 {
    speed * speed / (2.0 * GRAVITY)
}

/// How long they are in the air, landing as high as they left.
pub fn air_time(speed: f32) -> f32 {
    2.0 * speed.max(0.0) / GRAVITY
}

/// The drop after which something lands at `speed`.
pub fn drop_of(speed: f32) -> f32 {
    jump_height(speed)
}

/// The speed something lands at after a drop.
pub fn landing_speed(drop: f32) -> f32 {
    (2.0 * GRAVITY * drop.max(0.0)).sqrt()
}

/// How long it takes to reach `speed`; `None` when it is never reached.
pub fn up_to_speed(speed: f32, gain: f32) -> Option<f32> {
    (gain > 0.0 && speed >= 0.0).then(|| speed / gain)
}

/// How high a jump is at each moment.
pub fn jump_curve(speed: f32) -> Vec<[f32; 2]> {
    let whole = air_time(speed);
    (0..=POINTS)
        .map(|n| {
            let at = whole * n as f32 / POINTS as f32;
            [at, (speed * at - GRAVITY * at * at / 2.0).max(0.0)]
        })
        .collect()
}

/// The three speeds of a fall, and the harm between the first two.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fall {
    /// Landing this fast starts to hurt.
    pub hurts: f32,
    /// Landing this fast does the most harm a landing does.
    pub most: f32,
    /// This fast it kills, whatever is left.
    pub kills: f32,
    /// The least and the most harm, in points.
    pub damage: [f32; 2],
}

impl Fall {
    /// The harm of a drop, short of the one that kills.
    pub fn harm(&self, drop: f32) -> f32 {
        let speed = landing_speed(drop);
        if speed < self.hurts {
            return 0.0;
        }
        let span = self.most - self.hurts;
        let along = if span > 0.0 { ((speed - self.hurts) / span).min(1.0) } else { 1.0 };
        self.damage[0] + (self.damage[1] - self.damage[0]) * along
    }

    /// The harm of each drop up to `reach` units.
    pub fn curve(&self, reach: f32) -> Vec<[f32; 2]> {
        let mut drops: Vec<f32> = (0..=POINTS).map(|n| reach * n as f32 / POINTS as f32).collect();
        // Its corners, so that no step is drawn as a slope.
        for speed in [self.hurts, self.most] {
            let at = drop_of(speed);
            drops.extend([at.next_down(), at].into_iter().filter(|d| (0.0..=reach).contains(d)));
        }
        drops.sort_by(f32::total_cmp);
        drops.into_iter().map(|d| [d, self.harm(d)]).collect()
    }

    /// Why the three speeds are not in order, if they are not.
    pub fn wrong(&self) -> Option<&'static str> {
        if self.hurts > self.most {
            Some("It starts to hurt at a higher speed than it hurts most at")
        } else if self.most > self.kills {
            Some("It kills at a lower speed than it hurts most at")
        } else {
            None
        }
    }
}

/// What fills up again after the last hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Refill {
    /// All of it, in points.
    pub whole: f32,
    /// Seconds without a hit before it starts.
    pub waits: f32,
    /// Seconds from empty to full.
    pub takes: f32,
}

impl Refill {
    /// How much there is `at` seconds after the hit that emptied it.
    pub fn at(&self, at: f32) -> f32 {
        if at < self.waits {
            0.0
        } else if self.takes <= 0.0 {
            self.whole
        } else {
            self.whole * ((at - self.waits) / self.takes).min(1.0)
        }
    }

    /// When it is full again.
    pub fn full(&self) -> f32 {
        self.waits.max(0.0) + self.takes.max(0.0)
    }

    /// Its four corners, up to `until` seconds.
    pub fn curve(&self, until: f32) -> Vec<[f32; 2]> {
        let mut at = vec![0.0, self.waits.max(0.0), self.full(), until];
        at.retain(|t| *t <= until);
        at.into_iter().map(|t| [t, self.at(t)]).collect()
    }
}

/// Which of the three speeds of a fall is changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landing {
    Hurts,
    Most,
    Kills,
}

/// A number to write: its field, and its place in it for a pair.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Write {
    pub path: &'static str,
    pub part: Option<usize>,
    pub value: f32,
}

/// The two numbers a changed landing speed is written as: the speed, which
/// the game reads, and the drop that reaches it, which people read.
pub fn fall_edit(which: Landing, speed: f32) -> [Write; 2] {
    const SPEEDS: &str = "falling_damage[0].harmful_falling_velocity";
    const DROPS: &str = "falling_damage[0].harmful_falling_distance";
    let speed = speed.max(0.0);
    let (speeds, drops, part) = match which {
        Landing::Hurts => (SPEEDS, DROPS, Some(0)),
        Landing::Most => (SPEEDS, DROPS, Some(1)),
        Landing::Kills => {
            ("falling_damage[0].maximum_falling_velocity", "falling_damage[0].maximum_falling_distance", None)
        }
    };
    [Write { path: speeds, part, value: speed }, Write { path: drops, part, value: drop_of(speed) }]
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISC: Fall = Fall { hurts: 6.205, most: 8.011, kills: 9.479, damage: [0.0, 125.0] };

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.05
    }

    #[test]
    fn the_discs_jump_is_one_unit_and_a_seventh_and_a_second_and_a_half() {
        assert!((jump_height(3.08) - 1.14).abs() < 0.005, "{}", jump_height(3.08));
        assert!(near(air_time(3.08), 1.5));
        let curve = jump_curve(3.08);
        let top = curve.iter().map(|p| p[1]).fold(0.0, f32::max);
        assert!((top - jump_height(3.08)).abs() < 0.001);
        assert_eq!((curve[0], curve.last().unwrap()[1]), ([0.0, 0.0], 0.0));
    }

    #[test]
    fn the_discs_fall_speeds_are_drops_of_4_6_and_7_7_and_10_8() {
        for (speed, drop) in [(DISC.hurts, 4.6), (DISC.most, 7.7), (DISC.kills, 10.8)] {
            assert!(near(drop_of(speed), drop), "{speed} is a drop of {}", drop_of(speed));
            assert!((landing_speed(drop_of(speed)) - speed).abs() < 0.001);
        }
        // The distances beside them on the disc are for a weaker pull.
        for (speed, written) in [(DISC.hurts, 6.0_f32), (DISC.most, 10.0), (DISC.kills, 14.0)] {
            assert!((speed * speed / (2.0 * written) - 3.208).abs() < 0.002);
        }
    }

    #[test]
    fn a_fall_hurts_from_the_first_speed_to_the_second() {
        assert_eq!(DISC.harm(4.5), 0.0);
        assert_eq!(DISC.harm(8.0), 125.0);
        assert!((1.0..124.0).contains(&DISC.harm(6.0)));
        assert!(DISC.curve(12.0).windows(2).all(|w| w[0][0] <= w[1][0] && w[0][1] <= w[1][1]));
        assert_eq!(DISC.wrong(), None);
        assert!(Fall { hurts: 9.0, ..DISC }.wrong().is_some());
        assert!(Fall { kills: 7.0, ..DISC }.wrong().is_some());
        // One speed for both is a step.
        assert_eq!(Fall { most: 6.205, ..DISC }.harm(4.7), 125.0);
    }

    #[test]
    fn a_fall_is_written_as_its_speed_and_its_drop() {
        let [speed, drop] = fall_edit(Landing::Hurts, 7.0);
        assert_eq!((speed.path, speed.part, speed.value), ("falling_damage[0].harmful_falling_velocity", Some(0), 7.0));
        assert_eq!((drop.path, drop.part), ("falling_damage[0].harmful_falling_distance", Some(0)));
        assert!(near(drop.value, 5.9), "{}", drop.value);
        assert_eq!(fall_edit(Landing::Most, 8.0)[1].part, Some(1));
        assert_eq!(fall_edit(Landing::Kills, 9.0)[1].path, "falling_damage[0].maximum_falling_distance");
        assert_eq!(fall_edit(Landing::Kills, -1.0)[0].value, 0.0);
    }

    #[test]
    fn a_shield_waits_and_then_fills() {
        let shield = Refill { whole: 70.0, waits: 5.0, takes: 2.0 };
        assert_eq!([0.0, 4.9, 6.0, 7.0, 30.0].map(|t| shield.at(t)), [0.0, 0.0, 35.0, 70.0, 70.0]);
        assert_eq!(shield.full(), 7.0);
        assert_eq!(shield.curve(16.0), [[0.0, 0.0], [5.0, 0.0], [7.0, 70.0], [16.0, 70.0]]);
        assert_eq!(Refill { takes: 0.0, ..shield }.at(5.0), 70.0);
    }

    #[test]
    fn getting_up_to_speed_is_the_speed_over_what_is_gained() {
        assert!((up_to_speed(2.5, 9.6).unwrap() - 0.26).abs() < 0.001);
        assert!((up_to_speed(0.9, 4.8).unwrap() - 0.1875).abs() < 0.001);
        assert_eq!(up_to_speed(2.5, 0.0), None);
    }
}
