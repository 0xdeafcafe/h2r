//! A body's joints (docs/tools/anim-edit/animation-documents.md, "The
//! rig"): how far each turns ([`Limit`]), a chain of bones that reaches a
//! point, and a bone that follows another for part of a clip.
//!
//! ```text
//!   shoulder ── elbow ── wrist ── hand ──► target
//!   the bones above the hand turn; none gets longer
//!   two of them: ik::solve. More: the points move from each end in turn
//!   until the hand is there. With limits: each joint turns as far as it
//!   may, the hand's end first, until no pass gets nearer.
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tags::anim_keys::{Kind, lerp};
use tags::anim_sample::NodeDefault;

use crate::clip::{Body, ease_over};
use crate::fit::near;
use crate::ik::{self, Limb, add, any_normal, arc, cross, dot, len, norm, part, scale, sub};
use crate::skeleton::parent_of;
use crate::turn::{IDENTITY, conj, hamilton, rotate, unit};
use crate::worn::{Local, rekey, worn};
use crate::{AnimDoc, Node};

/// How far a joint turns from the model's rest, in degrees.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Limit {
    /// A ball: the bone leans up to `swing` any way, and turns about its
    /// own length between the two of `twist`.
    Cone { swing: f32, twist: [f32; 2] },
    /// A hinge: about one axis alone, given as the bone rests, between the
    /// two of `range`.
    Hinge { axis: [f32; 3], range: [f32; 2] },
}

pub type Limits = BTreeMap<usize, Limit>;

impl Limit {
    pub fn check(&self) -> Result<(), String> {
        let range = |[from, to]: [f32; 2]| {
            if (-180.0..=180.0).contains(&from) && (from..=180.0).contains(&to) {
                Ok(())
            } else {
                Err(format!(
                    "a joint turns from {from} to {to}: give two of -180 to 180, the lower first"
                ))
            }
        };
        match *self {
            Self::Cone { swing, twist } => {
                if !(0.0..=180.0).contains(&swing) {
                    return Err("a cone is 0 to 180 degrees".into());
                }
                range(twist)
            }
            Self::Hinge { axis, range: r } => {
                norm(axis).ok_or("a hinge needs an axis")?;
                range(r)
            }
        }
    }

    /// `turn`, from rest, or the nearest to it the joint can make. The bone
    /// lies `along`.
    pub fn keep(&self, along: [f32; 3], turn: [f32; 4]) -> [f32; 4] {
        match *self {
            Self::Cone { swing, twist } => {
                let own = angle_about(along, turn);
                let lean = hamilton(turn, conj(turn_about(along, own)));
                let far = 2.0 * lean[3].abs().clamp(0.0, 1.0).acos();
                let (most, held) = (swing.to_radians(), within(own, twist));
                if far <= most && held == own {
                    return turn;
                }
                let lean = if far > most {
                    part(lean, most / far)
                } else {
                    lean
                };
                unit(hamilton(lean, turn_about(along, held)))
            }
            Self::Hinge { axis, range } => {
                let Some(axis) = norm(axis) else { return turn };
                turn_about(axis, within(angle_about(axis, turn), range))
            }
        }
    }
}

/// `angle` (radians) inside a range of degrees.
fn within(angle: f32, [from, to]: [f32; 2]) -> f32 {
    angle.clamp(from.to_radians(), to.to_radians())
}

fn turn_about(axis: [f32; 3], angle: f32) -> [f32; 4] {
    let (s, c) = (angle * 0.5).sin_cos();
    [axis[0] * s, axis[1] * s, axis[2] * s, c]
}

/// How much of `q` is about `axis`, in radians, half a turn at most.
fn angle_about(axis: [f32; 3], q: [f32; 4]) -> f32 {
    use std::f32::consts::{PI, TAU};
    let angle = 2.0 * dot([q[0], q[1], q[2]], axis).atan2(q[3]);
    match angle {
        a if a > PI => a - TAU,
        a if a < -PI => a + TAU,
        a => a,
    }
}

