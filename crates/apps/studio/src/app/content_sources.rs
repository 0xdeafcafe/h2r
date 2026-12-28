//! What the disc folder holds, for Home's content sections
//! (docs/apps/studio/home.md): the shared [`ark_install::discovery::Snapshot`] and each
//! source's install state ([`ark_install::Ark`]), read on a worker thread at
//! start and again whenever the folder's fingerprint ([`cmd_import::Scan::fingerprint`])
//! changes. Installing a source is a console job (`install-content`,
//! `app::jobs`) running the installer `h2 import` runs.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ark_install::discovery::Snapshot;
use cmd_import::{Install, Installer, Kind, Source, Status};
use serde_json::{Value, json};

use super::games::What;
use super::imports_titles::Group;
use super::level_catalog::OpenWith;
use super::level_names::LevelNames;
use super::map_cards::Seen;
use super::map_pack::Picture;
use super::source_open::Expected;
use super::store_levels::{self, FromStore, StoreLevels};
use super::{Action, App};

/// How often the worker looks at the folder again.
const RESCAN: Duration = Duration::from_secs(5);

/// Where else the games are, besides the disc folder (`app::games`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
    /// Discs and folders somebody added.
    pub added: Vec<PathBuf>,
    /// Those of any place they took off the list.
    pub away: Vec<PathBuf>,
}

/// One look at the folder.
#[derive(Clone)]
pub struct Found {
    snapshot: Arc<Snapshot>,
    states: Vec<(Kind, Install)>,
    /// An unreadable folder and an empty folder both produce an empty
    /// scan. Keep the worker's result so the UI can tell them apart.
    pub(super) folder_error: Option<std::io::ErrorKind>,
    /// The places it looked in, and which of those added were not there.
    pub(super) places: Places,
    pub(super) gone: Vec<PathBuf>,
    /// When the look began: what was done before it is in it.
    pub(super) began: Instant,
}

impl std::ops::Deref for Found {
    type Target = Snapshot;
    fn deref(&self) -> &Snapshot {
        &self.snapshot
    }
}

impl Found {
    /// A look at `folder` from its scan and finders' sources; every kind
    /// reads as not installed (tests).
    #[cfg(test)]
    pub fn for_test(folder: PathBuf, scan: cmd_import::Scan, levels: Vec<level_sources::Found>) -> Self {
        let mut snapshot = Snapshot::default();
        snapshot.folder = folder;
        snapshot.scan = scan;
        snapshot.levels = levels;
        Self { snapshot: Arc::new(snapshot), states: Vec::new(), folder_error: None, places: Places::default(), gone: Vec::new(), began: Instant::now() }
    }

    /// `path` was added, and nothing is there any more (tests).
    #[cfg(test)]
    pub fn without(mut self, path: PathBuf) -> Self {
        self.gone.push(path);
        self
    }

    /// Set a kind's install state (tests).
    #[cfg(test)]
    pub fn with_state(mut self, kind: Kind, state: Install) -> Self {
        self.states.retain(|(k, _)| *k != kind);
        self.states.push((kind, state));
        self
    }

    pub fn install_state(&self, kind: Kind) -> Install {
        self.states
            .iter()
            .find(|(k, _)| *k == kind)
            .map_or(Install::New, |(_, s)| *s)
    }
}

/// An install in flight, shared between its job (`jobs::install`) and the
/// source's row.
#[derive(Clone, Debug, Default)]
pub struct Progress {
    /// The source's id ([`source_id`]).
    pub source: String,
    pub job: u64,
    /// The gauge, when the installer reports one.
    pub done: u64,
    pub total: u64,
    /// The installer's last line.
    pub line: String,
    /// The levels it is to convert, where that is known.
    pub todo: Vec<(String, Group)>,
    /// Each level as the converter started it, and when.
    pub starts: Vec<(String, Instant)>,
    /// Set when the job ends: `Ok` with its closing lines, or why it failed.
    pub finished: Option<Result<Vec<String>, String>>,
    pub cancelled: bool,
}

