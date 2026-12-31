//! The game with the package that is in front
//! (docs/apps/studio/editor-play.md, "With the package").
//!
//! `app::play_package` says which package and what of it a play copy lacks.
//! Its build takes seconds, so it is made on a thread, over a copy of its
//! own, before the start or the reload that needs it, and what was asked for
//! waits in [`Then`]. The finished copy is kept ([`Built`]): until the
//! document or the package changes, every start and reload takes it as it is.
//!
//! ```text
//! a start, a reload ─> package_first ─┬─ no package, or built already ─> goes on
//!                                     └─ to build ─> thread ─> poll_package ─> Then
//! ```
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use ::content::creatures_doc::Flock;
use ::content::fog_doc::LevelFog;
use ::content::package::PackageId;
use agent_proto::sim::method::MAP_RELOAD;
use serde_json::{Value, json};
use tempfile::TempDir;

use super::playtest::{Destination, Place, Reload};
use super::warm_copy::Ready;
use super::{Apply, MapMatch, Play, Request, Waiting, launch, raw_sync, setup};
use crate::app::App;
use crate::app::play_package::{With, build_over_copy, ids_of};

/// What a person does about a package that cannot be built in.
pub(super) const WITHOUT: &str = "Play's menu starts the level without the package";

/// Everything a copy with the package in it was made of.
#[derive(PartialEq)]
pub(crate) struct Of {
    with: String,
    on: Vec<PackageId>,
    /// The world, its placements, tags, geometry and pixels, and new lights.
    document: [u64; 5],
    flocks: Vec<Flock>,
    fog: Option<LevelFog>,
    /// The hour a map made here has its mist at.
    hour: Option<f32>,
    /// The game type's text: one of ours can add its own kit to the copy.
    variant: Option<String>,
    /// The level without the Forge variant shown on it.
    bare: bool,
}

impl Of {
    /// The open level with the package in front of it, for a file that is
    /// made of the two ([`App::read_play_package`] comes first).
    pub(crate) fn level(app: &App) -> Self {
        Self::of(app, app.level_package().map_or("", |w| w.key.as_str()), None)
    }

    fn now(app: &App, with: &With, variant: Option<&str>) -> Self {
        Self::of(app, &with.key, variant)
    }

    fn of(app: &App, with: &str, variant: Option<&str>) -> Self {
        Self {
            with: with.to_owned(),
            on: ids_of(&app.package_set()),
            document: [
                app.session.world_rev(),
                app.session.markers_rev(),
                app.tags.rev(),
                raw_sync::doc_rev(app),
                app.play_lights_rev(),
            ],
            flocks: app.session.flocks().to_vec(),
            fog: app.session.fog().cloned(),
            hour: app.pairing.environment.own.made_here().then(|| app.tag_hour()),
            variant: variant.map(str::to_owned),
            bare: app.forge_mode.starting,
        }
    }
}

/// What a build is for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Then {
    /// The next Play.
    Keep,
    /// The game at rest loads it.
    Reload,
    /// The game at rest starts with it.
    Rest,
    /// A person asked for this: it is asked for again.
    Ask(Request),
}

impl Then {
    fn asked(&self) -> bool {
        matches!(self, Self::Ask(_))
    }
}

struct Building {
    of: Of,
    with: Arc<With>,
    level: String,
    then: Then,
    started: Instant,
    /// Its folder comes back with the copy in it.
    done: mpsc::Receiver<Result<TempDir, String>>,
}

struct Built {
    of: Of,
    level: String,
    dir: TempDir,
}

/// The package in the game Studio starts.
#[derive(Default)]
pub(super) struct Packed {
    building: Option<Building>,
    built: Option<Built>,
    /// What the copy just made has in it, until a game has it.
    pub(super) next: Option<String>,
    /// What the running game was started with, or loaded since.
    pub(super) game: Option<String>,
    /// The package that cannot be built in, and why.
    failed: Option<(String, String)>,
    /// The one the running game was given without being asked, once.
    tried: Option<Option<String>>,
    /// Play waits for the game at rest to load it.
    wait: bool,
}

/// The build under way, as the window and `game.status` show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageBuild {
    pub package: String,
    pub level: String,
    pub elapsed: Duration,
    /// Something a person asked for waits for it.
    pub asked: bool,
}

