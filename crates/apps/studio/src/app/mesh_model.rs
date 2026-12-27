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
use std::io::{self, Read, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use ::content::patch::{self, Overlay};
use ::structure_import::model::{self as file, Plan, Take};
use ::workspace::base::{Base, Shared};
use ::workspace::brought::{self as onto, Mesh};
use map::TagId;
use scenario_edit::TagMove;
use scenario_edit::save::move_tag;
use serde_json::json;

use super::edited_map::{ReadSeek, Reader, open_reader};
use super::model_view::set;
use super::package_doc;
use super::tag_doc::{Brought, BroughtMap, TagDoc};
use super::{App, tag_api};

/// The files a model is brought in from.
pub(crate) const ENDINGS: &[&str] = &structure_import::EXTENSIONS;

/// A map's bytes in the file or disc image that holds it.
struct MapBytes {
    from: Box<dyn ReadSeek>,
    base: u64,
    len: u64,
    /// Where `from` is, when known: a read that starts there does not seek
    /// it, which would drop its buffer.
    at: Option<u64>,
}

impl MapBytes {
    fn new(mut from: Box<dyn ReadSeek>, region: Option<(u64, u64)>) -> Result<Self, String> {
        let (base, len) = match region {
            Some(region) => region,
            None => (0, from.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?),
        };
        Ok(Self { from, base, len, at: None })
    }
}

impl patch::Source for MapBytes {
    fn size(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let want = self.len.saturating_sub(offset).min(buf.len() as u64) as usize;
        if want == 0 {
            return Ok(0);
        }
        let at = self.base + offset;
        if self.at != Some(at) {
            self.from.seek(SeekFrom::Start(at))?;
        }
        self.at = None;
        let n = self.from.read(&mut buf[..want])?;
        self.at = Some(at + n as u64);
        Ok(n)
    }
}

/// A map's bytes with the models brought in built into them.
struct Built {
    overlay: Arc<Overlay>,
    map: MapBytes,
}

impl patch::Source for Built {
    fn size(&self) -> u64 {
        self.overlay.len()
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.overlay.read_at(&mut self.map, offset, buf)
    }
}

/// `reader` of a map, with the models brought into `doc` built into it.
pub(super) fn with_models(reader: Reader, map: Option<&Arc<BroughtMap>>) -> Result<Reader, String> {
    let Some(map) = map else { return Ok(reader) };
    let (from, region, name) = reader;
    let source = Built { overlay: map.overlay.clone(), map: MapBytes::new(from, region)? };
    Ok((Box::new(patch::Reader::new(source)), None, name))
}

/// The map `reader` opens with `moved` in it: tags written whole after
/// everything else, where a save writes them ([`move_tag`]). They name raw
/// data that is there already.
pub(super) fn with_moved(reader: impl Fn() -> Result<Reader, String>, moved: &[TagMove]) -> Result<Reader, String> {
    if moved.is_empty() {
        return reader();
    }
    let (from, region, name) = reader()?;
    let mut map = open_reader(from, region, &name)?;
    let mut editor = map.edit();
    for tag in moved {
        move_tag(&mut editor, tag).map_err(|e| format!("{name}: {e}"))?;
    }
    let runs = editor.over_source().map_err(|e| format!("{name}: {e}"))?;
    let (from, region, name) = reader()?;
    let map = MapBytes::new(from, region)?;
    let mut overlay = Overlay::new(map.len);
    for (at, bytes) in runs {
        overlay.write_owned(at, bytes);
    }
    Ok((Box::new(patch::Reader::new(Built { overlay: Arc::new(overlay), map })), None, name))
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

impl App {
    /// `f` on the file of the map `map`, without what is edited in it.
    fn on_map<T>(&self, map: &str, f: impl FnOnce(Base<'_>) -> Result<T, String>) -> Result<T, String> {
        let (from, region, _) = self.reader_of(map)?;
        let mut bytes = MapBytes::new(from, region)?;
        f(Base::Shared(&Shared::new(&mut bytes)))
    }

    pub(super) fn reading(&self, from: &str, glb: Vec<u8>) -> Result<Reading, String> {
        let source = file::read(&glb).map_err(|e| e.to_string())?;
        let map = self.session.map_name().ok_or("open a map first")?;
        // The name says nothing of the size or the notes: it is given its
        // own when it is taken.
        let plan = self.on_map(map, |base| onto::plan(base, Mesh { path: from, glb: &glb }));
        let too_big = glb.len() as u64 > ::workspace::MAX_FILE_BYTES;
        let plan = if too_big { Err(format!("It is {} MB, and a package holds files of up to {} MB", glb.len() >> 20, ::workspace::MAX_FILE_BYTES >> 20)) } else { plan };
        Ok(Reading { from: from.to_owned(), glb: glb.into(), take: source.take, bones: source.skin.bones.len(), plan: plan.map(Arc::new) })
    }

    /// The mesh file at `path` and the model it would be, taken as `take`
    /// says. An error is a file that does not read.
    pub(crate) fn read_model_file(&self, path: &Path, take: &Take) -> Result<Reading, String> {
        let name = path.file_name().map_or_else(|| "model".into(), |n| n.to_string_lossy().into_owned());
        self.reading(&name, file::keep(path, take).map_err(|e| e.to_string())?)
    }

    /// `reading` taken another way.
    pub(crate) fn retake_mesh(&self, reading: &Reading, take: &Take) -> Result<Reading, String> {
        self.reading(&reading.from, file::taken_as(&reading.glb, take).map_err(|e| e.to_string())?)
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
        let map = self.session.map_name().ok_or("open a map first")?.to_owned();
        let (made, set_of, raw) = self.built_with(&map, &self.tags, &[(path.clone(), reading.glb.clone())])?;
        let first = made.models.len() - 1;
        let model = made.models[first].model().ok_or("it has no model")?;
        let (lo, hi) = reading.plan.as_ref().map_err(Clone::clone)?.model.bounds();
        let middle: [f32; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
        let radius = (0..3).map(|k| ((hi[k] - lo[k]) / 2.0).powi(2)).sum::<f32>().sqrt();
        let label = format!("bring in {}", reading.from);
        self.tag_step(label, |app| {
            app.tags.lay_brought(made, &set_of, &raw, first, false)?;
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
    fn built_with(&self, map: &str, doc: &TagDoc, more: &[(String, Arc<[u8]>)]) -> Result<(BroughtMap, map::build::TagSet, Vec<u32>), String> {
        let have = doc.brought().map(|m| m.models.as_slice()).unwrap_or_default();
        let there = |m: &Brought| m.model().is_some_and(|id| doc.tag(id).is_some());
        // One that was undone leaves its path and keeps its place, so that
        // the ids after it stay.
        let paths = have.iter().enumerate().map(|(n, m)| if there(m) { m.path.clone() } else { format!("undone\\{n}") });
        let all: Vec<(String, Arc<[u8]>)> = paths.zip(have.iter().map(|m| m.glb.clone())).chain(more.iter().cloned()).collect();
        let meshes: Vec<Mesh<'_>> = all.iter().map(|(path, glb)| Mesh { path, glb }).collect();
        let built = self.on_map(map, |base| onto::build(base, &meshes))?;
        let models: Vec<Brought> = all.into_iter().zip(built.models).map(|((path, glb), tags)| Brought { path, glb, tags }).collect();
        if have.iter().zip(&models).any(|(was, now)| was.model() != now.model()) {
            return Err("the models brought in before would have other ids".into());
        }
        Ok((BroughtMap { models, overlay: Arc::new(built.overlay) }, built.set, built.raw))
    }

    /// Put the models packages make of files for `map` in `doc`, which is
    /// being opened: each `(package, tag, file)`. Answers what did not open.
    pub(super) fn open_brought(&self, doc: &mut TagDoc, map: &str, files: &[(String, String, String)]) -> Vec<String> {
        let mut failed = Vec::new();
        let mut found = Vec::new();
        for (pkg, tag, rel) in files {
            let path = tag.split_once(':').map_or(tag.as_str(), |(_, path)| path);
            // A map a package was built into has it already.
            if doc.tags().iter().any(|t| t.group.0 == *b"hlmt" && t.name.eq_ignore_ascii_case(path)) {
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
            let (made, set, raw) = self.built_with(map, doc, more)?;
            doc.lay_brought(made, &set, &raw, first, true)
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
