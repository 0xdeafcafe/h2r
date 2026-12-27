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
use std::io::{BufReader, Read, Seek};
use std::path::PathBuf;
use std::sync::Arc;

use editor_core::MapSource;
use editor_core::tag_bundle;
use game_render::native_objects_glue::host::{MapReader, NativeMap};
use map::{Map, ResourceFile, TagId};
use serde_json::{Value, json};

use super::map_pack::Picture;
use super::edit_target::TagsOf;
use super::side_reads::{Kind, Then, Want};
use super::tag_doc::{Access, TagDoc};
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
    /// The bitmap preview: the tag it is of and the picture, or why there
    /// is none.
    pub preview: Option<(TagId, Result<Arc<Picture>, String>)>,
}

/// A map reader of any kind. A worker can have it.
pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}
/// A map opened through [`ReadSeek`].
pub type AnyMap = Map<Box<dyn ReadSeek>>;

pub(super) fn file_reader(path: &std::path::Path) -> Result<Box<dyn ReadSeek>, String> {
    let f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Box::new(BufReader::new(f)))
}

pub(super) fn open_reader(
    r: Box<dyn ReadSeek>,
    region: Option<(u64, u64)>,
    name: &str,
) -> Result<AnyMap, String> {
    match region {
        None => Map::from_reader(r),
        Some((base, len)) => Map::from_region(r, base, len),
    }
    .map_err(|e| format!("{name}: {e}"))
}

/// A reader with byte runs laid over it, `(offset in the reader, bytes)`:
/// a read returns the runs' bytes where they cover it and the reader's
/// elsewhere.
pub struct Patched<R> {
    inner: R,
    /// Where the next read starts.
    at: u64,
    /// Where `inner` is, when known: a read that starts there does not
    /// seek it (a buffered reader's seek drops its buffer).
    inner_at: Option<u64>,
    runs: Vec<(u64, Vec<u8>)>,
}

impl<R> Patched<R> {
    pub fn new(inner: R, mut runs: Vec<(u64, Vec<u8>)>) -> Self {
        runs.sort_by_key(|r| r.0);
        Self {
            inner,
            at: 0,
            inner_at: None,
            runs,
        }
    }
}

impl<R: Read + Seek> Read for Patched<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.inner_at != Some(self.at) {
            self.inner.seek(std::io::SeekFrom::Start(self.at))?;
        }
        let n = self.inner.read(buf)?;
        let (lo, hi) = (self.at, self.at + n as u64);
        for (start, bytes) in &self.runs {
            let end = start + bytes.len() as u64;
            if *start >= hi {
                break;
            }
            if end <= lo {
                continue;
            }
            let (from, to) = (lo.max(*start), hi.min(end));
            buf[(from - lo) as usize..(to - lo) as usize]
                .copy_from_slice(&bytes[(from - start) as usize..(to - start) as usize]);
        }
        self.at = hi;
        self.inner_at = Some(hi);
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for Patched<R> {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            std::io::SeekFrom::Start(n) => Some(n),
            std::io::SeekFrom::Current(d) => self.at.checked_add_signed(d),
            std::io::SeekFrom::End(d) => {
                let end = self.inner.seek(std::io::SeekFrom::End(0))?;
                self.inner_at = Some(end);
                end.checked_add_signed(d)
            }
        };
        self.at = at.ok_or_else(|| std::io::Error::other("seek before the start"))?;
        Ok(self.at)
    }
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

/// What opens a map: its reader, its region in it, a name for its errors.
type Reader = (Box<dyn ReadSeek>, Option<(u64, u64)>, String);

/// The map `reader` opens with `patches` laid over it, by address.
fn open_edited(reader: impl Fn() -> Result<Reader, String>, patches: Vec<(u32, Vec<u8>)>) -> Result<AnyMap, String> {
    let (r, region, name) = edited_reader(reader, patches)?;
    open_reader(r, region, &name)
}

/// The reader [`open_edited`] opens the map from.
fn edited_reader(reader: impl Fn() -> Result<Reader, String>, patches: Vec<(u32, Vec<u8>)>) -> Result<Reader, String> {
    let (r, region, name) = reader()?;
    if patches.is_empty() {
        return Ok((r, region, name));
    }
    let plain = open_reader(r, region, &name)?;
    let base = region.map_or(0, |(at, _)| at);
    let mut runs = Vec::with_capacity(patches.len());
    for (address, bytes) in patches {
        let len = u32::try_from(bytes.len()).map_err(|_| "an edit too long to place")?;
        let at = plain
            .file_offset(address, len)
            .map_err(|e| format!("the edit at {address:#010x}: {e}"))?;
        runs.push((base + at, bytes));
    }
    let (r, region, name) = reader()?;
    Ok((Box::new(Patched::new(r, runs)), region, name))
}

enum At {
    File { path: std::path::PathBuf, region: Option<(u64, u64)>, files: assets::ResourceFiles },
    Open(scenario_edit::MapSource),
}

/// The shown map as it is now, to be opened on a worker ([`App::shown_map`]).
pub(crate) struct ShownMap {
    at: At,
    patches: Vec<(u32, Vec<u8>)>,
}

impl ShownMap {
    /// The map, and the files its raw pointers select.
    pub(crate) fn open(self) -> Result<(AnyMap, assets::ResourceFiles), String> {
        let ((r, region, name), files) = self.reader()?;
        Ok((open_reader(r, region, &name)?, files))
    }

