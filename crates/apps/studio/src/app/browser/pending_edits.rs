//! What is edited in the browser and not saved, under the native build's
//! names (`app/pending_edits.rs`): of the open map its tags, and of its level
//! what the page's package does not hold (`app/browser/level_kept.rs`), and
//! each script of it with text the level does not have, its cinematics, and
//! each material,
//! game type script, sound and picture of the visitor's own. Nothing waits on
//! these here: a map with edits is asked about as another opens
//! (`web::shell`), and a document as its tab closes.

use super::material::MaterialAction;
use super::mixes::MixAction;
use super::shell::Doc;
use super::{Action, App, CinematicAction, Refused};
use crate::web::start::Ask;

/// What Save all does.
pub const SAVE_ALL: &str = "Saves every open edit. Tags and a script go into the package saves go to, and the rest are downloads";

/// How the text of a script gets into its level.
const COMPILE: &str = "Save to the level, on the Scripts page, compiles it into the level. Review opens it";

/// Why a shot of the level's own is not in it.
const SHOTS: &str = "The script it is in does not compile. Review opens it, with why";

/// Which edits are asked for: here always all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Exit,
}

/// Edits that are not saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingEdit {
    /// The changes of the open map's tags and meshes.
    Tags,
    /// What is typed of a level's scripts and is not compiled into it.
    Scripts,
    /// The cinematics of the package saves go to.
    Cinematics,
    /// The shots of the level's own that did not compile into it.
    Shots,
    /// The open map's level (`App::map_edited`), or a document.
    Doc(Doc),
}

impl PendingEdit {
    /// What saving it does.
    pub fn saves(&self) -> &'static str {
        match self {
            Self::Tags => "Saves them into the package saves go to",
            Self::Scripts => COMPILE,
            Self::Cinematics => "Saves them into the package saves go to",
            Self::Shots => SHOTS,
            Self::Doc(Doc::Map) => "Gives you a copy of the level with every change in it",
            Self::Doc(Doc::SourceAsset(_)) => "Saves it into its package",
            Self::Doc(Doc::Rules) => "Saves it into the package saves go to",
            Self::Doc(_) => "Gives you its file",
        }
    }
}

impl App {
    pub fn pending_edits(&self, _scope: Scope) -> Vec<PendingEdit> {
        let tags = self.tags_unsaved().then_some(PendingEdit::Tags);
        let scripts = (!self.unsaved_script_drafts().is_empty()).then_some(PendingEdit::Scripts);
        let films = (!self.cinematic_authored_unsaved().is_empty()).then_some(PendingEdit::Cinematics);
        let shots = (!self.cinematic_drafts().is_empty()).then_some(PendingEdit::Shots);
        let map = self.map_edited().then_some(Doc::Map);
        let own = self.tabs().iter().map(|t| t.doc).filter(|&d| matches!(d, Doc::Material(_) | Doc::Rules | Doc::Sound(_) | Doc::SourceAsset(_)));
        let docs = map.into_iter().chain(own.filter(|&d| self.doc_dirty(d))).map(PendingEdit::Doc);
        tags.into_iter().chain(scripts).chain(films).chain(shots).chain(docs).collect()
    }

    /// Each with its name.
    pub fn unsaved_rows(&self) -> Vec<(PendingEdit, String)> {
        let map = || self.name_of_map(self.loaded_map().unwrap_or("The level"));
        let name = |e: &PendingEdit| match *e {
            PendingEdit::Tags => {
                let n = self.tags.tags().iter().filter(|t| self.doc_dirty(Doc::Tag(t.id))).count();
                let tags = (n > 0).then(|| super::frame::plural(n, "changed tag", "changed tags"));
                let meshes = self.meshes_unsaved().then(|| "changed meshes".to_owned());
                let what: Vec<String> = tags.into_iter().chain(meshes).collect();
                format!("{}, {}", map(), what.join(", "))
            }
            PendingEdit::Scripts => match &self.unsaved_script_drafts()[..] {
                [one] => one.title(),
                all => super::frame::plural(all.len(), "HaloScript draft", "HaloScript drafts"),
            },
            PendingEdit::Cinematics => match &self.cinematic_authored_unsaved()[..] {
                [(_, title)] => format!("{title}, a cinematic"),
                all => super::frame::plural(all.len(), "changed cinematic", "changed cinematics"),
            },
            PendingEdit::Shots => match &self.cinematic_drafts()[..] {
                [(name, _)] => format!("The shots of {name}"),
                all => format!("The shots of {} cutscenes", all.len()),
            },
            PendingEdit::Doc(Doc::Map) => format!("{}, its level", map()),
            PendingEdit::Doc(doc) => self.doc_title(doc),
        };
        self.pending_edits(Scope::Exit).into_iter().map(|e| (e, name(&e))).collect()
    }

    /// Save `edits`. Those that did not save, with why.
    pub fn save_pending(&mut self, edits: &[PendingEdit]) -> Vec<(PendingEdit, String)> {
        let mut left = Vec::new();
        for &edit in edits {
            let action = match edit {
                PendingEdit::Tags => Action::Save,
                PendingEdit::Scripts => {
                    left.push((edit, COMPILE.to_owned()));
                    continue;
                }
                PendingEdit::Cinematics => {
                    for (name, title) in self.cinematic_authored_unsaved() {
                        match self.cinematic_save(Some(&name)) {
                            Ok(_) => self.info(format!("Saved {title}")),
                            Err(why) => left.push((edit, format!("{title} was not saved: {}", why.message()))),
                        }
                    }
                    continue;
                }
                PendingEdit::Shots => {
                    left.push((edit, SHOTS.to_owned()));
                    continue;
                }
                PendingEdit::Doc(Doc::Map) => {
                    self.start.ask(Ask::Copy);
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
            PendingEdit::Scripts => {
                if let Err(why) = self.review_script_drafts() {
                    self.error(why);
                }
            }
            PendingEdit::Cinematics | PendingEdit::Shots => {
                let named = if *edit == PendingEdit::Shots { self.cinematic_drafts() } else { self.cinematic_authored_unsaved() };
                match self.open_page("cinematics") {
                    Ok(()) => self.dispatch(Action::Cinematic(CinematicAction::Select(named.into_iter().next().map(|(name, _)| name).unwrap_or_default()))),
                    Err(why) => self.error(why),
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
