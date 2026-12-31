//! Play and pair: start the game on the map being edited, or attach to a
//! game already running, and keep the two together while it runs
//! (docs/apps/studio/editor.md, "Play and pair").
//!
//! * [`launch`]: the `h2 play` command, the `h2` binary, socket discovery.
//! * [`link`]: the agent socket, on its own thread.
//! * [`sync`] and [`tag_sync`]: conditional placement and tag writes for `edit.batch`.
//! * [`raw_sync`]: geometry and painted pixels as `edit.batch` raw entries.
//!
//! [`Play`] holds a pairing's state and turns the link's answers into the
//! editor's: the live players and objects for the viewport, the game
//! link in the bar, edits sent as they are made, and the spawn, camera and
//! teleport moves. The UI (`ui::play`) only draws it and
//! calls its methods; tests drive it against the agent crate's server.

pub mod apart;
mod as_xbox;
pub mod bodies;
pub mod auto;
mod blockout_live;
pub mod camera;
pub mod camera_link;
pub mod cost;
pub mod latest;
pub mod level_view;
pub mod link_watch;
pub(crate) mod display;
pub mod crash_report;
pub mod effect;
pub mod exit;
pub mod figure;
pub mod h2_settings;
pub mod fly_out;
pub mod input;
pub mod issues;
pub mod launch;
pub mod link;
pub mod mode;
pub mod need;
mod for_device;
pub mod room;
pub mod start;
mod upkeep;
pub mod setup;
pub mod pair;
pub mod objects;
pub mod overlays;
pub mod shading;
pub mod env_sync;
pub mod pane_size;
mod placed;
pub mod picture;
pub mod session;
pub mod playtest;
pub mod recording_path;
pub mod recovery;
pub mod run;
pub(crate) mod presence;
pub(crate) mod collision_sync;
pub(crate) mod raw_sync;
pub(crate) mod select;
pub mod stream;
pub mod sync;
mod tag_diff;
pub mod tag_sync;
pub mod warm;
pub(crate) mod with_package;
mod warm_copy;
pub(crate) use warm_copy::Pending as PlayCopy;
pub mod world_cut;
mod capabilities;
mod clankers;
pub(crate) mod roster;
pub mod notes;
mod edits;
mod feedback;
mod forge;
pub(crate) mod film;
pub mod grip;
pub(crate) mod possession;
pub mod vr;
pub mod vr_perf;
pub mod vr_bench;
mod vr_desk;
pub mod vr_editor;
pub mod vr_keys;
pub mod vr_scene;
pub mod render_passes;
pub mod engine;
pub mod local;
pub mod look;
pub mod sun;
pub mod inspect;
mod in_short;
mod menu_open;
pub mod light_tools;
mod world_pick;
pub(crate) mod live_object;
pub mod stage;
pub mod stage_act;
mod subject;
mod sim_pause;
mod hud_hold;
pub mod step;
pub(crate) mod still;
pub mod mode_switch;
mod light_reload;
mod terrain;
mod water;
mod rendered_bsp;
mod physics_lab;
mod profiler;
mod rebuild;
pub mod running_copy;
pub mod try_it;
pub use edits::Apply;
pub use effect::LinkTone;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(all(test, unix))]
mod reload_tests;
#[cfg(all(test, unix))]
mod warm_tests;
#[cfg(all(test, unix))]
mod stress_tests;
#[cfg(all(test, unix))]
mod grip_tests;
#[cfg(all(test, unix))]
mod vr_tests;
#[cfg(all(test, unix))]
mod vr_bench_tests;
#[cfg(all(test, unix))]
mod vr_editor_tests;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use agent_proto::sim::SessionKind;
use agent_proto::{Endpoint, Phase, Status, method};
use scenario_edit::BlockKind;
use scenario_edit::geometry::{self, Ray, Vec3};
use serde_json::{Value, json};

use crate::app::{Action, App};
use agent_proto::discover::MapMatch;
use edits::Edits;
use link::{Event, Link, Options, Purpose};
use pair::{Finder, Notice, Request};
use warm::{Event as WarmEvent, PlayState};
use playtest::{Destination, Waiting};
use sync::Baseline;

/// How long a launched game may take to open its socket (`h2 play` may
/// build the game image first).
pub const LAUNCH_WAIT: Duration = Duration::from_secs(20 * 60);

/// Why Firefight does not start on a level of the disc as it is.
const NO_WAVE_GROUND: &str = "this level isn't set up for Firefight. Place its marks in the Firefight pane, then press Test my waves there";
/// Who plays a game type's script in Studio's own game when no bots were
/// picked for it: seven, so with you there are two teams of four.
const SCRIPT_BOTS: boot::editor_bots::Request =
    boot::editor_bots::Request { count: 7, difficulty: boot::editor_bots::Difficulty::Normal };
/// How often edits are looked for and sent while paired with no document
/// change; a change goes on its frame when no write is in flight.
pub const PUSH_EVERY: Duration = Duration::from_millis(200);
/// The least time between two moves of one live object during a drag:
/// about a frame, so the object follows the drag. One object call is in
/// flight at a time, so the game's replies pace it further.
pub const MOVE_EVERY: Duration = Duration::from_millis(16);
/// A pause holds this long at most before the game resumes by itself
/// (the agent's limit; docs/extensions/agent/agent-api.md "Control").
pub const PAUSE_MAX_MS: u64 = 600_000;

/// The game's `sim.mount` (`game_core::sim_mount`): the simulation mounted
/// or at rest, the picture drawn every frame either way.
pub const SIM_MOUNT: &str = "sim.mount";
/// The game's `superbounce.set` (`game_superbounce::superbounce_mode`):
/// Walk here with Superbounce forces the mode on in the own game.
pub const SUPERBOUNCE_SET: &str = "superbounce.set";
/// Ticks into a level before a launched game's player is moved to the
/// chosen spawn (the level's first ticks run its start-up scripts).
pub const SPAWN_AFTER_TICKS: u64 = 30;
/// Time for the local player and move acknowledgement after the game connects or reloads.
const SPAWN_WAIT: Duration = Duration::from_secs(30);
/// Lifted this far above the ground a spawn or teleport lands on.
pub use ::try_range::LIFT;

/// Where a launched game puts the player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Spawn {
    /// Where the level puts them.
    #[default]
    Level,
    /// The last local player position and facing on this map.
    Resume,
    /// On the ground under the editor camera's focus.
    Camera,
    /// At the selected placement (a starting location, a flag...).
    Selection,
}

impl Spawn {
    pub const ALL: [Spawn; 4] = [Spawn::Level, Spawn::Resume, Spawn::Camera, Spawn::Selection];
    pub fn label(self) -> &'static str {
        match self {
            Spawn::Level => "Level's spawn",
            Spawn::Resume => "Where I was",
            Spawn::Camera => "Editor camera",
            Spawn::Selection => "Selected placement",
        }
    }
}

/// The link's state.
#[derive(Clone, Debug, PartialEq)]
pub enum Conn {
    Off,
    Connecting,
    Connected,
    Reconnecting { backoff: auto::Backoff, why: String },
    Lost(String),
}

/// What the link offers the editor, including whether writes can reach it.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkState {
    NoGame,
    Found {
        map: Option<String>,
        matches: MapMatch,
    },
    Connecting,
    Reconnecting { since: Instant },
    /// The link broke and the new one answers, but the game is busy (a
    /// level load, a world reload): waited for, never given up while it
    /// answers (`play::link_watch`).
    Waiting { since: Instant },
    Viewing {
        map: Option<String>,
        phase: Option<Phase>,
        tick: Option<u64>,
    },
    Editing {
        map: String,
        phase: Phase,
        tick: u64,
    },
    Blocked {
        why: String,
    },
    OtherMap {
        game: String,
        open: String,
    },
    Lost {
        why: String,
    },
}

impl LinkState {
    /// Stable spelling for `game.status`.
    pub fn name(&self) -> &'static str {
        match self {
            Self::NoGame => "no_game",
            Self::Found { .. } => "found",
            Self::Connecting => "connecting",
            Self::Reconnecting { .. } => "reconnecting",
            Self::Waiting { .. } => "waiting",
            Self::Viewing { .. } => "viewing",
            Self::Editing { .. } => "editing",
            Self::Blocked { .. } => "blocked",
            Self::OtherMap { .. } => "other_map",
            Self::Lost { .. } => "lost",
        }
    }

    /// Whether the user can toggle Edit for this pairing.
    pub fn can_edit(&self) -> bool {
        matches!(self, Self::Viewing { .. } | Self::Editing { .. })
    }
}

/// The game this editor started (`game.status`'s `own`).
#[derive(Clone, Debug, PartialEq)]
pub struct OwnGame {
    pub level: String,
    pub socket: String,
    /// Started with `--editor` (no window of its own).
    pub editor: bool,
    /// Started with `--forge`: a Forge session the Forge document drives
    /// (docs/apps/studio/game-view.md, "Forge in the own game").
    pub forge: bool,
    /// The link is up on it; until then it is starting.
    pub running: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LinkView {
    pub state: LinkState,
    pub tone: LinkTone,
    pub text: String,
    pub why: Option<String>,
    /// The agent API's raw reasons (`link.unavailable`), method names and all.
    pub unavailable: Vec<String>,
    /// What the pill menu says about them, in the editor's words.
    pub notes: notes::Notes,
    /// The engine build streams live objects.
    pub can_sample: bool,
    pub issues: std::sync::Arc<issues::IssueIndex>,
    pub can_play: bool,
    pub playtest_busy: bool,
    pub can_stop: bool,
    /// Stop ends the game, its start or its lost link for good, rather than
    /// keep a game that works for the next Play (`Play::stop_ends`).
    pub stop_ends: bool,
    /// Whether a play copy can be loaded by this game or by relaunching it.
    pub(crate) reload_off: Option<String>,
    pub(crate) hud_hold_off: Option<String>,
    pub(crate) forge_tool_off: Option<String>,
    /// No game runs and one is about to: the level's game is being prepared,
    /// or its restart is due. `game.stop` calls that off.
    pub start_due: bool,
    /// The game this editor started: its level, socket and mode.
    pub own: Option<OwnGame>,
    /// Play and Walk here are kept until the game at rest shows the level
    /// (`Play::play_waits`).
    pub play_waits: bool,
    /// So is everything else that needs the game ([`need::Need`]); under
    /// [`pair::GameStart::Play`] nothing else starts it.
    pub need_waits: bool,
    /// No game runs and the setting starts none ([`pair::GameStart::Never`]).
    pub game_never: bool,
    pub paired: bool,
    pub(crate) over_lab: bool,
    pub(crate) lab_read_only: bool,
    pub(crate) controls: capabilities::Controls,
    pub paused: bool,
    /// Which way a step goes now, or why it cannot (`play::step`): the
    /// own game at rest steps without `session.pause`.
    pub step: step::Route,
}

pub(super) fn phase_label(phase: Phase, paused: bool) -> &'static str {
    match (paused, phase) {
        (true, _) => "paused",
        (_, Phase::Loading) => "loading",
        (_, Phase::Menu) => "menu",
        (_, Phase::Gameplay) => "playing",
        (_, Phase::Cinematic) => "cinematic",
    }
}

pub(super) fn session_label(kind: SessionKind) -> &'static str {
    match kind {
        SessionKind::None => "No simulation",
        SessionKind::Local => "Local session",
        SessionKind::CoopHost => "Co-op host",
        SessionKind::CoopGuest => "Co-op guest",
        SessionKind::MpHost => "Multiplayer host",
        SessionKind::MpClient => "Multiplayer client",
        SessionKind::Unknown => "Unknown session kind",
    }
}

struct ScriptPreview {
    endpoint: Endpoint,
    params: Value,
    deadline: Instant,
}

/// A pairing with a game, launched or attached.
pub struct Play {
    /// The threads that read the game for the Profiler (`play::profiler`).
    profiling: profiler::Profiling,
    /// The VR page's reads (`play::vr_desk`).
    vr_desk: vr_desk::State,
    link: Option<Link>,
    closing_links: Vec<link::ClosingLink>,
    /// The endpoint to retry after the link drops.
    retry: Option<Endpoint>,
    pair_source: pair::Source,
    paired_pid: Option<u32>,
    pub conn: Conn,
    /// The last `session.status`.
    pub status: Option<Status>,
    /// Optional public tick stamp from hosts with counted map activations.
    status_activation: Option<u64>,
    /// When the World cuts from Studio's frame to this game's picture
    /// (`world_cut`): fed every polled status, started over per game.
    pub world_cut: world_cut::Cut,
    /// The game started and ended unasked (`upkeep`).
    upkeep: upkeep::Upkeep,
    /// Next read of the binary stream's writer counters over the control link.
    next_live_status: Instant,
    /// What of the level's ground the game was sent (`play::terrain`).
    terrain: terrain::Sent,
    /// When the own game in Forge's object pool is read next
    /// (`play::forge::pool_due`).
    next_forge_pool: Instant,
    sandbox_hold: hud_hold::SandboxHold,
    /// The game's `render.toggle`s the Light tool has off (`light_tools`).
    lights_off: std::collections::BTreeSet<String>,
    /// Scenario datum from edit.map, for the placement paths in edit.batch.
    scenario_tag: Option<String>,
    pub session: Option<SessionKind>,
    /// What the game is taken to hold, and the map it is for.
    baseline: Option<(String, Baseline)>,
    /// Send edits as they are made.
    pub live_edits: bool,
    /// When the next field batch may leave, at the frame's clock. `None`
    /// when one is due on the next frame: the paths that run inside a
    /// frame ([`Play::apply_edits`], the batch and raw answers) must not
    /// stamp the wall clock here, or the frame's own time falls behind
    /// the deadline for good.
    next_push: Option<Instant>,
    edits: Edits,
    presence: presence::Presence,
    objects: objects::State,
    reload_copy: Option<edits::ReloadCopy>,
    /// A reload Studio asked for and not yet seen in the World: what the
    /// edit changed that needs it, and when it was asked
    /// (`edits::reload_what`; the World's card, `play::recovery`).
    reload_why: Option<(String, Instant)>,
    /// The request the game has not answered yet, read once a frame from
    /// the link (`Link::unanswered`).
    unanswered: Option<(String, Duration)>,
    /// The call that timed out and since when the game has answered nothing:
    /// the World stays on "busy" between one unanswered call and the next,
    /// until the game answers anything ([`Play::not_answered`]).
    slow: Option<(String, Instant)>,
    launch_baseline: Option<(Baseline, tag_sync::TagBaseline, raw_sync::RawBaseline)>,
    /// Blocks with entries added or removed since the baseline.
    pub reload: Vec<BlockKind>,
    /// We hold `session.claim`.
    pub controller: bool,
    pub paused: bool,
    /// The own game's simulation is paused in place (`play::sim_pause`):
    /// unmounted, the picture live, the editor camera free.
    sim_paused: bool,
    /// A step of the own game at rest (`play::step`).
    rest_step: step::RestStep,
    /// The Spartan is being read before an unmount (`play::figure`).
    figure_wait: Option<figure::Then>,
    /// Distinguish consecutive Stop reads if Play overtakes the first.
    figure_serial: u64,
    /// The launched game, its log, and the spawn it waits for.
    child: Option<launch::OwnedChild>,
    /// Its priority while it starts behind the renderer's picture.
    priority: level_view::Priority,
    child_endpoint: Option<Endpoint>,
    /// The `h2` the launched game runs, watched for a rebuild
    /// (`crate::update`: "Game out of date").
    launched_h2: Option<crate::update::Watch>,
    /// When the game last refused a `render.view`: the view is sent again
    /// after [`camera::RETRY`], not every frame.
    camera_refused: Option<Instant>,
    /// When a dead picture is opened again (`Play::drive_picture`).
    picture_retry: Option<Instant>,
    /// The launched game's level and whether it runs in editor mode.
    own_game: Option<(String, bool)>,
    /// The open document's name the own game was started for (a document
    /// launch only); a different open document ends it (`follow_document`).
    own_document: Option<String>,
    /// The map whose game at rest was last asked for (`drive_rest`).
    rest_tried: Option<String>,
    rest_copy: Option<warm_copy::Pending>,
    /// The package in front, built into what the game loads.
    packed: with_package::Packed,
    opening: Option<warm_copy::Opening>,
    opening_attempt: Option<u64>,
    /// When the game that exited is started again, at rest (`play::exit`).
    rest_due: Option<Instant>,
    /// The document whose game last exited, until a later game shows its
    /// picture: another document's first start does not wait for, count or
    /// show that exit.
    exited_on: Option<String>,
    /// The Spartan's eye while the World shows it (`play::fly_out`): the
    /// flight out of his head starts there.
    spartan: Option<camera::Pose>,
    /// When the launched game was spawned: one that ran [`exit::STEADY`]
    /// has its restart owed again.
    spawned_at: Option<Instant>,
    /// When the own game that a signal stopped exited, and when its crash
    /// report is next looked for (`play::crash_report`).
    crash_look: Option<(Instant, Instant)>,
    /// While the own game's link is down: when its log is next read for a
    /// game that stopped inside a window left open (`exit::guest_stopped`).
    guest_look: Option<Instant>,
    /// "Halo 2 running on {level}" has been printed for the launched game.
    own_announced: bool,
    /// The launched game boots in Forge (`h2 play --forge`).
    own_forge: bool,
    /// The launched engine has been in its level since it started: its
    /// later main menu is a round that ended, which the live view follows
    /// (`follow_open_map`); before that, a start that failed.
    own_reached: bool,
    /// The launched engine boots through a System Link lobby on the main
    /// menu (`--bots`): its menu before the level is no failure.
    own_lobby: bool,
    /// `start_failure` is this launch's "never reached its level", cleared
    /// if the level comes up after all.
    menu_failure: bool,
    /// Retry asked and no game spawned for it yet: the last attempt's
    /// reason, kept on the World until the new start begins or fails
    /// (`recovery::Recovery::Retrying`), and when it was asked.
    retrying: Option<(String, Instant)>,
    /// Keeps the built package override available while its child runs.
    package_preview: Option<launch::PackageMap>,
    /// The level whose file for the original Xbox the own game plays
    /// ([`as_xbox`]): nothing of the open level is sent to it.
    original: Option<String>,
    script_preview: Option<ScriptPreview>,
    /// Identity of the editor's launch copy, including when it pairs again.
    launched_copy: Option<(Endpoint, u64, u32)>,
    /// The directory the own game was given its level in, a document
    /// launch's only, and whether another copy was loaded over it since
    /// (`play::rebuild::moment`).
    own_copy: Option<PathBuf>,
    own_reloaded: bool,
    /// The reload under way is for an edit made at rest: it ends at rest
    /// (`finish_playtest`), where one asked for by Play releases the game.
    reload_at_rest: bool,
    /// The game has the store's sandbox image and a different tag index.
    sandbox_preview: bool,
    /// The sandbox the owned document game was launched with.
    own_sandbox: Option<setup::Sandbox>,
    pub log_path: Option<PathBuf>,
    pending_spawn: Option<Destination>,
    places: HashMap<String, (u32, playtest::Place)>,
    play_world: u64,
    pairing_id: u64,
    waiting: Waiting,
    /// The full method list for this control connection, once received.
    methods: Option<HashSet<String>>,
    playtest_consent: bool,
    spawn_after_tick: u64,
    /// A warm game's player has been put at the editor camera for this Play.
    warm_placed: bool,
    /// The game's Superbounce mode is forced on (`superbounce.set`), for a
    /// Walk here with Superbounce; Stop gives it back to the game's type.
    superbounce_forced: bool,
    /// When a warm game is next asked to stay paused, and when the machine's
    /// memory is next looked at (`warm::KEEP_PAUSED_EVERY`, `PRESSURE_EVERY`).
    warm_pause_at: Option<Instant>,
    warm_pressure_at: Option<Instant>,
    spawn_deadline: Option<Instant>,
    pause_on_return: bool,
    launches: u32,
    /// The engine edit loop's restart under way (`play::rebuild`).
    restart: Option<rebuild::Restart>,
    /// The renderer's own process on its way back after a rebuild.
    renderer_restart: Option<rebuild::renderer::Restart>,
    /// The `h2` binary typed in the panel (empty: found as `launch::find_h2`).
    pub h2_path: String,
    /// The Game panel's Bots: Clankers the own game starts with (`h2 play
    /// --editor --bots N`, docs/apps/studio/game-view.md, "Bots"). None: no bots.
    pub bots: Option<boot::editor_bots::Request>,
    pub(crate) roster: roster::Roster,
    /// The World picture's size in pixels, as the UI last drew it: an editor
    /// launch opens its hidden window at this size (`--editor-size`).
    pub world_size: Option<[u32; 2]>,
    /// The socket typed in the panel.
    pub socket_text: String,
    /// What the last launch ran, for the panel.
    pub last_command: Option<String>,
    /// Looks for running games ([`Play::discovering`]).
    pub finder: Finder,
    feedback: feedback::Feedback,
    /// UI requests taken at the next update.
    queue: Vec<Request>,
    /// The object standing for the tag being edited, in the own game.
    subject: subject::State,
    /// The tag tried in the game (`play::try_it`).
    trying: try_it::State,
    /// The grip inspector's state (`play::grip`).
    pub grip: grip::State,
    /// The VR section's state (`play::vr`).
    pub vr: vr::State,
    /// The VR bench's state (`play::vr_bench`).
    pub bench: vr_bench::State,
    /// The VR editor's state (`play::vr_editor`).
    pub editor: vr_editor::State,
    pub(crate) vr_scene: vr_scene::State,
    /// The Render Passes panel's tree and switches (`play::render_passes`).
    pub render_passes: render_passes::State,
    /// The film the launched game replays (`play::film`): the session is a
    /// film player, not an editor game.
    film: Option<PathBuf>,
    /// When the film's state is read next.
    film_poll: Option<Instant>,
}

