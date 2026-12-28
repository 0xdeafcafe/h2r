//! The desktop workspace checkpoint and the held session on Home.
//! See docs/apps/studio/update.md and docs/apps/studio/home.md.

use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{Value, json};

use super::frame::{Chain, Drawer, Link, PanelLayout, Scope};
use super::graph::Address;
use super::{Action, App, ToolKind};

mod history;
mod runtime;
mod store;
mod world;

pub(crate) use runtime::RestartState;
pub use store::RestartWriter;
use runtime::RunMarker;

const SESSION: &str = "session.json";
const SESSION_LAST_GOOD: &str = "session.last-good.json";
/// The session a Start safe set aside, kept until Home reopens it
/// ([`App::reopen_before_safe_start`]).
const BEFORE_SAFE_START: &str = "session.before-safe-start.json";
/// Written at the start of a window run and removed at its clean exit: one
/// that is left means the run did not end.
const RUNNING: &str = "running.marker";

/// A safe start on offer after a run that did not end: Home over the
/// default layout, no game launched, and the session the crashed run left
/// held back ([`HeldSession`]) until it is asked for
/// ([`App::restore_after_crash`]).
#[derive(Debug, Default)]
pub struct SafeStart {
    /// A session is held for Restore.
    pub(super) held: bool,
}

impl SafeStart {
    /// The offer as `session.status` answers it: whether a session is
    /// held for Restore.
    pub fn json(&self) -> Value {
        json!({ "held": self.held })
    }
}

/// The last session, read at an ordinary start and held for Home's
/// Continue. Nothing of it applies until Continue's check passes.
#[derive(Debug)]
pub struct HeldSession {
    pub(super) snapshot: Value,
    /// Continue applied it and its level is still opening
    /// ([`App::settle_continue`]).
    pub(super) continuing: bool,
    /// The last Continue did not reopen it: why, for Home.
    pub(super) failed: Option<String>,
}

/// What Continue would reopen, and whether it checks out
/// ([`App::continue_check`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContinuePlan {
    /// The source the session had open.
    pub source: Option<PathBuf>,
    /// The level (map name) it had open.
    pub level: Option<String>,
    /// The package entry it had open, by key.
    pub package: Option<String>,
    /// The Tags repository was in front.
    pub repository: bool,
    /// The tool it showed.
    pub tool: Option<String>,
    /// Levels with a remembered tab.
    pub tabs: usize,
    /// The last run did not end (a safe start is on offer).
    pub interrupted: bool,
    /// Why Continue is off: what the session needs that is gone.
    pub blockers: Vec<String>,
    /// Parts that will not come back, said so rather than advertised.
    pub left_out: Vec<String>,
    /// How far the level was checked before it opens.
    pub level_check: LevelCheck,
}

/// Whether the saved source names `map` without opening it: a folder of
/// maps by its `.map` files, a loose map by its own name or a `.map` beside
/// it (as `MapSource::location` finds them). A disc image is not read here,
/// so it names nothing.
fn source_lists(source: &Path, map: &str) -> bool {
    let want = map.strip_suffix(".map").unwrap_or(map);
    if source.is_dir() {
        return editor_core::source::folder_entries(source).iter().any(|(name, _)| name.eq_ignore_ascii_case(want));
    }
    if source.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")) {
        return source.file_stem().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(want))
            || source.parent().is_some_and(|dir| dir.join(format!("{want}.map")).is_file());
    }
    false
}

/// How far [`App::continue_check`] checked the saved level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LevelCheck {
    /// No level to check (a package, the repository or a layout).
    #[default]
    None,
    /// Found in the saved source's list of maps (the source open, a
    /// folder of maps or a loose map), the Map Pack or the tag store.
    Found,
    /// Only the source was found: a disc image, or a folder whose list does
    /// not name it. The level is checked when it opens.
    Unchecked,
}

impl LevelCheck {
    pub fn id(self) -> &'static str {
        match self {
            LevelCheck::None => "none",
            LevelCheck::Found => "found",
            LevelCheck::Unchecked => "unchecked",
        }
    }
}

impl ContinuePlan {
    /// Continue may run.
    pub fn ok(&self) -> bool {
        self.blockers.is_empty()
    }

    /// Home's line for a plan that checks out, and whether all it
    /// reopens was checked. "Checked" is said only when the level was found
    /// ([`LevelCheck::Found`]); with only its source found, the line says
    /// so and that the level is checked when it opens.
    pub fn check_line(&self) -> (bool, String) {
        match (self.level_check, &self.level) {
            (LevelCheck::Unchecked, Some(level)) => {
                let found = match self.source.as_deref() {
                    Some(source) if source.is_dir() => "Found its folder; ",
                    Some(_) => "Found its source; ",
                    None => "",
                };
                (false, format!("{found}{level} is checked when it opens. No game starts."))
            }
            _ => (true, "Checked: everything it reopens is there. No game starts.".to_owned()),
        }
    }

    /// Continue opens something past the layout: a level, a package or the
    /// repository.
    pub fn opens(&self) -> bool {
        self.level.is_some() || self.package.is_some() || self.repository
    }

    /// The card's title: the package, the level, the repository, else the tool.
    pub fn title(&self) -> String {
        if let Some(key) = &self.package {
            return key.clone();
        }
        if let Some(level) = &self.level {
            return level.clone();
        }
        if self.repository {
            return "Tags".to_owned();
        }
        self.tool.clone().unwrap_or_else(|| "The last layout".to_owned())
    }

    /// One line of what comes back: source, tool and level tabs.
    pub fn line(&self) -> String {
        let mut parts = Vec::new();
        if let Some(source) = &self.source {
            parts.push(source.file_name().map_or_else(|| source.display().to_string(), |n| n.to_string_lossy().into_owned()));
        }
        if let Some(tool) = &self.tool {
            parts.push(tool.clone());
        }
        if self.tabs > 0 {
            parts.push(super::frame::plural(self.tabs, "level tab", "level tabs"));
        }
        parts.push("layout".to_owned());
        parts.join(" \u{b7} ")
    }

    /// As `get_started.read` answers it.
    pub fn json(&self) -> Value {
        json!({
            "title": self.title(),
            "line": self.line(),
            "source": self.source.as_ref().map(|p| p.display().to_string()),
            "level": self.level,
            "package": self.package,
            "repository": self.repository,
            "tool": self.tool,
            "tabs": self.tabs,
            "interrupted": self.interrupted,
            "ok": self.ok(),
            "blockers": self.blockers,
            "left_out": self.left_out,
            "level_check": self.level_check.id(),
        })
    }
}


impl App {
    /// Replace the recovery offer during an isolated drawing capture.
    pub(crate) fn tour_home_session(&mut self, snapshot: Value, interrupted: bool) -> (Option<HeldSession>, Option<SafeStart>) {
        let held = HeldSession { snapshot, continuing: false, failed: None };
        let session = self.frame.held_session.replace(held);
        let offer = std::mem::replace(&mut self.frame.safe_start, interrupted.then_some(SafeStart { held: true }));
        (session, offer)
    }

