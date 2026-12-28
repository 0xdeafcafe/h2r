//! The New asset dialog's draft, and the game's own things an asset starts
//! from, looks like and borrows from.

use asset_flow::{Kind, Start};
use map::FourCC;
use tags::repo::TagKey;

use super::super::App;
use super::super::new_asset::PackageDraft;
use super::{AssetAction, group_of, kind_word};

/// What the New asset dialog holds.
#[derive(Clone, Debug)]
pub struct NewForm {
    pub kind: Kind,
    pub name: String,
    /// It starts from one in the game.
    pub from_game: bool,
    /// That one's path.
    pub from: String,
    pub(crate) query: String,
    pub package: String,
    pub(crate) destination: PackageDraft,
}

impl Default for NewForm {
    fn default() -> Self {
        Self { kind: Kind::Vehicle, name: String::new(), from_game: false, from: String::new(), query: String::new(), package: String::new(), destination: PackageDraft::default() }
    }
}

impl NewForm {
    /// What Make does.
    pub fn action(&self) -> AssetAction {
        let start = if self.from_game { Start::From(address(group_of(self.kind), &self.from)) } else { Start::Scratch };
        AssetAction::Make { package: self.package.clone(), name: self.name.trim().to_owned(), kind: self.kind, start }
    }
}

/// `vehi:objects\vehicles\warthog\warthog`.
pub fn address(group: FourCC, path: &str) -> String {
    format!("{}:{path}", ::tags::defs::fourcc_text(group).trim())
}

impl App {
    /// Opens the New asset dialog, on the package edits go to when that is
    /// one of this person's.
    pub fn ask_new_asset(&mut self) {
        if self.dialogs.asset_new.is_none() {
            let ours = self.local_packages();
            let package = self.edit_target().filter(|t| ours.iter().any(|(id, _)| id == t)).unwrap_or_default();
            self.dialogs.asset_new = Some(NewForm { package, ..NewForm::default() });
        }
    }

    /// Why the draft can't be made.
    pub fn asset_new_refusal(&self, form: &NewForm) -> Option<String> {
        if form.name.trim().is_empty() {
            return Some("Give it a name".into());
        }
        if form.package.is_empty() {
            return Some("Choose the package it is saved to".into());
        }
        if form.from_game && form.from.is_empty() {
            return Some(format!("Choose the {} it starts from", kind_word(form.kind)));
        }
        self.asset_name_refusal(&form.package, form.name.trim())
    }

    /// The paths of every tag of `group`: the open level's, and those of
    /// every map of the disc once it is indexed.
    pub fn asset_game_things(&mut self, group: FourCC) -> Vec<String> {
        let mut out: Vec<String> = self.shown_tags().tags().iter().filter(|t| t.group == group).map(|t| t.name.clone()).collect();
        if let Ok(index) = self.index() {
            out.extend(index.object_keys(None).filter(|k: &&TagKey| k.group == group).map(|k| k.path.clone()));
        }
        out.sort();
        out.dedup();
        out
    }
}
