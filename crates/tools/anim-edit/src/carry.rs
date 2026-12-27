//! A clip made on another skeleton, worn by this one. Where
//! [`crate::retarget`] carries a turn in its bone's own axes, for skeletons
//! made alike, this carries it through the model: how far a bone has turned
//! from rest there is how far ours turns, however its axes lie. Arms and
//! legs held otherwise at rest are first brought to how theirs are held.

use std::sync::Arc;

use tags::anim_keys::Kind;
use tags::anim_sample::NodeDefault;

use crate::clip::Body;
use crate::fit::{fit, near};
use crate::ik::{self, Limb, add, arc, len, scale, sub};
use crate::matching::{Matched, Skeleton, Stand};
use crate::skeleton::{parent_of, tree_order};
use crate::turn::{IDENTITY, conj, hamilton, rotate, unit};
use crate::worn::Local;
use crate::{AnimDoc, foot, matching};

/// How a clip is fitted to the one who wears it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// Our units in one of the clip's, or `None` for as much as our legs are
    /// longer than theirs.
    pub size: Option<f32>,
    /// A foot that stands does not slide.
    pub feet: bool,
    /// Hands go where theirs went, not only as their arms turned: two that
    /// met still meet.
    pub hands: bool,
    /// He goes where they went. Otherwise he stays on the spot, and only
    /// sways and bobs.
    pub walks: bool,
}

impl Default for Fit {
    fn default() -> Self {
        Self {
            size: None,
            feet: true,
            hands: false,
            walks: true,
        }
    }
}

/// A clip on its new skeleton, and what could not be done for it.
#[derive(Debug)]
pub struct Carried {
    pub clip: AnimDoc,
    pub notes: Vec<String>,
}

/// How many frames a foot takes to come to its place, and to leave it.
const EASE: usize = 3;

/// `clip`, made on `from`, as a clip of `to` called `name`, by `matched`
/// ([`crate::match_bones`]).
pub fn carry(
    clip: &AnimDoc,
    from: &[NodeDefault],
    to: Skeleton<'_>,
    matched: &Matched,
    how: &Fit,
    name: String,
) -> Result<Carried, String> {
    let flat = clip.flattened();
    let clip = flat.as_ref().unwrap_or(clip);
    let work = Work::new(clip, from, to, matched, how)?;
    let mut frames: Vec<Local> = Vec::with_capacity(clip.frames());
    let first = work.theirs(0)?[work.hips.0].at;
    let last = work.theirs(clip.frames() - 1)?[work.hips.0].at;
    let gone = sub(last, first);
    for f in 0..clip.frames() {
        let theirs = work.theirs(f)?;
        let along = f as f32 / (clip.frames() - 1).max(1) as f32;
        let back = if how.walks {
            [0.0; 3]
        } else {
            [gone[0] * along, gone[1] * along, 0.0]
        };
        frames.push(work.ours(&theirs, back));
    }
    let mut out = AnimDoc::new(name, clip.frames(), to.nodes.to_vec())?;
    for bone in work.keyed() {
        let rest = &to.rest[bone];
        let turns: Vec<[f32; 4]> = frames.iter().map(|local| local[bone].0).collect();
        put(&mut out, bone, Kind::Rotation, rest.rotation, &turns);
        if bone == work.hips.1 {
            let wide = |[x, y, z]: [f32; 3]| [x, y, z, 0.0];
            let places: Vec<[f32; 4]> = frames.iter().map(|local| wide(local[bone].1)).collect();
            put(
                &mut out,
                bone,
                Kind::Translation,
                wide(rest.translation),
                &places,
            );
        }
    }
    let mut notes = Vec::new();
    let slides = clip.channels().any(|(n, kind, keys)| {
        kind == Kind::Translation && n != work.hips.0 && work.of[n].is_some() && slid(keys)
    });
    if slides {
        notes.push("Only the turns of its bones are used, and where the hips go: his bones keep their lengths".to_owned());
    }
    if how.feet {
        let body = Body {
            rest: to.rest,
            overlay: false,
        };
        // On the spot, the ground goes by under him.
        let share = if how.walks { 0.0 } else { work.size / (clip.frames() - 1).max(1) as f32 };
        let travel = rotate(work.facing, [gone[0] * share, gone[1] * share, 0.0]);
        match foot::contacts(&out, &body, travel) {
            Ok(contacts) => foot::lock(&mut out, &body, &contacts, travel, EASE)?,
            Err(why) => notes.push(format!("His feet were left as they are: {why}")),
        }
    }
    Ok(Carried { clip: out, notes })
}