    /// The same, for the game's own loader.
    pub(crate) fn open_native(self) -> Result<(NativeMap, assets::ResourceFiles), String> {
        let ((r, region, name), files) = self.reader()?;
        let r: Box<dyn MapReader> = Box::new(r);
        let map = match region {
            None => Map::from_reader(r),
            Some((base, len)) => Map::from_region(r, base, len),
        };
        Ok((map.map_err(|e| format!("{name}: {e}"))?, files))
    }

    fn reader(self) -> Result<(Reader, assets::ResourceFiles), String> {
        match self.at {
            At::File { path, region, files } => {
                let reader = || Ok((file_reader(&path)?, region, path.display().to_string()));
                Ok((edited_reader(reader, self.patches)?, files))
            }
            At::Open(source) => {
                let reader = edited_reader(|| session_reader(&source), self.patches)?;
                let mut files = assets::ResourceFiles::new();
                scenario_edit::scene::set_resource_files(&mut files, &source).map_err(|e| e.to_string())?;
                Ok((reader, files))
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
            preview: None,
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
        let (r, region, name) = self.shown_reader()?;
        open_reader(r, region, &name)
    }

    /// The map the Tags tool shows with its document's metadata edits laid
    /// over its bytes ([`TagDoc::patches`], placed by the map's own
    /// address space): what a reader of the map sees once the edits save.
    /// A grown block's new room is not in it (it has no place in the
    /// file until the save appends it). The Shader tab's read and preview
    /// read through it (docs/apps/studio/rich-editors.md, "Shaders").
    pub fn open_shown_map_edited(&self) -> Result<AnyMap, String> {
        open_edited(|| self.shown_reader(), self.shown_tags().patches())
    }

    /// The shown map for a worker, which opens it: with its document's edits
    /// laid over it as [`Self::open_shown_map_edited`] has them.
    pub(crate) fn shown_map(&self) -> Result<ShownMap, String> {
        let at = match &self.tag_browse {
            Some(b) => {
                let src = self.source.as_ref().ok_or("open a disc, map or folder first")?;
                let (path, region) = src.location(&b.map).map_err(|e| format!("{e:#}"))?;
                At::File { path, region, files: source_raw_files(src, &b.map) }
            }
            None => At::Open(self.session.source().ok_or("no scenario is open")?.clone()),
        };
        Ok(ShownMap { at, patches: self.shown_tags().patches() })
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
        session_reader(self.session.source().ok_or("no scenario is open")?)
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
            return Ok(source_raw_files(src, &b.map));
        }
        let source = self.session.source().ok_or("no scenario is open")?;
        let mut files = assets::ResourceFiles::new();
        scenario_edit::scene::set_resource_files(&mut files, source).map_err(|e| e.to_string())?;
        Ok(files)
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

    /// Bitmap tag `id`'s image `image` at its base level, as RGBA.
    pub fn bitmap_picture(&self, id: TagId, image: usize) -> Result<Picture, String> {
        let mut map = self.open_shown_map()?;
        let mut files = self.shown_raw_files()?;
        bitmap_picture(&mut map, &mut files, id, image)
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

pub(crate) fn bitmap_picture<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    id: TagId,
    image: usize,
) -> Result<Picture, String> {
    let decoded = tags::DecodedTag::read(map, id).map_err(|e| e.to_string())?;
    let tags::TagData::Bitmap(b) = decoded.data else {
        return Err("not a bitmap".into());
    };
    let img = b
        .images
        .get(image)
        .ok_or_else(|| format!("the bitmap has {} images", b.images.len()))?;
    let d = assets::decode_image(img, files).map_err(|e| e.to_string())?;
    let l = d
        .levels
        .into_iter()
        .find(|l| l.level == 0 && l.face == 0)
        .ok_or("the image has no base level")?;
    let n = (l.width * l.height * 4) as usize;
    let rgba = l.rgba.get(..n).ok_or("the base level is short")?.to_vec();
    Ok(Picture {
        width: l.width,
        height: l.height,
        rgba,
    })
}

impl App {
    /// [`super::Action::TagPreview`]: decode bitmap tag `id` of the shown
    /// map for the Tags tool (kept until another is asked for).
    pub(super) fn preview_tag(&mut self, id: TagId) {
        self.reads.forget(Kind::Picture);
        let want = Want::Picture {
            rev: self.session.world_rev(),
            map: self.browsing().map(str::to_owned),
            tag: id,
        };
        if self.read_waits(&want, Some(Then::Run(super::Action::TagPreview(id)))) {
            return;
        }
        let r = match self.take_picture(&want) {
            Some(read) => read,
            None => self.bitmap_picture(id, 0),
        }
        .map(Arc::new);
        if let Err(e) = &r {
            self.error(format!("preview: {e}"));
        }
        match self.tag_browse.as_mut() {
            Some(b) => b.preview = Some((id, r)),
            None => self.tag_preview = Some((id, r)),
        }
    }

    /// The bitmap preview of tag `id` of the shown map, once asked for.
    pub fn tag_picture(&self, id: TagId) -> Option<&Result<Arc<Picture>, String>> {
        let p = match &self.tag_browse {
            Some(b) => b.preview.as_ref(),
            None => self.tag_preview.as_ref(),
        }?;
        (p.0 == id).then_some(&p.1)
    }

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