/// Which way a bone lies, as it rests: to the furthest joint after it. One
/// with none lies along x, as the game's skeletons are built.
fn along(nodes: &[Node], rest: &[NodeDefault], bone: usize) -> [f32; 3] {
    let after = (0..nodes.len()).filter(|&n| parent_of(nodes, n) == Some(bone));
    let far = after
        .map(|n| rest[n].translation)
        .max_by(|a, b| len(*a).total_cmp(&len(*b)));
    far.and_then(norm).unwrap_or([1.0, 0.0, 0.0])
}

/// A joint turned further than its limit, at its furthest frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Past {
    pub bone: usize,
    pub frame: usize,
    /// How far past, in degrees.
    pub by: f32,
}

/// The joints the clip turns past the limits it has, each at the frame
/// furthest past.
pub fn past_limits(doc: &AnimDoc, body: &Body) -> Result<Vec<Past>, String> {
    let limits = doc.limits();
    if limits.is_empty() {
        return Ok(Vec::new());
    }
    let joints = Joints {
        nodes: doc.nodes(),
        rest: body.rest,
        limits,
    };
    let frames = worn(doc, body)?;
    let one = |&bone: &usize| {
        let past = |local: &Local| {
            let turn = local.get(bone)?.0;
            let off = unit(hamilton(conj(joints.kept(bone, turn)), turn));
            Some(2.0 * off[3].abs().clamp(0.0, 1.0).acos().to_degrees())
        };
        let far = frames
            .iter()
            .enumerate()
            .filter_map(|(f, l)| Some((f, past(l)?)));
        far.max_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, by)| *by > 0.5)
            .map(|(frame, by)| Past { bone, frame, by })
    };
    Ok(limits.keys().filter_map(one).collect())
}

/// A body whose joints turn only so far.
pub(crate) struct Joints<'a> {
    pub nodes: &'a [Node],
    pub rest: &'a [NodeDefault],
    pub limits: &'a Limits,
}

