//! Opening a level (docs/apps/studio/loading.md). The window reads the
//! structure and tags on a worker. The socket server reads them inline.
//! Both hand the remaining collision and art to a cancellable worker and
//! take its replies between frames. Scripted shots and inline tests read
//! the whole level before returning.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use editor_core::packages::PackageEntry;
use h1_view::view::{self as halo1, H1Source, H1View};
use scenario_edit::Reference;
use scenario_edit::MapSource as EditSource;
use scenario_edit::save::PreviewSnapshot;
use scenario_edit::session::{MapDetail, ReadDetails, ReadMap, ReadStage, package_source, read_map_offering};

use crate::play::PlayCopy;

use super::kept_geometry::SavedGeometry;
use super::patch_store::package_label;
use super::tag_browse::SharedCacheFiles;
use super::tag_doc::{TagDoc, TagRead};
use super::{App, ToolKind};

/// What an open makes of its read once it lands.
#[derive(Clone, Debug, PartialEq)]
pub enum Open {
    /// A map of the open source (or the Map Pack), by name.
    Map { name: String },
    /// A package over a disc map (`entry.map`), by its Maps-list key.
    Package { key: String, entry: PackageEntry },
    /// A new map (no disc base), read from the package's own bytes.
    Derived { key: String, entry: PackageEntry },
    /// A Halo 1 map of the open Halo 1 source, shown read-only.
    Halo1 { name: String },
    /// A level of the tag store (`halo3/guardian`), built as the game builds
    /// it and read as a Halo 2 map (`app::store_levels`).
    Store { game: h1_store::key::Game, stem: String },
}

impl Open {
    /// What the progress line names.
    fn label(&self) -> String {
        match self {
            Open::Map { name } | Open::Halo1 { name } => name.clone(),
            Open::Store { game, stem } => format!("{} {stem}", super::store_levels::label(*game)),
            Open::Package { entry, .. } | Open::Derived { entry, .. } => entry.label(),
        }
    }
}

/// Where the worker gets the map's bytes.
pub(super) enum Prep {
    /// A source map and, for a disc entry, its possible extracted copy.
    /// `saved` is the geometry a package keeps of it, laid over it.
    Source { source: EditSource, archive: Option<PathBuf>, saved: Option<SavedGeometry> },
    /// A package's patch over its disc map `base`; the base alone when
    /// the package does not resolve.
    Package { maps: PathBuf, base: EditSource },
    /// A new map's whole file from its package, over `anchor`'s shared
    /// caches.
    Derived { maps: PathBuf, anchor: EditSource },
    /// A Halo 1 map from this source.
    Halo1(H1Source),
    /// A store level's map file, built by `levels` from the store under
    /// `data`, over `anchor`'s shared caches.
    Store {
        data: PathBuf,
        levels: Arc<dyn super::store_levels::StoreLevels>,
        anchor: EditSource,
    },
}

impl SavedGeometry {
    /// `source` with it laid over, in memory over the same base, and the
    /// package it is from. Any other copy of the map stays as it is, with
    /// why.
    fn laid(self, source: EditSource) -> (EditSource, Result<String, String>) {
        let Self { package, sum, patch } = self;
        let map = source.read_base().and_then(|base| scenario_edit::save::carry::lay_patch(base, sum, &patch));
        match map {
            Ok(bytes) => (EditSource { bytes: Some(Arc::from(bytes)), ..source }, Ok(package)),
            Err(why) => (source, Err(format!("the geometry saved in {} is not shown: {why}", package_label(&package)))),
        }
    }
}

/// What the worker hands back.
pub(super) enum Landed {
    Level {
        read: ReadMap,
        /// A package's `MapId` and name; `Err` when the package did not
        /// resolve and the disc's map was read instead.
        package: Option<Result<(content::MapId, String), String>>,
        /// The package whose saved geometry is laid over the map, or why
        /// what one keeps is not.
        laid: Option<Result<String, String>>,
        /// Its tag document, when the worker read it beside the level.
        tags: Option<TagsAhead>,
        /// The play copy started beside the read ("The play copy").
        copy: Option<PlayCopy>,
    },
    /// A Halo 1 map's view and the read-only level drawn from it.
    Halo1 { reference: Reference, view: H1View },
}

impl Landed {
    fn take_tags(&mut self) -> Option<TagsAhead> {
        match self {
            Landed::Level { tags, .. } => tags.take(),
            Landed::Halo1 { .. } => None,
        }
    }

    fn take_copy(&mut self) -> Option<PlayCopy> {
        match self {
            Landed::Level { copy, .. } => copy.take(),
            Landed::Halo1 { .. } => None,
        }
    }
}

