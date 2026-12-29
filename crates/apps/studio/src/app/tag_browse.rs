//! The Tags tool on other maps of the source, and what a tag's data is.
//!
//! **Browsing.** Beside the open map's document ([`App::tags`]) the Tags
//! tool can show and edit any other map of the source: a shared cache
//! (`shared`, `single_player_shared`), the main menu, another level. Its
//! tags list, read and edit as the open map's do, through the same edit
//! path (`edit_target::TagsOf`): a draft over the disc and its Saved layer
//! (what the enabled packages give the map), filed at Save as patches
//! scoped to that map in the edit target ([`App::save_browsed`]), never
//! into the map file (docs/apps/studio/editor-tags.md, "Browsing other
//! maps and where tags live"). A browse left with unsaved edits is kept
//! aside ([`App::keep_browse`]) until Save, Discard or its next browse. Picking
//! `shared` or `single_player_shared` in the Maps list browses it (they
//! are not levels, so the Scenario tool has nothing to show of them), as
//! does a map the Scenario tool can't open.
//!
//! **Where a tag lives.** Every retail tag has its metadata in the map
//! that uses it, and its raw data (pixels, geometry, samples) in that map
//! or a shared one (`shared_refs`). A tag with no data in its map (a map
//! built otherwise) is looked up by group and name in the source's shared
//! caches and marked with the one that has it ([`TagEntry::elsewhere`]).
//!
//! **Data.** A bitmap's first level decodes to RGBA for the preview
//! (`assets::decode_image`, from the map as read from its source: field
//! edits are not in it), and a sound's pitch ranges, permutations and
//! chunks list from the map's `ugh!` gestalt (`tags::sound`).
//!
//! [`TagEntry::elsewhere`]: super::tag_doc::TagEntry::elsewhere
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::Arc;

use editor_core::MapSource;
use editor_core::tag_bundle;
use game_render::native_objects_glue::host::{MapReader, NativeMap};
use map::{Map, ResourceFile, TagId};
use scenario_edit::GeometryChanges;
use serde_json::{Value, json};

use super::edit_target::TagsOf;
pub(super) use super::edited_map::open_reader;
pub use super::edited_map::{AnyMap, Patched, ReadSeek};
use super::edited_map::{Longer, Reader, edited_reader, open_edited, with_moved};
use super::mesh_model::{with_models, with_resources};
use super::model_view::Painting;
use super::side_reads::{Kind, Then, Want};
use super::tag_doc::{Access, BroughtMap, TagDoc};
use super::{App, ToolKind};

/// The shared caches, by the names their maps have on the disc.
pub const SHARED_CACHES: [(ResourceFile, &str); 3] = [
    (ResourceFile::Shared, "shared"),
    (ResourceFile::SinglePlayerShared, "single_player_shared"),
    (ResourceFile::MainMenu, "mainmenu"),
];

/// Whether `name` is a shared cache the Maps list opens in the Tags tool
/// (`shared`, `single_player_shared`): not a level.
pub fn opens_as_tags(name: &str) -> bool {
    ["shared", "single_player_shared"]
        .iter()
        .any(|s| s.eq_ignore_ascii_case(name))
}

/// A map of the source shown in the Tags tool beside the open map. Its
/// tags are edited as the open map's are: a draft over the disc and its
/// Saved layer, filed as patches in the edit target at Save
/// ([`App::save_browsed`]); its map file is never written.
pub struct Browse {
    /// Its name in the source.
    pub map: String,
    pub doc: TagDoc,
    /// What Save and the Changes account keep of its draft.
    pub(super) notes: super::edit_target::DraftNotes,
}

pub(super) fn file_reader(path: &std::path::Path) -> Result<Box<dyn ReadSeek>, String> {
    let f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Box::new(BufReader::new(f)))
}

fn region(path: PathBuf, r: Option<(u64, u64)>) -> Option<assets::Region> {
    let (base, length) = match r {
        Some(r) => r,
        None => (0, std::fs::metadata(&path).ok()?.len()),
    };
    Some(assets::Region { path, base, length })
}

/// The files map `map`'s raw pointers select: itself and the shared
/// caches the source has, as `(file, path, base, length)`.
fn raw_regions(source: &MapSource, map: &str) -> Vec<(ResourceFile, PathBuf, u64, u64)> {
    let mut out = Vec::new();
    for (file, name) in [(ResourceFile::Local, map)].into_iter().chain(SHARED_CACHES) {
        if let Ok((path, bounds)) = source.location(name)
            && let Some(reg) = region(path, bounds)
        {
            out.push((file, reg.path, reg.base, reg.length));
        }
    }
    out
}

pub(super) fn source_raw_files(source: &MapSource, map: &str) -> assets::ResourceFiles {
    let mut files = assets::ResourceFiles::new();
    for (file, path, base, length) in raw_regions(source, map) {
        let _ = files.set(file, assets::Region { path, base, length });
    }
    files
}