impl Joints<'_> {
    /// `bone`'s local turn inside its limit.
    fn kept(&self, bone: usize, turn: [f32; 4]) -> [f32; 4] {
        let Some(limit) = self.limits.get(&bone) else {
            return turn;
        };
        let rest = self.rest[bone].rotation;
        let from_rest = unit(hamilton(conj(rest), turn));
        let kept = limit.keep(along(self.nodes, self.rest, bone), from_rest);
        if near(Kind::Rotation, kept, from_rest) {
            turn
        } else {
            unit(hamilton(rest, kept))
        }
    }

    /// Turn `bone` by `q` in the model's space, as far as it goes.
    fn turn(&self, local: &mut Local, bone: usize, q: [f32; 4]) {
        let w = ik::world(self.nodes, local);
        self.face(local, bone, hamilton(q, w[bone].0), &w);
    }

    /// Give `bone` a turn in the model's space, as far as it goes. `w` is
    /// where its parent is.
    fn face(&self, local: &mut Local, bone: usize, turn: [f32; 4], w: &[([f32; 4], [f32; 3])]) {
        let under = parent_of(self.nodes, bone).map_or(IDENTITY, |p| w[p].0);
        local[bone].0 = self.kept(bone, unit(hamilton(conj(under), turn)));
    }

    /// Turn the bones of `chain` but the last so that the last is at
    /// `target`, the bones between bent toward `pole`. The last keeps the
    /// turn it had. How far from the target it is left.
    pub(crate) fn reach(
        &self,
        local: &mut Local,
        chain: &[usize],
        target: [f32; 3],
        pole: Option<[f32; 3]>,
    ) -> Result<f32, String> {
        let w = ik::world(self.nodes, local);
        let mut at: Vec<[f32; 3]> = chain.iter().map(|&b| w[b].1).collect();
        let long: Vec<f32> = at.windows(2).map(|p| len(sub(p[1], p[0]))).collect();
        let whole: f32 = long.iter().sum();
        let &[.., end] = chain else {
            return Err("a chain has at least two bones".into());
        };
        if whole < 1e-5 {
            return Err("the chain has no length".into());
        }
        let had = w[end].0;
        let limb = match *chain {
            [upper, lower, end] => {
                let limb = Limb { upper, lower, end };
                let pole = pole.unwrap_or_else(|| ik::default_pole(&w, limb));
                ik::solve(self.nodes, local, limb, target, pole).map(|turns| (limb, turns))
            }
            _ => None,
        };
        if let Some((limb, (upper, lower))) = limb {
            local[limb.upper].0 = upper;
            local[limb.lower].0 = lower;
        } else {
            passes(&mut at, &long, target, pole);
            for (pair, to) in chain.windows(2).zip(at.windows(2)) {
                let w = ik::world(self.nodes, local);
                let q = arc(sub(w[pair[1]].1, w[pair[0]].1), sub(to[1], to[0]));
                local[pair[0]].0 = unit(hamilton(
                    conj(parent_of(self.nodes, pair[0]).map_or(IDENTITY, |p| w[p].0)),
                    hamilton(q, w[pair[0]].0),
                ));
            }
        }
        if chain[..chain.len() - 1]
            .iter()
            .any(|b| self.limits.contains_key(b))
        {
            self.settle(local, chain, target, whole);
        }
        let w = ik::world(self.nodes, local);
        self.face(local, end, had, &w);
        Ok(len(sub(w[end].1, target)))
    }

    /// Bring the end nearer by turning one joint at a time inside its
    /// limit, and keep the nearest it came.
    fn settle(&self, local: &mut Local, chain: &[usize], target: [f32; 3], whole: f32) {
        let end = chain[chain.len() - 1];
        for &b in &chain[..chain.len() - 1] {
            local[b].0 = self.kept(b, local[b].0);
        }
        let left = |local: &Local| len(sub(ik::world(self.nodes, local)[end].1, target));
        let mut best = (left(local), local.clone());
        for _ in 0..PASSES {
            if best.0 <= NEAR * whole {
                break;
            }
            for &b in chain[..chain.len() - 1].iter().rev() {
                let w = ik::world(self.nodes, local);
                self.turn(local, b, arc(sub(w[end].1, w[b].1), sub(target, w[b].1)));
            }
            let now = left(local);
            if now < best.0 {
                best = (now, local.clone());
            }
        }
        *local = best.1;
    }
}

const PASSES: usize = 48;
/// Near enough, of the chain's length.
const NEAR: f32 = 1e-4;

/// Move the points `at`, `long` apart, so the last is at `target` and the
/// first stays: by turns from the last back and from the first out.
fn passes(at: &mut [[f32; 3]], long: &[f32], target: [f32; 3], pole: Option<[f32; 3]>) {
    let (root, last) = (at[0], at.len() - 1);
    let whole: f32 = long.iter().sum();
    let to = sub(target, root);
    let way = |from: [f32; 3], to: [f32; 3]| norm(sub(to, from)).unwrap_or([1.0, 0.0, 0.0]);
    if len(to) >= whole {
        let dir = way(root, target);
        for i in 0..last {
            at[i + 1] = add(at[i], scale(dir, long[i]));
        }
        return;
    }
    let off = |p: [f32; 3], line: [f32; 3]| {
        let from = sub(p, root);
        sub(from, scale(line, dot(from, line)))
    };
    // A straight chain would fold back on itself: start it on a bow over the
    // way to the target, out to the pole's side or else to where it was.
    let line = way(root, at[last]);
    if at.iter().all(|p| len(off(*p, line)) < 1e-3 * whole) {
        let dir = way(root, target);
        let was = norm(off(at[last], dir)).filter(|_| dot(line, dir) < 0.9999);
        let side = pole
            .and_then(|p| norm(off(p, dir)))
            .or(was)
            .unwrap_or_else(|| any_normal(dir));
        let high = 0.5 * (whole * whole - dot(to, to)).max(0.0).sqrt();
        let mut done = 0.0;
        for (p, long) in at[1..last].iter_mut().zip(long) {
            done += long / whole;
            let over = scale(side, high * (done * std::f32::consts::PI).sin());
            *p = add(root, add(scale(to, done), over));
        }
    }
    for _ in 0..PASSES {
        if len(sub(at[last], target)) <= NEAR * whole {
            break;
        }
        at[last] = target;
        for i in (0..last).rev() {
            at[i] = add(at[i + 1], scale(way(at[i + 1], at[i]), long[i]));
        }
        at[0] = root;
        for i in 0..last {
            at[i + 1] = add(at[i], scale(way(at[i], at[i + 1]), long[i]));
        }
    }
    // Turn the bend round to the pole's side.
    let (Some(pole), Some(axis)) = (pole, norm(sub(at[last], root))) else {
        return;
    };
    let bend = at[1..last]
        .iter()
        .fold([0.0; 3], |sum, p| add(sum, off(*p, axis)));
    if let (Some(bend), Some(pole)) = (norm(bend), norm(off(pole, axis))) {
        let q = turn_about(axis, dot(cross(bend, pole), axis).atan2(dot(bend, pole)));
        for p in &mut at[1..last] {
            *p = add(root, rotate(q, sub(*p, root)));
        }
    }
}

