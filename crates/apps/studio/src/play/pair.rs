//! Finding the games to pair with, and the agent API's way into pairing.
//!
//! * [`Finder`]: looks for running games on its own thread (the games'
//!   default sockets in the agents directory, `agent_proto::discover`, and
//!   the other sockets `launch::discover` lists) and keeps the last answer.
//! * [`Notice`]: what the editor says when it sees a game it is not paired
//!   with, and whether that game's map is the one open here.
//! * [`Bridge`]: on [`crate::App`], where `game.*` (`crate::api::game_link`)
//!   leaves requests for [`super::Play`] and reads what it published, since
//!   the pairing itself lives with the window.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use agent_proto::Endpoint;
use agent_proto::discover::{self, Found, MapMatch};
use serde_json::Value;

use super::need::Need;
use super::{LinkState, LinkTone, LinkView, launch};

/// How often the finder looks again.
pub const SCAN_EVERY: Duration = Duration::from_secs(1);

/// The directory game discovery is pointed at instead of the user's agents
/// directory, once [`isolate_discovery`] has run.
static ISOLATED: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Point game discovery at an empty directory of this process's own, for
/// the rest of the process: headless runs (the tests, `--screenshot`) must
/// never find, probe or connect to a game the user has running. Idempotent.
pub fn isolate_discovery() {
    ISOLATED.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("h2-studio-no-games-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        dir
    });
}

/// The isolated discovery directory, when discovery is isolated.
pub fn isolated() -> Option<&'static std::path::Path> {
    ISOLATED.get().map(PathBuf::as_path)
}

/// Where games publish their sockets as far as this process looks.
pub fn agents_dir() -> PathBuf {
    isolated().map_or_else(discover::dir, PathBuf::from)
}

/// What a scan does: the games it found.
pub type ScanFn = Arc<dyn Fn() -> Vec<Found> + Send + Sync>;

/// The scan the editor runs: the agents directory (leftover sockets are
/// removed there), and the other sockets `launch::discover` knows (Play's
/// own, `$H2_AGENT`, the default `h2 serve` socket), which are never
/// removed.
pub fn default_scan() -> Vec<Found> {
    let dir = agents_dir();
    let mut found = discover::scan(&dir, discover::PROBE_TIMEOUT);
    if isolated().is_some() {
        return found;
    }
    let others: Vec<PathBuf> = launch::discover()
        .into_iter()
        .filter(|p| discover::is_socket(p) && p.parent() != Some(dir.as_path()))
        .collect();
    found.extend(discover::scan_paths(&others, discover::PROBE_TIMEOUT, false));
    found
}

/// Looks for games now and then, off the UI thread.
pub struct Finder {
    scan: ScanFn,
    pending: Option<Receiver<Vec<Found>>>,
    last: Option<Instant>,
    /// The last scan's games.
    pub games: Vec<Found>,
    /// A scan has finished at least once.
    pub scanned: bool,
}

impl Default for Finder {
    fn default() -> Self {
        Self::with_scan(Arc::new(default_scan))
    }
}

impl Finder {
    pub fn with_scan(scan: ScanFn) -> Finder {
        Finder {
            scan,
            pending: None,
            last: None,
            games: Vec::new(),
            scanned: false,
        }
    }

    /// Once a frame: takes a finished scan, starts the next when due.
    ///
    /// `skip` names games that are never offered (a batch playtest worker,
    /// [`super::session::Resolver::is_worker`]).
    pub fn poll(&mut self, skip: impl Fn(&Found) -> bool) -> bool {
        let mut refreshed = false;
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(found) => {
                    refreshed = true;
                    self.games = found.into_iter().filter(|g| !skip(g)).collect();
                    self.scanned = true;
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let due = self.last.is_none_or(|t| t.elapsed() >= SCAN_EVERY);
        if self.pending.is_none() && due {
            self.start();
        }
        refreshed
    }

    /// Looks again at the next [`Finder::poll`].
    pub fn look_again(&mut self) {
        self.last = None;
    }

    /// A child exit is newer than either a cached or an in-flight scan.
    pub(super) fn forget(&mut self, endpoint: &Endpoint) {
        self.games.retain(|g| &g.endpoint() != endpoint);
        self.pending = None;
        self.look_again();
    }

    fn start(&mut self) {
        self.last = Some(Instant::now());
        let (tx, rx) = mpsc::channel();
        let scan = Arc::clone(&self.scan);
        let spawned = std::thread::Builder::new()
            .name("h2studio-find".into())
            .spawn(move || {
                let _ = tx.send(scan());
            });
        if spawned.is_ok() {
            self.pending = Some(rx);
        }
    }

    /// The games that answered (a busy listener may be a game loading, but
    /// is not offered).
    pub fn running(&self) -> Vec<&Found> {
        self.games.iter().filter(|g| g.status.is_some()).collect()
    }
}

/// The game reports the cache header name, which a renamed document can retain.
pub(crate) fn map_match(app: &crate::App, game: Option<&str>) -> MapMatch {
    let by_name = MapMatch::of(app.loaded_map(), game);
    let cache = app.session.source_identity().map(|(name, _)| name);
    if by_name == MapMatch::Different && MapMatch::of(cache, game) == MapMatch::Same {
        MapMatch::Same
    } else {
        by_name
    }
}

/// What the editor tells the user about a game it can pair with.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    /// For the game link pill.
    pub short: String,
    /// The pill's tone: green for the open map's game, amber for another
    /// map's, grey when the map is not known.
    pub tone: LinkTone,
    /// The relationship between the game's map and the editor's.
    pub text: String,
    /// The one running game's socket; `None` with several games.
    pub socket: Option<PathBuf>,
    pub map: Option<String>,
    pub matches: MapMatch,
}

