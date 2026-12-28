//! A render model's mesh on the app (docs/apps/studio/model-editor.md): find a
//! render model by name or id, pick the section it opens in edit mode, and
//! save the geometry session's edits into the edit target.
//!
//! The editing is the Modeling tool's: the section opens through
//! `ModelAction::Open`, every edit is a `ModelAction::Apply` (one undo step
//! of the map document), and the bytes are the ones `geometry_edit` writes
//! for the map's save (in place, or a grown raw block with the section
//! re-encoded). [`App::save_mesh_edits`] puts those bytes in the edit
//! target as a `map-patch` item: a BPS patch from the disc map to the map
//! with the geometry edits alone, and its base file. There is one save
//! path: the map's own writer makes the bytes, the package document's
//! `put_map_patch` files them.

use content_hash::Sha256;
use geometry_edit::{Target, TargetInfo, TargetKind};
use map::{FourCC, TagId};

use super::App;
use super::package_doc;

const MODE: FourCC = FourCC(*b"mode");

/// What [`App::save_mesh_edits`] wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshSaved {
    pub package: String,
    pub map: String,
    /// The `map-patch` item's index and its two files in the package.
    pub item: usize,
    pub patch: String,
    pub base: String,
    /// The patch's size, and the map's before and after.
    pub bytes: usize,
    pub base_len: usize,
    pub edited_len: usize,
    /// Whether anything on disc changed (a save of the same edits again
    /// writes nothing).
    pub changed: bool,
}

/// Why [`App::save_mesh_edits`] wrote nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeshSaveRefusal {
    /// No map open, or no geometry edited.
    NoDocument(String),
    /// The edits or the package cannot take it now; the reason says why.
    Refused(String),
}

impl std::fmt::Display for MeshSaveRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MeshSaveRefusal::NoDocument(m) | MeshSaveRefusal::Refused(m) => f.write_str(m),
        }
    }
}