/// What the worker needs to read the level's tag document beside the
/// level (docs/apps/studio/loading.md, "The tag document"): the read the
/// landing's first frame would otherwise do on the UI thread
/// (`App::sync_tags`, called by the bench's `App::scenario_key`).
pub(super) struct TagsPlan {
    registry: &'static tags::registry::Registry,
    /// The source's shared caches, for tags whose data is in one of them
    /// (`App::mark_elsewhere`); none without a source.
    shared: Option<SharedCacheFiles>,
    /// The source the caches came from, checked again at the landing.
    library: Option<PathBuf>,
}

/// The level's tag document, read on the worker.
pub(super) struct TagsAhead {
    /// What it was read from: the session's source once the level lands.
    source: EditSource,
    /// The map it was read as (`App::loaded` once the level lands).
    own: String,
    library: Option<PathBuf>,
    read: TagRead,
}

impl TagsPlan {
    /// Read `source`'s tags as `App::sync_tags` does, then mark the tags
    /// whose data is in a shared cache. `None` when stopped or when the
    /// read fails: the landing leaves the document to `App::sync_tags`,
    /// which reads it again and reports the failure as it always does.
    fn read(&self, source: &EditSource, own: &str, cancel: &AtomicBool) -> Option<TagsAhead> {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let mut map = source.open().ok()?;
        let mut doc = TagDoc::new(self.registry);
        doc.load(&mut map).ok()?;
        drop(map);
        if let Some(shared) = &self.shared {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            shared.resolve(&mut doc, own);
        }
        Some(TagsAhead {
            source: source.clone(),
            own: own.to_owned(),
            library: self.library.clone(),
            read: doc.into_read()?,
        })
    }
}

/// How far the open in flight is.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    /// The map or package being opened.
    pub label: String,
    /// What the read is on now ("the structure").
    pub stage: &'static str,
    /// Stages done, of [`Progress::of`].
    pub step: usize,
    pub of: usize,
    pub elapsed: Duration,
}

impl Progress {
    /// A quick read should never flash a loading indicator.
    pub(crate) fn show_notice(&self) -> bool {
        self.elapsed >= Duration::from_millis(750)
    }

    /// The notice's step: `Opening ascension (1.4 s): the structure`.
    pub fn step_text(&self) -> String {
        format!(
            "Opening {} ({:.1} s): {}",
            self.label,
            self.elapsed.as_secs_f32(),
            self.stage
        )
    }
}

/// How many ended opens [`Loads`] remembers for replayed agent calls.
const ENDED_KEPT: usize = 8;

/// Stages before [`ReadStage`]'s: resolving a package or reading its file.
const PREP_STAGES: usize = 1;

struct Pending {
    generation: u64,
    open: Open,
    label: String,
    started: Instant,
    /// The tool when the open started: one picked while it loaded is kept.
    tool: ToolKind,
    /// 0 while preparing, then 1 + the [`ReadStage`] index.
    stage: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
    preview: Arc<std::sync::OnceLock<workspace::serve::StorePreview>>,
    rx: mpsc::Receiver<Result<Landed, String>>,
}

/// A shape is already on screen. Dropping its receiver cancels the rest.
struct PendingDetails {
    world: u64,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Option<MapDetail>>,
}

impl Drop for PendingDetails {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// The open in flight, and how opens run.
#[derive(Default)]
pub struct Loads {
    /// Read on a worker thread (the window) rather than inline.
    pub background: bool,
    /// The socket server opens inline but can draw as soon as the shape lands.
    pub stream_details: bool,
    details: Option<PendingDetails>,
    /// Only the interactive window owns an idle renderer.
    pub keep_renderer_warm: bool,
    pending: Option<Pending>,
    pub(super) source: Option<super::source_open::Pending>,
    pub(super) source_ready: Option<super::source_open::Prepared>,
    source_ended: Vec<(PathBuf, Result<(), String>)>,
    /// Bumped by every open started, so an agent call that started one is
    /// told apart from one that did not (`api::Api::pump`).
    generation: u64,
    /// The last opens that ended (landed, failed, superseded or
    /// stopped), newest last, and what each said: an agent call replayed
    /// after its open ended finds it done ([`App::replay_loads`]).
    ended: Vec<(Open, Result<(), String>)>,
    /// The action to run again once the open in flight lands (one that
    /// needs the level it opened: a tag of another map).
    then: Option<super::Action>,
    /// The new map the open in flight shows, whose first tool is taken once
    /// it lands ([`App::land_new_map`]).
    new_map: Option<String>,
    /// Set while an agent call that started an open is answered again
    /// once it landed: opens run inline, and the one that landed is not
    /// read again.
    replaying: bool,
    /// The play copy the last landed open started, under its generation,
    /// until Play takes it (`Play::begin_rest_copy`) or another open starts.
    play_copy: Option<(u64, PlayCopy)>,
    /// The open level that has a package's saved geometry laid over it
    /// ([`scenario_edit::Session::world_rev`]), and the package.
    laid: Option<(u64, String)>,
}

impl Loads {
    /// How far the open in flight is, if one is.
    pub fn progress(&self) -> Option<Progress> {
        let p = self.pending.as_ref()?;
        let at = p.stage.load(Ordering::Relaxed);
        let stage = match at {
            0 => match p.open {
                Open::Map { .. } => "starting",
                Open::Package { .. } => "the package",
                Open::Derived { .. } => "the package's map",
                Open::Halo1 { .. } => "the Halo 1 map",
                Open::Store { .. } => "building the level from the store",
            },
            n => stage_at(n - 1).map_or("finishing", ReadStage::label),
        };
        Some(Progress {
            label: p.label.clone(),
            stage,
            step: at,
            of: PREP_STAGES + ReadStage::Collision.index(),
            elapsed: p.started.elapsed(),
        })
    }

