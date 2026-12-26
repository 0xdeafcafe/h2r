//! Xbox Live public-entry overrides for Halo 2 retail XONLINES 5849.
//! Each Runtime owns one Hle. Locks are guest memory, then Live state, and
//! neither guard escapes an invocation. See docs/retail/live-boundary.md for the ABI.
#![deny(unsafe_code)]

pub mod account_setup;
pub use actor_net;
mod auto;
pub mod clankermatch;
mod client;
mod config;
mod feedback;
pub mod films;
pub mod game_variants;
mod invites;
pub mod join_resolver;
pub mod join_link;
pub mod maps;
pub mod map_variants;
pub mod mods;
pub mod playlist_variants;
mod messages;
mod mutes;
pub use client::{HostPublisher, Retry, ServerOptions, ServerStatus};
pub use messages::{ATTACHMENT_CAP, SUMMARY_SIZE};
pub mod entries;
#[cfg(all(unix, not(feature = "memory-sockets")))]
mod host;
// Winsock (host_windows.rs).
#[cfg(all(windows, not(feature = "memory-sockets")))]
#[path = "host_windows.rs"]
mod host;
// No sockets in the browser: the title's sockets live in memory, and the
// feature runs the same natively (docs/apps/web-runtime/web-runtime.md, "The network").
#[cfg(any(target_arch = "wasm32", feature = "memory-sockets"))]
#[path = "host_memory.rs"]
mod host;
// Its tests run on every host.
#[cfg(all(test, not(any(target_arch = "wasm32", feature = "memory-sockets"))))]
#[allow(dead_code)]
#[path = "host_memory.rs"]
mod host_memory;

mod matchmaking;
mod network;
mod network_config;
mod outbox;
pub mod platform;
pub mod signin;
pub use outbox::{
    BuiltMessage, MessageProperty, MessageRecipient, MessageSend, MessageSendKind, MessageUser,
    MessageValue, RecruitProperties,
};
mod browser;
pub use browser::{BrowserProbe, BrowserStatus};
mod qos;
mod qos_memory;
// Socket readiness is a host service (polling natively; none in the browser).
#[cfg_attr(target_arch = "wasm32", path = "socket_wait_web.rs")]
mod socket_wait;
mod sessions;
pub use sessions::{
    LocalSession, MapProbe, SessionAttribute, SessionAttributeValue, SessionSlots, SkullsProbe,
    Visibility, VisibilityProbe, ping_moved,
};
mod state;
pub use state::coop_activity;
pub mod tape;
mod stats;
pub use stats::{Stat, StatSpec, StatValue, StatWrite};
mod arbitration;
pub use arbitration::{Arbitration, ArbitrationRound};
mod storage_api;
mod teams;
pub mod traffic;
// The dedicated tunnel's WebSocket: tungstenite natively; in the browser the
// page's (`live_net::page`), read once a frame by `tunnel_page`, which is
// compiled natively too for its tests.
#[cfg_attr(target_arch = "wasm32", path = "tunnel_client_web.rs")]
pub mod tunnel_client;
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod tunnel_page;
pub use tunnel_client::{TunnelHandle, connect_tunnel};
pub use teams::{MEMBER_SIZE, TEAM_PROPERTIES_SIZE, TEAM_SIZE};
mod ui;
// WebRTC links to browser peers (docs/live/live-hle/webrtc-peers.md).
pub mod rtc;
pub use network_config::{COOP_PORT_OFFSET, NetworkConfig};

/// The 32 random bytes XNet's keys and nonces are drawn from on a host
/// with no system random source (the browser, from the page's
/// `crypto.getRandomValues`). Natively the system's are used and this
/// is not needed.
pub fn seed_random(seed: [u8; 32]) {
    network::seeded::seed(seed);
}
pub use config::{AccountsJson, ConfigError, LiveConfig, NEW_ACCOUNT_TAG, NEW_ACCOUNT_XUID};
use entries::{Entry, Operation};
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, GuestFault, TransferAbi};
pub use state::USER_SIZE;
use std::{
    net::SocketAddrV4,
    sync::{Arc, Mutex},
};

/// PhyGetLinkState's active / 100 Mbps / full-duplex mask, as exposed by the
/// existing kernel ConsoleConfig (the public link wrapper returns that mask).
pub const PHY_LINK: u32 = 0x0d;

pub mod status {
    pub const OK: u32 = 0;
    pub const INSUFFICIENT_BUFFER: u32 = 0x8007_007a;
    pub const STORAGE_FILE_NOT_FOUND: u32 = 0x8015_c004;
    pub const STORAGE_ACCESS_DENIED: u32 = 0x8015_c002;
    pub const STORAGE_INVALID_PATH: u32 = 0x8015_c008;
    pub const STORAGE_INVALID_FACILITY: u32 = 0x8015_c009;
    pub const FRIEND_NOT_FOUND: u32 = 0x8015_2008;
    pub const NO_ACCEPTED_INVITE: u32 = 0x8000_4005; // E_FAIL; S_FALSE would be an invite to Halo.
    pub const CANNOT_ACCESS_SERVICE: u32 = 0x8015_1001;
    pub const SERVERS_BUSY: u32 = 0x8015_1003;
    pub const CONNECTION_LOST: u32 = 0x8015_1004;
    /// The account needs attention on the dashboard: what a banned account
    /// gets (docs/retail/live-boundary.md, game result 2, dialog 0x27).
    pub const ACCOUNT_REQUIRES_MANAGEMENT: u32 = 0x8015_1200;
    pub const BUFFER_TOO_SMALL: u32 = 0x8015_0001;
    /// HLE's customer HRESULT for a terminal Live queue refusal.
    pub const REPLICATION_VERSION_MISMATCH: u32 = 0xa015_5100;
    pub const MATCH_INVALID_SESSION: u32 = 0x8015_5100;
    pub const MATCH_INVALID_DATA_TYPE: u32 = 0x8015_5102;
    pub const MATCH_INVALID_SEARCH: u32 = 0x8015_5105;
    pub const MATCH_INVALID_RESULT_COLUMN: u32 = 0x8015_510a;
    pub const MATCH_INVALID_STRING: u32 = 0x8015_510b;
    pub const MATCH_STRING_TOO_LONG: u32 = 0x8015_510c;
    pub const MATCH_BLOB_TOO_LONG: u32 = 0x8015_510d;
    pub const MESSAGE_MAX_DETAILS: u32 = 0x8015_5a08;
    pub const MESSAGE_INVALID_ID: u32 = 0x8015_5a01;
    pub const MESSAGE_DOWNLOAD_REQUIRED: u32 = 0x8015_5a02;
    pub const MESSAGE_PROPERTY_NOT_FOUND: u32 = 0x8015_5a03;
    pub const CONNECTED: u32 = 0x0015_10f0;
    pub const TASK_SUCCESS: u32 = 0x0015_00f0;
    pub const TASK_RESULTS_AVAILABLE: u32 = 0x0015_00f1;
    pub const SERVICE_TEMPORARILY_UNAVAILABLE: u32 = 0x8015_1102;
    pub const TEAM_NOT_FOUND: u32 = 0x8015_210b;
    pub const STAT_BAD_REQUEST: u32 = 0x8015_9001;
    pub const STAT_TOO_MANY_SPECS: u32 = 0x8015_9004;
    pub const STAT_TOO_MANY_STATS: u32 = 0x8015_9005;
    pub const STAT_PERMISSION_DENIED: u32 = 0x8015_9200;
    pub const RESULTS_UNAVAILABLE: u32 = 0x8015_0007;
    pub const STAT_USER_NOT_FOUND: u32 = 0x8015_9003;
    pub const QUERY_DATASET_NOT_FOUND: u32 = 0x8015_6109;
    pub const RUNNING_IDLE: u32 = 0x0015_00f2;
    pub const NO_NEW_CONTENT: u32 = 0x0015_3102;
    pub const USER_CHANGE_COMMIT: u32 = 0x0015_13f0;
    pub const USER_CHANGE_COMPLETE: u32 = 0x0015_13f1;
    pub const USER_CHANGE_FAILED: u32 = 0x8015_1300;
    pub const INVALID_ARGUMENT: u32 = 0x8007_0057;
    pub const NOT_INITIALIZED: u32 = 0x8015_0005;
    pub const NO_SESSION: u32 = 0x8015_0002;
    pub const NO_USER: u32 = 0x8015_0006;
    pub const OUT_OF_MEMORY: u32 = 0x8015_0008;
    pub const TASK_BUSY: u32 = 0x8015_0009;
    pub const INVALID_USER: u32 = 0x8015_1006;
    pub const SERVICE_NOT_REQUESTED: u32 = 0x8015_1100;
    pub const WSA_NOT_INITIALIZED: u32 = 10093;
    pub const WSA_INVALID_ARGUMENT: u32 = 10022;
    pub const WSA_VERSION: u32 = 10092;
    pub const WSA_NO_BUFFERS: u32 = 10055;
}

