//! The lab protocol: one JSON object per line each way (docs/apps/cli/lab.md).
//!
//! A request is `{"cmd": "...", ...}`; the answer is `{"ok": true, ...}` or
//! `{"ok": false, "error": "..."}`. Everything a request names is checked
//! here before the host acts on it: the environment comes from allowlists,
//! `h2 play` flags from a list of known ones, and every name that becomes a
//! path (run ids, recordings, PGO profiles) is one plain component.
//! Branch sync and service updates act on the configured checkout. Pair
//! only with drivers trusted to build and run code as the host user.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

/// Protocol version, in `status`.
pub const VERSION: u32 = 1;

/// Run-time environment a request may set. Paths the game writes (frame
/// stats CSV, input recording, profile and agent output directories) are
/// the host's to choose.
pub const RUN_ENV: &[&str] = &[
    "H2_FRAME_STATS",
    "H2_FRAME_STATS_FROM",
    "H2_BOOT_STOP_AT_PRESENT",
    "H2_PERF_FROM",
    "H2_PROFILE_HZ",
    "H2_HOST_PERF",
    "H2_MEM_SAMPLE",
    "H2_PIPELINE_CACHE",
    "H2_PREWARM_PROGRAMS",
    "H2_AUDIO_STATS",
    "H2_FPS",
    "H2_RENDER_SCALE",
    "H2_RESOLUTION",
    "H2_HUD_POSITION",
    "H2_LOD_DISTANCE",
    "H2_WATERMARK",
    "H2_MAPPACK",
    "H2_HALO1",
    "H2_FEATURES",
    "H2_LOCKSTEP_TICKS",
    "H2_ICONS",
    // Skippable cutscenes skipped as a press of A skips them
    // (game.skip_cutscenes), for gameplay checks past a level's intro.
    "H2_SKIP_CUTSCENES",
    // The launch's lighting rebuild in a lab run (`on`; lab jobs never
    // rebuild without it), to time and check it on the playing Mac.
    "H2_LIGHTING_BACKGROUND_REBUILD",
    // Sim jobs: the warm Z: template and the bots' think mode, for A/B arms.
    "H2_SIM_CACHE_TEMPLATE",
    "H2_BOT_THREADS",
    "H2_BOT_PIPELINE",
    // Nested timing by call target in the report (`timeline::nest`).
    "H2_SIM_NEST",
];

/// The host's own variables a `--own-data` run keeps (the others are
/// dropped like any run): the data root and Live's directory, server,
/// database, web app and cloud-saves switch, which `h2 play` there reads.
pub const OWN_DATA_ENV: &[&str] = &[
    "H2_DATA",
    "H2_LIVE_DIR",
    "H2_LIVE_SERVER",
    "H2_LIVE_DB",
    "H2_LIVE_WEB",
    "H2_CLOUD_SAVES",
];

/// `H2_PIPELINE_CACHE` values a request may pass: `off`, or
/// [`PIPELINE_CACHE_FRESH`]. The cache's path is the host's to choose.
pub const PIPELINE_CACHE_VALUES: &[&str] = &["off", PIPELINE_CACHE_FRESH];

/// `H2_PIPELINE_CACHE=fresh`: the run starts from an empty pipeline cache
/// of its own, in its run directory (A/B against the shared one).
pub const PIPELINE_CACHE_FRESH: &str = "fresh";

/// Build environment: it picks the image, so it is part of the image cache
/// key and is set again on every run of that image (an `h2` whose H2_OPT
/// differs from the image's rebuilds it).
pub const BUILD_ENV: &[&str] = &[
    "H2_OPT",
    "H2_DEBUG",
    "H2_CPU",
    "H2_HOT",
    "H2_OPT_COLD",
    "H2_PASSES",
    "H2_ACCESS_COUNT",
    "H2_PGO",
    "H2_FLAT_RAM",
    "H2_COLD_STATS",
];

/// Cargo features a build may turn on.
pub const FEATURES: &[&str] = &["perf"];

/// `h2 play` flags a run may pass, and whether each takes a value. Flags
/// that name files or directories, or reach the network, are not here.
pub const PLAY_FLAGS: &[(&str, bool)] = &[
    ("--no-audio", false),
    ("--no-gamepads", false),
    ("--no-vsync", false),
    ("--unpaced", false),
    ("--fullscreen", false),
    ("--nearest", false),
    ("--no-watermark", false),
    ("--no-mappack", false),
    ("--no-halo1", false),
    ("--status", false),
    ("--offline", false),
    ("--fps", true),
    ("--aspect", true),
    ("--scaling", true),
    ("--icons", true),
    ("--slices", true),
    ("--transfers", true),
    ("--set", true),
];

pub const DIFFICULTIES: &[&str] = &["easy", "normal", "heroic", "legendary"];

/// What to build: a commit of the host's checkout, its features and build
/// environment. With no `rev` the host runs its own `h2` and image as they
/// are (`--current`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct BuildSpec {
    pub rev: Option<String>,
    /// The branch `rev` was resolved from (`--branch`, or the driving
    /// checkout's current branch). Only shown to the player; absent for
    /// `--rev` and `--current`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub features: Vec<String>,
    pub env: BTreeMap<String, String>,
}

/// A focused Cargo check. A distinct command makes an older host refuse it
/// instead of acknowledging an image build that never checked the packages.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CheckReq {
    pub build: BuildSpec,
    pub packages: Vec<String>,
}

/// A test run through the repository's own runner (`cargo xtask test`) on
/// the host's checkout at a commit (`h2 lab test`). Like [`CheckReq`] it
/// builds no image and takes no features or build variables.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TestReq {
    /// Human-readable job label. Never used as a path.
    pub name: String,
    pub build: BuildSpec,
    /// The packages, each one `-p` (literal names, as for a check).
    pub packages: Vec<String>,
    /// A nextest filter expression (`cargo xtask test -E`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    /// The disc tier too (`cargo xtask test --disc`), with the host's disc.
    #[serde(default)]
    pub disc: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct RunReq {
    /// Human-readable window label. Never used as a path.
    pub name: String,
    pub level: Option<String>,
    pub difficulty: Option<String>,
    /// Stop after this many presents (`H2_BOOT_STOP_AT_PRESENT`).
    pub frames: Option<u64>,
    /// Frame stats report from this present (`H2_FRAME_STATS_FROM`).
    pub stats_from: Option<u64>,
    /// Frame stats on, written to the run's frames.csv. On unless false.
    pub stats: Option<bool>,
    /// Replay this recording's input (`H2_INPUT_REPLAY`).
    pub replay: Option<String>,
    /// Record input into this recording (`H2_INPUT_RECORD`).
    pub record: Option<String>,
    /// Record a film into the host's film library as `<name>.h2film`, and
    /// keep a copy in the run's directory. Absent is never sent, so a
    /// request without a film is the same bytes an older host expects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub film: Option<String>,
    /// Profile into the run's profile/ (`H2_PROFILE`, needs `perf`).
    pub perf: bool,
    pub env: BTreeMap<String, String>,
    /// Extra `h2 play` flags from [`PLAY_FLAGS`].
    pub args: Vec<String>,
    pub build: BuildSpec,
    /// An empty data directory for this run only, removed after it.
    pub fresh_data: bool,
    /// Play on the host Mac's own data root, Live accounts and settings, as
    /// `h2 play` there would (no `--data`, Live's variables kept). Absent
    /// when false, so an older host still reads the request. Refused with
    /// `fresh_data`.
    #[serde(skip_serializing_if = "is_false")]
    pub own_data: bool,
    /// Game child footprint cap in bytes. Absent selects the host default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mem_limit: Option<u64>,
    /// Free text kept in the run's metadata.
    pub note: Option<String>,
    /// Driven through the agent API (`h2 lab agent`) until `stop`: the game
    /// never stops by itself, so `frames` can't be set (docs/apps/cli/lab.md).
    pub serve: bool,
    /// The game type a `--level` run plays (`h2 play --variant`): one of the
    /// stock names `h2 sim` takes. Absent plays the level's default. Absent
    /// when unset, so a request without it is the same bytes an older host
    /// expects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    /// The variant's time limit in seconds, 0 for none and no score to win
    /// either (`h2 play --endless`). A `--serve` run with none given is
    /// endless ([`variant_args`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_limit: Option<u32>,
    /// A benchmark (`h2 lab bench`): its numbers need a quiet machine, so
    /// the player's consent doesn't offer Start alongside. Absent when
    /// false, so an older host still reads the request.
    #[serde(skip_serializing_if = "is_false")]
    pub bench: bool,
    /// A dedicated System Link host instead of a game window: headless
    /// `h2 serve --system-link --host-light` until `stop`, driven through
    /// `h2 lab agent` like a `serve` run (docs/apps/cli/lab.md, "Dedicated
    /// System Link host"). Absent is never sent, so an ordinary run is the
    /// same bytes an older host expects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dedicated: Option<Dedicated>,
    /// A rendered Clankers custom game on the host Mac, the flow of
    /// `h2 bots test` (docs/apps/cli/lab.md, "Bot games"). Absent is never
    /// sent, so an ordinary run is the same bytes an older host expects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bots: Option<Bots>,
}

/// What a `h2 lab run --bots N --map M` job starts with.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Bots {
    /// Clankers Count, 1 to [`MAX_BOTS`].
    pub count: u8,
    /// The map the custom game plays (`h2 bots test --map`).
    pub map: String,
}

/// The most Clankers a bot game seats (`h2 bots test --count`).
pub const MAX_BOTS: u8 = 15;

/// What a dedicated System Link host job starts with
/// (`h2 lab run --dedicated`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Dedicated {
    /// `h2 serve --host-bots`: the host accepts phantoms (`sim.player.add`).
    pub bots: bool,
    /// Open a System Link lobby on this map once the host is at the menu
    /// (`host.lobby.open`). Absent leaves the host at the menu.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map: Option<String>,
    /// The lobby's game variant (default Slayer). Needs `map`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    /// The lobby's player limit, 1 to 16 (default
    /// [`DEDICATED_MAX_PLAYERS`]). Needs `map`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_players: Option<u8>,
    /// XNet base UDP port (default [`LAB_BASE_PORT`]); the host uses base
    /// through base+6, which may not overlap [`player_ports`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_port: Option<u16>,
}

/// The XNet base an unconfigured `h2 play` binds
/// (`live_hle::config::lan_address`): the player's own game on the lab Mac.
pub const PLAYER_BASE_PORT: u16 = 3074;

/// Ports an XNet game binds from its base: title channels +0, +1, +5, +6,
/// QoS +2, co-op +4 (`live_hle::NetworkConfig`).
pub const XNET_PORTS: u16 = 7;

/// The XNet base of every lab game, a dedicated host's and a windowed
/// run's: past the player's own ports ([`player_ports`]), so a job and the
/// player's game on the same Mac never bind the same ones. System Link
/// broadcasts go to the sender's own base, so a joiner on another Mac
/// starts with `H2_XNET_ADDR=<its LAN IPv4>:3174`.
pub const LAB_BASE_PORT: u16 = PLAYER_BASE_PORT + 100;

/// The UDP ports an XNet game with base `base` binds.
pub fn xnet_ports(base: u16) -> std::ops::RangeInclusive<u16> {
    base..=base.saturating_add(XNET_PORTS - 1)
}

/// The ports the player's own game binds, which no lab game may take.
pub fn player_ports() -> std::ops::RangeInclusive<u16> {
    xnet_ports(PLAYER_BASE_PORT)
}

/// Whether a lab game at XNet base `base` would bind one of the player's
/// ports.
pub fn takes_player_ports(base: u16) -> bool {
    let (ours, theirs) = (xnet_ports(base), player_ports());
    ours.start() <= theirs.end() && theirs.start() <= ours.end()
}

/// A dedicated host's lobby limit when `--max-players` is not given.
pub const DEDICATED_MAX_PLAYERS: u8 = 8;

impl Dedicated {
    pub fn base_port(&self) -> u16 {
        self.base_port.unwrap_or(LAB_BASE_PORT)
    }

    /// The `host.lobby.open` parameters, when the job opens a lobby.
    pub fn lobby(&self) -> Option<agent_proto::host_lobby::OpenParams> {
        Some(agent_proto::host_lobby::OpenParams {
            map: self.map.clone()?,
            variant: self.variant.clone(),
            synchronous: false,
            max_players: self.max_players.unwrap_or(DEDICATED_MAX_PLAYERS),
            live: false,
        })
    }
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// One arm of a sim benchmark: a name (a path component, it names the
/// arm's step directories) and the `H2_FEATURES` value its runs get. No
/// `features` leaves the variable as the request's `env` has it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct SimArm {
    pub name: String,
    pub features: Option<String>,
}