/// The bones from `start` down to `end`. With no `start`, a hand's or a
/// foot's whole limb.
pub(crate) fn chain(
    nodes: &[Node],
    start: Option<usize>,
    end: usize,
) -> Result<Vec<usize>, String> {
    let start = match start {
        Some(start) => start,
        None => ik::limb(nodes, end).map(|l| l.upper).ok_or_else(|| {
            format!("bone {end} ends no arm or leg: say which bone its chain starts at")
        })?,
    };
    let mut bones = vec![end];
    let mut at = end;
    while at != start {
        at = parent_of(nodes, at)
            .filter(|_| bones.len() <= nodes.len())
            .ok_or_else(|| format!("bone {start} is not above bone {end}"))?;
        bones.push(at);
    }
    if bones.len() < 2 {
        return Err("a chain has at least two bones".into());
    }
    bones.reverse();
    Ok(bones)
}

/// Whether `bone` is `above` or below it.
fn under(nodes: &[Node], bone: usize, above: usize) -> bool {
    let mut at = Some(bone);
    for _ in 0..=nodes.len() {
        match at {
            Some(b) if b == above => return true,
            Some(b) => at = parent_of(nodes, b),
            None => return false,
        }
    }
    false
}

/// The frames an edit is for, both included, and how many each side it
/// comes on and goes off over.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stretch {
    pub from: usize,
    pub to: usize,
    pub ease: usize,
}

impl Stretch {
    /// How much of the edit each frame shows.
    fn weights(self, frames: usize) -> Result<Vec<f32>, String> {
        let ramp = ease_over(0.0, (self.ease + 1) as f64)?;
        let away = |f: usize| self.from.saturating_sub(f).max(f.saturating_sub(self.to));
        Ok((0..frames)
            .map(|f| match away(f) {
                0 => 1.0,
                d if d > self.ease => 0.0,
                d => ramp.at((self.ease + 1 - d) as f64),
            })
            .collect())
    }
}

/// Where a chain's end goes: a point in the model, or one that rides on a
/// bone and is given as it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Goal {
    pub at: [f32; 3],
    pub on: Option<usize>,
}

