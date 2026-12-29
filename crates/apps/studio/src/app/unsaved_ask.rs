//! The question an action that drops unsaved changes waits on, in words, and
//! how long it stays (docs/apps/studio/studio-flow.md, "The question about
//! unsaved changes").
//!
//! The window draws it (`ui.rs`, `ui/pending_edits.rs`) and `shell.dialogs`
//! lists it, both with the words of [`App::unsaved_asks`]. A question about
//! leaving the open level goes away with that level: closed by another way or
//! with another one opened, there is nothing left to answer.

use super::edit_owner::EditOwner;
use super::pending_edits::{leaves_map, scope_of};
use super::shell::Surface;
use super::{Action, Answer, App, Doc, ToolKind, Unsaved};

/// The id `shell.dialogs` has for the question.
pub const UNSAVED: &str = "unsaved";

/// The question in the words the window has for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Asks {
    pub question: String,
    pub detail: String,
    /// What is not saved, by name.
    pub unsaved: Vec<String>,
}

/// The open level as far as a question about leaving it goes: the mark moves
/// when the level closes or another open begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LevelMark {
    opened: u64,
    open: bool,
}

impl App {
    fn level_mark(&self) -> LevelMark {
        LevelMark { opened: self.loads.generation(), open: self.session.is_open() }
    }

    /// Holds `action` until [`App::resolve`] answers for `owner`.
    pub(super) fn ask_unsaved(&mut self, action: Action, owner: Unsaved) {
        self.pending_level = leaves_map(self, &action).then(|| self.level_mark());
        self.pending = Some((action, owner));
    }

    /// Lets go of a question about a level that is not the open one by now.
    pub(super) fn drop_stale_question(&mut self) {
        let Some(asked) = self.pending_level else {
            return;
        };
        if asked == self.level_mark() {
            return;
        }
        self.pending_level = None;
        if let Some((action, _)) = self.pending.take() {
            self.discard_prepared_source(&action);
        }
    }

    /// What `action` would drop if it ran now, by name: nothing when it can.
    pub(crate) fn unsaved_before(&self, action: &Action) -> Vec<String> {
        let edits = scope_of(self, action).map(|scope| self.pending_edits_for(action, scope)).unwrap_or_default();
        if !edits.is_empty() {
            return edits.iter().map(|edit| edit.label(self)).collect();
        }
        action.discards(self).map(|tool| self.edit_owner_name(EditOwner::Tool(tool))).into_iter().collect()
    }

    /// Answers Discard while leaving the open level is what waits: the caller
    /// said its unsaved changes may go (`map.new` with `discard`).
    pub(crate) fn leave_unsaved(&mut self) {
        // Each answer lets go of one tool's changes at least.
        for _ in ToolKind::ALL {
            if !self.pending.as_ref().is_some_and(|(action, _)| leaves_map(self, action)) {
                return;
            }
            self.resolve(Answer::Discard);
        }
    }

    /// The question that waits, if one does.
    pub fn unsaved_asks(&self) -> Option<Asks> {
        let (action, owner) = self.pending.as_ref()?;
        let closing_level = matches!(action, Action::CloseDoc(Doc::Map));
        Some(match owner {
            Unsaved::List(list) => {
                let unsaved: Vec<String> = list.edits.iter().map(|edit| edit.label(self)).collect();
                let (question, detail) = if closing_level {
                    let detail = match unsaved.len() {
                        0 => String::new(),
                        1 => "There is 1 item to review.".to_owned(),
                        count => format!("There are {count} items to review."),
                    };
                    (format!("{} has changes that aren’t saved.", self.doc_title(Doc::Map)), detail)
                } else {
                    let edits = super::frame::plural(unsaved.len(), "change", "changes");
                    let what = self.held_words(action);
                    (format!("Save {edits} before {what}?"), "Discard loses the changes listed below.".to_owned())
                };
                Asks { question, detail, unsaved }
            }
            Unsaved::Tool(tool) => {
                let who = self.unsaved_who(action);
                let (question, detail) = if closing_level {
                    (format!("{who} has changes that aren’t saved."), "Save them before closing the level?".to_owned())
                } else {
                    let detail = tool_question(action)
                        .map_or_else(|| "Save them first?".to_owned(), |what| format!("Save them before {what}?"));
                    (format!("{who} has unsaved edits."), detail)
                };
                Asks { question, detail, unsaved: vec![self.edit_owner_name(EditOwner::Tool(*tool))] }
            }
        })
    }

    /// What the held action is, in the list's words: a close names the tab
    /// it closes (the level by its name, another tab by its title).
    pub fn held_words(&self, action: &Action) -> String {
        match action {
            Action::Quit => "quitting".into(),
            Action::RestartStudio => "restarting".into(),
            Action::CloseDoc(Doc::Map) => format!("closing the level {}", self.doc_title(Doc::Map)),
            // Its title is the screen shown, not the edits the close drops.
            Action::CloseDoc(Doc::Ui) => "closing the UI Screens tab".into(),
            Action::CloseDoc(doc) => format!("closing the {} tab", self.doc_title(*doc)),
            Action::OpenFont(_) => "opening another font".into(),
            _ => "opening another level".into(),
        }
    }

    /// Whose edits the question about one tool is about.
    fn unsaved_who(&self, action: &Action) -> String {
        if let Action::CloseDoc(doc) = action {
            return self.doc_title(*doc);
        }
        match self.pending_surface().unwrap_or(Surface::Scene) {
            Surface::Scene => self.loaded_map().map_or_else(|| "The level".to_owned(), |map| self.name_of_map(map)),
            Surface::Playlists => "The playlist file".to_owned(),
            Surface::UiScreens => "The UI screen".to_owned(),
            Surface::Hud => "The HUD map".to_owned(),
            Surface::Tags => "The level's tags".to_owned(),
            Surface::Scripts => "The level's scripts".to_owned(),
            Surface::Package => "The package".to_owned(),
        }
    }
}

/// What the held action does, when it is one the question about one tool can
/// name; any other asks plainly, never naming the wrong thing.
fn tool_question(action: &Action) -> Option<&'static str> {
    match action {
        Action::Quit => Some("quitting"),
        Action::RestartStudio => Some("restarting"),
        Action::SelectMap(_)
        | Action::OpenMapPack(_)
        | Action::OpenOwnShape
        | Action::SelectHalo1Map(_)
        | Action::SelectEvolvedMap { .. }
        | Action::OpenAsset { .. }
        | Action::OpenFields { .. }
        | Action::TryTag { .. } => Some("opening another level"),
        Action::OpenPackageEntry(_) => Some("opening another package"),
        Action::OpenSource(_) | Action::DropFile { .. } | Action::Drop { .. } => Some("opening another source"),
        Action::OpenHopper(_) => Some("opening another playlist file"),
        Action::PlaylistLive(_) => Some("opening the playlists Live serves"),
        Action::NewHopper | Action::NewDefaultHopper => Some("starting a new playlist file"),
        Action::CloseDoc(_) => Some("closing the tab"),
        _ => None,
    }
}