/// A sim benchmark job (`h2 lab sim`, docs/apps/cli/lab.md, "Sim
/// benchmarks"): `h2 sim run` or `h2 sim batch` of one uploaded file, once
/// per arm and repeat.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct SimReq {
    /// Human-readable job label. Never used as a path.
    pub name: String,
    /// The entry file's key in `files`: a match file, or a batch file when
    /// `batch`, or a sweep file when `sweep`.
    pub file: String,
    pub batch: bool,
    /// The entry file is a sweep file: `h2 sim sweep` of it, once (one arm,
    /// one repeat). Not with `batch`.
    pub sweep: bool,
    /// The entry file and the tuning files it names, by path relative to
    /// their common directory.
    pub files: BTreeMap<String, String>,
    /// The bots' data for the maps the match or batch names, as hex under
    /// `bots/<file>` (`.bots` and `.vis`, from the driving Mac's data root).
    /// The host puts them in the job's data root. Empty (an older client)
    /// runs on the host's own data.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub data: BTreeMap<String, String>,
    pub arms: Vec<SimArm>,
    /// Runs of each arm, interleaved (`simbench::schedule`).
    pub repeat: u32,
    /// Matches at once in a batch. Absent: one at a time, since these are
    /// benchmarks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parallel: Option<usize>,
    /// Run environment from [`RUN_ENV`], set on every run before the arm's
    /// `H2_FEATURES`.
    pub env: BTreeMap<String, String>,
    pub build: BuildSpec,
    /// Footprint cap on the sim process, in bytes. Absent selects the host
    /// default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mem_limit: Option<u64>,
    pub note: Option<String>,
}

/// One revision of a build-time job (`h2 lab buildtime`): `label` names its
/// files in the run directory, `rev` is a commit or branch of the host's
/// checkout (the host resolves it to a commit when the job is accepted).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct BtArm {
    pub label: String,
    pub rev: String,
}

/// One edit a build-time job times: the line `black_box(<n>u64);` goes in
/// after the first line holding `anchor` in the first of `files` (paths
/// from the checkout's root) that exists at the revision.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct BtCase {
    pub name: String,
    pub files: Vec<String>,
    pub anchor: String,
}

/// A build-time job (`h2 lab buildtime`, docs/apps/cli/lab.md, "Build-time
/// benchmarks"): Rust edit-loop builds of `cli` timed per revision on the
/// host's checkout and target.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct BuildtimeReq {
    /// Human-readable job label. Never used as a path.
    pub name: String,
    /// The Cargo profile every build uses.
    pub profile: String,
    pub arms: Vec<BtArm>,
    pub cases: Vec<BtCase>,
    pub note: Option<String>,
}

/// A lightmap bake job (`h2 lab bake`, docs/apps/cli/lab-bakes.md):
/// `h2 lighting lightmaps` on the host's image into the host Mac's own
/// data root, one BSP at a time, resumable.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct BakeReq {
    /// Human-readable job label. Never used as a path.
    pub name: String,
    /// The maps whose every BSP bakes; empty with `all`.
    pub maps: Vec<String>,
    /// Every map on the disc.
    pub all: bool,
    /// One of [`BAKE_TIERS`]; none bakes at the recipe's tier.
    pub tier: Option<String>,
    /// One of [`BAKE_MEMORY`] (`h2 lighting lightmaps --memory`); none
    /// bakes under the host's `lighting.bake_memory` setting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<String>,
    pub build: BuildSpec,
    /// Footprint cap on the bake process, in bytes. Absent selects the host
    /// default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mem_limit: Option<u64>,
    pub note: Option<String>,
}

/// The tiers a lab bake takes.
pub const BAKE_TIERS: &[&str] = &["preview", "standard", "final"];
/// The memory profiles a lab bake takes.
pub const BAKE_MEMORY: &[&str] = &["low", "balanced", "high"];
/// Most maps one bake names.
pub const BAKE_MAPS_MAX: usize = 128;

/// Most revisions, cases and alternative files of a build-time job.
pub const BT_ARMS_MAX: usize = 8;
pub const BT_CASES_MAX: usize = 16;
pub const BT_FILES_MAX: usize = 8;
/// Most bytes of a case's anchor.
pub const BT_ANCHOR_MAX: usize = 500;

/// Most arms a sim benchmark compares.
pub const SIM_ARMS_MAX: usize = 8;
/// Most repeats of each arm.
pub const SIM_REPEAT_MAX: u32 = 100;
/// Most files, and most bytes of them, one sim request carries.
pub const SIM_FILES_MAX: usize = 64;
pub const SIM_BYTES_MAX: usize = 2 << 20;
/// Most files, and most bytes (before hex) of bot data one sim request
/// carries. Hex-encoded with the files it stays under `REQUEST_MAX`.
pub const SIM_DATA_FILES_MAX: usize = 64;
pub const SIM_DATA_MAX: usize = 60 << 20;

/// A recording's manifest (`recordings/<name>/manifest.json`). A recording
/// is a directory so a machine snapshot can join the input later
/// (`snapshot`, empty until agent API phase 5 exists).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Manifest {
    pub name: String,
    pub level: Option<String>,
    pub difficulty: Option<String>,
    /// Commit of the image it was recorded on, when known.
    pub commit: Option<String>,
    /// The input log, a file in the recording's directory.
    pub input: String,
    /// A snapshot to start the replay from; none can be made yet.
    pub snapshot: Option<String>,
    pub created: u64,
    /// The run that recorded it, when the host did.
    pub run: Option<String>,
}

/// The extension of a film file in the library.
pub const FILM_EXT: &str = "h2film";

/// The library file name for film `name` (`<name>.h2film`).
pub fn film_file(name: &str) -> String {
    format!("{name}.{FILM_EXT}")
}

/// A film name is a plain file stem: [`check_name`]'s rules, and no
/// extension of its own, so the file is exactly `<name>.h2film`.
pub fn check_film_name(s: &str) -> Result<()> {
    check_name("film", s)?;
    ensure!(
        !s.ends_with(&format!(".{FILM_EXT}")),
        "film {s:?} is a name without its .{FILM_EXT} extension"
    );
    Ok(())
}

/// The input log's file name inside a recording.
pub const INPUT_FILE: &str = "input.bin";

pub(super) const CURRENT_JOB: &str = "current";

/// The one state `wait --until` waits for.
pub const WAIT_RUNNING: &str = "running";

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Status,
    Update,
    KacheStatus {},
    KacheUpdate {},
    KacheLimit { gib: u32 },
    Fetch {
        id: String,
    },
    Mem {
        id: String,
    },
    /// The log feed for one job ID or all current jobs, using transfer frames.
    Logs {
        id: String,
        #[serde(default)]
        follow: bool,
    },
    SyncBases {
        branch: String,
        commit: String,
    },
    Sync {
        branch: String,
        commit: String,
        bytes: u64,
    },
    Run(RunReq),
    /// A sim benchmark (`h2 sim` per arm and repeat, on the lab's image).
    Sim(SimReq),
    /// Timed Rust edit-loop builds per revision (`h2 lab buildtime`).
    Buildtime(BuildtimeReq),
    /// Lightmap bakes into the host Mac's own data root (`h2 lab bake`).
    Bake(BakeReq),
    Build(BuildSpec),
    Check(CheckReq),
    /// Rust tests on the host (`h2 lab test`).
    Test(TestReq),
    Wait {
        id: String,
        /// Seconds; none waits until the job ends.
        #[serde(default)]
        timeout: Option<f64>,
        /// `running`: return once the job runs (a run once its game's agent
        /// socket answers), or as soon as it ends. None waits for the end.
        #[serde(default)]
        until: Option<String>,
    },
    Stop {
        id: String,
    },
    /// Free the host's disk (`h2 lab clean`): the floor's prune, or with
    /// `all` everything but a running job's files.
    Clean {
        #[serde(default)]
        all: bool,
    },
    Runs {
        #[serde(default)]
        limit: Option<usize>,
    },
    Recordings,
    /// One `h2 agent` call against run `id`'s game: `args` are what follow
    /// `h2 agent` on a command line (a method and its JSON, or a short
    /// form). The answer carries the call's `exit`, `stdout` and `stderr`.
    Agent {
        id: String,
        args: Vec<String>,
        /// Seconds the call may take (default [`AGENT_TIMEOUT`]).
        #[serde(default)]
        timeout: Option<f64>,
        /// Standard input for the call (an `h2 agent -` script).
        #[serde(default)]
        stdin: Option<String>,
    },
    /// The games the player started on the host (`h2 lab games`): each
    /// listening in the agents directory, not a lab run's.
    Games,
    /// The newest `last` (default [`PLAYER_DATA_LAST`]) sessions the
    /// player's own `h2 play` left on the host (`h2 lab player-data`): a tar
    /// of `<unix>-<pid>/{play.log,summary.json,mem/...}`. No consent, no queue.
    PlayerData {
        #[serde(default)]
        last: Option<usize>,
    },
    /// One `h2 agent` call against the player's own game on the host
    /// (`h2 lab agent player`). Not a job: no consent, no queue. `pid`
    /// picks among several games; `act` allows calls that claim or change
    /// the game ([`player_refusal`]).
    PlayerAgent {
        #[serde(default)]
        pid: Option<u32>,
        #[serde(default)]
        act: bool,
        args: Vec<String>,
        #[serde(default)]
        timeout: Option<f64>,
        #[serde(default)]
        stdin: Option<String>,
    },
    /// `h2 lab studio`: after `ok` this connection is one `h2 agent`
    /// session on one game, a line each way ([`studio_refusal`];
    /// host/studio.rs). `target` is a running run's id or `player`, where
    /// `pid` picks among several games. Not a job.
    Studio {
        target: String,
        #[serde(default)]
        pid: Option<u32>,
        #[serde(default)]
        act: bool,
    },
    /// Store a recording's input (hex) under `recordings/<name>`, or a
    /// PGO profile under `pgo/<name>` with `kind: "pgo"`.
    Put {
        name: String,
        #[serde(default)]
        kind: Option<String>,
        hex: String,
        #[serde(default)]
        level: Option<String>,
        #[serde(default)]
        difficulty: Option<String>,
        #[serde(default)]
        commit: Option<String>,
    },
}

/// Sessions `player-data` fetches by default.
pub const PLAYER_DATA_LAST: usize = 3;

/// Default seconds an `agent` call may take.
pub const AGENT_TIMEOUT: f64 = 300.0;

/// Most seconds an `agent` call may take.
pub const AGENT_TIMEOUT_MAX: f64 = 7200.0;

/// Largest `agent` stdin, in bytes.
pub const AGENT_STDIN_MAX: usize = 1 << 20;

/// Largest upload `put` takes, in bytes.
pub const PUT_MAX: usize = 64 << 20;

/// Largest git bundle a sync accepts, streamed to disk.
pub const BUNDLE_MAX: u64 = 4 << 30;

/// Bounds a control message before it can reach the JSON parser.
pub const REQUEST_MAX: u64 = (2 * PUT_MAX + (1 << 20)) as u64;

pub fn check_commit(commit: &str) -> Result<()> {
    ensure!(
        matches!(commit.len(), 40 | 64) && commit.bytes().all(|b| b.is_ascii_hexdigit()),
        "commit must be a full git object id"
    );
    Ok(())
}

pub fn parse(line: &str) -> Result<Request> {
    let mut r: Request = serde_json::from_str(line)?;
    if let Request::Run(run) = &mut r {
        run.name = job_name(&run.name)?.into();
    }
    if let Request::Sim(sim) = &mut r {
        sim.name = job_name(&sim.name)?.into();
    }
    if let Request::Buildtime(b) = &mut r {
        b.name = job_name(&b.name)?.into();
    }
    if let Request::Bake(b) = &mut r {
        b.name = job_name(&b.name)?.into();
    }
    if let Request::Test(t) = &mut r {
        t.name = job_name(&t.name)?.into();
    }
    validate(&r)?;
    Ok(r)
}