impl Default for Play {
    fn default() -> Self {
        Self::new()
    }
}

impl Play {
    pub fn new() -> Self {
        Self {
            profiling: Default::default(),
            vr_desk: Default::default(),
            link: None,
            closing_links: Vec::new(),
            retry: None,
            pair_source: pair::Source::Finder,
            paired_pid: None,
            conn: Conn::Off,
            status: None,
            status_activation: None,
            world_cut: world_cut::Cut::default(),
            upkeep: Default::default(),
            next_live_status: Instant::now(),
            terrain: terrain::Sent::default(),
            next_forge_pool: Instant::now(),
            sandbox_hold: Default::default(),
            lights_off: Default::default(),
            scenario_tag: None,

            session: None,
            baseline: None,
            live_edits: false,
            next_push: Some(Instant::now()),
            edits: Edits::default(),
            presence: Default::default(),
            objects: objects::State::default(),
            reload_copy: None,
            reload_why: None,
            unanswered: None,
            slow: None,
            launch_baseline: None,
            reload: Vec::new(),
            controller: false,
            paused: false,
            sim_paused: false,
            rest_step: step::RestStep::default(),
            figure_wait: None,
            figure_serial: 0,
            child: None,
            priority: Default::default(),
            child_endpoint: None,
            launched_h2: None,
            camera_refused: None,
            picture_retry: None,
            own_game: None,
            own_document: None,
            own_announced: false,
            own_reached: false,
            own_lobby: false,
            menu_failure: false,
            retrying: None,
            own_forge: false,
            package_preview: None,
            original: None,
            script_preview: None,
            launched_copy: None,
            own_copy: None,
            own_reloaded: false,
            reload_at_rest: false,
            sandbox_preview: false,
            own_sandbox: None,
            log_path: None,
            pending_spawn: None,
            places: HashMap::new(),
            play_world: 0,
            pairing_id: 0,
            waiting: Waiting::Idle,
            methods: None,
            playtest_consent: false,
            spawn_after_tick: 0,
            warm_placed: false,
            superbounce_forced: false,
            warm_pause_at: None,
            warm_pressure_at: None,
            spawn_deadline: None,
            pause_on_return: false,
            launches: 0,
            rest_tried: None,
            rest_copy: None,
            packed: Default::default(),
            opening: None,
            opening_attempt: None,
            rest_due: None,
            exited_on: None,
            spartan: None,
            spawned_at: None,
            crash_look: None,
            guest_look: None,
            restart: None,
            renderer_restart: None,
            h2_path: String::new(),
            bots: None,
            roster: Default::default(),
            world_size: None,
            socket_text: String::new(),
            last_command: None,
            // Looks at nothing: tests and anything headless. The window's
            // panel uses `discovering`.
            finder: Finder::with_scan(std::sync::Arc::new(Vec::<agent_proto::discover::Found>::new)),
            feedback: feedback::Feedback::default(),
            queue: Vec::new(),
            subject: Default::default(),
            trying: Default::default(),
            grip: Default::default(),
            vr: Default::default(),
            bench: Default::default(),
            editor: Default::default(),
            vr_scene: Default::default(),
            render_passes: Default::default(),
            film: None,
            film_poll: None,
        }
    }

    /// A pairing that looks for running games ([`pair::default_scan`]).
    pub fn discovering() -> Self {
        Self {
            finder: Finder::default(),
            ..Self::new()
        }
    }

    pub fn endpoint(&self) -> Option<&Endpoint> {
        self.link.as_ref().map(|l| &l.endpoint).or(self.retry.as_ref())
    }
    pub fn is_paired(&self) -> bool {
        self.conn == Conn::Connected
    }
    /// A link open or being retried. A `Lost` link keeps its endpoint for
    /// the status but holds no game.
    fn link_open(&self) -> bool {
        self.link.is_some() || matches!(self.conn, Conn::Reconnecting { .. })
    }
    /// The game's map, from the last poll.
    pub fn map(&self) -> Option<&str> {
        self.status.as_ref()?.at.map.as_deref()
    }

    /// The map load the paired game is inside, by its last status: its
    /// thread answers nothing that needs the level until the load ends
    /// (docs/extensions/agent/agent-api-session.md, "During a map load").
    pub(crate) fn game_load(&self) -> Option<&agent_proto::LoadState> {
        self.status.as_ref()?.load.as_ref()
    }

    /// Every panel in a frame reads the same issues and navigation targets.
    pub(crate) fn displayed_link(&self, app: &App) -> std::sync::Arc<LinkView> {
        let shown = app.pairing.link.clone().unwrap_or_else(|| self.link_view(app).into());
        crate::api::tour_state::displayed_link(app, shown)
    }

    /// The game this editor started, and whether the link is on it.
    fn own_view(&self) -> Option<OwnGame> {
        let (level, editor) = self.own_game.clone()?;
        self.child.as_ref()?;
        let socket = match self.child_endpoint.as_ref()? {
            Endpoint::Unix(p) => p.display().to_string(),
            _ => return None,
        };
        let paired = self.is_paired() && self.endpoint() == self.child_endpoint.as_ref();
        Some(OwnGame { level, socket, editor, forge: self.own_forge, running: paired })
    }

    /// The state shared by the bar, the Game panel and `game.status`.
    pub fn link_view(&self, app: &App) -> LinkView {
        use LinkState as State;
        use LinkTone as Tone;

        let paired = self.is_paired();
        let paused = paired && (self.paused || self.sim_paused);
        // The game this editor just started is on its way up: the pill says
        // so, in step with the status line, until the link is paired.
        // That is the child process and its level, whatever the load does to
        // `waiting` (a world-rev bump while the level loads cancels a reload).
        let failure = app.pairing.start_failure.as_deref().filter(|_| !paired);
        // The World says "Preparing the live view of <level>…" from the
        // moment it is asked for (`ui::play::render_wait_line`): the pill
        // says the same, not "No live view".
        let asked = failure.is_none()
            && !paired
            && (app.pairing.wants_game(app.session.world_rev()) || app.pairing.play_state != warm::PlayState::Idle);
        let starting = (self.child.is_some() && !paired)
            .then(|| self.own_game.as_ref().map(|(level, _)| preparing(level)))
            .flatten()
            .or_else(|| asked.then(|| app.session.map_name().map(preparing)).flatten());
        let (state, tone, text, why) = match &self.conn {
            Conn::Off if starting.is_some() => (
                State::NoGame,
                Tone::Idle,
                starting.clone().unwrap_or_default(),
                None,
            ),
            Conn::Connecting if starting.is_some() => (
                State::Connecting,
                Tone::Idle,
                starting.clone().unwrap_or_default(),
                None,
            ),
            // The World says the start failed: the pill too, with why.
            Conn::Off if failure.is_some() => (
                State::NoGame,
                Tone::Error,
                "Live view couldn't start".into(),
                failure.map(str::to_owned),
            ),
            Conn::Off => match self.notice(app) {
                Some(n) => (
                    State::Found {
                        map: n.map,
                        matches: n.matches,
                    },
                    n.tone,
                    n.short,
                    Some(n.text),
                ),
                None => (State::NoGame, Tone::Idle, in_short::NO_GAME.into(), None),
            },
            Conn::Connecting => (
                State::Connecting,
                Tone::Idle,
                "Connecting…".into(),
                None,
            ),
            Conn::Reconnecting { backoff, .. } if link_watch::waiting(backoff.since, app.pairing.live_link.answered) => (
                State::Waiting { since: backoff.since },
                Tone::Idle,
                "Waiting for the game…".into(),
                Some("The game answers but is busy (a level load or a world reload); the live view resumes by itself.".into()),
            ),
            Conn::Reconnecting { backoff, why } => (
                State::Reconnecting { since: backoff.since },
                Tone::Idle,
                "Reconnecting…".into(),
                Some(why.clone()),
            ),
            Conn::Lost(why) => (
                State::Lost { why: why.clone() },
                Tone::Error,
                "Live view lost".into(),
                Some(why.clone()),
            ),
            Conn::Connected => {
                let at = self.status.as_ref().map(|s| &s.at);
                let map = self.map();
                if let (MapMatch::Different, Some(game), Some(open)) =
                    (self.map_match(app), map, app.loaded_map())
                {
                    (
                        State::OtherMap {
                            game: game.into(),
                            open: open.into(),
                        },
                        Tone::Warn,
                        format!("Live view of {game}"),
                        Some(format!("Edits stay here while {open} is open.")),
                    )
                } else if !self.live_edits && self.edit_refusal(app).is_none() {
                    let phase = at.map(|a| a.phase);
                    let tick = at.map(|a| a.tick.unwrap_or(a.ticks));
                    let shown_map = map.unwrap_or("game");
                    let activity = phase.map_or("waiting for status", |p| phase_label(p, paused));
                    (
                        State::Viewing {
                            map: map.map(str::to_owned),
                            phase,
                            tick,
                        },
                        Tone::View,
                        format!("Viewing {shown_map} · {activity}"),
                        None,
                    )
                } else if let Some(why) = self.edit_refusal(app).filter(|why| in_short::passes(why)) {
                    (
                        State::Blocked { why: why.clone() },
                        Tone::Idle,
                        in_short::STARTING.into(),
                        Some(why),
                    )
                } else if let Some(why) = self.edit_refusal(app) {
                    let kind = self
                        .session
                        .filter(|k| k.writes().err() == Some(why.as_str()));
                    let short = match kind {
                        Some(SessionKind::CoopHost | SessionKind::CoopGuest) => "co-op session",
                        Some(SessionKind::MpClient) => "multiplayer client",
                        Some(SessionKind::Unknown) => "unknown session",
                        _ => why.as_str(),
                    };
                    let text = format!("Edits stay here: {short}");
                    (
                        State::Blocked { why: why.clone() },
                        Tone::Warn,
                        text,
                        Some(why),
                    )
                } else {
                    // edits_blocked has established the map and status.
                    let at = at.expect("an editable game has reported its status");
                    let map = map.expect("an editable game has reported its map");
                    (
                        State::Editing {
                            map: map.into(),
                            phase: at.phase,
                            tick: at.tick.unwrap_or(at.ticks),
                        },
                        Tone::Live,
                        format!("Editing {map} live"),
                        None,
                    )
                }
            }
        };
        let mut unavailable = self.unavailable_features();
        unavailable.extend(self.presence.reasons().map(str::to_owned));
        let issues = app.pairing.pending.issues(app, self.refused_move_at(Instant::now()));
        let mut view = LinkView {
            issues,
            state,
            tone,
            text,
            why,
            unavailable,
            notes: self.notes(),
            can_sample: self.can_sample(),
            can_play: app.loaded_map().is_some()
                && self.waiting == Waiting::Idle
                && !self.builds_for_play()
                && !matches!(self.conn, Conn::Connecting | Conn::Reconnecting { .. }),
            playtest_busy: self.waiting != Waiting::Idle || self.builds_for_play(),
            can_stop: self.child.is_some() || self.own_game() || self.builds_for_play(),
            stop_ends: Self::stop_ends(app),
            reload_off: paired.then(|| self.play_copy_refusal(app)).flatten(),
            hud_hold_off: self.hud_hold_off(),
            forge_tool_off: self.require_method(agent_proto::forge::method::TOOL).err(),
            start_due: self.rest_due.is_some() || self.rest_copy.is_some() || self.builds_package()
                || app.pairing.requests.contains(&Request::StartAtRest),
            own: self.own_view(),
            play_waits: self.play_waits(app),
            need_waits: app.pairing.starts_for(need::Need::Drive) && self.play_waits(app),
            game_never: app.pairing.game_start() == pair::GameStart::Never && self.child.is_none() && !paired,
            paired,
            over_lab: self.over_lab(),
            lab_read_only: self.lab_read_only(),
            controls: self.controls(),
            paused,
            step: self.step_route(app, 1),
        };
        if let Some(summary) = view.issue_summary() {
            view.text.push_str(" · ");
            view.text.push_str(&summary);
        }
        view
    }

    /// Leave a UI request for the next update.
    /// The newest request still queued (tests).
    #[cfg(test)]
    pub(crate) fn queued_last(&self) -> Option<&Request> {
        self.queue.last()
    }

    pub fn request(&mut self, r: Request) {
        // A test that listens starts no game (docs/apps/studio/ui-hits.md).
        #[cfg(all(test, feature = "native"))]
        if heard::takes_request(&r) {
            return;
        }
        if matches!(r, Request::Edit(false) | Request::Unpair) {
            self.objects.cancel_unsent();
        }
        self.queue.push(r);
    }

    /// Withdraw an offered object write before publishing the View transition.
    fn enter_view(&mut self) {
        self.objects.cancel_unsent();
        self.live_edits = false;
    }

    pub fn retry_endpoint(&self) -> Option<&Endpoint> {
        self.retry.as_ref()
    }

    pub fn pair_socket_text(&mut self, app: &mut App) {
        let text = self.socket_text.trim();
        let endpoint = if text.is_empty() {
            Ok(Endpoint::Unix(agent_proto::default_socket()))
        } else {
            Endpoint::parse(text)
        };
        match endpoint {
            Ok(endpoint) => self.request(Request::PairSocket(endpoint)),
            Err(e) => app.error(format!("pair: {e}")),
        }
    }

    /// Select the game map through the usual unsaved-changes prompt.
    pub fn open_game_map(&self, app: &mut App) {
        let Some(game) = self.map() else { return };
        let map = app
            .maps()
            .iter()
            .chain(&app.mappack_maps())
            .find(|name| MapMatch::of(Some(name), Some(game)) == MapMatch::Same)
            .cloned();
        match map {
            Some(name) => app.dispatch(Action::SelectMap(name)),
            None => app.error(format!(
                "Open a source that contains {game}."
            )),
        }
    }

    /// The running games the editor is not paired with, as one notice:
    /// none while paired or connecting.
    pub fn notice(&self, app: &App) -> Option<Notice> {
        if matches!(self.conn, Conn::Connected | Conn::Connecting | Conn::Reconnecting { .. }) {
            return None;
        }
        let running = self.finder.running();
        // The game Studio started is one game, however many sockets show it.
        if let Some(own) = self.child_endpoint.as_ref()
            && let Some(g) = running.iter().find(|g| &g.endpoint() == own)
        {
            return pair::notice(&[*g], app);
        }
        pair::notice(&running, app)
    }

    /// How the paired game's map compares with the one open here.
    pub fn map_match(&self, app: &App) -> MapMatch {
        pair::map_match(app, self.map())
    }

    fn request_pair(&mut self, app: &mut App, endpoint: Endpoint, source: pair::Source) {
        if self.is_paired() && self.endpoint() != Some(&endpoint) {
            // One session: a live game is left (game.disconnect) before another
            // is connected, and discovery never replaces it.
            let origin = if self.child_endpoint.as_ref() == Some(&endpoint) {
                session::Origin::Launched
            } else {
                session::Origin::Connected
            };
            match app.pairing.resolver.check(origin, &endpoint, self.pid_for(&endpoint)) {
                Err(why) => app.error(format!("Game: {why}")),
                Ok(_) => {
                    self.edits.next_pair = Some((endpoint, source));
                    self.request_leave(app);
                }
            }
        } else {
            self.pair(app, endpoint);
            self.pair_source = source;
        }
    }

    /// Attach to a game offered by the finder. The game is taken
    /// to hold the map as the editor shows it now.
    pub fn pair(&mut self, app: &mut App, endpoint: Endpoint) {
        let own = self.child_endpoint.as_ref() == Some(&endpoint);
        let origin = if own { session::Origin::Launched } else { session::Origin::Connected };
        if let Err(why) = app.pairing.resolver.check(origin, &endpoint, self.pid_for(&endpoint)) {
            app.error(format!("Game: {why}"));
            return;
        }
        self.start(app, endpoint, Options::default());
        self.edits.own_start = own && self.package_preview.is_none() && !self.sandbox_preview;
        self.baseline = None;
        app.info(format!(
            "pairing with the game at {}",
            self.endpoint().map(ToString::to_string).unwrap_or_default()
        ));
    }

    fn start(&mut self, app: &mut App, endpoint: Endpoint, options: Options) {
        self.close_presence();
        app.sandbox_design.hold_in_game = false;
        self.roster.clear();
        self.presence = Default::default();
        self.feedback.clear_moves();
        self.pair_source = pair::Source::Finder;
        self.paired_pid = self.pid_for(&endpoint);
        let origin = if self.child_endpoint.as_ref() == Some(&endpoint) {
            session::Origin::Launched
        } else {
            session::Origin::Connected
        };
        // Callers checked the resolver (`pair`, `run_launch`). A new link is a
        // new lifetime: queued work for the old one is refused by its stamp.
        app.pairing.resolver.end();
        let _ = app.pairing.resolver.begin(origin, endpoint.clone(), self.paired_pid);
        app.tags.live_datums = None;
        app.pairing.clear_mirror();
        app.pairing.play_copy = self
            .launched_copy
            .as_ref()
            .filter(|(game, _, _)| game == &endpoint)
            .map(|(_, revision, checksum)| (*revision, *checksum));
        self.waiting = Waiting::Idle;
        self.methods = None;
        self.playtest_consent = false;
        self.pause_on_return = false;
        self.spawn_after_tick = 0;
        self.spawn_deadline = None;
        self.play_world = app.session.world_rev();
        self.pairing_id += 1;
        // Keep a game's measurements and USB state out of the next session.
        self.vr.new_session();
        self.link = Some(Link::open(endpoint, options));
        self.retry = None;
        self.conn = Conn::Connecting;
        self.status = None;
        self.status_activation = None;
        // A new game: the World keeps Studio's frame until it is in its level.
        self.world_cut.reset();
        self.camera_refused = None;
        self.next_live_status = Instant::now();
        self.scenario_tag = None;

        self.session = None;
        self.edits = Edits::default();
        self.reload_copy = None;
        self.enter_view();
        self.reload.clear();
        self.controller = false;
        self.paused = false;
        self.pending_spawn = None;
    }

    /// Drop the pairing (the game keeps running; our control is released).
    pub fn unpair(&mut self, app: &mut App) {
        if self.link.is_some() {
            app.info("disconnected from the game");
        }
        self.disconnect(app);
    }

