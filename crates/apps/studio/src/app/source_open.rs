//! Prepare a desktop source off the UI thread, then install it between frames.
//! The open source and its level stay available until the preparation succeeds.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use editor_core::map_groups::MapGroup;
use editor_core::{MapPack, MapSource};
use h1_view::view::H1Source;

use super::{Action, App, ToolKind, campaign_evolved_scan, halo2_disc, level_catalog};

const STAGES: [&str; 4] = ["Checking the source", "Reading the disc or folder", "Listing maps", "Reading the game tables"];

type Executable = Result<(String, Vec<u8>), String>;

enum Ready {
    Campaign,
    CampaignFolder(usize),
    Pack(MapPack),
    Halo1 {
        source: H1Source,
        maps: Vec<String>,
        groups: HashMap<String, MapGroup>,
    },
    Halo2 {
        source: MapSource,
        maps: Vec<String>,
        groups: HashMap<String, MapGroup>,
        fallback: Option<PathBuf>,
        exe: Executable,
    },
}

pub(super) struct Pending {
    pub(super) path: PathBuf,
    stage: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<Ready, String>>,
    pub(super) then: Option<After>,
}

pub(super) struct Prepared {
    pub(super) path: PathBuf,
    value: Ready,
    then: Option<After>,
}

pub(super) enum After {
    Action(Action),
    Content { action: Action, expected: Expected },
    StartLevel { game: String, map: String, title: String },
    Restore { paths: VecDeque<PathBuf>, record: serde_json::Value },
}

#[derive(Clone, Copy)]
pub(super) enum Expected {
    Halo1,
    Halo2,
    Pack,
}

impl Expected {
    fn matches(self, found: &Ready) -> bool {
        matches!((self, found),
            (Self::Halo1, Ready::Halo1 { .. }) | (Self::Halo2, Ready::Halo2 { .. }) | (Self::Pack, Ready::Pack(_)))
    }

