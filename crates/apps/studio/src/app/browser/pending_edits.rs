//! What is edited in the browser and not saved, under the native build's
//! names (`app/pending_edits.rs`): the open map, and each material, script
//! and sound of the visitor's own. Nothing waits on these here: a map with
//! edits is asked about as another opens (`web::shell`), and a document as
//! its tab closes.

use super::material::MaterialAction;
use super::mixes::MixAction;
use super::shell::Doc;
use super::{Action, App, Refused};
use crate::web::start::Ask;

/// What Save all does.
pub const SAVE_ALL: &str = "Saves every open edit. A script goes into the package saves go to, and the rest are downloads";

/// Which edits are asked for: here always all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Exit,
}

/// A document with edits that are not saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingEdit(Doc);

impl PendingEdit {
    /// What saving it does.
    pub fn saves(&self) -> &'static str {
        match self.0 {
            Doc::Map => "Gives you a copy of the level with every change in it",
            Doc::Rules => "Saves it into the package saves go to",
            _ => "Gives you its file",
        }
    }
}

impl App {
    /// The open map has edits no copy has.
    pub(crate) fn map_edited(&self) -> bool {
        if self.session.is_open() {
            return self.session.is_dirty();
        }
        self.tags.has_edits() && self.tags_saved != Some(self.tags.rev())
    }

    pub fn pending_edits(&self, _scope: Scope) -> Vec<PendingEdit> {
        let map = self.map_edited().then_some(Doc::Map);
        let own = self.tabs().iter().map(|t| t.doc).filter(|&d| matches!(d, Doc::Material(_) | Doc::Rules | Doc::Sound(_)));
        map.into_iter().chain(own.filter(|&d| self.doc_dirty(d))).map(PendingEdit).collect()
    }

    /// Each with its name.
    pub fn unsaved_rows(&self) -> Vec<(PendingEdit, String)> {
        let name = |e: &PendingEdit| match e.0 {
            Doc::Map => format!("{}, its level and its tags", self.name_of_map(self.loaded_map().unwrap_or("The level"))),
            doc => self.doc_title(doc),
        };
        self.pending_edits(Scope::Exit).into_iter().map(|e| (e, name(&e))).collect()
    }

    /// Save `edits`. Those that did not save, with why.
    pub fn save_pending(&mut self, edits: &[PendingEdit]) -> Vec<(PendingEdit, String)> {
        let mut left = Vec::new();
        for &edit in edits {
            let action = match edit.0 {
                Doc::Map => {
                    self.start.ask(Ask::Copy);
                    continue;
                }
                Doc::Material(id) => Action::Material(MaterialAction::Save(id)),
                Doc::Sound(id) => Action::Mix(MixAction::Save(id)),
                _ => Action::SaveRules,
            };
            if let Err(Refused::Failed(why)) = self.perform(action, false) {
                left.push((edit, why));
            }
        }
        left
    }

    /// Bring `edit` to the front.
    pub fn review_pending(&mut self, edit: &PendingEdit) {
        match edit.0 {
            // A map whose level is not open has its tags alone: the first
            // that changed.
            Doc::Map if !self.tabs().iter().any(|t| t.doc == Doc::Map) => {
                let changed = self.tags.tags().iter().map(|t| t.id).find(|&id| self.tags.is_changed(id));
                if let Some(id) = changed {
                    self.open_doc(Doc::Tag(id));
                }
            }
            doc => self.open_doc(doc),
        }
    }

    /// Save every open edit.
    pub(super) fn save_all(&mut self) {
        let edits = self.pending_edits(Scope::Exit);
        if edits.is_empty() {
            return self.info("Everything is saved");
        }
        for (_, why) in self.save_pending(&edits) {
            self.error(why);
        }
    }
}