    /// Start the game on the open map with the editor's bytes, paired.
    pub fn launch(&mut self, app: &mut App) {
        if let Err(why) = self.launch_copy(app) {
            app.error(format!("Play: {why}"));
        }
    }

    /// `game.start`: the game in editor mode on the open map, paired. It
    /// replaces a game this editor started before.
    /// The panel shows it, and the mirror follows it.
    pub fn start_own(&mut self, app: &mut App) -> Result<(), String> {
        let text = Self::chosen_variant(app)?;
        self.start_own_variant(app, text.as_deref())
    }

    /// The variant text of the open document's chosen mode (`play::mode`):
    /// `None` for the game's default.
    fn chosen_variant(app: &App) -> Result<Option<String>, String> {
        let Some(document) = app.session.map_name() else { return Ok(None) };
        let mode = app.pairing.modes.get(document);
        if mode == mode::Mode::Firefight && !Self::holds_waves(app) {
            return Err(NO_WAVE_GROUND.to_owned());
        }
        mode.variant_text()
    }

    /// Whether the open level has the squads Firefight's waves spawn into. The
    /// game runs none on another level, and says so only in its log.
    fn holds_waves(app: &App) -> bool {
        app.session.encounters().is_some_and(|e| e.now.squads.iter().any(|s| s.name().starts_with("ff_slot_")))
    }

    fn start_own_variant(&mut self, app: &mut App, variant: Option<&str>) -> Result<(), String> {
        let launch = self.prepare_launch(app, variant, None)?;
        self.run_launch(app, launch)?;
        Ok(())
    }

    fn retry_check(&mut self, app: &mut App, at: Option<Vec3>, physics: Option<play_check::Game>) -> Result<(), String> {
        app.pairing.hold_next = false;
        app.pairing.start_failure = None;
        let mut setup = setup::Setup::default();
        if let Some(game) = physics {
            let mut mix = vfs::level_map::Mix::uniform("native");
            mix.physics = game.name().to_owned();
            setup.sandbox = setup::Sandbox::from_mix(&mix)?;
        }
        let mut launch = self.prepare_with_copy(app, None, None, None, None, Some(setup))?;
        launch.bots = None;
        self.run_launch(app, launch)?;
        self.pending_spawn = at.map(|position| Destination::Check { world: app.session.world_rev(), position });
        app.pairing.view.choose(camera::Mode::Player, None);
        app.frame.world.asked = crate::app::world::Source::Game;
        Ok(())
    }

    /// F5, the Play button and a reload's relaunch: the same start as
    /// `game.start`.
    fn launch_copy(&mut self, app: &mut App) -> Result<(), String> {
        if app.pairing.walkthrough {
            self.start_walkthrough(app)
        } else if let Some(mission) = app.pairing.mission.clone().filter(|m| app.campaign_mission_open(&m.map)) {
            self.start_mission(app, mission)
        } else {
            self.start_own(app)
        }
    }

    pub(crate) fn walkthrough_available(app: &App) -> bool {
        app.session.source().and_then(|source| source.open().ok())
            .is_some_and(|map| map.header().cache_type == map::CacheType::Campaign)
    }

    fn start_walkthrough(&mut self, app: &mut App) -> Result<(), String> {
        if !Self::walkthrough_available(app) {
            return Err("Open a Halo 2 campaign level to start a walkthrough".into());
        }
        let mut launch = self.prepare_launch(app, None, None)?;
        launch.hold = false;
        launch.bots = None;
        launch.walkthrough = true;
        self.run_launch(app, launch)
    }

    /// The open map as the campaign mission `mission`, on its settings
    /// (docs/apps/studio/game-campaigns.md, "Play from Studio").
    fn start_mission(&mut self, app: &mut App, mission: Box<content::campaign_list::LevelInfo>) -> Result<(), String> {
        if setup::multiplayer(app) {
            return Err(format!("{} is a multiplayer map, and a mission needs a campaign level", mission.map));
        }
        let mut launch = self.prepare_launch(app, None, None)?;
        launch.hold = false;
        launch.bots = None;
        launch.mission_file = Some(launch::write_mission(&launch::scratch(), &mission)?);
        self.run_launch(app, launch)?;
        app.pairing.mission = Some(mission);
        Ok(())
    }

    /// Prepare the native store descriptor or the document's edited copy.
    pub fn prepare(&mut self, app: &mut App) -> Result<launch::Launch, String> {
        self.prepare_launch(app, None, None)
    }

    /// Every game Studio starts is in editor mode (`--editor`): it boots
    /// straight into the level with no menu, movie or loading screen
    /// (docs/apps/studio/game-view.md, "No loading screens").
    fn prepare_launch(
        &mut self,
        app: &mut App,
        variant: Option<&str>,
        package: Option<&launch::PackageMap>,
    ) -> Result<launch::Launch, String> {
        self.prepare_with_copy(app, variant, package, None, None, None)
    }

    fn prepare_with_copy(
        &mut self,
        app: &mut App,
        variant: Option<&str>,
        package: Option<&launch::PackageMap>,
        ready: Option<warm_copy::Ready>,
        opening: Option<&warm_copy::Opening>,
        trial: Option<setup::Setup>,
    ) -> Result<launch::Launch, String> {
        let opening_dir = opening.map(warm_copy::Opening::directory);
        self.packed.next = None;
        app.read_play_package();
        if package.is_none() && app.session.map_name().is_none() {
            return Err("open a level first".into());
        }
        let h2 = self.next_h2(app).ok_or(launch::NO_H2)?;
        let disc = app.play_disc()
            .ok_or("h2 play needs the disc: open its image or its extracted maps folder, or set H2_DISC")?;
        let package_setup = package.map(|preview| preview.setup(app)).transpose()?.flatten();
        let override_sandbox = package.is_none() || package_setup.is_some();
        let selected = match (package, trial) {
            (Some(_), _) => package_setup.unwrap_or_default(),
            (None, Some(setup)) => setup,
            (None, None) => setup::for_start(app, false)?,
        };
        if package.is_none() && selected.loadout != Default::default() && !setup::multiplayer(app) {
            return Err("The level no longer supports multiplayer loadouts. Reset Play setup.".into());
        }
        let prepared = setup::loadout::apply(&selected.loadout, variant)?;
        let variant = prepared.as_deref();
        let (data, map_dir, level, store_preview) = if let Some(package) = package {
            let data = app.data_root();
            let level = package.launch_level(&disc, &data, |level, cache| {
                if selected.loadout != Default::default() && cache != map::CacheType::Multiplayer {
                    return Err("Starting loadouts require a multiplayer map".into());
                }
                setup::preview::check_package(app, &data, level, &selected.sandbox)
            })?;
            (data, package.dir().to_owned(), level, false)
        } else if selected.sandbox == setup::Sandbox::Native && variant.is_none()
            && let Some(preview) = Self::store_preview(app)
        {
            // A private descriptor keeps the normal editable launch and
            // reload contract. It contains no map bytes or host paths.
            let root = launch::scratch();
            std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
            let dir = match opening_dir {
                Some(dir) => dir.to_owned(),
                None => tempfile::Builder::new().prefix("store-").tempdir_in(root)
                    .map_err(|e| format!("Preparing the store launch: {e}"))?.keep(),
            };
            if opening.and_then(warm_copy::Opening::selected).is_none() {
                preview.write(&dir).map_err(|e| format!("Preparing {}: {e}", preview.stem))?;
            }
            (app.data_root(), dir, preview.stem, false)
        } else {
            let data = app.session.maps_dir().parent().map(PathBuf::from).ok_or("no data root")?;
            let map_dir = opening_dir.map_or_else(|| launch::scratch().join("maps"), PathBuf::from);
            let native = selected.sandbox == setup::Sandbox::Native;
            // A ready package copy cannot stand in for the store's mixed image.
            let built = if native { self.take_built(app, variant, &map_dir)? } else { None };
            let (level, from_store) = match built {
                Some(level) => (level, false),
                None => {
                    let (level, from_store) = Self::make_copy(app, &disc, &map_dir, variant, &selected.sandbox, ready)?;
                    if native {
                        self.package_into(app, &launch::launch_copy(&map_dir, &level))?;
                    }
                    (level, from_store)
                }
            };
            if !from_store {
                app.light_play_copy(&data, &launch::launch_copy(&map_dir, &level));
            }
            (data, map_dir, level, from_store)
        };
        // A Map Pack map plays from the editor's bytes (the map override) on
        // the Halo 2 disc. `h2 play` installs the map pack itself from beside
        // that disc (`mappack.iso`); say so when this one is elsewhere.
        if package.is_none()
            && let Some(document) = app.session.map_name()
            && app.is_mappack_map(document)
            && let Some(pack) = app.mappack().map(|p| p.path().to_owned())
        {
            let found = editor_core::mappack::beside(&disc);
            if !found.is_some_and(|f| matches!((f.canonicalize(), pack.canonicalize()), (Ok(a), Ok(b)) if a == b)) {
                app.info(format!(
                    "Play: {document} is a Map Pack map and {} is not beside the disc, so h2 play will not install the map pack; it plays from the editor's copy. Put the pack beside the disc as mappack.iso to install it as well",
                    pack.display()
                ));
            }
        }
        self.launches += 1;
        let socket = launch::socket_for_launch(self.launches);
        if let Some(d) = socket.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        // A selected store map can already have its agent listening.
        if opening.and_then(warm_copy::Opening::selected).is_none() {
            let _ = std::fs::remove_file(&socket);
        }
        let variant_file = variant
            .map(|text| launch::write_variant(&launch::scratch(), text))
            .transpose()?;
        let disc_level = app.source().is_some_and(|source| {
            launch::source_disc(source).as_deref() == Some(disc.as_path()) && source.location(&level).is_ok()
        });
        Ok(launch::Launch {
            disc_level,
            h2,
            disc,
            data,
            level,
            socket,
            map_dir: (!store_preview).then_some(map_dir),
            editor: true,
            variant_file,
            sandbox: override_sandbox.then_some(selected.sandbox),
            // They play multiplayer maps; the choice stands for the next one.
            bots: self.bots.filter(|_| !Self::walkthrough_available(app)),
            sim_speed: 1,
            forge: false,
            map_variant_file: None,
            size: self.world_size,
            hold: std::mem::take(&mut app.pairing.hold_next),
            editor_view: None,
            walkthrough: false,
            mission_file: None,
            audio: app.pairing.game_audio,
            film: None,
            original: false,
            stock_variant: None,
        })
    }

    /// The open level in `dir` as Play starts it, but for the package in
    /// front ([`with_package`]): its name, and whether the store builds it
    /// instead.
    fn make_copy(
        app: &mut App,
        disc: &std::path::Path,
        dir: &std::path::Path,
        variant: Option<&str>,
        sandbox: &setup::Sandbox,
        ready: Option<warm_copy::Ready>,
    ) -> Result<(String, bool), String> {
        if app.forge_mode.starting {
            // The game puts the variant's things in: a copy with them shown
            // has each twice. A copy made ahead has them.
            return app.under_the_variant(|app| Self::copy_as_shown(app, disc, dir, variant, sandbox, None));
        }
        Self::copy_as_shown(app, disc, dir, variant, sandbox, ready)
    }

    fn copy_as_shown(
        app: &mut App,
        disc: &std::path::Path,
        dir: &std::path::Path,
        variant: Option<&str>,
        sandbox: &setup::Sandbox,
        ready: Option<warm_copy::Ready>,
    ) -> Result<(String, bool), String> {
        app.sync_play_tags();
        let session = &app.session;
        let data = session.maps_dir().parent().map(PathBuf::from).ok_or("no data root")?;
        let sandbox = (*sandbox != setup::Sandbox::Native).then_some((&*app, sandbox));
        let (level, from_store) = launch::prepare_map(session, disc, &data, dir, variant, sandbox, ready)?;
        if from_store {
            setup::check_store_edits(app)?;
            if let Some(document) = app.session.map_name().map(look::bare) {
                // The store's build has no play copy: the sky takes
                // reach it only as the write target package's items.
                app.sky_takes_for_store(&document)?;
            }
            app.fog.in_play = app.session.fog().cloned();
        } else if let Some(document) = app.session.map_name().map(look::bare) {
            // The copy is exact (the package rewrite leaves it alone), so
            // the tags a 3D sky pick copied into the map's package (its
            // donor sky and far models), and what the level has from
            // other maps, are applied to it here.
            let copy = launch::launch_copy(dir, &level);
            if let Some(said) = app.sky_takes_into(&copy, &document)? {
                app.info(said);
            }
            app.brought_to_play(&copy, &document);
            app.fog_to_play(&copy, &document);
        }
        Ok((level, from_store))
    }

    fn run_launch(&mut self, app: &mut App, l: launch::Launch) -> Result<(), String> {
        self.run_preview(app, l, None)
    }

    fn run_preview(&mut self, app: &mut App, l: launch::Launch, package: Option<launch::PackageMap>) -> Result<(), String> {
        self.run_prepared(app, l, package, None)
    }

    fn run_prepared(
        &mut self,
        app: &mut App,
        l: launch::Launch,
        package: Option<launch::PackageMap>,
        opening: Option<warm_copy::Opening>,
    ) -> Result<(), String> {
        // A launch replaces the game Studio started; it never replaces a
        // game someone else started that Studio is connected to.
        app.pairing
            .resolver
            .check(session::Origin::Launched, &Endpoint::Unix(l.socket.clone()), None)
            .map_err(|why| why.to_string())?;
        // A stage or a film is no document's game: nothing is spawned or sent.
        let document = package.is_none() && !stage::is_stage(&l.level) && l.film.is_none();
        // A game booted at rest (held) has no player to place: its launch
        // is done when the level is up, not when a Spartan reaches a spawn
        // (which a held or H3 level may never give). Play places him.
        // The main menu has no player either: its menu is the level.
        let menu = launch::is_main_menu(&l.level);
        // A mission starts where the campaign or its level starts it.
        let placed = document && !menu && l.mission_file.is_none();
        let spawn = if placed && !l.hold && l.map_dir.is_some() { self.play_destination(app) } else { None };
        let log = launch::new_log(&l.data, self.launches).map_err(|e| format!("creating the launch log directory: {e}"))?;
        self.stop_game(app);
        if placed && !l.hold && self.spawn_choice(app) != Spawn::Level && spawn.is_none() {
            app.error(format!(
                "Play: no {} to spawn at; the level's spawn is used",
                self.spawn_choice(app).label().to_lowercase()
            ));
        }
        let line = l.shell_line();
        match warm_copy::launch_or_resume(opening, &l, &log) {
            Ok((child, started)) => {
                app.pairing.run.begin(run::Run::new(u64::from(self.launches), &l.level, Some(child.id()), &l.h2, &log));
                for set in l.dropped_sets() {
                    let key = set.split('=').next().unwrap_or(&set);
                    app.info(format!("{} It starts without {set}; rebuild h2 to have it.", h2_settings::older(key)));
                }
                self.child = Some(child);
                self.spawned_at = Some(started);
                self.log_path = Some(log.clone());
                self.last_command = Some(line.clone());
                let endpoint = Endpoint::Unix(l.socket.clone());
                self.child_endpoint = Some(endpoint.clone());
                self.launched_h2 = crate::update::Watch::new(l.h2.clone());
                app.rebuild.launched_from(crate::app::rebuild::Part::Game, &l.h2);
                self.own_game = Some((l.level.clone(), l.editor));
                self.sandbox_preview = document && l.map_dir.is_none();
                self.own_sandbox = l.sandbox.clone().filter(|_| document);
                if self.sandbox_preview {
                    app.info("Playing a sandbox build. Choose Map native in Setup to send live map edits.");
                }
                self.own_document = if document { app.session.map_name().map(str::to_owned) } else { None };
                self.own_reached = false;
                self.world_cut.expect_menu(menu);
                self.own_lobby = l.bots.is_some();
                app.pairing.bots_seated = l.bots.is_some();
                app.pairing.sim_speed = l.sim_speed;
                self.menu_failure = false;
                app.pairing.held = l.hold;
                self.retrying = None;
                app.pairing.walkthrough = l.walkthrough;
                self.own_forge = l.forge;
                self.package_preview = package;
                app.forge_variants.live = Default::default();
                self.own_copy = l.map_dir.clone().filter(|_| document);
                self.packed.game = self.packed.next.take();
                if self.packed.game.is_some() {
                    app.map_reloaded();
                }
                self.own_reloaded = false;
                self.launched_copy = l.map_dir.as_ref().filter(|_| document).and_then(|dir| {
                    // The checksum of the saved launch copy includes unsaved
                    // edits to the document. Later edits keep this identity.
                    let checksum = if workspace::serve::StorePreview::read(dir).ok()?.is_some() {
                        app.session.source_checksum()?
                    } else {
                        let source = scenario_edit::MapSource::file(launch::launch_copy(dir, &l.level));
                        source.open().ok()?.header().checksum
                    };
                    Some((endpoint.clone(), app.session.world_rev(), checksum))
                });
                self.start(
                    app,
                    endpoint,
                    Options {
                        wait: LAUNCH_WAIT,
                        ..Options::default()
                    },
                );
                app.pairing.play_state = app.pairing.play_state.next(WarmEvent::Launched);
                let editable = document && !self.sandbox_preview;
                self.edits.own_start = editable;
                self.live_edits = editable;
                self.launch_baseline = if editable {
                    let raw = raw_sync::RawBaseline::of_copy(app);
                    app.session.scenario().map(|s| (Baseline::of(s), tag_sync::TagBaseline::of(&app.tags), raw))
                } else {
                    None
                };
                self.pending_spawn = spawn;
                self.waiting = Waiting::Launch;
                self.own_announced = false;
                // The command line and the engine's log go to the Log alone;
                // the World says "Preparing the live view of <level>…"
                // (docs/apps/studio/design-standards.md, "Editor words").
                app.log_debug(format!("{line} (log: {})", log.display()));
                if document {
                    app.play_copy_made();
                }
                Ok(())
            }
            Err(e) => Err(format!("starting {}: {e}", l.h2.display())),
        }
    }

    /// The live view follows the open map. Studio's own engine on its main
    /// menu after it had been in its level (a round that ended) starts
    /// again on the open map, held, once: the start that follows must
    /// reach the level before another follow. On the main menu before it
    /// ever reached the level, the start failed: the World says so with
    /// the engine's own reason from its log and offers **Start again**;
    /// nothing starts on its own (docs/apps/studio/game-view.md, "Follow
    /// the open map").
    fn follow_open_map(&mut self, app: &mut App) {
        // A film's game goes through its menu when a jump starts it again;
        // the film player follows it, not the open map (`play::film`).
        if self.film.is_some() {
            return;
        }
        let Some(level) = self.own_game.as_ref().map(|(level, _)| level.clone()) else { return };
        if self.child.is_none() || !self.is_paired() || self.endpoint() != self.child_endpoint.as_ref() {
            return;
        }
        let Some(at) = self.status.as_ref().map(|s| &s.at) else { return };
        if self.world_cut.reached(at) {
            self.own_reached = true;
            if std::mem::take(&mut self.menu_failure) {
                app.pairing.start_failure = None;
            }
            return;
        }
        if at.phase != agent_proto::Phase::Menu || self.game_load().is_some() {
            return;
        }
        if std::mem::take(&mut self.own_reached) {
            // The round ended: the game is over, not kept. The next Play boots fresh.
            app.log_debug(format!("the live view's engine left {level} for its main menu: ended"));
            self.release_game(app, WarmEvent::Gone);
            Self::back_to_map(app);
        } else if !self.own_lobby && app.pairing.start_failure.is_none() {
            let reason = self.log_path.as_deref().and_then(launch::menu_reason);
            app.pairing.start_failure = Some(match reason {
                Some(why) => format!("{level} did not open in the live view: {why}"),
                None => format!("{level} did not open in the live view."),
            });
            self.menu_failure = true;
        }
    }