    /// Whether the last open landed as asked.
    fn last_ok(&self) -> bool {
        matches!(self.ended.last(), Some((_, Ok(()))))
    }

    /// Note how `open` ended, keeping the last few.
    fn end(&mut self, open: Open, outcome: Result<(), String>) {
        self.ended.push((open, outcome));
        if self.ended.len() > ENDED_KEPT {
            let _ = self.ended.remove(0);
        }
    }

    /// How `open` ended last, if it is among the last few.
    fn ended(&self, open: &Open) -> Option<&Result<(), String>> {
        self.ended.iter().rev().find(|(o, _)| o == open).map(|(_, r)| r)
    }

    /// Whether an open is in flight.
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.source.is_some()
    }

    pub(super) fn start_source(&mut self, pending: super::source_open::Pending) {
        self.generation += 1;
        self.source = Some(pending);
    }

    pub(super) fn take_source_ready(&mut self, path: &std::path::Path) -> Option<super::source_open::Prepared> {
        if self.source_ready.as_ref().is_some_and(|ready| ready.path.as_path() == path) {
            self.source_ready.take()
        } else {
            None
        }
    }

    pub(super) fn replayed_source(&self, path: &std::path::Path) -> Option<&Result<(), String>> {
        if !self.replaying {
            return None;
        }
        self.source_ended.iter().rev().find(|(opened, _)| opened.as_path() == path).map(|(_, result)| result)
    }

    pub(super) fn end_source(&mut self, path: PathBuf, result: Result<(), String>) {
        self.source_ended.push((path, result));
        if self.source_ended.len() > ENDED_KEPT {
            let _ = self.source_ended.remove(0);
        }
    }

    pub(crate) fn opening_preview(&self) -> Option<&workspace::serve::StorePreview> {
        let p = self.pending.as_ref()?;
        if p.cancel.load(Ordering::Relaxed) {
            return None;
        }
        p.preview.get()
    }

    /// Only direct sources have an unambiguous launch name before the
    /// worker resolves packages, patches and fallback levels.
    pub(crate) fn opening_target(&self) -> Option<(String, bool)> {
        let pending = self.pending.as_ref()?;
        if pending.cancel.load(Ordering::Relaxed) {
            return None;
        }
        match &pending.open {
            Open::Map { name } => Some((name.clone(), false)),
            Open::Store { game, stem } => Some((game.map_name(stem), true)),
            _ => None,
        }
    }

    /// Whether the reads beside a level's go to a worker too
    /// ([`super::side_reads`]).
    pub(super) fn reads_aside(&self) -> bool {
        self.background && !self.replaying
    }

    /// Changes whenever an open starts.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Run `action` again once the open in flight lands, when it started
    /// that open (the generation moved past `started`).
    pub(super) fn then_after(&mut self, started: u64, action: super::Action) {
        if self.generation != started && self.pending.is_some() {
            self.then = Some(action);
        }
    }

    /// Whether the new map `name` is still being read, and is told when it
    /// lands: no tool can be taken in a level that is closed.
    pub(super) fn lands_new_map(&mut self, name: &str) -> bool {
        let reads = self.pending.is_some();
        self.new_map = reads.then(|| name.to_owned());
        reads
    }

    /// The play copy of the open that landed last, when no open started
    /// since. Play checks that it still fits the document.
    pub(crate) fn take_play_copy(&mut self) -> Option<PlayCopy> {
        let (generation, copy) = self.play_copy.take()?;
        (generation == self.generation && self.pending.is_none()).then_some(copy)
    }

    #[cfg(test)]
    pub(crate) fn has_play_copy(&self) -> bool {
        self.play_copy.is_some()
    }