enum Ask {
    Rescan,
    Folder(PathBuf),
    Places(Places),
}

struct Watch {
    found: Receiver<Found>,
    ask: Sender<Ask>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// The disc folder's sources (`App::content`).
#[derive(Default)]
pub struct ContentSources {
    folder: Option<PathBuf>,
    found: Option<Arc<Found>>,
    watch: Option<Watch>,
    install: Option<Arc<Mutex<Progress>>>,
    /// The last install's source and how it ended, for its row.
    last: Option<(String, Result<(), String>)>,
    /// Each level's picture the games' finders read, by source path and
    /// stem (`app::level_catalog`); `None` once looked for and not there.
    pictures: HashMap<(PathBuf, String), Option<Arc<Picture>>>,
    /// The name each level has in its game's own files.
    pub(super) names: LevelNames,
    /// The reader's results, while it runs.
    seen_in: Option<Receiver<Read>>,
    /// The tag store's levels (`app::store_levels`); the game's own builder
    /// until a test gives another.
    store: Option<Arc<dyn StoreLevels>>,
    /// A level whose source is installing: it opens when the install ends.
    open_after: Option<OpenWith>,
    /// A look was asked for ([`App::content_rescan`]) and has not landed.
    rescanning: bool,
    scan_paused: bool,
}

/// What was read of the level `map` of the source of `game` at `path`.
struct Read {
    game: &'static str,
    path: PathBuf,
    map: String,
    seen: Seen,
    /// The source was there as it was read. Of one that went away nothing
    /// was read, and the names it had stay.
    there: bool,
}

impl ContentSources {
    fn see(&mut self, read: Read) {
        if read.there || read.seen.name.is_some() {
            self.names.put(read.game, &read.path, &read.map, read.seen.name.as_deref());
        }
        self.pictures.insert((read.path, read.map), read.seen.picture);
    }
}

/// The folder Studio looks in: the folder of `H2_DISC`, else the
/// checkout's `disc/`. Tests look nowhere until they name one.
fn default_folder() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(ark_install::default_folder(|| {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc")
    }))
}

/// A source's id in the agent API and the job's form: its kind's slug and
/// its path.
pub fn source_id(s: &Source) -> String {
    s.kind.source_id(&s.path)
}

/// Whether Studio opens a kind's maps, else why not.
pub fn opens(kind: Kind) -> Result<(), &'static str> {
    match kind {
        Kind::Halo2Xbox | Kind::Halo2XboxDlc | Kind::MapPack | Kind::Halo1Xbox | Kind::Halo1Ce => Ok(()),
        Kind::Halo1Pc => Err("These are the maps of the first Halo for Windows. ick reads those of Halo Custom Edition, which has the same levels"),
        // Opened from the imported store, as the game builds it
        // (`app::store_levels`); a level not imported says so on its card.
        Kind::Halo3Xbox | Kind::Halo3XboxDlc => Ok(()),
        Kind::Halo2Vista => Err("ick does not read Halo 2 Vista maps; Install converts them for the game"),
    }
}

/// Whether the levels of a kind can be converted one by one.
pub fn by_level(kind: Kind) -> bool {
    matches!(kind, Kind::Halo1Xbox | Kind::Halo1Ce | Kind::Halo3Xbox | Kind::Halo3XboxDlc)
}

/// Whether the map file `map` of `s` is the level `stem` of its store.
fn holds(s: &Source, map: &str, stem: &str) -> bool {
    map.eq_ignore_ascii_case(stem) || super::imports::store_game(s.kind.game()).is_some_and(|g| super::imports::stem_in(g, map) == stem)
}