    /// The game is over (Stop, or it ended on its own): the World stays the
    /// game's picture, on the editor camera, and the input goes back to
    /// Studio (docs/apps/studio/game-view.md, "In the viewport").
    pub(crate) fn back_to_map(app: &mut App) {
        app.frame.world.asked = crate::app::world::Source::Game;
        app.pairing.input.request_release();
    }

    /// Whether the own game can rest with its simulation unmounted
    /// (`sim.mount`): Stop then unmounts it in place and the picture goes
    /// on drawing the Editor camera.
    pub(crate) fn rests(&self) -> bool {
        self.own_game() && self.is_paired() && self.has_method(SIM_MOUNT)
    }

    // Stop leaves the editor camera drawing on a game with sim.mount.
    // Only a session pause or a pending handoff has to defer live writes.
    fn defer_warm_edits(&self, app: &App) -> bool {
        app.pairing.play_state == PlayState::Warm
            && !(app.pairing.held && self.rests() && self.figure_wait.is_none())
    }

    /// Run the same machine, contacts and riders that Play would run,
    /// leaving the World camera and keyboard with the editor.
    fn simulate_here(&mut self, app: &mut App) {
        if let Err(why) = self.available(app) {
            self.game_refusal(app, format!("Simulate: {why}"));
            return;
        }
        if !self.rests() || self.paused || self.figure_wait.is_some()
            || self.map_match(app) != MapMatch::Same || !(app.pairing.held || self.sim_paused)
            || !self.has_method("render.view")
        {
            self.game_refusal(app, "Simulate needs the open level held in the live view");
            return;
        }
        self.mount(app, true);
        app.pairing.play_state = app.pairing.play_state.next(WarmEvent::Resumed);
        app.pairing.view.choose(camera::Mode::Editor, None);
        app.pairing.input.request_release();
    }

    /// Mounts (`true`) or unmounts the own game's simulation in place
    /// (`sim.mount`; docs/apps/studio/game-view.md, "The game at rest").
    fn mount(&mut self, app: &mut App, on: bool) {
        app.pairing.held = !on;
        self.end_step(if on { "the game was played before the step ended" } else { "the game stopped before the step ended" }, on);
        if on {
            // Play replaces the Spartan left standing.
            app.pairing.figure = None;
            self.sim_paused = false;
            self.overtake_figure_read();
        }
        self.call(SIM_MOUNT, json!({"mounted": on}), Purpose::Control("mount"));
        if !on {
            self.apply_superbounce(false);
        }
    }

    /// Superbounce for a walk: `true` forces the game's mode on, so its
    /// assist, readout and guide run on this map whatever the game type;
    /// `false` gives the mode back to the game type when a walk forced it.
    fn apply_superbounce(&mut self, on: bool) {
        if !self.has_method(SUPERBOUNCE_SET) || !self.own_game() {
            return;
        }
        if on {
            self.call(SUPERBOUNCE_SET, json!({"on": true}), Purpose::Control("superbounce"));
        } else if self.superbounce_forced {
            self.call(SUPERBOUNCE_SET, json!({"on": null}), Purpose::Control("superbounce"));
        }
        self.superbounce_forced = on;
    }

    /// The "Game audio" setting (the Game menu's, `game.settings
    /// {game_audio}`): whether the own game opens the audio device. The
    /// device is opened at boot, so a game at rest (or kept warm) is ended
    /// and starts again on the open map with the new flag; a game being
    /// played, or still booting, keeps its sound until the next start.
    pub fn set_game_audio(&mut self, app: &mut App, on: bool) {
        if app.pairing.game_audio == on {
            return;
        }
        app.pairing.game_audio = on;
        let state = if on { "on" } else { "off" };
        let resting = self.child.is_some() && match app.pairing.play_state {
            PlayState::Idle | PlayState::Warm => true,
            PlayState::Playing => app.pairing.held,
            PlayState::Booting => false,
        };
        if resting {
            app.info(format!("Game audio {state}: the live view starts again"));
            self.release_game(app, WarmEvent::Release);
            self.rest_tried = None;
        } else {
            app.info(format!("Game audio {state}: from the next start of the game"));
        }
    }

    /// Once a frame: the open map's game boots at rest in the background,
    /// so the World shows its picture and Play can mount it in place.
    /// Once per map: a failure stays said (with Retry) until Retry or
    /// another map; a connected game, a game of Studio's already running or
    /// booting, or a setting that starts none ([`pair::GameStart`]) starts nothing.
    fn drive_rest(&mut self, app: &mut App, now: Instant) {
        // The exit of a level that is no longer open is over.
        if let (Some(on), Some(here)) = (&self.exited_on, app.session.map_name())
            && !on.eq_ignore_ascii_case(here)
        {
            self.exited_on = None;
            self.rest_due = None;
            app.pairing.exited = None;
            app.pairing.start_failure = None;
            app.pairing.restarts = 0;
        }
        // A new failure replaces the reason a retry kept.
        if app.pairing.start_failure.is_some() || app.pairing.exited.is_some() {
            self.retrying = None;
        }
        if self.builds_package() || self.trying.in_range() {
            return;
        }
        if !app.pairing.wants_game(app.session.world_rev()) || self.child.is_some() || self.link_open() || self.is_paired() || app.pairing.play_state != PlayState::Idle {
            return;
        }
        let Some(map) = app.session.map_name().map(str::to_owned) else { return };
        // A World stopped on purpose stays stopped until Retry.
        if app.pairing.run.is_stopped(Some(map.as_str())) {
            return;
        }
        if self.rest_due.is_some_and(|due| now < due) || self.rest_tried.as_deref() == Some(map.as_str()) {
            return;
        }
        // Another level is on its way in: this one's game would be ended
        // before it showed anything.
        if app.loads.opening_target().is_some_and(|(name, _)| !name.eq_ignore_ascii_case(&map)) {
            return;
        }
        // A start of its own, not the restart after an exit: the last
        // exit and its count are another game's.
        if self.rest_due.take().is_none() {
            app.pairing.exited = None;
            app.pairing.restarts = 0;
        }
        self.rest_tried = Some(map);
        app.pairing.requests.push(Request::StartAtRest);
    }

    /// The own game exited without Studio ending it: the Log and
    /// `session.log` say how (`play::exit`), the World shows Studio's own
    /// frame with the reason, and the open level's game is started again
    /// once, at rest, after [`exit::BACKOFF`]. A second exit in a row, or a
    /// start for Play that never reached its level, waits for **Restart**.
    fn child_exited(&mut self, app: &mut App, exited: exit::Exited, now: Instant) {
        let mut lines = exited.log_lines().into_iter();
        if let Some(head) = lines.next() {
            app.error(head);
        }
        for line in lines {
            app.log_only(line);
        }
        // The first failure and the log's tail are kept before any retry
        // overwrites the exit (`play::run`).
        if app.pairing.run.fail(&exited.why, &exited.tail, exited.log.as_deref())
            && let Some(run) = &app.pairing.run.current
        {
            let line = format!("first failure of this start: {}", run.line());
            app.log_only(line);
        }
        // A held start is the game at rest itself. One started to be played
        // comes back at rest once it was up on the open level; the same
        // start again would only die the same way.
        let returns = app.pairing.held
            || (self.own_document.is_some() && app.pairing.play_state != PlayState::Booting);
        self.exited_on = self.own_document.clone().or_else(|| app.session.map_name().map(str::to_owned));
        // What a reload was for says nothing of the start after an exit.
        self.reload_why = None;
        if self.spawned_at.is_some_and(|t| now.saturating_duration_since(t) >= exit::STEADY) {
            app.pairing.restarts = 0;
        }
        let level = self.own_game.as_ref().map(|(level, _)| level.clone());
        match exit::after(returns && app.pairing.wants_game(app.session.world_rev()), app.pairing.restarts) {
            exit::After::Restart(delay) => {
                app.pairing.restarts += 1;
                app.pairing.start_failure = None;
                self.rest_due = Some(now + delay);
                self.rest_tried = None;
            }
            exit::After::Stop => {
                self.rest_due = None;
                #[cfg(feature = "native")]
                app.spark_fault(spark_guide::lines::FAULT_GAME, &exited.why);
                app.pairing.start_failure = Some(match (&level, self.is_paired()) {
                    (Some(level), false) => format!("The live view closed before it showed {level}. {}", exited.why),
                    _ => exited.why.clone(),
                });
            }
        }
        app.pairing.exited = Some(exited);
        self.child = None;
        self.spawned_at = None;
        self.child_gone(app);
        Self::back_to_map(app);
    }

    /// The own game's process, if it has ended: its exit (status, the
    /// log's last lines and the log's path) is taken in, and the World
    /// shows it. True when it had.
    fn reap_child(&mut self, app: &mut App, now: Instant) -> bool {
        let Some(c) = &mut self.child else { return false };
        let Ok(Some(status)) = c.try_wait() else { return false };
        let mut exited = exit::Exited::of(&status, self.log_path.as_deref());
        exited.pid = Some(c.id());
        exited.since = self.spawned_at.and_then(|t| std::time::SystemTime::now().checked_sub(now.saturating_duration_since(t)));
        self.crash_look = exited.crashed().then_some((now, now));
        self.child_exited(app, exited, now);
        true
    }

    /// While the own game's link is down, every [`exit::GUEST_LOOK_EVERY`]:
    /// a game that stopped inside its window (the window stays open with
    /// "The game crashed", so its process runs on and answers nothing) is
    /// an exit, not a game "still running". Its process is ended and the
    /// World shows the stop as it shows an exit: the reason, the log's last
    /// lines and its path. True when it had stopped.
    fn look_for_guest_stop(&mut self, app: &mut App, now: Instant) -> bool {
        if self.child.is_none() || self.guest_look.is_some_and(|next| now < next) {
            return false;
        }
        self.guest_look = Some(now + exit::GUEST_LOOK_EVERY);
        let Some(log) = self.log_path.clone() else { return false };
        let text = exit::log_end(&log);
        let Some(reason) = exit::guest_stopped(&text) else { return false };
        let Some(mut c) = self.child.take() else { return false };
        let pid = c.id();
        // Dropping it ends and reaps the process (`launch::OwnedChild`).
        let _ = c.kill();
        let _ = c.wait();
        drop(c);
        let mut exited = exit::Exited::new(None, None, &text, Some(&log));
        exited.why = format!("The game stopped inside its window ({reason}); ick ended its process");
        exited.pid = Some(pid);
        app.log_only(format!("the live view's game stopped inside its window: {reason}"));
        // `child_exited` reads the child as gone.
        self.child = None;
        self.child_exited(app, exited, now);
        true
    }

    /// Once a frame after the own game crashed: its crash report is looked
    /// for every [`crash_report::LOOK_EVERY`] for [`crash_report::LOOK_FOR`]
    /// (macOS writes it a moment after the exit), and kept on the exit for
    /// the World and `game.status`.
    fn look_for_crash_report(&mut self, app: &mut App, now: Instant) {
        let Some((exited_at, next)) = self.crash_look else { return };
        if now < next {
            return;
        }
        let Some(exited) = app.pairing.exited.as_mut().filter(|e| e.report.is_none()) else {
            self.crash_look = None;
            return;
        };
        let since = exited.since.unwrap_or_else(std::time::SystemTime::now);
        let found = crash_report::reports_dir().and_then(|dir| crash_report::find(&dir, exited.pid, since));
        if let Some(report) = found {
            let line = format!("the game's crash report: {}", report.path.display());
            exited.report = Some(report);
            self.crash_look = None;
            app.log_only(line);
        } else if now.saturating_duration_since(exited_at) >= crash_report::LOOK_FOR {
            self.crash_look = None;
        } else {
            self.crash_look = Some((exited_at, now + crash_report::LOOK_EVERY));
        }
    }

    /// Once a frame: while the World shows the Spartan's view (the game's
    /// picture on Player) his eye is kept; the frame it stops (Stop,
    /// Free or Editor picked) the editor camera is put in his
    /// eye with his lens and flies out behind him (`play::fly_out`). The
    /// flight goes on here, with a window or without one, until it lands or
    /// something else moves the camera.
    fn drive_fly_out(&mut self, app: &mut App, now: Instant) {
        let shows = self.is_paired()
            && app.frame.world.asked == crate::app::world::Source::Game
            && app.pairing.view.mode() == camera::Mode::Player;
        if shows {
            if let Some(eye) = spartan_eye(app) {
                self.spartan = Some(eye);
            }
            app.pairing.flight = None;
            return;
        }
        let Some(from) = self.spartan.take() else {
            // One that has landed stays for this frame's viewport, which
            // would glide to a camera moved from outside.
            let flight = app.pairing.flight.filter(|f| !f.arrived() && f.holds(app.session.camera()));
            app.pairing.flight = flight.map(|mut flight| {
                flight.step(now);
                *app.session.camera_mut() = flight.camera();
                flight
            });
            return;
        };
        let fov = app.camera_fov();
        let to = fly_out::third_person(from.eye, from.yaw, fov, |ray| app.session.surface_hit(ray));
        let flight = fly_out::Flight::new(from, to, now);
        *app.session.camera_mut() = flight.camera();
        app.pairing.flight = Some(flight);
    }

    /// Whether the game that exited is to be started again.
    pub fn restarting(&self) -> bool {
        self.rest_due.is_some()
    }

    /// The World's Restart: boot the open map's game again. The last
    /// attempt's reason moves to [`Self::retrying`], so the World keeps
    /// saying it until the new start spawns a game or fails in turn.
    pub fn retry_rest(&mut self, app: &mut App) {
        app.pairing.run.resume();
        self.rest_tried = None;
        self.rest_due = None;
        app.pairing.restarts = 0;
        // Try again on a stalled retry keeps that retry's reason, with a
        // fresh clock.
        let why = app.pairing.start_failure.take().or_else(|| app.pairing.exited.take().map(|e| e.why)).or_else(|| self.retrying.take().map(|(why, _)| why));
        app.pairing.exited = None;
        self.retrying = why.map(|why| (why, Instant::now()));
    }

    /// The status screen's Retry. A link that is reconnecting or lost is
    /// opened again now, as Reconnect does: the game runs on and no second
    /// game starts. Otherwise the open map's game boots again
    /// ([`Self::retry_rest`]).
    pub fn retry_world(&mut self, app: &mut App, now: Instant) {
        app.pairing.game_wanted = Some(app.session.world_rev());
        self.retry_rest(app);
        if matches!(app.pairing.phase, recovery::Phase::Reconnecting | recovery::Phase::Lost) {
            self.reconnect_now(app, now);
        }
    }

    /// The status screen's **Reload level** (and **Restart game** on a
    /// lost link): Studio's own game, alive on its menu after the level
    /// failed to load or behind a link that will not answer, is ended with
    /// its link, and the open level starts again at rest. The automatic
    /// start refuses while that game or link is up, so Retry alone could
    /// not (docs/apps/studio/game-view.md, "The World's loading and
    /// recovery screen").
    pub fn reload_world(&mut self, app: &mut App, now: Instant) {
        let paired_own = self.is_paired() && self.child_endpoint.is_some() && self.endpoint() == self.child_endpoint.as_ref();
        let own = self.child.is_some();
        if own {
            self.release_game(app, WarmEvent::Release);
        }
        if paired_own || (own && !matches!(self.conn, Conn::Off)) || matches!(self.conn, Conn::Reconnecting { .. } | Conn::Lost(_)) {
            self.link = None;
            self.disconnect(app);
        }
        self.own_game = None;
        self.own_document = None;
        self.child_endpoint = None;
        self.menu_failure = false;
        app.pairing.game_wanted = Some(app.session.world_rev());
        self.retry_rest(app);
        if self.retrying.is_none() {
            let level = app.session.map_name().unwrap_or("the level").to_owned();
            self.retrying = Some((format!("Reloading {level}"), now));
        }
        Self::back_to_map(app);
    }

    /// The status screen's Stop: the own game ends and is not started again
    /// on its own, and a link being retried is given up. The World stays
    /// stopped until Retry, a new start or another map
    /// (`run::Record::is_stopped`).
    pub fn stop_world(&mut self, app: &mut App) {
        let map = app.session.map_name().unwrap_or_default().to_owned();
        app.pairing.run.stop(&map);
        self.rest_due = None;
        self.rest_tried = Some(map);
        self.release_game(app, WarmEvent::Release);
        if self.is_paired() || !matches!(self.conn, Conn::Off) {
            self.link = None;
            self.disconnect(app);
        }
        self.own_game = None;
        self.own_document = None;
        self.child_endpoint = None;
        app.pairing.exited = None;
        app.pairing.start_failure = None;
        app.pairing.restarts = 0;
        self.retrying = None;
        self.menu_failure = false;
        Self::back_to_map(app);
    }

    /// The status screen's Reconnect: open the link to the game again now,
    /// with a fresh clock, without touching the game's process.
    pub fn reconnect_now(&mut self, app: &mut App, now: Instant) {
        match &self.conn {
            Conn::Reconnecting { why, .. } => {
                let why = why.clone();
                self.link = None;
                self.conn = Conn::Reconnecting { backoff: auto::Backoff::new(now), why };
            }
            Conn::Lost(_) => {
                if let Some(endpoint) = self.retry.clone() {
                    self.conn = Conn::Off;
                    self.pair(app, endpoint);
                }
            }
            _ => {}
        }
    }

    /// A picture that died while the link is up (a busy game left its open
    /// unanswered, or closed it in a world reload) is opened again by itself,
    /// [`picture::REOPEN`] after it died, once the game is out of any load.
    /// The World waits on it rather than showing the failure for good.
    fn drive_picture(&mut self, app: &mut App, now: Instant) {
        let local = matches!(self.endpoint(), Some(Endpoint::Unix(_)));
        if !self.is_paired() || !local || !self.has_method(agent_proto::picture::OPEN) || self.game_load().is_some() {
            return;
        }
        let Some(shown) = app.pairing.picture.as_ref() else { return };
        if !shown.dead() {
            self.picture_retry = None;
            return;
        }
        let due = *self.picture_retry.get_or_insert(now + picture::REOPEN);
        if now < due {
            return;
        }
        self.picture_retry = None;
        app.pairing.picture = self.endpoint().cloned().map(picture::Picture::open);
        app.pairing.live_link.picture_reopens += 1;
    }

    /// `game.debug.drop_link`: the link ends as if the socket broke while
    /// the game runs on; Studio reconnects (`Event::Lost`).
    fn drop_link(&mut self, app: &mut App) {
        if self.link.is_some() && matches!(self.conn, Conn::Connected) {
            self.on_event(app, Event::Lost("the link was dropped by game.debug.drop_link".into()));
        }
    }

    /// A mirror worker that panicked ends the link as a broken socket
    /// would (`stream::Stream::died`): the World says Reconnecting, and the
    /// new link opens a new mirror.
    fn mirror_died(&mut self, app: &mut App) {
        let Some(why) = app.pairing.mirror.as_ref().and_then(|m| m.died()) else { return };
        if self.link.is_some() && matches!(self.conn, Conn::Connected) {
            self.on_event(app, Event::Lost(why));
        }
    }

    /// Whether the status screen is up with a game there is nothing to keep
    /// of: none answers yet, the link is lost, the level did not load, or a
    /// start is due. A game being played whose level only loads again is
    /// kept, until that takes too long (`recovery::SLOW`).
    fn stop_ends(app: &App) -> bool {
        use recovery::{Recovery, Step};
        let pairing = &app.pairing;
        match &pairing.recovery {
            Recovery::None | Recovery::Crashed(_) | Recovery::Failed { .. } | Recovery::Stopped => false,
            Recovery::Starting(s) if matches!(s.step, Step::Load | Step::Picture) => {
                s.slow.is_some() || pairing.held || matches!(pairing.play_state, PlayState::Booting | PlayState::Idle)
            }
            _ => true,
        }
    }