    /// Stop the open in flight: its thread stops at its next stage and
    /// its result is dropped unread.
    pub(super) fn supersede(&mut self, why: &str) {
        self.play_copy = None;
        if let Some(ready) = self.source_ready.take() {
            let msg = format!("{}: {why}", ready.path.display());
            self.end_source(ready.path, Err(msg));
        }
        if let Some(pending) = self.source.take() {
            let (path, result) = pending.stop(why);
            self.end_source(path, result);
        }
        if let Some(p) = self.pending.take() {
            p.cancel.store(true, Ordering::Relaxed);
            let msg = format!("{}: {why}", p.label);
            self.end(p.open, Err(msg));
        }
        self.then = None;
        self.new_map = None;
    }
}

fn stage_at(i: usize) -> Option<ReadStage> {
    use ReadStage::*;
    [Scenario, Structure, Pathfinding, Objects, Collision, Art]
        .get(i)
        .copied()
}

/// The worker's whole job: prepare the source, then read the map.
fn work(
    prep: Prep,
    open: &Open,
    cache_key: &str,
    options: &scenario_edit::session::ReadOptions,
    tags: Option<TagsPlan>,
    copy: bool,
    preview: Option<&std::sync::OnceLock<workspace::serve::StorePreview>>,
    stage: &AtomicUsize,
    cancel: &AtomicBool,
) -> Result<Landed, String> {
    let mut laid = None;
    let (source, name, package) = match (prep, open) {
        (Prep::Source { source, archive, saved }, Open::Map { name }) => {
            let mut source = match archive {
                Some(root) => super::store_levels::disc_source(&root, source, name)?,
                None => source,
            };
            if let Some(saved) = saved {
                let (with, how) = saved.laid(source);
                source = with;
                laid = Some(how);
            }
            (source, name.clone(), None)
        }
        (Prep::Package { maps, base }, Open::Package { entry, .. }) => {
            match package_source(&maps, &entry.dir, &entry.map, &base) {
                Ok((source, id, label)) => (source, entry.map.clone(), Some(Ok((id, label)))),
                // The disc's map still opens, and the landing says why
                // the package is not over it.
                Err(e) => (base, entry.map.clone(), Some(Err(e.to_string()))),
            }
        }
        (Prep::Halo1(src), Open::Halo1 { name }) => {
            let map = src.open_map(name).map_err(|e| format!("{e:#}"))?;
            let view = halo1::view(name, &map);
            let reference = Reference {
                name: name.clone(),
                world: super::library::tris(&view),
                markers: super::library::markers(&view),
                scene: Some(Arc::new(super::library::scene(&view))),
            };
            return Ok(Landed::Halo1 { reference, view });
        }
        (Prep::Store { data, levels, anchor }, Open::Store { game, stem }) => {
            let file = levels.store_file(&data, *game, stem)?;
            if cancel.load(Ordering::Relaxed) {
                return Err(scenario_edit::session::SUPERSEDED.into());
            }
            let source = anchor.with_store(file);
            (source, game.map_name(stem), None)
        }
        (Prep::Derived { maps, anchor }, Open::Derived { entry, .. }) => {
            let bytes = editor_core::packages::read_map(&maps, entry, None)
                .map_err(|e| format!("{e:#}"))?;
            let source = EditSource {
                bytes: Some(Arc::from(bytes)),
                ..anchor
            };
            (source, entry.map.clone(), None)
        }
        _ => unreachable!("an open's preparation matches it"),
    };
    let mut progress = |s: ReadStage| {
        stage.store(PREP_STAGES + s.index(), Ordering::Relaxed);
        !cancel.load(Ordering::Relaxed)
    };
    if cancel.load(Ordering::Relaxed) {
        return Err(scenario_edit::session::SUPERSEDED.into());
    }
    // Give the game the exact read-only image before building any editor
    // geometry. Each open owns its slot, including when superseded.
    if let Some(slot) = preview
        && matches!(open, Open::Map { .. } | Open::Store { .. })
        && let (Some(stem), Some(hash)) = (source.store_name(), source.store_hash())
        && stem.eq_ignore_ascii_case(&name)
    {
        let _ = slot.set(workspace::serve::StorePreview {
            stem: stem.to_owned(),
            hash: hash.to_owned(),
            imported: matches!(open, Open::Store { .. }),
        });
        super::new_map::wake();
    }
    // The play copy starts once the scenario reads and writes beside the
    // rest of the read ("The play copy"). A failed or stopped read drops
    // it, and its file with it.
    let mut early = None;
    let mut start_copy = |source: &EditSource, snapshot: PreviewSnapshot| {
        if !cancel.load(Ordering::Relaxed) {
            early = PlayCopy::offered(source, snapshot);
        }
    };
    let offer: Option<&mut dyn FnMut(&EditSource, PreviewSnapshot)> =
        if copy { Some(&mut start_copy) } else { None };
    let Some(plan) = tags else {
        let read = read_map_offering(source, &name, cache_key, options, &mut progress, offer)
            .map_err(|e| e.to_string())?;
        return Ok(Landed::Level { read, package, laid, tags: None, copy: early });
    };
    // The tag document reads beside the level, from its own cursor over
    // the same source: the landing takes both at once.
    let tag_source = source.clone();
    let (read, tags) = std::thread::scope(|s| {
        let (tag_source, own) = (&tag_source, name.as_str());
        let plan = &plan;
        let tags = std::thread::Builder::new()
            .name("studio-open-tags".into())
            .spawn_scoped(s, move || {
                let began = std::time::Instant::now();
                let tags = plan.read(tag_source, own, cancel);
                eprintln!("studio: {own} read: the tags {} ms", began.elapsed().as_millis());
                tags
            });
        let read = read_map_offering(source, &name, cache_key, options, &mut progress, offer);
        // A tag read that did not start or panicked is left to the
        // landing's own `App::sync_tags`.
        let tags = tags.ok().and_then(|h| h.join().ok()).flatten();
        (read, tags)
    });
    let read = read.map_err(|e| e.to_string())?;
    Ok(Landed::Level { read, package, laid, tags, copy: early })
}