enum At {
    File { path: std::path::PathBuf, region: Option<(u64, u64)>, files: assets::ResourceFiles },
    Open(scenario_edit::MapSource),
}

/// The shown map as it is now, to be opened on a worker ([`App::shown_map`]).
pub(crate) struct ShownMap {
    at: At,
    patches: Vec<(u32, Vec<u8>)>,
    longer: Longer,
    /// The names the edits added, and the index of the first
    /// ([`TagDoc::strings_from`]).
    strings: (usize, Vec<String>),
    /// The models brought in, built into it.
    models: Option<Arc<BroughtMap>>,
    /// The unsaved shapes, written into it.
    shapes: Option<Arc<GeometryChanges>>,
    /// What is painted on its pictures.
    painting: Painting,
}

impl ShownMap {
    /// The map of `source`, as it is there.
    pub(crate) fn of(source: scenario_edit::MapSource) -> Self {
        Self { at: At::Open(source), patches: Vec::new(), longer: Longer::default(), strings: Default::default(), models: None, shapes: None, painting: Painting::default() }
    }

    /// The same with what is painted on its pictures, and with the pictures
    /// that are new.
    pub(crate) fn with_painting(self, painting: Painting) -> Self {
        Self { painting, ..self }
    }

    /// The same with the geometry `shapes` writes in it, which only the open
    /// level has.
    pub(crate) fn with_shapes(self, shapes: Option<Arc<GeometryChanges>>) -> Self {
        Self { shapes, ..self }
    }

    /// Whether nothing is laid over the map as it is on the disc.
    pub(crate) fn is_bare(&self) -> bool {
        self.patches.is_empty() && self.longer.is_empty() && self.models.is_none() && self.shapes.is_none() && self.painting.is_empty()
    }

    /// The map, and the files its raw pointers select.
    pub(crate) fn open(self) -> Result<(AnyMap, assets::ResourceFiles), String> {
        let (first, names) = self.strings.clone();
        let ((r, region, name), files) = self.reader()?;
        let mut map = open_reader(r, region, &name)?;
        map.add_strings(first, &names);
        Ok((map, files))
    }

    /// The same, for the game's own loader.
    pub(crate) fn open_native(self) -> Result<(NativeMap, assets::ResourceFiles), String> {
        let (first, names) = self.strings.clone();
        let ((r, region, name), files) = self.reader()?;
        let r: Box<dyn MapReader> = Box::new(r);
        let map = match region {
            None => Map::from_reader(r),
            Some((base, len)) => Map::from_region(r, base, len),
        };
        let mut map = map.map_err(|e| format!("{name}: {e}"))?;
        map.add_strings(first, &names);
        Ok((map, files))
    }

    fn reader(self) -> Result<(Reader, assets::ResourceFiles), String> {
        let models = self.models.as_ref();
        match self.at {
            At::File { path, region, files } => {
                let mut files = with_resources(files, models);
                let moved = self.painting.lay(&mut files)?;
                let reader = || with_models((file_reader(&path)?, region, path.display().to_string()), models);
                Ok((with_moved(|| edited_reader(reader, self.patches.clone()), &self.longer, &moved)?, files))
            }
            At::Open(source) => {
                let source = match &self.shapes {
                    None => source,
                    // Both would lie after the map's own data.
                    Some(shapes) if models.is_some() && !(shapes.raw_appends.is_empty() && shapes.grown.is_empty()) => {
                        return Err("a model was brought in and a shape has grown: save one of them to see both".to_owned());
                    }
                    Some(shapes) => {
                        let bytes = super::bsp_edit::geometry_map(&source, shapes)?;
                        scenario_edit::MapSource { bytes: Some(bytes.into()), ..source }
                    }
                };
                let mut files = assets::ResourceFiles::new();
                scenario_edit::scene::set_resource_files(&mut files, &source).map_err(|e| e.to_string())?;
                let mut files = with_resources(files, models);
                let moved = self.painting.lay(&mut files)?;
                let reader = || with_models(session_reader(&source)?, models);
                Ok((with_moved(|| edited_reader(reader, self.patches.clone()), &self.longer, &moved)?, files))
            }
        }
    }
}

fn session_reader(source: &scenario_edit::MapSource) -> Result<Reader, String> {
    let (reader, base, len) = source.reader_region().map_err(|e| e.to_string())?;
    Ok((Box::new(reader), Some((base, len)), "the open scenario".to_owned()))
}