/// What a guest knows of its host's skulls ([`Hle::host_skulls`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostSkulls {
    /// No session joined: no key registered but this console's own.
    NotJoined,
    /// Joined `session`, whose advertisement was never read (a System Link
    /// game, or no server).
    Unknown { session: String },
    /// Joined `session`, whose host advertised `skulls` (empty for none);
    /// `refreshed` when read just now rather than at the join.
    Known {
        session: String,
        skulls: Vec<u8>,
        refreshed: bool,
    },
}

/// What a guest knows of its host's variant options
/// ([`Hle::host_variant_ext`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostVariantExt {
    /// No session joined.
    NotJoined,
    /// Joined `session`, whose advertisement was never read.
    Unknown { session: String },
    /// Joined `session`, whose host advertised `ext` (None: a host that
    /// sends none, an older build); `refreshed` when read just now.
    Known {
        session: String,
        ext: Option<live_proto::session::VariantExt>,
        refreshed: bool,
    },
}

/// What a guest knows of its host's Firefight match ([`Hle::host_firefight`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostFirefight {
    /// No session joined.
    NotJoined,
    /// Joined `session`, whose advertisement was never read.
    Unknown { session: String },
    /// Joined `session`, whose host advertised `firefight` (None: its next
    /// game is not Firefight); `refreshed` when read just now.
    Known {
        session: String,
        firefight: Option<live_proto::session::Firefight>,
        refreshed: bool,
    },
}

/// What a guest knows of its host's rules IR hash ([`Hle::host_rules`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostRules {
    /// No session joined.
    NotJoined,
    /// Joined `session`, whose advertisement was never read.
    Unknown { session: String },
    /// Joined `session`, whose host advertised `rules` (None: a host that
    /// sends none); `refreshed` when read just now.
    Known {
        session: String,
        rules: Option<String>,
        refreshed: bool,
    },
}

/// What a host knows of its players' builds ([`Hle::players_lacking`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lacking {
    /// Nothing known: not signed in to a server, or no answer in time; why.
    Unknown(&'static str),
    /// The gamertags of the players whose presence lacks the capability,
    /// in the order asked; empty when every player with a presence has it.
    Known(Vec<String>),
}

/// A friend, as the co-op screen's friends list shows them
/// ([`Hle::friends`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Friend {
    pub xuid: live_proto::Xuid,
    pub gamertag: String,
    pub online: bool,
    pub playing: bool,
    pub activity: Option<String>,
}

/// The session this console joined, as the server last described it
/// ([`Hle::joined`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Joined {
    /// No session joined: no key registered but this console's own.
    NotJoined,
    /// Joined `session`, whose advertisement was never read (a System Link
    /// game, or no server).
    Unknown { session: String },
    /// Joined it, and this is what its host advertised; `refreshed` when
    /// read just now rather than at the join.
    Known {
        session: Box<live_proto::session::Session>,
        refreshed: bool,
    },
}

impl Joined {
    /// The co-op campaign of the joined session, when it is one.
    pub fn campaign(&self) -> Option<&live_proto::session::Campaign> {
        match self {
            Joined::Known { session, .. } if session.advertisement.is_coop() => {
                session.advertisement.campaign.as_ref()
            }
            _ => None,
        }
    }
}

/// Read-only admission check installed for an external service with an editor
/// mount. A published editor map refuses sign-in until process exit.
pub type LogonMapCheck = Box<dyn Fn() -> u32 + Send>;

pub struct Hle {
    config: LiveConfig,
    state: Mutex<state::State>,
    network: network::Network,
    /// The session's machine tape, recording or replaying ([`tape`]).
    tape: std::sync::OnceLock<Arc<tape::Tape>>,
    /// The host-facing reads' requests in flight ([`client::Asked`]).
    asks: Asks,
    /// Asked before the title registers a co-op session's key, which is
    /// the retail join ([`Hle::set_join_gate`]).
    join_gate: Mutex<Option<JoinGate>>,
    /// Run each time a player logon completes ([`Hle::on_sign_in`]).
    sign_in_hooks: Mutex<Vec<SignInHook>>,
}
/// Run when a player's logon to the Live server completes, after the
/// HLE lets go of its state and of guest memory: it may call any [`Hle`]
/// read. It runs on the game thread, so it should hand long work to a
/// thread of its own.
pub type SignInHook = Arc<dyn Fn() + Send + Sync>;
/// Decides whether this console may join the co-op session `session` (hex
/// id) whose host advertised the campaign level: `Err` refuses the join
/// before the title's lobby admits this console. It runs with guest
/// memory held, so it must not wait on a long job or take guest memory.
pub type JoinGate =
    Arc<dyn Fn(&str, &live_proto::session::Campaign) -> Result<(), String> + Send + Sync>;
/// What `XNetRegisterKey` answers for a join [`JoinGate`] refused
/// (`WSAEACCES`).
const JOIN_REFUSED: u32 = 10013;
/// What [`Hle::joined`], [`Hle::my_game_types`],
/// [`Hle::fetch_preset_variant`] and [`Hle::players_lacking`] asked the
/// worker and have no answer to yet (the browser,
/// [`client::Waits::Poll`]), by what they asked.
#[derive(Default)]
struct Asks {
    /// The session id refreshed.
    joined: client::Asked<String>,
    game_types: client::Asked<()>,
    /// The game type's hash and the preset's name (none: its own variant).
    preset_variant: client::Asked<(String, Option<String>)>,
    map_variants: client::Asked<()>,
    /// The document's id.
    map_variant_doc: client::Asked<String>,
    /// The upload's body.
    map_variant_upload: client::Asked<String>,
    presence: client::Asked<()>,
    /// When [`Hle::tick`] last read the joined session ([`JOINED_FRESH`]).
    joined_read: Mutex<Option<timeline::host_clock::Instant>>,
}
/// How often [`Hle::tick`] reads the joined session again where reads
/// never wait (the browser), so a read at a game's start finds the host's
/// latest advertisement already in.
pub const JOINED_FRESH: std::time::Duration = std::time::Duration::from_millis(500);
impl Hle {
    /// Record every Live entry the guest calls onto `tape`, or answer them
    /// from it (a client film's replay, [`tape`]). Set once, before the
    /// guest runs; a second tape is refused.
    pub fn set_tape(&self, tape: Arc<tape::Tape>) -> Result<(), Arc<tape::Tape>> {
        self.tape.set(tape)
    }

    /// Sets (or clears) the gate asked before a co-op session's key is
    /// registered: the title's join of a session whose advertised campaign
    /// level this console cannot play fails with an error, so it is never
    /// admitted to that session's lobby. A session this console has not
    /// read, or that is not co-op, is not asked about.
    pub fn set_join_gate(&self, gate: Option<JoinGate>) {
        *self.join_gate.lock().unwrap_or_else(|e| e.into_inner()) = gate;
    }

    /// Runs `hook` each time a player's logon to the Live server
    /// completes (`XOnlineLogon`'s task answers connected; a machine logon
    /// is not a player's): the moment the reads that need a signed-in
    /// player (`my_game_types`, `my_map_variants`) can answer. Halo 2
    /// signs in from the main menu and signs out before it loads the menu
    /// again, so a read made at a menu load never finds a player.
    pub fn on_sign_in(&self, hook: SignInHook) {
        self.sign_in_hooks.lock().unwrap_or_else(|e| e.into_inner()).push(hook);
    }

    /// Runs the sign-in hooks; the state and guest memory are not held.
    fn signed_in(&self) {
        let hooks = self.sign_in_hooks.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for hook in hooks {
            hook();
        }
    }

    /// The refusal of joining the session `kid`, when a gate is set and
    /// refuses the co-op level it advertises. Never waits.
    pub fn join_refusal(&self, kid: [u8; 8]) -> Option<String> {
        let gate = self.join_gate.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        let id = live_proto::sign::hex(&kid);
        let seen = self.lock().seen()?;
        let campaign = {
            let seen = seen.lock().unwrap_or_else(|e| e.into_inner());
            let session = seen.get(&id)?;
            if !session.advertisement.is_coop() {
                return None;
            }
            session.advertisement.campaign.clone()?
        };
        gate(&id, &campaign).err()
    }

    pub fn tape(&self) -> Option<&Arc<tape::Tape>> {
        self.tape.get()
    }

    /// Whose game this console is in, for its film
    /// (docs/live/film/film-format.md, "The machine tape"): a client of a System Link or
    /// Live game another console hosts, its host, or local (no session, or
    /// co-op, whose machines each simulate every update). Never waits and
    /// takes no guest memory.
    pub fn film_role(&self) -> film::tape::Role {
        use film::tape::Role;
        if self.coop().is_some() {
            return Role::Local;
        }
        let keys = self.network.registered_keys();
        if keys.is_empty() {
            return Role::Local;
        }
        if self.network.hosts_registered_key(&keys) || self.hosted_session().is_some() {
            return Role::Host;
        }
        if self.archived_session() {
            Role::LiveClient
        } else {
            Role::SystemLinkClient
        }
    }