/// The notice for the games the finder sees, when not paired.
pub fn notice(games: &[&Found], app: &crate::App) -> Option<Notice> {
    match games {
        [] => None,
        [g] => {
            let map = g.map();
            let m = map_match(app, map);
            let shown = map.unwrap_or("no map yet");
            let text = match m {
                MapMatch::Same => format!("Halo 2 is running {shown}, the map open here."),
                MapMatch::Different => format!(
                    "Halo 2 is running {shown}. The editor has {} open.",
                    app.loaded_map().unwrap_or("-")
                ),
                MapMatch::Unknown => format!("Halo 2 is running ({shown})."),
            };
            let (short, tone) = match (m, map) {
                (MapMatch::Different, Some(map)) => (format!("Engine on {map} \u{b7} unpaired"), LinkTone::Warn),
                (MapMatch::Same, _) => ("Engine found \u{b7} unpaired".to_owned(), LinkTone::Live),
                _ => ("Engine found \u{b7} unpaired".to_owned(), LinkTone::Idle),
            };
            Some(Notice {
                short,
                tone,
                text,
                socket: Some(g.path.clone()),
                map: map.map(str::to_owned),
                matches: m,
            })
        }
        many => Some(Notice {
            short: format!("{} engines found \u{b7} unpaired", many.len()),
            tone: LinkTone::Idle,
            text: format!("{} Halo 2 games are running.", many.len()),
            socket: None,
            map: None,
            matches: MapMatch::Unknown,
        }),
    }
}

/// What the grip inspector is asked to do (`play::grip`).
#[derive(Clone, Debug, PartialEq)]
pub enum GripOp {
    /// Read a `vr-grip` file; none names the packaged shotgun's.
    Open(Option<std::path::PathBuf>),
    Begin,
    /// The drag's newest contact, world units.
    Drag([f32; 3]),
    End,
    Undo,
    Save,
}

/// A request left for [`super::Play`].
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Pair(Endpoint),
    PairSocket(Endpoint),
    Unpair,
    Apply(super::Apply),
    Play,
    PlayAnswer(super::playtest::Prompt, String),
    /// Stop: back to the map; the own game stays loaded, paused
    /// (`play::warm`).
    Stop,
    /// `game.stop`: end the own game now, kept or not.
    EndGame,
    /// `game.start`: the own game, in editor mode, on the open map.
    StartOwn,
    /// Retry a saved failure on the open level with its requested physics.
    RetryCheck { world: u64, position: Option<super::Vec3>, physics: Option<play_check::Game> },
    /// The open map's game at rest: the own game in editor mode with the
    /// simulation unmounted (`--editor-hold`, `sim.mount`), drawing the
    /// Editor camera, not shown; Play mounts it in place
    /// (docs/apps/studio/game-view.md, "The game at rest").
    StartAtRest,
    StartWalkthrough,
    /// `campaign.play`: the own game on the open map, played as this
    /// campaign mission with its settings.
    StartMission(Box<content::campaign_list::LevelInfo>),
    /// `game.settings {game_audio}`: the own game opens its audio device or not.
    GameAudio(bool),
    /// Rebuild a held editor game only when its own document changed setup.
    SetupChanged(String),
    /// Play a sandbox once, scoped to the document whose setup was validated.
    TryMix { document: String, world: u64, setup: super::setup::Setup },
    StartOwnVariant(String),
    /// Preview the built package map in Studio's own game.
    StartPackage(super::launch::PackageMap),
    /// Play the level's file for the original Xbox in Studio's own game, with
    /// what is ours switched off (`play::as_xbox`).
    StartXbox(super::launch::PackageMap),
    /// `game.start {forge: true}`, the Game panel's Forge start: the own
    /// game, in editor mode and in Forge, on the open map, opening with
    /// the open Forge document when it is a variant of that map
    /// (docs/apps/studio/game-view.md, "Forge in the own game").
    StartOwnForge,
    /// `game.start {bots}`: the bots every later start of the own game
    /// seats, as the Launch dialog's list sets them (`play::start`).
    Bots(Option<boot::editor_bots::Request>),
    /// A Forge document edit for the own game in Forge: `forge.propose`.
    ForgePropose(forge_doc::Op),
    ForgeProposeBatch(Vec<forge_doc::Op>),
    ForgeTool(agent_proto::forge::Tool),
    /// The own game in Forge's things: `forge.things`.
    ForgeThings,
    /// `stage.open`: the own game, in editor mode, on the content stage's
    /// package (`play::stage`). It needs no open map.
    StartStage,
    /// A VR test on an explicitly selected scene. The editor document stays open.
    StartVrScene(super::vr_scene::Scene),
    PreviewRules {
        params: Value,
        hash: String,
        carrier: Option<String>,
    },
    Edit(bool),
    /// The grip inspector (`game.grip`).
    Grip(GripOp),
    /// One scoped handoff, ability or list read from the World toolbar.
    Possession(u64),
    /// A tag tried in the game, from its Preview pane or `preview.try`
    /// (`play::try_it`).
    Try(super::try_it::Op),
    /// The VR section (`game.vr`).
    Vr(super::vr::VrOp),
    /// The VR bench (`vr.bench.*`).
    Bench(super::vr_bench::BenchOp),
    /// The VR editor (`vr.editor.*`).
    VrEditor(super::vr_editor::EditorOp),
    Pause,
    /// Leave the simulation mounted and the selected camera alone for session.step.
    PauseTicks,
    Resume,
    Step(u64),
    MovePlayer(super::presence::PlayerMove),
    PlayerMoveRefused(super::feedback::MoveContext, String),
    /// Block-out's Play here: the player to the World camera's ground point.
    PlayHere,
    /// **Walk here**: the Spartan at a point (else the World camera's
    /// ground point), facing the camera's heading, in the game at rest
    /// with its simulation mounted (docs/apps/studio/editor-play.md, "Walk
    /// here and Launch").
    WalkHere(Option<scenario_edit::geometry::Vec3>),
    /// **Put it back** beside Moved: the live object `object` (its datum and
    /// its kind in the stream) goes to where the level has it.
    PutBack { object: (u32, u8), pos: scenario_edit::geometry::Vec3, forward: scenario_edit::geometry::Vec3, up: scenario_edit::geometry::Vec3 },
    /// Into the level's own vehicle: walks to it first where nobody plays
    /// (`play::possession`).
    GetIn((scenario_edit::BlockKind, usize)),
    /// The game at rest on the open level, for something that reads or
    /// drives it (`play::need`).
    Need(super::need::Need),
    /// Run the held level in place with the free camera and no player move.
    Simulate,
    /// The Edit/Play switch (`game.mode`, the bar's button, F6): `play` is
    /// the mode asked for, `here` the Spartan to the camera
    /// (`play::mode_switch`).
    Mode { play: bool, here: bool },
    /// **Launch**: a fresh start of the level as a normal game, in the
    /// variant text given (a multiplayer game type), else the level's own
    /// start (a campaign mission from its start).
    Launch(Option<String>),
    /// Seats and host pacing travel with this request, even if another
    /// launch is already queued or this one is refused before it starts.
    LaunchSimulation {
        variant: Option<String>,
        bots: boot::editor_bots::Request,
        speed: u8,
    },
    /// The film player (`play::film`, docs/apps/studio/films.md): start the
    /// session on a film, or drive the film it plays.
    Film(crate::app::films::FilmOp),
    /// Seat a trained clanker in the paired game (`play::clankers`).
    Seat(agent_proto::bot_seats::AddParams),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Finder,
    Named,
}