impl App {
    /// The package whose saved geometry the open level is shown with.
    pub fn laid_geometry(&self) -> Option<&str> {
        let (rev, package) = self.loads.laid.as_ref()?;
        (self.session.is_open() && *rev == self.session.world_rev()).then_some(package.as_str())
    }

    /// How far the open in flight is, for the status line and the
    /// viewport's placeholder.
    pub fn loading(&self) -> Option<Progress> {
        self.loads.progress()
    }

    /// Read a level for `open` from `prep`: on a worker when opens run in
    /// the background, else here. A newer open supersedes one in flight.
    pub(super) fn start_open(&mut self, open: Open, prep: Prep) {
        if self.loads.replaying {
            // An agent call answered again once its open landed: that
            // open is done, and a failed one fails the same way.
            match self.loads.ended(&open) {
                Some(Ok(())) => return,
                Some(Err(e)) => {
                    let e = e.clone();
                    return self.error(e);
                }
                None => {}
            }
        }
        if self.loads.pending.as_ref().is_some_and(|p| p.open == open) {
            return;
        }
        self.loads.supersede(scenario_edit::session::SUPERSEDED);
        self.loads.generation += 1;
        self.reads.forget_all();
        // The level is what the window shows from here.
        self.leave_home();
        let cache_key = match &open {
            Open::Derived { key, .. } => key.clone(),
            _ => String::new(),
        };
        // The native worlds take their bakes as the game's loader does.
        self.session.bake_roots = self.bake_roots();
        let mut options = self.session.read_options();
        options.opening_aspect = self.opening_aspect();
        options.defer_details = true;
        let stage = Arc::new(AtomicUsize::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        if !self.loads.background || self.loads.replaying {
            let r = work(prep, &open, &cache_key, &options, None, false, None, &stage, &cancel);
            let tool = self.tool;
            return self.land(open, r, tool);
        }
        // The level shows at once: the old one closes and the viewport
        // waits on the new one (docs/apps/studio/loading.md).
        self.level_left(Some(&open));
        self.loads.details = None;
        self.session.close();
        self.forget_library_state();
        self.loaded = None;
        self.saved_path = None;
        self.set_browse(None);
        self.tool = ToolKind::Scenario;
        let tags = Some(TagsPlan {
            registry: self.tags.registry(),
            shared: self.source.as_ref().map(SharedCacheFiles::of),
            library: self.source.as_ref().map(|s| s.path().to_path_buf()),
        });
        // A level the World rests on in the native sandbox gets its play
        // copy beside the read ("The play copy"); a store image needs none.
        let copy = match &open {
            Open::Map { name } => Some(name.as_str()),
            Open::Package { entry, .. } | Open::Derived { entry, .. } => Some(entry.map.as_str()),
            Open::Halo1 { .. } | Open::Store { .. } => None,
        }
        .is_some_and(|map| PlayCopy::wanted(self, map));
        let (tx, rx) = mpsc::channel();
        let job = open.clone();
        let preview = Arc::new(std::sync::OnceLock::new());
        let slot = preview.clone();
        let (s, c) = (stage.clone(), cancel.clone());
        let spawned = std::thread::Builder::new()
            .name("studio-open".into())
            .spawn(move || {
                let r = work(prep, &job, &cache_key, &options, tags, copy, Some(&slot), &s, &c);
                if !c.load(Ordering::Relaxed) {
                    let _ = tx.send(r);
                    // The window takes it on its next turn.
                    super::new_map::wake();
                }
            });
        if let Err(e) = spawned {
            return self.error(format!("{}: the open did not start: {e}", open.label()));
        }
        self.loads.pending = Some(Pending {
            generation: self.loads.generation,
            label: open.label(),
            open,
            started: Instant::now(),
            tool: self.tool,
            stage,
            cancel,
            preview,
            rx,
        });
    }

    /// Stop the open in flight (the notice's Cancel): the level it was
    /// opening stays closed.
    pub fn cancel_load(&mut self) {
        if let Some(p) = self.loading() {
            self.loads.supersede("stopped");
            self.info(format!("stopped opening {}", p.label));
        }
    }

    /// Fail `open` before it read anything (its map is not where the
    /// source says), as a failed read fails.
    pub(super) fn open_failed(&mut self, open: Open, e: String) {
        let tool = self.tool;
        self.land(open, Err(e), tool);
    }

    /// Take the open in flight's result, if it is in, and make it the
    /// open level; take the reads beside it that are in
    /// ([`super::side_reads`]) and the save that is written
    /// ([`super::saves`]). The window calls this between frames.
    pub fn poll_loads(&mut self) -> bool {
        self.poll_bookmarks();
        let details = self.poll_details();
        let source = self.poll_source_open();
        let level = self.poll_level();
        let saved = self.poll_saves();
        let play_check = self.poll_play_check();
        let solid = self.show_added_collision_in_turn();
        self.poll_reads() || saved || level || source || details || play_check || solid
    }

    fn start_details(&mut self, name: String, mut details: Box<ReadDetails>) {
        let world = self.session.world_rev();
        details.restore_opening(&mut self.session);
        if !self.loads.background && !self.loads.stream_details {
            while details.stage().is_some() {
                if let Some(detail) = details.step(&|| false) {
                    self.session.install_detail(world, detail);
                }
            }
            eprintln!("studio: {name} read: {}", details.times());
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (tx, rx) = mpsc::channel();
        let started = std::thread::Builder::new()
            .name("studio-level-details".into())
            .spawn(move || {
                let stopped = || flag.load(Ordering::Relaxed);
                while !stopped() && details.stage().is_some() {
                    if let Some(detail) = details.step(&stopped) {
                        if stopped() || tx.send(Some(detail)).is_err() { return; }
                        super::new_map::wake();
                    }
                }
                if !stopped() {
                    eprintln!("studio: {name} read: {}", details.times());
                    let _ = tx.send(None);
                    super::new_map::wake();
                }
            });
        match started {
            Ok(_) => self.loads.details = Some(PendingDetails { world, cancel, rx }),
            Err(e) => self.error(format!("Could not start reading the level's collision and art: {e}")),
        }
    }

    /// Whether the open level's collision is still on its way.
    pub(crate) fn reads_collision(&self) -> bool {
        self.session.collision().is_none()
            && self.loads.details.as_ref().is_some_and(|p| p.world == self.session.world_rev())
    }

    fn poll_details(&mut self) -> bool {
        let mut changed = false;
        while let Some(p) = &self.loads.details {
            if !self.session.is_open() || self.session.world_rev() != p.world {
                self.loads.details = None;
                break;
            }
            match p.rx.try_recv() {
                Ok(Some(detail)) => {
                    self.session.install_detail(p.world, detail);
                    changed = true;
                }
                Ok(None) => self.loads.details = None,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.loads.details = None;
                    self.error("Reading the level's collision and art stopped early".to_owned());
                    return true;
                }
            }
        }
        changed
    }

    fn poll_level(&mut self) -> bool {
        let Some(p) = self.loads.pending.as_ref() else {
            return false;
        };
        let r = match p.rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err("the open stopped".into()),
        };
        let p = self.loads.pending.take().expect("checked above");
        debug_assert_eq!(p.generation, self.loads.generation);
        let then = self.loads.then.take();
        let new_map = self.loads.new_map.take();
        let landed = r.is_ok();
        let front = self.restart_load_keeps_focus().then(|| (self.tool, self.frame.chain.clone()));
        self.land(p.open, r, p.tool);
        let focus_new = front.is_none();
        if let Some((tool, chain)) = front {
            self.tool = tool;
            self.frame.chain = chain;
            self.frame.level_started = self.loaded_map().map(str::to_owned);
        }
        // As a dispatched action leaves them (`App::run`).
        self.packages_changed();
        self.sync_tool_tabs(focus_new);
        if landed {
            self.open_saved_events();
        }
        if let Some(name) = new_map.filter(|_| landed && self.loads.last_ok()) {
            self.land_new_map(&name);
        }
        if let Some(action) = then.filter(|_| landed && self.loads.last_ok()) {
            self.run(action);
        }
        true
    }