    fn name(self) -> &'static str {
        match self {
            Self::Halo1 => "a Halo 1 source",
            Self::Halo2 => "a Halo 2 source",
            Self::Pack => "the Multiplayer Map Pack",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Progress {
    pub label: String,
    pub step: usize,
    pub of: usize,
    pub stage: &'static str,
}

fn label(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

impl Pending {
    fn progress(&self) -> Progress {
        let step = self.stage.load(Ordering::Relaxed);
        Progress { label: label(&self.path), step, of: STAGES.len(), stage: STAGES[step] }
    }

    pub(super) fn stop(self, why: &str) -> (PathBuf, Result<(), String>) {
        self.cancel.store(true, Ordering::Relaxed);
        let said = format!("{}: {why}", self.path.display());
        (self.path, Err(said))
    }
}

/// Read only. Publishing the source, renderer tables and other state belongs
/// to the app after the worker's result is accepted.
fn prepare(path: &Path, fallback: Option<&Path>, forced: bool, stage: &AtomicUsize, cancel: &AtomicBool) -> Result<Ready, String> {
    let next = |step| {
        if cancel.load(Ordering::Relaxed) {
            return Err("Source opening cancelled".to_owned());
        }
        if stage.swap(step, Ordering::Relaxed) != step {
            super::new_map::wake();
        }
        Ok(())
    };
    next(0)?;
    if forced || campaign_evolved_scan::detects(path) {
        return Ok(Ready::Campaign);
    }
    next(1)?;
    if let Ok(pack) = MapPack::open(path) {
        return Ok(Ready::Pack(pack));
    }
    next(1)?;
    if let Ok(source) = H1Source::open(path) {
        next(2)?;
        let maps = source.map_names();
        let groups = source.map_groups();
        return Ok(Ready::Halo1 { source, maps, groups });
    }
    next(1)?;
    if path.is_dir() {
        let facts = level_sources::Facts::gather(path);
        if facts.dirs.iter().all(|dir| dir.maps.is_empty()) {
            let count = level_catalog::registry().find(&facts).into_iter()
                .filter(|s| s.game == campaign_evolved_view::GAME)
                .map(|s| s.levels.len())
                .sum();
            if count > 0 {
                return Ok(Ready::CampaignFolder(count));
            }
        }
    }
    next(1)?;
    let source = MapSource::open(path).map_err(|why| format!("{}: {why:#}", path.display()))?;
    next(2)?;
    let maps = source.map_names();
    let groups = source.map_groups();
    next(3)?;
    let fallback = match &source {
        MapSource::Disc(disc) => Some(disc.path().to_owned()),
        MapSource::Folder(maps) if ["shared.map", "single_player_shared.map", "mainmenu.map"]
            .iter().any(|name| maps.join(name).is_file()) => Some(maps.clone()),
        _ => fallback.map(Path::to_owned),
    };
    let exe = source.executable().map_err(|why| format!("{why:#}")).or_else(|own| {
        fallback.as_deref().map_or_else(|| Err(own), halo2_disc::executable)
    });
    Ok(Ready::Halo2 { source, maps, groups, fallback, exe })
}

impl App {
    /// Start a source chosen in the window, or run the same preparation
    /// inline when the caller uses synchronous opens.
    pub(super) fn open_source(&mut self, path: &Path) {
        if let Some(prepared) = self.loads.take_source_ready(path) {
            self.finish_source(prepared);
            return;
        }
        if let Some(outcome) = self.loads.replayed_source(path).cloned() {
            if let Err(why) = &outcome { self.error(why.clone()); }
            self.source_outcome = Some(outcome);
            return;
        }
        self.source_outcome = None;
        if self.loads.reads_aside() && self.campaign_evolved_scan_request.is_none() {
            self.start_source_open(path.to_owned(), None);
            return;
        }
        let outcome = self.open_source_checked(path);
        if let Err(why) = &outcome { self.error(why.clone()); }
        self.source_outcome = Some(outcome);
    }

    /// A caller needs this source before its next action can resolve.
    /// Returns true if that action will run when the worker lands.
    pub(super) fn open_source_before(&mut self, path: &Path, action: Action, expected: Expected) -> bool {
        if self.loads.reads_aside() {
            self.start_source_open(path.to_owned(), Some(After::Content { action, expected }));
            true
        } else {
            self.open_source(path);
            false
        }
    }

    pub(super) fn restore_source_paths(&mut self, mut paths: VecDeque<PathBuf>, record: serde_json::Value) {
        if let Some(path) = paths.pop_front() {
            self.start_source_open(path, Some(After::Restore { paths, record }));
        } else {
            self.open_restored_level(&record);
        }
    }

    pub(super) fn source_before_starting_level(&mut self, path: PathBuf, game: &str, map: &str, title: &str) {
        let then = After::StartLevel { game: game.to_owned(), map: map.to_owned(), title: title.to_owned() };
        self.start_source_open(path, Some(then));
    }

    fn start_source_open(&mut self, path: PathBuf, then: Option<After>) {
        if let Some(p) = self.loads.source.as_mut().filter(|p| p.path == path) {
            if then.is_some() {
                p.then = then;
            }
            return;
        }
        self.loads.supersede(scenario_edit::session::SUPERSEDED);
        self.source_outcome = None;
        let fallback = self.halo2_fallback.clone();
        let stage = Arc::new(AtomicUsize::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let input = path.clone();
        let (s, c) = (stage.clone(), cancel.clone());
        let started = std::thread::Builder::new().name("studio-source".into()).spawn(move || {
            let result = prepare(&input, fallback.as_deref(), false, &s, &c);
            if !c.load(Ordering::Relaxed) && tx.send(result).is_ok() {
                super::new_map::wake();
            }
        });
        if let Err(why) = started {
            let why = format!("{}: the source read did not start: {why}", path.display());
            self.error(why.clone());
            self.source_outcome = Some(Err(why));
            self.finish_after(then, false);
            return;
        }
        self.loads.start_source(Pending { path, stage, cancel, rx, then });
    }

    pub(crate) fn opening_source(&self) -> Option<Progress> {
        self.loads.source.as_ref().map(Pending::progress)
    }

    pub(crate) fn cancel_source_open(&mut self) {
        if let Some(pending) = self.loads.source.take() {
            let name = label(&pending.path);
            let (path, result) = pending.stop("source opening cancelled");
            self.loads.end_source(path, result.clone());
            self.source_outcome = Some(result);
            self.info(format!("Stopped opening {name}"));
        }
    }

    pub(super) fn discard_prepared_source(&mut self, action: &Action) {
        if let Action::OpenSource(path) = action
            && self.loads.take_source_ready(path).is_some()
        {
            let result = Err(format!("{}: source opening cancelled", path.display()));
            self.loads.end_source(path.clone(), result.clone());
            self.source_outcome = Some(result);
        }
    }

    pub(super) fn poll_source_open(&mut self) -> bool {
        // A prompt already in front keeps its action. The prepared source
        // is installed only after the usual unsaved-edits check.
        if self.pending().is_some() {
            return false;
        }
        let Some(pending) = self.loads.source.as_ref() else { return false };
        let result = match pending.rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err(format!("{}: the source reader stopped", pending.path.display())),
        };
        let pending = self.loads.source.take().expect("checked above");
        let front = (matches!(&pending.then, Some(After::Restore { .. })) && self.restart_load_keeps_focus())
            .then(|| (self.tool, self.frame.chain.clone()));
        match result {
            Ok(value) => {
                let path = pending.path;
                self.loads.source_ready = Some(Prepared { path: path.clone(), value, then: pending.then });
                self.dispatch(Action::OpenSource(path));
            }
            Err(why) => {
                self.error(why.clone());
                self.source_outcome = Some(Err(why.clone()));
                self.loads.end_source(pending.path, Err(why));
                self.finish_after(pending.then, false);
            }
        }
        if let Some((tool, chain)) = front {
            self.tool = tool;
            self.frame.chain = chain;
        }
        true
    }

    pub(crate) fn take_source_outcome(&mut self) -> Option<Result<(), String>> {
        self.source_outcome.take()
    }

    /// Inline call sites already running an agent read, a test or a workspace
    /// restore can resolve the source before going on to their next action.
    pub(super) fn open_source_checked(&mut self, path: &Path) -> Result<(), String> {
        let request = self.campaign_evolved_scan_request.take();
        let stage = AtomicUsize::new(0);
        let cancel = AtomicBool::new(false);
        let ready = prepare(path, self.halo2_fallback.as_deref(), request.is_some(), &stage, &cancel)?;
        self.install_source(path, ready, request.flatten(), true)
    }

    fn finish_source(&mut self, prepared: Prepared) {
        let Prepared { path, value, then } = prepared;
        let expected = match &then {
            Some(After::Content { expected, .. }) => Some(*expected),
            Some(After::StartLevel { .. }) => Some(Expected::Halo2),
            _ => None,
        };
        let outcome = match expected.filter(|expected| !expected.matches(&value)) {
            Some(expected) => Err(format!("{}: expected {}", path.display(), expected.name())),
            None => self.install_source(&path, value, None, false),
        };
        if let Err(why) = &outcome { self.error(why.clone()); }
        let opened = outcome.is_ok();
        self.loads.end_source(path, outcome.clone());
        self.source_outcome = Some(outcome);
        self.finish_after(then, opened);
    }

    fn finish_after(&mut self, then: Option<After>, opened: bool) {
        match then {
            Some(After::Action(action) | After::Content { action, .. }) if opened => self.dispatch(action),
            Some(After::StartLevel { game, map, title }) if opened => {
                let result = if self.source.is_some() {
                    self.games_start(&game, &map, &title)
                } else {
                    Err("Open your Halo 2 disc first: a rebuilt map reads its shared caches".into())
                };
                if let Err(why) = result {
                    self.error(why);
                }
            }
            Some(After::Restore { paths, record }) => {
                self.restore_source_paths(paths, record);
                self.restore_source_advanced();
            }
            _ => {}
        }
    }

    fn install_source(&mut self, path: &Path, ready: Ready, definitions: Option<PathBuf>, inline: bool) -> Result<(), String> {
        let _scope = mem_watch::scope("studio.map");
        match ready {
            Ready::Campaign => {
                let definitions = definitions.or_else(|| self.campaign_evolved_definitions());
                self.games_folder(if path.is_file() { path.parent().unwrap_or(path) } else { path });
                self.campaign_evolved_scan = Some(campaign_evolved_scan::Scan::start(path.to_owned(), definitions));
                self.imports_show(true, Some(::campaign_evolved_import::game()));
                self.imports.picked = None;
                self.imports.log = None;
                self.info(format!("scanning Campaign Evolved source {}", path.display()));
            }
            Ready::CampaignFolder(levels) => {
                self.games_folder(path);
                if inline && !self.content_wait(std::time::Duration::from_secs(60)) {
                    return Err(format!("{}: Campaign Evolved source scan did not finish", path.display()));
                }
                self.info(format!("opened Campaign Evolved source {} ({levels} levels)", path.display()));
            }
            Ready::Pack(pack) => self.install_mappack(pack),
            Ready::Halo1 { source, maps, groups } => {
                self.h1_maps = maps;
                self.h1_map_groups = groups;
                self.info(format!("opened Halo 1 {} ({} maps, read only)", path.display(), self.h1_maps.len()));
                self.h1 = Some(source);
                self.read_halo1_cards();
            }
            Ready::Halo2 { source, maps, groups, fallback, exe } => {
                self.halo2_fallback = fallback;
                self.maps = maps;
                self.h2_map_groups = groups;
                self.info(format!("opened {} ({} maps)", path.display(), self.maps.len()));
                self.session.scene_palette = self.install_retail_tables(exe);
                ::workspace::bumps::lend(self.bump_table());
                // The old level and its reads only leave once the new source is in.
                self.loads.supersede("another source was opened");
                self.source = Some(source);
                self.forget_skies();
                self.forget_sky_shelf();
                self.disc = Default::default();
                self.disc_index.get_mut().invalidate();
                self.tag_browse = None;
                self.browse_kept.clear();
                self.read_halo2_cards(path.to_owned());
                self.level_left(None);
                self.session.close();
                self.loaded = None;
                self.forget_library_state();
                self.saved_path = None;
                if let (Some(MapSource::Loose(_)), [only]) = (&self.source, self.maps.as_slice()) {
                    let only = only.clone();
                    self.select_map(&only);
                }
                match self.tool {
                    ToolKind::Playlists => self.refresh_playlist_sources(),
                    ToolKind::UiScreens => self.sync_ui_disc(),
                    ToolKind::Scenario | ToolKind::Hud | ToolKind::Package => {}
                    ToolKind::Tags => self.sync_tags(),
                    ToolKind::Scripts => self.sync_scripts(),
                    ToolKind::Textures => self.sync_textures(),
                }
            }
        }
        Ok(())
    }
}
