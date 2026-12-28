//! External-state fixtures for isolated Studio tours. These fixtures never
//! connect to a game, device or account. The same renderer draws their state.

pub(super) mod console;
pub(super) mod example;
mod example_assets;
pub(super) mod playlists;
pub(super) mod geometry;
mod rig;

use std::{cell::Cell, path::PathBuf, rc::Rc, sync::Arc};

use agent_proto::Phase;
use serde::Deserialize;
use serde_json::{Value, json};
use studio_proto::code;

use super::{MethodDef, Provider, Reply, def, err};
use crate::{
    App,
    app::{Action, device_hub::stand_in, package_doc},
    devices::{Board, Kind},
    play::{LinkState, LinkTone, LinkView, warm::PlayState},
};

const METHOD: &str = "tour.stand_in";
const HISTORY: &str = "studio-tour-history";
const OBJECT: u32 = 0x0100_0004;

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Game {
    #[default]
    None,
    Running,
    Playing,
}

impl Game {
    fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Running => "running",
            Self::Playing => "playing",
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Devices {
    None,
    List,
    Setup,
    Debug,
    Installing,
}

#[derive(Deserialize)]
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
                || request.upscale.is_some())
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
}

/// Installed only when main has validated `--serve --isolated`.
pub(super) struct StandIns {
    pose: Rc<Cell<Pose>>,
    /// The package made by this provider. Never take over an existing entry.
    history: Option<PathBuf>,
    assistant: Option<(crate::assistant::Settings, crate::assistant::connect::Links)>,
    upscale: Option<crate::upscale::Job>,
}

impl StandIns {
    pub(super) fn new(pose: Rc<Cell<Pose>>) -> Self {
        Self {
            pose,
            history: None,
            assistant: None,
            upscale: None,
        }
    }

    fn set(&mut self, app: &mut App, request: Request) -> Reply {
        if request.clear {
            self.remove_history(app)?;
            apply_devices(app, Devices::None);
            self.restore_assistant(app);
            self.restore_upscale(app);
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
                apply_devices(app, devices);
            }
            if let Some(assistant) = request.assistant {
                match assistant {
                    Assistant::None => self.restore_assistant(app),
                    Assistant::Settings => self.add_assistant(app)?,
                }
            }
            if let Some(upscale) = request.upscale {
                match upscale {
                    Upscale::None => self.restore_upscale(app),
                    Upscale::Building => self.add_upscale(app)?,
                }
            }
            let mut pose = self.pose.get();
            if let Some(game) = request.game {
                pose.game = game;
            }
            pose.upscale = self.upscale.is_some();
            self.pose.set(pose);
        }
        Ok(json!({"stand_in": true, "game": self.pose.get().game.name()}))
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

    fn restore_assistant(&mut self, app: &mut App) {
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
            "Select invented external state for captures in --serve --isolated. Game is appearance plus an optional sample of the selected real placement. Devices use the headless test board. History writes an invented package's entries in the private data directory. dirty makes one unsaved edit in the isolated level. Clear removes the stand-ins.",
            r#"{"game?":"none|running|playing","devices?":"none|list|setup|debug|installing","history?":"none|entries","dirty?":"world","assistant?":"none|settings","upscale?":"none|building","clear?":"boolean"}"#,
            r#"{"stand_in":"boolean","game":"none|running|playing"}"#,
            r#"{"game":"running"}"#,
        ), rig::METHOD]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if method == rig::METHOD.name {
            return Some(rig::open(app, params));
        }
        (method == METHOD).then(|| self.set(app, Request::parse(params)?))
    }
}

fn failed(why: impl std::fmt::Display) -> agent_proto::RpcError {
    err(code::FAILED, why.to_string())
}

fn device_board(pose: Devices) -> Board {
    let board = stand_in::board();
    match pose {
        Devices::None => Board::default(),
        Devices::List => board,
        Devices::Setup => Board {
            set_up: Some(stand_in::set_up(Kind::AppleTv)),
            ..board
        },
        Devices::Debug => Board {
            live: vec![stand_in::live("tv", stand_in::LIVE)],
            ..board
        },
        Devices::Installing => Board {
            runs: vec![stand_in::run("tv")],
            ..board
        },
    }
}

fn apply_devices(app: &mut App, pose: Devices) {
    if matches!(pose, Devices::None) {
        app.devices = Default::default();
    } else {
        stand_in::give(app, device_board(pose));
        app.devices.picked =
            matches!(pose, Devices::Debug | Devices::Installing).then(|| "tv".to_owned());
        app.devices.performance = matches!(pose, Devices::Debug).then(|| "tv".to_owned());
    }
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
    static CAPTURE: Cell<Pose> = const { Cell::new(Pose { game: Game::None, upscale: false }) };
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
    CAPTURE.get().upscale && reason == "larger-pictures"
}

/// Only the rendered link sees this fixture. Actual link state, capabilities
/// and transport stay as they are for any other API call.
pub(crate) fn displayed_link(app: &App, shown: Arc<LinkView>) -> Arc<LinkView> {
    if CAPTURE.get().game == Game::None {
        return shown;
    }
    let mut fixture = (*shown).clone();
    fixture.state = LinkState::Viewing {
        map: app.loaded_map().map(str::to_owned),
        phase: Some(Phase::Gameplay),
        tick: Some(1),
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
        tick: 1,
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
    fn tour_stand_in_rejects_mixed_clear_and_reuses_device_fixtures() {
        assert!(Request::parse(&json!({"game":"running","clear":true})).is_err());
        assert_eq!(device_board(Devices::List).devices.len(), 6);
        assert!(device_board(Devices::Setup).set_up.is_some());
        assert_eq!(device_board(Devices::Debug).live[0].device, "tv");
        assert_eq!(device_board(Devices::Installing).runs[0].device, "tv");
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
            },
            &mut app,
            |app| {
                assert_eq!(app.pairing.play_state, PlayState::Playing);
                assert!(displayed_link(app, view.clone()).paired);
                assert!(expected_activity("larger-pictures"));
                assert!(!expected_activity("World picture"));
                Ok(json!({"state":{}}))
            },
        )
        .unwrap();
        assert_eq!(got["state"]["game"], "playing");
        assert_eq!(app.pairing.play_state, PlayState::Idle);
        assert!(!displayed_link(&app, view).paired);
        assert!(!expected_activity("larger-pictures"));
    }

    #[test]
    fn tour_stand_in_methods_are_reserved_for_isolated_serve() {
        for name in [METHOD, rig::METHOD.name] {
            assert!(!super::super::Api::new().methods().iter().any(|d| d.name == name));
            assert!(super::super::Api::isolated().methods().iter().any(|d| d.name == name));
        }
    }
}