    /// The source, level and chain, as a restart keeps them.
    pub fn restore_snapshot(&self) -> Value {
        let links: Vec<Value> = self
            .frame
            .chain
            .links
            .iter()
            .map(|link| world::link(self, link))
            .collect();
        let mut snapshot = json!({
            "source": self.source().map(|s| s.path().display().to_string()),
            "map": self.loaded,
            "halo1_source": self.halo1_source().map(|s| s.path().display().to_string()),
            "halo1_map": self.loaded_halo1(),
            "mappack": self.mappack().map(|s| s.path().display().to_string()),
            "evolved": self.loaded_evolved().map(|(path, name)| (path.display().to_string(), name)),
            "store_level": self.session.is_derived() && self.session.source().is_some_and(|s| s.is_store()),
            "package": self.opened_package,
            "tool": self.tool.title(),
            "split": self.bench_share.json(),
            "level_tabs": self.frame.level_tabs.iter().map(|(key, tab)| (key.clone(), json!(tab.id()))).collect::<serde_json::Map<_, _>>(),
            "panel": self.frame.panel.snapshot(),
            "dock": self.frame.dock.snapshot(),
            "panes": self.frame.panes.snapshot(),
            "library": self.frame.library.snapshot(),
            "widths": self.frame.widths.snapshot(),
            "tags_home": self.frame.tags_home.snapshot(),
            "home": self.home_front(),
            "repository": self.tool == ToolKind::Tags && self.on_repository() && !self.home_front(),
            "aside_folded": self.frame.aside_folded,
            "world_beside": self.frame.world_beside,
            "split_view": self.split().map(|split| json!({
                "page": self.page_key(split.page), "side": split.side.id(), "share": split.share
            })),
            "drawer": self.frame.drawer.map(Drawer::id),
            "assistant": {"shown": self.assistant.shown, "out": self.frame.assistant.out},
            "cinematic_draft": self.cinematic_drafts.active.as_ref().map(|draft| draft.id),
            "game_window": self.game_window.snapshot(),
            "chain": {"cursor": self.frame.chain.cursor, "links": links},
        });
        snapshot["documents"] = self.restart_documents();
        snapshot["world"] = json!(world::save(self));
        snapshot["history"] = history::save(self);
        snapshot
    }

    /// Where the session and its companions live: `<data>/studio/`.
    pub fn session_dir(&self) -> PathBuf {
        self.data_root().join("studio")
    }