impl Request {
    pub fn refusal(&self, link: &LinkView) -> Option<&'static str> {
        match self {
            // Kept until the game at rest shows the level.
            _ if link.waits(self) => None,
            _ if link.game_never && self.starts_game() => Some(GAME_NEVER),
            Self::Play | Self::PlayAnswer(..) | Self::StartVrScene(_)
                if matches!(link.state, LinkState::Connecting | LinkState::Reconnecting { .. } | LinkState::Waiting { .. }) => {
                Some("wait for the game link to connect or cancel it")
            }
            Self::Play | Self::PlayAnswer(..) | Self::StartPackage(_) | Self::StartXbox(_) | Self::StartVrScene(_)
                if link.playtest_busy =>
            {
                Some("a playtest is already in progress")
            }
            Self::Play | Self::PlayAnswer(..) if !link.can_play => Some("open a scenario first"),
            Self::WalkHere(_) | Self::Simulate | Self::Mode { .. } | Self::GetIn(_) if !link.paired || link.own.is_none() => {
                Some("wait until the live view of the level is ready")
            }
            Self::PutBack { .. } if !link.paired => Some("no game runs with it in"),
            Self::Need(_) if !link.paired => Some("no game runs for it: play the level first (F5)"),
            Self::StartOwn | Self::StartWalkthrough | Self::StartMission(_) | Self::StartOwnVariant(_) | Self::StartOwnForge
            | Self::TryMix { .. } | Self::RetryCheck { .. } | Self::Launch(_) | Self::LaunchSimulation { .. } if !link.can_play => {
                Some("open a scenario first, and wait for the game link and any playtest to finish")
            }
            Self::ForgePropose(_) | Self::ForgeProposeBatch(_) | Self::ForgeTool(_) | Self::ForgeThings
                if !link.own.as_ref().is_some_and(|o| o.forge && o.running) =>
            {
                Some("the editor has no own game in Forge: start one from the Game panel (Forge) or with game.start {forge: true}")
            }
            Self::PreviewRules { .. } if link.own.is_none() && !link.can_play => {
                Self::StartOwn.refusal(link)
            }
            Self::EndGame if link.start_due => None,
            Self::Stop if link.stop_ends => None,
            Self::Stop | Self::EndGame if !link.can_stop => Some("the editor has no game of its own to stop"),
            Self::Vr(super::vr::VrOp::CheckQuest) => link.over_lab.then_some(
                "Quest app checks use local USB. Disconnect the lab session first",
            ),
            Self::Vr(_) if !link.paired => Some("pair with a game first"),
            Self::Vr(op) => op.refusal(link.lab_read_only),
            Self::VrEditor(super::vr_editor::EditorOp::Keys(super::vr_editor::KeysOp::Cancel)) => None,
            Self::VrEditor(_) | Self::Seat(_) if !link.paired => Some("pair with a game first"),
            Self::Edit(_) if !link.state.can_edit() => Some("pair with a game first"),
            Self::Pause | Self::PauseTicks => link.controls.pause,
            Self::Resume => link.controls.resume,
            Self::Step(_) => link.step.refusal(),
            _ => None,
        }
    }

    /// What calls off a Play that waits for the game: ending the game, or
    /// starting it another way.
    pub(super) fn replaces_play(&self) -> bool {
        matches!(self, Self::Stop | Self::EndGame | Self::Pair(_) | Self::PairSocket(_))
            || (self.starts_game() && !matches!(self, Self::StartAtRest | Self::Need(_)))
    }

    /// What ends in a game of Studio's own when none runs.
    fn starts_game(&self) -> bool {
        matches!(
            self,
            Self::Play | Self::PlayAnswer(..) | Self::WalkHere(_) | Self::Simulate | Self::StartOwn | Self::StartAtRest
                | Self::StartWalkthrough | Self::StartMission(_) | Self::StartOwnVariant(_) | Self::StartOwnForge
                | Self::StartPackage(_) | Self::StartXbox(_) | Self::StartStage | Self::StartVrScene(_) | Self::Launch(_)
                | Self::TryMix { .. } | Self::RetryCheck { .. }
                | Self::LaunchSimulation { .. }
                | Self::GetIn(_) | Self::Need(_)
        )
    }
}

