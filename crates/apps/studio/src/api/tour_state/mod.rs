//! External-state fixtures for isolated Studio tours. These fixtures never
//! connect to a game, device or account. The same renderer draws their state.

pub(super) mod console;
pub(super) mod example;
mod example_assets;
pub(super) mod playlists;
pub(super) mod play_checks;
pub(super) mod geometry;
mod rig;
pub(crate) mod assistant;
mod captures;
mod devices;
mod dialogs;
mod game;
mod games;
mod home;
mod jobs;
#[cfg(feature = "native")]
mod face;
#[cfg(feature = "native")]
pub(crate) mod join;
#[cfg(feature = "native")]
mod mocap;
mod pictures;
mod reading;
mod vr;

use devices::Devices;

use std::{cell::Cell, path::PathBuf, rc::Rc, sync::Arc};

use agent_proto::Phase;
use serde::Deserialize;
use serde_json::{Value, json};
use studio_proto::code;

use super::{MethodDef, Provider, Reply, def, err};
use crate::{
    App,
    app::Action,
    play::{LinkState, LinkTone, LinkView, warm::PlayState},
};

pub(super) const METHOD: &str = "tour.stand_in";
pub(crate) use game::{advance_drive, selected_object};

pub(crate) fn playing_roster() -> Option<crate::play::roster::Roster> {
    (CAPTURE.get().game == Game::Playing).then(game::roster)
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use jobs::history_pictures;

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Game {
    #[default]
    None,
    Running,
    Paused,
    Playing,
    Drive,
}

impl Game {
    fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Playing => "playing",
            Self::Drive => "drive",
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum History {
    None,
    Entries,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Dirty {
    World,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Assistant {
    None,
    Settings,
    Conversation,
    /// The panel at a moment of its drawing.
    #[serde(untagged)]
    At(assistant::moments::Moment),
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Upscale {
    None,
    Building,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Memory {
    Process,
    DataArrays,
    OnTheGpu,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Request {
    game: Option<Game>,
    memory: Option<Memory>,
    drive_frame: Option<PathBuf>,
    devices: Option<Devices>,
    buttons: Option<bool>,
    history: Option<History>,
    dialog: Option<dialogs::Dialog>,
    home_query: Option<String>,
    home_session: Option<home::Session>,
    home_disc: Option<home::Disc>,
    getting_ready: Option<reading::Reading>,
    dirty: Option<Dirty>,
    assistant: Option<Assistant>,
    assistant_scene: bool,
    #[cfg(feature = "native")]
    join: Option<join::State>,
    upscale: Option<Upscale>,
    profiler: Option<bool>,
    jobs: Option<bool>,
    job_state: Option<jobs::JobState>,
    training: Option<bool>,
    extract: Option<bool>,
    extract_file: Option<String>,
    captures: Option<bool>,
    catalogue: Option<games::Catalogue>,
    vr: Option<vr::Vr>,
    picture: Option<pictures::Picture>,
    update: Option<bool>,
    clear: bool,
}

impl Request {
    fn parse(value: &Value) -> Result<Self, agent_proto::RpcError> {
        let request: Self = serde_json::from_value(value.clone())
            .map_err(|why| err(code::INVALID_PARAMS, format!("{METHOD}: {why}")))?;
        #[cfg(feature = "native")]
        if request.clear && request.join.is_some() {
            return Err(err(code::INVALID_PARAMS, "clear takes no other fixture choices"));
        }
        if request.clear
            && (request.game.is_some()
                || request.memory.is_some()
                || request.drive_frame.is_some()
                || request.devices.is_some()
                || request.buttons.is_some()
                || request.history.is_some()
                || request.dialog.is_some()
                || request.home_query.is_some()
                || request.home_session.is_some()
                || request.home_disc.is_some()
                || request.getting_ready.is_some()
                || request.dirty.is_some()
                || request.assistant.is_some()
                || request.assistant_scene
                || request.upscale.is_some()
                || request.profiler.is_some()
                || request.jobs.is_some()
                || request.job_state.is_some()
                || request.training.is_some()
                || request.extract.is_some()
                || request.extract_file.is_some()
                || request.captures.is_some()
                || request.vr.is_some()
                || request.catalogue.is_some()
                || request.picture.is_some()
                || request.update.is_some())
        {
            return Err(err(
                code::INVALID_PARAMS,
                "clear takes no other fixture choices",
            ));
        }
        if request.drive_frame.is_some() && request.game != Some(Game::Drive) {
            return Err(err(code::INVALID_PARAMS, "drive_frame needs game: drive"));
        }
        if request.assistant_scene && !matches!(request.assistant, Some(Assistant::Conversation | Assistant::At(_))) {
            return Err(err(code::INVALID_PARAMS, "assistant_scene needs an assistant with a change to show, such as conversation"));
        }
        if request.job_state.is_some() && request.jobs != Some(true) {
            return Err(err(code::INVALID_PARAMS, "job_state needs jobs: true"));
        }
        if request.extract_file.is_some() && request.extract != Some(true) {
            return Err(err(code::INVALID_PARAMS, "extract_file needs extract: true"));
        }
        if request.home_query.as_ref().is_some_and(|query| query.len() > 4096 || query.chars().any(char::is_control)) {
            return Err(err(code::INVALID_PARAMS, "home_query takes one line of at most 4096 bytes"));
        }
        Ok(request)
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Pose {
    game: Game,
    memory: Option<Memory>,
    history: bool,
    baking: bool,
    home_session: Option<home::Session>,
    home_disc: Option<home::Disc>,
    reading: bool,
    upscale: bool,
    profiler: bool,
    vr: bool,
    making: bool,
    film: bool,
}

/// Installed only when main has validated `--serve --isolated`.
pub(super) struct StandIns {
    pose: Rc<Cell<Pose>>,
    /// The package made by this provider. Never take over an existing entry.
    history: Option<PathBuf>,
    assistant: Option<(crate::assistant::Settings, crate::assistant::connect::Links)>,
    chat: Option<(crate::assistant::Assistant, tempfile::TempDir)>,
    upscale: Option<crate::upscale::Job>,
    profiler: Option<crate::app::profiler::Profiler>,
    activity: Option<(crate::app::jobs::Jobs, tempfile::TempDir)>,
    training: Option<(Box<crate::app::training::Training>, tempfile::TempDir)>,
    extract: Option<crate::app::extract::Extract>,
    captures: Option<crate::app::films::Films>,
    vr: Option<(Box<crate::app::vr_desk::VrDesk>, tempfile::TempDir)>,
    picture: Option<pictures::Saved>,
    dialog: Option<dialogs::Dialog>,
}

impl StandIns {
    pub(super) fn new(pose: Rc<Cell<Pose>>) -> Self {
        Self {
            pose,
            history: None,
            assistant: None,
            chat: None,
            upscale: None,
            profiler: None,
            activity: None,
            training: None,
            extract: None,
            captures: None,
            vr: None,
            picture: None,
            dialog: None,
        }
    }

    fn set(&mut self, app: &mut App, request: Request) -> Reply {
        if request.clear {
            dialogs::clear(app, self.dialog.take());
            app.dialogs.tour_home_query = None;
            app.pairing.tour_drive_frame = None;
            if self.pose.get().reading {
                app.let_reading_go();
            }
            jobs::remove_history(app, &mut self.history)?;
            devices::apply(app, Devices::None);
            devices::buttons(app, false)?;
            #[cfg(feature = "native")]
            join::set(app, join::State::None).map_err(failed)?;
            app.update.stand_in(false);
            self.restore_assistant(app);
            self.restore_upscale(app);
            self.set_jobs(
                app,
                &Request {
                    profiler: Some(false),
                    jobs: Some(false),
                    training: Some(false),
                    extract: Some(false),
                    captures: Some(false),
                    vr: Some(vr::Vr::None),
                    picture: Some(pictures::Picture::None),
                    catalogue: Some(games::Catalogue::None),
                    ..Request::default()
                },
            )?;
            self.pose.set(Pose::default());
        } else {
            if let Some(history) = request.history {
                match history {
                    History::Entries => jobs::add_history(app, &mut self.history)?,
                    History::None => jobs::remove_history(app, &mut self.history)?,
                }
            }
            if request.dirty.is_some() {
                dirty_world(app)?;
            }
            if let Some(buttons) = request.buttons {
                devices::buttons(app, buttons)?;
            }
            if let Some(ready) = request.update {
                app.update.stand_in(ready);
            }
            if let Some(devices) = request.devices {
                devices::apply(app, devices);
            }
            if let Some(assistant) = &request.assistant {
                match assistant {
                    Assistant::None => self.restore_assistant(app),
                    Assistant::Settings => {
                        self.restore_chat(app);
                        self.add_assistant(app)?;
                    }
                    Assistant::At(at) => {
                        self.restore_assistant(app);
                        let (fixture, files) = assistant::moment(app, *at, request.assistant_scene).map_err(failed)?;
                        self.chat = Some((std::mem::replace(&mut app.assistant, fixture), files));
                    }
                    Assistant::Conversation => {
                        if self.chat.is_none() {
                            self.restore_assistant(app);
                            let (fixture, files) = assistant::conversation(app, request.assistant_scene).map_err(failed)?;
                            self.chat = Some((std::mem::replace(&mut app.assistant, fixture), files));
                        }
                    }
                }
            }
            #[cfg(feature = "native")]
            if let Some(state) = request.join {
                self.join(app, state)?;
            }
            if let Some(upscale) = &request.upscale {
                match upscale {
                    Upscale::None => self.restore_upscale(app),
                    Upscale::Building => pictures::upscale(app, &mut self.upscale)?,
                }
            }
            self.set_jobs(app, &request)?;
            if let Some(query) = request.home_query {
                app.dialogs.tour_home_query = Some(query);
            }
            if let Some(dialog) = request.dialog {
                dialogs::clear(app, self.dialog.take());
                dialogs::show(app, dialog)?;
                self.dialog = Some(dialog);
            }
            let mut pose = self.pose.get();
            if let Some(game) = request.game {
                app.pairing.tour_drive_frame = request.drive_frame.as_deref()
                    .map(|path| captures::drive_frame(&app.data_root(), path)).transpose()?;
                pose.game = game;
            }
            if request.memory.is_some() {
                pose.memory = request.memory;
            }
            pose.history = self.history.is_some();
            pose.baking = matches!(self.dialog, Some(dialogs::Dialog::Baking));
            if let Some(disc) = request.home_disc {
                pose.home_disc = Some(disc);
            }
            if let Some(reading) = request.getting_ready {
                pose.reading = reading::apply(app, reading);
            }
            if let Some(session) = request.home_session {
                pose.home_session = Some(session);
            }
            pose.upscale = self.upscale.is_some();
            pose.profiler = self.profiler.is_some();
            pose.vr = self.vr.is_some();
            pose.film = self.captures.is_some();
            pose.making = self.picture.is_some() && app.imagegen.busy();
            self.pose.set(pose);
        }
        Ok(json!({"stand_in": true, "game": self.pose.get().game.name()}))
    }

    fn set_jobs(&mut self, app: &mut App, request: &Request) -> Result<(), agent_proto::RpcError> {
        if let Some(on) = request.jobs {
            if on {
                let (fixture, logs) = jobs::activity(&app.data_root(), request.job_state).map_err(failed)?;
                let previous = std::mem::replace(&mut app.jobs, fixture);
                let original = self.activity.take().map_or(previous, |(jobs, _files)| jobs);
                self.activity = Some((original, logs));
            } else if !on && let Some((previous, _logs)) = self.activity.take() {
                app.jobs = previous;
            }
        }
        if let Some(on) = request.profiler {
            set_fixture(&mut self.profiler, &mut app.profiler, on, jobs::profiler);
        }
        if let Some(on) = request.training {
            if on && self.training.is_none() {
                let (fixture, files) = jobs::training(&app.data_root()).map_err(failed)?;
                self.training = Some((
                    std::mem::replace(&mut app.training, Box::new(fixture)),
                    files,
                ));
            } else if !on && let Some((previous, _files)) = self.training.take() {
                app.training = previous;
            }
        }
        if let Some(on) = request.extract {
            if on && self.extract.is_none() {
                let mut fixture = jobs::extract(app);
                jobs::pick_output(&mut fixture, request.extract_file.as_deref())?;
                self.extract = Some(std::mem::replace(&mut app.extract, fixture));
            } else if !on && let Some(previous) = self.extract.take() {
                app.extract = previous;
            } else if on {
                jobs::pick_output(&mut app.extract, request.extract_file.as_deref())?;
            }
        }
        if let Some(picture) = request.picture {
            pictures::set(app, &mut self.picture, picture).map_err(failed)?;
        }
        if let Some(catalogue) = request.catalogue {
            games::set(app, catalogue);
        }
        if let Some(view) = request.vr {
            if matches!(view, vr::Vr::None) {
                if let Some((previous, _files)) = self.vr.take() {
                    app.vr_desk = previous;
                }
            } else {
                let (fixture, files) = vr::desk(view, &app.data_root())?;
                let previous = std::mem::replace(&mut app.vr_desk, Box::new(fixture));
                let original = self.vr.take().map_or(previous, |(desk, _files)| desk);
                self.vr = Some((original, files));
            }
        }
        if let Some(on) = request.captures {
            if on && self.captures.is_none() {
                let (fixture, path) = captures::library(&app.data_root()).map_err(failed)?;
                self.captures = Some(std::mem::replace(&mut app.films, fixture));
                app.show_film(&path);
                let clip = app.films.clips.get(1).map(crate::app::films::Key::of_clip);
                app.films.pick(clip);
            } else if !on && let Some(previous) = self.captures.take() {
                app.films = previous;
            }
        }
        Ok(())
    }

    fn add_assistant(&mut self, app: &mut App) -> Result<(), agent_proto::RpcError> {
        use crate::assistant::{
            connect::Links,
            conversation::{Choice, Way},
            extras::{On, Server, Skill},
        };
        if self.assistant.is_some() {
            return Ok(());
        }
        let servers = [
            Server::of("material-catalogue", "/nonexistent/studio-tour-fixture").map_err(failed)?,
            Server::of("build-log", "/nonexistent/studio-tour-fixture").map_err(failed)?,
        ];
        let previous_link =
            std::mem::replace(&mut app.assistant.links, Links::signed_in_stand_in());
        self.assistant = Some((app.assistant.settings(), previous_link));
        let here = app.assistant_package().map(|id| On::Packages([id].into())).unwrap_or_default();
        // Set the list directly. Adding or testing a live server would
        // start it. These names are for the Settings rows alone.
        app.assistant_settings(|settings| {
            settings.choice = Choice::new(Way::Codex, crate::app::rush_session::Harness::Codex);
            settings.skills = [
                ("making-a-level", "Level editor"),
                ("writing-game-types", "Game type editor"),
                ("lighting-a-room", "Local folder"),
            ]
            .map(|(name, about)| Skill {
                name: name.into(),
                about: about.into(),
                from: "Tour stand-in".into(),
                on: if name == "writing-game-types" { On::Everywhere } else { here.clone() },
            })
            .into();
            settings.servers = servers.into();
        });
        // Settings changes invalidate prior standings. Install the fixture's
        // cached answer after that invalidation, so it is ready on frame one.
        app.assistant.links = Links::signed_in_stand_in();
        Ok(())
    }

    #[cfg(feature = "native")]
    fn join(&mut self, app: &mut App, state: join::State) -> Result<(), agent_proto::RpcError> {
        self.restore_assistant(app);
        if state != join::State::None {
            app.assistant_open();
            let previous = std::mem::replace(&mut app.assistant.links, state.links());
            self.assistant = Some((app.assistant.settings(), previous));
        }
        join::set(app, state).map_err(failed)
    }

    fn restore_chat(&mut self, app: &mut App) {
        if let Some((chat, _files)) = self.chat.take() {
            app.assistant = chat;
        }
    }

    fn restore_assistant(&mut self, app: &mut App) {
        self.restore_chat(app);
        if let Some((settings, links)) = self.assistant.take() {
            app.assistant_settings(|present| *present = settings);
            app.assistant.links = links;
        }
    }

    fn restore_upscale(&mut self, app: &mut App) {
        if let Some(job) = self.upscale.take() {
            *app.upscale.job() = job;
        }
    }
}

impl Provider for StandIns {
    fn methods(&self) -> Vec<MethodDef> {
        #[cfg_attr(not(feature = "native"), allow(unused_mut))]
        let mut all = vec![def(
            METHOD,
            "Select stand-in data for isolated headless captures. Choices supply the pages’ ordinary device, game, recording, job, catalogue, picture and conversation state. Dirty makes one unsaved edit in the isolated level. Update has a new ick wait in the title row. Clear removes the stand-ins.",
            r#"{"game?":"none|running|paused|playing|drive","memory?":"process|data-arrays|on-the-gpu","drive_frame?":"PNG inside the isolated data root","devices?":"none|empty|unlinked|untrusted|list|setup|debug|installing|failed","buttons?":"boolean","history?":"none|entries","dialog?":"move|move-new|close-unsaved|duplicate-package|baking","home_query?":"string","home_session?":"interrupted|missing-disc","home_disc?":"reading|refused","getting_ready?":"none|reading|failed","dirty?":"world","assistant?":"none|settings|conversation|empty|writing|conversations|starting|working|answering|answered|further|asking|question|stopped|lost|used-up|signed-out|nobody|opened|failed","assistant_scene?":"boolean","join?":"none|picking|first|words|making|options|short|kept|nobody|straight","upscale?":"none|building","profiler?":"boolean","jobs?":"boolean","job_state?":"running|failed|overflow","training?":"boolean","extract?":"boolean","extract_file?":"written file name","captures?":"boolean","vr?":"none|hold|comfort","catalogue?":"none|converting|compact|failed|states|new|done|unread|gone|no-room|older","picture?":"none|file|paint|empty|upscale|draft|running|results","update?":"boolean","clear?":"boolean"}"#,
            r#"{"stand_in":"boolean","game":"none|running|paused|playing|drive"}"#,
            r#"{"game":"running"}"#,
        ), rig::METHOD];
        // A page has no camera to read a body from.
        #[cfg(feature = "native")]
        all.extend([mocap::METHOD, face::METHOD]);
        all
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if method == rig::METHOD.name {
            return Some(rig::open(app, params));
        }
        #[cfg(feature = "native")]
        if method == mocap::METHOD.name {
            return Some(mocap::open(app, params));
        }
        #[cfg(feature = "native")]
        if method == face::METHOD.name {
            return Some(face::open(app, params));
        }
        (method == METHOD).then(|| self.set(app, Request::parse(params)?))
    }
}

fn set_fixture<T>(saved: &mut Option<T>, current: &mut T, on: bool, fixture: impl FnOnce() -> T) {
    if on && saved.is_none() {
        *saved = Some(std::mem::replace(current, fixture()));
    } else if !on && let Some(previous) = saved.take() {
        *current = previous;
    }
}

fn failed(why: impl std::fmt::Display) -> agent_proto::RpcError {
    err(code::FAILED, why.to_string())
}

fn dirty_world(app: &mut App) -> Result<(), agent_proto::RpcError> {
    if !app.session.is_open() {
        return Err(err(
            code::NO_DOCUMENT,
            "Open a level to give it an unsaved edit",
        ));
    }
    if app.session.is_dirty() {
        return Ok(());
    }
    let selected = app.session.selected();
    let marker = app
        .session
        .markers()
        .iter()
        .find(|m| selected == Some((m.block, m.index)))
        .or_else(|| app.session.markers().first())
        .ok_or_else(|| err(code::REFUSED, "The open level has no placement to nudge"))?;
    let [x, y, z] = marker.position;
    app.perform(
        Action::MovePlacement {
            block: marker.block,
            index: marker.index,
            position: [x + 1.0 / 128.0, y, z],
            ypr: None,
        },
        false,
    )
    .map_err(failed)?;
    Ok(())
}

thread_local! {
    static CAPTURE: Cell<Pose> = const { Cell::new(Pose { game: Game::None, memory: None, history: false, baking: false, home_session: None, home_disc: None, reading: false, upscale: false, profiler: false, vr: false, making: false, film: false }) };
}

struct Restore(Pose);

impl Drop for Restore {
    fn drop(&mut self) {
        CAPTURE.set(self.0);
    }
}

/// This fixed progress is deliberately mid-job, so it can already be
/// photographed in an otherwise settled frame.
pub(super) fn expected_activity(reason: &str) -> bool {
    let pose = CAPTURE.get();
    (pose.upscale && matches!(reason, "larger-pictures" | "upscale"))
        || (pose.reading && reason == "workspace")
        || (pose.game == Game::Drive && reason == "tag trial picture")
        || (pose.making && reason == "maker-picture")
}

pub(crate) fn home_reading() -> bool {
    matches!(CAPTURE.get().home_disc, Some(home::Disc::Reading))
}

pub(crate) fn baking() -> bool {
    CAPTURE.get().baking
}

pub(crate) fn home_disc_refusal() -> Option<(&'static str, &'static str)> {
    matches!(CAPTURE.get().home_disc, Some(home::Disc::Refused))
        .then_some(("Downloads/holiday.iso", "It opened, but there are no maps in it"))
}

pub(crate) fn vr_readings() -> bool {
    CAPTURE.get().vr
}

pub(crate) fn profiler_readings() -> bool {
    CAPTURE.get().profiler
}

fn driving() -> bool {
    CAPTURE.get().game == Game::Drive
}

pub(crate) fn memory_tab() -> Option<usize> {
    CAPTURE.get().memory.map(|view| match view {
        Memory::Process => 0,
        Memory::DataArrays => 1,
        Memory::OnTheGpu => 2,
    })
}

pub(crate) fn paused_tick() -> Option<u64> {
    (CAPTURE.get().game == Game::Paused).then_some(game::TICK)
}

pub(crate) fn game_readings() -> bool {
    CAPTURE.get().game != Game::None
}

/// Supply the captured frame with the same link view as the live toolbar.
pub(crate) fn displayed_link(app: &App, shown: Arc<LinkView>) -> Arc<LinkView> {
    if CAPTURE.get().game == Game::None {
        return shown;
    }
    let mut fixture = (*shown).clone();
    fixture.state = LinkState::Viewing {
        map: app.loaded_map().map(str::to_owned),
        phase: Some(Phase::Gameplay),
        tick: Some(game::TICK),
    };
    fixture.tone = LinkTone::View;
    fixture.paused = CAPTURE.get().game == Game::Paused;
    fixture.text = if fixture.paused { "Game paused" } else { "Game running" }.into();
    fixture.can_stop = true;
    fixture.paired = true;
    fixture.why = None;
    fixture.into()
}

pub(super) fn capture(pose: Pose, app: &mut App, draw: impl FnOnce(&mut App) -> Reply) -> Reply {
    let _scope = Restore(CAPTURE.replace(pose));
    let game = pose.game;
    let frame = if pose.film || matches!(game, Game::Drive | Game::Playing) {
        let tick = if pose.film { 135 * 30 } else { game::TICK };
        let picture = if game == Game::Drive && !pose.film {
            app.pairing.tour_drive_frame.as_ref()
        } else {
            None
        };
        Some(captures::picture(&app.data_root(), tick, picture).map_err(failed)?)
    } else {
        None
    };
    let frame =
        frame.map(|(picture, writer, dir)| (app.pairing.picture.replace(picture), writer, dir));
    let readings = (game != Game::None)
        .then(|| game::Readings::show(app, game));
    let given = (game != Game::None && app.pairing.shown.is_none()).then(|| {
        game::sample(
            game::selected_sample(app),
            game == Game::Playing,
            app.pairing.trying.on,
        )
    });
    let have_sample = given.is_some();
    let previous_stream = have_sample.then(|| {
        let stream =
            json!({"epoch":1, "name":app.loaded_map(), "checksum":app.session.source_checksum()});
        app.pairing.shown = given;
        std::mem::replace(&mut app.pairing.stream_map, stream)
    });
    let play = app.pairing.play_state;
    if game == Game::Playing {
        app.pairing.play_state = PlayState::Playing;
    }
    let baking = pose.baking.then(|| {
        let maps = dialogs::bake_levels(app);
        let inspection = maps.first().map(|map| (map.clone(), Some(0), None));
        let inspection = std::mem::replace(&mut app.light_bake.dialog.inspect, inspection);
        let queue = std::mem::replace(&mut app.light_bake.queue, dialogs::bake_queue(maps));
        (queue, inspection)
    });
    let extraction = home_reading().then(|| {
        let reading = crate::app::workspace::Workspace::tour_reading(app.data_root());
        std::mem::replace(&mut app.workspace, reading)
    });
    let home = pose.home_session.map(|session| home::show(app, session));
    let result = draw(app);
    if let Some((queue, inspection)) = baking {
        app.light_bake.queue = queue;
        app.light_bake.dialog.inspect = inspection;
    }
    if let Some(workspace) = extraction {
        app.workspace = workspace;
    }
    if let Some((held, safe)) = home {
        (app.frame.held_session, app.frame.safe_start) = (held, safe);
    }
    if let Some((previous, _writer, _dir)) = frame {
        app.pairing.picture = previous;
    }
    if let Some(readings) = readings {
        readings.restore(app);
    }
    app.pairing.play_state = play;
    if let Some(stream) = previous_stream {
        app.pairing.shown = None;
        app.pairing.stream_map = stream;
    }
    result.map(|mut reply| {
        if reply["state"].is_object() {
            reply["state"]["game"] = json!(if game == Game::Drive {
                "running"
            } else {
                game.name()
            });
        }
        reply
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_tab_is_scoped_to_the_capture() {
        let request = Request::parse(&json!({"memory":"data-arrays"})).unwrap();
        assert_eq!(memory_tab(), None);
        let scoped = Restore(CAPTURE.replace(Pose { memory: request.memory, ..Pose::default() }));
        assert_eq!(memory_tab(), Some(1));
        drop(scoped);
        assert_eq!(memory_tab(), None);
        assert!(Request::parse(&json!({"memory":"unknown"})).is_err());
    }

    #[test]
    fn home_search_rejects_multiline_text_and_keeps_the_accepted_query() {
        let mut app = App::new();
        let mut api = super::super::Api::isolated();
        api.call(&mut app, METHOD, json!({"home_query":"gulch"})).unwrap();
        assert_eq!(app.dialogs.tour_home_query.as_deref(), Some("gulch"));
        let error = api.call(&mut app, METHOD, json!({"home_query":"first\nsecond"})).unwrap_err();
        assert_eq!(error.code, code::INVALID_PARAMS);
        assert_eq!(app.dialogs.tour_home_query.as_deref(), Some("gulch"));
    }

    #[test]
    fn tour_stand_in_rejects_mixed_clear() {
        assert!(Request::parse(&json!({"game":"running","clear":true})).is_err());
    }

    #[test]
    fn paused_view_only_holds_the_isolated_capture() {
        let mut app = App::new();
        let play = crate::play::Play::new();
        let view = Arc::new(play.link_view(&app));
        let got = capture(Pose { game: Game::Paused, ..Pose::default() }, &mut app, |app| {
            let shown = displayed_link(app, view.clone());
            assert!(shown.paired && shown.paused);
            assert_eq!(paused_tick(), Some(game::TICK));
            assert_eq!(app.pairing.engine_live.session.as_ref().unwrap().paused, Some(true));
            Ok(json!({"state":{}}))
        }).unwrap();
        assert_eq!(got["state"]["game"], "paused");
        assert_eq!(paused_tick(), None);
        assert!(!displayed_link(&app, view).paired);
    }

    #[test]
    fn tour_stand_in_game_view_lasts_only_for_the_capture() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(root.path().join("data"));
        let play = crate::play::Play::new();
        let view = Arc::new(play.link_view(&app));
        assert!(!displayed_link(&app, view.clone()).paired);
        let got = capture(
            Pose {
                game: Game::Playing,
                upscale: true,
                ..Pose::default()
            },
            &mut app,
            |app| {
                assert_eq!(app.pairing.play_state, PlayState::Playing);
                assert!(displayed_link(app, view.clone()).paired);
                assert!(app.pairing.engine_live.session_key().is_some());
                assert!(expected_activity("larger-pictures"));
                assert!(!expected_activity("World picture"));
                Ok(json!({"state":{}}))
            },
        )
        .unwrap();
        assert_eq!(got["state"]["game"], "playing");
        assert_eq!(app.pairing.play_state, PlayState::Idle);
        assert!(app.pairing.engine_live.session_key().is_none());
        assert!(!displayed_link(&app, view).paired);
        assert!(!expected_activity("larger-pictures"));
    }

    #[test]
    fn tour_stand_in_clear_puts_recordings_jobs_and_conversation_away() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(root.path().join("data"));
        let mut api = super::super::Api::isolated();
        api.call(
            &mut app,
            METHOD,
            json!({
                "profiler":true, "jobs":true, "assistant":"conversation"
            }),
        )
        .unwrap();
        assert_eq!(app.profiler.showing().unwrap().frames.len(), 200);
        assert_eq!(app.jobs.running().count(), 1);
        assert_eq!(app.jobs.failed().len(), 1);
        let id = app.assistant.shown.as_deref().unwrap();
        assert_eq!(app.assistant.talk(id).unwrap().asks.len(), 1);

        api.call(&mut app, METHOD, json!({"clear":true})).unwrap();
        assert_eq!(app.jobs.running().count(), 0);
        assert!(app.profiler.files.list().is_empty());
        assert!(app.assistant.shown.is_none());
    }

    #[test]
    fn each_moment_of_the_assistant_is_a_stand_in() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(root.path().join("data"));
        let mut api = super::super::Api::isolated();
        let names = [
            "empty", "writing", "conversations", "starting", "working", "answering", "answered", "further", "asking", "question", "stopped",
            "lost", "used-up", "signed-out", "nobody", "opened", "failed",
        ];
        for (name, at) in names.into_iter().zip(assistant::moments::Moment::ALL) {
            api.call(&mut app, METHOD, json!({"assistant": name})).unwrap();
            assert!(app.assistant.get(at.id()).is_some(), "{name}");
            assert_eq!(app.assistant.shown.as_deref(), at.is_shown().then_some(at.id()), "{name}");
        }
        assert!(api.call(&mut app, METHOD, json!({"assistant": "no-such-moment"})).is_err());
        assert!(api.call(&mut app, METHOD, json!({"assistant_scene": true})).is_err());
        assert!(api.call(&mut app, METHOD, json!({"assistant": "answered", "assistant_scene": true})).is_err(), "no level is open");
        api.call(&mut app, METHOD, json!({"clear":true})).unwrap();
        assert!(app.assistant.shown.is_none());
    }

    #[test]
    fn each_way_a_device_can_stand_is_a_stand_in() {
        let mut app = App::new();
        let mut api = super::super::Api::isolated();
        let mut give = |app: &mut App, name: &str| {
            api.call(app, METHOD, json!({"devices": name})).unwrap();
        };
        give(&mut app, "empty");
        assert!(app.devices.has_machine() && app.devices.board.looked && app.devices.shown().is_none());
        give(&mut app, "unlinked");
        assert!(app.devices.shown().is_some_and(|d| app.devices.unlinked(&d.id)));
        give(&mut app, "untrusted");
        assert!(app.devices.shown().is_some_and(|d| d.reach == crate::devices::Reach::Untrusted));
        give(&mut app, "failed");
        assert!(app.devices.board.runs.iter().any(|r| r.failed()));
        give(&mut app, "none");
        assert!(!app.devices.has_machine());
    }

    #[test]
    fn tour_stand_in_methods_are_reserved_for_isolated_serve() {
        for name in [METHOD, rig::METHOD.name, mocap::METHOD.name, face::METHOD.name] {
            assert!(!super::super::Api::new().methods().iter().any(|d| d.name == name));
            assert!(super::super::Api::isolated().methods().iter().any(|d| d.name == name));
        }
        let mut app = App::new();
        let mut window = super::super::Api::isolated();
        window.window = true;
        let denied = window
            .call(&mut app, METHOD, json!({"devices":"list"}))
            .unwrap_err();
        assert_eq!(denied.code, code::REFUSED);
        assert!(app.devices.board.devices.is_empty());
        for fields in [
            json!({"game":"running","memory":"data-arrays"}),
            json!({"extract":true,"extract_file":"warthog.glb"}),
            json!({"dialog":"close-unsaved","home_query":"gulch"}),
            json!({"jobs":true,"job_state":"running","catalogue":"no-room"}),
            json!({"picture":"draft","vr":"hold"}),
        ] {
            assert_eq!(window.call(&mut app, METHOD, fields).unwrap_err().code, code::REFUSED);
        }

        assert!(
            !super::super::Api::new()
                .methods()
                .iter()
                .any(|d| d.name == METHOD)
        );
        assert!(
            super::super::Api::isolated()
                .methods()
                .iter()
                .any(|d| d.name == METHOD)
        );
    }
}