    /// Read the session: `session.json`, else the last good copy when it is
    /// not readable JSON. `None` when neither exists. A damaged file is
    /// logged and the copy used.
    fn read_session(&mut self) -> Option<Value> {
        let dir = self.session_dir();
        let parse = |name: &str| -> Result<Option<Value>, String> {
            match std::fs::read(dir.join(name)) {
                Ok(bytes) => store::decode(&bytes).map(Some),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        };
        match parse(SESSION) {
            Ok(found) => found,
            Err(why) => match parse(SESSION_LAST_GOOD) {
                Ok(Some(good)) => {
                    self.error(format!("ick session was damaged ({why}); the last good copy was used"));
                    Some(good)
                }
                _ => {
                    self.error(format!("ick session was not restored: {why}"));
                    None
                }
            },
        }
    }

    /// An ordinary start: read the last session and hold it for Home's Continue. Nothing is applied: Home shows over the
    /// default layout and no game starts. With a safe start offered
    /// ([`Self::begin_run`]) the held session is also the one
    /// [`Self::restore_after_crash`] applies.
    pub fn load_session_snapshot(&mut self) {
        let snapshot = self.read_session();
        if let Some(offer) = self.frame.safe_start.as_mut() {
            offer.held = snapshot.is_some();
        }
        self.frame.held_session = snapshot.map(|snapshot| HeldSession { snapshot, continuing: false, failed: None });
        self.show_home();
    }

    /// After [`Self::load_session_snapshot`], with Home turned off
    /// ([`super::frame::Frame::start_hidden`]): carry on with the last
    /// session at once. Home shows all the same after a run that
    /// did not end, and when the session does not check out. Whether it was
    /// opened.
    pub fn open_last_session(&mut self) -> bool {
        self.frame.start_hidden
            && self.frame.safe_start.is_none()
            && self.continue_check().is_some_and(|plan| plan.ok() && plan.opens())
            && self.continue_session().is_ok()
    }

    /// What the held session had open: each link's place in its chain, its
    /// address and its lens.
    pub fn held_links(&self) -> Vec<(usize, Address, String)> {
        let Some(held) = self.frame.held_session.as_ref() else { return Vec::new() };
        let links = chain_from(&held.snapshot["chain"]).map(|c| c.links).unwrap_or_default();
        links.into_iter().enumerate().map(|(n, l)| (n, l.address, l.lens)).collect()
    }

    /// [`Self::continue_session`] with link `at` of [`Self::held_links`] in
    /// front.
    pub fn continue_at(&mut self, at: usize) -> Result<ContinuePlan, String> {
        if self.held_links().len() <= at {
            return Err("The last session did not have that open.".to_owned());
        }
        if let Some(held) = self.frame.held_session.as_mut() {
            held.snapshot["chain"]["cursor"] = json!(at);
        }
        self.continue_session()
    }

    /// The user has opened something of their own since the start: a
    /// level, a package, a Halo 1 map, the repository or a document. The
    /// held session is then no longer the one to keep.
    fn moved_on(&self) -> bool {
        self.loaded.is_some()
            || self.opened_package.is_some()
            || self.loaded_halo1().is_some()
            || self.front_doc().is_some()
    }

    /// A session is held and nothing has replaced it: the one on disk stays.
    fn holding_session(&self) -> bool {
        self.frame.held_session.is_some() && !self.moved_on()
    }

    /// What Continue would reopen and whether it checks out; `None` when
    /// no session is held. Blockers are what the session needs that is gone
    /// (its source, its level, its package, a readable file); parts that
    /// cannot come back are left out and named.
    pub fn continue_check(&self) -> Option<ContinuePlan> {
        let held = self.frame.held_session.as_ref()?;
        let snap = &held.snapshot;
        let mut plan = ContinuePlan { interrupted: self.frame.safe_start.is_some(), ..ContinuePlan::default() };
        if !snap.is_object() {
            plan.blockers.push("The saved session is not readable.".to_owned());
            return Some(plan);
        }
        plan.source = snap["source"].as_str().map(PathBuf::from);
        plan.package = snap["package"].as_str().map(str::to_owned);
        plan.level = snap["map"].as_str().map(str::to_owned).filter(|_| plan.package.is_none());
        plan.repository = snap["repository"].as_bool().unwrap_or_default();
        plan.tabs = snap["level_tabs"].as_object().map_or(0, serde_json::Map::len);
        match snap["tool"].as_str() {
            Some(title) if ToolKind::ALL.iter().any(|t| t.title() == title) => plan.tool = Some(title.to_owned()),
            Some(title) => plan.left_out.push(format!("The {title} tool, which this ick does not have.")),
            None => {}
        }
        if let Some(source) = &plan.source
            && !source.exists()
        {
            plan.blockers.push(format!("Its source is gone: {}.", source.display()));
        }
        if let Some(key) = &plan.package
            && !self.packages().iter().any(|p| &p.key() == key)
        {
            plan.blockers.push(format!("Its package {key} is no longer in the data folder."));
        }
        if let Some(map) = &plan.level {
            let store = snap["store_level"].as_bool().unwrap_or_default();
            let split = h1_store::key::split_map_name(map);
            let open_source = self.source().filter(|s| Some(s.path()) == plan.source.as_deref());
            plan.level_check = LevelCheck::Unchecked;
            if store {
                if let Some((game, stem)) = split {
                    if self.store_holds(game, stem) {
                        plan.level_check = LevelCheck::Found;
                    } else {
                        plan.blockers.push(format!("{map} is no longer in the tag store: import its source again."));
                    }
                }
            } else if let Some(source) = open_source {
                if source.location(map).is_ok() || self.is_mappack_map(map) {
                    plan.level_check = LevelCheck::Found;
                } else {
                    plan.blockers.push(format!("{map} is no longer in {}.", source.path().display()));
                }
            } else if plan.source.as_deref().is_some_and(|s| source_lists(s, map)) {
                // Not open (a fresh start): the folder's own list of maps.
                plan.level_check = LevelCheck::Found;
            }
        }
        if let Err(why) = chain_from(&snap["chain"]) {
            plan.left_out.push(format!("The navigation history ({why})."));
        }
        if let Some(id) = snap["cinematic_draft"].as_u64() {
            let kept = super::cinematic_drafts::saved(&self.data_root()).is_ok_and(|drafts| drafts.iter().any(|d| d.id == id));
            if !kept {
                plan.left_out.push("The cinematic draft, which is no longer saved.".to_owned());
            }
        }
        if snap["game_window"]["placement"].as_str() == Some("window") {
            plan.left_out.push("The game's own window: press Play to start the game.".to_owned());
        }
        Some(plan)
    }

    /// Home's Continue: check the held session, then apply it. The
    /// game is never started and its own window never reopened. Refused,
    /// with the check's blockers, when it does not check out; the session
    /// stays held either way until its level lands ([`Self::settle_continue`]).
    pub fn continue_session(&mut self) -> Result<ContinuePlan, String> {
        let plan = self.continue_check().ok_or("No session is held: there is nothing to continue.")?;
        if !plan.ok() {
            return Err(plan.blockers.join(" "));
        }
        let held = self.frame.held_session.as_mut().expect("checked above");
        held.failed = None;
        let mut snapshot = held.snapshot.clone();
        // A game launch is never replayed: the frame stays, the pop-out goes.
        if let Some(window) = snapshot["game_window"].as_object_mut() {
            window.remove("placement");
        }
        self.frame.safe_start = None;
        self.apply_restore(&snapshot);
        if plan.opens() && !plan.repository {
            self.leave_home();
            if let Some(held) = self.frame.held_session.as_mut() {
                held.continuing = true;
            }
        } else {
            self.frame.held_session = None;
        }
        Ok(plan)
    }

    /// Between frames. A safe start the user moved on from, or with nothing
    /// held, is withdrawn. After a Continue, once nothing is opening, a level
    /// that landed ends the held session; one that did not brings Home back with why, the session still held and on disk. True when
    /// it changed what shows.
    pub fn settle_continue(&mut self) -> bool {
        // A safe start the user moved on from, or one with nothing to
        // restore, is answered: the offer goes.
        if self.frame.safe_start.is_some() && !self.holding_session() {
            self.frame.safe_start = None;
            if self.frame.held_session.as_ref().is_none_or(|held| !held.continuing) {
                self.frame.held_session = None;
                return true;
            }
        }
        let Some(held) = self.frame.held_session.as_ref() else { return false };
        if !held.continuing || self.loads.busy() || self.pending().is_some() {
            return false;
        }
        if self.moved_on() {
            self.frame.held_session = None;
            return false;
        }
        let held = self.frame.held_session.as_mut().expect("checked above");
        held.continuing = false;
        held.failed = Some("The last session did not reopen. The log says why; press Carry on to try again, or open something else.".to_owned());
        self.show_home();
        true
    }

    /// Why the last Continue did not reopen the session, while it is held.
    pub fn continue_failed(&self) -> Option<&str> {
        self.frame.held_session.as_ref()?.failed.as_deref()
    }

    /// Home's Forget: drop the held session; the next clean close
    /// writes over it.
    pub fn forget_held_session(&mut self) {
        self.frame.held_session = None;
    }

    /// Write the session atomically (a temporary file, then a rename) and
    /// keep the one it replaces, when readable, as `session.last-good.json`.
    /// While a held session (a safe start's included) has not been replaced
    /// by something the user opened, the session on disk stays as it is.
    /// Saving is never off otherwise: a safe start with nothing held, or one
    /// the user moved on from, saves as any run does.
    pub fn save_session_snapshot(&self) -> std::io::Result<()> {
        if self.holding_session() {
            return Ok(());
        }
        let dir = self.session_dir();
        if let Ok(old) = std::fs::read(dir.join(SESSION))
            && store::decode(&old).is_ok()
        {
            content::store::write_atomic(&dir.join(SESSION_LAST_GOOD), &old)?;
        }
        content::store::write_atomic(&dir.join(SESSION), self.restore_snapshot().to_string().as_bytes())
    }

    /// The start of a window run: a marker left by a run that did not end
    /// (and whose process is gone) offers a safe start when `offer` (the
    /// session would load), then the marker is written for this run.
    /// [`Self::end_run`] removes it on a clean exit.
    pub fn begin_run(&mut self, offer: bool) {
        let path = self.session_dir().join(RUNNING);
        let left = std::fs::read_to_string(&path).ok().map(|text| read_marker(&text));
        let other_alive = left.is_some_and(|m| m.pid != 0 && m.pid != std::process::id() && host_shell::process::alive(m.pid));
        if left.is_some() && !other_alive && offer {
            self.frame.safe_start = Some(SafeStart::default());
        }
        self.restart_marker(left.filter(|_| !other_alive), !other_alive);
        if !other_alive {
            let marker = RunMarker { pid: std::process::id(), record: None, failures: 0 };
            if let Err(why) = content::store::write_atomic(&path, json!(marker).to_string().as_bytes()) {
                self.error(format!("ick could not write its run marker: {why}"));
            }
        }
        // A journal the last run left is set aside for recovery, and this
        // run's unsaved text is journaled (`draft_journal`).
        if !other_alive {
            self.start_draft_journal();
        }
    }

    /// A clean exit: remove this run's marker.
    pub fn end_run(&self) {
        let path = self.session_dir().join(RUNNING);
        let mine = std::fs::read_to_string(&path).is_ok_and(|t| read_marker(&t).pid == std::process::id());
        if mine {
            let _ = std::fs::remove_file(path);
        }
    }

    /// The safe start is taken: the default layout stays and no game is
    /// launched. The session written at exit replaces the saved one, which
    /// stays as `session.last-good.json`. The held session is also set
    /// aside as `session.before-safe-start.json`, which Home offers
    /// to reopen ([`Self::before_safe_start`]).
    pub fn keep_safe_start(&mut self) {
        if let Some(snapshot) = self.frame.held_session.as_ref().map(|held| held.snapshot.to_string()) {
            let path = self.session_dir().join(BEFORE_SAFE_START);
            if let Err(why) = content::store::write_atomic(&path, snapshot.as_bytes()) {
                self.error(format!("The session before Start safe was not kept: {why}"));
            }
        }
        self.frame.safe_start = None;
        self.frame.held_session = None;
    }

    /// When the session a Start safe set aside was written, in Unix seconds,
    /// while it is kept and no session is held: Home offers it.
    pub fn before_safe_start(&self) -> Option<u64> {
        if self.frame.held_session.is_some() {
            return None;
        }
        let modified = std::fs::metadata(self.session_dir().join(BEFORE_SAFE_START)).ok()?.modified().ok()?;
        modified.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
    }

    /// Hold the session a Start safe set aside again, for Home's
    /// Continue (checked as any held session is); its file goes.
    pub fn reopen_before_safe_start(&mut self) -> Result<(), String> {
        let path = self.session_dir().join(BEFORE_SAFE_START);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let snapshot = store::decode(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        self.frame.held_session = Some(HeldSession { snapshot, continuing: false, failed: None });
        let _ = std::fs::remove_file(&path);
        Ok(())
    }

    /// Home's Forget for the session a Start safe set aside.
    pub fn forget_before_safe_start(&mut self) {
        let _ = std::fs::remove_file(self.session_dir().join(BEFORE_SAFE_START));
    }

    /// The safe start is declined: Continue the session the crashed run
    /// left, checked as Home's Continue is. True when a session was
    /// applied; refused, the offer still open, when it does not check out.
    pub fn restore_after_crash(&mut self) -> Result<bool, String> {
        if self.frame.safe_start.is_none() {
            return Ok(false);
        }
        if self.frame.held_session.is_none() {
            self.frame.safe_start = None;
            return Ok(false);
        }
        self.continue_session().map(|_| true)
    }

    /// Open what [`Self::restore_snapshot`] kept. A source or level that
    /// is gone is logged and the rest still applies.
    pub fn apply_restore(&mut self, snap: &Value) {
        if self.loads.background {
            self.prepare_window_restart(snap.clone(), Instant::now());
            self.start_window_restart();
            return;
        }
        self.open_saved_workspace(snap);
        self.restore_layout(snap);
        self.finish_workspace(snap, true);
    }

    fn open_saved_workspace(&mut self, snap: &Value) {
        let sources = [
            ("source", self.source().map(|s| s.path())),
            ("mappack", self.mappack().map(|s| s.path())),
            ("halo1_source", self.halo1_source().map(|s| s.path())),
        ];
        let paths: std::collections::VecDeque<PathBuf> = sources.into_iter().filter_map(|(key, open)| {
            let path = PathBuf::from(snap[key].as_str()?);
            (open != Some(path.as_path())).then_some(path)
        }).collect();
        if self.loads.reads_aside() {
            self.restore_source_paths(paths, snap.clone());
            return;
        }
        for path in paths {
            self.dispatch(Action::OpenSource(path));
        }
        self.open_restored_level(snap);
    }

    pub(super) fn open_restored_level(&mut self, snap: &Value) {
        if let Some(key) = snap["package"].as_str() {
            self.dispatch(Action::OpenPackageEntry(key.to_owned()));
        } else if let Some(map) = snap["halo1_map"].as_str() {
            self.dispatch(Action::SelectHalo1Map(map.to_owned()));
        } else if let (Some(path), Some(map)) = (snap["evolved"][0].as_str(), snap["evolved"][1].as_str()) {
            self.dispatch(Action::SelectEvolvedMap { path: path.into(), map: map.to_owned() });
        } else if let Some(map) = snap["map"].as_str()
            && self.loaded.as_deref() != Some(map)
        {
            // A store level uses the disc for shared data. Its qualified
            // map name is not one of that disc's files. For older snapshots,
            // preserve a real loose file with the same name.
            let store = h1_store::key::split_map_name(map).filter(|&(game, stem)| {
                snap["store_level"].as_bool().unwrap_or_else(|| {
                    self.source().is_none_or(|s| s.location(map).is_err())
                        && !self.is_mappack_map(map) && self.store_holds(game, stem)
                })
            });
            if let Some((game, stem)) = store {
                self.dispatch(Action::OpenStoreLevel { game, map: stem.into() });
            } else {
                self.dispatch(Action::SelectMap(map.to_owned()));
            }
        }
    }

    fn restore_layout(&mut self, snap: &Value) {
        self.bench_share = super::bench_share::BenchShare::from_json(&snap["split"]);
        self.frame.level_tabs = snap["level_tabs"].as_object().into_iter().flatten()
            .filter_map(|(key, label)| Some((key.clone(), super::level_tab::LevelTab::parse(label.as_str()?)?)))
            .collect();
        self.frame.drawer = snap["drawer"].as_str().and_then(Drawer::parse);
        // A session kept before the one layout held one for each of the
        // repository and the map: the map's is the one kept.
        let kept = |key: &str, old: &str| if snap[key].is_null() { &snap[old][1] } else { &snap[key] };
        self.frame.panel = PanelLayout::restore(kept("panel", "panels"));
        self.frame.library = super::frame::LibraryState::restore(&snap["library"]);
        // A layout kept before the regions were fixed (a tree of splits
        // and floating panels) gives the default (`Dock::restore`).
        self.frame.dock = super::dock::Dock::restore(kept("dock", "docks"));
        self.frame.panes = super::panes::Panes::restore(&snap["panes"]);
        self.frame.panes.fresh |= snap["panes"].is_null();
        self.frame.widths = super::frame::Widths::restore(&snap["widths"]);
        self.frame.tags_home = super::frame::TagsHome::restore(&snap["tags_home"]);
        // A session from before the tool panel had a width of its own kept
        // the World's share from a divider click: the panel's default stands.
        if snap["widths"].is_null() {
            self.bench_share.user[super::bench_share::BenchClass::World.index()] = None;
        }
        self.frame.aside_folded = snap["aside_folded"].as_bool().unwrap_or(self.frame.aside_folded);
        self.frame.world_beside = snap["world_beside"].as_bool();
        self.assistant.shown = snap["assistant"]["shown"].as_str().filter(|id| super::rush_session::is_uuid(id)).map(str::to_owned);
        self.frame.assistant.out = snap["assistant"]["out"] == true;
    }

    fn finish_workspace(&mut self, snap: &Value, focus: bool) {
        let then = Instant::now();
        if focus && let Some(tool) = ToolKind::ALL.into_iter().find(|tool| snap["tool"].as_str() == Some(tool.title())) {
            self.dispatch(Action::SetTool(tool));
        }
        if focus {
            self.game_window.restore(&snap["game_window"]);
        }
        if focus && let Some(id) = snap["cinematic_draft"].as_u64() {
            match super::cinematic_drafts::saved(&self.data_root()) {
                Ok(drafts) => {
                    self.cinematic_drafts.active = drafts.into_iter().find(|draft| draft.id == id);
                    if self.cinematic_drafts.active.is_none() {
                        self.notice(format!("Restart: cinematic draft {id} no longer exists"));
                    }
                }
                Err(why) => self.error(format!("Cinematic draft was not restored: {why}")),
            }
        }
        // Initialise the scenario before installing the saved chain.
        if focus {
            self.sync_tabs();
            self.sync_bench();
            self.restore_chain(&snap["chain"]);
        }
        let world = if focus && self.same_restored_level(snap) && !snap["world"].is_null() {
            match world::restore(self, &snap["world"]) {
                Ok(world) => world,
                Err(why) => {
                    self.notice(format!("Restart: {why}"));
                    Value::Null
                }
            }
        } else {
            Value::Null
        };
        self.report_restart("world", world, then);
        if !snap["documents"].is_null() {
            let then = Instant::now();
            let documents = self.restore_documents(&snap["documents"], focus);
            self.report_restart("documents", documents, then);
        }
        if focus {
            let split = &snap["split_view"];
            if let Some(key) = split["page"].as_str()
                && let Some(side) = super::split::Side::ALL.into_iter().find(|s| Some(s.id()) == split["side"].as_str())
            {
                let page = self.strip_pages().into_iter().find(|&page| self.page_key(page) == key);
                match page.map(|page| self.split_beside(page, side)) {
                    Some(Ok(())) => {
                        if let Some(split_view) = self.frame.split.as_mut()
                            && let Some(share) = split["share"].as_f64().filter(|s| (0.0..=1.0).contains(s))
                        {
                            split_view.share = share as f32;
                        }
                    }
                    _ => self.notice(format!("Restart: the split tab {key} was skipped")),
                }
            }
        }
    }

    fn same_restored_level(&self, snap: &Value) -> bool {
        if let Some(key) = snap["package"].as_str() {
            return self.opened_package() == Some(key);
        }
        if let Some(map) = snap["halo1_map"].as_str() {
            return self.loaded_halo1() == Some(map)
                && self.halo1_source().and_then(|s| s.path().to_str()) == snap["halo1_source"].as_str();
        }
        if let (Some(path), Some(map)) = (snap["evolved"][0].as_str(), snap["evolved"][1].as_str()) {
            return self.loaded_evolved() == Some((Path::new(path), map));
        }
        self.loaded_map() == snap["map"].as_str()
            && self.source().and_then(|s| s.path().to_str()) == snap["source"].as_str()
    }

    fn restore_chain(&mut self, saved: &Value) {
        let Some(links) = saved["links"].as_array() else { return };
        let cursor = saved["cursor"].as_u64().and_then(|n| usize::try_from(n).ok()).filter(|&n| n < links.len());
        let mut chain = Chain::default();
        for (index, link) in links.iter().enumerate() {
            let mut link = link.clone();
            if !world::resolve_link(self, &mut link) {
                self.notice("Restart: a placement link was skipped because its identity could not be resolved");
                continue;
            }
            match chain_from(&json!({"links": [link]})) {
                // It comes with the reading, not with the session.
                Ok(one) if one.links.iter().any(|l| super::shell::LinkPage::of(&l.address) == Some(super::shell::LinkPage::GettingReady)) => {}
                Ok(one) => {
                    if cursor.is_some_and(|at| index <= at) {
                        chain.cursor = Some(chain.links.len());
                    }
                    chain.links.extend(one.links);
                }
                Err(why) => self.notice(format!("Restart: a navigation link was skipped ({why})")),
            }
        }
        self.frame.chain = chain;
    }
}

fn read_marker(text: &str) -> RunMarker {
    serde_json::from_str(text).unwrap_or_else(|_| RunMarker {
        pid: text.trim().parse().unwrap_or_default(), record: None, failures: 0,
    })
}

fn chain_from(v: &Value) -> Result<Chain, String> {
    let mut links = Vec::new();
    for l in v["links"].as_array().into_iter().flatten() {
        let address = Address::parse(l["address"].as_str().ok_or("a link has no address")?)?;
        let scope = match (l["scope"]["kind"].as_str(), l["scope"]["map"].as_str()) {
            (Some("level"), Some(map)) => Scope::Level(map.to_owned()),
            (Some("everywhere"), _) => Scope::Everywhere,
            _ => return Err(format!("{address} has an unknown scope")),
        };
        links.push(Link {
            address,
            lens: l["lens"].as_str().unwrap_or("primary").to_owned(),
            selection: l["selection"].as_str().map(str::to_owned),
            scope,
        });
    }
    let cursor = v["cursor"].as_u64().map(|i| i as usize).filter(|i| *i < links.len());
    Ok(Chain { links, cursor })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::frame::Split;

    fn link(address: &str, scope: Scope, selection: Option<&str>) -> Link {
        Link {
            address: Address::parse(address).unwrap(),
            lens: "data".into(),
            selection: selection.map(str::to_owned),
            scope,
        }
    }

    #[test]
    fn the_chain_survives_a_restart() {
        let mut app = App::new();
        app.frame.chain = Chain {
            links: vec![
                link("map:ascension", Scope::Level("ascension".into()), None),
                link(&format!("raw:{}", "ab".repeat(32)), Scope::Everywhere, Some("0")),
            ],
            cursor: Some(1),
        };
        let snapshot = app.restore_snapshot();
        let text = snapshot.to_string();

        let mut next = App::new();
        next.apply_restore(&serde_json::from_str(&text).unwrap());
        assert_eq!(next.frame.chain, app.frame.chain);
    }

    #[test]
    fn studio_session_keeps_the_active_editor_and_layout() {
        let data = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(data.path().to_owned());
        app.dispatch(Action::SetTool(ToolKind::UiScreens));
        crate::app::bench_share::set_user(&mut app, Split::Narrow);
        app.frame.level_tabs.insert("h2/ascension".into(), super::super::level_tab::LevelTab::Geometry);
        app.frame.level_tabs.insert("h2/lockout".into(), super::super::level_tab::LevelTab::Environment);
        app.frame.drawer = Some(Drawer::Problems);
        app.frame.library.scope = crate::app::frame::LibraryScope::Everything;
        app.frame.dock.mirror_main();
        app.frame.dock.side_hidden = true;
        app.frame.dock.set_side_width(410.0);
        app.frame.panes.edit("tag").dock("links", crate::app::panes::Place::Right, crate::app::panes::Place::Below);
        app.frame.panes.edit("tag").resize(crate::app::panes::Place::Left, Some(330.0));
        app.frame.panes.edit("world").shut.insert(crate::app::panes::LIBRARY.to_owned());
        app.frame.panel.browser_on_right = true;
        app.frame.panel.locked = true;
        app.frame.widths.map_panel = Some(372.0);
        app.frame.widths.map_panel_collapsed = true;
        app.frame.widths.links = Some(240.0);
        app.show_home();
        app.save_session_snapshot().unwrap();

        let mut next = App::new();
        next.set_data_root(data.path().to_owned());
        next.load_session_snapshot();
        next.continue_session().unwrap();
        assert_eq!(next.tool, ToolKind::UiScreens);
        assert_eq!(next.bench_share, app.bench_share);
        assert_eq!(crate::app::bench_share::split(&next), Split::Narrow);
        assert_eq!(next.frame.drawer, Some(Drawer::Problems));
        assert_eq!(next.frame.panel, app.frame.panel);
        assert_eq!(next.frame.dock, app.frame.dock);
        assert_eq!(next.frame.panes, app.frame.panes);
        assert_eq!(next.frame.library, app.frame.library);
        assert_eq!(next.frame.widths, app.frame.widths);
        assert_eq!(next.frame.level_tabs, app.frame.level_tabs);
        assert!(next.home_front());
    }

    /// A session kept before the regions were fixed held each workspace's
    /// dock as a tree of splits with floating panels: it loads, with the
    /// default layout and the rest of the session kept.
    #[test]
    fn a_session_with_an_old_dock_tree_loads_the_default_layout() {
        let mut app = App::new();
        let mut snap = app.restore_snapshot();
        let tree = json!({
            "root": {"axis": "across", "ratio": 0.3, "auto": null, "pinned": true,
                     "a": {"tabs": ["library", "world"], "active": "library"},
                     "b": {"tabs": ["inspector", "outliner"], "active": "inspector"}},
            "floats": [{"panel": "geometry", "rect": [30.0, 40.0, 320.0, 480.0]}],
            "closed": ["console"]
        });
        snap["docks"] = json!([tree.clone(), tree]);
        snap["drawer"] = json!("jobs");
        app.frame.dock.mirror_main();
        app.apply_restore(&snap);
        assert_eq!(app.frame.dock, super::super::dock::Dock::default());
        assert_eq!(app.frame.drawer, Some(Drawer::Jobs));
    }

    #[test]
    fn a_cursor_past_the_links_is_dropped() {
        let chain = chain_from(&json!({
            "cursor": 4,
            "links": [{"address": "map:ascension", "lens": "primary", "selection": null,
                       "scope": {"kind": "everywhere"}}],
        }))
        .unwrap();
        assert_eq!(chain.links.len(), 1);
        assert_eq!(chain.cursor, None);
    }

    #[test]
    fn a_link_that_is_not_an_address_refuses_the_whole_chain() {
        let bad = json!({"links": [{"address": "nonsense", "scope": {"kind": "everywhere"}}]});
        assert!(chain_from(&bad).is_err());
        let mut app = App::new();
        app.apply_restore(&json!({"chain": bad}));
        assert!(app.frame.chain.links.is_empty());
    }
    /// An app over a fresh data root with a UI-screens session saved.
    fn saved(data: &std::path::Path) -> App {
        let mut app = App::new();
        app.set_data_root(data.to_owned());
        app.dispatch(Action::SetTool(ToolKind::UiScreens));
        app.save_session_snapshot().unwrap();
        app
    }

    #[test]
    fn a_save_keeps_the_session_it_replaces_and_a_damaged_one_falls_back_to_it() {
        let data = tempfile::tempdir().unwrap();
        let mut app = saved(data.path());
        let dir = data.path().join("studio");
        assert!(!dir.join(SESSION_LAST_GOOD).exists(), "nothing to keep on the first save");
        app.dispatch(Action::SetTool(ToolKind::Hud));
        app.save_session_snapshot().unwrap();
        let kept: Value = serde_json::from_slice(&std::fs::read(dir.join(SESSION_LAST_GOOD)).unwrap()).unwrap();
        assert_eq!(kept["tool"], ToolKind::UiScreens.title());
        // No temporary file is left beside them.
        assert!(std::fs::read_dir(&dir).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".tmp")));

        std::fs::write(dir.join(SESSION), b"{\"tool\": ").unwrap();
        let mut next = App::new();
        next.set_data_root(data.path().to_owned());
        next.load_session_snapshot();
        next.continue_session().unwrap();
        assert_eq!(next.tool, ToolKind::UiScreens, "the last good copy was used");
    }