/// The host and session whose peer count the user saw in Pending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerConfirmation {
    pub(super) pairing: u64,
    pub(super) epoch: u64,
    pub peers: u32,
}

/// Where the agent API and the window's [`super::Play`] meet, on the app
/// they both see.
#[derive(Debug)]
pub struct Bridge {
    /// The one game session (`play::session`).
    pub resolver: super::session::Resolver,
    pub pause_while_editing: bool,
    pub open_pending: bool,
    pub spawn: Option<super::Spawn>,
    pub playtest: Option<super::playtest::Offer>,
    pub prompt: Option<super::playtest::Prompt>,
    pub(super) next_prompt: u64,
    pub peer_confirmation: Option<PeerConfirmation>,
    /// Left by `game.*`, taken once a frame.
    pub requests: Vec<Request>,
    /// What `Play` last published: `None` until a window has drawn a
    /// frame (headless, there is no pairing).
    pub published: Option<Value>,
    /// The World's frame boundary for the currently paired game.
    pub(crate) cut: super::world_cut::Cut,
    /// The same game-link state the bar and Game panel read.
    pub link: Option<Arc<LinkView>>,
    /// Where Studio's own game is around Play (`play::warm`): `play.state`.
    pub play_state: super::warm::PlayState,
    /// Stop keeps the game loaded and paused for the next Play
    /// ("Keep the game loaded after Stop", on by default).
    pub keep_game_loaded: bool,
    /// Walk here runs with Superbounce on: the Play bar's toggle, or
    /// `game.play {mode: "walk", superbounce}`
    /// (docs/apps/studio/editor-play.md, "Walk here and Launch").
    pub superbounce: bool,
    /// The next editor-mode launch boots held (`--editor-hold`): set by a
    /// test, taken by the launch.
    pub hold_next: bool,
    /// The package that is being built for the game (`play::with_package`).
    pub package_build: Option<super::with_package::PackageBuild>,
    /// The bots the next start has (`Play::bots`), for a start on a device.
    pub bots: Option<boot::editor_bots::Request>,
    /// The simulation's seats, overriding the Game panel's picker when
    /// the variant launch is queued.
    pub bots_next: Option<u8>,
    /// Host pacing for that simulation alone. None means real time.
    pub sim_speed_next: Option<u8>,
    /// Host pacing of Studio's running game, or 1 with no game.
    pub sim_speed: u8,
    /// Studio's own game was launched with bots seated, so it hosts the
    /// game `superbounce.verify {seats}` needs (a simulation's launch, or
    /// the Game panel's bots). False for a game at rest and one with none.
    pub bots_seated: bool,
    /// The own game booted held and has not been released.
    pub held: bool,
    /// The Spartan left standing in the game's world by Stop or Pause,
    /// in his pose (`play::figure`); Play replaces it.
    pub figure: Option<super::figure::Figure>,
    /// Opening a map boots its game at rest in the background, which the
    /// Play drops in at once (`Play::drive_rest`): [`GameStart::Background`].
    /// `game.settings {live_world}` sets it.
    pub live_world: bool,
    /// With `live_world` off, Play starts no game either
    /// ([`GameStart::Never`]).
    pub game_never: bool,
    /// With both off, whatever needs the game starts it, and it goes when
    /// nothing has for a while ([`GameStart::Auto`]). On in the window and
    /// `--serve`; off in tests.
    pub game_auto: bool,
    /// Under [`GameStart::Auto`] the game also starts behind the picture
    /// when the machine is quiet and has room (`play::room`).
    pub game_warms: bool,
    /// What the user is doing, for what must not get in the way of it.
    pub hand: super::room::Hand,
    /// Something reads the running game: it is not ended meanwhile
    /// (`play::need`).
    pub game_read: Option<Instant>,
    /// The game that starts, or was let go, on its own: `game.cost`.
    pub game_own: super::need::Told,
    /// The memory and the times of both processes: `game.cost`.
    pub cost: super::cost::Cost,
    /// The level (`Session::world_rev`) whose game was asked for while
    /// opening one starts none: it rests, and is started again, as if
    /// `live_world` were on.
    pub(super) game_wanted: Option<u64>,
    /// The next round is watched: it starts with the free camera.
    pub(crate) watch_next: bool,
    /// What needs the game ([`super::need::Need`]), waiting for the game at
    /// rest to show the level that opened at this `world_rev`
    /// (`Play::drive_play_due`).
    pub play_due: Option<(u64, Request)>,
    /// The open level drawn by the renderer's own process
    /// (`play::level_view`).
    pub level_view: super::level_view::LevelView,
    pub walkthrough: bool,
    /// The campaign mission the own game plays, for a relaunch of its map.
    pub mission: Option<Box<content::campaign_list::LevelInfo>>,
    /// The own game plays its sound (the Game menu's "Game audio"; default
    /// off, `--no-audio`). Saved with the layout ([`game_audio_ini`]).
    pub game_audio: bool,
    /// Why the own game did not start, or stopped before it paired; the
    /// World shows it in place of the picture. Cleared by the next start.
    pub start_failure: Option<String>,
    /// How the own game last ended when Studio did not end it
    /// (`play::exit`): `game.status` and `view.stats` give it.
    pub exited: Option<super::exit::Exited>,
    /// What the World draws over itself while the game starts, is lost,
    /// restarts or is gone (`play::recovery`), set once a frame by
    /// `Play::publish`; `game.status` gives it as `recovery`.
    pub recovery: super::recovery::Recovery,
    /// The game has left a request unanswered for a while: what it is
    /// doing, drawn over the World's picture (`recovery::busy`); set once
    /// a frame by `Play::publish`, `game.status` gives it as `world.busy`.
    pub busy: Option<super::recovery::Busy>,
    /// The own game's runs, the first failure kept before any retry and
    /// the deliberate stop (`play::run`); `game.status` gives it as `world`.
    pub run: super::run::Record,
    /// The World's phase (`recovery::Phase`), set once a frame by `Play::publish`.
    pub phase: super::recovery::Phase,
    /// How many times in a row the game at rest was started again on its
    /// own after an exit.
    pub restarts: u32,
    /// The editor camera's flight out of the Spartan's head
    /// (`play::fly_out`), stepped by `Play::drive_fly_out`.
    pub flight: Option<super::fly_out::Flight>,
    pub pending: super::issues::Pending,
    pub journal: Vec<Value>,
    pub leaving: bool,
    /// One socket and its exact tick samples for the current pairing.
    pub mirror: Option<Arc<super::stream::Stream>>,
    /// The paired game's picture for the Game panel (`play::picture`).
    pub picture: Option<super::picture::Picture>,
    pub(crate) tour_drive_frame: Option<crate::app::map_pack::Picture>,
    /// The own game's camera (`game.camera`, `play::camera`).
    pub view: super::camera::Sync,
    /// The editor camera's own connection to the game (`play::camera_link`).
    pub live_camera: super::camera_link::LiveCamera,
    /// The link's answers and reconnects (`play::link_watch`).
    pub live_link: super::link_watch::Counts,
    /// The mode the own game starts in, per document (`play::mode`).
    pub modes: super::mode::Modes,
    /// The own game's overlays (`play::overlays`).
    pub overlays: super::overlays::Sync,
    /// The gizmo the Game panel drew, for the game to draw
    /// (`play::presence::gizmo`).
    pub(crate) gizmo: super::presence::gizmo::Published,
    /// The placements' markers the Game panel made, for the game to draw
    /// (`play::presence::placements`).
    pub(crate) placements: super::presence::placements::Published,
    /// What the own game was told of the View menu's Shading (`play::shading`).
    pub shading: super::shading::Sync,
    /// What the game was told of the sky choice and clouds (`play::env_sync`).
    pub env: super::env_sync::Sync,
    /// The picture pane's size, asked of the own game (`play::pane_size`).
    pub pane: super::pane_size::Fit,
    /// The panel's hold on the keyboard, mouse and gamepad (`play::input`).
    pub input: super::input::Capture,
    /// Who has the controller with the Free cam over the game (`pads`).
    pub hands: crate::pads::Hands,
    /// The sample shown this editor frame, shared by the viewport and API.
    pub shown: Option<live_mirror::Sample>,
    /// How many players the last capture had, late ones included: what the
    /// Players row says, so it stands still. None until the first capture.
    pub players: Option<usize>,
    /// The path a played recording's unit takes, from the streamed samples.
    pub path: super::recording_path::RecordingPath,
    pub(crate) display: super::display::DisplayState,
    pub latest: bool,
    pub(crate) selection: super::select::LiveSelection,
    pub(crate) camera: super::presence::SharedCamera,
    /// Slot layouts verified against a loaded play copy. An absent baseline uses source slots.
    layouts: Vec<(scenario_edit::BlockKind, Option<u64>)>,
    pub(super) previews: super::objects::previews::Previews,
    /// Pairing, editor document and game epoch that accept a player move.
    pub(crate) player_scope: Result<(u64, u64, u64), String>,
    pub(crate) move_context: Option<super::feedback::MoveContext>,
    /// Counters reported by the game's writer for this stream.
    pub counters: Option<Value>,
    /// Map identity from the handshake, refreshed over live.status after a cut.
    pub stream_map: Value,
    /// A Play copy may include edits. Its checksum belongs to this open document.
    pub(super) play_copy: Option<(u64, u32)>,
    /// What the subject can stand in, as `Play` last saw it
    /// (`app::subject`).
    pub scene: crate::app::subject::Scene,
    /// The subject's follow-ups and the object standing for it, as `Play`
    /// last published them (`tag.subject`); null with no game of its own.
    pub subject: Value,
    /// Left by `tag.open`: the tag to stand (and, for a sound, play) in
    /// the own game, taken once a frame.
    pub opened: Option<map::TagId>,
    /// Left by `tag.open {bay, pad, yaw}`: where on the stage the subject
    /// stands instead of the flat bay's subject pad.
    pub stand: Option<crate::app::subject::Scene>,
    /// The Engine bench's passes and timing (`play::engine`).
    pub engine: super::engine::Engine,
    /// The Engine pages' live reads of the paired game: Session, Rendering
    /// and Objects (`play::engine::live`).
    pub engine_live: super::engine::live::Live,
    pub(crate) possession: super::possession::State,
    /// Where Drive, Fire and Damage start by default.
    pub trial_options: super::try_it::TryOptions,
    /// The tag tried in the game (`play::try_it`).
    pub trying: super::try_it::View,
    /// Inspect's pick, speed and step (`play::inspect`).
    pub inspect: super::inspect::Inspect,
    /// The Light tool's A/B slots, set cache and light inspector
    /// (`app::light_sets`, `app::light_inspect`).
    pub light_tools: crate::app::light_sets::LightTools,
    /// The Sky tool's time of day (`app::environment`).
    pub environment: crate::app::environment::EnvState,
    /// The World's pick of anything drawn: the hover, the click and the
    /// call between (`app::world_pick`, `play::world_pick`).
    pub world_pick: crate::app::world_pick::WorldPicks,
}