    /// Fixes the version used by Live QoS admission. Boot calls this once
    /// before starting the guest, with the version of its entity definitions.
    pub fn set_replication_version(&self, version: u16) {
        self.network.version.set(version);
    }

    pub fn film_address(&self) -> SocketAddrV4 {
        self.network.config.address
    }

    /// Loads account identities once; does not connect to the server. Disabled
    /// configuration never reads a file or queries host networking.
    pub fn new(config: LiveConfig) -> Result<Arc<Self>, ConfigError> {
        let address = if config.enabled {
            config::lan_address()
        } else {
            SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, 3074)
        };
        Self::with_address(config, address)
    }
    /// An explicit host endpoint, for embedding and deterministic tests.
    pub fn with_address(
        config: LiveConfig,
        address: SocketAddrV4,
    ) -> Result<Arc<Self>, ConfigError> {
        Self::with_network(config, NetworkConfig::new(address))
    }
    /// Explicit channel base and loopback discovery peers. No sockets bind until
    /// the guest calls bind or QosListen. The server URL remains service-only.
    pub fn with_network(
        config: LiveConfig,
        network: NetworkConfig,
    ) -> Result<Arc<Self>, ConfigError> {
        Self::with_server_options(config, network, ServerOptions::default())
    }
    /// Host HTTP timing, including the 30-second production heartbeat. The
    /// worker is started without making a request; logon initiates service I/O.
    pub fn with_server_options(
        config: LiveConfig,
        network: NetworkConfig,
        options: ServerOptions,
    ) -> Result<Arc<Self>, ConfigError> {
        network.validate().map_err(ConfigError::Network)?;
        if options.request_timeout.is_zero() || options.heartbeat_interval.is_zero() {
            return Err(ConfigError::Worker);
        }
        if options.publisher.is_some()
            && (!config.enabled
                || config.server_url.is_none()
                || config.accounts_path.is_some()
                || config.accounts_json.is_some()
                || config.offer_new_account)
        {
            return Err(ConfigError::HostCredential);
        }
        let address = network.address;
        let accounts = config.accounts()?;
        let version = qos::Version::default();
        let service = if config.enabled {
            config
                .server_url
                .as_ref()
                .map(|url| client::Service::start(url.clone(), options, version.clone()))
                .transpose()
                .map_err(|_| ConfigError::Worker)?
        } else {
            None
        };
        Ok(Arc::new(Self {
            state: Mutex::new(state::State::new(
                accounts,
                address,
                service,
                config.clone(),
            )),
            config,
            network: network::Network::new(network, version),
            tape: std::sync::OnceLock::new(),
            asks: Asks::default(),
            join_gate: Mutex::new(None),
            sign_in_hooks: Mutex::new(Vec::new()),
        }))
    }
    /// Once a frame, from a host whose Live worker has no thread of its
    /// own (the browser): lets the worker's heartbeat go when due, and
    /// takes what a dedicated host's tunnel received into the title's
    /// sockets (tunnel_client_web.rs) and what the WebRTC links received,
    /// and reads their signals when due (rtc/mod.rs). Natively it does
    /// nothing.
    ///
    /// Where reads never wait ([`client::Waits::Poll`]) it also reads the
    /// joined session every [`JOINED_FRESH`] ([`Hle::joined`], no wait):
    /// each read takes the answer to the one before and asks again, so the
    /// host's advertisement (its skulls, variant options, rules and
    /// Firefight match) is at most that old plus a round trip when the
    /// game's start reads it, which it cannot wait for there.
    pub fn tick(&self) {
        #[cfg(target_arch = "wasm32")]
        tunnel_client::pump();
        #[cfg(target_arch = "wasm32")]
        rtc::tick();
        let service = self.lock().service().cloned();
        if let Some(service) = service {
            service.tick();
        }
        let now = timeline::host_clock::Instant::now();
        if client::WAITS.keeps_unanswered() && due(&self.asks.joined_read, now, JOINED_FRESH) {
            let _ = self.joined(std::time::Duration::ZERO);
        }
    }
    /// Reads the accounts file again (after [`account_setup::save`]), so a
    /// new or recovered account is listed by `XOnlineGetUsers` and can sign
    /// in without a restart. Accounts signed in now stay signed in; the
    /// file is checked as at startup, and on an error nothing changes.
    /// Returns how many accounts there are. No guest memory access.
    pub fn reload_accounts(&self) -> Result<usize, ConfigError> {
        let accounts = self.config.accounts()?;
        let n = accounts.len();
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_accounts(accounts);
        Ok(n)
    }
    /// The account signed into Live on this controller, when it has a key.
    pub fn signed_in_account(&self, controller: u32) -> Option<(live_proto::Xuid, String)> {
        self.lock().signed_in_account(controller)
    }

    /// The in-game sign-in prompt, while a logon waits for a code
    /// ([`signin`]). Takes in a finished server call; no guest memory.
    pub fn signin(&self) -> Option<signin::Prompt> {
        self.lock().signin()
    }
    /// The controller whose prompt should open now: once per sign-in.
    pub fn take_signin_open(&self) -> Option<u32> {
        self.lock().take_signin_open()
    }
    /// The code the player typed; the check runs on its own thread.
    /// False when no code is being asked for.
    pub fn signin_submit(&self, code: &str) -> bool {
        self.lock().signin_submit(code)
    }
    /// Make the gamertag on the server, when the prompt offers that.
    pub fn signin_create(&self) -> bool {
        self.lock().signin_create()
    }
    /// Text typed on the game's keyboard for a new account's gamertag or
    /// invite; `None` when the keyboard was backed out of. False when no
    /// text is being asked for.
    pub fn signin_typed(&self, text: Option<&str>) -> bool {
        self.lock().signin_typed(text)
    }
    /// The player backed out: the waiting logon fails.
    pub fn signin_cancel(&self) {
        self.lock().signin_cancel()
    }
    /// The prompt closed; a finished sign-in is forgotten.
    pub fn signin_dismiss(&self) {
        self.lock().signin_dismiss()
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, state::State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_logon_map_check(&self, check: LogonMapCheck) {
        self.lock().logon_map_check = Some(check);
    }

    /// Serialize the start of a DVD reservation with external logon. The
    /// caller reserves its DVD source here, without acquiring guest memory.
    pub fn with_editor_reservation<T>(
        &self,
        reserve: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let state = self.lock();
        if state.logon_blocks_editor_map() {
            return Err("Sign out of Xbox Live before loading an editor map.".into());
        }
        let result = reserve();
        drop(state);
        result
    }

    /// Telemetry can call this after the server assigns a game ID; no I/O or
    /// guest memory access occurs on the caller's thread. None returns to online.
    pub fn set_game_id(&self, id: Option<&str>) -> Result<(), u32> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_game_id(id)
    }
    /// Who may find this console's hosted sessions in the server's lists and
    /// the custom games browser (docs/live/live-custom-games.md). Boot sets it from
    /// the `live.visibility` setting; open advertisements are updated at once.
    /// No guest memory access.
    pub fn set_session_visibility(&self, v: Visibility) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_session_visibility(v)
    }
    /// Where the title keeps its own party privacy: read (with guest memory
    /// already held) each time a lobby is advertised or updated, winning over
    /// the setting. Boot installs one that reads the squad session.
    pub fn set_visibility_probe(&self, probe: Option<VisibilityProbe>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_visibility_probe(probe)
    }
    /// Change the next Live custom browser search, preserving other title searches.
    pub fn set_browser_filters(&self, filters: live_proto::session::BrowserFilters) {
        self.lock().set_browser_filters(filters);
    }
    /// The last match count and whether the server supports browser filters,
    /// sampled by the browser footer without copying the variant names.
    pub fn browser_result(&self) -> (Option<usize>, Option<bool>) {
        self.lock().browser_result()
    }
    /// The last completed search for the current filters and its variant choices.
    pub fn browser_status(&self) -> BrowserStatus {
        self.lock().browser_status()
    }
    /// Collect the host's multiplayer browser metadata while the title advertises.
    pub fn set_browser_probe(&self, probe: BrowserProbe) {
        self.lock().set_browser_probe(probe);
    }
    /// Refresh discovery metadata after lobby selections change, even if
    /// the title has no new matchmaking attributes to send.
    pub fn lobby_browser_changed(&self, guest: &runtime::Guest) {
        self.lock().lobby_browser_changed(guest);
    }
    /// Lets advertisements name the host's selected map
    /// (`NewSession.map_id`, docs/formats/content/maps.md §5). Without it they name none.
    pub fn set_map_probe(&self, probe: Option<MapProbe>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_map_probe(probe)
    }
    /// The title has changed the map selected in its multiplayer lobby.
    pub fn lobby_map_changed(&self, guest: &runtime::Guest) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .lobby_map_changed(guest);
    }
    /// The host's multiplayer skulls (docs/extensions/game/skulls.md "In multiplayer"):
    /// advertisements carry them from now, and open ones are updated at
    /// once. No guest memory access.
    pub fn set_session_skulls(&self, skulls: Option<Vec<u8>>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_session_skulls(skulls)
    }
    /// Lets each advertisement and update the game makes read the host's
    /// skulls afresh (docs/extensions/game/skulls.md "In multiplayer"); called with guest
    /// memory held, so it must take no lock guest memory may come after.
    pub fn set_skulls_probe(&self, probe: Option<SkullsProbe>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_skulls_probe(probe)
    }
    /// The session this console joined, asked of the server again (waiting
    /// at most `wait`), else as last read (the search, find or invite that
    /// led to the join). Call with no guest memory held; it never takes
    /// guest memory. In the browser it never waits: a later call takes the
    /// refresh's answer ([`client::Waits::Poll`]).
    pub fn joined(&self, wait: std::time::Duration) -> Joined {
        let keys = self.network.registered_keys();
        let (id, seen) = {
            let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(id) = s.joined_session(&keys) else {
                return Joined::NotJoined;
            };
            (id, s.seen())
        };
        let refreshed = self
            .asks
            .joined
            .answer(id.clone(), wait, || self.lock().refresh_session(&id).ok_or(()))
            .ok()
            .flatten()
            .is_some_and(|r| r.is_ok());
        let known = seen.and_then(|m| {
            m.lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&id)
                .cloned()
        });
        match known {
            Some(session) => Joined::Known {
                session: Box::new(session),
                refreshed,
            },
            None => Joined::Unknown { session: id },
        }
    }
    /// The playlist (hopper descriptor index, as game records name it) and
    /// Live session id (16 hex digits) of the game about to start, for its
    /// record (docs/live/live-hle/live-matchmaking.md §8.3, §8.4): the dedicated
    /// match, this console's advertisement when it hosts, or a joined session.
    /// `None` for a custom game or when nothing says. Never waits and never
    /// takes guest memory, so the game-start hook may call it.
    pub fn matchmade(&self) -> Option<(u32, String)> {
        let keys = self.network.registered_keys();
        self.lock().matchmade(&keys)
    }
    /// Whether this match has a Live session whose host supplies the library film.
    /// A System Link peer also registers a key, but has no Live advertisement.
    pub fn archived_session(&self) -> bool {
        let keys = self.network.registered_keys();
        self.lock().archived_session(&keys)
    }
    /// Whether Live assigned frame uploads to the host for this match alone.
    /// The uploader reads it when it latches the published session ID.
    pub fn frames_from_host(&self, session_id: &str) -> bool {
        self.lock().frames_from_host(session_id)
    }
    /// Map Pack availability, host progress and replication refusals for matchmaking.
    pub fn matchmaking_status(&self) -> Option<String> {
        self.lock().matchmaking_status().map(str::to_owned)
    }
    /// The mounted console has the original Multiplayer Map Pack installed.
    pub fn has_map_pack(&self) -> bool {
        self.lock().has_map_pack()
    }
    /// Only a queue assignment for this console's hosted lobby may use an
    /// add-on entry in the guest's weighted map picker.
    pub fn allow_hopper_addons(&self, hopper: u32) -> bool {
        self.lock().allow_hopper_addons(hopper)
    }
    /// The entries of `hopper` that play a map variant and where each stands
    /// here, as last read: a search or a join reads them. Asks the server
    /// nothing.
    pub fn playlist_variants(&self, hopper: u32) -> playlist_variants::Known {
        self.lock().playlist_variants(hopper)
    }
    /// The clanker hoppers the server served last (docs/live/bots/bots.md §8):
    /// the playlists the Clankermatch row lists and OptiMatch does not.
    /// Never waits.
    pub fn clanker_hoppers(&self) -> clankermatch::ClankerHoppers {
        self.lock().clanker_hoppers()
    }
    /// Asks the server for its clanker hoppers again (also asked at each
    /// logon). Returns at once.
    pub fn refresh_clanker_hoppers(&self) -> Result<(), String> {
        self.lock().refresh_clanker_hoppers()
    }
    /// The hosted session (hex) and its hopper's mark while this console
    /// hosts a clanker hopper's lobby: a Clankermatch, whose bots the host
    /// adds (§8.4). Never waits.
    pub fn clanker_hosted(&self) -> Option<(String, clankermatch::ClankerHopper)> {
        self.lock().clanker_hosted()
    }
    /// The Live session this console hosts (16 lowercase hex digits),
    /// while its advertisement stands. Never waits on the server.
    pub fn hosted_session(&self) -> Option<String> {
        self.lock().hosted_session()
    }
    /// The hosted session a bot roster poll names.
    pub fn bot_roster_hosted_session(&self) -> Option<String> {
        self.hosted_session()
    }
    /// The hosted session a pending dedicated lobby request names.
    pub fn lobby_hosted_session(&self) -> Option<String> {
        self.lock().hosted_session()
    }
    /// Whether the dedicated host's specific advertisement still exists. A
    /// different lobby can already be current when retail finishes closing.
    pub fn hosts_session(&self, id: &str) -> bool {
        self.local_sessions()
            .iter()
            .any(|session| live_proto::sign::hex(&session.id) == id)
    }
    /// Asks the server for a bot roster for this console's session
    /// (`POST /v1/games/bots` with a `games.write` token, docs/live/bots/bots.md
    /// §9.1). Returns at once; `done` is called on the Live worker with the
    /// roster, already [`live_proto::bots::Roster::check`]ed, or why there
    /// is none. A later roster for the same session replaces this one.
    pub fn roster_bots(
        &self,
        request: live_proto::bots::RosterRequest,
        done: Box<dyn FnOnce(Result<live_proto::bots::Roster, String>) + Send>,
    ) -> Result<(), String> {
        self.lock().roster_bots(request, done)
    }
    /// Queues a remote or recent Clanker lookup. A queued lookup calls
    /// `done` with its result on the Live worker. A lookup that cannot
    /// be queued returns its status immediately.
    pub fn bot_card(
        &self,
        xuid: live_proto::Xuid,
        done: Box<dyn FnOnce(Result<live_proto::bots::PlayerCard, u32>) + Send>,
    ) -> Result<(), u32> {
        self.lock().bot_card(xuid, done)
    }
    /// Whether the guest has a signed-in player who can read the mod list.
    /// Makes no request and never touches guest memory.
    pub fn check_mod_list(&self) -> Result<(), mods::ModsError> {
        self.lock().check_mod_list()
    }
    /// A page of the mod repository, newest pack first (`GET /v1/mod-packs`
    /// with a `read` token, docs/formats/content/maps.md §5 "Mod downloads"). Returns
    /// at once; `done` is called on the Live worker with the page, or why
    /// there is none. Never touches guest memory.
    pub fn mod_list(
        &self,
        limit: u32,
        cursor: Option<String>,
        done: mods::ListDone,
    ) -> Result<(), mods::ModsError> {
        self.lock().mod_list(limit, cursor, done)
    }
    /// Downloads and installs published map `id` into `<data>/maps`
    /// through the map gate (the join's checks: the disc's base, every
    /// layer's SHA-256, `active.toml`), on a thread of its own. Returns at
    /// once; `progress` is told the bytes written and the bytes in all,
    /// `done` the package directory or why not.
    pub fn install_mod(
        &self,
        id: content::MapId,
        progress: mods::Progress,
        done: mods::InstallDone,
    ) -> Result<(), mods::ModsError> {
        self.lock().install_mod(id, progress, done)
    }
    /// The joined host's skulls from the last cached advertisement.
    /// Reads the Live cache without requesting a refresh.
    pub fn cached_host_skulls(&self) -> Option<Vec<u8>> {
        let keys = self.network.registered_keys();
        self.lock().cached_host_skulls(&keys)
    }
    /// What the host of the session this console joined advertised as its
    /// skulls: [`Hle::joined`]'s answer, for the skulls.
    pub fn host_skulls(&self, wait: std::time::Duration) -> HostSkulls {
        match self.joined(wait) {
            Joined::NotJoined => HostSkulls::NotJoined,
            Joined::Unknown { session } => HostSkulls::Unknown { session },
            Joined::Known { session, refreshed } => HostSkulls::Known {
                session: session.session_id.clone(),
                skulls: session.advertisement.skulls.clone().unwrap_or_default(),
                refreshed,
            },
        }
    }
    /// What the host of the session this console joined advertised as its
    /// variant options for the next game: [`Hle::joined`]'s answer.
    pub fn host_variant_ext(&self, wait: std::time::Duration) -> HostVariantExt {
        match self.joined(wait) {
            Joined::NotJoined => HostVariantExt::NotJoined,
            Joined::Unknown { session } => HostVariantExt::Unknown { session },
            Joined::Known { session, refreshed } => HostVariantExt::Known {
                session: session.session_id.clone(),
                ext: session.advertisement.variant_ext.clone(),
                refreshed,
            },
        }
    }
    /// What the host of the session this console joined advertised as the
    /// Firefight match of its next game (docs/formats/firefight/firefight.md, "Live"):
    /// [`Hle::joined`]'s answer.
    pub fn host_firefight(&self, wait: std::time::Duration) -> HostFirefight {
        match self.joined(wait) {
            Joined::NotJoined => HostFirefight::NotJoined,
            Joined::Unknown { session } => HostFirefight::Unknown { session },
            Joined::Known { session, refreshed } => HostFirefight::Known {
                session: session.session_id.clone(),
                firefight: session.advertisement.firefight.clone(),
                refreshed,
            },
        }
    }
    /// The first signed-in account's Live game types with their presets'
    /// names, newest first, from `GET /v1/game-types?author=<xuid>` (its
    /// unlisted ones too: the token names the author). Waits at most
    /// `wait`; never takes guest memory, so call it off the game thread. In
    /// the browser it never waits: `Timeout` until a later call takes the
    /// answer ([`client::Waits::Poll`]).
    pub fn my_game_types(
        &self,
        wait: std::time::Duration,
    ) -> Result<Vec<live_proto::rules::ScriptSummary>, game_variants::FetchError> {
        use game_variants::FetchError;
        let answer = self.asks.game_types.answer((), wait, || self.lock().game_types())?;
        match answer {
            Some(Ok(client::Reply::GameTypes(v))) => Ok(v),
            Some(Ok(_)) => Err(FetchError::Server("not a game type list".into())),
            Some(Err(code)) => Err(FetchError::Server(format!("{code:#010x}"))),
            None => Err(FetchError::Timeout(wait.as_millis())),
        }
    }
    /// Preset `name` of game type `hash` as a whole `.h2variant` file, from
    /// `GET /v1/game-types/{hash}/presets/{name}/h2variant`, or with no name
    /// the game type's own variant (`GET /v1/game-types/{hash}/h2variant`),
    /// as the server sent it: the caller reads and checks it. `NotFound`
    /// when the game type or the preset is gone. Waits as [`Hle::my_game_types`] does.
    pub fn fetch_preset_variant(
        &self,
        hash: &str,
        name: Option<&str>,
        wait: std::time::Duration,
    ) -> Result<Vec<u8>, game_variants::FetchError> {
        use game_variants::FetchError;
        if !game_variants::valid_hash(hash) {
            return Err(FetchError::BadHash(hash.to_owned()));
        }
        let key = (hash.to_owned(), name.map(str::to_owned));
        let answer = self
            .asks
            .preset_variant
            .answer(key, wait, || self.lock().preset_variant(hash, name))?;
        match answer {
            Some(Ok(client::Reply::PresetVariant(r))) => r,
            Some(Ok(_)) => Err(FetchError::Server("not a preset file".into())),
            Some(Err(code)) => Err(FetchError::Server(format!("{code:#010x}"))),
            None => Err(FetchError::Timeout(wait.as_millis())),
        }
    }
    /// The first signed-in account's Live map variants, from
    /// `GET /v1/accounts/{xuid}/map-variants`. Waits at most `wait`; never
    /// takes guest memory. In the browser it never waits, as
    /// [`Hle::my_game_types`].
    pub fn my_map_variants(
        &self,
        wait: std::time::Duration,
    ) -> Result<Vec<map_variants::LiveMapVariant>, game_variants::FetchError> {
        use game_variants::FetchError;
        let answer = self.asks.map_variants.answer((), wait, || self.lock().map_variants())?;
        match answer {
            Some(Ok(client::Reply::MapVariants(v))) => Ok(v),
            Some(Ok(_)) => Err(FetchError::Server("not a map variant list".into())),
            Some(Err(code)) => Err(FetchError::Server(format!("{code:#010x}"))),
            None => Err(FetchError::Timeout(wait.as_millis())),
        }
    }
    /// A map variant's document by its id (64 lowercase hex digits), as
    /// the server sent it: the caller validates it. Waits as
    /// [`Hle::my_map_variants`] does.
    pub fn fetch_map_variant(
        &self,
        id: &str,
        wait: std::time::Duration,
    ) -> Result<Vec<u8>, game_variants::FetchError> {
        use game_variants::FetchError;
        if !game_variants::valid_hash(id) {
            return Err(FetchError::BadHash(id.to_owned()));
        }
        let answer = self
            .asks
            .map_variant_doc
            .answer(id.to_owned(), wait, || self.lock().map_variant_doc(id))?;
        match answer {
            Some(Ok(client::Reply::MapVariantDoc(r))) => r,
            Some(Ok(_)) => Err(FetchError::Server("not a map variant".into())),
            Some(Err(code)) => Err(FetchError::Server(format!("{code:#010x}"))),
            None => Err(FetchError::Timeout(wait.as_millis())),
        }
    }
    /// Publishes the map variant whose canonical document is `document` in
    /// the first signed-in account's list (`POST /v1/map-variants`). One Live
    /// already lists answers as it is. Waits as [`Hle::my_map_variants`] does.
    pub fn upload_map_variant(
        &self,
        document: &str,
        wait: std::time::Duration,
    ) -> Result<map_variants::LiveMapVariant, game_variants::FetchError> {
        self.publish_map_variant(document, None, wait)
    }
    /// Publishes the document `id` for the members of the player's lobby, in
    /// nobody else's list. One Live already has is left as it is. A server
    /// that lists it all the same is told to delete it, and the answer is
    /// `FetchError::Listed`. Waits as [`Hle::my_map_variants`] does.
    pub fn share_map_variant(
        &self,
        id: &str,
        document: &str,
        wait: std::time::Duration,
    ) -> Result<map_variants::LiveMapVariant, game_variants::FetchError> {
        if !game_variants::valid_hash(id) {
            return Err(game_variants::FetchError::BadHash(id.to_owned()));
        }
        self.publish_map_variant(document, Some(id), wait)
    }
    fn publish_map_variant(
        &self,
        document: &str,
        private: Option<&str>,
        wait: std::time::Duration,
    ) -> Result<map_variants::LiveMapVariant, game_variants::FetchError> {
        use game_variants::FetchError;
        let body = map_variants::upload_body(document, private.is_some());
        let answer = self
            .asks
            .map_variant_upload
            .answer(body.clone(), wait, || self.lock().upload_map_variant(&body, private))?;
        match answer {
            Some(Ok(client::Reply::MapVariantUploaded(r))) => r,
            Some(Ok(_)) => Err(FetchError::Server("not a map variant".into())),
            Some(Err(code)) => Err(FetchError::Server(format!("{code:#010x}"))),
            None => Err(FetchError::Timeout(wait.as_millis())),
        }
    }
    /// Whether a player is signed in to a Live server that can take an
    /// upload.
    pub fn can_upload(&self) -> bool {
        self.lock().online()
    }
    /// What the host of the session this console joined advertised as the
    /// SHA-256 of its rules IR blob: [`Hle::joined`]'s answer.
    pub fn host_rules(&self, wait: std::time::Duration) -> HostRules {
        match self.joined(wait) {
            Joined::NotJoined => HostRules::NotJoined,
            Joined::Unknown { session } => HostRules::Unknown { session },
            Joined::Known { session, refreshed } => HostRules::Known {
                session: session.session_id.clone(),
                rules: session.advertisement.rules.clone(),
                refreshed,
            },
        }
    }
    /// Which of `xuids` (the players of this console's game: the session's
    /// roster, or the game's own player list) are on a build without
    /// `capability`, from their presence ([`live_proto::lacking`]). Waits at
    /// most `wait` for the server; call with no guest memory held, it never
    /// takes guest memory. A player with no presence (a bot) is not named.
    /// In the browser it never waits: a later call takes the read's answer
    /// ([`client::Waits::Poll`]).
    pub fn players_lacking(
        &self,
        capability: &str,
        xuids: &[live_proto::Xuid],
        wait: std::time::Duration,
    ) -> Lacking {
        if xuids.is_empty() {
            return Lacking::Known(Vec::new());
        }
        let answer = self.asks.presence.answer((), wait, || self.lock().read_presence().ok_or(()));
        let Ok(answer) = answer else {
            return Lacking::Unknown("not signed in to a Live server");
        };
        match answer {
            Some(Ok(client::Reply::Presence(all))) => Lacking::Known(
                live_proto::lacking(capability, xuids, &all)
                    .iter()
                    .map(|p| p.gamertag.as_str().to_string())
                    .collect(),
            ),
            Some(_) => Lacking::Unknown("the server's presence read failed"),
            None => Lacking::Unknown("the server did not answer in time"),
        }
    }
    /// The final setting returned to the game after a Live request (including
    /// any retries).
    pub fn game_setting<const N: usize>(
        &self,
        _name: &'static str,
        _args: &[u32],
        get: impl FnOnce() -> Option<[u8; N]>,
    ) -> Option<[u8; N]> {
        get()
    }
    /// The host's variant options for the game it starts (docs/game/
    /// game-options.md section 3): advertisements carry them from now, and
    /// open ones are updated at once. No guest memory access.
    pub fn set_session_variant_ext(&self, ext: Option<live_proto::session::VariantExt>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_session_variant_ext(ext)
    }
    /// The Firefight match of the game the host starts (docs/game/
    /// firefight.md, "Live"), or None when it is not Firefight:
    /// advertisements carry it from now, and open ones are updated at once
    /// (cleared for None). No guest memory access.
    pub fn set_session_firefight(&self, firefight: Option<live_proto::session::Firefight>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_session_firefight(firefight)
    }
    /// The host's rules IR hash (64 lowercase hex digits) for the game it
    /// starts: advertisements carry it from now, and open ones are updated
    /// at once. No guest memory access.
    pub fn set_session_rules(&self, rules: Option<String>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_session_rules(rules)
    }
    /// The bots (server accounts) in this console's hosted game, beside
    /// its signed-in users: the Live session their roster is for
    /// (`session`, hex) is told of them as players
    /// (`PlayerJoined`/`PlayerLeft`), so it counts every player in the
    /// game; the other sessions it hosts (a Clankermatch's party lobby)
    /// only of its users. Host-made bots are left out. No guest memory
    /// access.
    pub fn set_session_players(&self, session: Option<&str>, bots: Vec<live_proto::Xuid>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_session_players(session, bots)
    }
    /// Arms (Some) or leaves (None) a co-op campaign on this console's lobby
    /// (docs/live/coop/live-coop.md, "Co-op over Live"): its advertisements become
    /// `coop` sessions naming the campaign, friends-only unless the host
    /// made them invite-only, carrying the host's campaign `skulls`
    /// (engine indices) in place of the multiplayer ones, and presence says
    /// "Co-op: <level>". Open advertisements are updated at once. No guest
    /// memory access.
    pub fn set_coop(
        &self,
        campaign: Option<live_proto::session::Campaign>,
        skulls: Option<Vec<u8>>,
    ) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_coop(campaign, skulls)
    }
    /// Marks (`true`) or unmarks this console's open advertisements as a
    /// Forge-mode lobby's (`flags: "forge"`, docs/extensions/forge/forge-design.md):
    /// a shared Forge session's machines may use the co-op relay. A
    /// co-op campaign armed with [`Hle::set_coop`] keeps its own flag.
    /// No guest memory access.
    pub fn set_forge(&self, on: bool) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_forge(on)
    }
    /// Marks this console's sessions, open and new, as a lobby's in FORGE
    /// (docs/extensions/game/party-lobby.md, "Other machines"), beside
    /// [`Hle::set_forge`]'s shared Forge session: either says
    /// `flags: "forge"`. Returns at once; an unchanged lobby sends nothing.
    /// No guest memory access.
    pub fn set_forge_lobby(&self, on: bool) {
        self.lock().set_forge_lobby(on)
    }
    /// Whether the session this console joined is a Forge lobby's, from the
    /// last cached advertisement. Reads the Live cache without requesting a
    /// refresh; false when no joined session is cached.
    pub fn cached_host_forge(&self) -> bool {
        let keys = self.network.registered_keys();
        self.lock().cached_host_forge(&keys)
    }
    /// The co-op relay of `session` (docs/live/live-server/api/live-api.md, "Co-op relay"):
    /// its WebSocket URL and the bearer token for its upgrade, or why this
    /// console cannot serve one. Asks the Live worker (which mints the
    /// token itself; nothing is sent to the server), waits up to `wait`
    /// for its answer, and holds no state lock while it waits and no guest
    /// memory at all.
    pub fn coop_relay(
        &self,
        session: &str,
        wait: std::time::Duration,
    ) -> Option<Result<(String, String), u32>> {
        let pending = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.take_relay_ask(session)
        };
        let Some(pending) = pending else {
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .ask_relay(session);
            return None;
        };
        let Some(answer) = pending.wait(wait) else {
            // The browser's read never waits: the ask stays for a later
            // call to take its answer (client::Waits::Poll).
            if client::WAITS.keeps_unanswered() {
                self.lock().keep_relay_ask(session, pending);
            }
            return None;
        };
        Some(match answer {
            Ok(client::Reply::CoopRelay(answer)) => answer,
            Ok(_) => Err(status::TASK_BUSY),
            Err(e) => Err(e),
        })
    }
    /// Co-op ping, the guest's side (docs/live/coop/live-coop.md, "Ping"): one
    /// ping to the host's QoS responder (its XNet endpoint's port + 2),
    /// carrying `report`, our last round trip, for the host to show. The
    /// round trip in ms, None when no echo came back within `timeout`.
    /// Blocks up to `timeout` with no lock held.
    pub fn ping_host(
        &self,
        host: std::net::SocketAddrV4,
        report: Option<u16>,
        timeout: std::time::Duration,
    ) -> Option<u16> {
        let qos = std::net::SocketAddrV4::new(*host.ip(), host.port().wrapping_add(2));
        qos::ping(qos, report.unwrap_or(0), timeout).map(qos::round_trip_ms)
    }
    /// Co-op ping, the host's side: keeps the QoS responder up (it answers
    /// the guest's pings), and returns the slowest round trip a guest
    /// reported in the last `fresh`.
    /// The browser is never a QoS responder (it has no UDP), so there it
    /// only reads what was reported: nothing.
    pub fn guest_ping(&self, fresh: std::time::Duration) -> Option<u16> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(e) = self.network.ensure_responder() {
            eprintln!("live: co-op ping: the QoS responder did not start: {e}");
        }
        self.network
            .reported_pings(fresh)
            .into_iter()
            .map(|(_, ms)| ms)
            .max()
    }
    /// A co-op host's round trip to its guest, for its sessions (None: no
    /// guest). No guest memory access.
    pub fn set_coop_ping(&self, ms: Option<u16>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_coop_ping(ms)
    }
    /// This console's own co-op channel endpoint: the XNet base port plus
    /// `coop::link::COOP_PORT_OFFSET` (`live_hle::NetworkConfig`). The
    /// co-op transport binds it itself; no guest memory access.
    pub fn coop_endpoint(&self) -> std::net::SocketAddrV4 {
        self.network.config.coop_endpoint()
    }
    /// The co-op channel endpoints of the other machines in this console's
    /// XNet ([`Network::coop_endpoints`]): the guests of a co-op host, the
    /// host of a guest. No guest memory access.
    pub fn coop_endpoints(&self) -> Vec<std::net::SocketAddrV4> {
        self.network.coop_endpoints()
    }
    /// The co-op campaign armed with [`Hle::set_coop`], if any.
    pub fn coop(&self) -> Option<live_proto::session::Campaign> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).coop()
    }
    /// Announce changes to the signed-in profiles, in controller order.
    pub fn sync_player_looks(&self, looks: [Option<(live_proto::Xuid, live_proto::PlayerLook)>; 4]) {
        self.lock().sync_player_looks(looks);
    }

    /// Last look read with the friends list for a signed-in controller.
    pub fn friend_look(&self, user: live_proto::Xuid) -> Option<live_proto::PlayerLook> {
        self.lock().friend_look(user)
    }

    /// Presence's activity in words; None clears it. No guest memory access.
    pub fn set_activity(&self, activity: Option<&str>) -> Result<(), u32> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_activity(activity)
    }
    pub fn activity(&self) -> Option<String> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .activity()
            .map(str::to_owned)
    }
    /// Controller `controller`'s friends as last read, online first; asks
    /// the server again in the background. No guest memory access.
    pub fn friends(&self, controller: usize) -> Vec<Friend> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .friend_list(controller)
    }
    /// Sends `to` a game invitation to this console's advertised lobby from
    /// controller `controller`'s player; the session id on success. No
    /// guest memory access.
    pub fn invite_to_lobby(&self, controller: usize, to: live_proto::Xuid) -> Result<String, u32> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .invite_to_lobby(controller, to)
    }
    /// Co-op test automation in place of `H2_COOP_AUTO_INVITE` and
    /// `H2_COOP_AUTO_ACCEPT` (read when the Hle is made): `invite` is a
    /// comma-separated list of gamertags this console invites to its
    /// advertised lobby, `accept_from` the host whose invitation it accepts.
    pub fn set_coop_auto(&self, invite: Option<&str>, accept_from: Option<&str>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_auto(crate::auto::Auto::from_values(invite, accept_from));
    }
    /// Publish the active host squad's actual capacity for lobbies whose
    /// title advertisement omits the slot counts.
    pub fn sync_squad_slots(&self, slots: SessionSlots) {
        self.lock().sync_squad_slots(slots);
    }

    /// The signed-in player on controller `controller`, 0 for none.
    pub fn user(&self, controller: usize) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .user(controller)
    }
    pub fn session_visibility(&self) -> Visibility {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .session_visibility()
    }
    pub fn server_status(&self) -> ServerStatus {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .server_status()
    }
    /// The arbitration registrations and reports the game made, oldest
    /// first (docs/live/live-hle/live-matchmaking.md §8.3). Kept here only.
    pub fn arbitration(&self) -> Vec<Arbitration> {
        self.lock().arbitration.snapshot()
    }
    /// Accepted local stat writes, with no guest pointers or account keys.
    pub fn stat_writes(&self) -> Vec<StatWrite> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .stat_writes()
    }
    /// Transfer captured writes to a future server-event forwarder.
    pub fn drain_stat_writes(&self) -> Vec<StatWrite> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain_stat_writes()
    }
    /// Locally accepted outgoing messages, with owned properties/recipients.
    pub fn message_sends(&self) -> Vec<MessageSend> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .message_sends()
    }
    /// Transfer captures to a future server-event forwarder without reusing IDs.
    pub fn drain_message_sends(&self) -> Vec<MessageSend> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain_message_sends()
    }
    /// Local advertisements, with owned attributes and no exchange keys.
    pub fn local_sessions(&self) -> Vec<LocalSession> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .local_sessions()
    }
    pub fn local_teams(&self) -> live_proto::team::Store {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .local_teams()
    }
    /// Trusted host-side seam for properties whose SDK thunk is not linked.
    pub fn local_team_action(
        &self,
        actor: u64,
        action: &live_proto::team::Action,
    ) -> Result<(), live_proto::team::TeamError> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .local_team_action(actor, action)
    }
    /// Interrupt a host tick wait on inbound XNet traffic. Leaves all
    /// reads, guest timeouts and readiness reporting to the game.
    pub fn wait_for_network_input(&self, timeout: std::time::Duration) -> bool {
        self.network.wait_for_input(timeout)
    }

    pub fn network_config(&self) -> &NetworkConfig {
        &self.network.config
    }
    pub fn config(&self) -> &LiveConfig {
        &self.config
    }
}

