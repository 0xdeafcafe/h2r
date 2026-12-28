//! Somebody on their way along a path, as one animation.
//!
//! No script call walks an actor along a path. An animation may move the
//! body's first bone anywhere, though, and the actor goes with it: the
//! game's own scenes move everybody so. The build makes such an animation of
//! what the Body track plays and the way the Movement track takes
//! ([`Walk`]).
//!
//! No call opens a mouth either. The build lays the shapes a Face clip keys
//! over the same animation, and makes one that stays in place where the
//! actor stands. Over a line, the clip's shapes are the mouth, and the
//! sound's own is left out ([`Say`]).

use key_curves::mouth::Amounts;

use crate::compile::tick;
use crate::play::{Flat, Player};
use crate::timeline::{Actor, Body, Kind, Vec3, What};

/// An animation the build makes of an actor on its way, or talking where it
/// stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Walk {
    /// The path of the graph the script plays it from, which holds nothing
    /// else.
    pub graph: String,
    /// The animations it is made of.
    pub plays: Vec<Play>,
    /// One for each of its frames, a tick each.
    pub steps: Vec<Step>,
    /// The object whose character has the mouth shapes, when a step has any.
    pub face: Option<String>,
    /// The actor has no way to go: what its animations move it by is kept.
    pub stands: bool,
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
    /// How much of each shape the mouth makes, over the poses.
    pub mouth: Amounts,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Which of the Body track's clips on the way it is of.
    pub clip: usize,
    /// The place of its animation in [`Walk::plays`].
    pub play: usize,
    /// How far in, in frames. Past the end a looped one starts over, and
    /// another stays at its last.
    pub frame: f64,
    /// How much of it is over the poses before it, 0 to 1.
    pub weight: f64,
}

/// A line with Face clips over it that shape its speaker's mouth. One of the
/// two has the say, for the whole line: a sound either moves the mouth or
/// doesn't.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Say {
    /// The Dialogue clip.
    pub line: u64,
    /// The Face clips, by when they start.
    pub faces: Vec<u64>,
    /// Where over the line they move the mouth, from one tick to another.
    pub laid: Vec<(u32, u32)>,
    /// How many ticks of the line they leave it shut for.
    pub shut: u32,
    /// The place of the line among the clips laid out.
    pub(crate) nth: usize,
}

impl Say {
    /// Whether the Face clips have the say. They have it once they move the
    /// mouth anywhere over the line. The sound's own mouth has it where the
    /// Body track plays nothing for them to be laid over.
    pub fn face(&self) -> bool {
        !self.laid.is_empty()
    }
}

/// What moves an actor's mouth at a time.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Mouth {
    /// Nothing does.
    #[default]
    Shut,
    /// A Face clip, by so much of each shape.
    Shapes(Amounts),
    /// The mouth the sound of a line has.
    Sound {
        /// The Dialogue clip.
        line: u64,
        sound: String,
        /// Ticks into the sound.
        time: f64,
    },
}

impl Player {
    /// What moves the mouth of each of the cast at `t`, in its order, as the
    /// build has it: the Face clip where there is an animation to lay it
    /// over, else what is said, unless a Face clip has the say in that line.
    pub fn mouths(&self, t: f64) -> Vec<Mouth> {
        let ways = ways(self);
        let says = says(self, &ways);
        let now = t.max(0.0) as u32;
        let mouth = |actor: &Actor| {
            let who = Some(actor.name.as_str());
            if standing(&ways, who, now, now + 1).is_empty()
                && let Some(shapes) = self.mouth_of(&actor.name, t)
            {
                return Mouth::Shapes(shapes);
            }
            let said = self.flat().iter().enumerate().rev().find_map(|(nth, f)| {
                let What::Dialogue(l) = &f.clip.what else {
                    return None;
                };
                let speaker = l.speaker.as_deref().or(f.actor.as_deref());
                (speaker == who && f.shows(t)).then_some((nth, f, l))
            });
            match said {
                Some((nth, f, l)) if !says.iter().any(|s| s.nth == nth && s.face()) => {
                    Mouth::Sound {
                        line: f.clip.id,
                        sound: l.sound.clone(),
                        time: f.content(t),
                    }
                }
                _ => Mouth::Shut,
            }
        };
        self.cast().iter().map(mouth).collect()
    }

