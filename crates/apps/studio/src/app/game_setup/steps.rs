//! One Game setup page's undo history (docs/apps/studio/studio-flow.md,
//! "Undo and unsaved changes"): a snapshot of the page's document before
//! each edit, so Undo on the Skulls or Campaigns page takes that page's
//! newest edit, never an edit of an editor behind it.
//!
//! A run of edits to one field (the letters typed into a name, a dial
//! dragged) is one step: an edit with the same run key as the step on top
//! keeps that step's snapshot. Any other edit, a selection or an Undo ends
//! the run.

use editor_core::either_side;

/// Steps kept before the oldest is dropped.
const KEPT: usize = 200;

/// Snapshots of a page's document: Undo restores the newest, Redo the one
/// Undo last replaced.
#[derive(Clone, Debug, PartialEq)]
pub struct Steps<T> {
    /// Each step's snapshot before it, oldest first, with the run it
    /// belongs to while it can still grow.
    undo: Vec<(T, Option<String>)>,
    redo: Vec<T>,
}

impl<T> Default for Steps<T> {
    fn default() -> Self {
        Self { undo: Vec::new(), redo: Vec::new() }
    }
}

impl<T: Clone + PartialEq> Steps<T> {
    /// Keep `before`, the document as it was before an edit that changed
    /// it to `after`. An edit that changed nothing is no step; one in the
    /// run on top (`run`) folds into that step.
    pub fn record(&mut self, before: T, after: &T, run: Option<String>) {
        if before == *after {
            return;
        }
        self.redo.clear();
        if let (Some(run), Some((_, top))) = (&run, self.undo.last())
            && top.as_ref() == Some(run)
        {
            return;
        }
        self.undo.push((before, run));
        if self.undo.len() > KEPT {
            self.undo.remove(0);
        }
    }

    /// End the run on top: the next edit is a step of its own.
    pub fn seal(&mut self) {
        if let Some((_, run)) = self.undo.last_mut() {
            *run = None;
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub(super) fn oldest<'a>(&'a self, now: &'a T) -> &'a T {
        self.undo.first().map_or(now, |(before, _)| before)
    }

    /// The document before and after each step that way from `now`, the
    /// next one first.
    pub fn changes<'a>(&'a self, now: &'a T, undo: bool) -> impl Iterator<Item = (&'a T, &'a T)> {
        let back = either_side(now, self.undo.iter().map(|(before, _)| before), true);
        let on = either_side(now, self.redo.iter(), false);
        back.filter(move |_| undo).chain(on.filter(move |_| !undo))
    }

    /// The document one step back (`undo`) or forward from `now`, keeping
    /// `now` for the other direction; `None` with no step that way.
    pub fn step(&mut self, now: T, undo: bool) -> Option<T> {
        if undo {
            let (before, _) = self.undo.pop()?;
            self.redo.push(now);
            self.seal();
            Some(before)
        } else {
            let after = self.redo.pop()?;
            self.undo.push((now, None));
            Some(after)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Steps;

    #[test]
    fn a_run_is_one_step_and_undo_then_redo_round_trips() {
        let mut s = Steps::default();
        s.record(0, &1, None);
        // Typing three letters into one field is one step.
        s.record(1, &2, Some("name".into()));
        s.record(2, &3, Some("name".into()));
        s.record(3, &4, Some("name".into()));
        // Nothing changed: no step.
        s.record(4, &4, None);
        assert_eq!(s.step(4, true), Some(1), "the whole run goes at once");
        assert_eq!(s.step(1, true), Some(0));
        assert_eq!(s.step(0, true), None);
        assert_eq!(s.step(0, false), Some(1));
        assert_eq!(s.step(1, false), Some(4));
        assert!(!s.can_redo());
        // A new edit after an Undo drops the redo; a sealed run starts over.
        s.step(4, true);
        s.record(1, &5, Some("name".into()));
        assert!(!s.can_redo());
        s.seal();
        s.record(5, &6, Some("name".into()));
        assert_eq!(s.step(6, true), Some(5));
    }
}