pub struct Registration {
    pub installed: Vec<Entry>,
}
#[derive(Debug, thiserror::Error)]
#[error("Live override already registered at {0:#010x}")]
pub struct RegisterError(pub u32);

/// Install the entire named boundary, including explicit stops. Like XAPI and
/// DSound, reject conflicts before editing dispatch. Disabled installs nothing;
/// a boot with Live off installs [`register_entries`] over a disabled `Hle`
/// instead (`live_glue::install_offline`).
pub fn register(dispatch: &mut Dispatch, hle: &Arc<Hle>) -> Result<Registration, RegisterError> {
    if !hle.config.enabled {
        return Ok(Registration {
            installed: Vec::new(),
        });
    }
    register_entries(dispatch, hle)
}

/// XOnline's static constructor, `0x3c9b3a`, which the CRT's initialiser
/// table (`.data` `0x461814`) calls before the title runs. It only stores
/// three per-thread signal hooks (`0x48010c`, `0x480110`, `0x480114`) for
/// a CRT cluster (`0x2d6724`, `0x2d6765`, `0x2d6779`, `0x2d67c7`) that only
/// XOnline and the XBE's `.XTLID` table reach; with the library gone it has
/// nothing to set up, so it returns 0 and writes nothing.
pub const STATIC_INIT: u32 = 0x003c_9b3a;

