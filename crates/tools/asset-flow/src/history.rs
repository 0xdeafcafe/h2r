//! The document as it is, and the steps back and forward from it.

use crate::doc::Asset;

/// Steps kept.
const KEPT: usize = 200;

#[derive(Clone, Debug)]
pub struct History {
    now: Asset,
    /// What each step was called, and the document before it.
    past: Vec<(String, Asset)>,
    ahead: Vec<(String, Asset)>,
    /// The drag the last step belongs to: more of it is the same step.
    run: Option<u64>,
    saved: Option<Asset>,
}

impl History {
    /// `saved` when `now` is what its file holds.
    pub fn new(now: Asset, saved: bool) -> Self {
        let saved = saved.then(|| now.clone());
        Self { now, past: Vec::new(), ahead: Vec::new(), run: None, saved }
    }

    pub fn now(&self) -> &Asset {
        &self.now
    }

    /// Whether anything is not in the file.
    pub fn dirty(&self) -> bool {
        self.saved.as_ref() != Some(&self.now)
    }

    pub fn mark_saved(&mut self) {
        self.saved = Some(self.now.clone());
        self.run = None;
    }

    /// Makes `next` the document in one step called `words`; false when it
    /// is what there was. Changes of one `run` are one step.
    pub fn change(&mut self, words: &str, run: Option<u64>, next: Asset) -> bool {
        if next == self.now {
            return false;
        }
        let before = std::mem::replace(&mut self.now, next);
        if run.is_none() || run != self.run || self.past.is_empty() {
            self.past.push((words.to_owned(), before));
            if self.past.len() > KEPT {
                self.past.remove(0);
            }
        }
        self.run = run;
        self.ahead.clear();
        true
    }

    /// Puts `next` in place of the document without a step of its own: the
    /// rest of the step just made.
    pub fn amend(&mut self, next: Asset) {
        self.now = next;
    }

    /// The drag was let go of: the next one is another step.
    pub fn end_run(&mut self) {
        self.run = None;
    }

    /// What undo would take back, and redo put back.
    pub fn can(&self) -> (Option<&str>, Option<&str>) {
        (self.past.last().map(|p| p.0.as_str()), self.ahead.last().map(|p| p.0.as_str()))
    }

    pub fn undo(&mut self) -> Option<String> {
        let (words, before) = self.past.pop()?;
        self.ahead.push((words.clone(), std::mem::replace(&mut self.now, before)));
        self.run = None;
        Some(words)
    }

    pub fn redo(&mut self) -> Option<String> {
        let (words, after) = self.ahead.pop()?;
        self.past.push((words.clone(), std::mem::replace(&mut self.now, after)));
        self.run = None;
        Some(words)
    }

    /// The names of the steps undo takes back, or redo puts back, the next
    /// one first.
    pub fn names(&self, undo: bool) -> impl Iterator<Item = &str> {
        let side = if undo { &self.past } else { &self.ahead };
        side.iter().rev().map(|p| p.0.as_str())
    }

    /// How many steps back there are.
    pub fn steps(&self) -> usize {
        self.past.len()
    }

    /// Back to what the file holds.
    pub fn discard(&mut self) {
        if let Some(saved) = &self.saved {
            self.now = saved.clone();
        }
        self.past.clear();
        self.ahead.clear();
        self.run = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Kind, Start};

    #[test]
    fn a_drag_is_one_step_and_undo_goes_back_to_saved() {
        let first = Asset::new("truck", Kind::Vehicle, Start::Scratch).unwrap();
        let mut h = History::new(first.clone(), true);
        for (n, run) in [(1.0, Some(1)), (2.0, Some(1)), (3.0, Some(2))] {
            let mut next = h.now().clone();
            next.physics.weight = Some(n);
            assert!(h.change("Weight", run, next));
        }
        assert!(!h.change("Weight", None, h.now().clone()));
        assert!(h.dirty() && h.steps() == 2);
        assert_eq!(h.undo().as_deref(), Some("Weight"));
        assert_eq!(h.now().physics.weight, Some(2.0));
        h.undo();
        assert!(!h.dirty() && h.now() == &first);
        assert_eq!(h.redo().as_deref(), Some("Weight"));
        assert_eq!(h.can(), (Some("Weight"), Some("Weight")));
        h.discard();
        assert!(!h.dirty() && h.can() == (None, None));
    }
}
