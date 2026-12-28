//! **Bring in a model** (docs/apps/studio/structure-import.md, "In Studio"):
//! a mesh file as the model of a thing a package makes. The file is read and
//! looked at first ([`App::read_model_file`]: its size, its up axis, what is
//! changed to make it a model), and then taken ([`App::bring_model`]) as one
//! undo step.
//!
//! What draws it reads the open map with the model built in
//! (`TagDoc::brought`): [`with_models`] is the reader, and [`Resources`] the
//! raw data beside it. A Save puts the file in the package with the patch
//! that makes the model of it (`edit_target`), and it is built in again when
//! the map is opened ([`App::open_brought`]).
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use ::content::patch::{self, Overlay};
use ::structure_import::model::{self as file, Plan, Take};
use ::workspace::base::{Base, Shared};
use ::workspace::brought::{self as onto, Mesh};
use map::build::{Block, FixupKind, TagPayload, TagSet};
use map::{FourCC, TagId};
use serde_json::json;

use super::edit_target::TagsOf;
use super::edited_map::{Built, MapBytes, Reader};
use super::model_view::set;
use super::package_doc;
use super::tag_doc::{Brought, BroughtMap, TagDoc};
use super::{App, tag_api};

/// The files a model is brought in from.
pub(crate) const ENDINGS: &[&str] = &structure_import::EXTENSIONS;

/// `reader` of a map, with the models brought into `doc` built into it.
pub(super) fn with_models(reader: Reader, map: Option<&Arc<BroughtMap>>) -> Result<Reader, String> {
    let Some(map) = map else { return Ok(reader) };
    let (from, region, name) = reader;
    let source = Built { overlay: map.overlay.clone(), map: MapBytes::new(from, region)? };
    Ok((Box::new(patch::Reader::new(source)), None, name))
}

/// The raw data of a map with models built into it: their meshes and
/// pictures are after its own.
struct Resources(Arc<Overlay>);

impl assets::resource::ResourceOverlay for Resources {
    fn apply(&self, offset: u64, buf: &mut [u8]) {
        let end = offset + buf.len() as u64;
        for run in self.0.runs().iter().filter(|r| r.offset < end && r.end() > offset) {
            let (from, to) = (run.offset.max(offset), run.end().min(end));
            buf[(from - offset) as usize..(to - offset) as usize].copy_from_slice(&run.bytes[(from - run.offset) as usize..(to - run.offset) as usize]);
        }
    }

    fn end(&self) -> u64 {
        self.0.len()
    }
}

/// `files` of a map, with the models brought into it.
pub(super) fn with_resources(mut files: assets::ResourceFiles, map: Option<&Arc<BroughtMap>>) -> assets::ResourceFiles {
    if let Some(map) = map {
        files.set_overlay(map::ResourceFile::Local, Arc::new(Resources(map.overlay.clone())));
    }
    files
}

/// A mesh file read to be brought in, and the model it would be.
#[derive(Clone, Debug)]
pub(crate) struct Reading {
    /// What the file is called.
    pub from: String,
    /// What the package keeps, with how it is taken in it.
    pub glb: Arc<[u8]>,
    pub take: Take,
    /// How many bones the file has.
    pub bones: usize,
    /// The model, or why it can't be one.
    pub plan: Result<Arc<Plan>, String>,
}

pub(super) struct Installation {
    pub map: BroughtMap,
    pub set: TagSet,
    pub raw: Vec<u32>,
    pub vehicles: Vec<Option<::asset_compile::Report>>,
}

type ModelTag = (FourCC, String, TagId);