/// The title's fatal-error report, `0x3b0272`: the CRT's second initialiser
/// table (`.data` `0x461848`) holds it, and the seven callers of `0x2d07f2`
/// (`0x223813` to `0x22396f`, `0x2d1b2a`) call through the table with four
/// stack words. Retail's body writes the report to the Xbox debug device
/// and ends the run; the host stops the run by name, with the two words the
/// caller passed.
pub const FATAL_REPORT: u32 = 0x003b_0272;

/// The library entries that are no API of the boundary and that
/// [`register_entries`] answers, with their names.
pub const LIBRARY_ANSWERS: &[(u32, &str)] = &[
    (STATIC_INIT, "XOnline static constructor (0x3c9b3a)"),
    (FATAL_REPORT, "XOnline fatal-error report (0x3b0272)"),
];

/// Install the boundary and the library answers ([`LIBRARY_ANSWERS`]),
/// whether Live is on or not. With Live off the `Hle` is disabled: it has
/// no account and no service, so sign-in finds no user and the link reads
/// down, as a console with no network answers. Every boot installs this,
/// one way or the other, so the lift can leave XOnline and XNet out
/// (docs/recompiler/emit/lift-pruning.md, "Library cuts").
pub fn register_entries(dispatch: &mut Dispatch, hle: &Arc<Hle>) -> Result<Registration, RegisterError> {
    for e in entries::ENTRIES {
        if dispatch.override_name(e.va).is_some() {
            return Err(RegisterError(e.va));
        }
    }
    for &(va, _) in LIBRARY_ANSWERS {
        if dispatch.override_name(va).is_some() {
            return Err(RegisterError(va));
        }
    }
    for &e in entries::ENTRIES {
        let hle = Arc::clone(hle);
        dispatch.register_override(e.va, format!("live_hle::{}", e.name), move |cpu, ctx, _| {
            invoke(&hle, e, cpu, ctx)
        });
    }
    dispatch.register_override(STATIC_INIT, "live_hle::XOnlineStaticInit", |cpu, ctx, _| {
        cpu.eax = 0;
        ctx.memory().ret(cpu, 0)
    });
    dispatch.register_override(FATAL_REPORT, "live_hle::XOnlineFatalReport", |cpu, ctx, _| {
        let (first, second) = {
            let m = ctx.memory();
            (m.u32(cpu.esp.wrapping_add(4))?, m.u32(cpu.esp.wrapping_add(8))?)
        };
        Ok(stop_named(
            "XOnlineFatalReport",
            cpu,
            ctx,
            format!(
                "the title's fatal-error report ran (words {first:#x}, {second:#x}); retail writes it to the debug device and ends the run"
            ),
        ))
    });
    Ok(Registration {
        installed: entries::ENTRIES.to_vec(),
    })
}
/// Disable only this registration's entries; generated handlers are preserved.
pub fn unregister(dispatch: &mut Dispatch, registration: &Registration) {
    for e in &registration.installed {
        dispatch.set_enabled(e.va, false);
    }
}
fn stop(e: Entry, cpu: &CpuAbi, ctx: &mut ExecCtx, detail: String) -> TransferAbi {
    stop_named(e.name, cpu, ctx, detail)
}
fn stop_named(name: &str, cpu: &CpuAbi, ctx: &mut ExecCtx, detail: String) -> TransferAbi {
    let backtrace = ctx.backtrace(cpu.eip);
    TransferAbi::stop(ctx.emit(Event::Unsupported {
        pc: cpu.eip,
        mnemonic: format!("live_hle::{name}"),
        detail,
        backtrace,
    }))
}
/// What one Live entry did, before it is handed to the guest.
enum Performed {
    Return(u32),
    Stop(String),
    Fault(GuestFault),
}