pub fn validate(r: &Request) -> Result<()> {
    match r {
        Request::Status
        | Request::Update
        | Request::KacheStatus {}
        | Request::KacheUpdate {}
        | Request::Recordings
        | Request::Games
        | Request::Runs { .. }
        | Request::Clean { .. } => Ok(()),
        Request::KacheLimit { gib } => {
            ensure!((2..=128).contains(gib), "kache limit must be 2 to 128 GiB");
            Ok(())
        }
        Request::PlayerData { last } => {
            ensure!(
                last.is_none_or(|n| (1..=100).contains(&n)),
                "--last is 1 to 100 sessions"
            );
            Ok(())
        }
        Request::Fetch { id } | Request::Mem { id } => check_job_id(id),
        Request::Logs { id, .. } => check_log_id(id),
        Request::SyncBases { branch, commit } | Request::Sync { branch, commit, .. } => {
            check_rev(branch)?;
            check_commit(commit)?;
            if let Request::Sync { bytes, .. } = r {
                ensure!(
                    *bytes <= BUNDLE_MAX,
                    "git bundle over {} GiB",
                    BUNDLE_MAX >> 30
                );
            }
            Ok(())
        }
        Request::Run(run) => validate_run(run),
        Request::Sim(sim) => validate_sim(sim),
        Request::Buildtime(b) => validate_buildtime(b),
        Request::Bake(b) => validate_bake(b),
        Request::Build(b) => validate_build(b),
        Request::Check(c) => validate_check(c),
        Request::Test(t) => validate_test(t),
        Request::Wait { id, timeout, until } => {
            check_name("id", id)?;
            ensure!(
                until.as_deref().is_none_or(|u| u == WAIT_RUNNING),
                "--until takes only {WAIT_RUNNING}"
            );
            if let Some(t) = timeout {
                ensure!(
                    t.is_finite() && *t >= 0.0,
                    "timeout must be a non-negative number of seconds"
                );
            }
            Ok(())
        }
        Request::Stop { id } => check_name("id", id),
        Request::Agent {
            id,
            args,
            timeout,
            stdin,
        } => {
            check_name("id", id)?;
            check_agent_args(args)?;
            if let Some(t) = timeout {
                ensure!(
                    t.is_finite() && *t > 0.0 && *t <= AGENT_TIMEOUT_MAX,
                    "timeout must be between 0 and {AGENT_TIMEOUT_MAX} seconds"
                );
            }
            ensure!(
                stdin.as_ref().is_none_or(|s| s.len() <= AGENT_STDIN_MAX),
                "stdin over {} KiB",
                AGENT_STDIN_MAX >> 10
            );
            Ok(())
        }
        Request::Studio { target, pid, .. } => {
            if target == STUDIO_PLAYER {
                ensure!(pid.is_none_or(|p| p > 0), "pid must be a process id");
                Ok(())
            } else {
                ensure!(pid.is_none(), "--pid is for the player's game");
                check_job_id(target)
            }
        }
        Request::PlayerAgent {
            pid,
            act,
            args,
            timeout,
            stdin,
        } => {
            ensure!(pid.is_none_or(|p| p > 0), "pid must be a process id");
            check_agent_args(args)?;
            if !act && let Some(why) = player_refusal(args) {
                bail!("{why}");
            }
            if let Some(t) = timeout {
                ensure!(
                    t.is_finite() && *t > 0.0 && *t <= AGENT_TIMEOUT_MAX,
                    "timeout must be between 0 and {AGENT_TIMEOUT_MAX} seconds"
                );
            }
            ensure!(
                stdin.as_ref().is_none_or(|s| s.len() <= AGENT_STDIN_MAX),
                "stdin over {} KiB",
                AGENT_STDIN_MAX >> 10
            );
            Ok(())
        }
        Request::Put {
            name,
            kind,
            hex,
            level,
            difficulty,
            commit,
        } => {
            check_name("name", name)?;
            match kind.as_deref() {
                None | Some("recording") | Some("pgo") => {}
                Some(k) => bail!("unknown put kind {k:?} (recording or pgo)"),
            }
            ensure!(
                hex.len() / 2 <= PUT_MAX,
                "upload over {} MiB",
                PUT_MAX >> 20
            );
            if let Some(l) = level {
                check_run_level(l)?;
            }
            if let Some(d) = difficulty {
                check_difficulty(d)?;
            }
            if let Some(c) = commit {
                ensure!(
                    c.len() <= 64 && c.bytes().all(|b| b.is_ascii_hexdigit()),
                    "commit must be a hex id"
                );
            }
            Ok(())
        }
    }
}

pub(super) fn check_log_id(id: &str) -> Result<()> {
    if id == CURRENT_JOB {
        return Ok(());
    }
    check_job_id(id)
}

/// What follows `h2 agent` in an `agent` request. The host uses the run's
/// socket for calls, including `flight show`, which reads a bare file name
/// through the game's API. `raw-diff` only reads local files.
pub fn check_agent_args(args: &[String]) -> Result<()> {
    ensure!(
        !args.is_empty() && args.len() <= 64,
        "an agent call is a method and at most 63 more words"
    );
    for a in args {
        ensure!(
            a.len() <= 64 << 10 && !a.contains('\0'),
            "an agent argument is over 64 KiB or has a NUL"
        );
        ensure!(
            !matches!(
                a.as_str(),
                "--socket" | "--xbox" | "--timeout" | "-h" | "--help"
            ),
            "{a} is not passed to the host's h2 agent: the run's own socket is used (--timeout is an option of `h2 lab agent`)"
        );
    }
    ensure!(
        args[0] != "raw-diff",
        "`h2 agent {}` reads files on the machine it runs on; the lab doesn't forward it",
        args[0]
    );
    if let [domain, verb, show_args @ ..] = args
        && domain == "flight"
        && verb == "show"
    {
        cmd_dev::agent_flight::check_remote_show_args(show_args)?;
    }
    Ok(())
}

/// Method prefixes and names a call on the player's own game needs `--act`
/// for: they take a claim (input, pausing, stepping), write to the game
/// (spawns, pokes, state loads, edits, reloads) or change what the player
/// is doing (menus, loading a map, quitting).
const PLAYER_ACT_PREFIXES: &[&str] = &[
    "input.", "game.", "bots.", "cinematic.", "edit.", "editor.", "forge.", "host.lobby.",
    "host.window.", "maps.", "recording.", "sim.player.", "sim.parity.", "state.",
    "superbounce.", "theater.", "firefight.", "unit.",
];
const PLAYER_ACT_METHODS: &[&str] = &[
    "incursion.encounter", agent_proto::hot::method::WORLD_REGION_SET,
    "session.claim", "session.release", "session.pause", "session.resume", "session.step",
    "session.request_takeover", "host.pause", "host.step", "host.quit", "sim.state.set",
    "sim.give", "sim.spawn", "world.poke", "world.object.set", "world.object.animate",
    "world.object.delete", "world.object.respawn", "world.placement.edit", "world.placement.fill", "player.bot",
    "player.goto", "player.goto_cancel", "player.mark", "player.recall", "player.appearance", "rules.reload",
    "map.reload", "sandbox.apply", "match.stop", "audio.play", "pogo.test", "render.toggle", "render.param",
    "render.pass.set", "render.pass.reset", "render.sun",
    "render.reload", "render.overrides", "render.spawn_view", "render.view", "render.view.live", "render.flycam",
    "render.picture.open", "render.picture.close", "render.record.start", "render.record.stop", "debug.view", "havok.pair.set",
    "flight.start", "flight.stop", "trace.start", "trace.stop", "collision.sources.clear",
    "guest.watch", "cheat.set", "ui.input", "ui.press", "ui.attract", "ui.audit", "ui.campaign",
    "ui.lobby_options", "ui.open", "ui.reload", "hud.kit.reload", "hud.inputs.set", "live.close", "live.join.open", "profile.sample.start", "profile.sample.stop",
    agent_proto_vr::method::VR_PROJECTION_SET, agent_proto_vr::method::VR_PROJECTION_RELOAD,
    agent_proto_vr::method::VR_PROJECTION_REVERT, agent_proto::method::VR_GRIP_SET,
    agent_proto::method::VR_GRIP_RESET, agent_proto_vr::method::VR_TUNING_SET,
    agent_proto_vr::method::VR_APP,
    "profile.view",
];

/// Why a call is not made on the player's game without `--act`; `None` when
/// it only looks. The call is resolved the way `h2 agent` does, so short
/// forms (`press`, `pause`) are judged by the method they make. Scripts
/// (`-`, `run`, `ui-crawl`, `maps`) hold a claim or press buttons and are
/// refused as a whole.
pub fn player_refusal(args: &[String]) -> Option<String> {
    let first = args.first()?.as_str();
    let script = matches!(first, "-" | "run" | "ui-crawl" | "maps" | "poke")
        || (first == "sim" && args.get(1).is_some_and(|w| w == "run"));
    let method = if script {
        first.to_owned()
    } else {
        // A form that makes no one call (`watch`, `picture`, `frame`,
        // `flight show`) only looks.
        cmd_dev::agent_cmd::call_method(args)?
    };
    let acts = script
        || PLAYER_ACT_METHODS.contains(&method.as_str())
        || PLAYER_ACT_PREFIXES.iter().any(|p| method.starts_with(p));
    acts.then(|| {
        format!(
            "`{}` ({method}) claims or changes the player's game; add --act to make it",
            args.join(" ")
        )
    })
}

/// The `studio` target that is the game the player started.
pub const STUDIO_PLAYER: &str = "player";

/// What a `studio` session calls without `act`: exact names, each of which
/// only looks. `vr.capture` is here because the host chooses where its
/// picture goes. `host.memory` is refused with `report`.
const STUDIO_READS: &[&str] = &[
    "incursion.status",
    agent_proto::method::STATUS,
    agent_proto::method::METHODS,
    agent_proto::method::FEATURES,
    agent_proto::method::LOAD_TIMELINE,
    agent_proto::method::PROFILE_COUNTERS,
    agent_proto::method::HOST_MEMORY,
    agent_proto::method::VR_GRIP,
    agent_proto::vr_headset::STATUS,
    agent_proto_vr::method::VR_HANDS,
    agent_proto_vr::method::VR_BODY,
    agent_proto_vr::method::VR_RIG,
    agent_proto_vr::method::VR_RECORD_STATUS,
    agent_proto_vr::method::VR_RECORDINGS,
    agent_proto_vr::method::VR_CULL_SNAPSHOT,
    agent_proto_vr::method::VR_SCALE,
    agent_proto_vr::method::VR_TUNING,
    agent_proto_vr::method::VR_STREAM_STATUS,
    agent_proto_vr::method::VR_STREAM_METRICS,
    agent_proto_vr::method::VR_STREAM_FRAMES,
    agent_proto_vr::method::VR_PROJECTION,
    agent_proto_vr::method::VR_CAPTURE,
    "render.head.current",
    "settings.list",
];

/// Methods that turn the connection into an event or binary stream, which
/// a `studio` session (a line each way) can't carry, with or without `act`.
const STUDIO_STREAMS: &[&str] = &[
    agent_proto::method::SUBSCRIBE,
    agent_proto::live::SUBSCRIBE,
    agent_proto::picture::OPEN,
];

/// Why a `studio` session does not make this call; `None` when it does.
pub fn studio_refusal(method: &str, params: &serde_json::Value, act: bool) -> Option<String> {
    if STUDIO_STREAMS.contains(&method) {
        return Some(format!("{method} is a stream; h2 lab studio does not carry it"));
    }
    // Params by position would get past the checks on their names here
    // and the host's own `vr.capture` path.
    if !(params.is_null() || params.is_object()) {
        return Some(format!("{method}: params must be an object"));
    }
    let report = method == agent_proto::method::HOST_MEMORY
        && params.get("report").is_some_and(|r| r != &serde_json::Value::Bool(false));
    (!act && (report || !STUDIO_READS.contains(&method)))
        .then(|| format!("{method} may change the game; start h2 lab studio with --act to make it"))
}

/// Labels may include spaces and Unicode text. Use Rust's printable character
/// tables to exclude controls, invisible formatting and line separators.
pub fn job_name(raw: &str) -> Result<&str> {
    let name = raw.trim();
    ensure!(!name.is_empty(), "lab game jobs require --name TEXT");
    ensure!(
        name.chars().count() <= 60
            && raw
                .chars()
                .all(|ch| { ch == ' ' || ch.is_ascii_graphic() || ch.escape_debug().count() == 1 }),
        "--name must be a printable label of at most 60 characters"
    );
    Ok(name)
}

pub use cli_common::window_title;