impl Default for Bridge {
    fn default() -> Self {
        Bridge {
            resolver: Default::default(),
            pause_while_editing: false,
            open_pending: false,
            spawn: None,
            playtest: None,
            prompt: None,
            next_prompt: 1,
            peer_confirmation: None,
            requests: Vec::new(),
            published: None,
            cut: Default::default(),
            link: None,
            play_state: Default::default(),
            keep_game_loaded: true,
            superbounce: false,
            hold_next: false,
            package_build: None,
            bots: None,
            bots_next: None,
            sim_speed_next: None,
            sim_speed: 1,
            bots_seated: false,
            held: false,
            figure: None,
            live_world: false,
            game_never: false,
            game_auto: !cfg!(test),
            game_warms: true,
            hand: Default::default(),
            game_read: None,
            game_own: Default::default(),
            cost: Default::default(),
            game_wanted: None,
            watch_next: false,
            play_due: None,
            level_view: Default::default(),
            walkthrough: false,
            mission: None,
            game_audio: false,
            start_failure: None,
            exited: None,
            recovery: Default::default(),
            busy: None,
            run: Default::default(),
            phase: Default::default(),
            restarts: 0,
            flight: None,
            pending: Default::default(),
            journal: Vec::new(),
            leaving: false,
            mirror: None,
            picture: None,
            tour_drive_frame: None,
            view: Default::default(),
            live_camera: Default::default(),
            live_link: Default::default(),
            modes: Default::default(),
            overlays: Default::default(),
            gizmo: Default::default(),
            placements: Default::default(),
            shading: Default::default(),
            env: Default::default(),
            pane: Default::default(),
            input: Default::default(),
            hands: Default::default(),
            shown: None,
            players: None,
            path: Default::default(),
            display: Default::default(),
            latest: false,
            selection: Default::default(),
            camera: Default::default(),
            layouts: Vec::new(),
            previews: Default::default(),
            player_scope: Err("waiting for the editor to pair in Edit mode".into()),
            move_context: None,
            counters: None,
            stream_map: Value::Null,
            play_copy: None,
            scene: crate::app::subject::Scene::Nowhere,
            subject: Value::Null,
            opened: None,
            stand: None,
            engine: Default::default(),
            engine_live: Default::default(),
            possession: Default::default(),
            trial_options: Default::default(),
            trying: Default::default(),
            inspect: Default::default(),
            light_tools: Default::default(),
            environment: Default::default(),
            world_pick: Default::default(),
        }
    }
}

