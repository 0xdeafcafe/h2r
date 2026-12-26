//! A stroke while the mouse is down.
//!
//! The drag keeps the ground as it was when it began. Moving the mouse adds a
//! point to the path and works out only the samples the new part reaches,
//! from that first ground and the whole path; so the ground at the end is the
//! one [`crate::Op::Stroke`] gives for the same path, however the mouse was
//! read, and the whole drag is one edit.

use crate::brush::Stroke;
use crate::edit::{Change, Edit};
use crate::sheet::Ground;
use crate::Result;

/// A stroke being drawn.
#[derive(Clone, Debug)]
pub struct Drag {
    base: Ground,
    stroke: Stroke,
    edit: Edit,
}

impl Drag {
    /// Begins a stroke and puts what it has so far on the ground.
    pub fn begin(ground: &mut Ground, stroke: Stroke) -> Result<(Drag, Change)> {
        let base = ground.clone();
        let change = ground.commit(stroke.draft(&base, 0)?)?;
        let edit = change.edit.clone();
        Ok((Drag { base, stroke, edit }, change))
    }

    /// The stroke so far.
    pub fn stroke(&self) -> &Stroke {
        &self.stroke
    }

    /// Moves the brush on to `point`. When refused, the stroke stays as it
    /// was.
    pub fn extend(&mut self, ground: &mut Ground, point: [f32; 2]) -> Result<Change> {
        if self.stroke.path.last() == Some(&point) {
            return ground.commit(Default::default());
        }
        self.stroke.path.push(point);
        // The second point turns a dab into a line, which can change the dab.
        let first = self.stroke.path.len() - 2;
        let done = self.stroke.draft(&self.base, first).and_then(|d| ground.commit(d));
        match &done {
            Ok(change) => self.edit = self.edit.then(&change.edit),
            Err(_) => drop(self.stroke.path.pop()),
        }
        done
    }

    /// Changes the stroke itself: how high, how wide, how soft, or its path.
    /// Dragging a hill's arrow up is this.
    pub fn set(&mut self, ground: &mut Ground, stroke: Stroke) -> Result<Change> {
        let mut draft = stroke.draft(&self.base, 0)?;
        // What the stroke no longer reaches goes back.
        draft.heights.sort_unstable_by_key(|h| h.0);
        draft.holes.sort_unstable_by_key(|h| h.0);
        let gone = |list: &[(u32, i32)], at: u32| list.binary_search_by_key(&at, |h| h.0).is_err();
        let heights: Vec<_> =
            self.edit.heights.iter().filter(|h| gone(&draft.heights, h.at)).map(|h| (h.at, h.before)).collect();
        let holes: Vec<_> = self
            .edit
            .holes
            .iter()
            .filter(|h| draft.holes.binary_search_by_key(&h.0, |d| d.0).is_err())
            .map(|&(at, open)| (at, !open))
            .collect();
        draft.heights.extend(heights);
        draft.holes.extend(holes);
        let change = ground.commit(draft)?;
        self.edit = self.edit.then(&change.edit);
        self.stroke = stroke;
        Ok(change)
    }

    /// The whole stroke as one edit, for [`crate::History`].
    pub fn finish(self) -> Edit {
        self.edit
    }

    /// Gives up the stroke and puts the ground back.
    pub fn cancel(self, ground: &mut Ground) -> Result<Change> {
        ground.replay(&self.edit.inverse())
    }
}
