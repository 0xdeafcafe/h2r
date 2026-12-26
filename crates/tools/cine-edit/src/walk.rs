//! Somebody on their way along a path, as one animation.
//!
//! No script call walks an actor along a path. An animation may move the
//! body's first bone anywhere, though, and the actor goes with it: the
//! game's own scenes move everybody so. The build makes such an animation of
//! what the Body track plays and the way the Movement track takes
//! ([`Walk`]).

use crate::compile::tick;
use crate::play::{Flat, Player};
use crate::timeline::{Body, Kind, Vec3, What};

/// An animation the build makes of an actor on its way.
#[derive(Clone, Debug, PartialEq)]
pub struct Walk {
    /// The path of the graph the script plays it from, which holds nothing
    /// else.
    pub graph: String,
    /// The animations it is made of.
    pub plays: Vec<Play>,
    /// One for each of its frames, a tick each.
    pub steps: Vec<Step>,
}

impl Walk {
    /// What the animation is called in its graph.
    pub const ANIMATION: &'static str = "walk";
    /// The most steps one has: a frame count is 16 bits with a sign.
    pub const STEPS_MAX: usize = i16::MAX as usize;
}

/// An animation of the map a walk takes poses from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Play {
    pub graph: String,
    pub animation: String,
    pub looped: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// How far from the first step, turned so that the first faces along x.
    pub position: Vec3,
    /// How far it has turned since the first, radians.
    pub yaw: f64,
    /// The first is under the rest, and there is always one.
    pub poses: Vec<Pose>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The place of its animation in [`Walk::plays`].
    pub play: usize,
    /// How far in, in frames. Past the end a looped one starts over, and
    /// another stays at its last.
    pub frame: f64,
    /// How much of it is over the poses before it, 0 to 1.
    pub weight: f64,
}

/// The game leaves an animation by itself once it is over. A few frames more
/// than the script plays keep it going until the script stops it.
const SPARE: u32 = 2;

/// The part of a move that shows: until the actor's next one starts.
#[derive(Clone)]
pub(crate) struct Way<'a> {
    pub flat: &'a Flat,
    pub from: u32,
    pub to: u32,
    /// The animations its body plays meanwhile, by when they start.
    pub bodies: Vec<&'a Flat>,
}

/// Every actor's ways, by when they start.
pub(crate) fn ways(player: &Player) -> Vec<Way<'_>> {
    let flat = player.flat();
    let of = |f: &Flat, kind: Kind| {
        let actor = f.actor.clone();
        flat.iter()
            .filter(move |o| o.kind == kind && o.actor.is_some() && o.actor == actor)
    };
    let mut ways = Vec::new();
    for f in flat.iter().filter(|f| f.kind == Kind::Move) {
        let others = || of(f, Kind::Move).filter(move |o| !std::ptr::eq(*o, f));
        // Of two that start at once, the upper row's is the one.
        if others().any(|o| o.start == f.start && o.row < f.row) {
            continue;
        }
        let from = tick(f.start);
        let to = others()
            .filter(|o| o.start > f.start)
            .map(|o| tick(o.start))
            .fold(tick(f.end), u32::min);
        if from >= to {
            continue;
        }
        let bodies = of(f, Kind::Body)
            .filter(|b| tick(b.start) < to && tick(b.end) > from)
            .filter(|b| matches!(b.clip.what, What::Body(Body::Animation { .. })))
            .collect();
        ways.push(Way {
            flat: f,
            from,
            to,
            bodies,
        });
    }
    ways
}

impl Way<'_> {
    /// Where the actor is at a tick of it, and which way it faces.
    pub fn place(&self, player: &Player, tick: u32) -> Option<(Vec3, f64)> {
        let f = self.flat;
        player.moved(f, f64::from(tick).clamp(f.start, f.end))
    }

    /// How many steps [`Way::walk`] has.
    pub fn steps(&self) -> usize {
        (self.to - self.from + SPARE + 1) as usize
    }

    /// The way as an animation. None without anything for the body to do.
    pub fn walk(&self, player: &Player) -> Option<Walk> {
        if self.bodies.is_empty() {
            return None;
        }
        let (origin, facing) = self.place(player, self.from)?;
        let (sin, cos) = (libm::sin(facing), libm::cos(facing));
        let mut plays = Vec::new();
        let mut steps = Vec::with_capacity(self.steps());
        for i in 0..self.steps() as u32 {
            let tick = (self.from + i).min(self.to);
            let (position, yaw) = self.place(player, tick)?;
            let [x, y, z] = std::array::from_fn(|k| position[k] - origin[k]);
            steps.push(Step {
                position: [cos * x + sin * y, cos * y - sin * x, z],
                yaw: yaw - facing,
                poses: self.poses(&mut plays, f64::from(tick)),
            });
        }
        Some(Walk {
            graph: String::new(),
            plays,
            steps,
        })
    }

    /// What the body does at a main time, a later clip over an earlier one.
    /// Where none shows it stays as the last one left it, and before the
    /// first as that one begins.
    fn poses(&self, plays: &mut Vec<Play>, t: f64) -> Vec<Pose> {
        let started = || self.bodies.iter().copied().filter(|b| b.start <= t);
        let before = started()
            .filter(|b| b.end <= t)
            .max_by(|a, b| a.end.total_cmp(&b.end));
        let Some(under) = before.or(self.bodies.first().copied()) else {
            return Vec::new();
        };
        let at = t.clamp(under.start, under.end);
        let mut poses: Vec<Pose> = pose(plays, under, at, 1.0).into_iter().collect();
        for b in started().filter(|b| t < b.end && !std::ptr::eq(*b, under)) {
            let weight = b.weight(t);
            if weight >= 1.0 {
                poses.clear();
            }
            if weight > 0.0 {
                poses.extend(pose(plays, b, t, weight));
            }
        }
        poses
    }
}

/// A body clip as a pose at a main time.
fn pose(plays: &mut Vec<Play>, b: &Flat, t: f64, weight: f64) -> Option<Pose> {
    let What::Body(Body::Animation {
        graph,
        animation,
        looped,
    }) = &b.clip.what
    else {
        return None;
    };
    let play = Play {
        graph: graph.clone(),
        animation: animation.clone(),
        looped: *looped,
    };
    let play = plays.iter().position(|p| *p == play).unwrap_or_else(|| {
        plays.push(play);
        plays.len() - 1
    });
    Some(Pose {
        play,
        frame: b.content(t).max(0.0),
        weight,
    })
}
