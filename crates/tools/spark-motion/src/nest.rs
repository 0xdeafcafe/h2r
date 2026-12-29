//! His place at the end of the status bar, and the way between it and where
//! he hovers. He comes out of it small and faint, rises first and goes
//! across after, and goes home the same way.

use crate::{Pose, mix};

/// How long the way takes, in seconds.
pub const TIME: f32 = 0.5;
/// How large he is as he leaves his place, and how much of him shows.
const SMALL: f32 = 0.25;
const FAINT: f32 = 0.4;
/// The longest a single step takes him: the first frames of a window are
/// slow, and he is seen on his way all the same.
const LONGEST: f32 = 0.05;

/// How far he is out of his place: at first he is in it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Nest {
    out: f32,
}

/// Him on his way, of what he is where he hovers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    pub size: f32,
    /// How much of him shows, 0 to 1.
    pub seen: f32,
}

impl Nest {
    pub fn is_in(&self) -> bool {
        self.out <= 0.0
    }

    pub fn is_out(&self) -> bool {
        self.out >= 1.0
    }

    /// `dt` further out, or home. He may turn round on the way.
    pub fn step(&mut self, out: bool, dt: f32) {
        let by = dt.clamp(0.0, LONGEST) / TIME;
        self.out = if out { (self.out + by).min(1.0) } else { (self.out - by).max(0.0) };
    }

    /// There at once, or gone at once: Reduce Motion.
    pub fn put(&mut self, out: bool) {
        self.out = if out { 1.0 } else { 0.0 };
    }

    /// He is out of sight for a moment, and does not fly meanwhile. One who
    /// has yet to come out does so once he can be seen.
    pub fn unseen(&mut self, out: bool) {
        if !out || !self.is_in() {
            self.put(out);
        }
    }

    /// How much of the way he has behind him, 0 to 1: quick out of his
    /// place, and slower as he arrives.
    pub fn way(&self) -> f32 {
        1.0 - (1.0 - self.out.clamp(0.0, 1.0)).powi(3)
    }
}

/// Puts `pose` where he is `way` of the way from the middle of his place,
/// `from`, to where it has him.
pub fn fly(pose: &mut Pose, from: [f32; 2], way: f32) -> Flight {
    let size = mix(SMALL, 1.0, way * way.sqrt());
    pose.at = [mix(from[0], pose.at[0], way * way), mix(from[1], pose.at[1], way)];
    pose.float = pose.float.map(|f| f * size);
    Flight { size, seen: mix(FAINT, 1.0, way) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Body, Mood, Want};

    const FROM: [f32; 2] = [1424.0, 888.0];
    const HOME: [f32; 2] = [1388.0, 796.0];
    const FRAME: f32 = 1.0 / 60.0;

    fn hovers() -> Pose {
        let want = Want { at: HOME, look: None, mood: Mood::Calm, met: false, points: false, still: false, away: false, carried: false };
        Body::default().step(want, 0.0)
    }

    /// Every frame of a way out, or home.
    fn frames(out: bool) -> Vec<(Pose, Flight)> {
        let mut nest = Nest::default();
        nest.put(!out);
        let mut all = Vec::new();
        for _ in 0..40 {
            let mut pose = hovers();
            let flight = fly(&mut pose, FROM, nest.way());
            all.push((pose, flight));
            nest.step(out, FRAME);
        }
        all
    }

    #[test]
    fn he_starts_in_the_middle_of_his_place_and_ends_where_he_hovers() {
        let all = frames(true);
        assert_eq!((all[0].0.at, all[0].1), (FROM, Flight { size: 0.25, seen: 0.4 }));
        let (pose, flight) = all[39];
        assert!((pose.at[0] - HOME[0]).abs() < 0.01 && (pose.at[1] - HOME[1]).abs() < 0.01, "{pose:?}");
        assert_eq!(flight, Flight { size: 1.0, seen: 1.0 });
    }

    #[test]
    fn he_only_grows_as_he_comes_and_only_shrinks_as_he_goes() {
        for out in [true, false] {
            for pair in frames(out).windows(2) {
                let (from, to) = if out { (&pair[0], &pair[1]) } else { (&pair[1], &pair[0]) };
                assert!(to.1.size >= from.1.size && to.1.seen >= from.1.seen, "{pair:?}");
                assert!(to.0.at[1] <= from.0.at[1] && to.0.at[0] <= from.0.at[0], "{pair:?}");
            }
        }
    }

    #[test]
    fn the_way_home_is_the_way_he_came() {
        let (out, home) = (frames(true), frames(false));
        // Half a second at 60 frames a second.
        for n in 0..=30 {
            let (a, b) = (out[n].0.at, home[30 - n].0.at);
            assert!((a[0] - b[0]).abs() < 0.1 && (a[1] - b[1]).abs() < 0.1, "{n}: {a:?} {b:?}");
        }
    }

    #[test]
    fn it_takes_half_a_second_and_a_slow_frame_does_not_swallow_it() {
        let mut nest = Nest::default();
        for _ in 0..29 {
            nest.step(true, FRAME);
        }
        assert!(!nest.is_out());
        for _ in 0..2 {
            nest.step(true, FRAME);
        }
        assert!(nest.is_out());
        let mut slow = Nest::default();
        slow.step(true, 3.0);
        assert!(!slow.is_out() && !slow.is_in());
    }

    #[test]
    fn he_turns_round_where_he_is() {
        let mut nest = Nest::default();
        for _ in 0..10 {
            nest.step(true, FRAME);
        }
        let there = nest.way();
        nest.step(false, FRAME);
        assert!(nest.way() < there && there - nest.way() < 0.1, "he jumped");
    }

    #[test]
    fn out_of_sight_he_does_not_fly() {
        let mut nest = Nest::default();
        nest.unseen(true);
        assert!(nest.is_in(), "he came out with nobody there to see it");
        nest.step(true, FRAME);
        nest.unseen(true);
        assert!(nest.is_out());
        nest.unseen(false);
        assert!(nest.is_in());
    }
}
