//! What an op did, and how to undo it.
//!
//! An [`Edit`] holds each changed sample's height and each changed cell's hand
//! paint before and after, and each flipped cell and lock, sorted by place. Its inverse is the same list
//! turned round, so undo gives back the exact ground, and two edits in a row
//! join into one ([`Edit::then`]).

use std::sync::Arc;

use crate::Result;
use crate::cave::Dug;
use crate::join::Join;
use crate::paint::{Paint, Weights};
use crate::sheet::{BlockId, Ground};

/// One sample's height, in height units, or one cell's hand paint, before and
/// after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Was<T> {
    pub at: u32,
    pub before: T,
    pub after: T,
}

/// The difference between two states of one ground.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    pub(crate) heights: Vec<Was<i32>>,
    pub(crate) hand: Vec<Was<Weights>>,
    /// Cells and whether each is a hole after; it was the other way before.
    pub(crate) holes: Vec<(u32, bool)>,
    /// Samples and whether each is locked after.
    pub(crate) locks: Vec<(u32, bool)>,
    /// Every join before and after.
    pub(crate) joins: Option<(Vec<Join>, Vec<Join>)>,
    /// Every cave before and after.
    pub(crate) caves: Option<(Vec<Dug>, Vec<Dug>)>,
    /// The water level before and after, in height units.
    pub(crate) water: Option<(Option<i32>, Option<i32>)>,
    /// The materials and rules before and after.
    pub(crate) paint: Option<(Paint, Paint)>,
    /// All of the ground before and after, when the sheet was given another
    /// size: no sample or cell has the place it had. The rest is empty then.
    pub(crate) whole: Option<(Arc<Ground>, Arc<Ground>)>,
}

impl Edit {
    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
            && self.hand.is_empty()
            && self.holes.is_empty()
            && self.locks.is_empty()
            && self.joins.is_none()
            && self.caves.is_none()
            && self.water.is_none()
            && self.paint.is_none()
            && self.whole.is_none()
    }

    /// Whether the sheet has another size after it.
    pub fn resizes(&self) -> bool {
        self.whole.is_some()
    }

    /// Whether any of the ground goes up or down.
    pub fn moves_ground(&self) -> bool {
        !self.heights.is_empty() || self.whole.is_some()
    }

    /// The edit that takes this one back.
    pub fn inverse(&self) -> Edit {
        let back = |v: &[(u32, bool)]| v.iter().map(|&(i, on)| (i, !on)).collect();
        Edit {
            heights: turned(&self.heights),
            hand: turned(&self.hand),
            holes: back(&self.holes),
            locks: back(&self.locks),
            joins: self.joins.clone().map(|(before, after)| (after, before)),
            caves: self.caves.clone().map(|(before, after)| (after, before)),
            water: self.water.map(|(before, after)| (after, before)),
            paint: self.paint.clone().map(|(before, after)| (after, before)),
            whole: self.whole.clone().map(|(before, after)| (after, before)),
        }
    }

    /// `ground` with this edit written on it.
    fn on(&self, ground: &Arc<Ground>) -> Arc<Ground> {
        if self.is_empty() {
            return Arc::clone(ground);
        }
        let mut out = Ground::clone(ground);
        out.write(self);
        Arc::new(out)
    }

    /// This edit and then `next`, as one. What `next` puts back drops out.
    pub fn then(&self, next: &Edit) -> Edit {
        let ends = match (&self.whole, &next.whole) {
            (None, None) => None,
            (Some((before, _)), Some((_, after))) => Some((Arc::clone(before), Arc::clone(after))),
            (Some((before, between)), None) => Some((Arc::clone(before), next.on(between))),
            (None, Some((between, after))) => Some((self.inverse().on(between), Arc::clone(after))),
        };
        if let Some((before, after)) = ends {
            let whole = (!before.same(&after)).then_some((before, after));
            return Edit { whole, ..Edit::default() };
        }
        // A bit flipped twice is where it was.
        let flips = |a: &[(u32, bool)], b: &[(u32, bool)]| merge(a, b, |v| v.0, |_, _| None);
        Edit {
            heights: follow(&self.heights, &next.heights),
            hand: follow(&self.hand, &next.hand),
            holes: flips(&self.holes, &next.holes),
            locks: flips(&self.locks, &next.locks),
            joins: chain(&self.joins, &next.joins),
            caves: chain(&self.caves, &next.caves),
            water: chain(&self.water, &next.water),
            paint: chain(&self.paint, &next.paint),
            whole: None,
        }
    }
}