/// When Studio starts its own game (docs/apps/studio/level-view.md,
/// "Starting the game").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GameStart {
    /// When something needs it ([`super::need::Need`]), and gone again when
    /// nothing has for a while.
    #[default]
    Auto,
    /// At rest behind the level's picture, as soon as a level opens.
    Background,
    /// When Play is asked for.
    Play,
    /// Not at all: Play is refused.
    Never,
}

impl GameStart {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Background, Self::Play, Self::Never];

    /// The id `game.settings` and the saved layout use.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Background => "background",
            Self::Play => "play",
            Self::Never => "never",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.id() == id)
    }
}

/// Why nothing starts the game under [`GameStart::Never`].
pub const GAME_NEVER: &str = "ick is set never to start the game: change it under Start the game in the Game menu";

impl Bridge {
    /// Whether a game is paired. `Play` publishes its state each frame with
    /// or without one; a link being picked up again still counts.
    pub fn has_game(&self) -> bool {
        self.published.as_ref().is_some_and(|p| !matches!(p["state"].as_str(), Some("off" | "none" | "connecting" | "lost")))
    }

    /// Studio's game was started at rest, is on its way or up, and nobody
    /// has played it. Its state goes the way of any start (`Booting`, then
    /// `Playing`): `held` tells it from a game somebody is in.
    pub fn unplayed(&self) -> bool {
        self.held && self.play_state != super::warm::PlayState::Warm
    }

    /// Lets go of what waits for the game, and says why where it was asked.
    pub(super) fn drop_play_due(&mut self, why: &str) {
        if let Some((_, request)) = self.play_due.take() {
            self.trying.refused(&request, why);
        }
    }

    /// Nobody plays Studio's game: it was started at rest, or kept by Stop.
    pub fn at_rest(&self) -> bool {
        self.held || self.play_state == super::warm::PlayState::Warm
    }

    pub fn game_start(&self) -> GameStart {
        match (self.live_world, self.game_never, self.game_auto) {
            (true, ..) => GameStart::Background,
            (_, true, _) => GameStart::Never,
            (.., true) => GameStart::Auto,
            _ => GameStart::Play,
        }
    }

    pub fn set_game_start(&mut self, start: GameStart) {
        self.live_world = start == GameStart::Background;
        self.game_never = start == GameStart::Never;
        self.game_auto = start == GameStart::Auto;
    }