/// The most bytes one service entry may write and still be kept on a
/// machine tape.
const TAPE_CALL_BYTES: usize = 16 << 20;

fn invoke(
    hle: &Hle,
    e: Entry,
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
) -> Result<TransferAbi, GuestFault> {
    let tape = hle.tape.get().cloned();
    if e.operation == Operation::Stop {
        // The run ends here, recorded or replayed alike.
        return Ok(stop(e, cpu, ctx, format!("unimplemented Live API {}", e.name)));
    }
    let args = {
        let m = ctx.memory();
        m.check(
            cpu.esp,
            (e.stack_words as usize + 1) * 4,
            runtime::guest::Access::Read,
            1,
        )?;
        (0..e.stack_words)
            .map(|i| m.u32(cpu.esp.wrapping_add(4 + i * 4)))
            .collect::<Result<Vec<_>, _>>()?
    };
    let Some(tape) = tape else {
        return match perform(hle, e, &args, ctx, false).0 {
            Performed::Return(value) => {
                cpu.eax = value;
                ctx.memory().ret(cpu, e.stack_words * 4)
            }
            Performed::Stop(why) => Ok(stop(e, cpu, ctx, why)),
            Performed::Fault(f) => Err(f),
        };
    };
    if tape.is_replay() {
        return replay(hle, &tape, e, &args, cpu, ctx);
    }
    let error_before = hle.network.last_error(ctx.thread_id);
    let (performed, captured) = perform(hle, e, &args, ctx, true);
    let error_after = hle.network.last_error(ctx.thread_id);
    let answer = match (&performed, captured) {
        (Performed::Return(value), Some(captured)) => {
            film::tape::Answer::Return(film::tape::Returned {
                value: *value,
                error: (error_after != error_before).then_some(error_after),
                zeroed: captured.zeroed,
                writes: captured.writes,
                alloc: captured.alloc,
            })
        }
        (Performed::Return(_), None) => {
            tape.spoil(format!(
                "{} wrote what a tape cannot hold (a mapping change, or more than {} MiB)",
                e.name,
                TAPE_CALL_BYTES >> 20
            ));
            film::tape::Answer::Stop(String::new())
        }
        (Performed::Stop(why), _) => film::tape::Answer::Stop(why.clone()),
        (Performed::Fault(f), _) => film::tape::Answer::Stop(format!("guest fault in {}: {f}", e.name)),
    };
    tape.record(film::tape::Call {
        entry: e.va,
        args: args.clone(),
        answer,
    });
    match performed {
        Performed::Return(value) => {
            cpu.eax = value;
            ctx.memory().ret(cpu, e.stack_words * 4)
        }
        Performed::Stop(why) => Ok(stop(e, cpu, ctx, why)),
        Performed::Fault(f) => Err(f),
    }
}

