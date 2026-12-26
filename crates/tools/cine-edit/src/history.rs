//! Undo and redo over whole documents. A document holds no pictures or
//! sound, so a copy of one is small.

use crate::Cinematic;

/// Steps kept.
const DEPTH: usize = 200;

/// A document with the ones before it.
#[derive(Clone, Debug)]
pub struct History {
    doc: Cinematic,
    /// Each step's name with the document before it.
    past: Vec<(String, Cinematic)>,
    /// Each undone step's name with the document after it.
    future: Vec<(String, Cinematic)>,
}

impl History {
    pub fn new(doc: Cinematic) -> Self {
        Self {
            doc,
            past: Vec::new(),
            future: Vec::new(),
        }
    }

    pub fn doc(&self) -> &Cinematic {
        &self.doc
    }

    fn changed<T>(
        &self,
        f: impl FnOnce(&mut Cinematic) -> Result<T, String>,
    ) -> Result<(Cinematic, T), String> {
        let mut next = self.doc.clone();
        let out = f(&mut next)?;
        next.check()?;
        Ok((next, out))
    }

    /// Changes the document as one step called `name`. An edit that fails,
    /// or leaves a document that can't play, changes nothing. One that
    /// changes nothing is no step.
    pub fn edit<T>(
        &mut self,
        name: &str,
        f: impl FnOnce(&mut Cinematic) -> Result<T, String>,
    ) -> Result<T, String> {
        let (next, out) = self.changed(f)?;
        if next != self.doc {
            let before = std::mem::replace(&mut self.doc, next);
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
        f: impl FnOnce(&mut Cinematic) -> Result<T, String>,
    ) -> Result<T, String> {
        if !self.future.is_empty() || self.past.last().is_none_or(|(last, _)| last != name) {
            return self.edit(name, f);
        }
        let (next, out) = self.changed(f)?;
        self.doc = next;
        Ok(out)
    }

    /// An edit of the timeline. A document of shots and titles becomes one
    /// of tracks with its first such edit, in the same step.
    pub fn edit_timeline<T>(
        &mut self,
        name: &str,
        f: impl FnOnce(&mut crate::Timeline) -> Result<T, String>,
    ) -> Result<T, String> {
        self.edit(name, |doc| on_timeline(doc, f))
    }

    /// As [`History::amend`], for the timeline.
    pub fn amend_timeline<T>(
        &mut self,
        name: &str,
        f: impl FnOnce(&mut crate::Timeline) -> Result<T, String>,
    ) -> Result<T, String> {
        self.amend(name, |doc| on_timeline(doc, f))
    }

    /// Takes the last step back, and returns its name.
    pub fn undo(&mut self) -> Option<&str> {
        let (name, before) = self.past.pop()?;
        let after = std::mem::replace(&mut self.doc, before);
        self.future.push((name, after));
        self.future.last().map(|(name, _)| name.as_str())
    }

    /// Makes the last undone step again, and returns its name.
    pub fn redo(&mut self) -> Option<&str> {
        let (name, after) = self.future.pop()?;
        let before = std::mem::replace(&mut self.doc, after);
        self.past.push((name, before));
        self.past.last().map(|(name, _)| name.as_str())
    }

    /// The names of the steps that can be undone, the last one last.
    pub fn steps(&self) -> impl Iterator<Item = &str> {
        self.past.iter().map(|(name, _)| name.as_str())
    }
}

/// Runs `f` on the document's timeline. An edit that leaves the tracks as
/// they were leaves a document of shots as one.
fn on_timeline<T>(
    doc: &mut Cinematic,
    f: impl FnOnce(&mut crate::Timeline) -> Result<T, String>,
) -> Result<T, String> {
    let was = doc.to_timeline();
    let mut line = was.clone();
    let out = f(&mut line)?;
    if line != was {
        *doc = doc.with_timeline(line);
    }
    Ok(out)
}
