//! What an op did, and how to undo it.
//!
//! An [`Edit`] holds each changed sample's height before and after, and each
//! flipped cell and lock, sorted by place. Its inverse is the same list
//! turned round, so undo gives back the exact ground, and two edits in a row
//! join into one ([`Edit::then`]).

use crate::Result;
use crate::join::Join;
use crate::sheet::{BlockId, Ground};

/// One sample's height before and after, in height units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HeightEdit {
    pub at: u32,
    pub before: i32,
    pub after: i32,
}

/// The difference between two states of one ground.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    pub(crate) heights: Vec<HeightEdit>,
    /// Cells and whether each is a hole after; it was the other way before.
    pub(crate) holes: Vec<(u32, bool)>,
    /// Samples and whether each is locked after.
    pub(crate) locks: Vec<(u32, bool)>,
    /// Every join before and after.
    pub(crate) joins: Option<(Vec<Join>, Vec<Join>)>,
    /// The water level before and after, in height units.
    pub(crate) water: Option<(Option<i32>, Option<i32>)>,
}

impl Edit {
    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
            && self.holes.is_empty()
            && self.locks.is_empty()
            && self.joins.is_none()
            && self.water.is_none()
    }

    /// The edit that takes this one back.
    pub fn inverse(&self) -> Edit {
        let back = |v: &[(u32, bool)]| v.iter().map(|&(i, on)| (i, !on)).collect();
        Edit {
            heights: self.heights.iter().map(|h| HeightEdit { at: h.at, before: h.after, after: h.before }).collect(),
            holes: back(&self.holes),
            locks: back(&self.locks),
            joins: self.joins.clone().map(|(before, after)| (after, before)),
            water: self.water.map(|(before, after)| (after, before)),
        }
    }

    /// This edit and then `next`, as one. What `next` puts back drops out.
    pub fn then(&self, next: &Edit) -> Edit {
        // A bit flipped twice is where it was.
        let flips = |a: &[(u32, bool)], b: &[(u32, bool)]| merge(a, b, |v| v.0, |_, _| None);
        Edit {
            heights: merge(
                &self.heights,
                &next.heights,
                |h| h.at,
                |a, b| (a.before != b.after).then_some(HeightEdit { at: a.at, before: a.before, after: b.after }),
            ),
            holes: flips(&self.holes, &next.holes),
            locks: flips(&self.locks, &next.locks),
            joins: chain(&self.joins, &next.joins),
            water: chain(&self.water, &next.water),
        }
    }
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