impl App {
    /// The document the Tags tool shows: the browsed map's, else the open
    /// map's.
    pub fn shown_tags(&self) -> &TagDoc {
        self.tag_browse.as_ref().map_or(&self.tags, |b| &b.doc)
    }
    /// [`Self::shown_tags`], to edit: a browsed map's edits are its own
    /// draft, saved to the edit target at Save ([`Self::save_browsed`]).
    pub fn shown_tags_mut(&mut self) -> &mut TagDoc {
        match &mut self.tag_browse {
            Some(b) => &mut b.doc,
            None => &mut self.tags,
        }
    }
    /// The map browsed in the Tags tool, if one is.
    pub fn browsing(&self) -> Option<&str> {
        self.tag_browse.as_ref().map(|b| b.map.as_str())
    }
    /// The name of the map the Tags tool shows.
    pub fn shown_map_name(&self) -> Option<&str> {
        self.browsing().or_else(|| super::disc::open_map_name(self))
    }

    /// [`super::Action::BrowseTags`]: show map `name` of the source in the
    /// Tags tool, or (`None`, or the open map's name) the open map again.
    pub(crate) fn browse_tags(&mut self, name: Option<&str>) {
        self.reads.forget(Kind::Tags);
        let name = name.filter(|n| {
            !(self.session.is_open()
                && self.loaded.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(n)))
        });
        let Some(name) = name else {
            if let Some(b) = self.browsing().map(str::to_owned) {
                self.set_browse(None);
                self.info(format!("tags: back to the open scenario from {b}"));
            }
            self.sync_tags();
            return;
        };
        if self.browsing().is_some_and(|b| b.eq_ignore_ascii_case(name)) {
            return;
        }
        if self.browse_waits(name, Some(Then::Run(super::Action::BrowseTags(Some(name.to_owned()))))) {
            return;
        }
        match self.open_browse(name) {
            Ok(b) => {
                let n = b.doc.tags().len();
                self.info(format!("tags: {} ({n} tags)", b.map));
                self.set_browse(Some(b));
            }
            Err(e) => self.error(format!("tags: {name}: {e}")),
        }
    }

    pub(super) fn browse_shared_tag(&mut self, id: TagId) {
        let Some(t) = self.tags.tag(id).cloned() else {
            return;
        };
        let Some(cache) = t.elsewhere.as_deref() else {
            return;
        };
        if self.browse_waits(cache, Some(Then::Run(super::Action::BrowseSharedTag(id)))) {
            return;
        }
        let mut browse = match self.open_browse(cache) {
            Ok(b) => b,
            Err(e) => return self.error(format!("tags: {e}")),
        };
        let found = browse.doc.tags().iter()
            .find(|tag| tag.group == t.group && tag.name == t.name && tag.size > 0)
            .map(|tag| tag.id);
        let Some(id) = found else {
            self.keep_browse(browse);
            return self.error(format!("tags: {} is unavailable in {cache}", t.name));
        };
        browse.doc.selected = Some(id);
        self.set_browse(Some(browse));
        self.remember_tag(id, true);
        self.tool = super::ToolKind::Tags;
    }

    /// Whether map `name`'s tags are still to be read before
    /// [`Self::open_browse`] has them without touching the disc: a worker
    /// reads them and `then` follows (`App::read_waits`). A browse shown or
    /// kept aside needs no read.
    pub(super) fn browse_waits(&mut self, name: &str, then: Option<Then>) -> bool {
        let in_hand = self.tag_browse.iter().chain(&self.browse_kept).any(|b| b.map.eq_ignore_ascii_case(name));
        if in_hand {
            return false;
        }
        self.tags_want(name).is_some_and(|want| self.read_waits(&want, then))
    }

    fn tags_want(&self, name: &str) -> Option<Want> {
        let library = self.source.as_ref()?.path().to_path_buf();
        Some(Want::Tags { library, map: name.to_owned() })
    }

    /// Map `name` of the source as the Tags tool browses it: the browse shown
    /// or set aside with its unsaved edits when there is one ([`Self::set_browse`]),
    /// else the map read again with what the enabled local packages give
    /// it folded into its Saved layer.
    pub(super) fn open_browse(&mut self, name: &str) -> Result<Browse, String> {
        // The browse shown is that map's, edits and all.
        if self.browsing().is_some_and(|b| b.eq_ignore_ascii_case(name)) {
            return Ok(self.tag_browse.take().expect("a browse is shown"));
        }
        if let Some(i) = self.browse_kept.iter().position(|b| b.map.eq_ignore_ascii_case(name)) {
            return Ok(self.browse_kept.remove(i));
        }
        let mut doc = TagDoc::new(self.tags.registry());
        let read = self.tags_want(name).and_then(|want| self.take_tags(&want));
        if let Some(read) = read {
            doc.adopt(read?);
        } else {
            let source = self
                .source
                .as_ref()
                .ok_or("open a disc, map or folder first")?;
            let mut m = source.open_map(name).map_err(|e| format!("{e:#}"))?;
            doc.load(&mut m).map_err(|e| e.to_string())?;
            resolve_elsewhere(source, &mut doc, name);
        }
        for why in self.fold_saved(&mut doc, name) {
            self.notice(format!("not in Saved: {why}"));
        }
        Ok(Browse {
            map: name.to_owned(),
            doc,
            notes: Default::default(),
        })
    }

    /// Show `next` in the Tags tool, or the open map's tags (`None`). The
    /// browse it replaces is kept aside while it holds unsaved edits
    /// ([`Self::keep_browse`]).
    pub(crate) fn set_browse(&mut self, next: Option<Browse>) {
        if let Some(old) = self.tag_browse.take() {
            self.keep_browse(old);
        }
        self.tag_browse = next;
    }

    /// Keep browse `b` aside, whole, while it holds unsaved edits: the next
    /// browse of its map shows it again ([`Self::open_browse`]), Save files
    /// it ([`Self::save_browsed`]) and the unsaved-edits list asks about it.
    /// One without edits goes.
    pub(super) fn keep_browse(&mut self, b: Browse) {
        if b.doc.has_edits() {
            self.browse_kept.retain(|k| !k.map.eq_ignore_ascii_case(&b.map));
            self.browse_kept.push(b);
        }
    }

    /// The browsed maps whose tags hold unsaved edits: the one shown and
    /// those kept aside.
    pub fn browse_unsaved(&self) -> Vec<&str> {
        self.tag_browse
            .iter()
            .chain(&self.browse_kept)
            .filter(|b| b.doc.has_edits())
            .map(|b| b.map.as_str())
            .collect()
    }

    /// Save every browsed map's draft, the one shown and those kept aside,
    /// to the edit target (`App::save_tags`, scoped to each map): the
    /// overlay of patches over the map, never the map file. Answers what
    /// was saved, in words, or what was not.
    pub(crate) fn save_browsed(&mut self) -> Result<String, String> {
        if !self.edits.uses_target() {
            return Err("the browsed maps' tag changes (edits do not go to a package here)".into());
        }
        let pkg = self.patch_package(None);
        let mut said = (Vec::new(), Vec::new());
        let shown = self.tag_browse.take();
        for b in std::mem::take(&mut self.browse_kept) {
            let b = self.save_one_browse(b, &pkg, &mut said);
            self.keep_browse(b);
        }
        self.tag_browse = shown.map(|b| self.save_one_browse(b, &pkg, &mut said));
        let (saved, missed) = said;
        if !missed.is_empty() {
            let wrote = if saved.is_empty() { String::new() } else { format!("saved {} in {pkg}. ", saved.join(" and ")) };
            return Err(format!("{wrote}Not saved: {}", missed.join("; ")));
        }
        Ok(format!("saved {} in {pkg}", saved.join(" and ")))
    }

    /// [`Self::save_browsed`] of browse `b`, shown while it saves; answers
    /// it back. `said` gathers what was saved and what was not.
    fn save_one_browse(&mut self, b: Browse, pkg: &str, said: &mut (Vec<String>, Vec<String>)) -> Browse {
        if !b.doc.has_edits() {
            return b;
        }
        let map = b.map.clone();
        self.tag_browse = Some(b);
        match self.save_tags(TagsOf::Browsed, pkg, None, None) {
            Ok(r) => {
                if r.applied > 0 {
                    said.0.push(format!("{} of {map}", super::edit_target::tag_edits(r.applied)));
                }
                said.1.extend(r.skipped.iter().map(|s| format!("{s} (in {pkg})")));
                said.1.extend(r.failed.iter().cloned());
                said.1.extend(r.needs_export.iter().map(|why| format!("{map}: a tag change no edit line can say ({why})")));
            }
            Err(e) => said.1.push(format!("{map}'s tag edits ({e})")),
        }
        self.tag_browse.take().expect("the browse saved")
    }

    /// Drop every browsed map's unsaved edits: those kept aside go, and the
    /// one shown is read again (its disc and Saved layer).
    pub(crate) fn discard_browsed(&mut self) {
        self.browse_kept.clear();
        let Some(b) = self.tag_browse.take_if(|b| b.doc.has_edits()) else {
            return;
        };
        self.show_fresh(&b.map, b.doc.selected);
    }

    /// Show map `map` again as its files and its Saved layer have it, with
    /// tag `selected`.
    pub(super) fn show_fresh(&mut self, map: &str, selected: Option<TagId>) {
        if self.browse_waits(map, Some(Then::Fresh { map: map.to_owned(), selected })) {
            return;
        }
        match self.open_browse(map) {
            Ok(mut fresh) => {
                fresh.doc.selected = selected;
                self.set_browse(Some(fresh));
            }
            Err(e) => self.error(format!("tags: {map}: {e}")),
        }
    }

    /// Show map `name` in the Tags tool and turn to it: a level that did
    /// not open, or (`shared`) a shared cache, which is none.
    pub(super) fn show_browse(&mut self, name: &str, shared: bool) {
        if self.browse_waits(name, Some(Then::Browse { map: name.to_owned(), shared })) {
            return;
        }
        self.browse_tags(Some(name));
        if self.browsing().is_none() {
            return;
        }
        self.tool = ToolKind::Tags;
        if shared {
            self.info(format!(
                "{name} is a shared cache, not a level: its tags are in the Tags tool"
            ));
        }
    }

    /// Mark the open map's tags that have no data in it with the shared
    /// cache that has them.
    pub(super) fn mark_elsewhere(&mut self) {
        let (Some(source), Some(own)) = (self.source.as_ref(), self.loaded.clone()) else {
            return;
        };
        resolve_elsewhere(source, &mut self.tags, &own);
    }

    /// When `name` opens in the Tags tool rather than the Scenario tool
    /// (a shared cache): browse it and show the Tags tool.
    pub(super) fn select_shared_cache(&mut self, name: &str) -> bool {
        if !opens_as_tags(name) || self.is_mappack_map(name) || self.source.is_none() {
            return false;
        }
        self.show_browse(name, true);
        true
    }

    /// The map the Tags tool shows, opened from its source (field edits
    /// are not in it).
    pub fn open_shown_map(&self) -> Result<AnyMap, String> {
        let (r, region, name) = self.drawn_reader()?;
        open_reader(r, region, &name)
    }

    /// The map the Tags tool shows with its document's metadata edits laid
    /// over its bytes ([`TagDoc::patches`], placed by the map's own
    /// address space): what a reader of the map sees once the edits save.
    /// What outgrew its room lies after everything else, as the save has it.
    /// The Shader tab's read and preview
    /// read through it (docs/apps/studio/rich-editors.md, "Shaders").
    pub fn open_shown_map_edited(&self) -> Result<AnyMap, String> {
        let mut map = open_edited(|| self.drawn_reader(), self.shown_tags().patches(), &Longer::of(self.shown_tags()))?;
        let (first, names) = self.shown_tags().strings_from();
        map.add_strings(first, &names);
        Ok(map)
    }

    /// [`Self::shown_reader`] with the models brought in built into the map
    /// (`app::mesh_model`).
    fn drawn_reader(&self) -> Result<Reader, String> {
        with_models(self.shown_reader()?, self.shown_tags().brought())
    }

    /// The reader of map `map`, the open one or one of the source, as
    /// [`Self::shown_reader`] has the shown one.
    pub(super) fn reader_of(&self, map: &str) -> Result<Reader, String> {
        if self.session.map_name().is_some_and(|m| m.eq_ignore_ascii_case(map)) {
            return session_reader(self.session.source().ok_or("no level is open")?);
        }
        let src = self.source.as_ref().ok_or("open a disc, map or folder first")?;
        let (path, r) = src.location(map).map_err(|e| format!("{e:#}"))?;
        Ok((file_reader(&path)?, r, path.display().to_string()))
    }

    /// The shown map for a worker, which opens it: with its document's edits
    /// laid over it as [`Self::open_shown_map_edited`] has them.
    pub(crate) fn shown_map(&self) -> Result<ShownMap, String> {
        let doc = self.shown_tags();
        Ok(ShownMap { patches: doc.patches(), longer: Longer::of(doc), strings: doc.strings_from(), models: doc.brought().cloned(), ..self.shown_disc_map()? })
    }

    /// The map [`Self::open_shown_map`] opens, for a worker to open.
    pub(crate) fn unedited_map(&self) -> Result<ShownMap, String> {
        Ok(ShownMap { models: self.shown_tags().brought().cloned(), ..self.shown_disc_map()? })
    }

    /// The shown map for a worker to read directly from the source.
    pub(crate) fn shown_disc_map(&self) -> Result<ShownMap, String> {
        let Some(b) = &self.tag_browse else { return self.level_map() };
        let src = self.source.as_ref().ok_or("open a disc, map or folder first")?;
        let (path, region) = src.location(&b.map).map_err(|e| format!("{e:#}"))?;
        let at = At::File { path, region, files: source_raw_files(src, &b.map) };
        Ok(ShownMap { at, patches: Vec::new(), longer: Longer::default(), strings: Default::default(), models: None, shapes: None, painting: Painting::default() })
    }

    /// The map of the open level for a worker, as it is on the disc.
    pub(crate) fn level_map(&self) -> Result<ShownMap, String> {
        let source = self.session.source().ok_or("no level is open")?.clone();
        Ok(ShownMap::of(source))
    }

    /// The shown map's reader, its region in that reader (none for the
    /// whole of it) and a name for its errors.
    pub(super) fn shown_reader(&self) -> Result<Reader, String> {
        if let Some(b) = &self.tag_browse {
            let src = self
                .source
                .as_ref()
                .ok_or("open a disc, map or folder first")?;
            let (path, r) = src.location(&b.map).map_err(|e| format!("{e:#}"))?;
            return Ok((file_reader(&path)?, r, path.display().to_string()));
        }
        session_reader(self.session.source().ok_or("no level is open")?)
    }

    /// The files the shown map's raw pointers select: the map itself and
    /// the shared caches the source has (a Map Pack map's are the Halo 2
    /// source's).
    pub fn shown_raw_files(&self) -> Result<assets::ResourceFiles, String> {
        if let Some(b) = &self.tag_browse {
            let src = self
                .source
                .as_ref()
                .ok_or("open a disc, map or folder first")?;
            return Ok(with_resources(source_raw_files(src, &b.map), b.doc.brought()));
        }
        let source = self.session.source().ok_or("no level is open")?;
        let mut files = assets::ResourceFiles::new();
        scenario_edit::scene::set_resource_files(&mut files, source).map_err(|e| e.to_string())?;
        Ok(with_resources(files, self.tags.brought()))
    }

    /// The files map `map` of the source's raw pointers select, as
    /// [`Self::shown_raw_files`] has them for the shown map.
    pub(crate) fn source_map_raw_files(&self, map: &str) -> Result<assets::ResourceFiles, String> {
        let src = self.source.as_ref().ok_or("open a disc, map or folder first")?;
        Ok(source_raw_files(src, map))
    }

    /// Map `map` of the source opened for the game's loader (read on a
    /// worker thread), as the Tags tool's browse opens the shown map.
    pub(crate) fn source_native_map(&self, map: &str) -> Result<NativeMap, String> {
        let src = self.source.as_ref().ok_or("open a disc, map or folder first")?;
        let (path, region) = src.location(map).map_err(|e| format!("{e:#}"))?;
        let file = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let reader: Box<dyn MapReader> = Box::new(std::io::BufReader::new(file));
        match region {
            None => ::map::Map::from_reader(reader),
            Some((base, len)) => ::map::Map::from_region(reader, base, len),
        }
        .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Resolve a visual preview from the shown map, or from a source map
    /// holding that tag. Hovering through Content never changes editor state.
    pub(crate) fn tag_preview_source(
        &mut self,
        key: &tags::repo::TagKey,
    ) -> Result<(AnyMap, assets::ResourceFiles, TagId), String> {
        let tag = ::workspace::edits::key_text(key);
        if let Some(id) = super::tag_api::find_tag(self.shown_tags(), &tag)
            && self.shown_tags().tag(id).is_some_and(|entry| !matches!(entry.access, Access::None(_)))
        {
            return Ok((self.open_shown_map_edited()?, self.shown_raw_files()?, id));
        }
        let maps = self
            .index()
            .ok()
            .and_then(|ix| ix.reach(&super::graph::Address::tag(key)))
            .unwrap_or_default();
        let source = self.source.as_ref().ok_or("Open a map source to preview this tag")?;
        let (map, files, id) = Locator::new(source, &maps).open(key)?;
        Ok((map, files, id))
    }

    /// The Wave tab can read `key` without an open map. Use the maps the
    /// Index lists for the tag. If it lists none, try every source map,
    /// starting with the shared caches and the main menu.
    pub(crate) fn tag_locator_anywhere(&mut self, key: &tags::repo::TagKey) -> Result<Locator, String> {
        let mut maps = self
            .index()
            .ok()
            .and_then(|ix| ix.reach(&super::graph::Address::tag(key)))
            .unwrap_or_default();
        let source = self
            .source
            .as_ref()
            .ok_or("No disc is open: open the Halo 2 disc or its maps folder to read this tag")?;
        if maps.is_empty() {
            let names = source.map_names();
            let shared = SHARED_CACHES
                .iter()
                .filter_map(|(_, cache)| names.iter().find(|n| n.eq_ignore_ascii_case(cache)));
            for name in shared.chain(names.iter()) {
                if !maps.iter().any(|m| m.eq_ignore_ascii_case(name)) {
                    maps.push(name.clone());
                }
            }
        }
        Ok(Locator::new(source, &maps))
    }
}