    /// Stop: the World returns to the map at once. A game Studio started
    /// stays loaded for the next Play when "Keep the game loaded after Stop"
    /// is on (at rest when it offers `sim.mount`, else paused); a boot under
    /// way, or the setting off, ends it. One that does not come up, is lost
    /// or is about to start again is ended for good ([`Play::stop_world`]):
    /// Shift+F5 and the status screen's Stop are this one request.
    /// A game on the file for the original Xbox ends: it is no game to keep
    /// for the next Play.
    fn stop_request(&mut self, app: &mut App) {
        if self.original.is_some() {
            return self.leave_original(app);
        }
        if Self::stop_ends(app) {
            self.stop_world(app);
            return;
        }
        if self.drop_asked_build() && self.child.is_none() && !self.own_game() {
            Self::back_to_map(app);
            return;
        }
        let state = app.pairing.play_state;
        // Host pacing lasts for the process. Keeping an accelerated game
        // here would speed up the next ordinary Play as well.
        if app.pairing.sim_speed != 1 {
            self.release_game(app, WarmEvent::Release);
            if app.pairing.keep_game_loaded {
                self.retry_rest(app);
            }
            Self::back_to_map(app);
            return;
        }
        // A game that rests: Stop unmounts the simulation in place and the
        // picture returns to the Editor camera, at rest. Nothing is ended,
        // unless the setting is off.
        if app.pairing.keep_game_loaded && self.rests() && state != PlayState::Booting {
            app.pairing.play_state = state.next(WarmEvent::Stop { keep: true });
            self.waiting = Waiting::Idle;
            self.pending_spawn = None;
            self.warm_placed = false;
            // The Spartan stays in the game's world in his pose: read now
            // (unless Pause already did), the unmount follows the answer.
            app.pairing.held = true;
            self.end_step("the game stopped before the step ended", false);
            if std::mem::take(&mut self.sim_paused) {
                self.call(SIM_MOUNT, json!({"mounted": false}), Purpose::Control("mount"));
                self.apply_superbounce(false);
            } else {
                self.keep_figure(app, figure::Then::Stop);
            }
            app.pairing.view.choose(camera::Mode::Editor, None);
            Self::back_to_map(app);
            return;
        }
        let keep = app.pairing.keep_game_loaded
            && self.own_game()
            && self.is_paired()
            && (state == PlayState::Warm || self.controls().pause.is_none());
        let next = state.next(WarmEvent::Stop { keep });
        if next == PlayState::Warm {
            if state != PlayState::Warm {
                app.pairing.play_state = next;
                self.waiting = Waiting::Idle;
                self.pending_spawn = None;
                self.warm_placed = false;
                self.warm_pause_at = Some(Instant::now() + warm::KEEP_PAUSED_EVERY);
                self.pause();
                app.log_debug("the live view's engine is kept, paused, for the next Play");
            }
        } else {
            app.pairing.play_state = next;
            self.stop_game(app);
        }
        Self::back_to_map(app);
    }

    /// End Studio's own game now, whatever its state, and record why.
    fn release_game(&mut self, app: &mut App, event: WarmEvent) {
        app.pairing.play_state = app.pairing.play_state.next(event);
        self.stop_game(app);
    }

    /// Once a frame: a game Studio started for a document ends when another
    /// document is open, in any state (at rest, booting, playing), so the
    /// next `drive_rest` boots the new level's game from a freshly written
    /// play copy: one game, always on the open level. A spawn still pending
    /// (or timed out) for the old level goes with it. A warm game is
    /// `warm_upkeep`'s.
    fn follow_document(&mut self, app: &mut App) {
        if self.film.is_some() || self.package_preview.is_some() || app.pairing.play_state == PlayState::Warm {
            return;
        }
        let Some(started_for) = self.own_document.as_deref() else { return };
        let opening = app.loads.opening_target();
        let Some(here) = app.session.map_name().or_else(|| opening.as_ref().map(|(name, _)| name.as_str())) else { return };
        if here.eq_ignore_ascii_case(started_for) {
            return;
        }
        app.log_debug(format!("the live view's engine ended: the open document changed to {here}"));
        self.let_go(app, WarmEvent::MapSwitch);
    }

    /// Ends Studio's own game with its link, as though none had been started:
    /// the World is not stopped, and what wants a game next starts one.
    fn let_go(&mut self, app: &mut App, event: WarmEvent) {
        // The link goes with it now, not after the reconnect gives up, so the
        // next frame can boot another game.
        let paired_own = self.is_paired() && self.child_endpoint.is_some() && self.endpoint() == self.child_endpoint.as_ref();
        self.release_game(app, event);
        if paired_own {
            self.disconnect(app);
        }
        // `stop_game` forgets the game only once its child is reaped; it is
        // no longer the one to follow either way.
        self.own_game = None;
        self.own_document = None;
        self.child_endpoint = None;
        self.waiting = Waiting::Idle;
        self.pending_spawn = None;
        self.spawn_deadline = None;
        self.warm_placed = false;
        self.rest_tried = None;
        self.rest_due = None;
        // The next game is a first start, not the old one's reload.
        self.reload_why = None;
    }

    /// A warm game's upkeep, once a frame: it goes when the map changes, the
    /// setting is turned off or the machine is short of memory, and its
    /// pause is asked for again before it can expire.
    fn warm_upkeep(&mut self, app: &mut App, now: Instant) {
        if app.pairing.play_state != PlayState::Warm {
            return;
        }
        let here = app.session.map_name();
        // The installed level name can differ from a renamed document.
        let started = self.own_document.as_deref().or_else(|| self.own_game.as_ref().map(|(name, _)| name.as_str()));
        let on_here = started.zip(here).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
        let rests = self.rests();
        if !app.pairing.keep_game_loaded {
            app.log_debug("the kept engine ended: the setting is off");
            self.release_game(app, WarmEvent::Release);
        } else if !on_here {
            app.log_debug("the kept engine ended: the open map changed");
            self.release_game(app, WarmEvent::MapSwitch);
        } else if self.warm_pressure_at.is_none_or(|due| now >= due) {
            self.warm_pressure_at = Some(now + warm::PRESSURE_EVERY);
            if host_shell::machine().short_of_memory() {
                app.log_debug("the kept engine ended: the machine is short of memory");
                self.release_game(app, WarmEvent::Release);
            }
        } else if !rests
            && !self.paused
            && self.is_paired()
            // During a warm Play the session must tick until the move replies.
            && self.pending_spawn.is_none()
            && self.warm_pause_at.is_none_or(|due| now >= due)
        {
            self.warm_pause_at = Some(now + warm::KEEP_PAUSED_EVERY);
            self.pause();
        }
    }

    /// Where Play puts the player: the spawn the owner chose, else the ground
    /// under the editor camera.
    fn play_destination(&self, app: &App) -> Option<Destination> {
        match app.pairing.spawn {
            None => Some(Destination::Position(ground(app, app.session.camera().target))),
            Some(_) => self.destination(app),
        }
    }

    /// End the game this editor started.
    pub fn stop_game(&mut self, app: &mut App) {
        self.opening = None;
        self.rest_copy = None;
        self.drop_build();
        if let Some(mut c) = self.child.take() {
            if matches!(c.try_wait(), Ok(None)) {
                let _ = c.kill();
                app.log_debug("stopped the live view's engine");
            }
            let _ = c.wait();
            self.child_gone(app);
        }
    }

    /// Print "Halo 2 running on {level}" once, when the launched game is
    /// first found by the finder or connected.
    fn announce_own_game(&mut self, app: &mut App) {
        if self.own_announced || self.child.is_none() {
            return;
        }
        let Some((level, _)) = &self.own_game else { return };
        let found = self.is_paired() && self.endpoint() == self.child_endpoint.as_ref()
            || self.child_endpoint.as_ref().is_some_and(|ep| {
                self.finder.running().iter().any(|g| &g.endpoint() == ep)
            });
        if found {
            self.own_announced = true;
            app.log_debug(format!("the live view's engine is up on {level}"));
        }
    }

    fn child_gone(&mut self, app: &mut App) {
        self.sandbox_preview = false;
        self.own_sandbox = None;
        self.sim_paused = false;
        self.forget_step();
        self.figure_wait = None;
        app.pairing.play_state = app.pairing.play_state.next(WarmEvent::Gone);
        self.warm_placed = false;
        self.film_gone(app);
        self.launched_h2 = None;
        app.pairing.walkthrough = false;
        app.pairing.mission = None;
        app.update.set_game_stale(false);
        self.own_game = None;
        self.own_document = None;
        self.own_announced = false;
        self.own_reached = false;
        self.own_lobby = false;
        app.pairing.bots_seated = false;
        app.pairing.sim_speed = 1;
        self.own_forge = false;
        self.package_preview = None;
        self.original = None;
        app.xbox_ended();
        app.forge_variants.live = Default::default();
        if let Some(ep) = self.child_endpoint.take() {
            self.finder.forget(&ep);
            if self.launched_copy.as_ref().is_some_and(|(game, _, _)| game == &ep) {
                self.launched_copy = None;
            }
            if self.endpoint() == Some(&ep) {
                self.disconnect(app);
            }
        }
    }

    /// The position selected by [`Self::spawn_choice`], if any.
    pub fn spawn_point(&self, app: &App) -> Option<Vec3> {
        match self.spawn_choice(app) {
            Spawn::Level => None,
            Spawn::Resume => self.saved_place(app).map(|p| p.pos),
            Spawn::Camera => Some(ground(app, app.session.camera().target)),
            Spawn::Selection => app.session.selected_transform().map(|t| {
                let p = t.position;
                [p[0], p[1], p[2] + LIFT]
            }),
        }
    }

    /// Once a frame: the link's news, the launched game's state, and edits
    /// to send.
    pub fn update(&mut self, app: &mut App) {
        self.update_at(app, Instant::now());
        app.pairing.bots = self.bots;
    }

    fn update_at(&mut self, app: &mut App, now: Instant) {
        self.expire_reload(app, now);
        self.pump_step(app, now);
        // The level loading bumps the world revision; that is not a reason to
        // drop the launch (its pending spawn, or the move already sent for it)
        // the game is still coming up for.
        if !matches!(self.waiting, Waiting::Idle | Waiting::Launch | Waiting::Spawn(_))
            && self.play_world != app.session.world_rev()
        {
            self.cancel_reload();
        }
        let resolver = &app.pairing.resolver;
        if self.finder.poll(|game| resolver.is_worker(&game.endpoint(), game.pid)) {
            if let Some(pid) = self.endpoint().and_then(|ep| self.pid_for(ep)) {
                self.paired_pid = Some(pid);
            }
        }
        if let Some(watch) = &mut self.launched_h2
            && self.child.is_some()
            && watch.updated()
        {
            app.update.set_game_stale(true);
        }
        app.training.gate = self.training_gate(app);
        self.reap_child(app, now);
        if matches!(self.conn, Conn::Reconnecting { .. } | Conn::Lost(_)) {
            self.look_for_guest_stop(app, now);
        } else {
            self.guest_look = None;
        }
        self.look_for_crash_report(app, now);
        if std::mem::take(&mut app.pairing.run.drop_link) {
            self.drop_link(app);
        }
        self.mirror_died(app);
        self.announce_own_game(app);
        self.follow_document(app);
        self.follow_original(app);
        self.warm_upkeep(app, now);
        self.reconnect(app, now);
        let events = self.link.as_ref().map(Link::drain).unwrap_or_default();
        for e in events {
            self.on_event(app, e);
        }
        self.drive_picture(app, now);
        self.follow_open_map(app);
        self.forge_pool_tick(app, now);
        self.film_tick(app, now);
        if let Some(stream) = app.pairing.mirror.clone() {
            let previous_epoch = app.pairing.shown.as_ref().map(|sample| sample.epoch);
            app.pairing.display.refresh(
                stream.snapshot().as_deref(),
                now,
                app.pairing.latest || self.paused,
                &mut app.pairing.shown,
            );
            let pairing = &mut app.pairing;
            if let Some(sample) = &pairing.shown {
                pairing.path.record(sample);
                pairing.players = Some(sample.players.len());
            }
            if let Some(sample) = &app.pairing.shown
                && (previous_epoch != Some(sample.epoch) || now >= self.next_live_status)
            {
                if app.pairing.stream_map.is_null() {
                    app.pairing.stream_map = stream.status(false)["map"].clone();
                }
                self.next_live_status = now + Duration::from_secs(1);
                if self.has_method(agent_proto::live::STATUS) {
                    self.call(agent_proto::live::STATUS, Value::Null, Purpose::LiveStatus);
                }
            }
        }
        self.drive_rebuild(app, now);
        // Revalidate queued controls against the newest map, session and local unit.
        self.prepare_opening(app);
        self.poll_package(app);
        self.drive_play_due(app, now);
        self.take_requests(app, now);
        self.drive_sandbox_hold(app);
        self.observe_possession(app);
        self.poll_rest_copy(app);
        self.drive_package(app);
        self.poll_vr_scene(app);
        // The original's file is played as it was written.
        let ours = self.original.is_none() && !self.trying.in_range();
        if ours {
            if self.is_paired() {
                app.rules.go_live(now);
            }
            self.send_rules_reload(app);
            self.send_script_swap(app, now);
            self.send_script_debug(app);
        }
        self.ask_rules_state(app, now);
        app.light_bake_auto_tick(crate::app::light_bake_auto::now_ms());
        if ours {
            self.send_lighting_reload(app);
            self.send_water(app);
            self.send_terrain(app, now);
        }
        self.pump_rendered_bsp(app, now);
        self.send_maps_rescan(app);
        if ours {
            self.send_script_preview(app, now);
            self.send_shader_overrides(app);
        }
        // Resolve a stale Player selection before recording the displayed eye.
        // Otherwise the next frame flies out of a view the held game never showed.
        if app.pairing.held && !app.pairing.input.captured() {
            app.pairing.view.editor_at_rest(app.pairing.play_state);
        }
        self.drive_fly_out(app, now);
        app.apply_camera_lens();
        self.drive_rest(app, now);
        self.drive_camera(app);
        if ours {
            self.drive_blockout(app);
            self.shading_pump(app);
            self.env_pump(app);
        }
        self.drive_overlays(app);
        self.drive_pane_size(app);
        self.drive_level_view(app, now);
        self.drive_input(app);
        self.drive_hands(app, now);
        self.engine_pump(app, now);
        // Before Inspect's pump: an armed light pick reads its click.
        self.light_tools_pump(app, now);
        self.inspect_pump(app);
        self.menu_open_pump(app);
        self.world_pick_pump(app, now);
        self.physics_lab_pump(app, now);
        self.profiler_pump(app, now);
        self.vr_tick(now);
        self.bench_tick(app, now);
        self.editor_tick(app, now);
        self.vr_desk_pump(app, now);
        if !self.trying.in_range() {
            self.remember_place(app);
        }
        self.maybe_spawn(app);
        self.continue_playtest(app);
        if self.waiting == Waiting::Idle && std::mem::take(&mut self.pause_on_return) {
            self.window_focus(app, true);
        }
        if !matches!(self.conn, Conn::Reconnecting { .. }) {
            // A document change goes on the frame it is made when no
            // write is in flight: a drag sends at most one batch a frame,
            // each the diff of everything changed since the last answer.
            let changed = self.edits.document_changed(app);
            if self.defer_warm_edits(app) {
                if changed {
                    self.refresh_pending(app, false);
                }
            } else if self.next_push.is_none_or(|due| now >= due) || (changed && self.live_edits && !self.edit_in_flight()) {
                self.next_push = Some(now + PUSH_EVERY);
                self.push_edits(app);
            } else if changed {
                self.refresh_pending(app, false);
            }
        }
        // Every write's deliveries (docs/apps/studio/live-editors.md).
        self.fan_out(app);
        self.try_update(app, now);
        let loaded = self.baseline.as_ref()
            .filter(|_| self.edits.world == Some(app.session.world_rev()))
            .map(|(_, base)| base);
        app.pairing.update_placement_layouts(&app.session, loaded);
        select::update(app, now);
        Self::update_shared_camera(app);
        self.update_objects(app, now);
        self.expire_move_feedback(app, now);
        self.unanswered = self.unanswered_at(now);
        // The reload is over once its level shows again.
        if self.reload_why.is_some() && self.reload_copy.is_none() && self.picture_shown(app) {
            self.reload_why = None;
        }
        if self.exited_on.is_some() && self.child.is_some() && self.picture_shown(app) {
            self.exited_on = None;
        }
        self.publish(app);
        self.update_presence(app, timeline::host_clock::Instant::now());
    }