pub fn validate_run(r: &RunReq) -> Result<()> {
    job_name(&r.name)?;
    if let Some(d) = &r.dedicated {
        validate_dedicated(r, d)?;
    }
    if let Some(b) = &r.bots {
        validate_bots(r, b)?;
    }
    ensure!(
        !(r.serve && r.frames.is_some()),
        "a --serve run never stops by itself; --frames can't be set (h2 lab stop ends it)"
    );
    ensure!(
        !(r.own_data && r.fresh_data),
        "--own-data plays on the host's own data; --fresh-data asks for an empty one"
    );
    if let Some(v) = &r.variant {
        check_game_variant(v)?;
    }
    ensure!(
        (r.variant.is_none() && r.time_limit.is_none()) || r.level.is_some(),
        "--variant and --time-limit set the game a --level run plays"
    );
    if let Some(l) = &r.level {
        check_run_level(l)?;
    }
    if let Some(d) = &r.difficulty {
        ensure!(
            r.level.is_some() || r.replay.is_some(),
            "a difficulty needs a level"
        );
        check_difficulty(d)?;
    }
    if let Some(n) = &r.replay {
        check_name("replay", n)?;
    }
    if let Some(n) = &r.record {
        check_name("record", n)?;
    }
    if let Some(n) = &r.film {
        check_film_name(n)?;
    }
    ensure!(
        r.replay.is_none() || r.record.is_none(),
        "replay and record are exclusive"
    );
    for (k, v) in &r.env {
        ensure!(
            RUN_ENV.contains(&k.as_str()),
            "{k} is not a run variable the lab passes (allowed: {}; build variables go in build.env)",
            RUN_ENV.join(" ")
        );
        check_value(k, v)?;
        if k == "H2_MEM_SAMPLE" {
            mem_watch::parse_size(v).map_err(anyhow::Error::msg)?;
        }
        if k == "H2_PIPELINE_CACHE" {
            ensure!(
                PIPELINE_CACHE_VALUES.contains(&v.as_str()),
                "H2_PIPELINE_CACHE is one of {} (the cache's path is the host's to choose)",
                PIPELINE_CACHE_VALUES.join(" ")
            );
        }
        if k == "H2_PREWARM_PROGRAMS" {
            ensure!(
                v == "off" || v.parse::<usize>().is_ok(),
                "H2_PREWARM_PROGRAMS is a count or off"
            );
        }
    }
    check_play_args(&r.args)?;
    if let Some(n) = &r.note {
        ensure!(n.len() <= 1024, "note over 1024 bytes");
    }
    validate_build(&r.build)
}

/// A game type name for `--variant`: printable text of at most 64
/// characters. Which names exist is `h2 play`'s to say.
fn check_game_variant(v: &str) -> Result<()> {
    ensure!(
        !v.trim().is_empty() && v.chars().count() <= 64 && !v.chars().any(char::is_control),
        "--variant must be a game variant name of at most 64 characters"
    );
    Ok(())
}

/// The `h2 play` flags a `--level` run's `--variant` and `--time-limit`
/// become. A time limit of 0, and a `--serve` run with none, is
/// `--endless`: no time limit and no score to win, so a live tuning session
/// does not end by itself. None for a run with no level.
pub fn variant_args(r: &RunReq) -> Vec<String> {
    let mut out = Vec::new();
    if r.level.is_none() {
        return out;
    }
    if let Some(v) = &r.variant {
        out.extend(["--variant".to_string(), v.clone()]);
    }
    match r.time_limit {
        Some(0) => out.push("--endless".into()),
        Some(n) => out.extend(["--time-limit".to_string(), n.to_string()]),
        None if r.serve => out.push("--endless".into()),
        None => {}
    }
    out
}

/// A bot game is `h2 bots test` on the host: it picks its own map and
/// level, so the options that choose or script a level don't apply.
fn validate_bots(r: &RunReq, b: &Bots) -> Result<()> {
    ensure!(
        (1..=MAX_BOTS).contains(&b.count),
        "--bots is 1 to {MAX_BOTS}"
    );
    check_level(&b.map)?;
    for (set, flag) in [
        (r.dedicated.is_some(), "--dedicated"),
        (r.level.is_some(), "--level"),
        (r.difficulty.is_some(), "--difficulty"),
        (r.replay.is_some(), "--replay"),
        (r.record.is_some(), "--record"),
        (r.film.is_some(), "--film"),
        (r.variant.is_some(), "--variant"),
        (r.time_limit.is_some(), "--time-limit"),
    ] {
        ensure!(
            !set,
            "a --bots game takes no {flag}: it is `h2 bots test`, which drives the menus to \
             --map itself"
        );
    }
    Ok(())
}

/// A dedicated host is `h2 serve`, not `h2 play`: none of a game window's
/// options apply, and it never stops by itself.
fn validate_dedicated(r: &RunReq, d: &Dedicated) -> Result<()> {
    for (set, flag) in [
        (r.level.is_some(), "--level"),
        (r.difficulty.is_some(), "--difficulty"),
        (r.frames.is_some(), "--frames"),
        (r.stats_from.is_some(), "--stats-from"),
        (r.replay.is_some(), "--replay"),
        (r.record.is_some(), "--record"),
        (r.film.is_some(), "--film"),
        (r.time_limit.is_some(), "--time-limit"),
        (r.perf, "--perf"),
        (r.serve, "--serve"),
        (r.fresh_data, "--fresh-data"),
        (!r.args.is_empty(), "h2 play flags"),
    ] {
        ensure!(
            !set,
            "a --dedicated host takes no {flag}: it is a headless h2 serve that runs until \
             `h2 lab stop`, with a data root of its own (--map opens its lobby)"
        );
    }
    if let Some(m) = &d.map {
        check_level(m)?;
    }
    if let Some(v) = &d.variant {
        ensure!(
            !v.trim().is_empty() && v.chars().count() <= 64 && !v.chars().any(char::is_control),
            "--variant must be a game variant name of at most 64 characters"
        );
    }
    if let Some(n) = d.max_players {
        ensure!((1..=16).contains(&n), "--max-players is 1 to 16");
    }
    ensure!(
        d.map.is_some() || (d.variant.is_none() && d.max_players.is_none()),
        "--variant and --max-players set up the lobby --map opens"
    );
    if let Some(p) = d.base_port {
        ensure!(
            (1024..=65529).contains(&p),
            "--base-port is 1024 to 65529 (the host uses base through base+6)"
        );
        let player = player_ports();
        ensure!(
            !takes_player_ports(p),
            "--base-port {p} takes a port of the player's own game (UDP {}-{}); \
             pick a base whose seven ports miss them",
            player.start(),
            player.end()
        );
    }
    Ok(())
}

/// One uploaded sim file's key: a relative `/` path of plain components,
/// so it stays inside the step's input directory.
pub fn check_sim_path(key: &str) -> Result<()> {
    ensure!(
        key.len() <= 200 && !key.is_empty(),
        "sim file {key:?} must be a relative path of at most 200 bytes"
    );
    for part in key.split('/') {
        check_name("sim file path component", part)?;
    }
    Ok(())
}

/// One uploaded bot data file's key: `bots/<name>.bots` or `.vis`, `name`
/// a plain component (`bots::cache::file_name` makes them).
pub fn check_sim_data_key(key: &str) -> Result<()> {
    let name = key
        .strip_prefix("bots/")
        .with_context(|| format!("sim data {key:?} must be bots/<file>"))?;
    ensure!(
        name.ends_with(".bots") || name.ends_with(".vis"),
        "sim data {key:?} must be a .bots or .vis file"
    );
    check_name("sim data file name", name)
}

pub fn validate_sim(s: &SimReq) -> Result<()> {
    job_name(&s.name)?;
    check_sim_path(&s.file)?;
    ensure!(
        s.files.contains_key(&s.file),
        "sim file {:?} is not among the uploaded files",
        s.file
    );
    ensure!(
        s.files.len() <= SIM_FILES_MAX,
        "more than {SIM_FILES_MAX} sim files"
    );
    for key in s.files.keys() {
        check_sim_path(key)?;
    }
    ensure!(
        s.files.values().map(String::len).sum::<usize>() <= SIM_BYTES_MAX,
        "sim files over {} MiB",
        SIM_BYTES_MAX >> 20
    );
    ensure!(
        s.data.len() <= SIM_DATA_FILES_MAX,
        "more than {SIM_DATA_FILES_MAX} sim data files"
    );
    for (key, hex) in &s.data {
        check_sim_data_key(key)?;
        ensure!(hex.len() % 2 == 0, "sim data {key:?} is not hex");
    }
    ensure!(
        s.data.values().map(|h| h.len() / 2).sum::<usize>() <= SIM_DATA_MAX,
        "sim data over {} MiB",
        SIM_DATA_MAX >> 20
    );
    ensure!(
        (1..=SIM_ARMS_MAX).contains(&s.arms.len()),
        "a sim benchmark has 1 to {SIM_ARMS_MAX} arms"
    );
    let mut seen = std::collections::BTreeSet::new();
    for arm in &s.arms {
        check_name("arm", &arm.name)?;
        ensure!(seen.insert(arm.name.as_str()), "arm {:?} is named twice", arm.name);
        if let Some(f) = &arm.features {
            check_value("H2_FEATURES", f)?;
        }
    }
    ensure!(
        (1..=SIM_REPEAT_MAX).contains(&s.repeat),
        "--repeat is 1 to {SIM_REPEAT_MAX}"
    );
    if let Some(p) = s.parallel {
        ensure!(s.batch || s.sweep, "--parallel applies to a batch or sweep file");
        ensure!((1..=64).contains(&p), "--parallel is 1 to 64");
    }
    if s.sweep {
        ensure!(!s.batch, "a sim job is a batch or a sweep, not both");
        ensure!(
            s.arms.len() == 1,
            "a sweep takes one arm (it plays its own arms); --arm twice is refused"
        );
        ensure!(s.repeat == 1, "a sweep runs once; --repeat is refused");
    }
    for (k, v) in &s.env {
        ensure!(
            RUN_ENV.contains(&k.as_str()),
            "{k} is not a run variable the lab passes (allowed: {})",
            RUN_ENV.join(" ")
        );
        check_value(k, v)?;
    }
    if let Some(n) = &s.note {
        ensure!(n.len() <= 1024, "note over 1024 bytes");
    }
    validate_build(&s.build)
}

/// A path a case edits: relative, plain components, at most 200 bytes.
fn check_case_file(file: &str) -> Result<()> {
    ensure!(
        !file.is_empty() && file.len() <= 200,
        "case file {file:?} must be a relative path of at most 200 bytes"
    );
    for part in file.split('/') {
        check_name("case file path component", part)?;
    }
    Ok(())
}

pub fn validate_buildtime(b: &BuildtimeReq) -> Result<()> {
    job_name(&b.name)?;
    check_name("profile", &b.profile)?;
    ensure!(
        (1..=BT_ARMS_MAX).contains(&b.arms.len()),
        "a build-time job has 1 to {BT_ARMS_MAX} revisions"
    );
    let mut seen = std::collections::BTreeSet::new();
    for arm in &b.arms {
        check_name("revision label", &arm.label)?;
        ensure!(
            seen.insert(arm.label.as_str()),
            "revision label {:?} is used twice",
            arm.label
        );
        check_rev(&arm.rev)?;
    }
    ensure!(
        b.cases.len() <= BT_CASES_MAX,
        "a build-time job has at most {BT_CASES_MAX} cases"
    );
    let mut seen = std::collections::BTreeSet::new();
    for case in &b.cases {
        check_name("case", &case.name)?;
        ensure!(
            case.name != "noop" && case.name != "settle",
            "case name {:?} is taken by the job",
            case.name
        );
        ensure!(seen.insert(case.name.as_str()), "case {:?} is named twice", case.name);
        ensure!(
            (1..=BT_FILES_MAX).contains(&case.files.len()),
            "case {:?} names 1 to {BT_FILES_MAX} files",
            case.name
        );
        for f in &case.files {
            check_case_file(f)?;
        }
        ensure!(
            !case.anchor.is_empty()
                && case.anchor.len() <= BT_ANCHOR_MAX
                && !case.anchor.contains(['\n', '\r', '\0']),
            "case {:?}: the anchor is one line of 1 to {BT_ANCHOR_MAX} bytes",
            case.name
        );
    }
    if let Some(n) = &b.note {
        ensure!(n.len() <= 1024, "note over 1024 bytes");
    }
    Ok(())
}

pub fn validate_bake(b: &BakeReq) -> Result<()> {
    job_name(&b.name)?;
    ensure!(
        b.all == b.maps.is_empty(),
        "a bake takes --map MAP (one or more) or --all"
    );
    ensure!(
        b.maps.len() <= BAKE_MAPS_MAX,
        "a bake names at most {BAKE_MAPS_MAX} maps"
    );
    let mut seen = std::collections::BTreeSet::new();
    for m in &b.maps {
        check_level(m)?;
        ensure!(seen.insert(m.as_str()), "map {m:?} is named twice");
    }
    if let Some(t) = &b.tier {
        ensure!(
            BAKE_TIERS.contains(&t.as_str()),
            "--tier must be one of {}",
            BAKE_TIERS.join(", ")
        );
    }
    if let Some(m) = &b.memory {
        ensure!(
            BAKE_MEMORY.contains(&m.as_str()),
            "--memory must be one of {}",
            BAKE_MEMORY.join(", ")
        );
    }
    if let Some(n) = &b.note {
        ensure!(n.len() <= 1024, "note over 1024 bytes");
    }
    validate_build(&b.build)
}