/// One map of a source: its file and region, and the files its raw
/// pointers select.
pub(crate) struct Home {
    name: String,
    path: PathBuf,
    bounds: Option<(u64, u64)>,
    raw: Vec<(ResourceFile, PathBuf, u64, u64)>,
}

/// The maps that may hold a tag, resolved to files: `Send`, so a worker
/// can open them.
pub(crate) struct Locator {
    homes: Vec<Home>,
}

impl Locator {
    pub(crate) fn new(source: &MapSource, maps: &[String]) -> Self {
        let homes = maps
            .iter()
            .filter_map(|name| {
                let (path, bounds) = source.location(name).ok()?;
                let raw = raw_regions(source, name);
                Some(Home { name: name.clone(), path, bounds, raw })
            })
            .collect();
        Self { homes }
    }

    /// The first map that holds tag `key`, opened, with the files its raw
    /// pointers select and the tag's id.
    pub(crate) fn open(&self, key: &tags::repo::TagKey) -> Result<(AnyMap, assets::ResourceFiles, TagId), String> {
        self.open_named(key).map(|(_, map, files, id)| (map, files, id))
    }

    /// The maps it knows, in order.
    pub(crate) fn names(&self) -> Vec<String> {
        self.homes.iter().map(|h| h.name.clone()).collect()
    }