    #[test]
    fn a_run_that_did_not_end_offers_a_safe_start_and_a_clean_one_does_not() {
        let data = tempfile::tempdir().unwrap();
        let marker = data.path().join("studio").join(RUNNING);
        saved(data.path());

        // A clean run: the marker goes down and is removed again.
        let mut clean = App::new();
        clean.set_data_root(data.path().to_owned());
        clean.begin_run(true);
        assert!(clean.frame.safe_start.is_none());
        assert!(marker.exists());
        clean.end_run();
        assert!(!marker.exists());

        // A run that left its marker (no live process owns it).
        std::fs::write(&marker, "not a process").unwrap();
        let mut crashed = App::new();
        crashed.set_data_root(data.path().to_owned());
        crashed.begin_run(true);
        assert!(crashed.frame.safe_start.is_some());
        crashed.load_session_snapshot();
        assert_ne!(crashed.tool, ToolKind::UiScreens, "the session is held back");
        assert!(crashed.home_front());
        // The session on disk stays while the offer is open.
        let before = std::fs::read(data.path().join("studio").join(SESSION)).unwrap();
        crashed.save_session_snapshot().unwrap();
        assert_eq!(std::fs::read(data.path().join("studio").join(SESSION)).unwrap(), before);
        assert_eq!(crashed.restore_after_crash(), Ok(true));
        assert!(crashed.frame.safe_start.is_none());
        assert_eq!(crashed.tool, ToolKind::UiScreens);
        crashed.end_run();
        assert!(!marker.exists());

        // Taking the safe start leaves the defaults and drops the held session.
        std::fs::write(&marker, "not a process").unwrap();
        let mut safe = App::new();
        safe.set_data_root(data.path().to_owned());
        safe.begin_run(true);
        safe.load_session_snapshot();
        safe.keep_safe_start();
        assert!(safe.frame.safe_start.is_none());
        assert_ne!(safe.tool, ToolKind::UiScreens);
        // The session it held stays reachable: Home offers it, and
        // reopening holds it for Continue again.
        assert!(safe.before_safe_start().is_some());
        safe.reopen_before_safe_start().unwrap();
        assert!(safe.before_safe_start().is_none(), "held now, and its file gone");
        assert!(!data.path().join("studio").join(BEFORE_SAFE_START).exists());
        let plan = safe.continue_check().expect("the session is held again");
        assert_eq!(plan.tool.as_deref(), Some(ToolKind::UiScreens.title()));
        safe.continue_session().unwrap();
        assert_eq!(safe.tool, ToolKind::UiScreens);

        // A start that would not load the session offers nothing.
        std::fs::write(&marker, "not a process").unwrap();
        let mut named = App::new();
        named.set_data_root(data.path().to_owned());
        named.begin_run(false);
        assert!(named.frame.safe_start.is_none());
    }