/// Bring `chain`'s end to `goal` over a stretch, `much` of the way. How far
/// off the furthest frame of the stretch is left.
pub(crate) fn reach(
    doc: &mut AnimDoc,
    body: &Body,
    chain: &[usize],
    goal: Goal,
    pole: Option<[f32; 3]>,
    much: f32,
    stretch: Stretch,
) -> Result<f32, String> {
    let nodes = doc.nodes().to_vec();
    if goal.on.is_some_and(|b| under(&nodes, b, chain[0])) {
        return Err("the bone to reach for moves with the chain".into());
    }
    let weights = stretch.weights(doc.frames())?;
    let limits = doc.limits().clone();
    let joints = Joints {
        nodes: &nodes,
        rest: body.rest,
        limits: &limits,
    };
    let mut local = worn(doc, body)?;
    let mut worst = 0.0_f32;
    for (now, w) in local.iter_mut().zip(&weights).filter(|(_, w)| **w > 0.0) {
        let world = ik::world(&nodes, now);
        let target = goal
            .on
            .map_or(goal.at, |b| add(world[b].1, rotate(world[b].0, goal.at)));
        let mut bent = now.clone();
        let left = joints.reach(&mut bent, chain, target, pole)?;
        if *w == 1.0 {
            worst = worst.max(left);
        }
        for &b in chain {
            now[b].0 = blend(now[b].0, bent[b].0, w * much);
        }
    }
    for &b in chain {
        rekey(doc, body, b, Kind::Rotation, &local, &|f| weights[f] > 0.0);
    }
    Ok(worst)
}

fn blend(a: [f32; 4], b: [f32; 4], w: f32) -> [f32; 4] {
    if w >= 1.0 {
        b
    } else {
        unit(lerp(Kind::Rotation, a, b, w))
    }
}

/// Hold `bone` to `of` as they are at the stretch's first frame, whatever
/// its own parent does.
pub(crate) fn follow(
    doc: &mut AnimDoc,
    body: &Body,
    bone: usize,
    of: usize,
    stretch: Stretch,
) -> Result<(), String> {
    let nodes = doc.nodes().to_vec();
    if under(&nodes, of, bone) {
        return Err(format!(
            "bone {of} moves with bone {bone}, so it cannot be followed by it"
        ));
    }
    let mut local = worn(doc, body)?;
    let mut weights = stretch.weights(doc.frames())?;
    // Before it takes hold there is nothing to come round to.
    weights[..stretch.from].fill(0.0);
    let start = ik::world(&nodes, &local[stretch.from]);
    let back = conj(start[of].0);
    let held = (
        hamilton(back, start[bone].0),
        rotate(back, sub(start[bone].1, start[of].1)),
    );
    for (now, w) in local.iter_mut().zip(&weights).filter(|(_, w)| **w > 0.0) {
        let world = ik::world(&nodes, now);
        let (turn, at) = world[of];
        let (turn, at) = (hamilton(turn, held.0), add(at, rotate(turn, held.1)));
        let (turn, at) = match parent_of(&nodes, bone).map(|p| world[p]) {
            Some((under, from)) => (
                hamilton(conj(under), turn),
                rotate(conj(under), sub(at, from)),
            ),
            None => (turn, at),
        };
        let was = now[bone];
        now[bone] = (
            blend(was.0, unit(turn), *w),
            add(was.1, scale(sub(at, was.1), *w)),
        );
    }
    for kind in [Kind::Rotation, Kind::Translation] {
        rekey(doc, body, bone, kind, &local, &|f| weights[f] > 0.0);
    }
    Ok(())
}

/// Bring every joint with a limit inside it, over the stretch. The bones
/// that were outside.
pub(crate) fn keep_limits(
    doc: &mut AnimDoc,
    body: &Body,
    from: usize,
    to: usize,
) -> Result<Vec<usize>, String> {
    let nodes = doc.nodes().to_vec();
    let limits = doc.limits().clone();
    let joints = Joints {
        nodes: &nodes,
        rest: body.rest,
        limits: &limits,
    };
    let mut local = worn(doc, body)?;
    let mut out = Vec::new();
    for &bone in limits.keys() {
        let mut moved = vec![false; local.len()];
        for f in from..=to {
            let kept = joints.kept(bone, local[f][bone].0);
            moved[f] = kept != local[f][bone].0;
            local[f][bone].0 = kept;
        }
        if moved.contains(&true) {
            rekey(doc, body, bone, Kind::Rotation, &local, &|f| moved[f]);
            out.push(bone);
        }
    }
    Ok(out)
}

impl AnimDoc {
    /// How far the joints turn, by bone. One not here turns freely.
    pub fn limits(&self) -> &Limits {
        &self.limits
    }
}

#[cfg(test)]
#[path = "rig_tests.rs"]
mod tests;