impl PackageBuild {
    /// "Building Rain into zanzibar, 4 s".
    pub fn line(&self) -> String {
        format!("Building {} into {}, {} s", self.package, self.level, self.elapsed.as_secs())
    }
}

/// Put the files of `from` over those of `to`. One a game still reads is
/// replaced, not written into.
fn install(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        put_file(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

fn put_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(to) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::fs::copy(from, to).map(drop)
}

impl Play {
    /// The build under way.
    pub(super) fn package_build(&self) -> Option<PackageBuild> {
        let b = self.packed.building.as_ref()?;
        Some(PackageBuild {
            package: b.with.name.clone(),
            level: b.level.clone(),
            elapsed: b.started.elapsed(),
            asked: b.then.asked(),
        })
    }

    /// `game.status`' `package`: the one in front, whether the level starts
    /// with it, whether the running game has it as it is, and its build.
    pub(super) fn package_status(&self, app: &App) -> Value {
        let front = app.play_package_front();
        json!({
            "id": front.map(|w| &w.id),
            "name": front.map(|w| &w.name),
            "on": app.play_with().is_some(),
            "in_game": self.own_game() && self.packed.game.is_some() && !self.package_due(app),
            "due": self.package_due(app),
            "building_ms": self.package_build().map(|b| b.elapsed.as_millis() as u64),
            "failed": self.packed.failed.as_ref().map(|(_, why)| why),
        })
    }

    pub(super) fn builds_package(&self) -> bool {
        self.packed.building.is_some()
    }

    /// A start or a reload a person asked for waits for its package.
    pub(super) fn builds_for_play(&self) -> bool {
        self.packed.building.as_ref().is_some_and(|b| b.then.asked())
    }

    /// Drop the build a person waits for: whether there was one.
    pub(super) fn drop_asked_build(&mut self) -> bool {
        let asked = self.builds_for_play();
        if asked {
            self.packed.building = None;
        }
        asked
    }

    pub(super) fn drop_build(&mut self) {
        self.packed.building = None;
    }

    /// The game type a start of the open document plays.
    pub(super) fn start_variant(app: &App) -> Result<Option<String>, String> {
        if app.pairing.walkthrough || app.pairing.mission.is_some() {
            return Ok(None);
        }
        Self::chosen_variant(app)
    }

    /// Whether what `then` says waits for the package to be built in: true
    /// once the build is under way. `ready` is a copy of the document that
    /// was made already.
    pub(super) fn package_first(
        &mut self,
        app: &mut App,
        variant: Option<&str>,
        ready: &mut Option<Ready>,
        then: Then,
    ) -> Result<bool, String> {
        app.read_play_package();
        let Some(with) = app.play_with().cloned() else { return Ok(false) };
        // The game at rest starts without a package that does not build.
        if then == Then::Rest && self.package_failed(&with).is_some() {
            return Ok(false);
        }
        let Some(disc) = app.play_disc() else { return Ok(false) };
        app.sync_play_tags();
        let setup = setup::current(app);
        let variant = setup::loadout::apply(&setup.loadout, variant)?;
        let of = Of::now(app, &with, variant.as_deref());
        if self.packed.built.as_ref().is_some_and(|b| b.of == of) {
            return Ok(false);
        }
        if let Some(b) = &mut self.packed.building {
            // What a person asked for is not put off for the rest.
            if b.then.asked() && !then.asked() {
                return Ok(true);
            }
            if b.of == of {
                b.then = then;
                return Ok(true);
            }
        }
        let root = launch::scratch();
        let at = |e: std::io::Error| format!("{}: {e}", root.display());
        std::fs::create_dir_all(&root).map_err(at)?;
        let dir = tempfile::Builder::new().prefix("with-").tempdir_in(&root).map_err(at)?;
        // The copy is no game's yet: Pending goes by the one the game has.
        let had = app.fog.in_play.clone();
        let made = Self::make_copy(app, &disc, dir.path(), variant.as_deref(), &setup.sandbox, ready.take());
        app.fog.in_play = had;
        let (level, from_store) = made?;
        if from_store {
            return Ok(false);
        }
        // Copying the level from under a Forge variant steps its edits.
        let of = if app.forge_mode.starting { Of::now(app, &with, variant.as_deref()) } else { of };
        let (send, done) = mpsc::sync_channel(1);
        let (file, tree, goes) = (launch::launch_copy(dir.path(), &level), app.tags_root(), Arc::clone(&with));
        std::thread::Builder::new()
            .name("ick play package".into())
            .spawn(move || {
                let _ = send.send(build_over_copy(&file, &goes, &tree).map(|()| dir));
            })
            .map_err(|e| format!("starting the package's build: {e}"))?;
        app.log_debug(format!("building {} into {level} for the game", with.id));
        self.packed.building = Some(Building { of, with, level, then, started: Instant::now(), done });
        Ok(true)
    }

    fn package_failed(&self, with: &With) -> Option<&str> {
        self.packed.failed.as_ref().filter(|(key, _)| *key == with.key).map(|(_, why)| why.as_str())
    }

    /// The finished copy of the document as it is, put in `dir`: its level.
    pub(super) fn take_built(&mut self, app: &mut App, variant: Option<&str>, dir: &Path) -> Result<Option<String>, String> {
        let Some((from, level)) = self.built_now(app, variant) else { return Ok(None) };
        install(&from, dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        app.fog.in_play = app.session.fog().cloned();
        Ok(Some(level))
    }

    /// [`Self::take_built`] for a reload: the file, called after `level`.
    pub(super) fn take_built_file(&mut self, app: &mut App, level: &str, dir: &Path) -> Result<Option<PathBuf>, String> {
        let variant = setup::loadout::apply(&setup::current(app).loadout, None)?;
        let Some((from, built)) = self.built_now(app, variant.as_deref()) else { return Ok(None) };
        let name = Path::new(level).file_name().and_then(|n| n.to_str()).ok_or("invalid map name")?;
        let file = dir.join(format!("{}.map", name.trim_end_matches(".map")));
        let at = |e: std::io::Error| format!("{}: {e}", file.display());
        std::fs::create_dir_all(dir).map_err(at)?;
        put_file(&launch::launch_copy(&from, &built), &file).map_err(at)?;
        app.fog.in_play = app.session.fog().cloned();
        Ok(Some(file))
    }

    /// The finished copy is of the open document, as it starts.
    pub(super) fn has_built(&mut self, app: &mut App) -> bool {
        let setup = setup::current(app);
        let variant = Self::chosen_variant(app).and_then(|v| setup::loadout::apply(&setup.loadout, v.as_deref()));
        let next = self.packed.next.take();
        let has = variant.is_ok_and(|v| self.built_now(app, v.as_deref()).is_some());
        self.packed.next = next;
        has
    }

    fn built_now(&mut self, app: &mut App, variant: Option<&str>) -> Option<(PathBuf, String)> {
        app.read_play_package();
        let with = app.play_with()?.clone();
        app.sync_play_tags();
        let built = self.packed.built.as_ref()?;
        if built.of != Of::now(app, &with, variant) {
            return None;
        }
        self.packed.next = Some(with.key.clone());
        Some((built.dir.path().to_owned(), built.level.clone()))
    }

    /// Build the package into the copy `file` here and now, for a start that
    /// did not wait for it.
    pub(super) fn package_into(&mut self, app: &App, file: &Path) -> Result<(), String> {
        let Some(with) = app.play_with().filter(|w| self.package_failed(w).is_none()) else { return Ok(()) };
        let level = app.session.map_name().unwrap_or("the level");
        build_over_copy(file, with, &app.tags_root()).map_err(|why| format!("{}. {WITHOUT}", cannot(with, level, &why)))?;
        self.packed.next = Some(with.key.clone());
        Ok(())
    }

    /// Once a frame: the build that finished, and what waited for it.
    pub(super) fn poll_package(&mut self, app: &mut App) {
        let Some(b) = &self.packed.building else { return };
        if b.of.document[0] != app.session.world_rev() {
            self.packed.building = None;
            return;
        }
        let result = match b.done.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("its thread stopped".into()),
            Ok(result) => result,
        };
        let Some(Building { of, with, level, then, .. }) = self.packed.building.take() else { return };
        let dir = match result {
            Ok(dir) => dir,
            Err(why) => return self.package_refused(app, &with, cannot(&with, &level, &why), then),
        };
        self.packed.failed = None;
        for left in &with.left {
            app.notice(left.clone());
        }
        let current = of == Of::now(app, &with, of.variant.as_deref());
        self.packed.built = Some(Built { of, level, dir });
        match then {
            Then::Keep => {}
            Then::Rest if current && self.needs_rest_copy(app) => self.start_prepared(app, Ok(None)),
            // drive_rest asks for the level as it is by then.
            Then::Rest => self.rest_tried = None,
            Then::Ask(request) => app.pairing.requests.push(request),
            Then::Reload => {
                if self.may_reload_unasked(app)
                    && let Err(why) = self.reload_unasked(app)
                {
                    app.error(format!("{} is not in the live view: {why}", with.name));
                }
            }
        }
    }

    fn package_refused(&mut self, app: &mut App, with: &With, why: String, then: Then) {
        self.packed.failed = Some((with.key.clone(), why.clone()));
        match then {
            Then::Ask(_) => {
                let why = format!("{why}. {WITHOUT}");
                app.error(format!("Play: {why}"));
                if self.child.is_none() && !self.is_paired() {
                    app.pairing.start_failure = Some(why);
                }
            }
            Then::Rest => {
                app.error(format!("{why}. The live view starts without it"));
                self.rest_tried = None;
            }
            Then::Keep | Then::Reload => app.error(why),
        }
    }

    /// Whether the running game has other of the package in front than it
    /// would be started with.
    pub(super) fn package_due(&self, app: &App) -> bool {
        self.own_game()
            && self.own_copy.is_some()
            && !self.sandbox_preview
            && self.package_preview.is_none()
            && app.play_with().map(|w| w.key.as_str()) != self.packed.game.as_deref()
    }

    /// What Pending says of it.
    pub(super) fn package_due_words(app: &App) -> String {
        match app.play_with() {
            Some(with) => format!("the package {}", with.name),
            None => "the package it was started with".into(),
        }
    }

    fn may_reload_unasked(&self, app: &App) -> bool {
        app.pairing.unplayed()
            && self.waiting == Waiting::Idle
            && self.reload_copy.is_none()
            && self.has_method(MAP_RELOAD)
            && self.package_ready(app)
    }

    /// The running game was given the package as it is, or without it.
    fn package_tried(&self, app: &App) -> bool {
        let wanted = app.play_with().map(|w| w.key.as_str());
        self.packed.tried.as_ref().is_some_and(|tried| tried.as_deref() == wanted)
    }

    /// The game answers for the open level.
    fn package_ready(&self, app: &App) -> bool {
        self.own_game()
            && self.edits.epoch.is_some()
            && self.edits.journal_ready
            && self.status.is_some()
            && self.map_match(app) == MapMatch::Same
    }

    /// The game loads the level as it stands, nobody having asked: a game
    /// at rest stays at rest.
    pub(super) fn reload_unasked(&mut self, app: &mut App) -> Result<(), String> {
        if self.package_first(app, None, &mut None, Then::Reload)? {
            return Ok(());
        }
        self.reload_for_play(app, Reload::Method)?;
        self.reload_at_rest = app.pairing.held;
        Ok(())
    }

    /// Once a frame: a package that changed is built for the running game,
    /// once, and a game at rest loads it, so the next Play starts at once.
    pub(super) fn drive_package(&mut self, app: &mut App) {
        app.read_play_package();
        if !self.package_due(app) {
            self.packed.tried = None;
            return;
        }
        if self.package_tried(app)
            || app.play_with().is_some_and(|w| self.package_failed(w).is_some())
            || self.builds_package()
            || self.waiting != Waiting::Idle
            || self.reload_copy.is_some()
            || !self.package_ready(app)
        {
            return;
        }
        self.packed.tried = Some(app.play_with().map(|w| w.key.clone()));
        let done = if self.may_reload_unasked(app) {
            self.reload_unasked(app)
        } else {
            self.package_first(app, None, &mut None, Then::Keep).map(drop)
        };
        if let Err(why) = done {
            app.error(format!("{} for the live view: {why}", Self::package_due_words(app)));
        }
    }

    /// Play at a game at rest that has not got the package: it loads it
    /// first, or starts again when it was played before. The request when
    /// there is nothing to wait for.
    pub(super) fn play_with_package(&mut self, app: &mut App, r: Request) -> Option<Request> {
        let at = match &r {
            Request::Play | Request::Mode { play: true, .. } => None,
            Request::WalkHere(at) => *at,
            _ => return Some(r),
        };
        // What was saved in this very frame counts.
        app.read_play_package();
        if !app.pairing.held || self.sandbox_changed(app) || !self.package_due(app) {
            return Some(r);
        }
        if app.pairing.unplayed() && self.has_method(MAP_RELOAD) {
            self.packed.failed = None;
            self.packed.tried = None;
            self.packed.wait = true;
            app.pairing.play_due = Some((app.session.world_rev(), r));
            return None;
        }
        let walks = !matches!(r, Request::Play);
        let started = Self::start_variant(app).and_then(|variant| {
            if self.package_first(app, variant.as_deref(), &mut None, Then::Ask(r))? {
                return Ok(());
            }
            app.pairing.hold_next = false;
            self.launch_copy(app)?;
            if walks {
                self.pending_spawn = Some(walk_place(app, at));
            }
            Ok(())
        });
        if let Err(why) = started {
            app.error(format!("Play: {why}"));
        }
        None
    }

    /// Play while the game at rest loads what nobody asked it to load: it is
    /// kept until the level is up. The request when nothing is loading so.
    pub(super) fn play_after_reload(&mut self, app: &mut App, r: Request) -> Option<Request> {
        let plays = matches!(r, Request::Play | Request::WalkHere(_) | Request::Mode { play: true, .. });
        if !plays || !self.reload_at_rest || !app.pairing.held || self.waiting == Waiting::Idle {
            return Some(r);
        }
        self.packed.wait = true;
        app.pairing.play_due = Some((app.session.world_rev(), r));
        None
    }

    /// The Play [`Self::play_with_package`] keeps may be made: the game at
    /// rest has the package. `Err` when it will not get it.
    pub(super) fn package_wait(&mut self, app: &App, shown: bool) -> Result<bool, String> {
        if self.builds_package() {
            return Ok(false);
        }
        let due = self.package_due(app);
        if (due || self.packed.wait) && (self.waiting != Waiting::Idle || self.reload_copy.is_some()) {
            return Ok(false);
        }
        if due {
            let Some(with) = app.play_with() else { return Ok(false) };
            if let Some(why) = self.package_failed(with) {
                return Err(format!("{why}. {WITHOUT}"));
            }
            if self.package_tried(app) {
                return Err(format!("the game did not load the level with {}. Restart the game to start with it", with.name));
            }
            return Ok(false);
        }
        // With no window there is no picture to wait for.
        let waited = self.packed.wait && !app.pairing.level_view.shows(app.session.world_rev());
        let up = shown || (waited && app.pairing.held && self.package_ready(app) && self.game_load().is_none());
        if up {
            self.packed.wait = false;
        }
        Ok(up)
    }

    /// The request when it starts now, nothing while its package is built.
    pub(super) fn start_with_package(&mut self, app: &mut App, r: Request) -> Option<Request> {
        app.forge_mode.starting = r == Request::StartOwnForge;
        let r = self.start_once_built(app, r);
        app.forge_mode.starting = false;
        r
    }

    fn start_once_built(&mut self, app: &mut App, r: Request) -> Option<Request> {
        let variant = match &r {
            Request::StartOwn => Self::chosen_variant(app),
            Request::StartOwnVariant(text) => Ok(Some(text.clone())),
            Request::Launch(text) | Request::LaunchSimulation { variant: text, .. } => Ok(text.clone()),
            Request::StartWalkthrough | Request::StartMission(_) | Request::StartOwnForge => Ok(None),
            Request::Apply(Apply::Reload) if self.waiting == Waiting::Idle => Ok(None),
            _ => return Some(r),
        };
        let waits = variant.and_then(|v| self.package_first(app, v.as_deref(), &mut None, Then::Ask(r.clone())));
        match waits {
            Ok(true) => {
                app.pairing.start_failure = None;
                None
            }
            // The start says what is wrong.
            Ok(false) | Err(_) => Some(r),
        }
    }
}

pub(super) fn cannot(with: &With, level: &str, why: &str) -> String {
    format!("{} can't be built into {level}: {why}", with.name)
}

/// `at`, or where the camera is, looking the way it looks.
pub(super) fn walk_place(app: &App, at: Option<super::Vec3>) -> Destination {
    let camera = app.session.camera();
    let pos = at.unwrap_or_else(|| camera.eye());
    match agent_proto::sim::yaw_pitch(camera.forward().map(f64::from)) {
        Some((yaw, pitch)) => Destination::Place(Place { pos, yaw, pitch: pitch.clamp(-89.0, 89.0) }),
        None => Destination::Position(pos),
    }
}

#[cfg(all(test, unix))]
#[path = "with_package_tests.rs"]
mod tests;
