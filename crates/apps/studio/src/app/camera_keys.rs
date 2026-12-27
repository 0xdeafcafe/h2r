//! The camera keys both camera editors edit (docs/apps/studio/camera-tracks.md,
//! "Camera keys"): a camera track's points, keyed by look pitch, and the
//! Cinematics panel's camera points, which a cutscene visits in time. Each
//! editor keeps its own document; this is the history they share. Every
//! edit puts the keys before it on the undo stack, a drag is one step
//! however many frames it moves, and a step leaves its stack only once its
//! write lands ([`KeyHistory::peek`], [`KeyHistory::stepped`]).
//!
//! The World gizmo that drags one key is shared too
//! (`viewport::camera_keys`): each editor gives it a [`CameraKeys`] and
//! makes its own write and its own live write to the paired game when the
//! drag ends.

use editor_core::either_side;

use crate::viewport::stage::Stage;

/// The keys before each edit, newest last, and before the drag in
/// progress. At most `CAP` steps are kept each way, the newest.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyHistory<P, const CAP: usize = { usize::MAX }> {
    undo: Vec<Vec<P>>,
    redo: Vec<Vec<P>>,
    drag: Option<Vec<P>>,
}

impl<P, const CAP: usize> Default for KeyHistory<P, CAP> {
    fn default() -> Self {
        Self { undo: Vec::new(), redo: Vec::new(), drag: None }
    }
}

impl<P: Clone + PartialEq, const CAP: usize> KeyHistory<P, CAP> {
    /// One frame of a drag over `now`, the keys before the frame: the
    /// first frame keeps them as the drag's step.
    pub fn drag(&mut self, now: &[P]) {
        if self.drag.is_none() {
            self.drag = Some(now.to_vec());
        }
    }

    /// Whether a drag runs.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The keys before the drag, which ends without a step (the caller
    /// records it once its write lands); none when no drag runs.
    pub fn take_drag(&mut self) -> Option<Vec<P>> {
        self.drag.take()
    }

    /// Close the drag over `now` as one step: `None` when none ran, else
    /// whether it made one (a drag that ends where it began makes none).
    pub fn end(&mut self, now: &[P]) -> Option<bool> {
        let before = self.drag.take()?;
        let moved = before != now;
        if moved {
            self.record(before);
        }
        Some(moved)
    }

    /// An edit over `before` landed: one step, and what was undone is gone.
    pub fn record(&mut self, before: Vec<P>) {
        push(&mut self.undo, before, CAP);
        self.redo.clear();
    }

    /// The keys Undo (`redo`: Redo) would write. The step stays where it
    /// is until [`Self::stepped`], so a refused write can be tried again.
    pub fn peek(&self, redo: bool) -> Option<&Vec<P>> {
        if redo { self.redo.last() } else { self.undo.last() }
    }

    /// Drop the undone steps: the editor's next edit is elsewhere in the
    /// document they belong to, so they no longer redo onto it.
    pub fn forget_redo(&mut self) {
        self.redo.clear();
    }

    /// The step [`Self::peek`] gave was written over `was`: it leaves its
    /// stack, and `was` goes on the other.
    pub fn stepped(&mut self, redo: bool, was: Vec<P>) {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        from.pop();
        push(to, was, CAP);
    }

    /// Whether there is a step to undo, and one to redo.
    pub fn can(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }

    /// The keys before and after each step from `now`, the next one to undo
    /// (`redo`: to redo) first.
    pub fn changes<'a>(&'a self, now: &'a [P], redo: bool) -> impl Iterator<Item = (&'a [P], &'a [P])> {
        let stack = if redo { &self.redo } else { &self.undo };
        either_side(now, stack.iter().map(Vec::as_slice), !redo)
    }

    /// Steps to undo, and to redo.
    pub fn depth(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
}

/// Put `keys` on `stack`, newest last, keeping the newest `cap`.
fn push<P>(stack: &mut Vec<Vec<P>>, keys: Vec<P>, cap: usize) {
    stack.push(keys);
    if stack.len() > cap {
        stack.drain(..stack.len() - cap);
    }
}

/// One camera key the shared World gizmo drags, and its editor's writes
/// (`viewport::camera_keys`). The camera track's backend writes the track's
/// source and previews it with `tune.apply`; the Cinematics panel's hands
/// the points to the scenario session and writes `cinematic.point.set`.
pub(crate) trait CameraKeys {
    /// The key's gizmo matrix (column-major) before the drag's frame.
    fn model(&self) -> [f32; 16];
    /// One frame of the drag: the key where the gizmo's matrix `model`
    /// puts it, the keys before the drag kept as its step.
    fn drag(&self, stage: &mut dyn Stage, model: &[f32; 16]);
    /// Whether this editor's drag runs.
    fn dragging(&self, stage: &dyn Stage) -> bool;
    /// Close the drag as one undo step, write it, and write the keys live
    /// to the paired game.
    fn end(&self, stage: &mut dyn Stage);
}

#[cfg(test)]
mod tests {
    use super::KeyHistory;

    #[test]
    fn a_drag_is_one_step_and_one_that_ends_where_it_began_is_none() {
        let mut h: KeyHistory<i32> = KeyHistory::default();
        h.drag(&[1, 2]);
        h.drag(&[5, 2]);
        h.drag(&[7, 2]);
        assert!(h.dragging());
        assert_eq!(h.end(&[9, 2]), Some(true));
        assert_eq!((h.depth(), h.peek(false)), ((1, 0), Some(&vec![1, 2])));
        h.drag(&[9, 2]);
        assert_eq!(h.end(&[9, 2]), Some(false));
        assert_eq!(h.depth(), (1, 0), "a drag back to its start is no step");
        assert_eq!(h.end(&[9, 2]), None, "no drag runs");
    }

    #[test]
    fn a_step_moves_once_written_and_a_new_edit_clears_redo() {
        let mut h: KeyHistory<i32, 2> = KeyHistory::default();
        for k in 0..4 {
            h.record(vec![k]);
        }
        assert_eq!(h.depth(), (2, 0), "the newest two kept");
        assert_eq!(h.peek(false), Some(&vec![3]));
        h.stepped(false, vec![4]);
        assert_eq!((h.depth(), h.peek(true)), ((1, 1), Some(&vec![4])));
        h.record(vec![5]);
        assert_eq!(h.can(), (true, false));
    }
}