    /// Game-link controls requested by the UI and by `game.*`.
    fn take_requests(&mut self, app: &mut App, now: Instant) {
        let mut reqs = std::mem::take(&mut self.queue);
        reqs.append(&mut app.pairing.requests);
        if self.edits.opening_walk.is_some() {
            if !app.pairing.held || !self.rests() || self.edits.world != Some(app.session.world_rev())
                || reqs.iter().any(|r| matches!(r, Request::Stop | Request::EndGame | Request::Mode { .. }
                    | Request::Play | Request::WalkHere(_) | Request::Launch(_) | Request::RetryCheck { .. } | Request::SetupChanged(_)
                    | Request::TryMix { .. }
                    | Request::Unpair | Request::Simulate | Request::PlayHere | Request::Pause
                    | Request::Pair(_) | Request::PairSocket(_) | Request::StartOwn | Request::StartPackage(_) | Request::StartXbox(_)
                    | Request::StartOwnVariant(_) | Request::StartMission(_) | Request::GameAudio(_) | Request::Edit(_)))
            {
                self.edits.opening_walk = None;
            } else if self.edits.journal_ready && let Some(pos) = self.edits.opening_walk.take() {
                // Repeat the whole preflight, including journal, peer and
                // checksum checks. A nonempty journal still refuses Play.
                reqs.push(Request::WalkHere(Some(pos)));
            }
        }
        // A setup edit and Play can arrive in one frame. Retire the old
        // game before a Play, Walk or Launch request can resume it.
        if reqs.iter().any(|r| matches!(r, Request::SetupChanged(_))) {
            reqs.sort_by_key(|r| !matches!(r, Request::SetupChanged(_)));
        }
        // A stop asked for beside the start it calls off is taken in either order.
        let start_due = reqs.contains(&Request::StartAtRest);
        for r in reqs {
            // The range starts a private package, including when there is
            // no game. Never warm up the document for this request.
            if let Request::Try(op) = &r
                && (self.trying.in_range() || app.pairing.trial_options.place == try_it::Place::Range)
            {
                if matches!(op, try_it::Op::Try { .. }) {
                    app.pairing.play_due = None;
                }
                self.try_request(app, op.clone());
                continue;
            }
            let mut link = self.link_view(app);
            link.start_due |= start_due;
            let Some(r) = self.play_as_xbox(app, r, &link) else { continue };
            // A game on its way for something serves a read of it too.
            if matches!(r, Request::Need(_)) && app.pairing.play_due.is_some() {
                continue;
            }
            // The newest thing asked of the game replaces what waits for it.
            let waits = link.waits(&r);
            if matches!(r, Request::Stop | Request::EndGame | Request::Unpair | Request::Mode { play: false, .. }) {
                self.drop_getting_in();
            }
            if waits || r.replaces_play() {
                app.pairing.drop_play_due("Something else was asked of the game before it was ready");
            }
            if waits {
                self.play_when_ready(app, r, link.start_due);
                continue;
            }
            let Some(r) = self.play_after_reload(app, r) else { continue };
            if let Some(why) = r.refusal(&link) {
                app.pairing.trying.refused(&r, why);
                // Stop gives the World back to the map even with no game of
                // Studio's to stop (docs/apps/studio/game-view.md, "In the viewport").
                if matches!(r, Request::Stop) {
                    Self::back_to_map(app);
                }
                if matches!(r, Request::StartOwn | Request::StartWalkthrough | Request::StartMission(_) | Request::StartOwnForge | Request::StartXbox(_) | Request::Launch(_) | Request::LaunchSimulation { .. } | Request::RetryCheck { .. }) {
                    app.pairing.start_failure = Some(why.to_owned());
                }
                if matches!(r, Request::Launch(_)) {
                    app.pairing.watch_next = false;
                }
                if matches!(r, Request::LaunchSimulation { .. }) {
                    app.sim_launch_finished();
                }
                app.error(why);
                continue;
            }
            let Some(r) = self.play_with_package(app, r).and_then(|r| self.start_with_package(app, r)) else { continue };
            match r {
                Request::Pair(e) => self.request_pair(app, e, pair::Source::Finder),
                Request::PairSocket(e) => self.request_pair(app, e, pair::Source::Named),
                Request::Unpair => self.request_leave(app),
                Request::Apply(action) => {
                    if let Err(why) = self.apply_edits(app, action) {
                        app.error(why);
                    }
                }
                Request::Play | Request::PlayAnswer(..) => {
                    let answer = match r {
                        Request::PlayAnswer(prompt, choice) => Some((prompt, choice)),
                        _ => None,
                    };
                    // F5 and Play go to the surface showing the picture:
                    // popped out, the Game window comes to the front.
                    app.game_window.raise();
                    if let Err(why) = self.playtest(app, answer) {
                        app.error(why);
                    }
                }
                Request::Stop => self.stop_request(app),
                Request::EndGame if self.original.is_some() => self.leave_original(app),
                Request::EndGame => {
                    // Recheck lifecycle rights after queueing: a foreign
                    // connection established meanwhile is not ours to stop.
                    if app.pairing.resolver.current().is_some()
                        && let Err(why) = app.pairing.resolver.may_stop()
                    {
                        app.error(why);
                        continue;
                    }
                    // Includes an owned child that never published a socket.
                    // A deliberate end also cancels automatic warm restarts.
                    self.stop_world(app);
                }
                Request::StartPackage(preview) => {
                    let launch = self.prepare_launch(app, None, Some(&preview));
                    if let Err(why) = launch.and_then(|launch| self.run_preview(app, launch, Some(preview))) {
                        app.error(format!("Package preview: {why}"));
                    }
                }
                Request::StartXbox(map) => {
                    if let Err(why) = self.start_original(app, map) {
                        app.error(format!("Original Xbox: {why}"));
                        app.pairing.start_failure = Some(why);
                    }
                }
                Request::StartAtRest => self.begin_rest_copy(app),
                Request::GameAudio(on) => self.set_game_audio(app, on),
                Request::SetupChanged(document) => self.setup_changed(app, &document),
                Request::TryMix { document, world, setup } => {
                    if app.session.map_name() == Some(document.as_str())
                        && app.session.world_rev() == world
                        && let Err(why) = self.try_sandbox(app, setup)
                    {
                        app.error(format!("Trying the sandbox: {why}"));
                    }
                }
                Request::StartOwn | Request::StartWalkthrough | Request::StartMission(_) | Request::StartOwnVariant(_) => {
                    app.pairing.hold_next = false;
                    let started = match &r {
                        Request::StartWalkthrough => self.start_walkthrough(app),
                        Request::StartMission(mission) => self.start_mission(app, mission.clone()),
                        Request::StartOwnVariant(variant) => self.start_own_variant(app, Some(variant.as_str())),
                        _ => self.start_own(app),
                    };
                    match started {
                        Ok(()) => app.pairing.start_failure = None,
                        Err(why) => {
                            app.error(format!("Live view: {why}"));
                            app.pairing.start_failure = Some(why);
                        }
                    }
                }
                Request::Bots(bots) => self.bots = bots,
                Request::StartOwnForge => match self.start_own_forge(app) {
                    Ok(()) => app.pairing.start_failure = None,
                    Err(why) => {
                        app.error(format!("Game: {why}"));
                        app.pairing.start_failure = Some(why);
                    }
                },
                Request::ForgePropose(op) => self.forge_propose(app, json!({"op": op})),
                Request::ForgeProposeBatch(ops) => self.forge_propose(app, json!({"ops": ops})),
                Request::ForgeTool(tool) => self.forge_tool(app, tool),
                Request::ForgeThings => self.forge_things(app),
                Request::StartStage => {
                    if let Err(why) = self.start_stage(app) {
                        app.error(format!("Stage: {why}"));
                    }
                }
                Request::StartVrScene(scene) => self.start_vr_scene(app, scene),
                Request::PreviewRules { params, hash, carrier } => {
                    if let Err(why) = self.preview_rules(app, params, hash, carrier.as_deref(), now) {
                        app.rules.reload = crate::app::rules_edit::ReloadState::Refused(why.clone());
                        app.error(why);
                    }
                }
                Request::Edit(true) => {
                    if let Err(why) = self.apply_edits(app, Apply::Send) {
                        app.error(why);
                    }
                }
                Request::Edit(false) => {
                    if let Some(copy) = &mut self.reload_copy {
                        copy.resume_edits = false;
                    }
                    self.enter_view();
                    self.edits.own_start = false;
                    self.playtest_consent = false;
                }
                Request::Grip(op) => self.grip_request(app, op),
                Request::Possession(id) => self.possession_request(app, id),
                Request::Try(op) => self.try_request(app, op),
                Request::Vr(op) => self.vr_request(app, op),
                Request::Bench(op) => self.bench_request(app, op),
                Request::VrEditor(op) => self.editor_request(app, op),
                Request::Pause => self.pause_request(app),
                Request::PauseTicks => self.pause(),
                Request::Resume => self.resume_request(app),
                Request::Step(ticks) => self.step_request(app, ticks),
                Request::MovePlayer(request) => {
                    if let Err(why) = self.send_player_move(app, request) {
                        self.game_refusal(app, why);
                    }
                }
                Request::PlayHere => self.teleport_to_camera(app),
                Request::WalkHere(at) => self.walk_here(app, at),
                Request::RetryCheck { world, position, physics } => {
                    if world == app.session.world_rev()
                        && let Err(why) = self.retry_check(app, position, physics)
                    {
                        app.pairing.start_failure = Some(why.clone());
                        app.error(why);
                    }
                }
                Request::PutBack { object, pos, forward, up } => {
                    if let Err(why) = self.put_back(object, pos, [forward, up]) {
                        self.game_refusal(app, why);
                    }
                }
                Request::GetIn(entry) => self.get_in(app, entry, now),
                // The game is there: it stays while it is used.
                Request::Need(_) => self.upkeep.needed(now),
                Request::Simulate => self.simulate_here(app),
                Request::Mode { play, here } => self.mode_request(app, play, here),
                Request::Launch(ref variant) | Request::LaunchSimulation { ref variant, .. } => {
                    app.pairing.hold_next = false;
                    app.pairing.start_failure = None;
                    let watched = std::mem::take(&mut app.pairing.watch_next);
                    app.pairing.view.choose(if watched { camera::Mode::Editor } else { camera::Mode::Player }, None);
                    app.frame.world.asked = crate::app::world::Source::Game;
                    let started = self.prepare_launch(app, variant.as_deref(), None).and_then(|mut launch| {
                        if let Request::LaunchSimulation { bots, speed, .. } = r {
                            launch.bots = Some(bots);
                            launch.sim_speed = speed;
                        }
                        self.run_launch(app, launch)
                    });
                    if let Err(why) = started {
                        app.error(format!("Launch: {why}"));
                        app.pairing.start_failure = Some(why);
                    }
                    if matches!(r, Request::LaunchSimulation { .. }) {
                        app.sim_launch_finished();
                    }
                }
                Request::Film(op) => self.film_request(app, op),
                Request::Seat(params) => self.seat_clankers(&params),
                Request::PlayerMoveRefused(scope, why) => {
                    if scope == self.move_context(app) {
                        self.game_refusal(app, why);
                    }
                }
            }
        }
    }

    fn pid_for(&self, ep: &Endpoint) -> Option<u32> {
        let Endpoint::Unix(path) = ep else {
            return None;
        };
        if Some(ep) == self.child_endpoint.as_ref()
            && let Some(child) = &self.child
        {
            return Some(child.id());
        }
        self.finder
            .games
            .iter()
            .find(|g| &g.path == path)
            .and_then(|g| g.pid)
            .or_else(|| agent_proto::discover::pid_of(path))
    }

    /// Whether the process behind the socket is the one the session began with.
    fn same_process(&self, app: &App) -> bool {
        let now = self.endpoint().and_then(|ep| self.pid_for(ep));
        app.pairing.resolver.same_process(now)
    }

    fn reconnectable(&self) -> bool {
        self.retry.as_ref().is_some_and(|ep| {
            // A new lab session could select a different player or reuse a job id.
            if matches!(ep, Endpoint::Lab { .. }) { return false; }
            (self.pair_source == pair::Source::Named && self.conn != Conn::Connecting)
                || Some(ep) == self.child_endpoint.as_ref()
                || self.finder.games.iter().any(|g| &g.endpoint() == ep)
        })
    }

    fn disconnect(&mut self, app: &mut App) {
        app.pairing.resolver.end();
        self.close_presence();
        app.sandbox_design.hold_in_game = false;
        self.roster.clear();
        self.presence = Default::default();
        self.feedback.clear_moves();
        self.retry = None;
        self.pair_source = pair::Source::Finder;
        self.paired_pid = None;
        self.conn = Conn::Off;
        self.pause_on_return = false;
        self.methods = None;
        self.waiting = Waiting::Idle;
        self.status = None;
        self.status_activation = None;
        self.world_cut.reset();
        self.session = None;
        self.baseline = None;
        self.edits = Edits::default();
        self.reload_copy = None;
        self.controller = false;
        self.paused = false;
        self.enter_view();
        self.pending_spawn = None;
        self.reload.clear();
        app.tags.live_datums = None;
        app.pairing.clear_mirror();
    }

    fn reconnect(&mut self, app: &mut App, now: Instant) {
        if !matches!(self.conn, Conn::Reconnecting { .. }) {
            return;
        }
        if !self.reconnectable() {
            app.info("game link closed; the game is no longer listed");
            self.disconnect(app);
            return;
        }
        let Conn::Reconnecting { backoff, why } = &mut self.conn else { return };
        // A game that answers is waited for however long it is busy; one
        // that answers nothing is given up (`play::link_watch`).
        if link_watch::gives_up(backoff.since, app.pairing.live_link.answered, now) {
            app.pairing.live_link.given_up += 1;
            self.link = None;
            app.error(format!("game link: {why}"));
            app.pairing.resolver.end();
            self.conn = Conn::Lost(why.clone());
            self.enter_view();
            self.cancel_reload();
        } else if self.link.is_none() && backoff.due(now) {
            self.link = self.retry.clone().map(|ep| Link::open(ep, Options::default()));
        }
    }

    /// What the World draws over itself now (`play::recovery`): the start
    /// under way, the link lost or retried, the restart due or the game
    /// that ended.
    #[cfg(test)]
    fn recovery(&self, app: &App) -> recovery::Recovery {
        recovery::state(&self.recovery_inputs(app))
    }

    fn recovery_inputs<'a>(&'a self, app: &'a App) -> recovery::Inputs<'a> {
        let now = Instant::now();
        let link = match &self.conn {
            Conn::Off => recovery::LinkPhase::Off,
            Conn::Connecting => recovery::LinkPhase::Connecting,
            Conn::Connected => recovery::LinkPhase::Connected,
            Conn::Reconnecting { backoff, why } if link_watch::waiting(backoff.since, app.pairing.live_link.answered) => recovery::LinkPhase::Waiting {
                why: why.clone(),
                elapsed: now.saturating_duration_since(backoff.since),
            },
            Conn::Reconnecting { backoff, why } => recovery::LinkPhase::Reconnecting {
                why: why.clone(),
                elapsed: now.saturating_duration_since(backoff.since),
            },
            Conn::Lost(why) => recovery::LinkPhase::Lost(why.clone()),
        };
        let shown = self.picture_shown(app);
        recovery::Inputs {
            level: self.own_game.as_ref().map(|(level, _)| level.as_str()),
            exited: app.pairing.exited.as_ref(),
            restarts: app.pairing.restarts,
            follows_exit: self.exited_on.is_some(),
            restart_in: self.rest_due.map(|due| due.saturating_duration_since(now)),
            start_failure: app.pairing.start_failure.as_deref(),
            link,
            child: self.child.is_some(),
            since_spawn: self.spawned_at.map(|t| now.saturating_duration_since(t)),
            paired: self.is_paired(),
            load: self.game_load().map(|load| load.describe()),
            shown,
            stopped: app.pairing.run.is_stopped(app.session.map_name()),
            retrying: self.retrying.as_ref().map(|(why, at)| (why.as_str(), now.saturating_duration_since(*at))),
            reloading: self.reload_why.as_ref().map(|(what, at)| (what.as_str(), now.saturating_duration_since(*at))),
            unanswered: self.unanswered.as_ref().map(|(method, waited)| (method.as_str(), *waited)),
            building: self.package_build(),
        }
    }

    /// Whether the game has a frame of its level to show.
    pub(crate) fn picture_shown(&self, app: &App) -> bool {
        app.pairing
            .picture
            .as_ref()
            .and_then(|p| p.frame())
            .is_some_and(|f| self.world_cut.shows(f.present))
    }

    /// What `game.status` and `game.list` answer, read each frame.
    fn publish(&self, app: &mut App) {
        let inputs = self.recovery_inputs(app);
        let screen = recovery::state(&inputs);
        let phase = recovery::phase(&inputs, &screen);
        app.pairing.busy = recovery::busy(&inputs);
        app.pairing.recovery = screen;
        app.pairing.package_build = self.package_build();
        app.pairing.phase = phase;
        if phase == recovery::Phase::Live {
            app.pairing.run.live();
        }
        let (state, why) = match &self.conn {
            Conn::Off => ("off", None),
            Conn::Connecting => ("connecting", None),
            Conn::Connected => ("connected", None),
            Conn::Reconnecting { why, .. } => ("reconnecting", Some(why.clone())),
            Conn::Lost(w) => ("lost", Some(w.clone())),
        };
        let link = self.link_view(app);
        let offer = self.offer(app, &link);
        if app.pairing.prompt.is_some() && app.pairing.prompt != offer.prompt {
            app.pairing.prompt = None;
        }
        app.pairing.playtest = Some(offer);
        app.pairing.peer_confirmation = self.peer_confirmation();
        let at = self.status.as_ref().map(|s| &s.at);
        let edits_blocked = self.edits_blocked(app);
        let player_scope = self.player_move_scope(app, edits_blocked.as_deref());
        app.pairing.set_player_scope(player_scope);
        app.pairing.move_context = Some(self.move_context(app));
        let published = json!({
            "state": state,
            "why": why,
            "socket": self.endpoint().map(ToString::to_string),
            "map": self.map(),
            "launched_sandbox": self.own_sandbox.as_ref()
                .filter(|_| self.own_document.as_deref() == app.session.map_name())
                .map(|s| s.id()),
            "phase": at.map(|a| format!("{:?}", a.phase).to_lowercase()),
            "paused": at.map(|a| a.paused || self.sim_paused),
            // The game's own session pause alone (an unmounted game still
            // services calls) and the one shared predicate for what a seek or
            // a mode call may do (`play::mode_switch`).
            "session_paused": at.map(|a| a.paused),
            "stance": self.stance(app).name(),
            "stance_why": match self.stance(app) {
                mode_switch::Stance::Foreign(why) => Some(why),
                _ => None,
            },
            "resumable": self.sim_paused && self.available(app).is_ok(),
            "step": self.rest_step.status(),
            "tick": at.map(|a| a.tick.unwrap_or(a.ticks)),
            "matches": match self.map_match(app) {
                MapMatch::Same => "same",
                MapMatch::Different => "different",
                MapMatch::Unknown => "unknown",
            },
            "open_map": app.loaded_map(),
            "live_edits": self.live_edits,
            "edits_blocked": edits_blocked,
            "edit_refusal": self.edit_refusal(app),
            "edit_peers": self.edits.peers,
            "session": app.pairing.resolver.current().map(|s| {
                let rights = s.rights();
                json!({
                    "instance": s.nonce,
                    "origin": s.origin.name(),
                    "endpoint": s.endpoint.to_string(),
                    "pid": s.pid,
                    "rights": {
                        "stop": rights.stop,
                        "replace_map": rights.replace_map,
                        "edit_at_start": rights.edit_at_start,
                    },
                    "access": if self.live_edits { "edit" } else { "view" },
                    "state": state,
                    "map": self.map(),
                    "tick": at.map(|a| a.tick.unwrap_or(a.ticks)),
                    "placement": app.game_window.placement().name(),
                })
            }),
            "games": self.finder.running().len(),
            "ask": app.pairing.prompt.as_ref().map(|p| p.ask.name()),
            "prompt": app.pairing.prompt.as_ref().map(|p| p.id),
            "playtest_busy": link.playtest_busy,
            "package": self.package_status(app),
            "grip": self.grip.view(),
            "vr": self.vr.view(),
            "vr_bench": self.bench.view(),
            "vr_editor": self.editor.view(),
        });
        app.pairing.published = Some(published);
        if app.pairing.cut != self.world_cut {
            app.pairing.cut.clone_from(&self.world_cut);
        }
        app.pairing.link = Some(link.into());
    }

    fn call(&self, method: &str, params: Value, purpose: Purpose) {
        if let Some(l) = &self.link {
            l.call(method, params, purpose);
        }
    }

