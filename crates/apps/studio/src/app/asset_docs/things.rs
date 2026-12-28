//! The New asset dialog's draft, and the game's own things an asset starts
//! from, looks like and borrows from.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use asset_flow::{Attach, Hurt, Kind, Start, StepId, Way};
use map::FourCC;
use structure_import::{Up, model as mesh_file};
use tags::repo::TagKey;

use super::super::App;
use super::super::new_asset::PackageDraft;
use super::{AssetAction, Loaded, group_of, kind_word};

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

impl Loaded {
    /// What remains of the original model when the selected state is reached.
    pub(crate) fn without(&self, lost: &BTreeSet<String>) -> Self {
        let mut body = self.body.clone();
        for n in (0..body.pieces().len()).rev() {
            if lost.contains(&body.pieces()[n].name) {
                body.remove(n);
            }
        }
        Loaded::new(body.scene(), body.of_the_disc())
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Keep a state mesh in its authored position, using the same origin
    /// and axes as the undamaged model.
    pub(crate) fn asset_damage_file(&mut self, id: u64, state: Hurt, path: &Path) -> Result<String, String> {
        let open = self.asset_docs.get(id)?;
        if open.asset().kind == Kind::Skybox {
            return Err("A sky has no damage states".into());
        }
        let bytes = mesh_file::keep(path, &mesh_file::Take::default()).map_err(|why| why.to_string())?;
        let source = mesh_file::read(&bytes).map_err(|why| why.to_string())?;
        let triangles = source.scene.triangles();
        if triangles == 0 {
            return Err("The damage mesh has no triangles".into());
        }
        if triangles > asset_flow::steps::TRIANGLES {
            return Err(format!("The damage mesh has {triangles} triangles. Use {} or fewer", asset_flow::steps::TRIANGLES));
        }
        let rel = self.asset_put(id, "damage", "glb", &bytes)?;
        self.asset_change(id, "Import a damage mesh", |asset| {
            asset.damage.way = Way::Import;
            asset.damage.shown.insert(state, rel.clone());
        })?;
        Ok(rel)
    }

    pub(crate) fn asset_damage_model(&self, id: u64, rel: &str) -> Result<Arc<Loaded>, String> {
        let path = self.asset_file(id, rel)?;
        let bytes = hostfs::read(&path).map_err(|why| format!("{rel}: {why}"))?;
        let source = mesh_file::read(&bytes).map_err(|why| format!("{rel}: {why}"))?;
        let mut scene = source.scene;
        if scene.up == Up::Y {
            scene = super::model::back(scene);
        }
        Ok(Arc::new(Loaded::new(scene, content::disc_mark::holds(&bytes))))
    }

    pub(crate) fn asset_damage_preview(&mut self, id: u64, state: Option<Hurt>) -> Result<(), String> {
        let open = self.asset_docs.get_mut(id)?;
        if open.asset().kind == Kind::Skybox {
            return Err("A sky has no damage states".into());
        }
        open.damage_preview = state;
        Ok(())
    }

    /// Import an original sound or an effect description as one attachment.
    /// The immutable source stays beside the document for Undo and Redo.
    pub(crate) fn asset_attachment_file(&mut self, id: u64, step: StepId, when: &str, path: &Path) -> Result<String, String> {
        let open = self.asset_docs.get(id)?;
        if !open.steps().iter().any(|entry| entry.id == step) {
            return Err(format!("This asset has no {} step", step.words()));
        }
        if !asset_flow::doc::is_name(when) {
            return Err("Name the event using letters, numbers or underscores".into());
        }
        let meta = hostfs::metadata(path).map_err(|why| format!("{}: {why}", path.display()))?;
        if !meta.is_file() || meta.len() > ::workspace::MAX_FILE_BYTES {
            return Err("Choose a file the package can hold".into());
        }
        let bytes = hostfs::read(path).map_err(|why| format!("{}: {why}", path.display()))?;
        let (folder, extension, bytes, words) = match step {
            StepId::Sounds => {
                if content::disc_mark::holds(&bytes) {
                    return Err("This is a sound from the disc. Pick its game tag to use it".into());
                }
                let wave = ::sound_edit::Wave::import(&bytes)?;
                if !(1..=2).contains(&wave.channels) || wave.pcm.is_empty() {
                    return Err("Choose a sound with samples and one or two channels".into());
                }
                ("sounds", "wav", wave.to_wav(), "Import a sound")
            }
            StepId::Effects => {
                let source = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
                if ::workspace::group_of_source(source)? != FourCC(*b"effe") {
                    return Err("Choose an effect description ending in .effe.yaml".into());
                }
                let text = std::str::from_utf8(&bytes).map_err(|why| why.to_string())?;
                let value: serde_yaml_ng::Mapping = serde_yaml_ng::from_str(text).map_err(|why| why.to_string())?;
                if value.contains_key("take") {
                    return Err("Choose an effect you made, or pick a game's effect from the tag list".into());
                }
                ("effects", "effe.yaml", bytes, "Import an effect")
            }
            _ => return Err("Pick an event on the Sounds or Effects page".into()),
        };
        let rel = self.asset_put(id, folder, extension, &bytes)?;
        self.asset_change(id, words, |asset| {
            let list = if step == StepId::Sounds { &mut asset.sounds } else { &mut asset.effects };
            let binding = Attach { when: when.to_owned(), way: Way::Import, at: None, what: rel.clone() };
            if let Some(old) = list.iter_mut().find(|old| old.when == when && old.at.is_none()) {
                *old = binding;
            } else {
                list.push(binding);
            }
        })?;
        Ok(rel)
    }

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
