//! Getting out of a notch (docs/live/bots/bots.md, section 3.2): a place
//! off the walking map, such as between two trees and a rock, where no step
//! is safe by the map and only a jump leads out.
//!
//! [`Trap::step`] counts the ticks a bot wants to be elsewhere without
//! leaving [`TRAP_RADIUS`]. After [`TRAP_TICKS`] of them it hops, one
//! direction after another from the way it wants to go, towards any side
//! the caller knows ground on. Pure.

use crate::brain::Vec3;

/// Never this far from where it was (world units, XY)...
pub const TRAP_RADIUS: f32 = 1.0;
/// ...for this many ticks of wanting to be elsewhere (8 s): longer than the
/// whole of [`super::Level`]'s escalation, twice.
pub const TRAP_TICKS: u32 = 240;
/// One hop: a few steps, a jump and the way through the air.
pub const HOP_TICKS: u32 = 38;
/// The steps before the jump. Halo 3's Chief hardly moves in the air unless
/// he was walking when he left the ground.
const RUN_UP: u32 = 8;
/// Jump is pressed this many ticks after them.
const PRESS_TICKS: u32 = 3;
/// The turns from the way it wants to go, the nearest first.
const TURNS: [f32; 8] = [0.0, 45.0, -45.0, 90.0, -90.0, 135.0, -135.0, 180.0];

/// One tick of a hop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hop {
    /// The world XY direction to push.
    pub dir: [f32; 2],
    pub jump: bool,
}

/// How long the bot has been held in one place.
#[derive(Clone, Debug, Default)]
pub struct Trap {
    held: Option<(Vec3, u32)>,
    /// The hop under way: its turn and its tick.
    hop: Option<(usize, u32)>,
    /// The way it wanted to go when the hops began.
    want: [f32; 2],
}

impl Trap {
    /// One tick of wanting to go to `goal` from `at`. `ground` says whether
    /// a world direction has ground to land on.
    pub fn step(&mut self, at: Vec3, goal: Vec3, ground: impl Fn([f32; 2]) -> bool) -> Option<Hop> {
        let want = [goal[0] - at[0], goal[1] - at[1]];
        let far = want[0].hypot(want[1]);
        if far <= TRAP_RADIUS {
            *self = Trap::default();
            return None;
        }
        let (from, ticks) = self.held.unwrap_or((at, 0));
        if super::dist_xy(from, at) > TRAP_RADIUS {
            *self = Trap { held: Some((at, 0)), ..Trap::default() };
            return None;
        }
        self.held = Some((from, ticks + 1));
        if ticks + 1 < TRAP_TICKS {
            return None;
        }
        let (turn, tick) = match self.hop {
            None => {
                self.want = [want[0] / far, want[1] / far];
                (0, 0)
            }
            Some((turn, tick)) if tick + 1 < HOP_TICKS => (turn, tick + 1),
            Some((turn, _)) => (turn + 1, 0),
        };
        let found = (turn..TURNS.len()).map(|t| (t, turned(self.want, TURNS[t]))).find(|&(t, d)| {
            // A hop under way is finished.
            (t == turn && tick > 0) || ground(d)
        });
        let Some((turn, dir)) = found else {
            // Every side tried: the count starts again.
            *self = Trap { held: Some((from, 0)), ..Trap::default() };
            return None;
        };
        self.hop = Some((turn, tick));
        Some(Hop { dir, jump: (RUN_UP..RUN_UP + PRESS_TICKS).contains(&tick) })
    }
}

fn turned(d: [f32; 2], degrees: f32) -> [f32; 2] {
    let (s, c) = degrees.to_radians().sin_cos();
    [d[0] * c - d[1] * s, d[0] * s + d[1] * c]
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOAL: Vec3 = [10.0, 0.0, 0.0];

    fn held(trap: &mut Trap, ticks: u32) -> Vec<Hop> {
        (0..ticks).filter_map(|_| trap.step([0.0; 3], GOAL, |_| true)).collect()
    }

    #[test]
    fn a_bot_that_stays_put_hops_every_way_then_counts_again() {
        let mut trap = Trap::default();
        assert!(held(&mut trap, TRAP_TICKS - 1).is_empty());
        let hops = held(&mut trap, HOP_TICKS * 8);
        assert_eq!(hops.len(), (HOP_TICKS * 8) as usize);
        assert_eq!(hops.iter().filter(|h| h.jump).count(), 8 * PRESS_TICKS as usize);
        assert!(hops[0].dir[0] > 0.99, "the way it wants to go is first: {:?}", hops[0]);
        assert!(hops[HOP_TICKS as usize * 7].dir[0] < -0.99, "and back is last");
        assert!(held(&mut trap, TRAP_TICKS / 2).is_empty(), "it counts again");
    }

    #[test]
    fn moving_on_or_arriving_ends_it() {
        let mut trap = Trap::default();
        held(&mut trap, TRAP_TICKS + 5);
        assert_eq!(trap.step([1.5, 0.0, 0.0], GOAL, |_| true), None);
        assert!(held(&mut trap, TRAP_TICKS - 1).is_empty());
        let mut near = Trap::default();
        assert!((0..TRAP_TICKS * 2).all(|_| near.step([9.5, 0.0, 0.0], GOAL, |_| true).is_none()));
    }

    #[test]
    fn it_hops_only_towards_ground() {
        let mut trap = Trap::default();
        let hops: Vec<Hop> =
            (0..TRAP_TICKS * 2).filter_map(|_| trap.step([0.0; 3], GOAL, |d| d[0] < -0.9)).collect();
        assert_eq!(hops.len(), HOP_TICKS as usize);
        assert!(hops.iter().all(|h| h.dir[0] < -0.9));
    }
}
