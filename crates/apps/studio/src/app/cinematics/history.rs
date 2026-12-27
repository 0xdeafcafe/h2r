//! The cinematic's one history (docs/apps/studio/cinematics.md, "Undo"):
//! the order of its edits across the stacks that hold them. A camera point
//! edit is the [`super::Level`]'s camera keys' step, a shot edit a
//! [`super::ShotStep`], a recording's keys a step of the Recordings tool's
//! undo ([`super::curves`]) and a package cinematic's edit a step of the
//! shared camera keys over its map's documents ([`super::authored`]). Undo
//! takes the newest edit back from whichever stack holds it, and Redo puts
//! the newest undone one again: the page's Undo and Redo, and the Edit
//! menu's (Cmd-Z) while the page is in front (`EditOwner::Cinematic`), run
//! the same call ([`crate::app::App::cinematic_history_step`]).

/// Which stack an edit went to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A camera point moved or turned.
    Point,
    /// A shot edit of a cutscene's source.
    Shot,
    /// A recording's keys.
    Curve,
    /// A package cinematic's document: the shared camera keys' history
    /// over the map's documents ([`super::authored`]).
    Authored,
}

impl Kind {
    /// What an edit of it is called.
    pub fn does(self) -> &'static str {
        match self {
            Kind::Point => "move a camera point",
            Kind::Shot => "edit the shots",
            Kind::Curve => "change a recording",
            Kind::Authored => "edit the cinematic",
        }
    }
}

/// The stacks of the edits, newest last, and of the undone ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    undo: Vec<Kind>,
    redo: Vec<Kind>,
}

impl History {
    /// An edit landed on `kind`'s stack: the undone ones are gone.
    pub fn push(&mut self, kind: Kind) {
        self.undo.push(kind);
        self.redo.clear();
    }

    /// The stack Undo (`redo`: Redo) steps next.
    pub fn next(&self, redo: bool) -> Option<Kind> {
        if redo { self.redo.last().copied() } else { self.undo.last().copied() }
    }

    /// The stack of each step Undo (`redo`: Redo) takes, the next one first.
    pub fn steps(&self, redo: bool) -> impl Iterator<Item = Kind> {
        let side = if redo { &self.redo } else { &self.undo };
        side.iter().rev().copied()
    }

    /// `kind`'s stack took a step back (`redo`: again): its newest edit on
    /// that side moves to the other. A step through that stack's own
    /// control (`cinematic.undo`, the curve editor's) moves the same one,
    /// so the order stays the stacks'.
    pub fn stepped(&mut self, kind: Kind, redo: bool) {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        if let Some(i) = from.iter().rposition(|k| *k == kind) {
            from.remove(i);
        }
        to.push(kind);
    }

    /// Drop the newest entry on the Undo (`redo`: Redo) side: its stack had
    /// no step left (another tool took it back).
    pub fn forget(&mut self, redo: bool) {
        let side = if redo { &mut self.redo } else { &mut self.undo };
        side.pop();
    }

    /// Whether Undo, and Redo, have an edit to step.
    pub fn can(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::{History, Kind};

    #[test]
    fn undo_takes_the_newest_edit_from_whichever_stack_holds_it() {
        let mut h = History::default();
        for k in [Kind::Point, Kind::Shot, Kind::Curve] {
            h.push(k);
        }
        assert_eq!(h.next(false), Some(Kind::Curve));
        h.stepped(Kind::Curve, false);
        assert_eq!((h.next(false), h.next(true)), (Some(Kind::Shot), Some(Kind::Curve)));
        // A point undone through its own control moves the point's entry.
        h.stepped(Kind::Point, false);
        assert_eq!(h.next(false), Some(Kind::Shot));
        assert_eq!(h.next(true), Some(Kind::Point));
        // A new edit drops the undone ones.
        h.push(Kind::Shot);
        assert_eq!(h.can(), (true, false));
        h.forget(false);
        h.forget(false);
        assert_eq!(h.can(), (false, false));
    }
}