    fn on_event(&mut self, app: &mut App, e: Event) {
        let reconnecting = matches!(self.conn, Conn::Reconnecting { .. });
        match &e {
            Event::Slow => self.not_answered(app, method::STATUS),
            Event::Answer { method, result: Err(e), .. } if link::timed_out(e) => self.not_answered(app, method),
            Event::Connected | Event::ObjectSkipped(_) => {}
            Event::Lost(_) | Event::Poll(_) | Event::Answer { .. } => self.slow = None,
        }
        // Anything but a loss is the game answering: a reconnect that
        // hears from it waits for it (`play::link_watch`).
        if !matches!(e, Event::Lost(_) | Event::Slow) {
            if let Conn::Reconnecting { backoff, .. } = &self.conn
                && !link_watch::waiting(backoff.since, app.pairing.live_link.answered)
            {
                app.pairing.live_link.waits += 1;
            }
            app.pairing.live_link.answered = Some(Instant::now());
        }
        match e {
            Event::ObjectSkipped(ticket) => self.objects.skipped(ticket, self.live_edits),
            Event::Slow => {}
            Event::Connected if reconnecting && !self.same_process(app) => {
                // The socket answers, but not from the process this session
                // began with: nothing queued for the old one may reach it.
                app.error("the game at this socket is a different process: the session ended");
                self.disconnect(app);
            }
            Event::Connected => {
                if !reconnecting {
                    self.conn = Conn::Connected;
                    self.announce_own_game(app);
                    app.log_debug(format!(
                        "linked to the engine at {}",
                        self.endpoint().map(ToString::to_string).unwrap_or_default()
                    ));
                }
                self.call(method::METHODS, Value::Null, Purpose::Capabilities);
            }
            Event::Lost(why) => {
                // No toast: the World's recovery screen says it is lost,
                // why, and how long it is retried (`play::recovery`). The
                // link's loss is not the game's death, and the picture of
                // the game before it is not shown after it: the cut
                // starts over with the first level status of the new link.
                self.world_cut.reset();
                self.roster.clear();
                app.pairing.possession.clear();
                self.objects.transport_lost();
                if matches!(self.waiting, Waiting::Spawn(_)) {
                    app.error("game link closed before the player move was acknowledged");
                }
                self.presence.transport_lost();
                self.sandbox_hold.lost();
                app.sandbox_design.hold_in_game = false;
                self.feedback.clear_moves();
                self.retry = self.link.take().map(|l| l.endpoint.clone()).or(self.retry.take());
                self.controller = false;
                self.paused = false;
                self.status = None;
                self.status_activation = None;
                self.session = None;
                if let Some(copy) = &mut self.reload_copy {
                    // Its reply may have been lost after the host queued the reload.
                    // The reopened socket only reads the identity of the loaded copy.
                    copy.check_identity = true;
                } else if self.waiting != Waiting::Launch
                    || (self.pending_spawn.is_none()
                        && !(self.child.is_some() && self.own_game()
                            && app.pairing.play_state == PlayState::Booting))
                {
                    // Once a move is dispatched its outcome is unknown on a drop.
                    self.waiting = Waiting::Idle;
                    self.pending_spawn = None;
                    self.spawn_deadline = None;
                }
                // An owned boot also waits for capabilities/status when the
                // level supplies its spawn. No editor move is pending in that
                // case; an early socket retry must not lose launch completion.
                self.methods = None;
                app.pairing.prompt = None;
                app.pairing.drop_stream();
                app.tags.live_datums = None;
                if self.edits.interrupted_write() {
                    // The last write may have reached the game. Re-read its journal before
                    // offering edits or a restore on this connection again.
                    self.enter_view();
                    self.edits = Edits::default();
                    self.baseline = None;
                    app.pairing.leaving = false;
                    app.pairing.journal.clear();
                    app.info("game link interrupted a write; checking the game journal");
                }
                self.next_push = None;
                self.edits.transport_lost();
                // The loss may be the game's end: its process is asked now,
                // not at the next frame, so an exit shows as one (its status,
                // the log's last lines and its path), never as a game "still
                // running" with a link to reconnect.
                let now = Instant::now();
                if self.reap_child(app, now) || self.look_for_guest_stop(app, now) {
                    return;
                }
                if let Conn::Reconnecting { why: last, backoff } = &mut self.conn {
                    // The new link answered, then broke too: a fresh drop,
                    // retried from now.
                    if link_watch::waiting(backoff.since, app.pairing.live_link.answered) {
                        *backoff = auto::Backoff::new(Instant::now());
                    }
                    *last = why;
                } else if self.reconnectable() {
                    app.pairing.live_link.reconnects += 1;
                    app.log_only(format!("The live view stopped answering: {why}"));
                    self.conn = Conn::Reconnecting {
                        backoff: auto::Backoff::new(Instant::now()),
                        why,
                    };
                } else if self.conn == Conn::Connecting || matches!(self.retry, Some(Endpoint::Lab { .. })) {
                    app.error(format!("game link: {why}"));
                    app.pairing.resolver.end();
                    self.conn = Conn::Lost(why);
                } else {
                    app.info("game link closed; the game is no longer listed");
                    self.disconnect(app);
                }
            }
            Event::Poll(status) => {
                let activation = status["at"]["activation"].as_u64();
                if let Ok(s) = serde_json::from_value::<Status>(status) {
                    if self.status_activation != activation
                        || self.map() != s.at.map.as_deref()
                        || (self.game_load().is_none() && s.load.is_some())
                        || (s.at.phase == Phase::Loading
                            && self.status.as_ref().is_some_and(|last| last.at.phase != Phase::Loading))
                    {
                        self.roster.clear();
                    }
                    if self.status_activation != activation || self.map() != s.at.map.as_deref() || s.load.is_some() {
                        app.pairing.possession.clear();
                    }
                    self.status_activation = activation;
                    let was_waiting = self.world_cut.waiting();
                    self.world_cut.observe(&s.at, self.reload_copy.is_some());
                    // The reloaded level is up: place the editor's eye in it
                    // again (the load released the view), and the World cuts
                    // to it once the placement answers (`world_cut::Cut::reload`).
                    if was_waiting && self.world_cut.wants_eye() {
                        app.pairing.view.forget();
                    }
                    self.paused = s.at.paused;
                    self.controller = s.controller;
                    self.status = Some(s);
                    // The tag index is asked for once the level has loaded.
                    // A held launch can already name its map and return
                    // no load progress before activation finishes. Do not
                    // settle its edit lease on that provisional index.
                    if self.has_method(agent_proto::hot::method::EDIT_MAP)
                        && !self.edits.map_requested
                        && self.game_load().is_none()
                        && !(app.pairing.held && self.edits.own_start
                            && self.reload_copy.is_none() && self.world_cut.waiting())
                    {
                        self.edits.map_requested = true;
                        self.call(
                            agent_proto::hot::method::EDIT_MAP,
                            json!({"known_epoch":self.known_tag_epoch()}),
                            Purpose::Map,
                        );
                    }
                }
            }
            Event::Answer {
                purpose,
                method,
                result,
            } => self.on_answer(app, purpose, &method, result),
        }
        self.revalidate_object_dispatch(app);
        if reconnecting && self.is_paired() {
            app.log_only("The live view is back");
        }
    }

    fn on_answer(
        &mut self,
        app: &mut App,
        purpose: Purpose,
        method: &str,
        result: Result<Value, agent_proto::RpcError>,
    ) {
        match (purpose, result) {
            (Purpose::LiveStatus, result) => {
                let stream_id = app.pairing.mirror.as_ref()
                    .map(|stream| stream.status(false)["stream"].clone());
                app.pairing.counters = result.ok().and_then(|reply| {
                    let id = stream_id?;
                    app.pairing.stream_map = reply["map"].clone();
                    reply["streams"].as_array()?.iter().find(|s| s["stream"] == id).cloned()
                });
            }
            (kind @ (Purpose::Indicator | Purpose::Marks), result) => {
                self.presence_answer(app, kind, result);
            }
            // Asked again: a busy game's methods are not "none".
            (Purpose::Capabilities, Err(e)) if link::timed_out(&e) => {
                self.call(method::METHODS, Value::Null, Purpose::Capabilities);
            }
            (Purpose::Capabilities, result) => self.received_methods(app, result),
            (Purpose::Map, result) => self.edit_map(app, result),
            (Purpose::Journal(epoch), result) => self.edit_journal(app, epoch, result),
            (Purpose::Revert { leave, epoch }, result) => self.reverted(app, leave, epoch, result),
            (Purpose::Take { id, at }, result) => self.take_answer(app, id, at, result),
            (Purpose::Object(ticket), result) => self.object_answer(app, ticket, result),
            (Purpose::Edit(id), result) if self.edits.raw.owns(id) => self.raw_answer(app, result),
            (Purpose::Edit(id), result) if self.edits.collision.owns(id) => {
                self.collision_answer(app, result)
            }
            (Purpose::Edit(id), result) => self.batch_answer(app, id, result),
            (Purpose::Reload(id), result) => self.reload_answer(app, id, result),
            (Purpose::Focus, Ok(_)) => {}
            (Purpose::Spawn(ticket), result) => {
                if self.waiting == Waiting::Spawn(ticket) {
                    self.pending_spawn = None;
                    self.spawn_deadline = None;
                    match result {
                        Ok(_) => self.finish_playtest(app),
                        Err(e) => {
                            self.waiting = Waiting::Idle;
                            self.feedback.problem(app, format!("could not move the player: {e}"));
                        }
                    }
                }
            }
            (Purpose::Teleport(ticket), result) => self.move_answer(app, ticket, result),
            (Purpose::Control(what @ (step::SENT | step::READ | step::DROP)), result) => {
                self.step_answer(app, what, result);
            }
            (Purpose::Control(what), Ok(reply)) => {
                match what {
                    "pause" => self.paused = true,
                    "resume" => self.paused = false,
                    "claim" => self.controller = true,
                    "release" => self.controller = false,
                    // Once a frame while the viewport moves: not a line each.
                    "camera" => {
                        self.camera_refused = None;
                        // The view is placed: its moves go on the camera's own
                        // connection from now on (`play::camera_link`).
                        if method == agent_proto_render::method::RENDER_VIEW && reply.get("reset").is_none() {
                            app.pairing.live_camera.placed.store(true, std::sync::atomic::Ordering::Relaxed);
                            self.world_cut.eye_placed();
                        }
                        return;
                    }
                    _ if quiet_control(what) => return,
                    _ => {}
                }
                app.info(format!("game: {what}"));
            }
            (Purpose::Figure(serial), result) => self.figure_answer(app, serial, result),
            (Purpose::Moment(launch), result) => self.moment_answer(app, launch, result),
            (Purpose::Rules, result) => self.rules_answer(app, result),
            (Purpose::ScriptStops, result) => {
                let read = |v| serde_json::from_value(v).map_err(|e| format!("the game's answer did not read: {e}"));
                app.scripts.debug.stops_answered(result.map_err(|e| e.message).and_then(read));
            }
            (Purpose::ScriptStep, Err(e)) => app.error(format!("The script was not stepped: {}", e.message)),
            (Purpose::ScriptStep, Ok(_)) => {}
            (Purpose::ScriptSwap, result) => {
                app.scripts.swap.answered(result);
                app.script_stops_again();
                if let Some(line) = app.scripts.swap.line() {
                    match app.scripts.swap.went {
                        crate::app::script_swap::Went::Refused(_) => app.error(line),
                        _ => app.info(line),
                    }
                }
            }
            (Purpose::RulesState, result) => app.rules.said.heard(result.map_err(|e| e.message).and_then(|v| {
                serde_json::from_value(v).map_err(|e| format!("the game's answer did not read: {e}"))
            })),
            (Purpose::RulesWatch, result) => app.rules.match_watch.heard(result.map_err(|e| e.message).and_then(|v| {
                serde_json::from_value(v).map_err(|e| format!("the game's answer did not read: {e}"))
            })),
            (Purpose::LightingReload, result) => self.lighting_reload_answer(app, result),
            (Purpose::WaterReload, result) => self.water_reload_answer(app, result),
            (Purpose::WaterState, result) => self.water_state_answer(app, result),
            (Purpose::Terrain(asked), result) => self.terrain_answer(app, asked, result),
            (Purpose::RenderBsp(to), result) => self.rendered_bsp_answer(app, to, result),
            (Purpose::WaterPick(world, serial, limit), result) => self.water_pick_answer(app, world, serial, limit, result),
            (Purpose::ShaderOverride(program), result) => {
                let result = result.map_err(|e| e.message);
                let line = match &result {
                    Ok(_) => None,
                    Err(why) => Some(format!("shader override: {why}")),
                };
                app.shader_overrides.answered(program, result);
                if let Some(line) = line {
                    app.error(line);
                }
            }
            (Purpose::Subject(ticket), result) => self.subject_answer(app, ticket, result),
            (Purpose::Grip(id), result) => self.grip_answer(app, id, result),
            (Purpose::Possession(id), result) => self.possession_answer(app, id, result),
            (Purpose::Seat, result) => self.seat_answer(app, result),
            (Purpose::Roster(ticket), result) => self.roster_answer(ticket, result),
            (Purpose::Try(ticket), result) => self.try_answer(app, ticket, result),
            (Purpose::Vr(what), result) => self.vr_answer(app, what, result),
            (Purpose::Bench(what), result) => self.bench_answer(app, what, result),
            (Purpose::VrEditor, result) => self.editor_answer(app, method, result),
            (Purpose::VrDesk(what), result) => self.vr_desk_answer(app, what, result),
            (Purpose::RenderPasses, result) => self.render_passes_answer(app, method, result),
            (Purpose::Engine, result) => self.engine_answer(app, method, result),
            (Purpose::Inspect, result) => self.inspect_answer(app, method, result),
            (Purpose::MenuOpen, result) => self.menu_open_answer(app, method, result),
            (Purpose::LightTools, result) => self.light_tools_answer(app, method, result),
            (Purpose::WorldPick(serial), result) => self.world_pick_answer(app, serial, result),
            (Purpose::PhysicsLab(id), result) => self.physics_lab_answer(app, id, method, result),
            (Purpose::Profiler(jump), result) => self.profiler_answer(app, &jump, result),
            (Purpose::Forge, result) => self.forge_propose_answer(app, result),
            (Purpose::ForgeThings, result) => self.forge_things_answer(app, result),
            (Purpose::ForgeTool, result) => self.forge_tool_answer(app, method, result),
            (Purpose::ForgeCapacity, result) => self.forge_capacity_answer(app, result),
            (Purpose::SandboxHudHold(released), result) => self.sandbox_hold_answer(app, released, result),
            (Purpose::Film(what), result) => self.film_answer(app, what, result),
            (Purpose::Other, _) if method == agent_proto::editor::method::MARKS => {}
            (Purpose::Other, Ok(v)) if method == agent_proto::method::MAPS_RESCAN => {
                app.info(custom_maps_line(&v));
            }
            (Purpose::Control("controller"), Err(e)) => {
                // Asked again within the second. A game that does not let go
                // of it keeps it, or both would go by the same stick.
                if !Self::quiet_refusal(&e) {
                    app.pairing.hands.refused();
                    self.feedback.problem(app, format!("The game keeps the controller: {e}"));
                }
            }
            (Purpose::Control("camera"), Err(e)) => {
                // Sent again once the game can place it (`drive_camera`).
                app.pairing.view.forget();
                // One line for a streak of refusals, not one a RETRY.
                let first = self.camera_refused.replace(Instant::now()).is_none();
                if first && !Self::quiet_refusal(&e) {
                    self.feedback.problem(app, format!("{method}: {e}"));
                }
            }
            (_, Err(e)) if Self::quiet_refusal(&e) => {}
            (_, Err(e)) => self.feedback.problem(app, format!("{method}: {e}")),
            (Purpose::Other, Ok(v)) => app.info(format!("{method}: {v}")),
        }
    }

    /// A refusal that only says the game is loading its level: the call
    /// is made again once it has, so it is not a problem to show. A load
    /// refusal (`code::LOADING`), or the link's timeout: the game is busy, not
    /// gone, and the World says so ([`Self::not_answered`]).
    fn quiet_refusal(e: &agent_proto::RpcError) -> bool {
        e.code == agent_proto::code::LOADING || link::timed_out(e)
    }

    /// The request the game has not answered at `now` and for how long. A
    /// call that timed out began the wait, and the next one goes on with it.
    fn unanswered_at(&self, now: Instant) -> Option<(String, Duration)> {
        let held = self.link.as_ref().and_then(Link::unanswered);
        let Some((method, since)) = &self.slow else { return held };
        let method = held.map_or_else(|| method.clone(), |(method, _)| method);
        Some((method, now.saturating_duration_since(*since)))
    }

    /// The game left `method` unanswered for the link's call timeout. It is
    /// busy: the World's calm line says so (`recovery::busy`) until it answers
    /// anything, and the log one line for the whole wait. What Studio drives
    /// each frame (the camera, the status) is asked again by itself.
    fn not_answered(&mut self, app: &mut App, method: &str) {
        if self.slow.is_none() {
            let since = Instant::now().checked_sub(link::CALL_TIMEOUT).unwrap_or_else(Instant::now);
            self.slow = Some((method.to_owned(), since));
            app.log_debug(format!("the live view's engine is busy: it has not answered {method}"));
        }
    }

    /// Puts the script in Studio's own game, started with it when none runs.
    fn preview_rules(
        &mut self,
        app: &mut App,
        params: Value,
        hash: String,
        carrier: Option<&str>,
        now: Instant,
    ) -> Result<(), String> {
        if self.child_endpoint.is_none() {
            let carrier = carrier.ok_or("ick's game stopped before the preview. Try In game again.")?;
            let mut launch = self.prepare_launch(app, Some(carrier), None)?;
            // A script has something to do in a match with players in it.
            launch.bots.get_or_insert(SCRIPT_BOTS);
            self.run_launch(app, launch)?;
        }
        let endpoint = self.child_endpoint.clone().ok_or("ick's game has no socket")?;
        self.script_preview = Some(ScriptPreview {
            endpoint,
            params,
            deadline: now + LAUNCH_WAIT,
        });
        app.rules.reload = crate::app::rules_edit::ReloadState::Sending(hash);
        Ok(())
    }

    /// Wait for the own game's gameplay boundary and capabilities. Keep
    /// this separate from the general reload outbox, which follows the
    /// paired game even when Studio is attached to someone else's game.
    fn send_script_preview(&mut self, app: &mut App, now: Instant) {
        let Some(preview) = &self.script_preview else { return };
        let failure = if self.child_endpoint.as_ref() != Some(&preview.endpoint)
            || self.endpoint() != Some(&preview.endpoint)
        {
            Some("ick's game stopped or the pairing changed")
        } else if matches!(self.conn, Conn::Lost(_)) {
            Some("the link to ick's game closed before the script reload")
        } else if now >= preview.deadline {
            Some("ick's game did not become ready for a script reload")
        } else if !self.is_paired() || self.methods.is_none() {
            return;
        } else if !self.has_method(agent_proto::rules::method::RELOAD) {
            Some("ick's game has no rules.reload")
        } else if let Some(status) = &self.status
            && status.at.phase == Phase::Gameplay
        {
            (status.at.mode.as_deref() != Some("multiplayer"))
                .then_some("a script preview needs a multiplayer level")
        } else {
            return;
        };
        let Some(preview) = self.script_preview.take() else { return };
        if let Some(why) = failure {
            app.rules.reload = crate::app::rules_edit::ReloadState::Refused(why.into());
            app.error(why);
        } else {
            self.call(agent_proto::rules::method::RELOAD, preview.params, Purpose::Rules);
        }
    }

    /// Studio wrote a map package: the paired game reads `<data>/maps`
    /// again (`maps.rescan`), so the map is in its Custom Maps at once
    /// (docs/extensions/game/map-select.md, "Custom Maps"). Without a
    /// game, or one without the method, the game's own watcher or its next
    /// boot reads it.
    fn send_maps_rescan(&mut self, app: &mut App) {
        if !app.game_maps_stale || (self.is_paired() && self.methods.is_none()) {
            // Paired, the method list not in yet: ask once it is.
            return;
        }
        app.game_maps_stale = false;
        if self.is_paired() && self.has_method(agent_proto::method::MAPS_RESCAN) {
            self.call(agent_proto::method::MAPS_RESCAN, Value::Null, Purpose::Other);
        }
    }

    /// Asks the paired game what it says of its script, while the game type
    /// screen reads it (`app.rules.said`).
    fn ask_rules_state(&mut self, app: &mut App, now: Instant) {
        if !self.is_paired() {
            app.rules.game_gone();
        } else if self.has_method(agent_proto::rules::method::STATE) && app.rules.said.take_due(now) {
            self.call(agent_proto::rules::method::STATE, Value::Null, Purpose::RulesState);
        }
        if self.is_paired() && self.has_method(agent_proto::rules::method::WATCH)
            && let Some(params) = app.rules.match_watch.take_due(&app.rules.text, now)
        {
            self.call(agent_proto::rules::method::WATCH, serde_json::to_value(params).expect("plain values"), Purpose::RulesWatch);
        }
    }

    /// Sends a level script waiting for the running level as `hs.swap`, or
    /// says why it can't go.
    fn send_script_swap(&mut self, app: &mut App, now: Instant) {
        use crate::app::script_swap::Went;
        if self.is_paired() {
            app.scripts_go_live(now);
        } else {
            app.scripts.swap.level_loads();
        }
        let Some(params) = app.scripts.swap.outbox.take() else { return };
        if !self.is_paired() {
            app.scripts.swap.went = Went::Refused("no game is on the line".to_owned());
        } else if !self.has_method(agent_proto::hs::SWAP) {
            app.scripts.swap.went = Went::Refused("the running game cannot take a script by itself (a build before that)".to_owned());
        } else {
            let params = serde_json::to_value(params).expect("plain values");
            self.call(agent_proto::hs::SWAP, params, Purpose::ScriptSwap);
        }
    }

    /// Sends the scripts' stops and steps as `hs.stops` and `hs.step`.
    fn send_script_debug(&mut self, app: &mut App) {
        use agent_proto::hs::{STEP, STOPS};
        use crate::app::script_debug::Ask;
        if !self.is_paired() {
            app.scripts.debug.level_loads();
            return;
        }
        app.script_stops_go();
        while let Some(ask) = app.scripts.debug.outbox.pop_front() {
            let (method, params, purpose) = match ask {
                Ask::Stops(p) => (STOPS, serde_json::to_value(p), Purpose::ScriptStops),
                Ask::Step(p) => (STEP, serde_json::to_value(p), Purpose::ScriptStep),
            };
            if self.has_method(method) {
                self.call(method, params.expect("plain values"), purpose);
            } else {
                app.scripts.debug.stops_answered(Err("The running game is a build from before stops".to_owned()));
            }
        }
    }