/// What a call wrote, for its tape entry.
struct Outputs {
    zeroed: Vec<(u32, u32, u8)>,
    writes: Vec<(u32, Vec<u8>)>,
    alloc: Option<(u32, u32)>,
}

/// Answer a call from the tape (a client film's replay): no socket, no
/// server, no HLE state beyond what [`network::Network::replay_mirror`]
/// keeps. A call the tape cannot answer stops the guest with its name.
fn replay(
    hle: &Hle,
    tape: &tape::Tape,
    e: Entry,
    args: &[u32],
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
) -> Result<TransferAbi, GuestFault> {
    let index = tape.position();
    let unplayable = |why: String| tape::TapeError::Unplayable {
        index,
        name: e.name,
        why,
    };
    let call = match tape.answer(e.va, args) {
        Ok(call) => call,
        Err(error) => return Ok(stop(e, cpu, ctx, error.to_string())),
    };
    let returned = match call.answer {
        film::tape::Answer::Stop(why) => {
            let error = unplayable(format!("the recorded run stopped here: {why}"));
            tape.fail(error.clone());
            return Ok(stop(e, cpu, ctx, error.to_string()));
        }
        film::tape::Answer::Return(r) => r,
    };
    let mirrored = match e.operation {
        Operation::Net(op) => hle.network.replay_mirror(op, args, &returned, ctx.runtime()),
        Operation::QosRelease => {
            hle.network.release_qos(args[0]);
            Ok(())
        }
        _ => {
            if returned.value == 0 {
                drop(hle.network.lifecycle(e.operation));
            }
            Ok(())
        }
    };
    let applied = mirrored.and_then(|()| {
        let mut m = ctx.memory();
        for &(at, len, bits) in &returned.zeroed {
            let p = tape::permissions(bits).ok_or_else(|| format!("bad permissions {bits}"))?;
            m.map_zeroed(at, len, p)
                .and_then(|()| m.claim_virtual(at, len, "Live HLE").map(|_| ()))
                .map_err(|err| format!("the recorded storage at {at:#010x}+{len:#x} does not map: {err}"))?;
        }
        for (at, bytes) in &returned.writes {
            m.write_bytes(*at, bytes, 1)
                .map_err(|f| format!("the recorded write does not land: {f}"))?;
        }
        Ok::<(), String>(())
    });
    if let Err(why) = applied {
        let error = unplayable(why);
        tape.fail(error.clone());
        return Ok(stop(e, cpu, ctx, error.to_string()));
    }
    if let Some(error) = returned.error {
        hle.network.set_error(ctx.thread_id, error);
    }
    cpu.eax = returned.value;
    ctx.memory().ret(cpu, e.stack_words * 4)
}