    /// Write `snap` as the saved session under `data`.
    fn write_session(data: &std::path::Path, snap: &Value) {
        let dir = data.join("studio");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(SESSION), snap.to_string()).unwrap();
    }

    /// An ordinary start over `data`: the session read and held.
    fn ordinary_start(data: &std::path::Path) -> App {
        let mut app = App::new();
        app.set_data_root(data.to_owned());
        app.load_session_snapshot();
        app
    }

    #[test]
    fn an_ordinary_start_holds_the_session_for_continue_and_keeps_it_on_disk() {
        let data = tempfile::tempdir().unwrap();
        saved(data.path());
        let mut app = ordinary_start(data.path());
        assert!(app.home_front(), "Home shows");
        assert_ne!(app.tool, ToolKind::UiScreens, "nothing is applied before Continue");
        assert!(app.frame.safe_start.is_none(), "a clean start offers no safe start");
        let plan = app.continue_check().expect("a session is held");
        assert!(plan.ok(), "{plan:?}");
        assert!(!plan.interrupted);
        assert_eq!(plan.tool.as_deref(), Some(ToolKind::UiScreens.title()));
        // Quitting from Home keeps the held session for the next start.
        let before = std::fs::read(data.path().join("studio").join(SESSION)).unwrap();
        app.save_session_snapshot().unwrap();
        assert_eq!(std::fs::read(data.path().join("studio").join(SESSION)).unwrap(), before);
        // Continue applies it and, with nothing to open, lets it go.
        let plan = app.continue_session().unwrap();
        assert!(!plan.opens());
        assert_eq!(app.tool, ToolKind::UiScreens);
        assert!(app.continue_check().is_none());
    }

    /// The session a start with Home turned off opens by itself.
    #[test]
    fn with_the_start_page_off_the_last_session_opens_by_itself() {
        let data = tempfile::tempdir().unwrap();
        let maps = tempfile::tempdir().unwrap();
        let mut app = ordinary_start(data.path());
        app.frame.start_hidden = true;
        assert!(!app.open_last_session(), "nothing is held");

        let gone = data.path().join("gone.iso");
        write_session(data.path(), &json!({"source": gone, "map": "lockout"}));
        let mut app = ordinary_start(data.path());
        app.frame.start_hidden = true;
        assert!(!app.open_last_session() && app.home_front(), "it does not check out");
        assert!(app.continue_check().is_some(), "and stays held for the page to say why");

        write_session(data.path(), &json!({"source": maps.path(), "repository": true}));
        let mut app = ordinary_start(data.path());
        assert!(!app.open_last_session(), "the page is on");
        app.frame.start_hidden = true;
        app.frame.safe_start = Some(SafeStart::default());
        assert!(!app.open_last_session(), "the last run did not end");
        app.frame.safe_start = None;
        assert!(app.open_last_session());
        assert!(app.continue_check().is_none());
    }

    #[test]
    fn a_document_of_the_held_session_opens_in_front() {
        let data = tempfile::tempdir().unwrap();
        let link = |address: &str| json!({"address": address, "scope": {"kind": "everywhere"}});
        let raw = |byte: &str| format!("raw:{}", byte.repeat(32));
        write_session(data.path(), &json!({"chain": {"links": [link(&raw("ab")), link(&raw("cd"))], "cursor": 0}}));
        let mut app = ordinary_start(data.path());
        let held: Vec<String> = app.held_links().iter().map(|(_, a, _)| a.to_string()).collect();
        assert_eq!(held, [raw("ab"), raw("cd")]);
        assert!(app.continue_at(2).is_err(), "it had two");
        app.continue_at(1).unwrap();
        assert_eq!(app.frame.chain.current().map(|l| l.address.to_string()), Some(raw("cd")));
    }

    #[test]
    fn an_empty_install_holds_nothing_and_continue_is_refused() {
        let data = tempfile::tempdir().unwrap();
        let mut app = ordinary_start(data.path());
        assert!(app.home_front());
        assert!(app.continue_check().is_none());
        assert!(app.continue_session().is_err());
    }

    #[test]
    fn continue_is_refused_when_the_source_or_package_is_gone() {
        let data = tempfile::tempdir().unwrap();
        let gone = data.path().join("gone.iso");
        write_session(data.path(), &json!({"source": gone.display().to_string(), "map": "lockout", "tool": ToolKind::Hud.title()}));
        let mut app = ordinary_start(data.path());
        let plan = app.continue_check().unwrap();
        assert!(!plan.ok());
        assert_eq!(plan.level.as_deref(), Some("lockout"));
        assert!(plan.blockers[0].contains("gone.iso"), "{plan:?}");
        let why = app.continue_session().unwrap_err();
        assert!(why.contains("gone.iso"), "{why}");
        assert_ne!(app.tool, ToolKind::Hud, "a refused Continue applies nothing");
        assert!(app.continue_check().is_some(), "the session stays held");

        write_session(data.path(), &json!({"package": "street-pass"}));
        let app = ordinary_start(data.path());
        let plan = app.continue_check().unwrap();
        assert_eq!(plan.title(), "street-pass");
        assert!(plan.blockers[0].contains("street-pass"), "{plan:?}");

        std::fs::write(data.path().join("studio").join(SESSION), b"[1, 2]").unwrap();
        let app = ordinary_start(data.path());
        assert!(app.continue_check().is_none(), "one that cannot be read is nothing to carry on with");
    }

    #[test]
    fn continue_names_what_will_not_come_back_and_never_reopens_the_game() {
        let data = tempfile::tempdir().unwrap();
        write_session(data.path(), &json!({
            "tool": "Retired tool",
            "cinematic_draft": 41,
            "game_window": {"placement": "window", "rect": null},
            "chain": {"links": [{"address": "nonsense", "scope": {"kind": "everywhere"}}]},
        }));
        let mut app = ordinary_start(data.path());
        let plan = app.continue_check().unwrap();
        assert!(plan.ok(), "left-out parts do not block: {plan:?}");
        assert_eq!(plan.left_out.len(), 4, "{:?}", plan.left_out);
        assert!(plan.left_out.iter().any(|l| l.contains("Play")));
        assert!(plan.left_out.iter().any(|l| l.contains("cinematic draft")));
        app.continue_session().unwrap();
        assert_eq!(app.game_window.pending(), None, "the game's window is not asked for");
        assert!(app.cinematic_drafts.active.is_none());
    }

    /// On a fresh start (its source not open) Continue says the level is
    /// there only after the saved source's list of maps names it. A removed
    /// map, or a disc image it does not read, is "checked when it opens".
    #[test]
    fn continue_claims_a_level_only_after_the_saved_source_lists_it() {
        let data = tempfile::tempdir().unwrap();
        let plan_for = |snap: Value| {
            write_session(data.path(), &snap);
            ordinary_start(data.path()).continue_check().expect("a session is held")
        };
        let checked = (true, "Checked: everything it reopens is there. No game starts.".to_owned());
        let folder = data.path().join("maps");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Lockout.map"), b"").unwrap();
        let in_folder = json!({"source": folder.display().to_string(), "map": "lockout"});

        let plan = plan_for(in_folder.clone());
        assert!(plan.ok(), "{plan:?}");
        assert_eq!(plan.level_check, LevelCheck::Found, "the folder lists it");
        assert_eq!(plan.check_line(), checked);
        assert_eq!(plan.json()["level_check"], "found");

        // The map removed from a folder that is still there: no claim.
        std::fs::remove_file(folder.join("Lockout.map")).unwrap();
        std::fs::write(folder.join("midship.map"), b"").unwrap();
        let plan = plan_for(in_folder);
        assert!(plan.ok(), "the open checks it: {plan:?}");
        assert_eq!(plan.level_check, LevelCheck::Unchecked);
        assert_eq!(plan.check_line(), (false, "Found its folder; lockout is checked when it opens. No game starts.".to_owned()));
        assert_eq!(plan.json()["level_check"], "unchecked");

        // A loose map: its own name, or a map beside it.
        let loose = folder.join("midship.map").display().to_string();
        assert_eq!(plan_for(json!({"source": loose, "map": "midship"})).level_check, LevelCheck::Found);
        let beside = json!({"source": loose, "map": "zanzibar"});
        assert_eq!(plan_for(beside.clone()).level_check, LevelCheck::Unchecked);
        std::fs::write(folder.join("zanzibar.map"), b"").unwrap();
        assert_eq!(plan_for(beside).level_check, LevelCheck::Found);

        // A disc image is not read for its list.
        let iso = data.path().join("halo2.iso");
        std::fs::write(&iso, b"").unwrap();
        let plan = plan_for(json!({"source": iso.display().to_string(), "map": "lockout"}));
        assert_eq!(plan.level_check, LevelCheck::Unchecked);
        assert_eq!(plan.check_line(), (false, "Found its source; lockout is checked when it opens. No game starts.".to_owned()));

        // No level: nothing to check, and the layout is checked.
        let plan = plan_for(json!({"tool": ToolKind::Hud.title()}));
        assert_eq!(plan.level_check, LevelCheck::None);
        assert_eq!(plan.check_line(), checked);
    }

    #[test]
    fn a_continue_whose_level_does_not_land_brings_home_back() {
        use crate::app::shell::{LinkPage, Page};

        // Until a level lands, a restored page can be in front. With no
        // saved page or open document, the pinned Home is already there.
        for front in [LinkPage::Home, LinkPage::Games] {
            let data = tempfile::tempdir().unwrap();
            let folder = data.path().join("maps");
            std::fs::create_dir_all(&folder).unwrap();
            let mut snapshot = json!({"source": folder.display().to_string(), "map": "nowhere"});
            if front == LinkPage::Games {
                let mut saved = App::new();
                saved.open_page("games").unwrap();
                snapshot["chain"] = saved.restore_snapshot()["chain"].clone();
            }
            write_session(data.path(), &snapshot);
            let mut app = ordinary_start(data.path());
            assert!(app.home_front());
            let plan = app.continue_session().unwrap();
            assert!(plan.opens());
            assert_eq!(app.front_page(), Page::Link(front));
            assert!(app.continue_failed().is_none());
            app.wait_loads();
            assert!(app.settle_continue());
            assert!(app.home_front(), "the way back from {front:?}");
            assert!(app.continue_failed().is_some());
            assert!(app.continue_check().is_some(), "the session is still held");
            let session = data.path().join("studio").join(SESSION);
            let before = std::fs::read(&session).unwrap();
            app.save_session_snapshot().unwrap();
            assert_eq!(std::fs::read(&session).unwrap(), before, "and still on disk");
            assert!(!app.settle_continue(), "settled once");
        }
    }

    #[test]
    fn opening_something_else_replaces_the_held_session() {
        let data = tempfile::tempdir().unwrap();
        saved(data.path());
        let mut app = ordinary_start(data.path());
        app.opened_package = Some("street-pass".into());
        app.save_session_snapshot().unwrap();
        let written: Value = serde_json::from_slice(&std::fs::read(data.path().join("studio").join(SESSION)).unwrap()).unwrap();
        assert_eq!(written["package"], "street-pass");
        app.forget_held_session();
        assert!(app.continue_check().is_none());
    }

    /// The crash offer never leaves saving off: with nothing to restore it
    /// saves at once, and once the user opens something else the offer goes
    /// and the new session is the one saved.
    #[test]
    fn a_safe_start_never_leaves_saving_off() {
        // A crashed run that left no session: nothing is held, saving runs.
        let data = tempfile::tempdir().unwrap();
        let marker = data.path().join("studio").join(RUNNING);
        std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
        std::fs::write(&marker, "not a process").unwrap();
        let mut empty = App::new();
        empty.set_data_root(data.path().to_owned());
        empty.begin_run(true);
        empty.load_session_snapshot();
        assert_eq!(empty.frame.safe_start.as_ref().map(SafeStart::json), Some(json!({"held": false})));
        assert!(empty.continue_check().is_none(), "Restore would bring nothing back");
        empty.dispatch(Action::SetTool(ToolKind::Hud));
        empty.save_session_snapshot().unwrap();
        let written: Value = serde_json::from_slice(&std::fs::read(data.path().join("studio").join(SESSION)).unwrap()).unwrap();
        assert_eq!(written["tool"], ToolKind::Hud.title());
        assert!(empty.settle_continue(), "the empty offer is withdrawn");
        assert!(empty.frame.safe_start.is_none());
        empty.end_run();

        // A crashed run with a session: what Restore brings back is named,
        // and opening something else ends the offer and saves the new one.
        let data = tempfile::tempdir().unwrap();
        saved(data.path());
        let marker = data.path().join("studio").join(RUNNING);
        std::fs::write(&marker, "not a process").unwrap();
        let mut app = App::new();
        app.set_data_root(data.path().to_owned());
        app.begin_run(true);
        app.load_session_snapshot();
        let plan = app.continue_check().expect("Restore names what it brings back");
        assert!(plan.interrupted);
        assert_eq!(plan.tool.as_deref(), Some(ToolKind::UiScreens.title()));
        app.opened_package = Some("street-pass".into());
        app.save_session_snapshot().unwrap();
        let written: Value = serde_json::from_slice(&std::fs::read(data.path().join("studio").join(SESSION)).unwrap()).unwrap();
        assert_eq!(written["package"], "street-pass", "moving on saves the new session");
        assert!(app.settle_continue());
        assert!(app.frame.safe_start.is_none() && app.continue_check().is_none());
        app.end_run();
    }
}