/// Accept literal Cargo package names only. In particular, Cargo interprets
/// glob patterns, version selectors and URLs in a `-p` argument.
pub fn validate_check(c: &CheckReq) -> Result<()> {
    ensure!(c.build.rev.is_some(), "--check needs a branch or commit");
    ensure!(
        c.build.features.is_empty() && c.build.env.is_empty(),
        "--check cannot be combined with --feature or --build-env"
    );
    validate_build(&c.build)?;
    check_packages("--check", &c.packages)
}

/// One to 32 distinct literal package names, each given with `flag`.
fn check_packages(flag: &str, packages: &[String]) -> Result<()> {
    ensure!((1..=32).contains(&packages.len()), "{flag} takes 1 to 32 packages");
    for (i, name) in packages.iter().enumerate() {
        ensure!(
            (1..=64).contains(&name.len())
                && !name.starts_with('-')
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
            "{flag} needs a plain package name (up to 64 ASCII letters, digits, '-' or '_')"
        );
        ensure!(!packages[..i].contains(name), "duplicate {flag} package {name}");
    }
    Ok(())
}

/// Longest `-E` filter a test job takes.
pub const TEST_FILTER_MAX: usize = 1024;

/// A test job: a commit, literal package names as for a check, and a
/// filter that is one printable argument. The host passes it as
/// `--filter=<expr>`, never through a shell.
pub fn validate_test(t: &TestReq) -> Result<()> {
    job_name(&t.name)?;
    ensure!(t.build.rev.is_some(), "h2 lab test needs a branch or commit");
    ensure!(
        t.build.features.is_empty() && t.build.env.is_empty(),
        "h2 lab test takes no --feature or --build-env"
    );
    validate_build(&t.build)?;
    check_packages("-p", &t.packages)?;
    if let Some(f) = &t.filter {
        ensure!(
            (1..=TEST_FILTER_MAX).contains(&f.len())
                && !f.starts_with('-')
                && !f.chars().any(char::is_control),
            "-E needs a filter expression of 1 to {TEST_FILTER_MAX} printable bytes, not starting with '-'"
        );
    }
    Ok(())
}

pub fn validate_build(b: &BuildSpec) -> Result<()> {
    if let Some(rev) = &b.rev {
        check_rev(rev)?;
    }
    if let Some(branch) = &b.branch {
        check_rev(branch)?;
        ensure!(b.rev.is_some(), "a build branch needs the rev it names");
    }
    for f in &b.features {
        ensure!(
            FEATURES.contains(&f.as_str()),
            "unknown feature {f:?} (allowed: {})",
            FEATURES.join(" ")
        );
    }
    for (k, v) in &b.env {
        ensure!(
            BUILD_ENV.contains(&k.as_str()),
            "{k} is not a build variable (allowed: {})",
            BUILD_ENV.join(" ")
        );
        check_value(k, v)?;
        if k == "H2_PGO" {
            pgo_name(v)?;
        }
    }
    ensure!(
        b.rev.is_some() || (b.features.is_empty() && b.env.is_empty()),
        "build features and variables need a branch or commit; --current runs the host's image as it is"
    );
    Ok(())
}

/// `H2_PGO`: `gen`, or `use:NAME` with NAME a profile `put` into `pgo/`.
/// Returns that NAME.
pub fn pgo_name(v: &str) -> Result<Option<&str>> {
    if v == "gen" || v.is_empty() || v == "0" || v == "off" {
        return Ok(None);
    }
    let Some(name) = v.strip_prefix("use:") else {
        bail!("H2_PGO must be gen or use:NAME (a profile put with `h2 lab put --pgo`)");
    };
    check_name("H2_PGO profile", name)?;
    Ok(Some(name))
}

/// The PGO profile name `env`'s `H2_PGO` uses, if any.
pub fn pgo_from(env: &BTreeMap<String, String>) -> Result<Option<&str>> {
    env.get("H2_PGO").map_or(Ok(None), |v| pgo_name(v))
}

pub(super) fn check_job_id(id: &str) -> Result<()> {
    check_name("id", id)?;
    ensure!(id.bytes().all(|b| b.is_ascii_digit()), "invalid job id");
    Ok(())
}

/// One plain path component: letters, digits, `.`, `_`, `-`; not starting
/// with a dot (so no `..`, no hidden files) and at most 64 bytes.
pub fn check_name(what: &str, s: &str) -> Result<()> {
    ensure!(
        !s.is_empty()
            && s.len() <= 64
            && !s.starts_with('.')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')),
        "{what} {s:?} must be 1-64 letters, digits, '.', '_' or '-', not starting with '.'"
    );
    Ok(())
}

/// A map file name from the disc (`03a_oldmombasa`, `ascension`) or a
/// Firefight kit map's (`firefight-coagulation`). It never starts with a
/// `-`: the host passes it to the game as an argument.
pub fn check_level(s: &str) -> Result<()> {
    ensure!(
        !s.is_empty()
            && s.len() <= 64
            && !s.starts_with('-')
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
        "level {s:?} must be a map name (letters, digits, '_', '-', not starting with '-')"
    );
    Ok(())
}

/// A run's `--level`: a map name, or one qualified by its source as
/// `h2 play --level` takes it (`halo2/zanzibar`, `halo3/guardian`:
/// `level_boot::choose`), for a name both the disc and the store hold.
pub fn check_run_level(s: &str) -> Result<()> {
    match s.split_once('/') {
        Some((source, bare)) => check_level(source).and(check_level(bare)).map_err(|_| {
            anyhow::anyhow!("level {s:?} must be a map name, or one qualified by its source (halo2/zanzibar)")
        }),
        None => check_level(s),
    }
}

pub fn check_difficulty(s: &str) -> Result<()> {
    ensure!(
        DIFFICULTIES.contains(&s),
        "difficulty must be one of {}",
        DIFFICULTIES.join(", ")
    );
    Ok(())
}

/// A branch, tag or commit for `git rev-parse`: no option-like start, no
/// `..` ranges, no reflog or revision syntax beyond plain names.
pub fn check_rev(s: &str) -> Result<()> {
    ensure!(
        !s.is_empty()
            && s.len() <= 200
            && !s.starts_with('-')
            && !s.starts_with('/')
            && !s.contains("..")
            && !s.contains("//")
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/')),
        "rev {s:?} must be a branch name or commit id"
    );
    Ok(())
}

fn check_value(k: &str, v: &str) -> Result<()> {
    ensure!(
        v.len() <= 256 && !v.contains('\0') && !v.contains('\n'),
        "{k}'s value must be one line of at most 256 bytes"
    );
    Ok(())
}

/// Checks `h2 play` flags against [`PLAY_FLAGS`]; a value is the next word.
pub fn check_play_args(args: &[String]) -> Result<()> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let Some(&(_, takes)) = PLAY_FLAGS.iter().find(|(f, _)| *f == a.as_str()) else {
            bail!(
                "h2 play flag {a:?} is not one the lab passes (allowed: {})",
                PLAY_FLAGS
                    .iter()
                    .map(|(f, _)| *f)
                    .collect::<Vec<_>>()
                    .join(" ")
            );
        };
        if takes {
            let Some(v) = it.next() else {
                bail!("{a} needs a value")
            };
            ensure!(
                !v.starts_with('-') || v.parse::<f64>().is_ok(),
                "{a} needs a value, not {v:?}"
            );
            ensure!(
                v.len() <= 128 && !v.contains('\0') && !v.contains('\n'),
                "{a}'s value is too long"
            );
            if a == "--set" {
                ensure!(v.contains('='), "--set needs KEY=VALUE");
            }
        }
    }
    Ok(())
}

/// Hex payloads for recording and PGO uploads.
pub fn to_hex(b: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for &x in b {
        s.push(D[(x >> 4) as usize] as char);
        s.push(D[(x & 15) as usize] as char);
    }
    s
}