    /// Map `name` opened, with the files its raw pointers select.
    pub(crate) fn open_map(&self, name: &str) -> Result<(AnyMap, assets::ResourceFiles), String> {
        let home = self
            .homes
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("{name} is not a map of the source"))?;
        let map = open_reader(file_reader(&home.path)?, home.bounds, &home.name)?;
        Ok((map, self.raw_files(name)?))
    }

    /// The files map `name`'s raw pointers select, for a reader that needs
    /// a second set of them.
    pub(crate) fn raw_files(&self, name: &str) -> Result<assets::ResourceFiles, String> {
        let home = self
            .homes
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("{name} is not a map of the source"))?;
        let mut files = assets::ResourceFiles::new();
        for (file, path, base, length) in &home.raw {
            let _ = files.set(*file, assets::Region { path: path.clone(), base: *base, length: *length });
        }
        Ok(files)
    }

    /// [`Self::open`] with the name of the map that held the tag.
    pub(crate) fn open_named(
        &self,
        key: &tags::repo::TagKey,
    ) -> Result<(String, AnyMap, assets::ResourceFiles, TagId), String> {
        for home in &self.homes {
            let Ok(map) = file_reader(&home.path).and_then(|reader| open_reader(reader, home.bounds, &home.name)) else {
                continue;
            };
            let found = map
                .tags()
                .iter()
                .find(|entry| {
                    entry.group == key.group
                        && entry.name.as_ref().is_some_and(|name| name.eq_ignore_ascii_case(&key.path))
                })
                .map(|entry| entry.id);
            if let Some(id) = found {
                let mut files = assets::ResourceFiles::new();
                for (file, path, base, length) in &home.raw {
                    let _ = files.set(*file, assets::Region { path: path.clone(), base: *base, length: *length });
                }
                return Ok((home.name.clone(), map, files, id));
            }
        }
        Err("No available source map holds this tag".into())
    }
}

