//! Compile a vehicle document from the active package into the level's
//! draft. Its GLB keeps the inputs that the package's bring patch builds.

use std::path::Path;

use ::asset_compile::{Refusal, Report};
use asset_flow::{Asset, Kind};
use structure_import::model as file;

use super::edit_target::TagsOf;
use super::{App, package_doc};

impl App {
    pub(crate) fn asset_compile_refusal(&self) -> Option<&'static str> {
        if self.forge_mode_on() {
            return Some("Turn off Forge mode to compile a vehicle.");
        }
        if self.session.map_name().is_none() {
            return Some("Open a Halo 2 level to compile a vehicle.");
        }
        if self.browsing().is_some() {
            return Some("Return to the open level from the browsed tag list to compile a vehicle.");
        }
        if !self.kept_in_package() {
            return Some("Open a level whose edits are saved in a package to compile a vehicle.");
        }
        None
    }

    pub(crate) fn compile_asset(&mut self, package: &str, name: &str) -> Result<Report, Refusal> {
        if let Some(fix) = self.asset_compile_refusal() {
            return Err(Refusal::new("level", "the level cannot take a vehicle here", fix));
        }
        self.sync_tags();
        let map = self.map_of(TagsOf::Open)
            .ok_or_else(|| Refusal::new("level", "there is no open level", "Open a Halo 2 level to compile a vehicle."))?;
        let (loaded, _) = package_doc::loaded_local(&self.data_root(), package)
            .map_err(|why| Refusal::new("package", why.to_string(), "Select the local package with this asset."))?;
        let source = format!("assets/{name}/asset.yaml");
        let doc = loaded.files.get(&source)
            .ok_or_else(|| Refusal::new("asset", format!("{source} is missing"), format!("Save it as an item of package {package} first.")))?;
        let asset: Asset = serde_yaml_ng::from_slice(doc)
            .map_err(|why| Refusal::new("asset", why.to_string(), format!("Fix {source} so it reads as an asset document.")))?;
        if asset.name != name {
            return Err(Refusal::new("name", format!("{source} is named {}", asset.name), format!("Give the document the name {name}, or open the asset by its own name.")));
        }
        if asset.kind != Kind::Vehicle {
            return Err(Refusal::new("kind", "this document is for another kind of asset", "Choose a vehicle document to compile."));
        }
        let path = asset.tag_path();
        if self.tags.tags().iter().any(|tag| tag.group.0 == *b"vehi" && tag.name.eq_ignore_ascii_case(&path)) {
            return Err(Refusal::new("name", format!("{path} already exists in this level"), "Choose an unused asset name, or undo the draft compile."));
        }
        let rel = asset.model.file.clone()
            .ok_or_else(|| Refusal::new("model.file", "the document names no built model", "Save the built model as a GLB in the package and choose it in the document."))?;
        if !Path::new(&rel).extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("glb")) {
            return Err(Refusal::new("model.file", format!("{rel} is not a GLB"), "Save the model as a GLB, then choose the GLB in the document."));
        }
        let glb = loaded.files.get(&rel)
            .ok_or_else(|| Refusal::new("model.file", format!("{rel} is missing"), format!("Add it to package {package}.")))?;
        let too_large = || Refusal::new("model.file", "the GLB is too large for the package", format!("Make {rel} smaller than {} MiB.", ::workspace::MAX_FILE_BYTES >> 20));
        if glb.len() as u64 > ::workspace::MAX_FILE_BYTES {
            return Err(too_large());
        }
        let bad_model = |why: structure_import::Error| Refusal::new("model.file", why.to_string(), format!("Fix the GLB {rel}."));
        let mut take = file::read(glb).map_err(bad_model)?.take;
        take.vehicle = Some(asset);
        let glb = file::taken_as(glb, &take).map_err(bad_model)?;
        if glb.len() as u64 > ::workspace::MAX_FILE_BYTES {
            return Err(too_large());
        }
        let first = self.tags.brought().map_or(0, |held| held.models.len());
        let mut made = self.built_with(&map, &self.tags, &[(path, glb.into())])?;
        let report = made.vehicles.get_mut(first).and_then(Option::take)
            .ok_or_else(|| Refusal::new("model.file", "the vehicle document did not reach the build", "Export the model as a new GLB and compile it again."))?;
        self.tag_step(format!("compile {name}"), |app| {
            app.tags.lay_brought(made.map, &made.set, &made.raw, first, false)
        }).map_err(|why| Refusal::new("level", why, "Check the level's tag names and resources."))?;
        Ok(report)
    }
}