    /// Whether the level that opened at `world` has a game at rest: every
    /// level does under [`GameStart::Background`], one asked for otherwise.
    /// Under [`GameStart::Auto`] so does a level the renderer cannot draw:
    /// the game's picture is the only one there is.
    pub(crate) fn wants_game(&self, world: u64) -> bool {
        self.live_world
            || (!self.game_never && self.game_wanted == Some(world))
            || (self.game_start() == GameStart::Auto && self.level_view.gave_up_on(world))
    }

    /// Whether `need` starts the game where none runs.
    pub fn starts_for(&self, need: super::need::Need) -> bool {
        match self.game_start() {
            GameStart::Never => false,
            GameStart::Play => need.is_play(),
            GameStart::Auto | GameStart::Background => true,
        }
    }

    /// Something reads the running game now.
    pub fn reads_game(&mut self, now: Instant) {
        self.game_read = Some(now);
    }

    /// Every picture the World shows: the game's, and the renderer's own.
    pub fn pictures(&self) -> impl Iterator<Item = &super::picture::Picture> {
        self.picture.iter().chain(self.level_view.picture())
    }

    pub fn pictures_mut(&mut self) -> impl Iterator<Item = &mut super::picture::Picture> {
        self.picture.iter_mut().chain(self.level_view.picture_mut())
    }

    pub(super) fn set_player_scope(&mut self, scope: Result<(u64, u64, u64), &str>) {
        match (&mut self.player_scope, scope) {
            (Err(last), Err(why)) => {
                if last.as_str() != why {
                    why.clone_into(last);
                }
            }
            (slot, next) => *slot = next.map_err(str::to_owned),
        }
    }

    pub(crate) fn show_prompt(&mut self, prompt: Option<super::playtest::Prompt>) {
        if let Some(prompt) = &prompt {
            self.next_prompt = prompt.id + 1;
        }
        self.prompt = prompt;
    }

    pub(super) fn clear_mirror(&mut self) {
        self.possession.clear();
        self.prompt = None;
        self.peer_confirmation = None;
        self.pending.clear();
        self.journal.clear();
        self.leaving = false;
        self.play_copy = None;
        self.previews.clear();
        self.drop_stream();
    }

    pub(super) fn drop_stream(&mut self) {
        self.selection = Default::default();
        self.camera = Default::default();
        self.layouts.clear();
        self.set_player_scope(Err("waiting for the editor to pair in Edit mode"));
        self.move_context = None;
        self.mirror = None;
        self.picture = None;
        self.shown = None;
        self.players = None;
        self.display.clear();
        self.counters = None;
        self.stream_map = Value::Null;
    }

    pub(super) fn update_placement_layouts(
        &mut self,
        session: &scenario_edit::Session,
        loaded: Option<&super::sync::Baseline>,
    ) {
        self.layouts.clear();
        if let (Some(scenario), Some(loaded)) = (session.scenario(), loaded) {
            self.layouts.extend(scenario_edit::layout::BLOCKS.iter().map(|block| {
                let kind = block.kind;
                let revision = loaded.layout_matches(scenario, kind)
                    .then(|| scenario.block(kind).layout_rev());
                (kind, revision)
            }));
        }
    }

    pub(crate) fn placement_matches(
        &self,
        session: &scenario_edit::Session,
        kind: scenario_edit::BlockKind,
    ) -> bool {
        let Some(scenario) = session.scenario() else { return true };
        let current = scenario.block(kind).layout_rev();
        match self.layouts.iter().find(|(block, _)| *block == kind) {
            Some((_, revision)) => *revision == Some(current),
            None => self.play_copy.is_none() && current == 0,
        }
    }

    /// Only resolve definition handles and world-space coordinates against
    /// the editor map when the name belongs to this exact frame's epoch.
    pub(crate) fn matches_sample(&self, app: &crate::App, sample: &live_mirror::Sample) -> bool {
        if !app.session.is_open()
            || self.stream_map["epoch"].as_u64() != Some(sample.epoch)
            || map_match(app, self.stream_map["name"].as_str()) != MapMatch::Same
        {
            return false;
        }
        let expected = self.play_copy
            .filter(|(revision, _)| *revision == app.session.world_rev())
            .map(|(_, sum)| sum)
            .or_else(|| app.session.source_checksum());
        match (expected, self.stream_map["checksum"].as_u64()) {
            (Some(a), Some(b)) => u64::from(a) == b,
            // Different documents can retain the same internal cache name.
            // Using that alias for coordinates needs the checksum as well.
            _ => MapMatch::of(app.loaded_map(), self.stream_map["name"].as_str()) == MapMatch::Same,
        }
    }

    pub fn player(&self) -> Option<(&agent_proto::live::Player, &agent_proto::live::Object)> {
        let shown = self.shown.as_ref()?;
        shown.players.iter().filter_map(|player| {
            let unit = player.unit?;
            let object = shown.objects.iter().find(|object| object.id == unit)?;
            Some((player, object))
        }).min_by_key(|(player, _)| (player.local_user.unwrap_or(u16::MAX), player.index))
    }
}

#[cfg(test)]
mod isolation_tests {
    use super::*;

    #[test]
    fn isolated_discovery_never_looks_at_the_users_agents_directory() {
        isolate_discovery();
        let dir = isolated().expect("isolated");
        assert_ne!(dir, discover::dir().as_path());
        assert_eq!(agents_dir(), dir);
        // A real game's socket lives in the user's agents directory or at
        // `$H2_AGENT`; none of that is offered, and nothing is found.
        assert!(launch::discover().iter().all(|p| p.starts_with(dir)), "{:?}", launch::discover());
        assert!(default_scan().is_empty(), "{:?}", default_scan());
    }