impl App {
    /// What tag `id` of the shown map's resources are: for a bitmap its
    /// images, for a sound its pitch ranges, permutations and chunks
    /// (through the map's `ugh!`); `null` for other groups.
    pub fn tag_media(&self, id: TagId) -> Result<Value, String> {
        let doc = self.shown_tags();
        let t = doc.tag(id).ok_or("no such tag")?;
        match &t.group.0 {
            b"bitm" => {
                let mut map = self.open_shown_map()?;
                let decoded = tags::DecodedTag::read(&mut map, id).map_err(|e| e.to_string())?;
                let tags::TagData::Bitmap(b) = decoded.data else {
                    return Err("not a bitmap".into());
                };
                Ok(json!({
                    "bitmap": b.images.iter().map(|i| json!({
                        "width": i.dimensions[0],
                        "height": i.dimensions[1],
                        "depth": i.dimensions[2],
                        "format": format!("{:?}", i.format),
                        "mips": i.mip_count,
                        "lods": i.lods.iter().flatten().count(),
                    })).collect::<Vec<_>>()
                }))
            }
            b"snd!" => {
                let mut map = self.open_shown_map()?;
                let header =
                    tags::sound::read_header(&mut map, id).map_err(|e| e.to_string())?;
                let gestalt = tags::sound::Gestalt::read(&mut map).map_err(|e| e.to_string())?;
                let sound = gestalt.resolve(&header).map_err(|e| e.to_string())?;
                let ranges: Vec<Value> = sound
                    .ranges
                    .iter()
                    .map(|r| {
                        let perms: Vec<Value> = r
                            .permutations
                            .iter()
                            .map(|p| {
                                let chunks: Vec<Value> = gestalt
                                    .chunks_of(p)
                                    .iter()
                                    .map(|c| {
                                        json!({
                                            "file": tag_bundle::file_name(c.pointer.file),
                                            "offset": c.pointer.offset,
                                            "size": c.size,
                                        })
                                    })
                                    .collect();
                                json!({ "encoded_size": p.encoded_size, "chunks": chunks })
                            })
                            .collect();
                        json!({ "permutations": perms })
                    })
                    .collect();
                Ok(json!({
                    "sound": {
                        "sample_rate": header.sample_rate.hz(),
                        "encoding": format!("{:?}", header.encoding),
                        "compression": format!("{:?}", header.compression),
                        "pitch_ranges": ranges,
                    }
                }))
            }
            _ => Ok(Value::Null),
        }
    }
}

