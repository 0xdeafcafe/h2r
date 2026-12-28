//! External-state fixtures for isolated Studio tours. These fixtures never
//! connect to a game, device or account. The same renderer draws their state.

mod assistant;
mod devices;
mod game;
mod games;
mod jobs;
mod pictures;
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
    app::{Action, package_doc},
    play::{LinkState, LinkTone, LinkView, warm::PlayState},
};

pub(super) const METHOD: &str = "tour.stand_in";
const HISTORY: &str = "studio-tour-history";
const OBJECT: u32 = 0x0100_0004;

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Game {
    #[default]
    None,
    Running,
    Playing,
    Drive,
}

impl Game {
    fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Running => "running",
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
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Upscale {
    None,
    Building,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Request {
    game: Option<Game>,
    devices: Option<Devices>,
    history: Option<History>,
    dirty: Option<Dirty>,
    assistant: Option<Assistant>,
    upscale: Option<Upscale>,
    profiler: Option<bool>,
    jobs: Option<bool>,
    training: Option<bool>,
    extract: Option<bool>,
    captures: Option<bool>,
    catalogue: Option<games::Catalogue>,
    vr: Option<vr::Vr>,
    picture: Option<pictures::Picture>,
    clear: bool,
}

impl Request {
    fn parse(value: &Value) -> Result<Self, agent_proto::RpcError> {
        let request: Self = serde_json::from_value(value.clone())
            .map_err(|why| err(code::INVALID_PARAMS, format!("{METHOD}: {why}")))?;
        if request.clear
            && (request.game.is_some()
                || request.devices.is_some()
                || request.history.is_some()
                || request.dirty.is_some()
                || request.assistant.is_some()
                || request.upscale.is_some()
                || request.profiler.is_some()
                || request.jobs.is_some()
                || request.training.is_some()
                || request.extract.is_some()
                || request.captures.is_some()
                || request.vr.is_some()
                || request.catalogue.is_some()
                || request.picture.is_some())
        {
            return Err(err(
                code::INVALID_PARAMS,
                "clear takes no other fixture choices",
            ));
        }
        Ok(request)
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Pose {
    game: Game,
    upscale: bool,
    profiler: bool,
    vr: bool,
    making: bool,
}

/// Installed only when main has validated `--serve --isolated`.
pub(super) struct StandIns {
    pose: Rc<Cell<Pose>>,
    /// The package made by this provider. Never take over an existing entry.
    history: Option<PathBuf>,
    assistant: Option<(crate::assistant::Settings, crate::assistant::connect::Links)>,
    chat: Option<crate::assistant::Assistant>,
    upscale: Option<crate::upscale::Job>,
    profiler: Option<crate::app::profiler::Profiler>,
    activity: Option<(crate::app::jobs::Jobs, tempfile::TempDir)>,
    training: Option<Box<crate::app::training::Training>>,
    extract: Option<crate::app::extract::Extract>,
    captures: Option<crate::app::films::Films>,
    vr: Option<Box<crate::app::vr_desk::VrDesk>>,
    picture: Option<pictures::Saved>,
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
        }
    }

    fn set(&mut self, app: &mut App, request: Request) -> Reply {
        if request.clear {
            self.remove_history(app)?;
            devices::apply(app, Devices::None);
            self.restore_assistant(app);
            self.restore_upscale(app);
            self.set_jobs(app, &Request {
                profiler: Some(false),
                jobs: Some(false),
                training: Some(false),
                extract: Some(false),
                captures: Some(false),
                vr: Some(vr::Vr::None),
                picture: Some(pictures::Picture::None),
                catalogue: Some(games::Catalogue::None),
                ..Request::default()
            })?;
            self.pose.set(Pose::default());
        } else {
            if let Some(history) = request.history {
                match history {
                    History::Entries => self.add_history(app)?,
                    History::None => self.remove_history(app)?,
                }
            }
            if request.dirty.is_some() {
                dirty_world(app)?;
            }
            if let Some(devices) = request.devices {
                devices::apply(app, devices);
            }
            if let Some(assistant) = request.assistant {
                match assistant {
                    Assistant::None => self.restore_assistant(app),
                    Assistant::Settings => {
                        self.restore_chat(app);
                        self.add_assistant(app)?;
                    }
                    Assistant::Conversation => {
                        if self.chat.is_none() {
                            self.restore_assistant(app);
                            let fixture = assistant::conversation(app);
                            self.chat = Some(std::mem::replace(&mut app.assistant, fixture));
                        }
                    }
                }
            }
            if let Some(upscale) = request.upscale {
                match upscale {
                    Upscale::None => self.restore_upscale(app),
                    Upscale::Building => self.add_upscale(app)?,
                }
            }
            self.set_jobs(app, &request)?;
            let mut pose = self.pose.get();
            if let Some(game) = request.game {
                pose.game = game;
            }
            pose.upscale = self.upscale.is_some();
            pose.profiler = self.profiler.is_some();
            pose.vr = self.vr.is_some();
            pose.making = self.picture.is_some() && app.imagegen.busy();
            self.pose.set(pose);
        }
        Ok(json!({"stand_in": true, "game": self.pose.get().game.name()}))
    }

    fn set_jobs(&mut self, app: &mut App, request: &Request) -> Result<(), agent_proto::RpcError> {
        if let Some(on) = request.jobs {
            if on && self.activity.is_none() {
                let (fixture, logs) = jobs::activity(&app.data_root()).map_err(failed)?;
                self.activity = Some((std::mem::replace(&mut app.jobs, fixture), logs));
            } else if !on && let Some((previous, _logs)) = self.activity.take() {
                app.jobs = previous;
            }
        }
        if let Some(on) = request.profiler {
            set_fixture(&mut self.profiler, &mut app.profiler, on, jobs::profiler);
        }
        if let Some(on) = request.training {
            let root = app.data_root();
            set_fixture(&mut self.training, &mut app.training, on, || Box::new(jobs::training(&root)));
        }
        if let Some(on) = request.extract {
            if on && self.extract.is_none() {
                let fixture = jobs::extract(app);
                self.extract = Some(std::mem::replace(&mut app.extract, fixture));
            } else if !on && let Some(previous) = self.extract.take() {
                app.extract = previous;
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
                if let Some(previous) = self.vr.take() {
                    app.vr_desk = previous;
                }
            } else {
                let previous = std::mem::replace(&mut app.vr_desk, Box::new(vr::desk(view)?));
                self.vr.get_or_insert(previous);
            }
        }
        if let Some(on) = request.captures {
            if on && self.captures.is_none() {
                let (fixture, path) = jobs::captures(&app.data_root()).map_err(failed)?;
                self.captures = Some(std::mem::replace(&mut app.films, fixture));
                app.show_film(&path);
            } else if !on && let Some(previous) = self.captures.take() {
                app.films = previous;
            }
        }
        Ok(())
    }

    fn add_history(&mut self, app: &mut App) -> Result<(), agent_proto::RpcError> {
        if self.history.is_some() {
            return Ok(());
        }
        let root = app.data_root();
        let package = root.join(::workspace::PACKAGES_DIR).join(HISTORY);
        if package.exists() {
            return Err(err(
                code::REFUSED,
                "The slot for the tour's History package is already occupied",
            ));
        }
        package_doc::new(&root, HISTORY, "Tour history").map_err(failed)?;
        self.history = Some(package);
        // Share the History capture test's two changes to an invented script.
        crate::app::package_journal::as_by("agent:tour-fixture", || {
            for score in [25, 50] {
                package_doc::put_item_file(
                    &root,
                    HISTORY,
                    content::package::Kind::Rules,
                    "rules/slayer.rules",
                    Default::default(),
                    &format!("rules \"Slayer\" 1\ntype slayer\nuses slayer\nsettings {{\n    score_limit = {score}\n}}\n"),
                )
                .map_err(failed)?;
            }
            Ok(())
        })?;
        app.packages_changed();
        Ok(())
    }

    fn remove_history(&mut self, app: &mut App) -> Result<(), agent_proto::RpcError> {
        if let Some(path) = &self.history {
            std::fs::remove_dir_all(path)
                .or_else(|why| {
                    if why.kind() == std::io::ErrorKind::NotFound {
                        Ok(())
                    } else {
                        Err(why)
                    }
                })
                .map_err(failed)?;
            self.history = None;
            app.packages_changed();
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
                on: On::Off,
            })
            .into();
            settings.servers = servers.into();
        });
        // Settings changes invalidate prior standings. Install the fixture's
        // cached answer after that invalidation, so it is ready on frame one.
        app.assistant.links = Links::signed_in_stand_in();
        Ok(())
    }

    fn restore_chat(&mut self, app: &mut App) {
        if let Some(chat) = self.chat.take() {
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

    fn add_upscale(&mut self, app: &mut App) -> Result<(), agent_proto::RpcError> {
        if self.upscale.is_some() {
            return Ok(());
        }
        let mut job = app.upscale.job();
        if job.busy || job.proposal.as_ref().is_some_and(|p| p.busy) {
            return Err(err(
                code::REFUSED,
                "A larger-pictures job is already running",
            ));
        }
        // The Upscale headless fixture's busy state, with a fixed result
        // count rather than a process or files from a previous run.
        let mut fixture = crate::upscale::Job::default();
        fixture.phase = "building";
        fixture.busy = true;
        fixture.settings = Some(texture_upscale::Settings {
            scale: 4,
            ..Default::default()
        });
        fixture.progress.written = 5_220;
        fixture.progress.visited = 5_220;
        fixture.progress.tag = "launcher_metal".into();
        let mut report = texture_upscale::Report::default();
        report.all.images = 8_420;
        report.additional_bytes = 50_400_000_000;
        report.seconds = [3_100, 4_100];
        fixture.tour_queue();
        fixture.report = Some(report);
        self.upscale = Some(std::mem::replace(&mut *job, fixture));
        Ok(())
    }

    fn restore_upscale(&mut self, app: &mut App) {
        if let Some(job) = self.upscale.take() {
            *app.upscale.job() = job;
        }
    }
}

impl Provider for StandIns {
    fn methods(&self) -> Vec<MethodDef> {
        vec![def(
            METHOD,
            "Select invented external state for captures in --serve --isolated. Game supplies invented session, object and rendering readings. Drive gives an open vehicle trial a fixed reading. Devices use the headless test board. History writes an invented package's entries in the private data directory. dirty makes one unsaved edit in the isolated level. Clear removes the stand-ins.",
            r#"{"game?":"none|running|playing|drive","devices?":"none|list|setup|debug|installing","history?":"none|entries","dirty?":"world","assistant?":"none|settings|conversation","upscale?":"none|building","profiler?":"boolean","jobs?":"boolean","training?":"boolean","extract?":"boolean","captures?":"boolean","vr?":"none|hold|comfort","catalogue?":"none|converting|failed|states","picture?":"none|file|paint|empty|upscale|draft|running|results","clear?":"boolean"}"#,
            r#"{"stand_in":"boolean","game":"none|running|playing|drive"}"#,
            r#"{"game":"running"}"#,
        )]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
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
    static CAPTURE: Cell<Pose> = const { Cell::new(Pose { game: Game::None, upscale: false, profiler: false, vr: false, making: false }) };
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
    (pose.upscale && reason == "larger-pictures")
        || (pose.game == Game::Drive && reason == "tag trial picture")
        || (pose.making && reason == "maker-picture")
}

/// Only the rendered link sees this fixture. Actual link state, capabilities
/// and transport stay as they are for any other API call.
pub(crate) fn vr_readings() -> bool {
    CAPTURE.get().vr
}

pub(crate) fn profiler_readings() -> bool {
    CAPTURE.get().profiler
}

pub(crate) fn game_readings() -> bool {
    CAPTURE.get().game != Game::None
}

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
    fixture.text = "Game running".into();
    fixture.can_stop = true;
    fixture.paired = true;
    fixture.why = None;
    fixture.into()
}

/// Reuse the live-object test's sampled placement, with the selected
/// real placement's transform, tag and object type.
fn selected_sample(app: &App) -> Option<live_mirror::Sample> {
    let (block, index) = app.session.selected()?;
    let marker = app
        .session
        .markers()
        .iter()
        .find(|m| m.block == block && m.index == index)?;
    let (kind, tag) = if block == scenario_edit::BlockKind::NetgameEquipment {
        let placed = app.session.scenario()?.object_tag(block, index)?;
        let vehicle = match &placed.group.0 {
            b"vehi" => Some(placed.id),
            b"vehc" => app
                .tags
                .tag_refs(placed.id, None)
                .links
                .into_iter()
                .filter(|link| link.via.starts_with("entries[") && link.via.ends_with("].object"))
                .map(|link| link.tag)
                .find(|&tag| app.tags.tag(tag).is_some_and(|t| &t.group.0 == b"vehi")),
            _ => return None,
        };
        (crate::play::select::VEHICLE, vehicle.or(Some(placed.id)))
    } else {
        (
            u8::try_from(scenario_edit::layout::block(block).object_type?).ok()?,
            marker.object,
        )
    };
    Some(live_mirror::Sample {
        epoch: 1,
        tick: game::TICK,
        stale: false,
        cameras: Vec::new(),
        players: Vec::new(),
        objects: vec![agent_proto::live::Object {
            id: OBJECT,
            position: marker.position,
            forward: marker.axes[0],
            up: marker.axes[2],
            scale: marker.scale,
            tag: tag.map(|id| id.0),
            placement: Some(u16::try_from(index).ok()?),
            kind,
            body: 1.0,
            ..Default::default()
        }],
    })
}

/// Netgame equipment can produce a vehicle without a direct placement
/// index in the live object table. Keep the underlying placement selected
/// and associate this object only while the private sample is on show.
pub(crate) fn selected_object(app: &App) -> Option<u32> {
    let (block, _) = app.session.selected()?;
    (CAPTURE.get().game != Game::None
        && block == scenario_edit::BlockKind::NetgameEquipment
        && app
            .pairing
            .shown
            .as_ref()?
            .objects
            .iter()
            .any(|o| o.id == OBJECT))
    .then_some(OBJECT)
}

pub(super) fn capture(pose: Pose, app: &mut App, draw: impl FnOnce(&mut App) -> Reply) -> Reply {
    let _scope = Restore(CAPTURE.replace(pose));
    let game = pose.game;
    let readings = (game != Game::None)
        .then(|| game::Readings::show(app, game == Game::Playing, game == Game::Drive));
    let live_selected = game != Game::None && app.pairing.shown.is_none();
    let given = live_selected.then(|| selected_sample(app)).flatten();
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
    let result = draw(app);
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
            reply["state"]["game"] = json!(game.name());
        }
        reply
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tour_stand_in_rejects_mixed_clear() {
        assert!(Request::parse(&json!({"game":"running","clear":true})).is_err());
    }

    #[test]
    fn tour_stand_in_game_view_lasts_only_for_the_capture() {
        let mut app = App::new();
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
    fn tour_stand_in_methods_are_reserved_for_isolated_serve() {
        let mut app = App::new();
        let mut window = super::super::Api::isolated();
        window.window = true;
        let denied = window.call(&mut app, METHOD, json!({"devices":"list"})).unwrap_err();
        assert_eq!(denied.code, code::REFUSED);
        assert!(app.devices.board.devices.is_empty());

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