fn turned<T: Copy>(v: &[Was<T>]) -> Vec<Was<T>> {
    v.iter().map(|h| Was { at: h.at, before: h.after, after: h.before }).collect()
}

fn follow<T: Copy + PartialEq>(a: &[Was<T>], b: &[Was<T>]) -> Vec<Was<T>> {
    let both = |a: &Was<T>, b: &Was<T>| (a.before != b.after).then_some(Was { at: a.at, before: a.before, after: b.after });
    merge(a, b, |h| h.at, both)
}

/// Two changes of one value in a row, as one; `None` when it ends as it began.
fn chain<T: Clone + PartialEq>(a: &Option<(T, T)>, b: &Option<(T, T)>) -> Option<(T, T)> {
    match (a, b) {
        (Some((before, _)), Some((_, after))) => (before != after).then(|| (before.clone(), after.clone())),
        _ => a.clone().or_else(|| b.clone()),
    }
}

/// Merges two lists sorted by `key`; entries both hold become `both`'s.
fn merge<T: Copy>(a: &[T], b: &[T], key: impl Fn(&T) -> u32, both: impl Fn(&T, &T) -> Option<T>) -> Vec<T> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match key(&a[i]).cmp(&key(&b[j])) {
            std::cmp::Ordering::Less => {
                out.push(a[i]);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                out.push(b[j]);
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                out.extend(both(&a[i], &b[j]));
                i += 1;
                j += 1;
            }
        }
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
    out
}

/// How much of the sheet an op handled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Samples and cells the op looked at.
    pub visited: usize,
    /// Samples it moved.
    pub samples: usize,
    /// Cells it opened or closed.
    pub cells: usize,
    /// Cells it painted by hand.
    pub hand: usize,
    /// Cells whose weights were worked out again, and those looked through
    /// for the water's edge.
    pub painted: usize,
}

/// What an op, an undo or a step of a drag did.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// The blocks whose [`crate::Patch`] differs from before, row by row:
    /// exactly what the running game needs sent.
    pub blocks: Vec<BlockId>,
    pub edit: Edit,
    pub work: Work,
}

/// Undo and redo.
#[derive(Clone, Debug, Default)]
pub struct History {
    done: Vec<(String, Edit)>,
    undone: Vec<(String, Edit)>,
}

impl History {
    /// Remembers an edit under the name the Edit menu shows. What was undone
    /// is gone. An edit that changed nothing is not kept.
    pub fn push(&mut self, name: impl Into<String>, edit: Edit) {
        if !edit.is_empty() {
            self.done.push((name.into(), edit));
            self.undone.clear();
        }
    }

    /// What Undo would take back.
    pub fn undo_name(&self) -> Option<&str> {
        self.done.last().map(|s| s.0.as_str())
    }

    /// What Redo would repeat.
    pub fn redo_name(&self) -> Option<&str> {
        self.undone.last().map(|s| s.0.as_str())
    }

    /// The name of each edit Undo (`undo`), or Redo, takes, the next one
    /// first.
    pub fn names(&self, undo: bool) -> impl Iterator<Item = &str> {
        let stack = if undo { &self.done } else { &self.undone };
        stack.iter().rev().map(|s| s.0.as_str())
    }

    /// Takes the last edit back; `None` when there is none.
    pub fn undo(&mut self, ground: &mut Ground) -> Result<Option<Change>> {
        let Some((_, edit)) = self.done.last() else { return Ok(None) };
        let change = ground.replay(&edit.inverse())?;
        self.undone.extend(self.done.pop());
        Ok(Some(change))
    }

    /// Repeats the last edit undone; `None` when there is none.
    pub fn redo(&mut self, ground: &mut Ground) -> Result<Option<Change>> {
        let Some((_, edit)) = self.undone.last() else { return Ok(None) };
        let change = ground.replay(edit)?;
        self.done.extend(self.undone.pop());
        Ok(Some(change))
    }
}