/// Mark `doc`'s tags that have no data in it (map `own`) with the shared
/// cache of `source` that has a tag of the same group and name with data.
/// Nothing is opened when every tag has its data.
pub fn resolve_elsewhere(source: &MapSource, doc: &mut TagDoc, own: &str) {
    resolve_elsewhere_with(doc, own, |cache| source.open_map(cache).ok());
}

/// Where `source`'s shared caches are, found on the UI thread (no file is
/// opened), so a level's open can resolve [`resolve_elsewhere`] on its
/// worker (`app::loading`). A cache the source has no file for is left out,
/// as [`MapSource::open_map`] would fail it.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedCacheFiles(Vec<(&'static str, PathBuf, Option<(u64, u64)>)>);

impl SharedCacheFiles {
    pub fn of(source: &MapSource) -> Self {
        let found = SHARED_CACHES
            .iter()
            .filter_map(|(_, cache)| {
                let (path, region) = source.location(cache).ok()?;
                Some((*cache, path, region))
            })
            .collect();
        Self(found)
    }

    /// [`resolve_elsewhere`] over these files.
    pub fn resolve(&self, doc: &mut TagDoc, own: &str) {
        resolve_elsewhere_with(doc, own, |cache| self.open(cache));
    }

    /// The cache `name` as [`MapSource::open_map`] opens it.
    pub(super) fn open(&self, name: &str) -> Option<Map<BufReader<File>>> {
        let (_, path, region) = self.0.iter().find(|(cache, ..)| *cache == name)?;
        let (base, len) = match *region {
            Some(region) => region,
            None => (0, std::fs::metadata(path).ok()?.len()),
        };
        Map::from_region(BufReader::new(File::open(path).ok()?), base, len).ok()
    }
}