/// Whether keys change a bone's place, and not only write its rest.
fn slid(keys: &[crate::Key]) -> bool {
    keys.windows(2)
        .any(|k| !near(Kind::Translation, k[0].value, k[1].value))
}

/// Keys for a bone that is ever away from rest.
fn put(out: &mut AnimDoc, bone: usize, kind: Kind, rest: [f32; 4], want: &[[f32; 4]]) {
    if want.iter().any(|v| !near(kind, *v, rest)) {
        out.tracks
            .insert((bone, kind), Arc::new(fit(kind, &[], want)));
    }
}

/// What every frame is worked out from.
struct Work<'a> {
    clip: &'a AnimDoc,
    from: &'a [NodeDefault],
    to: Skeleton<'a>,
    /// Ours for each of theirs, and theirs for each of ours.
    of: Vec<Option<usize>>,
    by: Vec<Option<usize>>,
    /// How both stand at rest: theirs, ours, and ours with its limbs held as
    /// theirs are.
    theirs: Vec<Stand>,
    rest: Vec<Stand>,
    held: Vec<[f32; 4]>,
    order: Vec<usize>,
    limbs: Vec<Limb>,
    /// What carries the body: theirs and ours.
    hips: (usize, usize),
    facing: [f32; 4],
    size: f32,
    hands: bool,
}

impl<'a> Work<'a> {
    fn new(
        clip: &'a AnimDoc,
        from: &'a [NodeDefault],
        to: Skeleton<'a>,
        matched: &Matched,
        how: &Fit,
    ) -> Result<Self, String> {
        let source = Skeleton {
            nodes: clip.nodes(),
            rest: from,
        };
        let (theirs, rest) = (source.at_rest()?, to.at_rest()?);
        let mut of = vec![None; theirs.len()];
        let mut by = vec![None; rest.len()];
        for (s, t) in matched.pairs() {
            let (Some(a), Some(b)) = (of.get_mut(s), by.get_mut(t)) else {
                return Err("the bones were matched on other skeletons".to_owned());
            };
            (*a, *b) = (Some(t), Some(s));
        }
        let order: Vec<usize> = tree_order(to.nodes).into_iter().map(|(i, _)| i).collect();
        let hips = order
            .iter()
            .find_map(|&t| Some((by[t]?, t)))
            .ok_or("none of its bones is matched to one of his")?;
        let limbs = ik::limbs(to.nodes);
        let size = match how.size {
            Some(size) => size,
            None => legs(&theirs, &rest, &by, hips),
        };
        let mut work = Self {
            clip,
            from,
            to,
            of,
            by,
            theirs,
            rest,
            held: Vec::new(),
            order,
            limbs,
            hips,
            facing: matched.facing,
            size,
            hands: how.hands,
        };
        work.held = work.hold();
        Ok(work)
    }