/// What a compiled model references from the disc in this build. A loan
/// first brought in by an undone model can still be needed by a later one.
fn borrowed_tags(set: &TagSet, made: &[ModelTag], loans: &HashMap<TagId, &ModelTag>) -> Vec<ModelTag> {
    fn references(block: &Block, found: &mut impl FnMut(TagId)) {
        for fixup in &block.fixups {
            match &fixup.kind {
                FixupKind::TagRef(id) | FixupKind::TagId(id) | FixupKind::TagOffset { tag: id, .. } => found(*id),
                FixupKind::Block { child, .. } | FixupKind::Data(child) | FixupKind::Pointer(child) => references(child, found),
                _ => {}
            }
        }
    }

    if loans.is_empty() {
        return Vec::new();
    }
    let mut pending: Vec<_> = made.iter().map(|(_, _, id)| *id).collect();
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if let Some(TagPayload::Built(block)) = set.tag(id).map(|tag| &tag.payload) {
            references(block, &mut |id| {
                if loans.contains_key(&id) && seen.insert(id) {
                    pending.push(id);
                }
            });
        }
    }
    seen.into_iter().map(|id| (*loans[&id]).clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vehicle_uses_the_disc_tags_its_graph_reaches() {
        let mut set = TagSet::new(map::CacheType::Multiplayer, "fixture", "fixture");
        let add = |set: &mut TagSet, group, name: &str, block| {
            let group = FourCC(group);
            let id = set.add_tag(group, name, TagPayload::Built(block)).unwrap();
            (group, name.to_owned(), id)
        };
        let clip = add(&mut set, *b"jmad", "clip", Block::zeroed(0));
        let unused = add(&mut set, *b"jmad", "another_graph", Block::zeroed(0));
        let mut graph = Block::zeroed(8);
        graph.tag_ref(0, clip.2);
        let graph = add(&mut set, *b"jmad", "graph", graph);
        let mut model = Block::zeroed(8);
        model.tag_ref(0, graph.2);
        let model = add(&mut set, *b"hlmt", "model", model);
        let loans = [&clip, &graph, &unused].into_iter().map(|loan| (loan.2, loan)).collect();
        assert_eq!(borrowed_tags(&set, &[model], &loans), [clip, graph]);
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The blank Model page in front can look at a dropped mesh before it is taken.
    pub(crate) fn model_drop_target(&self) -> Option<TagId> {
        self.shows_model(self.front_page())
            .then(|| self.front_tag_doc())
            .flatten()
            .filter(|&tag| self.nothing_to_draw(tag))
    }

    pub(crate) fn preview_model_file(&mut self, tag: TagId, path: &Path) -> Result<(), String> {
        if let Some(why) = self.mesh_refusal(tag) {
            return Err(why);
        }
        let read = self.read_model_file(path, &Take::default())?;
        self.model_view.mesh = Some((tag, read));
        Ok(())
    }

    /// `f` on the file of the map `map`, without what is edited in it.
    pub(super) fn on_map<T>(&self, map: &str, f: impl FnOnce(Base<'_>) -> Result<T, String>) -> Result<T, String> {
        let (from, region, _) = self.reader_of(map)?;
        let mut bytes = MapBytes::new(from, region)?;
        f(Base::Shared(&Shared::new(&mut bytes)))
    }

    pub(super) fn mesh_reading(&self, from: &str, glb: Vec<u8>) -> Result<Reading, String> {
        let source = file::read(&glb).map_err(|e| e.to_string())?;
        let map = self.map_of(TagsOf::Open).ok_or("open a map first")?;
        // The name says nothing of the size or the notes: it is given its
        // own when it is taken.
        let plan = self.on_map(&map, |base| onto::plan(base, Mesh { path: from, glb: &glb }));
        let too_big = glb.len() as u64 > ::workspace::MAX_FILE_BYTES;
        let plan = if too_big { Err(format!("It is {} MB, and a package holds files of up to {} MB", glb.len() >> 20, ::workspace::MAX_FILE_BYTES >> 20)) } else { plan };
        Ok(Reading { from: from.to_owned(), glb: glb.into(), take: source.take, bones: source.skin.bones.len(), plan: plan.map(Arc::new) })
    }

    /// The mesh file at `path` and the model it would be, taken as `take`
    /// says. An error is a file that does not read.
    pub(crate) fn read_model_file(&self, path: &Path, take: &Take) -> Result<Reading, String> {
        let name = path.file_name().map_or_else(|| "model".into(), |n| n.to_string_lossy().into_owned());
        self.mesh_reading(&name, file::keep(path, take).map_err(|e| e.to_string())?)
    }

    /// `reading` taken another way.
    pub(crate) fn retake_mesh(&self, reading: &Reading, take: &Take) -> Result<Reading, String> {
        self.mesh_reading(&reading.from, file::taken_as(&reading.glb, take).map_err(|e| e.to_string())?)
    }

    /// Why `tag` can't be given a model from a file.
    pub(crate) fn mesh_refusal(&self, tag: TagId) -> Option<String> {
        if let Some(why) = self.no_model_start(tag) {
            return Some(why);
        }
        if self.shown_tags().copied(tag).is_none() {
            return Some("It is one of the level's own, and the map file can't name a model from a package. Make a copy of it in your package first (New from this), and give that the model".into());
        }
        (!self.kept_in_package()).then(|| "The model goes in a package, and this map is saved as a file of its own".into())
    }

    /// Where the tags of a model for `tag` go: its own path, or that with a
    /// number when something of a model is there.
    fn mesh_path(&self, tag: TagId) -> Result<String, String> {
        let doc = &self.tags;
        let own = &doc.tag(tag).ok_or("no such tag")?.name;
        let taken = |p: &str| {
            let under = format!("{p}\\");
            doc.tags().iter().any(|t| match &t.group.0 {
                b"hlmt" | b"mode" | b"coll" | b"phmo" => t.name.eq_ignore_ascii_case(p),
                b"bitm" | b"shad" => t.name.get(..under.len()).is_some_and(|n| n.eq_ignore_ascii_case(&under)),
                _ => false,
            })
        };
        let more = (2..).map(|n| format!("{own}_{n}"));
        std::iter::once(own.clone()).chain(more).find(|p| !taken(p)).ok_or_else(|| "it has no path free".into())
    }

    /// Give `tag` the mesh file `reading` as its model, with its size. One
    /// undo step. The model.
    pub(crate) fn bring_model(&mut self, tag: TagId, reading: &Reading) -> Result<TagId, String> {
        if let Some(why) = self.mesh_refusal(tag) {
            return Err(why);
        }
        reading.plan.as_ref().map_err(Clone::clone)?;
        let path = self.mesh_path(tag)?;
        let map = self.map_of(TagsOf::Open).ok_or("open a map first")?;
        let made = self.built_with(&map, &self.tags, &[(path.clone(), reading.glb.clone())]).map_err(|why| why.to_string())?;
        let first = made.map.models.len() - 1;
        let model = made.map.models[first].model().ok_or("it has no model")?;
        let (lo, hi) = reading.plan.as_ref().map_err(Clone::clone)?.model.bounds();
        let middle: [f32; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
        let radius = (0..3).map(|k| ((hi[k] - lo[k]) / 2.0).powi(2)).sum::<f32>().sqrt();
        let label = format!("bring in {}", reading.from);
        self.tag_step(label, |app| {
            app.tags.lay_brought(made.map, &made.set, &made.raw, first, false)?;
            set(app, tag, "model", json!(format!("hlmt:{path}")))?;
            for (field, value) in [("bounding_radius", json!(radius)), ("bounding_offset", json!(middle))] {
                if tag_api::resolve(&app.tags, tag, field).is_ok() {
                    set(app, tag, field, value)?;
                }
            }
            // Its look was one of the model it had.
            let none = app.tags.string_id("").is_some() && tag_api::resolve(&app.tags, tag, "default_variant").is_ok();
            if none { set(app, tag, "default_variant", json!("")) } else { Ok(()) }
        })?;
        Ok(model)
    }

    /// `map` built with the models `doc` has of files, and `more` after them.
    pub(super) fn built_with(&self, map: &str, doc: &TagDoc, more: &[(String, Arc<[u8]>)]) -> Result<Installation, ::asset_compile::Refusal> {
        self.built_meshes(map, doc, more, None)
    }

    pub(super) fn built_replacing(&self, map: &str, index: usize, glb: Arc<[u8]>) -> Result<Installation, ::asset_compile::Refusal> {
        self.built_meshes(map, &self.tags, &[], Some((index, glb)))
    }

    fn built_meshes(
        &self,
        map: &str,
        doc: &TagDoc,
        more: &[(String, Arc<[u8]>)],
        replacement: Option<(usize, Arc<[u8]>)>,
    ) -> Result<Installation, ::asset_compile::Refusal> {
        let bad_level = |why| ::asset_compile::Refusal::new("level", why, "Reopen the level and try again.");
        let have = doc.brought().map(|m| m.models.as_slice()).unwrap_or_default();
        let there = |m: &Brought| m.model().is_some_and(|id| doc.tag(id).is_some());
        // One that was undone leaves its path and keeps its place, so that
        // the ids after it stay.
        let paths = have.iter().enumerate().map(|(n, m)| if there(m) { m.path.clone() } else { format!("undone\\{n}") });
        let files = have.iter().enumerate().map(|(index, mesh)| {
            replacement.as_ref().filter(|(slot, _)| *slot == index)
                .map_or_else(|| mesh.glb.clone(), |(_, glb)| glb.clone())
        });
        let all: Vec<(String, Arc<[u8]>)> = paths.zip(files).chain(more.iter().cloned()).collect();
        let meshes: Vec<Mesh<'_>> = all.iter().map(|(path, glb)| Mesh { path, glb }).collect();
        let mut previous: Vec<_> = have.iter().zip(&all).flat_map(|(model, (path, _))| {
            let named = move |(group, name, id): &ModelTag| {
                let name = name.strip_prefix(&model.path).map_or_else(|| name.clone(), |suffix| format!("{path}{suffix}"));
                (*group, name, *id)
            };
            model.tags.iter().map(named).chain(model.loaned.iter().cloned())
        }).collect();
        previous.sort_unstable_by_key(|(_, _, id)| id.0);
        previous.dedup();
        let reserved = doc.brought_reserved();
        #[cfg(feature = "native")]
        let disc = self.tags_root();
        #[cfg(not(feature = "native"))]
        let disc = self.data_root().join("tags");
        let built = self.on_map(map, |base| Ok(onto::build_reusing(base, &meshes, Some(&disc), &previous, reserved))).map_err(bad_level)??;
        let loans = built.loaned.iter().map(|loan| (loan.2, loan)).collect();
        let models: Vec<Brought> = all.into_iter().zip(built.models).map(|((path, glb), tags)| {
            let loaned = borrowed_tags(&built.set, &tags, &loans);
            Brought { path, glb, tags, loaned }
        }).collect();
        for (index, (was, now)) in have.iter().zip(&models).enumerate() {
            if was.root() != now.root() || was.model() != now.model() {
                return Err(bad_level(format!("{} would have a different tag number", was.path)));
            }
            if replacement.as_ref().is_some_and(|(slot, _)| *slot != index)
                && there(was) && (was.tags != now.tags || was.loaned != now.loaned)
            {
                return Err(bad_level(format!("Replacing this vehicle would move the tags of {}", was.path)));
            }
        }
        Ok(Installation {
            map: BroughtMap { models, overlay: Arc::new(built.overlay) },
            set: built.set,
            raw: built.raw,
            vehicles: built.vehicles,
        })
    }

    /// Put the models packages make of files for `map` in `doc`, which is
    /// being opened: each `(package, tag, file)`. Answers what did not open.
    pub(super) fn open_brought(&self, doc: &mut TagDoc, map: &str, files: &[(String, String, String)]) -> Vec<String> {
        let mut failed = Vec::new();
        let mut found = Vec::new();
        for (pkg, tag, rel) in files {
            let (group, path) = tag.split_once(':').unwrap_or(("hlmt", tag));
            // A map a package was built into has it already.
            if doc.tags().iter().any(|t| t.group.0.as_slice() == group.as_bytes() && t.name.eq_ignore_ascii_case(path)) {
                continue;
            }
            match package_doc::loaded(&self.data_root(), pkg).map_err(|e| e.to_string()).and_then(|p| p.files.get(rel).cloned().ok_or_else(|| format!("{rel} is not in the package"))) {
                Ok(glb) => found.push((path.to_owned(), Arc::<[u8]>::from(glb))),
                Err(why) => failed.push(format!("{pkg} {tag}: {why}")),
            }
        }
        if found.is_empty() {
            return failed;
        }
        let mut lay = |more: &[(String, Arc<[u8]>)]| {
            let first = doc.brought().map_or(0, |m| m.models.len());
            let made = self.built_with(map, doc, more).map_err(|why| why.to_string())?;
            doc.lay_brought(made.map, &made.set, &made.raw, first, true)
        };
        if lay(&found).is_ok() {
            return failed;
        }
        // One that does not build keeps no other out.
        for one in &found {
            if let Err(why) = lay(std::slice::from_ref(one)) {
                failed.push(format!("hlmt:{}: {why}", one.0));
            }
        }
        failed
    }
}
