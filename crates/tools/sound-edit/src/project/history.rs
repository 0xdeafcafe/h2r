//! Undo and redo over whole documents: a [`Project`] holds no samples, so a
//! copy of one is small.
use super::{Project, Target};

/// Steps kept.
const DEPTH: usize = 200;

/// A document with the ones before it.
#[derive(Debug, Clone)]
pub struct History {
    project: Project,
    /// Each step's name with the document before it.
    past: Vec<(String, Project)>,
    /// Each undone step's name with the document after it.
    future: Vec<(String, Project)>,
}

impl History {
    pub fn new(project: Project) -> Self {
        History {
            project,
            past: Vec::new(),
            future: Vec::new(),
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    /// The name of each step Undo (`undo`), or Redo, takes, the next one
    /// first.
    pub fn names(&self, undo: bool) -> impl Iterator<Item = &str> {
        let stack = if undo { &self.past } else { &self.future };
        stack.iter().rev().map(|(name, _)| name.as_str())
    }

    /// `f`'s changes checked, or why they were not made.
    fn changed<T>(
        &self,
        f: impl FnOnce(&mut Project) -> Result<T, String>,
    ) -> Result<(Project, T), String> {
        let mut next = self.project.clone();
        let out = f(&mut next)?;
        next.tidy();
        next.check()?;
        Ok((next, out))
    }

    /// Change the document as one step called `name`. An edit that fails, or
    /// leaves a document that cannot be played, changes nothing; one that
    /// changes nothing is no step.
    pub fn edit<T>(
        &mut self,
        name: &str,
        f: impl FnOnce(&mut Project) -> Result<T, String>,
    ) -> Result<T, String> {
        let (next, out) = self.changed(f)?;
        if next != self.project {
            let before = std::mem::replace(&mut self.project, next);
            self.past.push((name.to_owned(), before));
            if self.past.len() > DEPTH {
                self.past.remove(0);
            }
            self.future.clear();
        }
        Ok(out)
    }

    /// As [`History::edit`], but part of the last step when that has the
    /// same name: a drag is one step.
    pub fn amend<T>(
        &mut self,
        name: &str,
        f: impl FnOnce(&mut Project) -> Result<T, String>,
    ) -> Result<T, String> {
        if !self.future.is_empty() || self.past.last().is_none_or(|(last, _)| last != name) {
            return self.edit(name, f);
        }
        let (next, out) = self.changed(f)?;
        self.project = next;
        Ok(out)
    }

    /// As [`History::edit`], in place of the last step: what a drag has done
    /// is worked out from where it began each time it moves.
    pub fn instead<T>(
        &mut self,
        name: &str,
        f: impl FnOnce(&mut Project) -> Result<T, String>,
    ) -> Result<T, String> {
        let Some((_, before)) = self.past.last() else {
            return self.edit(name, f);
        };
        let from = History::new(before.clone());
        let (next, out) = from.changed(f)?;
        self.project = next;
        self.future.clear();
        if let Some((last, _)) = self.past.last_mut() {
            *last = name.to_owned();
        }
        Ok(out)
    }

    /// The sound the document goes into is at `target` from here on, in every
    /// step that goes into it: a save says where it is, which is no step.
    pub fn place_target(&mut self, target: Target) {
        let was = self.project.target.replace(target.clone());
        for (_, project) in self.past.iter_mut().chain(&mut self.future) {
            if project.target == was {
                project.target = Some(target.clone());
            }
        }
    }

    /// Take the last step back for good, as a drag that is let go of with
    /// Escape.
    pub fn forget(&mut self) {
        if let Some((_, before)) = self.past.pop() {
            self.project = before;
        }
    }

    /// Take the last step back; its name.
    pub fn undo(&mut self) -> Option<&str> {
        let (name, before) = self.past.pop()?;
        let after = std::mem::replace(&mut self.project, before);
        self.future.push((name, after));
        self.future.last().map(|(name, _)| name.as_str())
    }

    /// Make the last undone step again; its name.
    pub fn redo(&mut self) -> Option<&str> {
        let (name, after) = self.future.pop()?;
        let before = std::mem::replace(&mut self.project, after);
        self.past.push((name, before));
        self.past.last().map(|(name, _)| name.as_str())
    }

    /// `f` on the document as it is and at every step: what changed around
    /// it, which no step of it did.
    pub fn each(&mut self, mut f: impl FnMut(&mut Project)) {
        f(&mut self.project);
        self.past.iter_mut().chain(&mut self.future).for_each(|(_, project)| f(project));
    }

    /// The document as it is once the next step is undone, or made again.
    pub fn ahead(&self, undo: bool) -> Option<&Project> {
        let steps = if undo { &self.past } else { &self.future };
        steps.last().map(|(_, project)| project)
    }

    /// Whether there is a step to undo, and one to make again.
    pub fn can(&self) -> (bool, bool) {
        (!self.past.is_empty(), !self.future.is_empty())
    }

    /// The names of the steps that can be undone, the last one last.
    pub fn steps(&self) -> impl Iterator<Item = &str> {
        self.past.iter().map(|(name, _)| name.as_str())
    }
}