    /// The bones of ours that may turn.
    fn keyed(&self) -> impl Iterator<Item = usize> + '_ {
        let bends = |i: usize| self.limbs.iter().any(|l| l.upper == i || l.lower == i);
        (0..self.by.len()).filter(move |&i| self.by[i].is_some() || (self.hands && bends(i)))
    }

    /// The turn that brings each of our bones, at rest, to how theirs is
    /// held: an upper arm to the way their upper arm lies, and a hand along
    /// with its forearm. A foot stands on the ground on both.
    fn hold(&self) -> Vec<[f32; 4]> {
        let along = |a: usize, b: usize| {
            let (sa, sb) = (self.by[a]?, self.by[b]?);
            let ours = sub(self.rest[b].at, self.rest[a].at);
            let theirs = rotate(self.facing, sub(self.theirs[sb].at, self.theirs[sa].at));
            (len(ours) > 1e-6 && len(theirs) > 1e-6).then(|| arc(ours, theirs))
        };
        let mut held = vec![IDENTITY; self.rest.len()];
        for &i in &self.order {
            let limb = |of: fn(&Limb) -> usize| self.limbs.iter().find(|l| of(l) == i);
            let up = parent_of(self.to.nodes, i).map_or(IDENTITY, |p| held[p]);
            held[i] = if let Some(l) = limb(|l| l.upper) {
                along(l.upper, l.lower).unwrap_or(IDENTITY)
            } else if let Some(l) = limb(|l| l.lower) {
                along(l.lower, l.end).unwrap_or(up)
            } else if limb(|l| l.end).is_some_and(|l| foot::is_foot(self.to.nodes, l)) {
                IDENTITY
            } else {
                up
            };
        }
        held
    }

    /// Where each of their bones is at frame `f`.
    fn theirs(&self, f: usize) -> Result<Vec<Stand>, String> {
        let pose = self
            .clip
            .sample(f as f32)
            .merged(self.from)
            .map_err(|e| e.to_string())?;
        Ok(matching::stands(self.clip.nodes(), |i| {
            let n = &pose.nodes[i];
            Stand {
                turn: unit(n.rotation),
                at: n.translation,
                size: n.scale,
            }
        }))
    }

    /// `theirs` on ours, moved `back` in their units.
    fn ours(&self, theirs: &[Stand], back: [f32; 3]) -> Local {
        let nodes = self.to.nodes;
        let mut world: Vec<([f32; 4], [f32; 3])> = vec![(IDENTITY, [0.0; 3]); nodes.len()];
        let mut local: Local = self
            .to
            .rest
            .iter()
            .map(|r| (unit(r.rotation), r.translation))
            .collect();
        for &i in &self.order {
            let up = parent_of(nodes, i).map(|p| world[p]);
            let (on, at) = up.unwrap_or((IDENTITY, [0.0; 3]));
            if let Some(s) = self.by[i] {
                let gone = hamilton(theirs[s].turn, conj(self.theirs[s].turn));
                let gone = hamilton(hamilton(self.facing, gone), conj(self.facing));
                let turn = unit(hamilton(gone, hamilton(self.held[i], self.rest[i].turn)));
                local[i].0 = unit(hamilton(conj(on), turn));
            }
            if i == self.hips.1 {
                let by = sub(
                    sub(theirs[self.hips.0].at, back),
                    self.theirs[self.hips.0].at,
                );
                let to = add(self.rest[i].at, scale(rotate(self.facing, by), self.size));
                local[i].1 = rotate(conj(on), sub(to, at));
            }
            world[i] = (
                unit(hamilton(on, local[i].0)),
                add(at, rotate(on, local[i].1)),
            );
        }
        if self.hands {
            self.reach(theirs, &world, &mut local);
        }
        local
    }

    /// Bends each arm until its hand is as far from the hips as theirs is.
    /// The hand keeps its turn.
    fn reach(&self, theirs: &[Stand], world: &[([f32; 4], [f32; 3])], local: &mut [([f32; 4], [f32; 3])]) {
        let hips = theirs[self.hips.0].at;
        for l in self
            .limbs
            .iter()
            .filter(|l| !foot::is_foot(self.to.nodes, l))
        {
            let Some(s) = self.by[l.end] else { continue };
            let from_hips = scale(rotate(self.facing, sub(theirs[s].at, hips)), self.size);
            let to = add(world[self.hips.1].1, from_hips);
            let Some((upper, lower)) =
                ik::solve(self.to.nodes, local, *l, to, ik::default_pole(world, *l))
            else {
                continue;
            };
            (local[l.upper].0, local[l.lower].0) = (upper, lower);
            let on = ik::world(self.to.nodes, local)[l.lower].0;
            local[l.end].0 = unit(hamilton(conj(on), world[l.end].0));
        }
    }
}

/// How much longer our legs are than theirs: how high the hips stand over
/// the lowest bone both have.
fn legs(theirs: &[Stand], ours: &[Stand], by: &[Option<usize>], hips: (usize, usize)) -> f32 {
    let mut low = [f32::INFINITY; 2];
    for (t, s) in by.iter().enumerate().filter_map(|(t, s)| Some((t, (*s)?))) {
        low = [low[0].min(theirs[s].at[2]), low[1].min(ours[t].at[2])];
    }
    let (a, b) = (theirs[hips.0].at[2] - low[0], ours[hips.1].at[2] - low[1]);
    if a > 1e-6 && b > 1e-6 { b / a } else { 1.0 }
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