/// The worker: look now, then every [`RESCAN`], and send a look whose
/// fingerprint differs from the last one sent (or when asked).
fn watch(mut folder: PathBuf, mut places: Places, data: PathBuf, ask: Receiver<Ask>, found: Sender<Found>, cancelled: Arc<AtomicBool>) {
    let mut last = None;
    let mut force = true;
    while !cancelled.load(Ordering::Relaxed) {
        let began = Instant::now();
        let snapshot = Arc::new(Snapshot::gather_with(&folder, None, &places.added, &places.away));
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        let folder_error = std::fs::read_dir(&folder).err().map(|e| e.kind());
        let gone: Vec<PathBuf> = places.added.iter().filter(|p| !p.exists()).cloned().collect();
        let fp = (snapshot.scan.fingerprint(), folder_error, gone.clone());
        if force || last.as_ref() != Some(&fp) {
            let ark = ark_install::Ark::from_snapshot(snapshot.clone(), data.clone());
            let mut states = Vec::new();
            for kind in Kind::ALL {
                if cancelled.load(Ordering::Relaxed) {
                    return;
                }
                states.push((kind, ark.state(kind)));
            }
            let look = Found { snapshot, states, folder_error, places: places.clone(), gone, began };
            if found.send(look).is_err() {
                return;
            }
            last = Some(fp);
            crate::api::server::wake();
        }
        force = false;
        match ask.recv_timeout(RESCAN) {
            Ok(Ask::Rescan) => force = true,
            Ok(Ask::Folder(f)) => {
                folder = f;
                force = true;
            }
            Ok(Ask::Places(p)) => {
                places = p;
                force = true;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The folder looked in, if any.
    pub fn content_folder(&self) -> Option<PathBuf> {
        self.content.folder.clone().or_else(default_folder)
    }

    /// Look in `folder` from now on (the agent API, tests).
    pub fn set_content_folder(&mut self, folder: PathBuf) {
        self.imports.home_rows = None;
        self.content.found = None;
        self.content.folder = Some(folder.clone());
        self.content.scan_paused = false;
        self.content.rescanning = true;
        if let Some(w) = &self.content.watch
            && w.ask.send(Ask::Folder(folder)).is_err()
        {
            self.content.watch = None;
        }
    }

    /// Look in `places` too from now on.
    pub(super) fn set_content_places(&mut self, places: Places) {
        self.content.scan_paused = false;
        self.content.rescanning = true;
        if let Some(w) = &self.content.watch {
            let _ = w.ask.send(Ask::Places(places));
        }
    }

    /// Ask the worker to look at the folder again now (Games' **Look
    /// again**); its look replaces the last one when it lands.
    pub fn content_rescan(&mut self) {
        self.content.scan_paused = false;
        self.content.rescanning = self.content_folder().is_some();
        if let Some(w) = &self.content.watch {
            let _ = w.ask.send(Ask::Rescan);
        }
    }

    /// Discard the unread listing and keep the last complete one.
    pub(crate) fn cancel_content_scan(&mut self) {
        self.content.watch = None;
        self.content.rescanning = false;
        self.content.scan_paused = true;
        self.cancel_games_add();
        self.info("Game listing cancelled");
    }

    pub(crate) fn content_scan_paused(&self) -> bool {
        self.content.scan_paused
    }

    /// A look at the folder is on its way: the first one, or one asked for.
    pub fn content_scanning(&self) -> bool {
        !self.content.scan_paused && (self.content.rescanning || (self.content.found.is_none() && self.content_folder().is_some()))
    }

    /// Show `found` as the last look at the folder (tests).
    #[cfg(test)]
    pub(crate) fn set_content_for_test(&mut self, found: Found) {
        self.imports.home_rows = None;
        self.content.folder = Some(found.folder.clone());
        self.content.found = Some(Arc::new(found));
    }

    /// The last look at the folder; `None` until the first lands.
    pub fn content(&self) -> Option<&Found> {
        self.content.found.as_deref()
    }

    /// The same, held: what is made from a look is made again after the next.
    pub(super) fn content_look(&self) -> Option<Arc<Found>> {
        self.content.found.clone()
    }

    /// The install in flight.
    pub fn content_progress(&self) -> Option<Progress> {
        let p = self.content.install.as_ref()?;
        Some(p.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    /// The last install's source and outcome.
    pub fn content_last_install(&self) -> Option<&(String, Result<(), String>)> {
        self.games.tour.as_ref().and_then(|tour| tour.last_install.as_ref()).or(self.content.last.as_ref())
    }

    /// Between frames: start the worker the first time, take its looks, and
    /// look again once an install has ended.
    pub fn poll_content(&mut self) {
        if !self.content.scan_paused && self.content.watch.is_none()
            && let Some(folder) = self.content_folder()
        {
            let (ask_tx, ask_rx) = mpsc::channel();
            let (found_tx, found_rx) = mpsc::channel();
            let data = self.data_root();
            let places = self.games.places();
            let cancelled = Arc::new(AtomicBool::new(false));
            let worker = Arc::clone(&cancelled);
            let started = std::thread::Builder::new()
                .name("studio-content".into())
                .spawn(move || watch(folder, places, data, ask_rx, found_tx, worker));
            match started {
                Ok(_) => self.content.watch = Some(Watch { found: found_rx, ask: ask_tx, cancelled }),
                Err(e) => {
                    self.error(format!("content: could not start the folder scan: {e}"));
                    // Not again every frame.
                    self.content.rescanning = false;
                    self.content.scan_paused = true;
                }
            }
        }
        let mut landed = false;
        if let Some(w) = &self.content.watch {
            while let Ok(look) = w.found.try_recv() {
                // A look at the folder before a switch is dropped.
                if self.content.folder.as_ref().is_none_or(|f| *f == look.folder) && look.places == self.games.places() {
                    self.content.found = Some(Arc::new(look));
                    landed = true;
                }
            }
        }
        if landed {
            self.other_games.changed();
            self.imports.home_rows = None;
            self.content.rescanning = false;
            self.read_level_pictures();
            self.games_looked();
        }
        self.take_level_pictures();
        self.poll_games_look();
        self.poll_games_shared();
        self.poll_games_away();
        self.poll_games_keep();
        let ended = self.content.install.as_ref().and_then(|p| {
            let p = p.lock().unwrap_or_else(|e| e.into_inner());
            p.finished.clone().map(|r| (p.source.clone(), r))
        });
        if let Some((source, result)) = ended {
            self.imports_forget();
            self.sandbox_design.imported();
            self.content.install = None;
            let cancelled = result.as_ref().err().is_some_and(|why| why == ark_install::CANCELLED);
            let after = self.content.open_after.take();
            if let Some(open) = after {
                match &result {
                    Ok(_) => self.run_action(open.action()),
                    Err(_) if cancelled => {}
                    Err(why) => self.error(format!("{source}: the import failed ({why}), so the level did not open")),
                }
            }
            if cancelled {
                self.info("Conversion cancelled. Finished levels are kept");
            }
            self.other_games_installed(&source, result.as_ref().err().map(String::as_str));
            self.games_converted(&source, result.is_ok());
            self.content.last = Some((source, result.map(|_| ())));
            if let Some(w) = &self.content.watch {
                let _ = w.ask.send(Ask::Rescan);
            }
        }
        self.games_next();
    }

    /// Block until a look at the folder and every place of now lands, up to
    /// `timeout` (the agent API's `wait`, tests). Whether one is in.
    pub fn content_wait(&mut self, timeout: Duration) -> bool {
        self.poll_content();
        let places = self.games.places();
        if self.content.found.as_ref().is_some_and(|f| f.places == places) {
            return true;
        }
        let deadline = std::time::Instant::now() + timeout;
        while let Some(w) = &self.content.watch {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let Ok(look) = w.found.recv_timeout(left) else { return false };
            if self.content.folder.as_ref().is_none_or(|f| *f == look.folder) && look.places == places {
                self.content.found = Some(Arc::new(look));
                self.content.rescanning = false;
                self.other_games.changed();
                self.imports.home_rows = None;
                self.read_level_pictures();
                self.games_looked();
                self.poll_content();
                return true;
            }
        }
        false
    }

    /// Start reading every level's name and picture from the games' own
    /// files, on a thread of its own (the last reader's results are
    /// dropped).
    fn read_level_pictures(&mut self) {
        let Some(found) = self.content.found.clone() else { return };
        let data = self.data_root();
        let (tx, rx) = mpsc::channel();
        self.content.seen_in = Some(rx);
        let _ = std::thread::Builder::new().name("studio-level-pictures".into()).spawn(move || {
            let registry = super::level_catalog::registry();
            for source in &found.levels {
                // The game's own menu comes first, read from the source's
                // menu map (Halo 1's `ui.map`, Halo 2's `mainmenu.map`) or
                // the level itself, whether or not it is open or imported.
                let mut menu = super::map_cards::source_levels(source);
                let there = source.path.exists();
                for level in &source.levels {
                    let mut seen = menu.remove(&level.stem.to_ascii_lowercase()).unwrap_or_default();
                    seen.picture = seen.picture.or_else(|| {
                        let bytes = registry.picture(source, &level.stem, &data)?;
                        let (w, h, rgba) = content::map_list::decode_image(&bytes).ok()?;
                        super::map_cards::picture(u32::try_from(w).ok()?, u32::try_from(h).ok()?, rgba)
                    });
                    if tx.send(Read { game: source.game, path: source.path.clone(), map: level.stem.clone(), seen, there }).is_err() {
                        return;
                    }
                }
            }
        });
    }

    fn take_level_pictures(&mut self) {
        let Some(rx) = self.content.seen_in.take() else { return };
        loop {
            match rx.try_recv() {
                Ok(read) => self.content.see(read),
                Err(TryRecvError::Empty) => {
                    self.content.seen_in = Some(rx);
                    return;
                }
                Err(TryRecvError::Disconnected) => break,
            }
        }
        self.keep_level_names();
    }

    /// Level `stem` of the source at `path`: its picture from its game's
    /// own files, once read.
    pub fn level_picture(&self, path: &Path, stem: &str) -> Option<&Arc<Picture>> {
        self.content.pictures.get(&(path.to_path_buf(), stem.to_owned()))?.as_ref()
    }

    /// Goes up as the names in the games' own files are read
    /// (`app::level_names`).
    pub(super) fn levels_named(&self) -> u64 {
        self.content.names.rev()
    }

    /// Wait for the reader of names and pictures to finish (tests).
    #[cfg(test)]
    pub(crate) fn wait_level_pictures(&mut self) {
        let Some(rx) = self.content.seen_in.take() else { return };
        while let Ok(read) = rx.recv() {
            self.content.see(read);
        }
        self.keep_level_names();
    }

    /// The games' files say `seen` of level `stem` of the source at `path`
    /// (tests).
    #[cfg(test)]
    pub(crate) fn level_seen_for_test(&mut self, path: &Path, stem: &str, seen: Seen) {
        let look = self.content().expect("a look at the sources");
        let game = look.scan.sources.iter().find(|s| s.path == path).expect("a source").kind.game().key();
        self.content.see(Read { game, path: path.to_path_buf(), map: stem.to_owned(), seen, there: true });
        self.keep_level_names();
    }

    /// The source `id` names: a [`source_id`], or a kind's slug when the
    /// folder holds one source of that kind.
    pub fn content_source(&self, id: &str) -> Result<Source, String> {
        let found = self.content().ok_or("the disc folder has not been read yet")?;
        if let Some(s) = found.scan.sources.iter().find(|s| source_id(s) == id) {
            return Ok(s.clone());
        }
        let kind = Kind::from_slug(id).ok_or_else(|| format!("no source {id} in {}", found.folder.display()))?;
        let mut of = found.scan.sources.iter().filter(|s| s.kind == kind);
        match (of.next(), of.next()) {
            (Some(s), None) => Ok(s.clone()),
            (None, _) => Err(format!("{} holds no {}", found.folder.display(), kind.label())),
            (Some(_), Some(_)) => Err(format!("{} holds more than one {}: name it by id", found.folder.display(), kind.label())),
        }
    }

    /// State shared by Home, the level catalog and the agent API.
    pub fn content_state(&self, s: &Source) -> &'static str {
        self.content_state_of(s.kind, &source_id(s))
    }

    /// A kind's state for a source id, as [`App::content_state`] words it.
    pub(super) fn content_state_of(&self, kind: Kind, id: &str) -> &'static str {
        if kind.status() == Status::Unsupported {
            return "unsupported";
        }
        if self.content_progress().is_some_and(|p| p.source == id) {
            return "installing";
        }
        match self.content().map(|f| f.install_state(kind)) {
            Some(Install::Failed) => "probe_failed",
            Some(Install::Stale) => "stale",
            Some(Install::UpToDate) => "installed",
            _ => "new",
        }
    }

    /// Install `id` as a console job; its id. Refused while another install
    /// runs, for a source not supported or already up to date.
    pub fn content_install(&mut self, id: &str) -> Result<u64, String> {
        self.content_install_with(id, &What::rest())
    }

    /// [`Self::content_install`] for `what` of it. All of it again, or some
    /// of its levels, is also done with a source that is up to date.
    pub fn content_install_with(&mut self, id: &str, what: &What) -> Result<u64, String> {
        self.content_check(id, what)?;
        let mut params = json!({"source": id});
        if what.again {
            params["force"] = json!("true");
        }
        if !what.levels.is_empty() {
            params["levels"] = json!(what.levels.iter().cloned().collect::<Vec<_>>().join(","));
        }
        self.start_job(super::jobs::INSTALL_CONTENT, &params)
    }

    /// Why `what` of `id` cannot install now, if it cannot; else the source.
    fn content_check(&self, id: &str, what: &What) -> Result<Source, String> {
        if let Some(p) = self.content_progress() {
            return Err(format!("{} is installing (job {})", p.source, p.job));
        }
        if let Some(why) = self.games_store_off() {
            return Err(why);
        }
        let s = self.content_source(id)?;
        if s.kind.status() == Status::Unsupported {
            return Err(format!("{}: not supported yet", s.kind.label()));
        }
        if s.kind == Kind::Halo1Pc {
            return Err(opens(s.kind).unwrap_err().to_owned());
        }
        if !what.levels.is_empty() && !by_level(s.kind) {
            return Err(format!("{} is converted whole, not level by level", s.kind.label()));
        }
        if let Some(none) = what.levels.iter().find(|l| !s.maps.iter().any(|m| holds(&s, m, l))) {
            return Err(format!("{} holds no level {none}", s.kind.label()));
        }
        if *what == What::rest() && self.content_state(&s) == "installed" {
            return Err(format!("{} is installed and up to date", s.kind.label()));
        }
        Ok(s)
    }

    /// Start the install job's work (`jobs::start_job`): the source, the
    /// folder and data root it installs into, and the progress it shares.
    pub(super) fn begin_content_install(
        &mut self,
        id: &str,
        job: u64,
        what: &What,
    ) -> Result<(Source, Arc<Snapshot>, PathBuf, Arc<Mutex<Progress>>), String> {
        let s = self.content_check(id, what)?;
        let snapshot = self.content().map(|f| f.snapshot.clone()).ok_or("the disc folder has not been read yet")?;
        let progress = Arc::new(Mutex::new(Progress {
            todo: self.games_todo(&source_id(&s), what),
            source: source_id(&s),
            job,
            ..Progress::default()
        }));
        self.imports.home_rows = None;
        self.content.install = Some(Arc::clone(&progress));
        self.content.last = None;
        Ok((s, snapshot, self.data_root(), progress))
    }

    /// `content.sources`: the folder, its sources with their state and
    /// maps, and the files no kind matched.
    pub fn content_json(&self) -> Value {
        let Some(found) = self.content() else {
            return json!({
                "folder": self.content_folder(),
                "scanning": self.content_scanning(),
                "sources": [],
                "unknown": [],
            });
        };
        let sources: Vec<Value> = found
            .scan
            .sources
            .iter()
            .map(|s| {
                let progress = self.content_progress().filter(|p| p.source == source_id(s));
                json!({
                    "id": source_id(s),
                    "kind": s.kind.slug(),
                    "label": s.kind.label(),
                    "game": s.kind.game().label(),
                    "path": s.path,
                    "bytes": s.bytes,
                    "maps": s.maps,
                    "state": self.content_state(s),
                    "opens": opens(s.kind).is_ok(),
                    "why_not": opens(s.kind).err(),
                    "job": progress.as_ref().map(|p| p.job),
                    "progress": progress.as_ref().map(|p| json!({"done": p.done, "total": p.total, "line": p.line})),
                })
            })
            .collect();
        let unknown: Vec<Value> = found
            .scan
            .unknown
            .iter()
            .map(|u| json!({"path": u.path, "reason": u.reason}))
            .collect();
        json!({
            "folder": found.folder,
            "scanning": self.content_scanning(),
            "fingerprint": format!("{:016x}", found.scan.fingerprint()),
            "sources": sources,
            "unknown": unknown,
            "last_install": self.content.last.as_ref().map(|(s, r)| json!({"source": s, "ok": r.is_ok(), "error": r.as_ref().err()})),
        })
    }

    /// Open `map` of the source at `path` (Home's content cards): the
    /// source is opened first when it is not the open one; a Map Pack map
    /// opens over the folder's Halo 2 disc.
    pub(super) fn open_content(&mut self, kind: Kind, path: &Path, map: &str) {
        if let Err(why) = opens(kind) {
            self.error(format!("{map}: {why}"));
            return;
        }
        let after = || Action::OpenContent { kind, path: path.to_owned(), map: map.to_owned() };
        match kind {
            Kind::Halo1Xbox | Kind::Halo1Ce => {
                if self.halo1_source().is_none_or(|s| s.path() != path) {
                    if self.open_source_before(path, after(), Expected::Halo1) { return; }
                }
                let name = self.halo1_maps().iter().find(|m| m.eq_ignore_ascii_case(map)).cloned();
                match name {
                    Some(name) => self.run_action(Action::SelectHalo1Map(name)),
                    None => self.error(format!("{} has no map {map}", path.display())),
                }
            }
            Kind::Halo3Xbox | Kind::Halo3XboxDlc => match store_levels::store_game(kind) {
                Some(game) => self.open_store_level(game, map),
                None => self.error(format!("{map}: not a store level")),
            },
            Kind::MapPack => {
                if self.source().is_none() {
                    let disc = self.content().and_then(|f| {
                        f.scan.sources.iter().find(|s| s.kind == Kind::Halo2Xbox).map(|s| s.path.clone())
                    });
                    match disc {
                        Some(disc) => {
                            if self.open_source_before(&disc, after(), Expected::Halo2) { return; }
                        }
                        None => {
                            self.error("a Map Pack map reads the Halo 2 disc's shared maps: put the disc in the folder");
                            return;
                        }
                    }
                }
                if self.mappack().is_none_or(|p| p.path() != path) {
                    if self.open_source_before(path, after(), Expected::Pack) { return; }
                }
                self.run_action(Action::OpenMapPack(map.to_owned()));
            }
            _ => {
                if self.source().is_none_or(|s| s.path() != path) {
                    if self.open_source_before(path, after(), Expected::Halo2) { return; }
                }
                let name = self.maps.iter().find(|m| m.eq_ignore_ascii_case(map)).cloned();
                match name {
                    Some(name) => self.run_action(Action::SelectMap(name)),
                    None => self.error(format!("{} has no map {map}", path.display())),
                }
            }
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The tag store's levels: the game's own builder unless a test gave
    /// another.
    pub fn store_levels(&self) -> Arc<dyn StoreLevels> {
        self.content.store.clone().unwrap_or_else(|| Arc::new(FromStore))
    }

    /// Use `levels` for the tag store's levels (tests).
    #[cfg(test)]
    pub(crate) fn set_store_levels(&mut self, levels: Arc<dyn StoreLevels>) {
        self.content.store = Some(levels);
    }

    /// [`Self::set_content_for_test`] with a worker that stays silent, so a
    /// drawn page keeps `found` (shot tests).
    #[cfg(test)]
    pub(crate) fn set_content_for_shot(&mut self, found: Found) {
        let (ask, _) = mpsc::channel();
        let (_, look) = mpsc::channel();
        self.content.watch = Some(Watch { found: look, ask, cancelled: Arc::default() });
        self.set_content_for_test(found);
    }

    /// Observe the real rescan requests without reading a fixture from disk.
    #[cfg(test)]
    pub(crate) fn listen_for_rescan(&mut self) -> impl Fn() -> bool + use<> {
        let (ask, requests) = mpsc::channel();
        let (_, found) = mpsc::channel();
        self.content.watch = Some(Watch { found, ask, cancelled: Arc::default() });
        move || matches!(requests.try_recv(), Ok(Ask::Rescan))
    }

    /// Which level an install in flight says it is on (tests).
    #[cfg(test)]
    pub(crate) fn install_line_for_test(&mut self, line: &str) {
        if let Some(p) = &self.content.install {
            p.lock().unwrap().line = line.to_owned();
        }
    }

    /// An install of `source` in flight (`finished` None) or just ended with
    /// `finished` (tests).
    #[cfg(test)]
    pub(crate) fn install_for_test(&mut self, source: &str, finished: Option<Result<Vec<String>, String>>) {
        self.content.install = Some(Arc::new(Mutex::new(Progress { source: source.to_owned(), finished, ..Progress::default() })));
    }

    /// Whether the tag store holds `game`'s level `stem`.
    pub fn store_holds(&self, game: h1_store::key::Game, stem: &str) -> bool {
        self.store_levels().holds(&self.data_root(), game, stem)
    }

    /// Open the level of the tag store the game plays: built from the store
    /// as the game builds it, on the open's worker, and read as a Halo 2
    /// map. It stands on the Halo 2 disc's shared maps, so that disc opens
    /// first when no Halo 2 source is open.
    pub(super) fn open_store_level(&mut self, game: h1_store::key::Game, stem: &str) {
        let name = store_levels::label(game);
        if !self.store_holds(game, stem) {
            return self.error(format!("{name} {stem} is not imported yet: use its Import card"));
        }
        if self.source().is_none() {
            let disc = self.content().and_then(|f| {
                f.scan.sources.iter().find(|s| s.kind == Kind::Halo2Xbox).map(|s| s.path.clone())
            });
            match disc {
                Some(disc) => {
                    let after = Action::OpenStoreLevel { game, map: stem.to_owned() };
                    if self.open_source_before(&disc, after, Expected::Halo2) { return; }
                }
                None => {
                    return self.error(format!(
                        "{name} {stem} is built on Halo 2's shared maps: put the Halo 2 disc in the content folder"
                    ));
                }
            }
        }
        let anchor = self
            .source()
            .and_then(|s| s.location("shared").ok())
            .map(|(path, region)| scenario_edit::MapSource::region(path, region));
        let Some(anchor) = anchor else {
            return self.error(format!("{name} {stem}: the open Halo 2 source has no shared map to build on"));
        };
        let open = super::loading::Open::Store { game, stem: stem.to_owned() };
        let prep = super::loading::Prep::Store { data: self.data_root(), levels: self.store_levels(), anchor };
        self.start_open(open, prep);
    }

    /// Open `open` once the install just started ends (a level card of a
    /// source not imported yet).
    pub fn open_after_install(&mut self, open: OpenWith) {
        self.content.open_after = Some(open);
    }
}