    /// Who has the say in every line that has a Face clip over it, in the
    /// lines' order.
    pub fn says(&self) -> Vec<Say> {
        says(self, &ways(self))
    }
}

pub(crate) fn says(player: &Player, ways: &[Way<'_>]) -> Vec<Say> {
    let mut found = Vec::new();
    for (nth, f) in player.flat().iter().enumerate() {
        let What::Dialogue(l) = &f.clip.what else {
            continue;
        };
        let speaker = l.speaker.as_deref().or(f.actor.as_deref());
        let (from, to) = (tick(f.start), tick(f.end));
        let mut say = Say {
            line: f.clip.id,
            nth,
            ..Say::default()
        };
        let mut left = vec![(from, to)];
        for face in clips(player.flat(), speaker, Kind::Face).filter(|f| talks(f)) {
            let (a, b) = (tick(face.start).max(from), tick(face.end).min(to));
            if a >= b {
                continue;
            }
            say.faces.push(face.clip.id);
            let bare = standing(ways, speaker, a, b);
            let laid = bare.iter().fold(vec![(a, b)], |l, s| without(l, *s));
            left = laid.iter().fold(left, |l, s| without(l, *s));
            say.laid.extend(laid);
        }
        say.shut = left.iter().map(|(a, b)| b - a).sum();
        if !say.faces.is_empty() {
            found.push(say);
        }
    }
    found
}

/// What is left of `spans` without what is from one tick to another.
fn without(spans: Vec<(u32, u32)>, (from, to): (u32, u32)) -> Vec<(u32, u32)> {
    let parts = |(a, b): (u32, u32)| [(a, b.min(from)), (a.max(to), b)];
    let parts = spans.into_iter().flat_map(parts);
    parts.filter(|(a, b)| a < b).collect()
}

/// What of `from` to `to` the animations the build makes of an actor leave.
pub(crate) fn standing(
    ways: &[Way<'_>],
    actor: Option<&str>,
    from: u32,
    to: u32,
) -> Vec<(u32, u32)> {
    let mine = |w: &&Way<'_>| w.flat.actor.as_deref() == actor && w.walked();
    ways.iter()
        .filter(mine)
        .fold(vec![(from, to)], |left, way| way.leaves(left))
}

/// The game leaves an animation by itself once it is over. A few frames more
/// than the script plays keep it going until the script stops it.
const SPARE: u32 = 2;

/// The part of a move that shows, until the actor's next one starts. Or
/// where an actor stands and a Face clip moves its mouth.
#[derive(Clone)]
pub(crate) struct Way<'a> {
    /// The Movement clip, or the first Face clip on it.
    pub flat: &'a Flat,
    pub from: u32,
    pub to: u32,
    /// The animations its body plays meanwhile, by when they start.
    pub bodies: Vec<&'a Flat>,
}

/// An actor's clips of a kind, by when they start.
fn clips<'a>(
    flat: &'a [Flat],
    actor: Option<&'a str>,
    kind: Kind,
) -> impl Iterator<Item = &'a Flat> {
    flat.iter()
        .filter(move |f| f.kind == kind && actor.is_some() && f.actor.as_deref() == actor)
}

/// The animations an actor's body plays from one tick to another.
fn bodies<'a>(flat: &'a [Flat], actor: Option<&'a str>, from: u32, to: u32) -> Vec<&'a Flat> {
    clips(flat, actor, Kind::Body)
        .filter(|b| matches!(b.clip.what, What::Body(Body::Animation { .. })))
        .filter(|b| tick(b.start) < to && tick(b.end) > from)
        .collect()
}

/// Every actor's ways, by when they start, and then where they stand and
/// move their mouths.
pub(crate) fn ways(player: &Player) -> Vec<Way<'_>> {
    let mut ways = moves(player.flat());
    for actor in player.cast() {
        let more = still(player.flat(), &actor.name, &ways);
        ways.extend(more);
    }
    ways
}