    /// Sends the script editor's queued reload (`app.rules.outbox`) as
    /// `rules.reload`, or says why it can't go.
    fn send_rules_reload(&mut self, app: &mut App) {
        let Some(params) = app.rules.outbox.take() else {
            return;
        };
        use crate::app::rules_edit::ReloadState;
        let why = if !self.is_paired() {
            Some("pair with a running game first".to_string())
        } else if !self.has_method(agent_proto::rules::method::RELOAD) {
            Some(
                "the paired game has no rules.reload (a build without the rules feature, or H2_FEATURES leaves it out)"
                    .to_string(),
            )
        } else {
            None
        };
        match why {
            Some(why) => app.rules.reload = ReloadState::Refused(why),
            None => self.call(agent_proto::rules::method::RELOAD, params, Purpose::Rules),
        }
    }

    /// Sends the Shader tab's queued override changes: the file is written
    /// (or removed) here, then the game reads the directory again
    /// (`render.reload {dir}`, docs/platform/hot-render/hot-iteration.md). Nothing is
    /// written when the game cannot be told, so a refused push leaves no file.
    fn send_shader_overrides(&mut self, app: &mut App) {
        if !app.shader_overrides.waiting() {
            return;
        }
        use agent_proto::hot::method::RENDER_RELOAD;
        let why = if !self.is_paired() {
            Some("pair with a running game first".to_string())
        } else if !self.has_method(RENDER_RELOAD) {
            Some(
                "the paired game has no render.reload (a build without the render-overrides feature)"
                    .to_string(),
            )
        } else {
            None
        };
        for out in app.shader_overrides.take_outgoing() {
            let failed = match &why {
                Some(why) => Some(why.clone()),
                None => crate::app::shader_override::perform(&out).err(),
            };
            match failed {
                Some(why) => app.shader_overrides.refused(&out, why),
                None => {
                    app.shader_overrides.sent(&out);
                    self.call(
                        RENDER_RELOAD,
                        serde_json::json!({ "dir": out.dir.display().to_string() }),
                        Purpose::ShaderOverride(out.program),
                    );
                }
            }
        }
    }

    fn rules_answer(&mut self, app: &mut App, result: Result<Value, agent_proto::RpcError>) {
        use crate::app::rules_edit::ReloadState;
        let state = match result {
            Ok(v) => match serde_json::from_value::<agent_proto::rules::ReloadResult>(v) {
                Ok(r) => ReloadState::Done(r),
                Err(e) => ReloadState::Refused(format!("the game's answer did not read: {e}")),
            },
            Err(e) => ReloadState::Refused(e.message),
        };
        if let Some((_, line)) = crate::app::rules_edit::reload_line(&state) {
            if matches!(state, ReloadState::Refused(_)) {
                app.error(line);
            } else {
                app.info(line);
            }
        }
        app.rules.reload = state;
        app.rules.said.stale();
    }

    /// Why edits aren't being sent to the game now, if they aren't.
    pub fn edits_blocked(&self, app: &App) -> Option<String> {
        if !self.is_paired() {
            return Some("not paired".into());
        }
        self.edit_refusal(app)
            .or_else(|| (!self.live_edits).then(|| "View mode".into()))
    }

    fn arm_spawn_wait(&mut self) {
        self.spawn_deadline = self.pending_spawn.map(|_| Instant::now() + SPAWN_WAIT);
    }

    fn abandon_spawn(&mut self, app: &mut App, why: &str) {
        let launching = self.waiting == Waiting::Launch;
        self.pending_spawn = None;
        self.spawn_deadline = None;
        self.waiting = Waiting::Idle;
        app.error(format!("Play: {why}"));
        // The game keeps running: a boot that waited for the spawn is over
        // (Booting -> Playing), so no state is left waiting on a player who
        // is not coming and the next map switch is not blocked.
        if launching {
            app.pairing.play_state = app.pairing.play_state.next(WarmEvent::Ready);
        }
    }

    fn maybe_spawn(&mut self, app: &mut App) {
        let Some(destination) = self.pending_spawn else {
            return;
        };
        if self.waiting == Waiting::Reload || !self.is_paired() {
            return;
        }
        // The wait counts from the level's gameplay: a level still loading
        // (the first load of a map outlasts the wait) is not a player that
        // never came.
        let loaded = self.status.as_ref().is_some_and(|s| s.at.phase == Phase::Gameplay);
        if !loaded {
            self.spawn_deadline = Some(Instant::now() + SPAWN_WAIT);
        }
        // A level that opens with a cutscene is up and running: its scripts
        // can be stopped and changed while it plays. The player moves to the
        // chosen spawn once the cutscene is over.
        if self.waiting == Waiting::Launch
            && !app.pairing.held
            && self.status.as_ref().is_some_and(|s| s.at.phase == Phase::Cinematic)
            && self.map_match(app) == MapMatch::Same
        {
            app.pairing.play_state = app.pairing.play_state.next(WarmEvent::Ready);
        }
        let deadline = *self
            .spawn_deadline
            .get_or_insert_with(|| Instant::now() + SPAWN_WAIT);
        if Instant::now() >= deadline {
            self.abandon_spawn(
                app,
                "timed out waiting for the local player to reach the chosen spawn; the game keeps running",
            );
            return;
        }
        if matches!(self.waiting, Waiting::Spawn(_)) || self.methods.is_none() {
            return;
        }
        let check = if let Destination::Check { world, .. } = destination {
            if world != app.session.world_rev() || !self.own_game() || self.own_document.as_deref() != app.session.map_name() {
                self.abandon_spawn(app, "the play-check retry's game or level changed");
                return;
            }
            true
        } else {
            false
        };
        if let Some(missing) = [
            agent_proto::sim::method::STATE_SET,
            agent_proto::live::SUBSCRIBE,
        ]
        .into_iter()
        .find(|name| !self.has_method(name))
        {
            self.abandon_spawn(app, &format!("moving the local player needs {missing}"));
            return;
        }
        if !check && let Some(missing) = [agent_proto::hot::method::EDIT_MAP, agent_proto::hot::method::EDIT_CHANGES]
            .into_iter().find(|name| !self.has_method(name))
        {
            self.abandon_spawn(app, &format!("moving the local player needs {missing}"));
            return;
        }
        let at_rest = app.pairing.held || self.sim_paused;
        let Some(s) = &self.status else { return };
        // A game at rest or paused in place (the simulation unmounted) ticks
        // no more: the tick gates would wait for a count that never comes.
        // The move needs the local player, which the gates below check.
        let ticked = at_rest || (s.at.map_ticks >= SPAWN_AFTER_TICKS && s.at.ticks >= self.spawn_after_tick);
        if s.at.phase != Phase::Gameplay
            || !ticked
            || self.session.is_none()
            || (!check && (!self.edits.journal_ready || self.edits.epoch.is_none()))
            || self.map_match(app) != MapMatch::Same
        {
            return;
        }
        if app.pairing.shown.as_ref().is_some_and(|sample| {
            if check {
                app.pairing.stream_map["epoch"].as_u64() != Some(sample.epoch)
                    || pair::map_match(app, app.pairing.stream_map["name"].as_str()) != MapMatch::Same
            } else {
                !app.pairing.matches_sample(app, sample)
            }
        }) {
            return;
        }
        let refused = if check {
            self.session.and_then(|session| session.writes().err()).map(str::to_owned)
        } else {
            self.map_refusal(app).or_else(|| self.session_refusal(app))
        };
        if let Some(why) = refused {
            self.abandon_spawn(app, &why);
            return;
        }
        let Some((player, _)) = app.pairing.player().filter(|(p, _)| p.local_user.is_some()) else {
            return;
        };
        let mut params = match destination {
            Destination::Position(pos) => json!({"pos": pos}),
            Destination::Place(place) => place.json(),
            Destination::Check { position, .. } => json!({"pos": position, "exact": true}),
        };
        params["player"] = json!(format!("player.{}", player.index));
        self.waiting = Waiting::Spawn(deadline);
        self.call(agent_proto::sim::method::STATE_SET, params, Purpose::Spawn(deadline));
    }

    /// Move the editor camera to the player, looking the way they face.
    pub fn go_to_player(&self, app: &mut App) {
        if let Some(sample) = &app.pairing.shown
            && !app.pairing.matches_sample(app, sample)
        {
            app.error("open the streamed map to position its editor camera");
            return;
        }
        let Some((player, object)) = app.pairing.player() else {
            app.error("no player in the game to go to");
            return;
        };
        let pos = if object.parent.is_some() {
            let Some(pos) = app.pairing.shown.as_ref().and_then(|s| {
                crate::viewport::mirror::WorldPoses::new(s).position(object.id)
            }) else {
                app.error("the player's parent transform is unavailable");
                return;
            };
            pos
        } else {
            object.position
        };
        let (index, fwd) = (player.index, player.aim);
        let cam = app.session.camera_mut();
        cam.target = [pos[0], pos[1], pos[2] + 0.6];
        if fwd[0] != 0.0 || fwd[1] != 0.0 {
            // Camera::forward is (-cos yaw cos pitch, -sin yaw cos pitch, -sin pitch).
            cam.yaw = (-fwd[1]).atan2(-fwd[0]);
        }
        cam.pitch = 0.3;
        cam.distance = 3.0;
        app.info(format!(
            "camera at player.{index} ({:.1}, {:.1}, {:.1})",
            pos[0], pos[1], pos[2]
        ));
    }

    /// Move the player to `pos` (`sim.state.set`; refused by the game in a
    /// co-op or client session, and here first).
    pub fn teleport(&mut self, app: &mut App, pos: Vec3) {
        self.player_here(app, pos, false);
    }

    /// **Walk here**: the game at rest mounts its simulation in place and
    /// the Spartan stands at `at` (else at the camera's own position),
    /// facing the camera's heading; the World shows his view. Stop
    /// unmounts it and the editor camera flies out of his head where he
    /// stands (`play::fly_out`).
    pub fn walk_here(&mut self, app: &mut App, at: Option<Vec3>) {
        if self.sandbox_changed(app) {
            let restarted = (|| {
                let variant = Self::start_variant(app)?;
                let then = with_package::Then::Ask(Request::WalkHere(at));
                if !self.package_first(app, variant.as_deref(), &mut None, then)? {
                    app.pairing.hold_next = false;
                    self.launch_copy(app)?;
                    if !self.sandbox_preview {
                        self.pending_spawn = Some(with_package::walk_place(app, at));
                    }
                }
                Ok::<(), String>(())
            })();
            if let Err(why) = restarted {
                app.error(why);
            }
            return;
        }
        if self.own_game() && self.sandbox_preview {
            if let Err(why) = self.play_store(app) {
                app.error(why);
            }
            return;
        }
        let pos = at.unwrap_or_else(|| app.session.camera().eye());
        if app.pairing.held && self.rests() && self.edits.own_start
            && self.edits.journal_requested && !self.edits.journal_ready
            && self.map_refusal(app).is_none() && self.waiting == Waiting::Idle
        {
            self.edits.opening_walk = Some(pos);
            return;
        }
        // The first local unit can be created by a simulation tick. A
        // preview held at tick zero cannot supply that unit until Play.
        // Use the same guarded spawn handoff as a fresh launch, preserving
        // the requested camera pose until the local player actually exists.
        if app.pairing.held && self.rests() && !self.paused
            && self.status.as_ref().is_some_and(|s| s.at.phase == Phase::Gameplay && s.at.map_ticks == 0)
            && app.pairing.player().is_none()
            && self.map_match(app) == MapMatch::Same
            && self.player_move_scope(app, self.edits_blocked(app).as_deref()).is_ok()
            && self.has_method(agent_proto::live::SUBSCRIBE)
            && pos.iter().all(|v| v.is_finite())
            && let Some((yaw, pitch)) = agent_proto::sim::yaw_pitch(app.session.camera().forward().map(f64::from))
        {
            self.mount(app, true);
            app.pairing.play_state = app.pairing.play_state.next(WarmEvent::Resumed);
            app.pairing.view.choose(camera::Mode::Player, None);
            app.frame.world.asked = crate::app::world::Source::Game;
            self.pending_spawn = Some(Destination::Place(playtest::Place {
                pos, yaw, pitch: pitch.clamp(-89.0, 89.0),
            }));
            self.spawn_after_tick = 0;
            self.waiting = Waiting::Launch;
            self.arm_spawn_wait();
            self.apply_superbounce(app.pairing.superbounce);
            return;
        }
        // The whole walk is checked first (the pairing, the session's writes,
        // the map, the local unit, a resumable session): a refusal changes
        // neither the camera nor the mount and emits nothing.
        let request = match self.preflight_move(app, pos, true) {
            Ok(_) if self.paused && self.controls().resume.is_some() => {
                Err(self.controls().resume.unwrap_or("the game cannot resume").to_owned())
            }
            other => other,
        };
        let request = match request {
            Ok(request) => request,
            Err(why) => {
                self.game_refusal(app, why);
                return;
            }
        };
        // A game at rest, frozen by Pause or paused by its session runs again
        // under the new Spartan.
        let held = std::mem::take(&mut app.pairing.held);
        if held || std::mem::take(&mut self.sim_paused) || self.paused {
            app.pairing.figure = None;
            self.resume();
        }
        // Stop kept the game warm: the walk is the same transition to
        // Playing as any other start, so Pause and the bar follow.
        if app.pairing.play_state == PlayState::Warm {
            app.pairing.play_state = app.pairing.play_state.next(WarmEvent::Resumed);
        }
        app.pairing.view.choose(camera::Mode::Player, None);
        app.frame.world.asked = crate::app::world::Source::Game;
        if let Err(why) = self.send_player_move(app, request) {
            self.game_refusal(app, why);
        }
        self.apply_superbounce(app.pairing.superbounce);
    }

    /// A live object back where the level has it, turned as it is there. The
    /// answer is "game: put back", or why the game did not.
    fn put_back(&mut self, (key, kind): (u32, u8), pos: Vec3, [forward, up]: [Vec3; 2]) -> Result<(), String> {
        self.require_method(agent_proto::sim::method::OBJECT_SET)?;
        let kind = objects::wire_kind(kind).ok_or("The game does not say what kind of thing it is")?;
        let id = agent_proto::ObjectId { kind, key };
        let params = json!({"id": id.to_string(), "pos": pos, "forward": forward, "up": up});
        self.ensure_claim();
        self.call(agent_proto::sim::method::OBJECT_SET, params, Purpose::Control("put back"));
        Ok(())
    }

    /// Move the player to the ground under the camera's focus.
    pub fn teleport_to_camera(&mut self, app: &mut App) {
        let p = ground(app, app.session.camera().target);
        self.teleport(app, p);
    }

    pub fn pause(&mut self) {
        if self.controls().pause.is_some() {
            return;
        }
        self.ensure_claim();
        self.call(
            method::PAUSE,
            json!({"max_ms": PAUSE_MAX_MS}),
            Purpose::Control("pause"),
        );
    }
    pub fn resume(&mut self) {
        // A game at rest runs once its simulation is mounted again.
        if self.has_method(SIM_MOUNT) && self.own_game() {
            self.end_step("the game resumed before the step ended", true);
            self.overtake_figure_read();
            self.call(SIM_MOUNT, json!({"mounted": true}), Purpose::Control("mount"));
        }
        if self.controls().resume.is_some() {
            return;
        }
        self.ensure_claim();
        self.call(method::RESUME, Value::Null, Purpose::Control("resume"));
        self.release_control();
    }

    fn release_control(&mut self) {
        if !self.controller || !self.has_method(method::RELEASE) {
            return;
        }
        // Give control back so other clients (and agents) may act.
        self.call(method::RELEASE, Value::Null, Purpose::Control("release"));
        self.controller = false;
    }
    pub fn step(&mut self, ticks: u64) {
        if self.controls().step.is_some() {
            return;
        }
        self.ensure_claim();
        self.call(
            method::STEP,
            json!({"ticks": ticks}),
            Purpose::Control("step"),
        );
    }
    fn ensure_claim(&mut self) {
        if !self.controller {
            self.call(method::CLAIM, Value::Null, Purpose::Control("claim"));
            self.controller = true;
        }
    }
}

/// Whether the running game takes what is added to `kind`, taken from it and
/// moved in it, without loading the level again.
pub(crate) fn placed_live(kind: BlockKind) -> bool {
    placed::live(kind).is_some()
}

/// The one quiet line while Studio's engine prepares the live view of
/// `level`: the World's pill, the bar's link and the Game panel say the
/// same (docs/apps/studio/design-standards.md, "Editor words").
/// The Spartan's eye in the displayed sample: the game's first view of the
/// first player (`render.view`'s conventions, the lens in the game's
/// measure), else the player's unit at eye height along its aim.
pub(crate) fn spartan_eye(app: &App) -> Option<camera::Pose> {
    let shown = app.pairing.shown.as_ref()?;
    let view = shown.cameras.iter().find(|v| v.key >> 16 == 0 && (v.key >> 8) & 0xff == 0);
    let pose = match view {
        Some(v) => {
            let f = geometry::normalize(v.forward);
            camera::Pose { eye: v.position, yaw: f[1].atan2(f[0]), pitch: f[2].clamp(-1.0, 1.0).asin(), fov: crate::camera::lens_of(v.fov) }
        }
        None => {
            let (player, object) = app.pairing.player()?;
            let a = player.aim;
            let eye = [object.position[0], object.position[1], object.position[2] + 0.62];
            camera::Pose { eye, yaw: a[1].atan2(a[0]), pitch: a[2].clamp(-1.0, 1.0).asin(), fov: app.camera_fov() }
        }
    };
    (pose.eye.iter().all(|v| v.is_finite()) && pose.yaw.is_finite() && pose.pitch.is_finite() && pose.fov.is_finite()).then_some(pose)
}

/// The controls sent once a frame or once an input event (the overlays,
/// the captured pad at up to 30 Hz, the pane's size, the live engine
/// settings, the environment and shading sliders that send on each drag step): their answers make no console line, or the console fills
/// with one every few milliseconds. Capture and release say so once
/// (`play::input`).
pub(crate) fn quiet_control(what: &str) -> bool {
    matches!(what, "overlays" | "input" | "controller" | "size" | "live" | "fill" | "environment" | "shading")
}

/// The World's one quiet line until the game's first frame of the level.
pub fn preparing(level: &str) -> String {
    format!("Preparing the live view of {level}\u{2026}")
}

/// The console line for the game's `maps.rescan` answer: its Custom Maps
/// by name.
pub(crate) fn custom_maps_line(answer: &Value) -> String {
    let names: Vec<&str> = answer["categories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["category"] == "custom")
        .flat_map(|c| c["maps"].as_array().into_iter().flatten())
        .filter_map(|m| m["name"].as_str())
        .collect();
    match names.as_slice() {
        [] => "the game's map list: no Custom Maps".to_owned(),
        _ => format!("the game's Custom Maps: {}", names.join(", ")),
    }
}

/// The ground under `p` (the structure's nearest surface below a point a
/// little above it), lifted by [`LIFT`]; `p` itself when there is none.
pub fn ground(app: &App, p: Vec3) -> Vec3 {
    let ray = Ray {
        origin: [p[0], p[1], p[2] + 1.0],
        dir: [0.0, 0.0, -1.0],
    };
    let at = geometry::surface(app.session.world().0, &ray).unwrap_or(p);
    [at[0], at[1], at[2] + LIFT]
}

/// The structure's surface under a ray, lifted off it, for "teleport to
/// the cursor" (`presence::camera`).
pub(crate) fn surface_under_ray(app: &App, ray: &Ray) -> Option<Vec3> {
    // A hidden structure is not a surface the cursor can land on.
    let at = app.session.surface_hit_visible(ray, &app.layers)?;
    Some([at[0], at[1], at[2] + LIFT])
}
