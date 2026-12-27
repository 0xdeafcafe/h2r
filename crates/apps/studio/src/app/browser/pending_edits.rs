//! What is edited in the browser and not saved, under the native build's
//! names (`app/pending_edits.rs`): the open map's level and its tags, and
//! each material, script, sound and picture of the visitor's own. Nothing waits on
//! these here: a map with edits is asked about as another opens
//! (`web::shell`), and a document as its tab closes.

use super::material::MaterialAction;
use super::mixes::MixAction;
use super::shell::Doc;
use super::{Action, App, Refused};
use crate::web::start::Ask;

/// What Save all does.
pub const SAVE_ALL: &str = "Saves every open edit. Tags and a script go into the package saves go to, and the rest are downloads";

/// Which edits are asked for: here always all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Exit,
}

/// Edits that are not saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingEdit {
    /// The changes of the open map's tags and pictures.
    Tags,
    /// What is placed on the open map and changed of the meshes
    /// (`Doc::Map`), or a document.
    Doc(Doc),
}

impl PendingEdit {
    /// What saving it does.
    pub fn saves(&self) -> &'static str {
        match self {
            Self::Tags => "Saves them into the package saves go to",
            Self::Doc(Doc::Map) => "Saves it into the package saves go to",
            Self::Doc(Doc::SourceAsset(_)) => "Saves it into its package",
            Self::Doc(Doc::Rules) => "Saves it into the package saves go to",
            Self::Doc(_) => "Gives you its file",
        }
    }
}

impl App {
    /// What is placed on the open map, or a mesh of it, has edits that are not
    /// saved. A tag's are [`PendingEdit::Tags`].
    pub(crate) fn map_edited(&self) -> bool {
        self.session.is_level_dirty() || self.own_shapes_unsaved()
    }

    /// [`Self::map_edited`] of what is placed on it alone.
    pub(crate) fn placed_edited(&self) -> bool {
        self.session.is_placed_dirty()
    }

    pub fn pending_edits(&self, _scope: Scope) -> Vec<PendingEdit> {
        let tags = self.tags_unsaved().then_some(PendingEdit::Tags);
        let map = self.map_edited().then_some(Doc::Map);
        let own = self.tabs().iter().map(|t| t.doc).filter(|&d| matches!(d, Doc::Material(_) | Doc::Rules | Doc::Sound(_) | Doc::SourceAsset(_)));
        let docs = map.into_iter().chain(own.filter(|&d| self.doc_dirty(d))).map(PendingEdit::Doc);
        tags.into_iter().chain(docs).collect()
    }

    /// Each with its name.
    pub fn unsaved_rows(&self) -> Vec<(PendingEdit, String)> {
        let map = || self.name_of_map(self.loaded_map().unwrap_or("The level"));
        let name = |e: &PendingEdit| match *e {
            PendingEdit::Tags => {
                let n = self.tags.tags().iter().filter(|t| self.doc_dirty(Doc::Tag(t.id))).count();
                format!("{}, {}", map(), super::frame::plural(n, "changed tag", "changed tags"))
            }
            PendingEdit::Doc(Doc::Map) => {
                let what = [(self.placed_edited(), "what is placed on it"), (self.meshes_unsaved(), "changed meshes")];
                let what: Vec<&str> = what.into_iter().filter_map(|(there, what)| there.then_some(what)).collect();
                format!("{}, {}", map(), what.join(", "))
            }
            PendingEdit::Doc(doc) => self.doc_title(doc),
        };
        self.pending_edits(Scope::Exit).into_iter().map(|e| (e, name(&e))).collect()
    }

    /// Save `edits`. Those that did not save, with why.
    pub fn save_pending(&mut self, edits: &[PendingEdit]) -> Vec<(PendingEdit, String)> {
        let mut left = Vec::new();
        for &edit in edits {
            let action = match edit {
                PendingEdit::Tags => {
                    if let Err(why) = self.save_map_tags() {
                        left.push((edit, why));
                    }
                    continue;
                }
                PendingEdit::Doc(Doc::Map) => {
                    // What no package can hold is in the patched copy.
                    let copy = !self.edits_beyond_lines().is_empty();
                    let saved = self.perform(Action::Save, false);
                    if copy {
                        self.start.ask(Ask::Copy);
                    } else if let Err(Refused::Failed(why)) = saved {
                        left.push((edit, why));
                    }
                    continue;
                }
                PendingEdit::Doc(Doc::Material(id)) => Action::Material(MaterialAction::Save(id)),
                PendingEdit::Doc(Doc::Sound(id)) => Action::Mix(MixAction::Save(id)),
                PendingEdit::Doc(doc @ Doc::SourceAsset(_)) => Action::SavePicture(doc),
                PendingEdit::Doc(_) => Action::SaveRules,
            };
            if let Err(Refused::Failed(why)) = self.perform(action, false) {
                left.push((edit, why));
            }
        }
        left
    }

    /// Bring `edit` to the front.
    pub fn review_pending(&mut self, edit: &PendingEdit) {
        match *edit {
            // The first that changed.
            PendingEdit::Tags => {
                let changed = self.tags.tags().iter().map(|t| t.id).find(|&id| self.doc_dirty(Doc::Tag(id)));
                if let Some(id) = changed {
                    self.open_doc(Doc::Tag(id));
                }
            }
            PendingEdit::Doc(doc) => self.open_doc(doc),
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