fn moves(flat: &[Flat]) -> Vec<Way<'_>> {
    let mut ways = Vec::new();
    for f in flat.iter().filter(|f| f.kind == Kind::Move) {
        let actor = f.actor.as_deref();
        let others = || clips(flat, actor, Kind::Move).filter(move |o| !std::ptr::eq(*o, f));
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
        ways.push(Way {
            flat: f,
            from,
            to,
            bodies: bodies(flat, actor, from, to),
        });
    }
    ways
}

/// Whether a clip moves a mouth.
pub(crate) fn talks(f: &Flat) -> bool {
    let What::Face(face) = &f.clip.what else {
        return false;
    };
    face.mouth.as_ref().is_some_and(|m| !m.is_empty())
}

/// Where an actor stands and a Face clip moves its mouth: all of what the
/// Body track plays in one go there, so that nothing starts over when the
/// mouth does, without what `ways` have the actor for.
fn still<'a>(flat: &'a [Flat], actor: &'a str, ways: &[Way<'_>]) -> Vec<Way<'a>> {
    let actor = Some(actor);
    let talks: Vec<&Flat> = clips(flat, actor, Kind::Face)
        .filter(|f| talks(f))
        .collect();
    if talks.is_empty() {
        return Vec::new();
    }
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for b in bodies(flat, actor, 0, u32::MAX) {
        let (from, to) = (tick(b.start), tick(b.end));
        match runs.last_mut() {
            Some((_, end)) if from <= *end => *end = to.max(*end),
            _ => runs.push((from, to)),
        }
    }
    let mine = |w: &&Way<'_>| w.flat.actor.as_deref() == actor && w.walked();
    for way in ways.iter().filter(mine) {
        runs = way.leaves(runs);
    }
    let still = runs.into_iter().filter_map(|(from, to)| {
        let on = |f: &&&Flat| tick(f.start) < to && tick(f.end) > from;
        Some(Way {
            flat: talks.iter().find(on).copied()?,
            from,
            to,
            bodies: bodies(flat, actor, from, to),
        })
    });
    still.collect()
}

impl Way<'_> {
    /// Whether the actor goes anywhere on it.
    pub fn moves(&self) -> bool {
        self.flat.kind == Kind::Move
    }

    /// Whether an animation has the actor on it.
    pub fn walked(&self) -> bool {
        !self.bodies.is_empty() && self.steps() <= Walk::STEPS_MAX
    }

    /// The parts of `spans` it leaves.
    pub fn leaves(&self, spans: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
        without(spans, (self.from, self.to))
    }

    /// Where the actor is at a tick of it, and which way it faces. One that
    /// stands is at no distance from where it stood.
    pub fn place(&self, player: &Player, tick: u32) -> Option<(Vec3, f64)> {
        let f = self.flat;
        if !self.moves() {
            return Some(([0.0; 3], 0.0));
        }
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
        let who = self.flat.actor.as_deref()?;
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
                mouth: player.mouth_of(who, f64::from(tick)).unwrap_or_default(),
            });
        }
        let talks = steps.iter().any(|s| s.mouth != Amounts::default());
        let actor = player.cast().iter().find(|a| a.name == who);
        Some(Walk {
            graph: String::new(),
            plays,
            steps,
            face: actor.filter(|_| talks).map(|a| a.object.clone()),
            stands: !self.moves(),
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
        let nth = |b: &Flat| self.bodies.iter().position(|o| std::ptr::eq(*o, b));
        let mut pose = |b, t, weight| pose(plays, nth(b).unwrap_or(0), b, t, weight);
        let mut poses: Vec<Pose> = pose(under, at, 1.0).into_iter().collect();
        for b in started().filter(|b| t < b.end && !std::ptr::eq(*b, under)) {
            let weight = b.weight(t);
            if weight >= 1.0 {
                poses.clear();
            }
            if weight > 0.0 {
                poses.extend(pose(b, t, weight));
            }
        }
        poses
    }
}

/// A body clip, the `clip`th on the way, as a pose at a main time.
fn pose(plays: &mut Vec<Play>, clip: usize, b: &Flat, t: f64, weight: f64) -> Option<Pose> {
    let What::Body(Body::Animation {
        graph,
        animation,
        looped,
        ..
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
        clip,
        play,
        frame: b.content(t).max(0.0),
        weight,
    })
}