/// `name` as a tag path compares: lower case, `\` separators.
fn path_key(name: &str) -> String {
    name.replace('/', "\\").to_ascii_lowercase()
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The render model (`mode`) `query` names in the open map: its tag id
    /// (`e1000002`, `0xe1000002`), its path, or a unique part of its path
    /// (`warthog`), each with `mode:` before it or not. A name more than one model matches is refused with the
    /// candidates.
    pub fn find_model(&self, query: &str) -> Result<TagId, String> {
        let source = self.session.source().cloned().ok_or("no scenario is open")?;
        let map = source.open().map_err(|e| e.to_string())?;
        let models: Vec<(TagId, String)> = map
            .tags()
            .iter()
            .filter(|t| t.group == MODE)
            .map(|t| (t.id, t.name.clone().unwrap_or_else(|| format!("{:08x}", t.id.0))))
            .collect();
        let hex = query.strip_prefix("0x").unwrap_or(query);
        if hex.len() == 8
            && let Ok(id) = u32::from_str_radix(hex, 16)
        {
            return models
                .iter()
                .find(|(t, _)| t.0 == id)
                .map(|(t, _)| *t)
                .ok_or_else(|| format!("{query} is not a render model (mode) of this scenario"));
        }
        let want = path_key(query.strip_prefix("mode:").unwrap_or(query));
        if let Some((id, _)) = models.iter().find(|(_, n)| path_key(n) == want) {
            return Ok(*id);
        }
        let near: Vec<&(TagId, String)> = models.iter().filter(|(_, n)| path_key(n).contains(&want)).collect();
        match near.as_slice() {
            [(id, _)] => Ok(*id),
            [] => Err(format!("no render model (mode) of this scenario is named like {query:?}")),
            many => {
                let names: Vec<&str> = many.iter().take(6).map(|(_, n)| n.as_str()).collect();
                Err(format!(
                    "{query:?} names {} render models: {}{}; give more of the path",
                    many.len(),
                    names.join(", "),
                    if many.len() > names.len() { ", ..." } else { "" }
                ))
            }
        }
    }

    /// The sections of render model `model`, and the one to open: section
    /// `section`, else the one with the most triangles (the highest level
    /// of detail of the model's main region, on a vehicle its body).
    pub fn model_section(&mut self, model: TagId, section: Option<u32>) -> Result<(Target, Vec<TargetInfo>), String> {
        let list: Vec<TargetInfo> = self
            .modeling_targets(Some(model))?
            .into_iter()
            .filter(|t| t.target.kind == TargetKind::ModeSection)
            .collect();
        let pick = match section {
            Some(n) => list
                .iter()
                .find(|t| t.target.index == n)
                .ok_or_else(|| format!("the model has {} sections; {n} is not one", list.len()))?,
            None => list
                .iter()
                .max_by_key(|t| (t.triangles, std::cmp::Reverse(t.target.index)))
                .ok_or("the model has no section with geometry")?,
        };
        Ok((pick.target, list))
    }

    /// Save the geometry session's edits into `package`, else the edit
    /// target, else Unsorted (`App::save_package`), as a `map-patch` item: the disc map patched with the edits
    /// alone (no other tool's), as the map's save writes them. Refused, with
    /// the reason, when the map's save would refuse them (an edit the format
    /// cannot hold yet, Allow unverified geometry writes off), when the open
    /// map is itself a map package, or when nothing is edited.
    pub fn save_mesh_edits(&mut self, package: Option<&str>) -> Result<MeshSaved, MeshSaveRefusal> {
        use MeshSaveRefusal::{NoDocument, Refused};
        self.sync_modeling();
        let source = self.session.source().cloned().ok_or_else(|| NoDocument("no scenario is open".into()))?;
        let map = self.session.map_name().ok_or_else(|| NoDocument("no scenario is open".into()))?.to_owned();
        if !self.modeling.session.has_changes() && self.own_shapes_unsaved() {
            return Err(Refused("what is changed is the shape of a model made of a file, which is no patch of the map: Save puts it in that file".into()));
        }
        if !self.modeling.session.has_changes() {
            return Err(NoDocument("no geometry is edited: there is nothing to save".into()));
        }
        if let Some(why) = self.geometry_save_refusal() {
            return Err(Refused(why));
        }
        if let Some(dir) = self.session.package_dir() {
            return Err(Refused(format!(
                "the open scenario is the map package {dir}: its edits save as that package's layer (Save), not as a patch of the disc map"
            )));
        }
        let package = self.save_package(package).map_err(Refused)?;
        let changes = self.geometry_changes();
        // The disc map with the geometry edits alone: a fresh read of the
        // scenario, so no other tool's edit rides in the patch.
        let edit = |changes| {
            let mut fresh = scenario_edit::scenario::Scenario::read(&mut source.open()?)?;
            fresh.set_geometry_changes(changes)?;
            scenario_edit::package::edited_bytes(&source, &fresh)
        };
        let edit = |changes| edit(changes).map_err(|e| format!("the map does not save with these edits: {e}"));
        let base = source.read_base().map_err(|e| Refused(format!("reading the disc map: {e}")))?;
        let made = self
            .geometry_patch(&source, &base, &changes, edit, |edited| content::patch::write::bps(&base, edited))
            .map_err(Refused)?;
        let patch = made.bytes;
        let put = package_doc::put_map_patch(&self.data_root(), &package, &map, Sha256::of(&base), &patch)
            .map_err(|e| match e {
                package_doc::Refusal::Params(m) | package_doc::Refusal::Refused(m) | package_doc::Refusal::Failed(m) => {
                    Refused(m)
                }
            })?;
        self.info(format!(
            "saved the geometry edits of {map} to {package} ({}, {} bytes)",
            put.patch,
            patch.len()
        ));
        if let Some(why) = &made.marked {
            self.info(format!("{package} is built from your disc and stays on your devices: {why}"));
        }
        Ok(MeshSaved {
            package,
            map,
            item: put.item,
            patch: put.patch,
            base: put.base,
            bytes: patch.len(),
            base_len: base.len(),
            edited_len: made.edited_len,
            changed: put.changed,
        })
    }
}