    #[test]
    fn a_headless_studio_isolates_discovery() {
        let Ok(_h) = crate::headless::Headless::new([400.0, 300.0], 1.0) else { return };
        assert!(isolated().is_some(), "Headless::new points discovery at its own directory in tests");
    }
}

/// The ini section the game's settings are saved in, after the layout's.
const GAME_INI_SECTION: &str = "[Studio][Game]";

/// The game settings as an ini section: `Audio=1` when the game plays
/// its sound (docs/apps/studio/game-view.md, "Light").
pub fn game_audio_ini(on: bool) -> String {
    format!("{GAME_INI_SECTION}\nAudio={}\n", u8::from(on))
}

/// The "Game audio" setting in an ini text (off where it has none).
pub fn game_audio_from_ini(text: &str) -> bool {
    game_ini_value(text, "Audio=") == Some("1")
}

/// When the game starts, as lines that follow [`game_audio_ini`]'s in the
/// same section. What is as it comes is not written.
pub fn game_start_ini(start: GameStart, warms: bool) -> String {
    let mut ini = String::new();
    if start != GameStart::default() {
        ini.push_str(&format!("Starts={}\n", start.id()));
    }
    if !warms {
        ini.push_str("Warms=0\n");
    }
    ini
}

/// When the game starts, where the ini text says. A layout with `Start=`
/// and no `Starts=` keeps a choice of `play` or `never` out of it. Its
/// `background` was written whether or not anybody had chosen it, so it is
/// no choice.
pub fn game_start_from_ini(text: &str) -> Option<GameStart> {
    if let Some(id) = game_ini_value(text, "Starts=") {
        return GameStart::from_id(id);
    }
    GameStart::from_id(game_ini_value(text, "Start=")?).filter(|s| matches!(s, GameStart::Play | GameStart::Never))
}

/// Whether the game warms up on its own, as the ini text has it.
pub fn game_warms_from_ini(text: &str) -> bool {
    game_ini_value(text, "Warms=") != Some("0")
}

fn game_ini_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == GAME_INI_SECTION;
        } else if inside && let Some(v) = line.strip_prefix(key) {
            return Some(v);
        }
    }
    None
}

#[cfg(test)]
mod game_audio_tests {
    use super::*;

    #[test]
    fn game_audio_is_off_unless_saved_on() {
        assert!(!game_audio_from_ini(""));
        assert!(!game_audio_from_ini("[Studio][Tags]\nAudio=1\n"));
        assert!(!game_audio_from_ini(&game_audio_ini(false)));
        assert!(game_audio_from_ini(&format!("[Window][x]\nSize=1,1\n\n{}[Studio][Workspace]\n", game_audio_ini(true))));
    }

    #[test]
    fn when_the_game_starts_is_saved_beside_its_sound() {
        assert_eq!(game_start_from_ini(""), None);
        for start in GameStart::ALL {
            let ini = format!("{}{}[Studio][Workspace]\nStarts=play\n", game_audio_ini(true), game_start_ini(start, start == GameStart::Play));
            assert_eq!(game_start_from_ini(&ini).unwrap_or_default(), start);
            assert_eq!(game_warms_from_ini(&ini), start == GameStart::Play);
            assert!(game_audio_from_ini(&ini));
            let mut bridge = Bridge::default();
            bridge.set_game_start(start);
            assert_eq!(bridge.game_start(), start);
            assert_eq!(bridge.live_world, start == GameStart::Background);
        }
        assert_eq!(game_start_from_ini("[Studio][Workspace]\nStarts=play\n"), None);
        assert_eq!(game_start_ini(GameStart::default(), true), "", "what is as it comes is not written");
    }

    /// `Start=` is what a layout has that was saved when the game started
    /// with every level: only what somebody chose in it is kept.
    #[test]
    fn a_choice_in_an_older_layout_is_kept() {
        let read = |lines: &str| game_start_from_ini(&format!("{}{lines}", game_audio_ini(true)));
        assert_eq!(read("Start=never\n"), Some(GameStart::Never));
        assert_eq!(read("Start=play\n"), Some(GameStart::Play));
        assert_eq!(read("Start=background\n"), None);
        assert_eq!(read("Start=never\nStarts=background\n"), Some(GameStart::Background), "the newer one goes first");
    }

    /// One level's game, asked for while opening starts none, is that
    /// level's alone, and `never` has none at all.
    #[test]
    fn a_game_asked_for_is_the_open_levels() {
        let mut bridge = Bridge::default();
        bridge.set_game_start(GameStart::Play);
        assert!(!bridge.wants_game(3));
        bridge.game_wanted = Some(3);
        assert!(bridge.wants_game(3) && !bridge.wants_game(4));
        assert!(bridge.starts_for(Need::Walk) && !bridge.starts_for(Need::Drive), "Play alone starts it");
        bridge.set_game_start(GameStart::Auto);
        assert!(bridge.wants_game(3) && !bridge.wants_game(4));
        assert!(bridge.starts_for(Need::Drive));
        bridge.set_game_start(GameStart::Never);
        assert!(!bridge.wants_game(3) && !bridge.starts_for(Need::Play));
        bridge.set_game_start(GameStart::Background);
        assert!(bridge.wants_game(4));
    }

    #[test]
    fn the_setting_starts_off() {
        assert!(!Bridge::default().game_audio);
    }
}
