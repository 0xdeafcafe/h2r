//! The undo steps of a document that has a history of its own, each with its
//! number on the map's counter ([`super::TagDoc::step_clock`]).
//!
//! A tool can change several documents: the Water tool the level's water, the
//! rectangles of `app::water` and the ground. Each keeps its steps here, and
//! is a stack of the map's timeline (`app::map_undo`) while the tool is in
//! hand, so Undo and Redo go in the order the changes were made whichever
//! document they were made in.
//!
//! An undone step knows the counter's value when it was undone. A step with a
//! later number was made since, in whichever document, and Redo leaves out
//! what was undone before it.
use std::sync::atomic::{AtomicU64, Ordering};

/// The number of a step made now.
pub fn next_on(clock: &AtomicU64) -> u64 {
    clock.fetch_add(1, Ordering::Relaxed) + 1
}

/// A step and its number, which it keeps when it is undone and redone.
#[derive(Clone, Debug)]
pub struct Numbered<T> {
    pub step: T,
    pub number: u64,
    /// The counter's value when it was last undone.
    undone_at: u64,
}

/// The steps made and those undone, newest last.
#[derive(Clone, Debug)]
pub struct Steps<T> {
    done: Vec<Numbered<T>>,
    undone: Vec<Numbered<T>>,
}

impl<T> Default for Steps<T> {
    fn default() -> Self {
        Steps { done: Vec::new(), undone: Vec::new() }
    }
}

impl<T> Steps<T> {
    /// Adds a step. What was undone is gone.
    pub fn push(&mut self, step: T, number: u64) {
        self.undone.clear();
        self.done.push(Numbered { step, number, undone_at: 0 });
    }

    /// The step made last, for a change that may join it.
    pub fn newest(&self) -> Option<&Numbered<T>> {
        self.done.last()
    }

    /// The step made last, for a change that joins it. What was undone is
    /// gone.
    pub fn join(&mut self) -> Option<&mut T> {
        self.undone.clear();
        self.done.last_mut().map(|last| &mut last.step)
    }

    /// The steps Undo (`undo`), or Redo, takes, the next one first.
    pub fn steps(&self, undo: bool) -> impl Iterator<Item = &Numbered<T>> {
        let stack = if undo { &self.done } else { &self.undone };
        stack.iter().rev()
    }

    /// Those of them that are good while `made` is the number of the newest
    /// step of the timeline: an undone one that was undone before it was made
    /// is gone.
    pub fn in_turn(&self, undo: bool, made: u64) -> impl Iterator<Item = &Numbered<T>> {
        self.steps(undo).take_while(move |step| undo || step.undone_at >= made)
    }

    /// The newest number a step has, undone or not.
    pub fn made(&self) -> Option<u64> {
        self.done.iter().chain(&self.undone).map(|step| step.number).max()
    }

    /// Takes the next step to undo (`undo`) or do again. [`Self::took`] keeps
    /// what goes the other way; [`Self::put_back`] is for one that was not
    /// done.
    pub fn take(&mut self, undo: bool) -> Option<Numbered<T>> {
        if undo { self.done.pop() } else { self.undone.pop() }
    }

    /// Step `number` was undone (`undo`) or done again, and `step` goes the
    /// other way.
    pub fn took(&mut self, step: T, number: u64, undo: bool, clock: &AtomicU64) {
        let undone_at = clock.load(Ordering::Relaxed);
        let stack = if undo { &mut self.undone } else { &mut self.done };
        stack.push(Numbered { step, number, undone_at });
    }

    /// The step `taken` stays where it was.
    pub fn put_back(&mut self, taken: Numbered<T>, undo: bool) {
        let stack = if undo { &mut self.done } else { &mut self.undone };
        stack.push(taken);
    }

    /// Whether there is a step to undo (`undo`), or to do again.
    pub fn can(&self, undo: bool) -> bool {
        self.steps(undo).next().is_some()
    }

    pub fn clear(&mut self) {
        self.done.clear();
        self.undone.clear();
    }

    /// Drops the undone steps older than step `before` of another history.
    pub fn forget_undone(&mut self, before: u64) {
        self.undone.retain(|step| step.number >= before);
    }

    /// Drops the steps `keep` is false of.
    pub fn retain(&mut self, keep: impl Fn(&T) -> bool) {
        self.done.retain(|step| keep(&step.step));
        self.undone.retain(|step| keep(&step.step));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two documents on one counter: a step made in one drops what was undone
    /// in the other before it, and not what is undone after it.
    #[test]
    fn a_step_of_another_document_drops_what_was_undone_before_it() {
        let clock = AtomicU64::default();
        let (mut a, mut b) = (Steps::default(), Steps::default());
        for step in ["early", "late"] {
            a.push(step, next_on(&clock));
        }
        let undo = |steps: &mut Steps<&'static str>| {
            let taken = steps.take(true).unwrap();
            steps.took(taken.step, taken.number, true, &clock);
        };
        undo(&mut a);
        b.push("between", next_on(&clock));
        undo(&mut b);
        undo(&mut a);
        assert_eq!((a.made(), b.made()), (Some(2), Some(3)));
        let redo = |made| a.in_turn(false, made).map(|step| (step.number, step.step)).collect::<Vec<_>>();
        assert_eq!((redo(2), redo(3)), (vec![(1, "early"), (2, "late")], vec![(1, "early")]));
        assert_eq!(b.in_turn(false, 3).count(), 1);
        a.push("new", next_on(&clock));
        assert!(!a.can(false) && a.can(true), "its own are gone at once");
    }

    /// A step that could not be taken is still the next one, with its number.
    #[test]
    fn a_step_that_was_not_taken_stays_where_it_was() {
        let clock = AtomicU64::default();
        let mut steps = Steps::default();
        steps.push('a', next_on(&clock));
        for undo in [true, false] {
            let taken = steps.take(undo).unwrap();
            steps.put_back(taken, undo);
            assert_eq!(steps.steps(undo).map(|step| (step.step, step.number)).collect::<Vec<_>>(), [('a', 1)]);
            let taken = steps.take(undo).unwrap();
            steps.took(taken.step, taken.number, undo, &clock);
        }
        assert!(steps.can(true) && !steps.can(false));
    }
}