/// [`resolve_elsewhere`] with each shared cache opened by `open`.
fn resolve_elsewhere_with(
    doc: &mut TagDoc,
    own: &str,
    mut open: impl FnMut(&str) -> Option<Map<BufReader<File>>>,
) {
    let lacking: Vec<(TagId, map::FourCC, String)> = doc
        .tags()
        .iter()
        .filter(|t| matches!(t.access, Access::None(why) if why == super::tag_doc::NO_DATA))
        .map(|t| (t.id, t.group, t.name.clone()))
        .collect();
    if lacking.is_empty() {
        return;
    }
    for (_, cache) in SHARED_CACHES {
        if cache.eq_ignore_ascii_case(own) {
            continue;
        }
        let Some(m) = open(cache) else {
            continue;
        };
        let have: std::collections::HashSet<(map::FourCC, &str)> = m
            .tags()
            .iter()
            .filter(|t| t.location.is_some_and(|l| l.size > 0))
            .filter_map(|t| Some((t.group, t.name.as_deref()?)))
            .collect();
        for (id, group, name) in &lacking {
            if have.contains(&(*group, name.as_str()))
                && doc.tag(*id).is_some_and(|t| t.elsewhere.is_none())
            {
                doc.set_elsewhere(*id, cache);
            }
        }
    }
}

#[cfg(test)]
mod patched_tests {
    use super::Patched;
    use std::io::{Cursor, Read, Seek, SeekFrom};

    /// Reads across, inside and beside the runs see the runs' bytes where
    /// they cover and the reader's elsewhere, through seeks of each kind.
    #[test]
    fn runs_lay_over_the_readers_bytes() {
        let base: Vec<u8> = (0..32).collect();
        let runs = vec![(10, vec![0xaa, 0xbb]), (4, vec![0xcc; 3])];
        let mut p = Patched::new(Cursor::new(base), runs);
        let mut all = Vec::new();
        p.read_to_end(&mut all).unwrap();
        let mut want: Vec<u8> = (0..32).collect();
        want[4..7].fill(0xcc);
        want[10..12].copy_from_slice(&[0xaa, 0xbb]);
        assert_eq!(all, want);
        let mut two = [0u8; 2];
        p.seek(SeekFrom::Start(5)).unwrap();
        p.read_exact(&mut two).unwrap();
        assert_eq!(two, [0xcc, 0xcc]);
        p.seek(SeekFrom::Current(4)).unwrap();
        p.read_exact(&mut two).unwrap();
        assert_eq!(two, [0xbb, 12]);
        assert_eq!(p.seek(SeekFrom::End(-1)).unwrap(), 31);
        p.read_exact(&mut two[..1]).unwrap();
        assert_eq!(two[0], 31);
        assert!(p.seek(SeekFrom::Current(-100)).is_err());
    }
}