    /// Wait for the open in flight, and the reads and the save beside it
    /// (tests, `--screenshot`).
    pub fn wait_loads(&mut self) {
        while self.loads.busy() || self.loads.details.is_some() || self.reads.busy() || self.saves.busy() {
            if !self.poll_loads() {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    /// Run `f` (an agent call's answer, again) with opens inline and the
    /// open that last landed taken as done (`api::Api::pump`).
    pub fn replay_loads<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let was = std::mem::replace(&mut self.loads.replaying, true);
        let r = f(self);
        self.loads.replaying = was;
        r
    }

    /// Make a read the open level, as the open asked.
    fn land(&mut self, open: Open, r: Result<Landed, String>, tool: ToolKind) {
        let _scope = mem_watch::scope("studio.map");
        let outcome = match r {
            Ok(mut landed) => {
                let tags = landed.take_tags();
                let copy = landed.take_copy();
                let details = match &mut landed {
                    Landed::Level { read, .. } => read.take_details().map(|d| (read.name().to_owned(), d)),
                    Landed::Halo1 { .. } => None,
                };
                let before = self.session.world_rev();
                let r = self.install_read(&open, landed, tool);
                // A failed inline read can leave the old level in use,
                // just like a cancelled source open. Keep its worker too.
                if self.session.world_rev() != before {
                    self.loads.details = None;
                    if let Some((name, details)) = details {
                        self.start_details(name, details);
                    }
                }
                // Of the revision just installed; Play checks the rest.
                self.loads.play_copy = copy.filter(|_| r.is_ok()).map(|mut copy| {
                    copy.landed(self.session.world_rev());
                    (self.loads.generation, copy)
                });
                if let Some(tags) = tags {
                    self.adopt_tags(tags);
                }
                r
            }
            Err(e) => {
                let msg = match &open {
                    Open::Map { name } | Open::Halo1 { name } => format!("{name}: {e}"),
                    Open::Store { .. } => format!("{}: {e}", open.label()),
                    Open::Package { entry, .. } | Open::Derived { entry, .. } => {
                        format!("{}: {e}", entry.label())
                    }
                };
                self.error(msg.clone());
                if let Open::Map { name } = &open {
                    // Its tags may still read: show them in the Tags tool.
                    if !self.is_mappack_map(name) && self.source.is_some() {
                        self.show_browse(name, false);
                    }
                }
                Err(msg)
            }
        };
        self.loads.end(open, outcome);
    }

    /// Make the tag document the worker read the Tags tool's, as
    /// `App::sync_tags` would have read it now: only when the level it was
    /// read for is the open one, from the same source, under the same
    /// library. Otherwise it is dropped and `App::sync_tags` reads as ever.
    fn adopt_tags(&mut self, tags: TagsAhead) {
        let rev = Some(self.session.world_rev());
        let fits = self.session.is_open()
            && self.session.source() == Some(&tags.source)
            && self.loaded.as_deref() == Some(tags.own.as_str())
            && self.source.as_ref().map(|s| s.path()) == tags.library.as_deref();
        // Already read since the landing: nothing to save.
        let synced = self.tags.for_rev == rev && self.tags.is_open();
        if !fits || synced {
            return;
        }
        self.tags.allow_growth = self.session.allow_growth();
        self.session.share_steps(self.tags.step_clock());
        self.tags.adopt(tags.read);
        self.tags.for_rev = rev;
        self.model_view.mesh = None;
        self.model_view.build = None;
        // The worker read the disc. What the enabled packages give the map
        // goes on it here, as `App::sync_tags` puts it.
        self.apply_saved_baseline();
    }

    /// The open level is about to go: closed, or `next` in its place. What a
    /// tool of the World holds is of the level it was taken in, so Select is
    /// in hand again and nothing of the last level is drawn or listed over
    /// the next. The same level read again, as after its brushes or a
    /// building were built into it, keeps the tool and what it holds.
    pub(super) fn level_left(&mut self, next: Option<&Open>) {
        let again = match next {
            Some(Open::Map { name }) => self.opened_package.is_none() && self.loaded.as_deref() == Some(name.as_str()),
            Some(Open::Package { key, .. } | Open::Derived { key, .. }) => self.opened_package.as_deref() == Some(key.as_str()),
            Some(Open::Halo1 { name }) => self.h1_loaded.as_deref() == Some(name.as_str()),
            Some(Open::Store { .. }) | None => false,
        };
        let package = match next {
            Some(Open::Package { key, .. } | Open::Derived { key, .. }) => Some(key.as_str()),
            _ => None,
        };
        self.blockout_left(package);
        if again {
            return;
        }
        if let Err(why) = self.take_world_tool(super::world_tool::WorldTool::Select) {
            self.error(why);
        }
        self.lighting_tool.level_left();
        self.place_tools.level_left();
        self.world.level_left();
    }

    /// Install a landed read; `Err` with what was logged when it opened
    /// short of what was asked.
    fn install_read(&mut self, open: &Open, landed: Landed, tool: ToolKind) -> Result<(), String> {
        // A tool picked while the level loaded stays picked, as does the
        // home or repository view (`App::start_open` left both).
        if self.tool == tool {
            self.tool = ToolKind::Scenario;
        }
        // What was changed of a map made here is written before its session goes.
        super::environment::level_docs::flush(self);
        // One read on the worker has closed the last level already.
        if self.session.is_open() {
            self.level_left(Some(open));
        }
        self.forget_library_state();
        self.rocks_left();
        // A play copy and a drag are of the level that was open.
        self.fog = Default::default();
        self.building_left(match open {
            Open::Derived { key, .. } => Some(key.as_str()),
            _ => None,
        });
        self.store_loaded = None;
        self.store_card = None;
        self.saved_path = None;
        self.level_file = Default::default();
        self.set_browse(None);
        let (read, package, laid) = match landed {
            Landed::Level { read, package, laid, .. } => (read, package, laid),
            Landed::Halo1 { reference, view } => {
                let Open::Halo1 { name } = open else {
                    unreachable!("a Halo 1 read lands for a Halo 1 open")
                };
                self.session.open_reference(reference);
                self.loaded = None;
                let notes = view.notes.clone();
                self.h1_loaded = Some(name.clone());
                self.h1_view = Some(view);
                let msg = format!("opened Halo 1 {name}: {}", self.session.status());
                self.info(msg);
                for n in &notes {
                    self.error(format!("{name}: {n}"));
                }
                return match notes.is_empty() {
                    true => Ok(()),
                    false => Err(notes.iter().map(|n| format!("{name}: {n}")).collect::<Vec<_>>().join("; ")),
                };
            }
        };
        let fitted_aspect = read.fitted_aspect();
        match open {
            Open::Halo1 { .. } => unreachable!("a Halo 1 open lands its own read"),
            Open::Store { game, stem } => {
                // The store stays read-only. Save writes a new package.
                if let Err(e) = self.session.install_import(read) {
                    let msg = format!("{}: {e}", open.label());
                    self.error(msg.clone());
                    return Err(msg);
                }
                let name = game.map_name(stem);
                self.loaded = Some(name.clone());
                self.store_card = self.store_level_card(*game, stem);
                self.store_loaded = Some(name);
                let msg = super::store_levels::read_only_note(*game, stem);
                self.info(msg);
                self.open_saved_level();
            }
            Open::Map { name } => {
                self.session.install(read);
                self.loaded = Some(name.clone());
                // An error of the level before is not of this one.
                self.error_seen();
                let msg = format!("opened {name}: {}", self.session.status());
                self.info(msg);
                match laid {
                    Some(Ok(package)) => {
                        self.info(format!("{name}: shown with the geometry saved in {}", package_label(&package)));
                        self.loads.laid = Some((self.session.world_rev(), package));
                    }
                    Some(Err(why)) => self.notice(format!("{name}: {why}")),
                    None => {}
                }
                self.open_saved_level();
            }
            Open::Package { key, entry } => {
                self.loaded = Some(entry.map.clone());
                match package {
                    Some(Ok((id, label))) => {
                        self.session.install_package(read, &entry.dir, id, &label);
                        self.opened_package = Some(key.clone());
                        self.read_level_patches(Some("a map package holds its own level"));
                        let msg = self.session.status().to_owned();
                        self.info(msg);
                    }
                    // The disc's map is open: say so, so its stock
                    // content is not taken for the package's.
                    Some(Err(e)) => {
                        self.session.install(read);
                        self.accept_opening_camera(fitted_aspect);
                        let msg = format!(
                            "{}: the package could not be opened ({e}); showing the disc's {} without it",
                            entry.label(),
                            entry.map
                        );
                        self.error(msg.clone());
                        return Err(msg);
                    }
                    None => unreachable!("a package open lands with its package"),
                }
            }
            Open::Derived { key, entry } => {
                // A converted variant saves as a new package: the import's
                // own package holds both variants and their origins.
                let installed = if entry.halo1.is_some() {
                    self.session.install_import(read)
                } else {
                    self.session.install_derived(read, Some(entry.dir.clone()))
                };
                if let Err(e) = installed {
                    let msg = format!("{}: {e}", entry.label());
                    self.error(msg.clone());
                    return Err(msg);
                }
                self.loaded = Some(entry.map.clone());
                self.opened_package = Some(key.clone());
                self.error_seen();
                let msg = format!("opened {}: {}", entry.label(), self.session.status());
                self.info(msg);
                if let Some(origin) = entry.halo1.clone() {
                    self.load_compare(origin);
                }
                // With no map package of its own, Save goes to a package's
                // level document.
                if self.session.package_dir().is_none() {
                    self.open_saved_level();
                }
                self.open_made_mist();
            }
        }
        self.accept_opening_camera(fitted_aspect);
        if let Open::Derived { key, .. } = open {
            self.rocks_seen_again(key);
        }
        if self.opened_package.is_some() {
            self.remember_package_level();
        }
        self.warn_left_out_flags();
        self.warn_deep_level();
        self.told_of_this_map();
        Ok(())
    }
}

#[cfg(test)]
#[path = "loading_tests.rs"]
mod tests;