/// Run one Live entry for real. With `capture`, also gather what it wrote
/// for the machine tape: `None` when the call did what a tape cannot hold.
fn perform(
    hle: &Hle,
    e: Entry,
    args: &[u32],
    ctx: &mut ExecCtx,
    capture: bool,
) -> (Performed, Option<Outputs>) {
    if let Operation::Net(op) = e.operation {
        // dh-client-join: unregistering this exact key leaves the dedicated
        // match. Unregistering the older party key can happen during its join.
        let leaving = if op == network::Op::UnregisterKey {
            let mut id = [0; 8];
            ctx.memory().read_bytes(args[0], &mut id, 1).ok().map(|()| id)
        } else {
            None
        };
        let registering = if op == network::Op::RegisterKey {
            let mut id = [0; 8];
            ctx.memory().read_bytes(args[0], &mut id, 1).ok().map(|()| id)
        } else {
            None
        };
        if let Some(kid) = registering
            && let Some(why) = hle.join_refusal(kid)
        {
            eprintln!(
                "live: xnet: key for session {} refused: {why}",
                live_proto::sign::hex(&kid)
            );
            let outputs = capture.then(|| Outputs {
                zeroed: Vec::new(),
                writes: Vec::new(),
                alloc: None,
            });
            return (Performed::Return(JOIN_REFUSED), outputs);
        }
        let (value, captured) = network::capture(capture, || {
            hle.network.invoke(op, args, ctx.thread_id, ctx.runtime())
        });
        if value == 0 && let Some(id) = leaving {
            let mut state = hle.lock();
            if state.end_match_join(id) {
                hle.clear_tunnel();
            }
        }
        let outputs = captured.map(|c| Outputs {
            zeroed: Vec::new(),
            writes: c.writes,
            alloc: c.alloc,
        });
        return (Performed::Return(value), outputs);
    }
    if matches!(e.operation, Operation::Sessions(crate::sessions::Op::Search))
        && crate::matchmaking::config().is_some()
        && let Err(e) = hle.network.ensure_responder()
    {
        eprintln!("live: matchmaking: could not start QoS responder: {e}");
    }
    let none = || {
        capture.then(|| Outputs {
            zeroed: Vec::new(),
            writes: Vec::new(),
            alloc: None,
        })
    };
    if e.operation == Operation::QosRelease && hle.network.release_qos(args[0]) {
        return (Performed::Return(0), none());
    }
    // The accepted-invitation read stamps the record in the guest's clock;
    // the kernel's clock lock comes before guest memory, so read it first.
    // (The kernel's epoch is 0: its system time is this counter.)
    // A stat read names the session this console is in; the joined one
    // comes from the network's keys, read before the state lock as
    // `Hle::matchmade` does.
    // Arbitration names the same session, so it reads them too.
    let read_keys = matches!(
        e.operation,
        Operation::Stats(crate::stats::Op::Read)
            | Operation::Arbitration(
                crate::arbitration::Op::Register
                    | crate::arbitration::Op::Extend
                    | crate::arbitration::Op::Report
            )
    )
    .then(|| hle.network.registered_keys());
    let guest_now = (e.operation == Operation::AcceptedInvite)
        .then(|| ctx.runtime().guest_time())
        .flatten();
    let (result, cleanup, captured, signed_in) = {
        let mut m = ctx.memory();
        let mut state = hle.state.lock().unwrap_or_else(|e| e.into_inner());
        state.set_guest_now(guest_now);
        state.set_read_keys(read_keys);
        let had_match_tunnel = state.has_match_tunnel();
        let (result, captured) = if capture {
            let (result, outputs) =
                m.capture_hle_writes(TAPE_CALL_BYTES, |g| state.invoke(e.operation, args, g, hle));
            (result, outputs)
        } else {
            (state.invoke(e.operation, args, &mut m, hle), None)
        };
        if had_match_tunnel && !state.has_match_tunnel() {
            hle.clear_tunnel();
        }
        let cleanup = if matches!(result, Ok(0)) {
            hle.network.lifecycle(e.operation)
        } else {
            None
        };
        let signed_in = state.take_signed_in();
        (result, cleanup, captured, signed_in)
    };
    drop(cleanup); // Socket wakeups and QoS responder join run without locks.
    if signed_in {
        hle.signed_in();
    }
    let outputs = captured.map(|c| Outputs {
        zeroed: c
            .zeroed
            .into_iter()
            .map(|(at, len, p)| (at, len, tape::permission_bits(p)))
            .collect(),
        writes: c.writes,
        alloc: None,
    });
    let performed = match result {
        Ok(value) => Performed::Return(if e.operation == Operation::WsaCleanup && value != 0 {
            hle.network.set_error(ctx.thread_id, value);
            u32::MAX
        } else {
            value
        }),
        Err(state::Error::Fault(f)) => Performed::Fault(f),
        Err(state::Error::Unverified(why)) => {
            Performed::Stop(format!("unverified Live API {}: {why}", e.name))
        }
    };
    (performed, outputs)
}

/// Whether something done every `every`, last at `last`, is due at `now`;
/// when it is, `now` becomes its last time.
fn due(
    last: &Mutex<Option<timeline::host_clock::Instant>>,
    now: timeline::host_clock::Instant,
    every: std::time::Duration,
) -> bool {
    let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| now.saturating_duration_since(at) < every) {
        return false;
    }
    *last = Some(now);
    true
}

#[cfg(test)]
mod due_tests {
    use super::*;

    /// The tick's read of the joined session goes at the first tick, then
    /// once each period.
    #[test]
    fn a_periodic_read_is_due_first_and_then_once_a_period() {
        let last = Mutex::new(None);
        let t0 = timeline::host_clock::Instant::now();
        let ms = std::time::Duration::from_millis;
        assert!(due(&last, t0, JOINED_FRESH));
        assert!(!due(&last, t0 + ms(100), JOINED_FRESH));
        assert!(!due(&last, t0 + JOINED_FRESH - ms(1), JOINED_FRESH));
        assert!(due(&last, t0 + JOINED_FRESH, JOINED_FRESH));
        assert!(!due(&last, t0 + JOINED_FRESH + ms(1), JOINED_FRESH));
    }
}