pub fn from_hex(s: &str) -> Result<Vec<u8>> {
    ensure!(s.len() % 2 == 0, "odd hex length");
    let d = |c: u8| -> Result<u8> {
        Ok(match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => bail!("bad hex digit"),
        })
    };
    s.as_bytes()
        .chunks(2)
        .map(|p| Ok(d(p[0])? << 4 | d(p[1])?))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(json: &str) -> Result<Request> {
        parse(json)
    }

    #[test]
    fn a_run_level_may_name_its_source() {
        assert!(check_run_level("coagulation").is_ok());
        assert!(check_run_level("halo2/zanzibar").is_ok());
        assert!(check_run_level("halo3/guardian").is_ok());
        assert!(check_run_level("firefight-coagulation").is_ok(), "a Firefight kit map");
        for bad in ["halo2/", "/zanzibar", "halo2/a/b", "../x", "a b", "", "-x", "halo2/-x"] {
            assert!(check_run_level(bad).is_err(), "{bad:?}");
        }
        assert!(check_level("halo2/zanzibar").is_err(), "other map fields stay bare names");
    }

    #[test]
    fn calls_on_the_players_game_that_claim_or_change_it_need_act() {
        let w = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        for call in [
            "press a", "pause", "step 3", "claim", "unpress", "input.pad {}", "game.load {}",
            "world.poke {}", "cheat.set {}", "-", "run s.txt", "sim.state.set {}", "state load x",
            "incursion.encounter {}", "world.region.set {}",
        ] {
            assert!(player_refusal(&w(call)).is_some(), "{call}");
        }
        for call in [
            "status", "methods", "count team", "query {}", "session.wait {}", "render.stats",
            "world.object x", "counters", "ui", "frame draws", "watch", "capture 30", "vr.projection",
            "incursion.status {}",
        ] {
            assert!(player_refusal(&w(call)).is_none(), "{call}");
        }
        let act = |json: &str| parse(json).map(|_| ());
        assert!(act(r#"{"cmd":"player_agent","args":["pause"]}"#).is_err());
        assert!(act(r#"{"cmd":"player_agent","args":["pause"],"act":true}"#).is_ok());
        for (method, params) in [
            ("vr.projection.set", r#"{"overscan_degrees":20}"#),
            ("vr.projection.reload", r#"{"generation":1}"#),
            ("vr.projection.revert", r#"{"generation":0}"#),
            ("vr.grip.set", r#"{"map":"a30","weapon":"w","contact":[0,0,0]}"#),
            ("vr.grip.reset", r#"{"map":"a30","weapon":"w"}"#),
        ] {
            let mut request = serde_json::json!({"cmd": "player_agent", "args": [method, params]});
            let error = act(&request.to_string()).unwrap_err().to_string();
            assert!(error.contains("add --act"), "{method}: {error}");
            request["act"] = true.into();
            assert!(act(&request.to_string()).is_ok(), "{method}");
        }
        assert!(act(r#"{"cmd":"player_agent","args":["status"],"pid":4001}"#).is_ok());
        assert!(act(r#"{"cmd":"games"}"#).is_ok());
    }

    #[test]
    fn names_round_trip_trimmed_and_only_printable() {
        let Request::Run(run) = parse(r#"{"cmd":"run","name":"  Café A/B  "}"#).unwrap() else {
            panic!()
        };
        assert_eq!(run.name, "Café A/B");
        assert_eq!(serde_json::to_value(run).unwrap()["name"], "Café A/B");
        assert!(
            parse(r#"{"cmd":"run"}"#)
                .unwrap_err()
                .to_string()
                .contains("--name")
        );
        for bad in [
            "",
            "  ",
            "line\nbreak",
            "\u{1b}",
            "bidi\u{202e}",
            &"é".repeat(61),
        ] {
            assert!(job_name(bad).is_err(), "{bad:?}");
        }
        assert!(job_name(&"é".repeat(60)).is_ok());
        assert_eq!(
            window_title("0007", "Café A/B", "0123456789abcdef"),
            "h2 · lab 0007 · Café A/B · 0123456"
        );
    }

    #[test]
    fn a_full_run_request_parses() {
        let r = run(
            r#"{"cmd":"run","name":"Fixture","level":"03a_oldmombasa","difficulty":"heroic","frames":900,
            "stats_from":300,"replay":"fight-1","perf":true,"env":{"H2_PROFILE_HZ":"2000"},
            "args":["--no-audio","--fps","60","--set","fov=90"],
            "build":{"rev":"lab/perf-work","features":["perf"],"env":{"H2_OPT":"2"}}}"#,
        )
        .unwrap();
        let Request::Run(r) = r else { panic!() };
        assert_eq!(r.frames, Some(900));
        assert_eq!(r.build.rev.as_deref(), Some("lab/perf-work"));
        assert_eq!(r.args.len(), 5);
    }

    #[test]
    fn kache_requests_are_closed_and_bounded() {
        assert_eq!(run(r#"{"cmd":"kache_status"}"#).unwrap(), Request::KacheStatus {});
        assert_eq!(run(r#"{"cmd":"kache_update"}"#).unwrap(), Request::KacheUpdate {});
        assert_eq!(run(r#"{"cmd":"kache_limit","gib":8}"#).unwrap(), Request::KacheLimit { gib: 8 });
        assert!(run(r#"{"cmd":"kache_limit","gib":0}"#).is_err());
        assert!(run(r#"{"cmd":"kache_limit","gib":129}"#).is_err());
        assert!(run(r#"{"cmd":"kache_update","path":"other"}"#).is_err());
        assert!(run(r#"{"cmd":"kache_status","args":[]}"#).is_err());
    }

    #[test]
    fn short_requests_parse() {
        assert_eq!(run(r#"{"cmd":"status"}"#).unwrap(), Request::Status);
        assert_eq!(run(r#"{"cmd":"clean"}"#).unwrap(), Request::Clean { all: false });
        assert_eq!(run(r#"{"cmd":"clean","all":true}"#).unwrap(), Request::Clean { all: true });
        assert_eq!(
            run(r#"{"cmd":"wait","id":"0003","timeout":2.5}"#).unwrap(),
            Request::Wait {
                id: "0003".into(),
                timeout: Some(2.5),
                until: None,
            }
        );
        assert_eq!(
            run(r#"{"cmd":"wait","id":"0003","until":"running"}"#).unwrap(),
            Request::Wait { id: "0003".into(), timeout: None, until: Some(WAIT_RUNNING.into()) }
        );
        assert!(run(r#"{"cmd":"wait","id":"0003","until":"done"}"#).is_err());
        assert!(run(r#"{"cmd":"shell","line":"rm -rf /"}"#).is_err());
        assert!(
            run(r#"{"cmd":"run","name":"Fixture","h2":"/bin/sh"}"#).is_err(),
            "unknown fields are refused"
        );
    }

    #[test]
    fn a_studio_session_reads_unless_it_acts_and_never_streams() {
        use serde_json::{Value, json};
        for read in ["session.status", "session.methods", "vr.stream.status", "vr.tuning", "vr.capture"] {
            assert_eq!(studio_refusal(read, &Value::Null, false), None, "{read}");
        }
        for write in ["vr.stream.start", "vr.tuning.set", "vr.pose.set", "session.claim", "input.pad", "vr.app", "made.up"] {
            assert!(studio_refusal(write, &Value::Null, false).unwrap().contains("--act"), "{write}");
            assert_eq!(studio_refusal(write, &json!({}), true), None, "{write}");
        }
        for stream in ["session.subscribe", "live.subscribe", "render.picture.open"] {
            assert!(studio_refusal(stream, &Value::Null, true).is_some(), "{stream}");
        }
        assert_eq!(studio_refusal("host.memory", &json!({}), false), None);
        assert!(studio_refusal("host.memory", &json!({"report": true}), false).is_some());
        assert!(studio_refusal("vr.capture", &json!(["eyes", "/tmp/x.png"]), true).is_some());
    }

    #[test]
    fn studio_requests_name_a_job_or_the_player() {
        assert!(run(r#"{"cmd":"studio","target":"0003"}"#).is_ok());
        assert!(run(r#"{"cmd":"studio","target":"player","pid":4001,"act":true}"#).is_ok());
        assert!(run(r#"{"cmd":"studio","target":"0003","pid":4001}"#).is_err());
        assert!(run(r#"{"cmd":"studio","target":"player","pid":0}"#).is_err());
        assert!(run(r#"{"cmd":"studio","target":"../x"}"#).is_err());
    }

    #[test]
    fn logs_request_accepts_only_job_ids_or_current() {
        assert_eq!(
            run(r#"{"cmd":"logs","id":"0003"}"#).unwrap(),
            Request::Logs {
                id: "0003".into(),
                follow: false,
            }
        );
        assert_eq!(
            run(r#"{"cmd":"logs","id":"current","follow":true}"#).unwrap(),
            Request::Logs {
                id: CURRENT_JOB.into(),
                follow: true,
            }
        );
        for bad in ["..", "../auth/pairing.json", "some-name", ""] {
            let request = serde_json::json!({"cmd": "logs", "id": bad});
            assert!(run(&request.to_string()).is_err(), "{request}");
        }
        assert!(run(r#"{"cmd":"logs","id":"current","path":"host.log"}"#).is_err());
    }

    #[test]
    fn run_env_is_an_allowlist() {
        for k in [
            "H2_FRAME_STATS_CSV",
            "H2_INPUT_REPLAY",
            "H2_PROFILE",
            "H2_AGENT",
            agent_proto::OUT_ENV,
            "PATH",
            "DYLD_INSERT_LIBRARIES",
            "H2_OPT",
        ] {
            let j = format!(r#"{{"cmd":"run","name":"Fixture","env":{{"{k}":"x"}}}}"#);
            assert!(run(&j).is_err(), "{k} must be refused");
        }
        assert!(
            run(r#"{"cmd":"run","name":"Fixture","env":{"H2_FRAME_STATS_FROM":"300"}}"#).is_ok()
        );
        assert!(run(r#"{"cmd":"run","name":"Fixture","env":{"H2_RENDER_SCALE":"4","H2_LOD_DISTANCE":"retail"}}"#).is_ok());
        assert!(run(r#"{"cmd":"run","name":"Fixture","env":{"H2_FPS":"6\n0"}}"#).is_err());
    }

    /// The pipeline cache can be turned off or started fresh, never pointed
    /// at a path: the game rewrites that file.
    #[test]
    fn pipeline_cache_takes_off_or_fresh() {
        let env = |k: &str, v: &str| {
            run(&format!(
                r#"{{"cmd":"run","name":"Fixture","env":{{"{k}":"{v}"}}}}"#
            ))
        };
        assert!(env("H2_PIPELINE_CACHE", "off").is_ok());
        assert!(env("H2_PIPELINE_CACHE", "fresh").is_ok());
        for bad in ["/Users/x/.zshrc", "../cache.jsonl", "pipelines.jsonl", ""] {
            assert!(env("H2_PIPELINE_CACHE", bad).is_err(), "{bad:?}");
        }
        assert!(env("H2_PREWARM_PROGRAMS", "256").is_ok());
        assert!(env("H2_PREWARM_PROGRAMS", "off").is_ok());
        assert!(env("H2_PREWARM_PROGRAMS", "lots").is_err());
    }

    #[test]
    fn cargo_checks_accept_only_named_packages_on_a_checkout() {
        let request = |packages: Vec<&str>| {
            serde_json::json!({"cmd":"check","build":{"rev":"master"},"packages":packages})
        };
        let valid = request(vec!["map", "h2-lab", "asset_test"]);
        assert!(matches!(parse(&valid.to_string()), Ok(Request::Check(_))));
        for invalid in [
            "", "--all", "-p", "../map", "foo bar", "foo\nbar", "map@1", "file://x",
            "a*b", "a?b", "[ab]", "x:y", "x;echo", &"a".repeat(65),
        ] {
            assert!(parse(&request(vec![invalid]).to_string()).is_err(), "{invalid:?}");
        }
        for names in [vec![], vec!["x", "x"], vec!["map"; 33]] {
            assert!(parse(&request(names).to_string()).is_err());
        }
        for invalid in [
            r#"{"cmd":"check","build":{},"packages":["map"]}"#,
            r#"{"cmd":"check","build":{"rev":"HEAD","features":["perf"]},"packages":["map"]}"#,
            r#"{"cmd":"check","build":{"rev":"HEAD","env":{"H2_OPT":"2"}},"packages":["map"]}"#,
            r#"{"cmd":"check","build":{"rev":"HEAD"},"packages":["map"],"args":["--all"]}"#,
            r#"{"cmd":"build","rev":"HEAD","packages":["map"]}"#,
        ] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn test_jobs_take_named_packages_a_filter_and_the_disc_on_a_checkout() {
        let ok = r#"{"cmd":"test","name":" lab tests ","build":{"rev":"master"},"packages":["map","h2-lab"],"filter":"test(=a::b) & not test(/slow/)","disc":true}"#;
        let Ok(Request::Test(t)) = parse(ok) else { panic!("{ok}") };
        assert_eq!(t.name, "lab tests");
        assert!(t.disc);
        assert_eq!(t.filter.as_deref(), Some("test(=a::b) & not test(/slow/)"));
        // `filter` and `disc` may be left out.
        assert!(parse(r#"{"cmd":"test","name":"t","build":{"rev":"HEAD"},"packages":["map"]}"#).is_ok());
        for bad in [
            r#"{"cmd":"test","name":"","build":{"rev":"HEAD"},"packages":["map"]}"#,
            r#"{"cmd":"test","name":"t","build":{},"packages":["map"]}"#,
            r#"{"cmd":"test","name":"t","build":{"rev":"HEAD","features":["perf"]},"packages":["map"]}"#,
            r#"{"cmd":"test","name":"t","build":{"rev":"HEAD","env":{"H2_OPT":"2"}},"packages":["map"]}"#,
            r#"{"cmd":"test","name":"t","build":{"rev":"HEAD"},"packages":[]}"#,
            r#"{"cmd":"test","name":"t","build":{"rev":"HEAD"},"packages":["map","map"]}"#,
            r#"{"cmd":"test","name":"t","build":{"rev":"HEAD"},"packages":["--workspace"]}"#,
            r#"{"cmd":"test","name":"t","build":{"rev":"HEAD"},"packages":["map"],"filter":""}"#,
            r#"{"cmd":"test","name":"t","build":{"rev":"HEAD"},"packages":["map"],"filter":"--all"}"#,
            r#"{"cmd":"test","name":"t","build":{"rev":"HEAD"},"packages":["map"],"filter":"a\nb"}"#,
            r#"{"cmd":"test","name":"t","build":{"rev":"HEAD"},"packages":["map"],"args":["--all"]}"#,
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let long = format!(
            r#"{{"cmd":"test","name":"t","build":{{"rev":"HEAD"}},"packages":["map"],"filter":"{}"}}"#,
            "a".repeat(TEST_FILTER_MAX + 1)
        );
        assert!(parse(&long).is_err());
    }

    #[test]
    fn build_env_is_an_allowlist_and_needs_a_rev() {
        assert!(run(r#"{"cmd":"build","rev":"master","env":{"H2_OPT":"2","H2_PGO":"use:city.profdata"}}"#).is_ok());
        assert!(run(r#"{"cmd":"build","rev":"master","env":{"CC":"evil"}}"#).is_err());
        assert!(run(r#"{"cmd":"build","rev":"master","env":{"H2_PGO":"use:/tmp/x"}}"#).is_err());
        assert!(run(r#"{"cmd":"build","rev":"master","env":{"H2_PGO":"use:../x"}}"#).is_err());
        assert!(run(r#"{"cmd":"build","rev":"master","features":["metal-debug"]}"#).is_err());
        assert!(
            run(r#"{"cmd":"run","name":"Fixture","build":{"env":{"H2_OPT":"2"}}}"#).is_err(),
            "no rev"
        );
    }

    #[test]
    fn names_never_escape_the_lab_root() {
        for bad in [
            "..",
            "../x",
            "a/b",
            "/etc",
            ".hidden",
            "",
            "a\0b",
            "a b",
            &"x".repeat(65),
        ] {
            assert!(check_name("n", bad).is_err(), "{bad:?}");
        }
        for good in ["fight-1", "0007", "city_heroic.v2"] {
            check_name("n", good).unwrap();
        }
        assert!(run(r#"{"cmd":"run","name":"Fixture","replay":"../../.ssh/id_ed25519"}"#).is_err());
        assert!(run(r#"{"cmd":"run","name":"Fixture","record":"a/b"}"#).is_err());
        assert!(run(r#"{"cmd":"wait","id":".."}"#).is_err());
        assert!(run(r#"{"cmd":"put","name":"../x","hex":""}"#).is_err());
    }

    #[test]
    fn revs_are_plain_names() {
        for bad in [
            "-c",
            "--upload-pack=x",
            "a..b",
            "HEAD@{1}",
            "a b",
            "/abs",
            "x~1",
            "x^",
        ] {
            assert!(check_rev(bad).is_err(), "{bad:?}");
        }
        for good in ["master", "lab/perf/city", "0123abcd", "v1.2"] {
            check_rev(good).unwrap();
        }
    }

    #[test]
    fn play_flags_are_known_ones_with_sane_values() {
        let a = |v: &[&str]| check_play_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        a(&["--no-audio", "--fps", "60", "--set", "fov=90"]).unwrap();
        assert!(a(&["--out", "/tmp/x"]).is_err());
        assert!(a(&["--live"]).is_err());
        assert!(a(&["--fps"]).is_err());
        assert!(a(&["--fps", "--no-audio"]).is_err());
        assert!(a(&["--set", "novalue"]).is_err());
        assert!(a(&["03a_oldmombasa"]).is_err());
    }

    #[test]
    fn agent_calls_use_the_runs_socket() {
        let ok = r#"{"cmd":"agent","id":"0003","args":["capture","600"],"timeout":90}"#;
        assert!(run(ok).is_ok());
        assert!(
            run(r#"{"cmd":"agent","id":"0003","args":["session.wait","{\"until\":{\"phase\":\"gameplay\"}}"]}"#)
                .is_ok()
        );
        assert!(
            run(r#"{"cmd":"agent","id":"0003","args":["flight","show","walk.jsonl","--field","physics.crouch"]}"#)
                .is_ok()
        );
        assert!(run(r#"{"cmd":"agent","id":"0003","args":["flight","dump","walk.jsonl"]}"#).is_ok());
        for bad in [
            r#"{"cmd":"agent","id":"0003","args":[]}"#,
            r#"{"cmd":"agent","id":"../x","args":["status"]}"#,
            r#"{"cmd":"agent","id":"0003","args":["status","--socket","/tmp/x"]}"#,
            r#"{"cmd":"agent","id":"0003","args":["status","--xbox"]}"#,
            r#"{"cmd":"agent","id":"0003","args":["flight","show","/etc/passwd"]}"#,
            r#"{"cmd":"agent","id":"0003","args":["flight","show","walk.jsonl","--field"]}"#,
            r#"{"cmd":"agent","id":"0003","args":["raw-diff","a","b"]}"#,
            r#"{"cmd":"agent","id":"0003","args":["status"],"timeout":0}"#,
            r#"{"cmd":"agent","id":"0003","args":["status"],"timeout":-1}"#,
        ] {
            assert!(run(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn own_data_round_trips_and_is_absent_for_older_hosts() {
        let old: RunReq = serde_json::from_str(r#"{"name":"Fixture"}"#).unwrap();
        assert!(!old.own_data);
        assert!(!serde_json::to_string(&old).unwrap().contains("own_data"));
        let own = run(r#"{"cmd":"run","name":"Fixture","own_data":true,"serve":true}"#);
        assert!(own.is_ok());
        let r = RunReq { name: "Fixture".into(), own_data: true, ..RunReq::default() };
        let back: RunReq = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back, r);
        assert!(
            run(r#"{"cmd":"run","name":"Fixture","own_data":true,"fresh_data":true}"#).is_err()
        );
    }

    #[test]
    fn a_serve_run_has_no_frame_limit() {
        assert!(run(r#"{"cmd":"run","name":"Fixture","level":"x","serve":true}"#).is_ok());
        assert!(
            run(r#"{"cmd":"run","name":"Fixture","level":"x","serve":true,"frames":10}"#).is_err()
        );
    }

    #[test]
    fn levels_and_difficulties() {
        assert!(run(r#"{"cmd":"run","name":"Fixture","level":"03a_oldmombasa","difficulty":"legendary"}"#).is_ok());
        assert!(run(r#"{"cmd":"run","name":"Fixture","level":"../x"}"#).is_err());
        assert!(
            run(r#"{"cmd":"run","name":"Fixture","level":"x","difficulty":"impossible"}"#).is_err()
        );
        assert!(run(r#"{"cmd":"run","name":"Fixture","difficulty":"easy"}"#).is_err());
        assert!(run(r#"{"cmd":"run","name":"Fixture","replay":"a","record":"b"}"#).is_err());
    }

    #[test]
    fn variant_and_time_limit_round_trip_and_become_play_flags() {
        let r = |extra: &str| {
            serde_json::from_str::<RunReq>(&format!(r#"{{"name":"Fixture","level":"x"{extra}}}"#)).unwrap()
        };
        let req = r(r#","variant":"ctf","time_limit":600"#);
        let back: RunReq = serde_json::from_str(&serde_json::to_string(&req).unwrap()).unwrap();
        assert_eq!(back, req);
        assert_eq!((back.variant.as_deref(), back.time_limit), (Some("ctf"), Some(600)));
        // Unset fields are never sent.
        let plain = serde_json::to_string(&r("")).unwrap();
        assert!(!plain.contains("variant") && !plain.contains("time_limit"), "{plain}");

        assert_eq!(variant_args(&req), ["--variant", "ctf", "--time-limit", "600"]);
        assert!(variant_args(&r("")).is_empty());
        assert_eq!(variant_args(&r(r#","time_limit":0"#)), ["--endless"]);
        // A serve run with no time limit never ends; one that names its limit keeps it.
        assert_eq!(variant_args(&r(r#","serve":true"#)), ["--endless"]);
        assert_eq!(variant_args(&r(r#","serve":true,"time_limit":90"#)), ["--time-limit", "90"]);
        let no_level: RunReq = serde_json::from_str(r#"{"name":"F","serve":true}"#).unwrap();
        assert!(variant_args(&no_level).is_empty());

        assert!(validate_run(&req).is_ok());
        assert!(validate_run(&r(r#","variant":" ""#)).is_err());
        let no_level: RunReq = serde_json::from_str(r#"{"name":"F","variant":"ctf"}"#).unwrap();
        assert!(validate_run(&no_level).is_err());
        assert!(run(r#"{"cmd":"run","name":"F","bots":{"count":2,"map":"lockout"},"variant":"ctf"}"#).is_err());
    }

    #[test]
    fn a_film_name_is_a_plain_file_stem() {
        let film = |n: &str| run(&format!(r#"{{"cmd":"run","name":"Fixture","level":"x","film":"{n}"}}"#));
        assert!(film("coldstart-1").is_ok());
        assert!(film("a.b_c").is_ok());
        for bad in ["", ".hidden", "../x", "a/b", "a b", "x.h2film", &"a".repeat(65)] {
            assert!(film(bad).is_err(), "{bad:?}");
        }
        assert_eq!(film_file("coldstart-1"), "coldstart-1.h2film");
    }

    /// The game's own `--film` is the host's to place, so a request can't
    /// aim it at a path.
    #[test]
    fn film_is_not_a_play_flag() {
        assert!(check_play_args(&["--film".into(), "/tmp/x.h2film".into()]).is_err());
    }

    /// A request without a film serializes without the field, so an older
    /// host (which refuses unknown fields) still accepts it.
    #[test]
    fn a_request_without_a_film_omits_the_field() {
        let v = serde_json::to_value(RunReq::default()).unwrap();
        assert!(v.get("film").is_none());
        let v = serde_json::to_value(RunReq {
            film: Some("f".into()),
            ..RunReq::default()
        })
        .unwrap();
        assert_eq!(v["film"], "f");
    }

    #[test]
    fn a_dedicated_request_parses_and_opens_its_lobby() {
        let Request::Run(r) = run(
            r#"{"cmd":"run","name":"Join test","dedicated":{"bots":true,"map":"lockout",
            "variant":"Team Slayer","max_players":4,"base_port":31000},
            "env":{"H2_FEATURES":"x"},"build":{"rev":"master","env":{"H2_OPT":"2"}}}"#,
        )
        .unwrap() else {
            panic!()
        };
        let d = r.dedicated.as_ref().unwrap();
        assert!(d.bots);
        assert_eq!(d.base_port(), 31000);
        let open = d.lobby().unwrap();
        assert_eq!(open.map, "lockout");
        assert_eq!(open.variant.as_deref(), Some("Team Slayer"));
        assert_eq!(open.max_players, 4);
        assert!(!open.live && !open.synchronous);
        assert_eq!(
            serde_json::to_value(&open).unwrap(),
            serde_json::json!({"map":"lockout","variant":"Team Slayer","max_players":4,"live":false})
        );

        // The bare form: the menu, the default base, no lobby.
        let Request::Run(r) = run(r#"{"cmd":"run","name":"Join test","dedicated":{}}"#).unwrap()
        else {
            panic!()
        };
        let d = r.dedicated.unwrap();
        assert_eq!(d.base_port(), LAB_BASE_PORT);
        assert!(d.lobby().is_none());
        let open = Dedicated {
            map: Some("lockout".into()),
            ..Dedicated::default()
        }
        .lobby()
        .unwrap();
        assert_eq!(open.max_players, DEDICATED_MAX_PLAYERS);
        assert!(open.variant.is_none());
    }

    #[test]
    fn a_dedicated_request_refuses_window_options_and_bad_lobbies() {
        let refused = |extra: &str, dedicated: &str| {
            run(&format!(
                r#"{{"cmd":"run","name":"Join test"{extra},"dedicated":{dedicated}}}"#
            ))
            .unwrap_err()
            .to_string()
        };
        for extra in [
            r#","level":"lockout""#,
            r#","frames":10"#,
            r#","stats_from":10"#,
            r#","replay":"a""#,
            r#","record":"a""#,
            r#","film":"a""#,
            r#","perf":true"#,
            r#","serve":true"#,
            r#","fresh_data":true"#,
            r#","args":["--no-audio"]"#,
        ] {
            assert!(
                refused(extra, "{}").contains("--dedicated host takes no"),
                "{extra}"
            );
        }
        assert!(refused("", r#"{"map":"../x"}"#).contains("level"));
        assert!(refused("", r#"{"variant":"slayer"}"#).contains("--map opens"));
        assert!(refused("", r#"{"max_players":4}"#).contains("--map opens"));
        assert!(refused("", r#"{"map":"lockout","max_players":0}"#).contains("1 to 16"));
        assert!(refused("", r#"{"map":"lockout","max_players":17}"#).contains("1 to 16"));
        assert!(refused("", r#"{"map":"lockout","variant":"a\u0007b"}"#).contains("--variant"));
        assert!(refused("", r#"{"map":"lockout","variant":" "}"#).contains("--variant"));
        assert!(refused("", r#"{"base_port":80}"#).contains("--base-port"));
        assert!(refused("", r#"{"base_port":65530}"#).contains("--base-port"));
        // Bases whose seven ports reach the player's 3074-3080.
        for base in [3068, 3074, 3080] {
            let err = refused("", &format!(r#"{{"base_port":{base}}}"#));
            assert!(
                err.contains("the player's own game (UDP 3074-3080)"),
                "{err}"
            );
        }
        assert!(refused("", r#"{"socket":"/tmp/x"}"#).contains("unknown field"));
        // The environment is the run allowlist, as for any run.
        assert!(
            refused(r#","env":{"H2_XNET_ADDR":"1.2.3.4:5"}"#, "{}").contains("not a run variable")
        );
    }

    #[test]
    fn lab_games_keep_off_the_players_ports() {
        assert_eq!(player_ports(), 3074..=3080);
        assert_eq!(xnet_ports(LAB_BASE_PORT), 3174..=3180);
        assert!(!takes_player_ports(LAB_BASE_PORT));
        // The nearest bases on either side are allowed; one port closer
        // reaches the player's range.
        assert!(!takes_player_ports(3067));
        assert!(!takes_player_ports(3081));
        for base in 3068..=3080 {
            assert!(takes_player_ports(base), "{base}");
        }
        assert_eq!(xnet_ports(u16::MAX), u16::MAX..=u16::MAX);
        // Accepted as the request's base.
        let Request::Run(r) =
            run(r#"{"cmd":"run","name":"Join test","dedicated":{"base_port":3081}}"#).unwrap()
        else {
            panic!()
        };
        assert_eq!(r.dedicated.unwrap().base_port(), 3081);
    }

    /// An ordinary run serializes without the field, so an older host
    /// (which refuses unknown fields) still accepts it.
    #[test]
    fn a_request_without_a_dedicated_host_omits_the_field() {
        let v = serde_json::to_value(RunReq::default()).unwrap();
        assert!(v.get("dedicated").is_none());
        let v = serde_json::to_value(RunReq {
            dedicated: Some(Dedicated::default()),
            ..RunReq::default()
        })
        .unwrap();
        assert_eq!(v["dedicated"], serde_json::json!({"bots": false}));
    }

    #[test]
    fn a_bots_request_round_trips_and_is_validated() {
        let ok = |extra: &str| {
            run(&format!(
                r#"{{"cmd":"run","name":"B","bots":{{"count":7,"map":"lockout"}}{extra}}}"#
            ))
        };
        let Request::Run(r) = ok(r#","frames":900,"stats_from":100"#).unwrap() else {
            panic!()
        };
        assert_eq!(
            r.bots,
            Some(Bots {
                count: 7,
                map: "lockout".into()
            })
        );
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["bots"], serde_json::json!({"count":7,"map":"lockout"}));
        let mut wire = v.clone();
        wire["cmd"] = "run".into();
        let Request::Run(back) = parse(&wire.to_string()).unwrap() else {
            panic!()
        };
        assert_eq!(back, r);
        assert!(ok(r#","serve":true"#).is_ok());
        // Refusals.
        let bad = |bots: &str, extra: &str| {
            format!(
                "{:#}",
                run(&format!(r#"{{"cmd":"run","name":"B","bots":{bots}{extra}}}"#)).unwrap_err()
            )
        };
        assert!(bad(r#"{"count":0,"map":"lockout"}"#, "").contains("1 to 15"));
        assert!(bad(r#"{"count":16,"map":"lockout"}"#, "").contains("1 to 15"));
        assert!(bad(r#"{"count":3,"map":"lock out"}"#, "").contains("map name"));
        assert!(bad(r#"{"count":3,"map":""}"#, "").contains("map name"));
        assert!(bad(r#"{"count":3,"map":"lockout"}"#, r#","level":"zanzibar""#).contains("--level"));
        assert!(
            bad(r#"{"count":3,"map":"lockout"}"#, r#","dedicated":{}"#).contains("--dedicated")
        );
        assert!(bad(r#"{"count":3}"#, "").contains("map"));
        // An ordinary request omits the field for an older host.
        let v = serde_json::to_value(RunReq::default()).unwrap();
        assert!(v.get("bots").is_none());
    }

    fn buildtime_value() -> serde_json::Value {
        serde_json::json!({
            "cmd": "buildtime", "name": " edit loop ", "profile": "play",
            "arms": [
                {"label": "master", "rev": "master"},
                {"label": "split", "rev": "0123abc"},
            ],
            "cases": [
                {"name": "xr", "files": ["crates/a/x.rs", "crates/b/x.rs"], "anchor": "fn f() -> u8 {"},
            ],
        })
    }

    fn buildtime_error(edit: impl FnOnce(&mut serde_json::Value)) -> String {
        let mut v = buildtime_value();
        edit(&mut v);
        parse(&v.to_string()).unwrap_err().to_string()
    }

    #[test]
    fn a_buildtime_request_parses_and_checks_what_becomes_a_path_or_an_edit() {
        let Request::Buildtime(b) = parse(&buildtime_value().to_string()).unwrap() else { panic!() };
        assert_eq!(b.name, "edit loop");
        assert_eq!(b.arms.len(), 2);
        assert_eq!(b.cases[0].files.len(), 2);
        assert!(buildtime_error(|v| v["profile"] = "../x".into()).contains("profile"));
        assert!(buildtime_error(|v| v["arms"] = serde_json::json!([])).contains("1 to"));
        assert!(buildtime_error(|v| v["arms"][1]["label"] = "master".into()).contains("twice"));
        assert!(buildtime_error(|v| v["arms"][0]["rev"] = "--all".into()).contains("rev"));
        assert!(buildtime_error(|v| v["cases"][0]["files"] = serde_json::json!(["../etc/passwd"])).contains("case file"));
        assert!(buildtime_error(|v| v["cases"][0]["files"] = serde_json::json!(["/abs.rs"])).contains("case file"));
        assert!(buildtime_error(|v| v["cases"][0]["files"] = serde_json::json!([])).contains("names 1 to"));
        assert!(buildtime_error(|v| v["cases"][0]["anchor"] = "a\nb".into()).contains("anchor"));
        assert!(buildtime_error(|v| v["cases"][0]["anchor"] = "".into()).contains("anchor"));
        assert!(buildtime_error(|v| v["cases"][0]["name"] = "noop".into()).contains("taken"));
        assert!(buildtime_error(|v| v["extra"] = 1.into()).contains("unknown field"));
    }

    fn sim_value() -> serde_json::Value {
        serde_json::json!({
            "cmd": "sim", "name": " Lockout A/B ", "file": "m.toml",
            "files": {"m.toml": "map = 1"},
            "arms": [
                {"name": "on", "features": "impl.sim.native"},
                {"name": "off", "features": "-impl.sim.native"},
            ],
            "repeat": 3,
        })
    }

    /// The request with `edit` applied, as the host would parse it.
    fn sim_with(edit: impl FnOnce(&mut serde_json::Value)) -> Result<Request> {
        let mut v = sim_value();
        edit(&mut v);
        parse(&v.to_string())
    }

    fn sim_error(edit: impl FnOnce(&mut serde_json::Value)) -> String {
        sim_with(edit).unwrap_err().to_string()
    }

    #[test]
    fn a_sim_request_parses_and_trims_its_name() {
        let Request::Sim(s) = sim_with(|_| {}).unwrap() else { panic!() };
        assert_eq!(s.name, "Lockout A/B");
        assert_eq!(s.arms[1].features.as_deref(), Some("-impl.sim.native"));
        assert_eq!(s.repeat, 3);
        assert!(!s.batch && s.parallel.is_none());
        // Unset options are not sent, so the wire form stays small.
        let v = serde_json::to_value(&s).unwrap();
        assert!(v.get("parallel").is_none() && v.get("mem_limit").is_none());
    }

    #[test]
    fn a_sim_request_is_checked_before_a_job_exists() {
        use serde_json::json;
        assert!(sim_error(|v| v["repeat"] = json!(0)).contains("--repeat"));
        assert!(sim_error(|v| v["repeat"] = json!(101)).contains("--repeat"));
        assert!(sim_error(|v| v["parallel"] = json!(2)).contains("batch"));
        assert!(sim_error(|v| {
            v["batch"] = json!(true);
            v["parallel"] = json!(0);
        })
        .contains("--parallel"));
        assert!(sim_error(|v| v["env"] = json!({"H2_SIM": "/etc/x"})).contains("not a run variable"));
        assert!(sim_error(|v| v["build"] = json!({"features": ["x"]})).contains("unknown feature"));
        // Files are plain relative paths that exist in the upload.
        assert!(sim_error(|v| v["file"] = json!("../m.toml")).contains("must be 1-64"));
        assert!(sim_error(|v| v["file"] = json!("n.toml")).contains("not among"));
        assert!(
            sim_error(|v| v["files"] = json!({"m.toml": "x", "/etc/passwd": "y"}))
                .contains("must be 1-64")
        );
        assert!(
            sim_error(|v| v["files"] = json!({"m.toml": "x", "a/../b": "y"}))
                .contains("must be 1-64")
        );
        assert!(sim_error(|v| v["arms"][1]["name"] = json!("on")).contains("named twice"));
        assert!(sim_error(|v| v["arms"] = json!([])).contains("1 to 8 arms"));
        assert!(
            sim_error(|v| v["files"]["m.toml"] = json!("x".repeat(SIM_BYTES_MAX + 1)))
                .contains("MiB")
        );
        // The build's variables still need a rev, as for a run.
        assert!(
            sim_error(|v| v["build"] = json!({"env": {"H2_OPT": "2"}}))
                .contains("need a branch or commit")
        );
        sim_with(|v| {
            v["build"] = json!({"rev": "main", "env": {"H2_OPT": "2"}});
            v["env"] = json!({"H2_FEATURES": "x"});
        })
        .unwrap();
    }

    #[test]
    fn a_sim_requests_bot_data_is_plain_bots_files_under_a_cap() {
        use serde_json::json;
        let Request::Sim(s) = sim_with(|v| {
            v["data"] = json!({"bots/lockout.0.bots": "00ff", "bots/lockout.0.vis": "ab"});
        })
        .unwrap() else {
            panic!()
        };
        assert_eq!(s.data.len(), 2);
        for bad in [
            "lockout.0.bots",
            "bots/../x.bots",
            "bots/a/b.bots",
            "bots/lockout.0.exe",
            "/bots/x.bots",
            "bots/.hidden.bots",
        ] {
            let e = sim_error(|v| v["data"] = json!({ bad: "00" }));
            assert!(e.contains("sim data"), "{bad}: {e}");
        }
        assert!(sim_error(|v| v["data"] = json!({"bots/a.0.bots": "abc"})).contains("not hex"));
        let many: serde_json::Map<String, serde_json::Value> = (0..=SIM_DATA_FILES_MAX)
            .map(|i| (format!("bots/m{i}.0.bots"), json!("00")))
            .collect();
        assert!(sim_error(|v| v["data"] = many.into()).contains("sim data files"));
        let Request::Sim(mut s) = sim_with(|_| {}).unwrap() else { panic!() };
        s.data.insert("bots/a.0.bots".into(), "00".repeat(SIM_DATA_MAX + 1));
        let e = validate_sim(&s).unwrap_err().to_string();
        assert!(e.contains("sim data over 60 MiB"), "{e}");
    }

    #[test]
    fn a_sweep_takes_one_arm_no_repeat_and_allows_parallel() {
        use serde_json::json;
        let sweep = |v: &mut serde_json::Value| {
            v["sweep"] = json!(true);
            v["arms"] = json!([{"name": "default"}]);
            v["repeat"] = json!(1);
        };
        let Request::Sim(s) = sim_with(|v| {
            sweep(v);
            v["parallel"] = json!(3);
        })
        .unwrap() else {
            panic!()
        };
        assert!(s.sweep && !s.batch && s.parallel == Some(3));
        assert!(sim_error(|v| { sweep(v); v["repeat"] = json!(2); }).contains("--repeat"));
        assert!(sim_error(|v| {
            sweep(v);
            v["arms"] = json!([{"name": "a"}, {"name": "b"}]);
        })
        .contains("one arm"));
        assert!(sim_error(|v| { sweep(v); v["batch"] = json!(true); }).contains("not both"));
        // A match still refuses --parallel.
        assert!(sim_error(|v| v["parallel"] = json!(2)).contains("--parallel"));
    }

    fn bake_with(edit: impl FnOnce(&mut serde_json::Value)) -> Result<Request> {
        let mut v = serde_json::json!({
            "cmd": "bake",
            "name": "  Lightmaps all  ",
            "maps": ["05a_deltaapproach", "03a_oldmombasa"],
            "tier": "standard",
            "build": {"rev": "lab/master", "branch": "master"},
        });
        edit(&mut v);
        parse(&v.to_string())
    }

    #[test]
    fn a_bake_request_parses_and_trims_its_name() {
        let Request::Bake(b) = bake_with(|_| {}).unwrap() else { panic!() };
        assert_eq!(b.name, "Lightmaps all");
        assert_eq!(b.maps, ["05a_deltaapproach", "03a_oldmombasa"]);
        assert!(!b.all);
        assert_eq!(b.tier.as_deref(), Some("standard"));
        assert_eq!(b.build.rev.as_deref(), Some("lab/master"));
        let v = serde_json::to_value(&b).unwrap();
        assert!(v.get("mem_limit").is_none());
        let Request::Bake(b) = bake_with(|v| {
            v["maps"] = serde_json::json!([]);
            v["all"] = true.into();
            v["tier"] = serde_json::Value::Null;
            v["mem_limit"] = (24u64 << 30).into();
        })
        .unwrap() else {
            panic!()
        };
        assert!(b.all && b.maps.is_empty() && b.tier.is_none());
        assert_eq!(b.mem_limit, Some(24 << 30));
    }

    #[test]
    fn a_bake_request_is_checked_before_a_job_exists() {
        use serde_json::json;
        let error = |edit: fn(&mut serde_json::Value)| bake_with(edit).unwrap_err().to_string();
        assert!(error(|v| v["all"] = json!(true)).contains("--map MAP"));
        assert!(error(|v| v["maps"] = json!([])).contains("--map MAP"));
        assert!(error(|v| v["maps"] = json!(["../etc"])).contains("map name"));
        assert!(error(|v| v["maps"] = json!(["a30", "a30"])).contains("named twice"));
        assert!(error(|v| v["tier"] = json!("draft")).contains("standard, final"));
        assert!(error(|v| v["name"] = json!("  ")).contains("--name"));
        assert!(error(|v| v["build"]["rev"] = json!("--upload-pack=x")).contains("rev"));
        assert!(error(|v| v["data"] = json!("/tmp")).contains("unknown field"));
        let many: Vec<String> = (0..=BAKE_MAPS_MAX).map(|n| format!("m{n}")).collect();
        let e = bake_with(|v| v["maps"] = json!(many)).unwrap_err().to_string();
        assert!(e.contains("at most 128 maps"), "{e}");
    }
}
