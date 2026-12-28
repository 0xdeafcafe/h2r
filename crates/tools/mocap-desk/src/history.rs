//! The undo steps of a value that is small enough to keep whole.

#[derive(Clone, Debug)]
struct Step<T> {
    name: String,
    was: T,
    now: T,
    /// Edits of one drag have the same number and are one step.
    run: Option<u64>,
}

/// A value with its steps.
#[derive(Clone, Debug)]
pub struct History<T> {
    now: T,
    steps: Vec<Step<T>>,
    undone: Vec<Step<T>>,
}

impl<T: Default> Default for History<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T> History<T> {
    pub fn new(now: T) -> Self {
        Self { now, steps: Vec::new(), undone: Vec::new() }
    }

    pub fn now(&self) -> &T {
        &self.now
    }

    /// Undo and Redo, whether each has a step.
    pub fn can(&self) -> (bool, bool) {
        (!self.steps.is_empty(), !self.undone.is_empty())
    }

    /// The names of the steps Undo, or Redo, takes, the next one first.
    pub fn names(&self, undo: bool) -> impl Iterator<Item = &str> {
        let from = if undo { &self.steps } else { &self.undone };
        from.iter().rev().map(|s| s.name.as_str())
    }
}

impl<T: Clone + PartialEq> History<T> {
    /// Change it as one step called `name`. Edits after one another with the
    /// same `run` are one step. Whether it changed.
    pub fn edit(&mut self, name: &str, run: Option<u64>, change: impl FnOnce(&mut T)) -> bool {
        let was = self.now.clone();
        change(&mut self.now);
        if self.now == was {
            return false;
        }
        self.undone.clear();
        match self.steps.last_mut().filter(|s| run.is_some() && s.run == run) {
            Some(step) => {
                step.now = self.now.clone();
                // A drag back to where it began is no step.
                if step.now == step.was {
                    self.steps.pop();
                }
            }
            None => self.steps.push(Step { name: name.to_owned(), was, now: self.now.clone(), run }),
        }
        true
    }

    /// Change it with no step: what the page found, not what a person did.
    pub fn put(&mut self, now: T) {
        self.now = now;
    }

    /// Take a step. Its name.
    pub fn step(&mut self, undo: bool) -> Option<String> {
        let (from, to) = if undo { (&mut self.steps, &mut self.undone) } else { (&mut self.undone, &mut self.steps) };
        let mut step = from.pop()?;
        // An edit after an undo is never part of the drag before it.
        step.run = None;
        self.now = if undo { step.was.clone() } else { step.now.clone() };
        let name = step.name.clone();
        to.push(step);
        Some(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_is_one_step() {
        let mut h = History::new(0);
        for n in 1..=5 {
            assert!(h.edit("Smooth", Some(1), |v| *v = n));
        }
        h.edit("Trim", Some(2), |v| *v = 9);
        assert_eq!(h.names(true).collect::<Vec<_>>(), ["Trim", "Smooth"]);
        assert_eq!(h.step(true).as_deref(), Some("Trim"));
        assert_eq!(*h.now(), 5);
        h.step(true);
        assert_eq!((*h.now(), h.can()), (0, (false, true)));
        h.step(false);
        assert_eq!(*h.now(), 5);
    }

    #[test]
    fn what_changes_nothing_is_no_step() {
        let mut h = History::new(3);
        assert!(!h.edit("Trim", None, |v| *v = 3));
        h.edit("Trim", Some(4), |v| *v = 8);
        h.edit("Trim", Some(4), |v| *v = 3);
        assert_eq!(h.can(), (false, false), "back where the drag began");
    }

    #[test]
    fn a_new_edit_lets_the_undone_go_and_starts_its_own_step() {
        let mut h = History::new(0);
        h.edit("a", Some(1), |v| *v = 1);
        h.step(true);
        h.step(false);
        h.edit("a", Some(1), |v| *v = 2);
        assert_eq!(h.names(true).count(), 2);
        h.step(true);
        h.edit("b", None, |v| *v = 7);
        assert_eq!(h.can(), (true, false));
    }
}
