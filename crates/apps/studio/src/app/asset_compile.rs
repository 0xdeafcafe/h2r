//! Compile a vehicle document from the active package into the level's
//! draft. Its GLB keeps the inputs that the package's bring patch builds.

use std::{collections::BTreeMap, path::Path};

use ::asset_compile::{Refusal, Report};
use asset_flow::{Asset, Kind};
use map::{FourCC, TagId};
use scenario_edit::geometry::Bounds;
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
            return Some("This level is a map of its own, and a new vehicle goes in over one of the disc's levels so far. Open one of those to try it.");
        }
        None
    }

    pub(crate) fn compile_asset(&mut self, package: &str, name: &str) -> Result<Report, Refusal> {
        self.compile_vehicle(package, name).map(|(_, report)| report)
    }

    pub(super) fn compile_vehicle(&mut self, package: &str, name: &str) -> Result<(TagId, Report), Refusal> {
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
        if let Some(why) = ::asset_compile::authored_refusal(&asset) {
            return Err(why);
        }
        let path = package_doc::own_path_of(&loaded.package.manifest, &asset.tag_path())
            .map_err(|why| Refusal::new("package", why.to_string(), "Make the asset in a package of your own."))?;
        let replace = self.tags.tags().iter().find(|tag| tag.group.0 == *b"vehi" && tag.name.eq_ignore_ascii_case(&path))
            .map(|tag| {
                self.tags.brought().and_then(|b| b.models.iter().position(|m| m.vehicle() == Some(tag.id)))
                    .ok_or_else(|| Refusal::new("name", format!("{path} is a vehicle of this level"), "Give the new asset a different name."))
            }).transpose()?;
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
        let attachments = asset.effects.iter().chain(&asset.sounds).map(|a| &a.what)
            .filter(|file| !file.contains(':'));
        let colours = asset.materials.values().filter(|m| m.shader.is_none() && m.way == asset_flow::Way::Import)
            .filter_map(|m| m.colour.as_ref());
        let mut inputs = BTreeMap::new();
        let mut size = glb.len() as u64;
        for path in attachments.chain(asset.damage.shown.values()).chain(colours) {
            if inputs.contains_key(path) {
                continue;
            }
            let bytes = loaded.files.get(path)
                .ok_or_else(|| Refusal::new(path, "the asset's file is missing", "Import it again on its page."))?;
            size += bytes.len() as u64;
            if size > ::workspace::MAX_FILE_BYTES {
                return Err(Refusal::new(path, "the model and its files are too large for the package", "Use smaller files."));
            }
            inputs.insert(path.clone(), bytes.clone());
        }
        take.vehicle = Some(asset);
        let glb = file::taken_as_with_inputs(glb, &take, &inputs).map_err(bad_model)?;
        if glb.len() as u64 > ::workspace::MAX_FILE_BYTES {
            return Err(too_large());
        }
        let (first, mut made) = match replace {
            Some(index) => (index, self.built_replacing(&map, index, glb.into())?),
            None => {
                let first = self.tags.brought().map_or(0, |held| held.models.len());
                (first, self.built_with(&map, &self.tags, &[(path, glb.into())])?)
            }
        };
        let tag = made.map.models.get(first).and_then(|m| m.vehicle())
            .ok_or_else(|| Refusal::new("model.file", "the build made no vehicle tag", "Check the model and the vehicle it starts from."))?;
        let report = made.vehicles.get_mut(first).and_then(Option::take)
            .ok_or_else(|| Refusal::new("model.file", "the vehicle document did not reach the build", "Export the model as a new GLB and compile it again."))?;
        self.tag_step(format!("compile {name}"), |app| {
            if replace.is_some() {
                app.tags.replace_brought(made.map, &made.set, &made.raw, first)
            } else {
                app.tags.lay_brought(made.map, &made.set, &made.raw, first, false)
            }
        }).map_err(|why| Refusal::new("level", why, "Check the level's tag names and resources."))?;
        Ok((tag, report))
    }

    /// Tells the level of `tag`, the vehicle at `path` that a mesh file makes,
    /// and how large it is: the map has neither. Whether it took the number.
    pub(super) fn expect_vehicle(&mut self, tag: TagId, path: &str) -> Result<bool, String> {
        if !self.session.expect_tag_as(tag, FourCC(*b"vehi"), path).map_err(|why| why.to_string())? {
            return Ok(false);
        }
        let mesh = self.tags.brought_as(tag).map(|mesh| mesh.glb.clone());
        if let Some(glb) = mesh {
            let plan = file::read(&glb).and_then(|source| file::plan(&source, path, None)).map_err(|why| why.to_string())?;
            let (min, max) = plan.model.bounds();
            self.session.know_box(tag, Bounds { min, max });
        }
        Ok(true)
    }
}
