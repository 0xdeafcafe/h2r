//! Blocking HTTP lives exclusively on this worker. Commands and completions
//! own host data; neither guest pointers nor a guest/HLE lock cross this boundary.
use crate::{config::Account, status::*};
use live_proto::{
    AccountKeys, Author, Discovery, Xuid, bearer_allowed, lxm,
    sign::{EventBody, KeyPair, PublicKey, issue_token},
    streams, types,
};
use serde::de::DeserializeOwned;
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    io::Read,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    time::Duration,
};
use timeline::host_clock::Instant;
use url::Url;

mod publication;
pub use publication::HostPublisher;
use publication::Writer;

pub(crate) const MAX_FILE: usize = 2 * 1024 * 1024;
pub(crate) const FILES: [(u32, &str); 2] =
    [(1, "message_of_the_day.dat"), (4, "multiplayer_hopper.dat")];
#[derive(Debug, Clone)]
pub struct ServerOptions {
    /// Boot credential for a playerless machine. Its only HLE service is session publication.
    pub publisher: Option<HostPublisher>,
    pub request_timeout: Duration,
    pub heartbeat_interval: Duration,
    /// Custom maps (docs/formats/content/maps.md §5): sessions on a map that cannot be had
    /// are left out of searches, and finding one by id (a join) downloads
    /// its missing layers first. None: sessions are taken as they come.
    pub maps: Option<Arc<crate::maps::MapGate>>,
    /// How a request that is safe to repeat is retried through a short
    /// outage: a Worker deploy, a dropped connection (docs/live/live.md
    /// "Outages").
    pub retry: Retry,
    /// How long the heartbeat may keep failing before the persistent
    /// connection is lost. A refused account (a ban, a bad key) ends it at
    /// once.
    pub connection_grace: Duration,
    /// This console's build (its git short hash, [`live_proto::valid_build`])
    /// and what it can do ([`live_proto::capability`]), sent with every
    /// presence set (docs/extensions/game/game-options.md section 3, "Older builds").
    /// A build that isn't valid is left out, as are bad capabilities.
    pub build: Option<String>,
    pub capabilities: Vec<String>,
}
impl Default for ServerOptions {
    fn default() -> Self {
        Self {
            publisher: None,
            request_timeout: Duration::from_secs(5),
            heartbeat_interval: Duration::from_secs(30),
            maps: None,
            retry: Retry::default(),
            connection_grace: Duration::from_secs(90),
            build: None,
            capabilities: Vec::new(),
        }
    }
}
/// Retries of a request that is safe to repeat: a read, a keep-alive, a
/// PUT or DELETE, or a signed event (the server takes an event once by its
/// nonce, so a resend of one whose answer was lost is refused as a replay,
/// which is taken as success). Transport failures, 5xx and 429 are retried;
/// any other answer is final.
#[derive(Debug, Clone, Copy)]
pub struct Retry {
    /// Attempts in all, the first included: 1 is no retry.
    pub attempts: u32,
    /// The wait before the first retry; it doubles after each.
    pub backoff: Duration,
    /// The longest wait between attempts, a server's `Retry-After` included.
    pub max_wait: Duration,
}
impl Default for Retry {
    fn default() -> Self {
        Self {
            attempts: 3,
            backoff: Duration::from_millis(500),
            max_wait: Duration::from_secs(5),
        }
    }
}
#[derive(Debug, Clone, Copy, Default)]
pub struct ServerStatus {
    pub acknowledged_pings: u64,
    pub last_error: u32,
}
#[derive(Default)]
struct Metrics {
    pings: AtomicU64,
    last_error: AtomicU32,
}
#[derive(Clone)]
pub(crate) struct File {
    pub id: u32,
    pub bytes: Arc<[u8]>,
}
#[derive(Clone)]
pub(crate) enum Reply {
    Logon,
    File(File),
    Done,
    Teams(Vec<live_proto::team::Team>),
    Matches(Vec<live_proto::session::Session>),
    BrowserMatches(BrowserPage),
    Matchmaking(Box<crate::matchmaking::Step>),
    MatchmakingUnsupported,
    Social(SocialSnapshot),
    InviteAccepted(live_proto::mailbox::Invite),
    JoinLink(Result<live_proto::mailbox::Invite, String>),
    /// A mute list, oldest first.
    Mutes(Vec<u64>),
    Ranks(Vec<live_proto::rank::LeaderboardRow>),
    /// A bot roster for the host's session (docs/live/bots/bots.md §9.1), not
    /// yet checked.
    Roster(live_proto::bots::Roster),
    BotCard(live_proto::bots::PlayerCard),
    /// Everyone's presence, as `GET /v1/presence` shows this console.
    Presence(Vec<live_proto::Presence>),
    /// A page of the mod repository (docs/formats/content/maps.md §5, "Mod downloads").
    Mods(crate::mods::ModPage),
    /// The served hopper file's clanker hoppers (docs/live/bots/bots.md §8).
    ClankerHoppers(live_proto::hopper::clankers::ClankerHoppers),
    /// The first signed-in account's Live game types, newest first.
    GameTypes(Vec<live_proto::rules::ScriptSummary>),
    /// One preset's `.h2variant` file (or the game type's own variant) as the
    /// server sent it, or why there is none (`NotFound` kept apart).
    PresetVariant(Result<Vec<u8>, crate::game_variants::FetchError>),
    /// The first signed-in account's Live map variants.
    MapVariants(Vec<crate::map_variants::LiveMapVariant>),
    /// One map variant's document as the server sent it, or why there is none.
    MapVariantDoc(Result<Vec<u8>, crate::game_variants::FetchError>),
    /// The map variant an upload published, or why Live refused it.
    MapVariantUploaded(Result<crate::map_variants::LiveMapVariant, crate::game_variants::FetchError>),
    /// Where content is fetched from (the API base) and the map gate that
    /// installs it, for a download on a thread of its own.
    Content {
        api: String,
        gate: Option<Arc<crate::maps::MapGate>>,
        /// Tokens for the counted manifest GET (the download count).
        reader: Option<crate::maps::Reader>,
    },
    /// A session's co-op relay URL (ws or wss) and the bearer token for
    /// its upgrade ([`Work::CoopRelay`]); why not, when this console
    /// cannot serve one.
    CoopRelay(Result<(String, String), u32>),
}
#[derive(Default)]
struct Completion {
    result: Mutex<Option<Result<Reply, u32>>>,
    ready: Condvar,
}

#[derive(Clone)]
pub(crate) struct Pending(Arc<Completion>);
impl Pending {
    pub(crate) fn new() -> Self {
        Self(Arc::default())
    }
    pub fn take(&self) -> Option<Result<Reply, u32>> {
        self.0.result.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
    /// Inspect the worker's result without taking it away from the guest's task.
    pub fn failed(&self) -> bool {
        self.0.result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(Result::is_err)
    }
    /// A host-facing read's wait for the worker's answer, as this host
    /// waits ([`WAITS`]). Guest task polling uses the nonblocking `take`.
    pub fn wait(&self, timeout: Duration) -> Option<Result<Reply, u32>> {
        self.wait_as(WAITS, timeout)
    }
    /// [`Pending::wait`] as `waits` says: up to `timeout` for
    /// [`Waits::Block`], not at all for [`Waits::Poll`].
    pub fn wait_as(&self, waits: Waits, timeout: Duration) -> Option<Result<Reply, u32>> {
        match waits {
            Waits::Poll => self.take(),
            Waits::Block => {
                let guard = self.0.result.lock().unwrap_or_else(|e| e.into_inner());
                let (mut result, _) = self.0.ready.wait_timeout_while(guard, timeout, |r| r.is_none())
                    .unwrap_or_else(|e| e.into_inner());
                result.take()
            }
        }
    }
    pub(crate) fn finish(&self, value: Result<Reply, u32>) {
        *self.0.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(value);
        self.0.ready.notify_one();
    }
}

/// How a host-facing read ([`Pending::wait`], [`Asked`]) waits for the
/// worker (docs/live/live-hle/live-client-hle.md, "Host-facing reads").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Waits {
    /// The worker has a thread of its own: wait up to the read's timeout.
    /// A request still unanswered then is let go; the next read asks again.
    Block,
    /// The worker is a service on the reader's own thread, run between
    /// steps (the browser): take what is there and return. Running the
    /// worker from the read would run every queued job and service inside
    /// a caller that may hold a lock one of them takes. An unanswered
    /// request is kept ([`Asked`]) and a later read takes its answer.
    Poll,
}
impl Waits {
    /// Whether a request with no answer yet is kept for the next read.
    pub fn keeps_unanswered(self) -> bool {
        self == Waits::Poll
    }
}
/// This host's [`Waits`]: the one difference between the browser's
/// host-facing reads and the native ones.
pub(crate) const WAITS: Waits = if cfg!(target_arch = "wasm32") { Waits::Poll } else { Waits::Block };

/// One host-facing read's request in flight, by what it asked (`K`): a
/// read finds the request a former read left unanswered ([`Waits::Poll`])
/// and takes its answer, else asks anew. Never held while asking or
/// waiting, so a read takes no lock of its own over the worker.
pub(crate) struct Asked<K> {
    waits: Waits,
    slot: Mutex<Option<(K, Pending)>>,
}
impl<K: PartialEq> Default for Asked<K> {
    fn default() -> Self {
        Self::new(WAITS)
    }
}
impl<K: PartialEq> Asked<K> {
    pub fn new(waits: Waits) -> Self {
        Self { waits, slot: Mutex::new(None) }
    }
    /// The answer to `key`'s request: the one in flight for `key`, else
    /// `ask`'s (a request for another key is let go). Waits up to `wait`
    /// as [`Waits`] says; `Ok(None)` while there is no answer, `Err` when
    /// `ask` could not send one.
    pub fn answer<E>(
        &self,
        key: K,
        wait: Duration,
        ask: impl FnOnce() -> Result<Pending, E>,
    ) -> Result<Option<Result<Reply, u32>>, E> {
        let held = self.slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        let pending = match held {
            Some((asked, pending)) if asked == key => pending,
            _ => ask()?,
        };
        let answer = pending.wait_as(self.waits, wait);
        if answer.is_none() && self.waits.keeps_unanswered() {
            let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_none() {
                *slot = Some((key, pending));
            }
        }
        Ok(answer)
    }
}
#[derive(Clone)]
pub(crate) struct Session {
    pub id: u32,
    cancelled: Arc<AtomicBool>,
    status: Arc<AtomicU32>,
}
impl Session {
    pub fn new(id: u32) -> Self {
        Self {
            id,
            cancelled: Arc::new(AtomicBool::new(false)),
            status: Arc::new(AtomicU32::new(0)),
        }
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
    pub fn same_logon(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cancelled, &other.cancelled)
    }
    pub fn status(&self) -> u32 {
        self.status.load(Ordering::Acquire)
    }
}
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Presence {
    pub state: &'static str,
    pub game_id: Option<String>,
    /// What the player is doing, in words ("Co-op: Outskirts").
    pub activity: Option<String>,
    pub look: Option<live_proto::PlayerLook>,
}
impl Default for Presence {
    fn default() -> Self {
        Self {
            state: "online",
            game_id: None,
            activity: None,
            look: None,
        }
    }
}
#[derive(Debug, Clone)]
pub(crate) enum TeamRequest {
    User(Xuid),
    Team(Xuid),
    Change(live_proto::team::Action),
}
#[derive(Clone, serde::Deserialize)]
pub(crate) struct BrowserPage {
    pub items: Vec<live_proto::session::Session>,
    /// Omitted by Live servers that do not support custom game filters.
    pub variants: Option<Vec<String>>,
}

#[derive(Clone)]
pub(crate) enum MatchRequest {
    Create {
        session: live_proto::session::NewSession,
        assignment: Option<String>,
    },
    Queue {
        ticket: live_proto::matchmaking::Ticket,
        waiting: Option<live_proto::matchmaking::Assignment>,
    },
    JoinDedicated(Box<crate::matchmaking::DedicatedJoin>),
    Update {
        id: String,
        update: live_proto::session::Update,
    },
    Delete(String),
    Search {
        limit: u32,
        attributes: BTreeMap<u32, live_proto::session::AttributeValue>,
        optimatch: Option<live_proto::optimatch::Query>,
    },
    Browse {
        limit: u32,
        query: live_proto::optimatch::Query,
        filters: live_proto::session::BrowserFilters,
    },
    Find(String),
    /// Reads and builds a playlist's map variants before this console hosts
    /// it without a search on the server (a clanker hopper): no sessions, or
    /// `Outcome::MapUnavailable` when they could not be read.
    PreparePlaylist(u32),
    /// The hosted session's players changed: `PlayerJoined` and
    /// `PlayerLeft` on `session-<id>`, one signed batch each, so a refused
    /// one (a bot of a replaced roster) holds back no other.
    Players {
        id: String,
        joined: Vec<Xuid>,
        left: Vec<Xuid>,
    },
}
#[derive(Clone)]
pub(crate) enum SocialRequest {
    Refresh,
    Send { to: Vec<Xuid>, session_id: String },
    /// A text message to friends, as the generic message send makes it.
    Text { to: Vec<Xuid>, text: String },
    /// The player deletes a text message from their mailbox.
    TextDelete(live_proto::mailbox::TextDeleted),
    Answer(live_proto::mailbox::Answered),
    /// The signed-in player answers a pending friend request: accepted, or
    /// declined (also for XDK's "never", which the server has no event for).
    FriendAnswer { from: Xuid, accept: bool },
    /// The signed-in player removes a friend, or withdraws a pending request.
    FriendRemove { friend: Xuid },
    /// A friend request from the signed-in player to `to`.
    FriendRequest { to: Xuid },
    /// The same, to the account with this gamertag (resolved on the server).
    FriendRequestByName(String),
    Join { from: Xuid, session_id: String },
    JoinLink(String),
}
/// A player report ([`crate::feedback`]).
#[derive(Clone)]
pub(crate) struct ReportRequest {
    pub target: Xuid,
    pub body: live_proto::reports::ReportRequest,
}
#[derive(Clone, PartialEq)]
pub(crate) struct SocialSnapshot {
    pub friends: live_proto::Friends,
    pub invites: Vec<live_proto::mailbox::Invite>,
    pub messages: Vec<live_proto::mailbox::TextMessage>,
    pub sessions: Vec<live_proto::session::Session>,
}
enum Work {
    Logon(Vec<Account>),
    Change(Vec<Account>),
    Presence {
        user: u64,
        value: Presence,
    },
    File(&'static str, u32),
    Teams {
        user: u64,
        request: TeamRequest,
    },
    Match(MatchRequest),
    Social { user: u64, request: SocialRequest },
    Report { user: u64, request: ReportRequest },
    MuteList { user: u64 },
    Mute { user: u64, target: u64, mute: bool },
    Arbitration {
        path: String,
        body: String,
    },
    Ranks {
        leaderboards: Vec<u32>,
        xuids: Vec<u64>,
        game_session: Option<String>,
    },
    /// `POST /games/bots` (docs/live/bots/bots.md §9.1), as the host of the
    /// request's session.
    Bots(live_proto::bots::RosterRequest),
    BotCard(Xuid),
    /// `GET /v1/presence`.
    ReadPresence,
    /// `GET /v1/maps?sort=new` (the mod repository), as the first account
    /// signed in on this console.
    Mods { limit: u32, cursor: Option<String> },
    /// The API base and map gate, for a mod download.
    ContentApi,
    /// `GET /v1/hoppers/clankers` (docs/live/bots/bots.md §8), as the first
    /// account signed in on this console.
    ClankerHoppers,
    /// `GET /v1/game-types?author=<xuid>`, the first signed-in account's.
    GameTypes,
    /// `GET /v1/game-types/{hash}/presets/{name}/h2variant`, as the first
    /// account signed in: the hash and the preset's name; with no name,
    /// `GET /v1/game-types/{hash}/h2variant`, the game type's own variant.
    PresetVariant(String, Option<String>),
    /// `GET /v1/accounts/{xuid}/map-variants`, the first signed-in account's.
    MapVariants,
    /// `GET /v1/map-variants/{id}/document`, as the first account signed in.
    MapVariantDoc(String),
    /// `POST /v1/map-variants` with this body, as the first account signed in.
    UploadMapVariant {
        body: String,
        /// The document's id, for one its lobby's members alone get
        /// (`map_variants::share`).
        private: Option<String>,
    },
    /// The co-op relay of a session (docs/live/live-server/api/live-api.md, "Co-op relay"):
    /// the WebSocket URL and a `sessions.relay` token for its upgrade,
    /// both made locally; nothing is sent to the server.
    CoopRelay(String),
    Wake,
}
/// Called on the worker with a command's result, once it has one.
pub(crate) type Then = Box<dyn FnOnce(Result<Reply, u32>) + Send>;
struct Command {
    session: Session,
    work: Work,
    result: Pending,
    then: Option<Then>,
}
#[derive(Clone)]
pub(crate) struct Service {
    pub machine: bool,
    pub has_map_pack: bool,
    maps: Option<Arc<crate::maps::MapGate>>,
    addon_hoppers: Arc<AtomicU32>,
    sender: SyncSender<Command>,
    metrics: Arc<Metrics>,
    /// The sessions the worker read most recently: what their hosts advertised
    /// (the skulls, docs/extensions/game/skulls.md "In multiplayer"; a co-op
    /// campaign, docs/live/coop/live-coop.md) and who is in it.
    pub seen: Seen,
    /// When the browser's worker pings next ([`Service::tick`]).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    next_ping: NextPing,
}
pub(crate) type Seen = Arc<Mutex<SessionCache>>;

/// When the worker's next heartbeat is due, shared between the browser's
/// worker (which sets it after each ping) and [`Service::tick`] (which
/// wakes the worker only once it has passed). Natively the worker's thread
/// keeps its own time and nothing reads it.
#[derive(Clone)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct NextPing(Arc<Mutex<Instant>>);

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
impl NextPing {
    fn new(at: Instant) -> Self {
        Self(Arc::new(Mutex::new(at)))
    }
    fn set(&self, at: Instant) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = at;
    }
    fn due(&self, now: Instant) -> bool {
        now >= *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Keep at least a full server page, plus room for individual finds.
const MAX_SEEN_SESSIONS: usize = 1024;

#[derive(Default)]
pub(crate) struct SessionCache {
    by_id: BTreeMap<String, (u64, live_proto::session::Session)>,
    by_age: BTreeMap<u64, String>,
    next: u64,
}

impl SessionCache {
    pub(crate) fn get(&self, id: &str) -> Option<&live_proto::session::Session> {
        self.by_id.get(id).map(|(_, session)| session)
    }

    fn remember(&mut self, session: &live_proto::session::Session) {
        let id = &session.session_id;
        self.next += 1;
        if let Some((old, _)) = self.by_id.insert(id.clone(), (self.next, session.clone())) {
            self.by_age.remove(&old);
        }
        self.by_age.insert(self.next, id.clone());
        if self.by_id.len() > MAX_SEEN_SESSIONS {
            let (_, oldest) = self.by_age.pop_first().expect("the cache has an entry");
            self.by_id.remove(&oldest);
        }
    }
}
impl Service {
    pub fn start(
        base: String,
        options: ServerOptions,
        replication: crate::qos::Version,
    ) -> std::io::Result<Self> {
        let (sender, receiver) = mpsc::sync_channel::<Command>(64);
        let metrics = Arc::new(Metrics::default());
        let counters = metrics.clone();
        let seen = Seen::default();
        let seen_by_worker = seen.clone();
        let machine = options.publisher.is_some();
        let has_map_pack = options.maps.as_ref().is_some_and(|maps| maps.has_map_pack());
        let addon_hoppers = Arc::new(AtomicU32::new(0));
        let hoppers_by_worker = addon_hoppers.clone();
        let agent = live_net::http::AgentBuilder::new()
            .timeout(options.request_timeout)
            .redirects(0)
            .build();
        let worker = Worker {
            base,
            maps: options.maps.clone(),
            addon_hoppers: hoppers_by_worker,
            software: Software::from_options(&options),
            replication,
            agent,
            publisher: options.publisher,
            connection: None,
            active: None,
            metrics: counters,
            seen: seen_by_worker,
            retry: options.retry,
            grace: options.connection_grace,
            ping_batch: true,
            retry_after: Cell::new(None),
            last_message: RefCell::new(String::new()),
        };
        let next_ping = NextPing::new(Instant::now() + options.heartbeat_interval);
        Self::run_worker(worker, receiver, options.heartbeat_interval, next_ping.clone())?;
        Ok(Self {
            machine,
            has_map_pack,
            maps: options.maps,
            addon_hoppers,
            sender,
            metrics,
            seen,
            next_ping,
        })
    }
    /// The worker on its own thread, sleeping between commands and pings.
    #[cfg(not(target_arch = "wasm32"))]
    fn run_worker(
        mut worker: Worker,
        receiver: mpsc::Receiver<Command>,
        heartbeat: Duration,
        _next_ping: NextPing,
    ) -> std::io::Result<()> {
        std::thread::Builder::new()
            .name("h2-live-http".into())
            .spawn(move || {
                let mut next_ping = Instant::now() + heartbeat;
                loop {
                    worker.cancelled();
                    if Instant::now() >= next_ping {
                        worker.ping();
                        next_ping = Instant::now() + heartbeat;
                    }
                    let wait = next_ping.saturating_duration_since(Instant::now());
                    match receiver.recv_timeout(wait) {
                        Ok(command) => worker.handle(command),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            worker.sign_out();
                            break;
                        }
                    }
                }
            })
            .map(drop)
    }
    /// The browser has one thread: the worker is a background service the
    /// web runtime gives its commands at the start of each step, each
    /// request a synchronous one (docs/apps/web-runtime/web-runtime.md,
    /// "The network"). [`Service::tick`] sends it a wake once its heartbeat
    /// is due (`next_ping`), so the heartbeat goes then.
    #[cfg(target_arch = "wasm32")]
    fn run_worker(
        mut worker: Worker,
        receiver: mpsc::Receiver<Command>,
        heartbeat: Duration,
        next_ping: NextPing,
    ) -> std::io::Result<()> {
        background::serve("h2-live-http", receiver, move |batch| {
            worker.cancelled();
            if next_ping.due(Instant::now()) {
                worker.ping();
                next_ping.set(Instant::now() + heartbeat);
            }
            for command in batch {
                worker.handle(command);
            }
            background::Flow::Continue
        })
    }
    /// Once a frame from a host with no worker thread (the browser): wakes
    /// the worker when its heartbeat is due, so it goes then; the frames in
    /// between send nothing. A request needs no wake (the worker takes it
    /// at the next step), nor a cancel ([`Service::cancel`] wakes it).
    /// Natively the worker's thread keeps its own time and this does
    /// nothing.
    pub fn tick(&self) {
        #[cfg(target_arch = "wasm32")]
        if self.next_ping.due(Instant::now()) {
            let _ = self.submit(&Session::new(0), Work::Wake);
        }
    }
    /// The map gate this console joins through.
    pub fn maps(&self) -> Option<&crate::maps::MapGate> {
        self.maps.as_deref()
    }
    pub fn addon_hopper(&self, hopper: u32) -> bool {
        hopper < live_proto::hopper::HOPPERS as u32
            && self.addon_hoppers.load(Ordering::Acquire) & (1 << hopper) != 0
    }
    fn submit(&self, session: &Session, work: Work) -> Result<Pending, u32> {
        self.submit_then(session, work, None)
    }
    fn submit_then(
        &self,
        session: &Session,
        work: Work,
        then: Option<Then>,
    ) -> Result<Pending, u32> {
        let result = Pending::new();
        self.sender
            .try_send(Command {
                session: session.clone(),
                work,
                result: result.clone(),
                then,
            })
            .map_err(|_| TASK_BUSY)?;
        Ok(result)
    }
    /// Asks the server for a bot roster for the host's session
    /// (`POST /games/bots`, docs/live/bots/bots.md §9.1); `then` gets the
    /// answer on the worker.
    pub fn bots(
        &self,
        s: &Session,
        request: live_proto::bots::RosterRequest,
        then: Then,
    ) -> Result<(), u32> {
        self.submit_then(s, Work::Bots(request), Some(then))
            .map(|_| ())
    }
    pub fn bot_card(&self, s: &Session, xuid: Xuid, then: Then) -> Result<(), u32> {
        self.submit_then(s, Work::BotCard(xuid), Some(then))
            .map(|_| ())
    }
    pub fn logon(&self, s: &Session, accounts: Vec<Account>) -> Result<Pending, u32> {
        self.submit(s, Work::Logon(accounts))
    }
    pub fn change(&self, s: &Session, accounts: Vec<Account>) -> Result<Pending, u32> {
        self.submit(s, Work::Change(accounts))
    }
    pub fn presence(&self, s: &Session, user: u64, value: Presence) -> Result<Pending, u32> {
        self.submit(s, Work::Presence { user, value })
    }
    pub fn file(&self, s: &Session, name: &'static str, id: u32) -> Result<Pending, u32> {
        self.submit(s, Work::File(name, id))
    }
    pub fn teams(&self, s: &Session, user: u64, request: TeamRequest) -> Result<Pending, u32> {
        self.submit(s, Work::Teams { user, request })
    }
    pub fn match_request(&self, s: &Session, request: MatchRequest) -> Result<Pending, u32> {
        self.submit(s, Work::Match(request))
    }
    pub fn social(&self, s: &Session, user: u64, request: SocialRequest) -> Result<Pending, u32> {
        self.submit(s, Work::Social { user, request })
    }
    /// Reports `target` for `user` (docs/live/live-server/api/live-api.md "Player reports").
    pub fn report(
        &self,
        s: &Session,
        user: u64,
        target: Xuid,
        kind: live_proto::reports::Kind,
        reason: String,
        game_id: Option<String>,
    ) -> Result<Pending, u32> {
        let request = ReportRequest {
            target,
            body: live_proto::reports::ReportRequest {
                kind,
                reason,
                game_id,
            },
        };
        self.submit(s, Work::Report { user, request })
    }
    /// An arbitration call (docs/live/live-hle/live-matchmaking.md §8.4), posted
    /// for every account signed in on this console: `path` under
    /// `/arbitration/`.
    pub fn arbitrate(&self, s: &Session, path: String, body: String) -> Result<Pending, u32> {
        self.submit(s, Work::Arbitration { path, body })
    }
    /// `user`'s mute list (docs/platform/voice/live-voice.md §3.6).
    pub fn mute_list(&self, s: &Session, user: u64) -> Result<Pending, u32> {
        self.submit(s, Work::MuteList { user })
    }
    /// Mutes (or unmutes) `target` for `user`.
    pub fn mute(&self, s: &Session, user: u64, target: u64, mute: bool) -> Result<Pending, u32> {
        self.submit(s, Work::Mute { user, target, mute })
    }
    /// The standings the game's stats read asks for: every player on every
    /// leaderboard (docs/live/live-hle/live-matchmaking.md §8.3). `game_session`,
    /// the Live session this console is in (hex), lets made-up bots answer
    /// with the level their roster showed (§8.4).
    pub fn ranks(
        &self,
        s: &Session,
        leaderboards: Vec<u32>,
        xuids: Vec<u64>,
        game_session: Option<String>,
    ) -> Result<Pending, u32> {
        self.submit(
            s,
            Work::Ranks {
                leaderboards,
                xuids,
                game_session,
            },
        )
    }
    /// Everyone's presence (`GET /v1/presence`), read as the first account
    /// signed in on this console.
    pub fn read_presence(&self, s: &Session) -> Result<Pending, u32> {
        self.submit(s, Work::ReadPresence)
    }
    /// The first signed-in account's game types (`GET /v1/game-types?author=`).
    pub fn game_types(&self, s: &Session) -> Result<Pending, u32> {
        self.submit(s, Work::GameTypes)
    }
    /// One preset's `.h2variant` file, or with no name the game type's own
    /// variant, as the first account signed in.
    pub fn preset_variant(&self, s: &Session, hash: String, name: Option<String>) -> Result<Pending, u32> {
        self.submit(s, Work::PresetVariant(hash, name))
    }
    /// The first signed-in account's map variants (`GET /v1/accounts/{xuid}/map-variants`).
    pub fn map_variants(&self, s: &Session) -> Result<Pending, u32> {
        self.submit(s, Work::MapVariants)
    }
    /// One map variant's document, as the first account signed in.
    pub fn map_variant_doc(&self, s: &Session, id: String) -> Result<Pending, u32> {
        self.submit(s, Work::MapVariantDoc(id))
    }
    /// Publishes a map variant (`map_variants::upload_body`), as the first
    /// account signed in: `private`, its document's id, for a lobby's
    /// members alone.
    pub fn upload_map_variant(&self, s: &Session, body: String, private: Option<String>) -> Result<Pending, u32> {
        self.submit(s, Work::UploadMapVariant { body, private })
    }
    /// A page of the mod repository; `then` gets it on the worker.
    pub fn mods(
        &self,
        s: &Session,
        limit: u32,
        cursor: Option<String>,
        then: Then,
    ) -> Result<(), u32> {
        self.submit_then(s, Work::Mods { limit, cursor }, Some(then))
            .map(|_| ())
    }
    /// The served hopper file's clanker hoppers; `then` gets them on the
    /// worker.
    pub fn clanker_hoppers(&self, s: &Session, then: Then) -> Result<(), u32> {
        self.submit_then(s, Work::ClankerHoppers, Some(then))
            .map(|_| ())
    }
    /// The API base and map gate; `then` gets them on the worker.
    pub fn content_api(&self, s: &Session, then: Then) -> Result<(), u32> {
        self.submit_then(s, Work::ContentApi, Some(then))
            .map(|_| ())
    }
    /// The co-op relay of `session`: its WebSocket URL and a
    /// `sessions.relay` token for its upgrade, both minted on the worker
    /// (nothing is sent to the server); the reply carries them.
    pub fn coop_relay(&self, s: &Session, session: String) -> Result<Pending, u32> {
        self.submit(s, Work::CoopRelay(session))
    }
    pub fn cancel(&self, s: &Session) {
        s.cancel();
        let _ = self.submit(s, Work::Wake);
    }
    pub fn status(&self) -> ServerStatus {
        ServerStatus {
            acknowledged_pings: self.metrics.pings.load(Ordering::Acquire),
            last_error: self.metrics.last_error.load(Ordering::Acquire),
        }
    }
}
/// A retry's pause. The browser's one thread cannot sleep, so there a
/// retry goes at once.
fn pause_for(d: Duration) {
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::sleep(d);
    #[cfg(target_arch = "wasm32")]
    let _ = d;
}
struct Connection {
    api: String,
    id: String,
}
#[derive(Clone)]
struct Identity {
    xuid: u64,
    gamertag: String,
    key: Arc<KeyPair>,
}
struct Active {
    published: Option<live_proto::session::Session>,
    session: Session,
    users: BTreeMap<u64, Identity>,
    presence: BTreeMap<u64, Presence>,
    matches: BTreeMap<String, u64>,
    /// Presence the game set that the server has not taken yet (it could
    /// not be reached): sent after the next good heartbeat.
    unsent: BTreeMap<u64, Presence>,
    /// When the heartbeat (or a presence change) began failing; the
    /// connection is lost once this is [`Worker::grace`] old.
    failing_since: Option<Instant>,
}
/// What this console's presence says it runs ([`ServerOptions::build`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Software {
    pub build: Option<String>,
    pub capabilities: Vec<String>,
}
impl Software {
    pub fn from_options(o: &ServerOptions) -> Self {
        Self {
            build: o.build.clone().filter(|b| live_proto::valid_build(b)),
            capabilities: Some(o.capabilities.clone())
                .filter(|c| live_proto::valid_capabilities(c))
                .unwrap_or_default(),
        }
    }
}
struct Worker {
    publisher: Option<HostPublisher>,
    base: String,
    maps: Option<Arc<crate::maps::MapGate>>,
    addon_hoppers: Arc<AtomicU32>,
    software: Software,
    replication: crate::qos::Version,
    agent: live_net::http::Agent,
    connection: Option<Connection>,
    active: Option<Active>,
    metrics: Arc<Metrics>,
    seen: Seen,
    retry: Retry,
    /// How long the heartbeat may fail before the connection is lost.
    grace: Duration,
    /// Whether the server has `POST /v1/presence/ping/batch` (one request
    /// a heartbeat for the whole console). A 404 from it says an older
    /// server: back to one ping per account.
    ping_batch: bool,
    /// The last error answer's `Retry-After`, for [`Worker::retried`].
    retry_after: Cell<Option<Duration>>,
    /// The last error answer's `message`, for a caller that must tell two
    /// refusals with one status apart ([`Worker::roster`]).
    last_message: RefCell<String>,
}
#[derive(Clone, Copy)]
enum Error {
    Status(u16),
    Transport,
    Protocol,
    TooLarge,
    Team(live_proto::team::TeamError),
    /// The server refused the account: it is banned
    /// (docs/live/live-server/admin/live-admin.md "Bans").
    Banned,
    /// 409 "nonce already used": the server already has this signed event.
    Replayed,
}
impl Error {
    /// For a log line: what the server said, or that it said nothing.
    fn describe(self) -> String {
        match self {
            Self::Status(code) => format!("the server answered {code}"),
            Self::Transport => "the server could not be reached".into(),
            Self::Protocol => "the server's answer did not parse".into(),
            Self::TooLarge => "the server's answer was too large".into(),
            Self::Team(_) => "the server refused it for the team".into(),
            Self::Banned => "the account is banned".into(),
            Self::Replayed => "the server already had it (409)".into(),
        }
    }
    fn result(self) -> u32 {
        match self {
            Self::Team(error) => error.hresult(),
            Self::Banned => ACCOUNT_REQUIRES_MANAGEMENT,
            Self::Status(401 | 403 | 404) => INVALID_USER,
            Self::Status(429 | 503) => SERVERS_BUSY,
            Self::TooLarge => BUFFER_TOO_SMALL,
            _ => CANNOT_ACCESS_SERVICE,
        }
    }
    /// A failure that may pass: the server could not be reached, was
    /// restarting (a deploy), or asked to be called back later.
    fn retryable(self) -> bool {
        matches!(
            self,
            Self::Transport | Self::Status(429 | 500 | 502 | 503 | 504)
        )
    }
}

fn console_hopper_file(
    bytes: Vec<u8>,
    has_map_pack: bool,
) -> Result<(Vec<u8>, u32), live_proto::hopper::HopperError> {
    use live_proto::hopper::{HOPPERS, HopperFile};

    // The title handles a malformed or older envelope with its own
    // defaults. Keep its download intact when it is not a usable image.
    let Ok(mut file) = HopperFile::parse(&bytes) else {
        return Ok((bytes, 0));
    };
    let mut addon_hoppers = 0;
    for hopper in 0..HOPPERS {
        if file.contains_addon_maps(hopper)? {
            addon_hoppers |= 1 << hopper;
        }
    }
    let bytes = if !has_map_pack && file.retain_base_maps()? {
        file.build_checked()?
    } else {
        bytes
    };
    Ok((bytes, addon_hoppers))
}

/// Old servers reject unknown fields on these request types. A single
/// compatibility retry forfeits add-on selection on that server.
fn without_map_pack(request: &impl serde::Serialize) -> Result<String, Error> {
    let mut value = serde_json::to_value(request).map_err(|_| Error::Protocol)?;
    value.as_object_mut().ok_or(Error::Protocol)?.remove("has_map_pack");
    serde_json::to_string(&value).map_err(|_| Error::Protocol)
}
/// Results that mean the server refused the account itself rather than
/// could not be reached: they end the connection at once, with no grace.
fn refused(result: u32) -> bool {
    matches!(result, INVALID_USER | ACCOUNT_REQUIRES_MANAGEMENT)
}
fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// The co-op relay's WebSocket URL of `session`: the API base with its
/// scheme made a WebSocket one (`https` → `wss`, `http` → `ws`) and the
/// relay path on it. None for an empty session or an API base that is
/// neither scheme.
fn relay_url(api: &str, session: &str) -> Option<String> {
    let ws = api
        .strip_prefix("https")
        .map(|rest| format!("wss{rest}"))
        .or_else(|| api.strip_prefix("http").map(|rest| format!("ws{rest}")))?;
    (!session.is_empty()).then(|| format!("{ws}/sessions/{session}/relay"))
}
/// What the persistent connection task reports when a request made while
/// signed in fails: a ban as the account-management result the game
/// shows its account dialog for, anything else as a lost connection.
fn lost(error: u32) -> u32 {
    if error == ACCOUNT_REQUIRES_MANAGEMENT {
        error
    } else {
        CONNECTION_LOST
    }
}
impl Worker {
    fn response(
        &self,
        req: live_net::http::Request,
        body: Option<&str>,
        limit: usize,
    ) -> Result<Vec<u8>, Error> {
        let response = match body {
            Some(b) => req.send_bytes(b.as_bytes()),
            None => req.call(),
        }
        .map_err(|e| match e {
            live_net::http::Error::Status(code, response) => {
                self.retry_after.set(
                    response
                        .header("retry-after")
                        .and_then(|v| v.trim().parse::<u64>().ok())
                        .map(Duration::from_secs),
                );
                let mut data = Vec::new();
                let _ = response.into_reader().take(4096).read_to_end(&mut data);
                let body = serde_json::from_slice::<serde_json::Value>(&data).ok();
                *self.last_message.borrow_mut() = body
                    .as_ref()
                    .and_then(|v| v["message"].as_str())
                    .unwrap_or_default()
                    .to_owned();
                if body.as_ref().is_some_and(|v| v["error"] == "banned") {
                    return Error::Banned;
                }
                if code == 409
                    && body
                        .as_ref()
                        .is_some_and(|v| v["message"] == "nonce already used")
                {
                    return Error::Replayed;
                }
                let team = body
                    .and_then(|v| v.get("team_error").cloned())
                    .and_then(|v| serde_json::from_value(v).ok());
                team.map(Error::Team).unwrap_or(Error::Status(code))
            }
            _ => Error::Transport,
        })?;
        let mut data = Vec::new();
        response
            .into_reader()
            .take(limit as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| Error::Transport)?;
        if data.len() > limit {
            return Err(Error::TooLarge);
        }
        Ok(data)
    }
    /// [`Worker::response`] for a request that is safe to repeat, retried
    /// through a short outage under [`Retry`]. `build` makes each attempt's
    /// request afresh: a bearer token is spent by the first.
    fn retried(
        &self,
        build: impl Fn() -> live_net::http::Request,
        body: Option<&str>,
        limit: usize,
    ) -> Result<Vec<u8>, Error> {
        self.retry_response(|| self.response(build(), body, limit))
    }

    fn retry_response(&self, send: impl Fn() -> Result<Vec<u8>, Error>) -> Result<Vec<u8>, Error> {
        let attempts = self.retry.attempts.max(1);
        let mut wait = self.retry.backoff;
        // The server's own answer says more than a later failure to reach it.
        let mut answered = None;
        let mut attempt = 1;
        loop {
            self.retry_after.set(None);
            let error = match send() {
                Ok(bytes) => return Ok(bytes),
                // An earlier attempt landed and its answer was lost.
                Err(Error::Replayed) if attempt > 1 => return Ok(Vec::new()),
                Err(Error::Replayed) => return Err(Error::Status(409)),
                Err(e) if !e.retryable() => return Err(e),
                Err(e) => e,
            };
            if !matches!(error, Error::Transport) {
                answered = Some(error);
            }
            if attempt >= attempts {
                return Err(answered.unwrap_or(error));
            }
            let pause = self.retry_after.get().unwrap_or(wait);
            pause_for(pause.min(self.retry.max_wait));
            wait = wait.saturating_mul(2);
            attempt += 1;
        }
    }
    /// A GET's JSON, retried.
    fn json<T: DeserializeOwned>(&self, build: impl Fn() -> live_net::http::Request) -> Result<T, Error> {
        serde_json::from_slice(&self.retried(build, None, 64 * 1024)?).map_err(|_| Error::Protocol)
    }
    fn discover(&mut self) -> Result<(), Error> {
        let base = Url::parse(&self.base).map_err(|_| Error::Protocol)?;
        if !matches!(base.scheme(), "http" | "https")
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err(Error::Protocol);
        }
        if !bearer_allowed(base.as_str()) {
            return Err(Error::Protocol);
        }
        let url = format!(
            "{}/.well-known/h2live.json",
            self.base.trim_end_matches('/')
        );
        let discovery: Discovery = self.json(|| self.agent.get(&url))?;
        let directory = Url::parse(&format!("{}/", self.base.trim_end_matches('/')))
            .map_err(|_| Error::Protocol)?;
        let api = directory
            .join(&discovery.api)
            .map_err(|_| Error::Protocol)?;
        // Discovery may select an API path, never a new credential destination.
        if api.origin() != base.origin()
            || !api.username().is_empty()
            || api.password().is_some()
            || api.query().is_some()
            || api.fragment().is_some()
        {
            return Err(Error::Protocol);
        }
        if let Some(host) = &self.publisher {
            host.verify(&discovery)?;
        }
        self.connection = Some(Connection {
            api: api.as_str().trim_end_matches('/').into(),
            id: discovery.id,
        });
        self.ping_batch = true;
        Ok(())
    }
    fn author(&self, user: &Identity) -> String {
        Author::Account {
            xuid: Xuid(user.xuid),
            server: self.connection.as_ref().unwrap().id.clone(),
        }
        .to_string()
    }
    fn request(&self, method: &str, path: &str, user: &Identity, lxm: &str) -> live_net::http::Request {
        let c = self.connection.as_ref().unwrap();
        let token = issue_token(&user.key, &self.author(user), &c.id, lxm, now());
        self.agent
            .request(method, &format!("{}{path}", c.api))
            .set("authorization", &format!("Bearer {token}"))
    }
    /// `POST /games/bots` for `session`, once the server has confirmed it
    /// has the session for `user`: a roster is filed under a session of the
    /// caller's, and the server refuses (404) one it does not have. The
    /// confirmation is a read of the session as its host (a bounded number
    /// of tries under [`Retry`], the first at once), so the request never
    /// goes ahead of an advertise the server has not applied. A 404 is told
    /// apart by the server's message: the route missing (a server older
    /// than the roster endpoint, or a Worker hub still on an older release)
    /// is not a refused session.
    fn roster(&self, user: &Identity, session: &str, body: &str) -> Result<Reply, u32> {
        let attempts = self.retry.attempts.max(1);
        let mut wait = self.retry.backoff;
        for attempt in 1..=attempts {
            match self.fetch_match(user, session) {
                Err(Error::Status(404)) if attempt < attempts => {
                    pause_for(wait.min(self.retry.max_wait));
                    wait = wait.saturating_mul(2);
                }
                Err(Error::Status(404)) => {
                    eprintln!(
                        "live: roster: the server has no session {session} for {} ({})",
                        user.gamertag,
                        self.last_message.borrow()
                    );
                    return Err(MATCH_INVALID_SESSION);
                }
                // Any other answer is the roster request's to meet.
                _ => break,
            }
        }
        // Sent once: a roster request is not safe to repeat.
        self.response(
            self.request("POST", "/games/bots", user, lxm::GAMES_WRITE)
                .set("content-type", "application/json"),
            Some(body),
            64 * 1024,
        )
        .and_then(|b| {
            serde_json::from_slice::<live_proto::bots::Roster>(&b).map_err(|_| Error::Protocol)
        })
        .map(Reply::Roster)
        .map_err(|e| match e {
            Error::Status(code @ (404 | 409)) => {
                let message = self.last_message.borrow().clone();
                eprintln!(
                    "live: roster: the server answered {code} for session {session} as {}: {message}",
                    user.gamertag
                );
                if code == 404 && message == "no such endpoint" {
                    // No roster endpoint here: not a session the server lacks.
                    CANNOT_ACCESS_SERVICE
                } else {
                    MATCH_INVALID_SESSION
                }
            }
            Error::Status(400 | 413 | 422) => INVALID_ARGUMENT,
            _ => e.result(),
        })
    }
    fn identities(&self, accounts: &[Account]) -> Result<BTreeMap<u64, Identity>, Error> {
        let mut users = BTreeMap::new();
        for a in accounts {
            if users.contains_key(&a.xuid) {
                continue;
            }
            let user = Identity {
                xuid: a.xuid,
                gamertag: a.gamertag.clone(),
                key: a.key.clone().ok_or(Error::Status(401))?,
            };
            let path = format!("/accounts/by-xuid/{}/keys", Xuid(a.xuid));
            let keys: AccountKeys = self.json(|| self.request("GET", &path, &user, lxm::READ))?;
            if !keys.keys.iter().any(|k| {
                k.valid_to.is_none()
                    && k.kid == user.key.kid()
                    && PublicKey::from_jwk(&k.jwk).is_ok_and(|p| p == *user.key.public())
            }) {
                return Err(Error::Status(401));
            }
            users.insert(a.xuid, user);
        }
        Ok(users)
    }
    fn event(&self, user: &Identity, kind: &str, presence: &Presence) -> Result<(), Error> {
        let body = EventBody::new(
            &user.key,
            &self.author(user),
            &streams::presence(Xuid(user.xuid)),
            kind,
            presence_data(
                Xuid(user.xuid),
                presence,
                (kind != types::SIGNED_OUT).then_some(&self.software),
            ),
            time::OffsetDateTime::now_utc(),
        )
        .sign(&user.key);
        self.retried(
            || {
                self.request("POST", "/events", user, lxm::EVENTS_WRITE)
                    .set("content-type", "application/jose")
            },
            Some(&body),
            64 * 1024,
        )?;
        Ok(())
    }
    fn fetch(&self, user: &Identity, name: &'static str, id: u32) -> Result<File, Error> {
        use live_proto::hopper::{FULL_HOPPER_QUERY, HALO_2_HOPPER_FILE};

        let path = format!("/titles/4D530064/files/{name}");
        let download = |path: &str| {
            self.retried(|| self.request("GET", path, user, lxm::READ), None, MAX_FILE)
        };
        let bytes = if name == HALO_2_HOPPER_FILE {
            let full = format!("{path}?{FULL_HOPPER_QUERY}");
            let bytes = match download(&full) {
                Err(Error::Status(400 | 404)) => download(&path)?,
                result => result?,
            };
            let has_map_pack = self.maps.as_ref().is_some_and(|maps| maps.has_map_pack());
            let (file, hoppers) = console_hopper_file(bytes, has_map_pack).map_err(|_| Error::Protocol)?;
            self.addon_hoppers.store(hoppers, Ordering::Release);
            file
        } else {
            download(&path)?
        };
        Ok(File {
            id,
            bytes: bytes.into(),
        })
    }
    /// Fresh single-use `read` tokens for the first account signed in on
    /// this console, for a GET that counts a mod download
    /// ([`crate::maps::Fetch::get_counted`]); `None` when signed out.
    fn reader(&self) -> Option<crate::maps::Reader> {
        let server = self.connection.as_ref()?.id.clone();
        let user = self.active.as_ref()?.users.values().next()?.clone();
        let author = self.author(&user);
        Some(Arc::new(move || {
            Some(issue_token(&user.key, &author, &server, lxm::READ, now()))
        }))
    }
    fn team_json<T: DeserializeOwned>(&self, user: &Identity, path: &str) -> Result<T, Error> {
        serde_json::from_slice(&self.retried(
            || self.request("GET", path, user, lxm::READ),
            None,
            MAX_FILE,
        )?)
        .map_err(|_| Error::Protocol)
    }
    fn teams_request(
        &self,
        user: &Identity,
        request: TeamRequest,
    ) -> Result<Vec<live_proto::team::Team>, Error> {
        use live_proto::team::{Action, Identity as TeamIdentity};
        let teams = match request {
            TeamRequest::User(uid) => {
                let page: live_proto::Page<live_proto::team::Team> =
                    self.team_json(user, &format!("/accounts/by-xuid/{uid}/teams"))?;
                if page.items.len() > 8
                    || page.next.is_some()
                    || page
                        .items
                        .iter()
                        .any(|t| !t.members.contains_key(&uid) && !t.recruits.contains_key(&uid))
                    || page
                        .items
                        .iter()
                        .map(|t| t.id)
                        .collect::<std::collections::BTreeSet<_>>()
                        .len()
                        != page.items.len()
                {
                    return Err(Error::Protocol);
                }
                page.items
            }
            TeamRequest::Team(uid) => self.fetch_team(user, uid)?,
            TeamRequest::Change(mut action) => {
                if let Action::Recruit { target, .. } = &mut action {
                    if target.xuid.0 == 0 {
                        let part = path_part(&target.gamertag);
                        let account: live_proto::AccountDetail = self
                            .team_json(user, &format!("/accounts/{part}"))
                            .map_err(|e| {
                                if matches!(e, Error::Status(404)) {
                                    Error::Team(live_proto::team::TeamError::UserNotFound)
                                } else {
                                    e
                                }
                            })?;
                        *target = TeamIdentity {
                            xuid: account.summary.xuid,
                            gamertag: account.summary.gamertag.to_string(),
                        };
                    } else {
                        *target = self
                            .team_json(user, &format!("/accounts/by-xuid/{}", target.xuid))
                            .map_err(|e| {
                                if matches!(e, Error::Status(404)) {
                                    Error::Team(live_proto::team::TeamError::UserNotFound)
                                } else {
                                    e
                                }
                            })?;
                    }
                }
                let body = EventBody::new(
                    &user.key,
                    &self.author(user),
                    &format!("team-{}", action.id()),
                    action.kind(),
                    serde_json::to_value(&action).map_err(|_| Error::Protocol)?,
                    time::OffsetDateTime::now_utc(),
                )
                .sign(&user.key);
                self.retried(
                    || {
                        self.request("POST", "/events", user, lxm::EVENTS_WRITE)
                            .set("content-type", "application/jose")
                    },
                    Some(&body),
                    MAX_FILE,
                )?;
                if matches!(action, Action::Delete { .. }) {
                    vec![]
                } else {
                    self.fetch_team(user, action.id())?
                }
            }
        };
        if teams
            .iter()
            .any(|t| live_proto::team::validate_team(t).is_err())
        {
            return Err(Error::Protocol);
        }
        Ok(teams)
    }
    fn fetch_team(&self, user: &Identity, id: Xuid) -> Result<Vec<live_proto::team::Team>, Error> {
        #[derive(serde::Deserialize)]
        struct Detail {
            team: live_proto::team::Team,
        }
        let reply: Detail = self.team_json(user, &format!("/teams/{id}"))?;
        if reply.team.id != id {
            return Err(Error::Protocol);
        }
        Ok(vec![reply.team])
    }
    fn matchmaking(
        &self,
        user: &Identity,
        ticket: &live_proto::matchmaking::Ticket,
        waiting: Option<&live_proto::matchmaking::Assignment>,
    ) -> Result<Reply, Error> {
        use crate::matchmaking::{Outcome, QueueAction, Step, queue_action};

        if let Some(step) = self.playlist_step(ticket.hopper) {
            return Ok(Reply::Matchmaking(Box::new(step)));
        }
        let put = |body: &str| {
            self.response(
                self.request("PUT", "/matchmaking/queue", user, lxm::SESSIONS_WRITE)
                    .set("content-type", "application/json"),
                Some(body),
                64 * 1024,
            )
        };
        let body = serde_json::to_string(ticket).map_err(|_| Error::Protocol)?;
        let answer = match put(&body) {
            Err(Error::Status(400)) => put(&without_map_pack(ticket)?),
            result => result,
        };
        let bytes = match answer {
            Err(Error::Status(404)) => return Ok(Reply::MatchmakingUnsupported),
            Err(error) if error.retryable() => {
                // Allocation may outlast the HTTP timeout. Let the search
                // resubmit the same ticket with a fresh sessions.write token.
                return Ok(Reply::Matchmaking(Box::new(Step::RefreshQueue)));
            }
            other => other?,
        };
        let me = Xuid(user.xuid);
        let value = serde_json::from_slice(&bytes).map_err(|_| Error::Protocol)?;
        let step = match queue_action(value, ticket.hopper, me).ok_or(Error::Protocol)? {
            // The browser has no UDP and no threads for the echoes: its
            // ticket says so (`browser`) and Live matches it without samples.
            QueueAction::Probe(..) if ticket.browser => Step::Retry(Vec::new()),
            QueueAction::Probe(candidates, region_echoes) => {
                let connection = self.connection.as_ref().ok_or(Error::Protocol)?;
                // Echo targets carry a validated region code. Only the discovery
                // origin may receive a bearer, including on a failed upgrade.
                let mut probes = Vec::new();
                for probe in region_echoes {
                    let mut url = Url::parse(&format!("{}/hosts/regions/{}/echo", connection.api, probe.region))
                        .map_err(|_| Error::Protocol)?;
                    let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
                    url.set_scheme(scheme).map_err(|_| Error::Protocol)?;
                    let token = issue_token(&user.key, &self.author(user), &connection.id, lxm::SESSIONS_RELAY, now());
                    probes.push((probe, url, token));
                }
                let samples = std::thread::scope(|scope| {
                    let mut pending = Vec::new();
                    for (probe, url, token) in probes {
                        let task = std::thread::Builder::new()
                            .name("live-region-qos".into())
                            .spawn_scoped(scope, move || crate::tunnel_client::region_echo(url.as_str(), &token));
                        pending.push((probe, task));
                    }
                    let mut samples = crate::qos::measure(candidates, Duration::from_millis(450))
                        .map_err(|_| Error::Transport)?;
                    for (probe, task) in pending {
                        samples.push(live_proto::matchmaking::Sample {
                            target: probe.xuid,
                            generation: probe.generation,
                            rtt_ms: task.ok().and_then(|t| t.join().ok()).flatten(),
                        });
                    }
                    Ok::<_, Error>(samples)
                })?;
                Step::Retry(samples)
            }
            QueueAction::Wait => Step::Retry(Vec::new()),
            QueueAction::WaitForHost(assignment) => Step::WaitingForHost(assignment),
            QueueAction::Host(assignment) => Step::Complete(Outcome::Host(assignment)),
            QueueAction::Join {
                session_id,
                frames_from_host,
            } => self.matchmaking_join(user, ticket.hopper, &session_id, frames_from_host, waiting)?,
        };
        Ok(Reply::Matchmaking(Box::new(step)))
    }
    /// What a search of `hopper` does before it queues: waits while the map
    /// variants of its entries are fetched and built, on a thread of their
    /// own, and stops with the reason when this console cannot have one.
    fn playlist_step(&self, hopper: u32) -> Option<crate::matchmaking::Step> {
        use crate::matchmaking::{Outcome, Step};

        let (Some(gate), Some(c)) = (&self.maps, &self.connection) else {
            return None;
        };
        let fetch = crate::maps::HttpFetch { agent: &self.agent, api: &c.api, reader: self.reader() };
        match gate.playlists().check(gate, &fetch, hopper) {
            Ok(true) => None,
            Ok(false) => {
                crate::playlist_variants::start(gate, &c.api, hopper);
                Some(Step::PreparingMaps)
            }
            Err(why) if crate::playlist_variants::passing(&why) => {
                eprintln!("live: playlist {}: {why}", hopper + 1);
                Some(match gate.playlists().entries(hopper) {
                    None => Step::PlaylistUnread(crate::playlist_variants::unread(hopper)),
                    Some(_) => Step::RefreshQueue,
                })
            }
            Err(why) => Some(Step::Complete(Outcome::MapUnavailable(why.to_string()))),
        }
    }
    /// Why a search outside the queue stops before it can end with this
    /// console hosting `hopper`: its map variants were never read, so the
    /// draw could not tell which entries have one.
    fn playlist_unread(&self, hopper: u32) -> Option<String> {
        let (Some(gate), Some(c)) = (&self.maps, &self.connection) else {
            return None;
        };
        let fetch = crate::maps::HttpFetch { agent: &self.agent, api: &c.api, reader: self.reader() };
        gate.playlists().read(gate, &fetch, hopper).err()
    }
    /// Fetches and builds the map variants of `hopper`'s entries; whether
    /// they are all here now.
    fn playlist_ready(&self, hopper: u32) -> bool {
        let (Some(gate), Some(c)) = (&self.maps, &self.connection) else {
            return true;
        };
        let agent = crate::maps::download_agent();
        let fetch = crate::maps::HttpFetch { agent: &agent, api: &c.api, reader: self.reader() };
        match gate.playlists().ensure(gate, &fetch, hopper) {
            Ok(()) => true,
            Err(why) => {
                eprintln!("live: playlist {}: {why}", hopper + 1);
                false
            }
        }
    }
    fn matchmaking_join(
        &self,
        user: &Identity,
        hopper: u32,
        session_id: &str,
        frames_from_host: bool,
        waiting: Option<&live_proto::matchmaking::Assignment>,
    ) -> Result<crate::matchmaking::Step, Error> {
        use crate::matchmaking::{DedicatedJoin, HostAction, Outcome, Step, host_action, join_assignment};

        let mut rows = match self.fetch_match(user, session_id) {
            Err(Error::Status(403 | 404 | 410)) if frames_from_host || waiting.is_some() => {
                return Ok(Step::RequeueDedicated);
            }
            Err(e) if e.retryable() && (frames_from_host || waiting.is_some()) => {
                return Ok(Step::RequeueDedicated);
            }
            Err(Error::Status(404)) => return Ok(Step::Retry(Vec::new())),
            result => result?,
        };
        let Some(row) = rows.pop() else {
            return Ok(if frames_from_host || waiting.is_some() {
                Step::RequeueDedicated
            } else {
                Step::Retry(Vec::new())
            });
        };
        row.advertisement.validate().map_err(|_| Error::Protocol)?;
        let Some(assignment) = join_assignment(&row, waiting, hopper, Xuid(user.xuid), frames_from_host)
        else {
            return if frames_from_host {
                Ok(Step::RequeueDedicated)
            } else {
                Err(Error::Protocol)
            };
        };
        if row.xnkid != session_id {
            return Err(Error::Protocol);
        }

        if let Some(lease) = &assignment.host_lease {
            if !crate::matchmaking::valid_host_lease(lease) {
                return Err(Error::Protocol);
            }
            let host = match self.team_json(user, &format!("/hosts/{lease}")) {
                Err(Error::Status(403 | 404 | 410)) => return Ok(Step::RequeueDedicated),
                Err(e) if e.retryable() => return Ok(Step::WaitingForHost(assignment.clone())),
                result => result?,
            };
            let api = &self.connection.as_ref().ok_or(Error::Protocol)?.api;
            return Ok(match host_action(host, assignment, session_id, api) {
                HostAction::Wait => Step::WaitingForHost(assignment.clone()),
                HostAction::Requeue => Step::RequeueDedicated,
                HostAction::Join { route, region } => Step::CheckDedicated(Box::new(DedicatedJoin {
                    row,
                    hopper,
                    route,
                    region,
                    frames_from_host,
                    tunnel: None,
                    checking_since: None,
                })),
            });
        }

        if frames_from_host {
            // A lease-bearing queue reply can race a peer fallback in Find.
            return Ok(Step::RequeueDedicated);
        }
        if assignment.id != session_id
            || !crate::matchmaking::valid_address(row.endpoint.addr, row.endpoint.port)
        {
            return Err(Error::Protocol);
        }
        let kid = crate::sessions::wire_id(session_id).ok_or(Error::Protocol)?;
        let retry = Step::Retry(Vec::new());
        if !self.map_ready(&row, true) {
            return Ok(retry);
        }
        // The host's LAN address first when the read gave one (this console
        // is behind the host's NAT), then its public endpoint.
        let (_, ready) =
            crate::qos::ready_at(&row.reach_order(), kid, self.replication.get());
        Ok(Step::after_qos(ready, retry, || Outcome::Join {
            rows: vec![row],
            frames_from_host,
            dedicated: None,
            tunnel: None,
        }))
    }
    fn join_dedicated(
        &self,
        user: &Identity,
        join: &crate::matchmaking::DedicatedJoin,
    ) -> Result<crate::matchmaking::Step, Error> {
        use crate::matchmaking::{DEDICATED_CHECK, DedicatedJoin, DedicatedMatch, Outcome, Step};

        if !self.map_ready(&join.row, true) {
            return Ok(Step::RequeueDedicated);
        }
        let tunnel = if let Some(url) = &join.route.tunnel_url {
            match join.tunnel.clone().filter(|kept| !kept.closed()) {
                Some(kept) => Some((join.route.address, kept)),
                None => {
                    let server = &self.connection.as_ref().ok_or(Error::Protocol)?.id;
                    let bearer =
                        issue_token(&user.key, &self.author(user), server, lxm::SESSIONS_RELAY, now());
                    match crate::connect_tunnel(url.as_str(), &bearer) {
                        Ok(handle) => Some((join.route.address, handle)),
                        Err(_) => return Ok(Step::RequeueDedicated),
                    }
                }
            }
        } else {
            None
        };
        let kid = crate::sessions::wire_id(&join.row.session_id).ok_or(Error::Protocol)?;
        let qos_base = tunnel
            .as_ref()
            .map_or(join.route.address, |(_, handle)| handle.qos_base());
        let ready = crate::qos::ready_to_join(qos_base, kid, self.replication.get());
        // The browser's tunnel says hello and hears the host's QoS answer
        // over later frames: check again with the same connection until it
        // answers ready, closes, or [`DEDICATED_CHECK`] runs out.
        if WAITS.keeps_unanswered()
            && matches!(ready, Ok(false))
            && let Some((_, handle)) = &tunnel
            && !handle.closed()
        {
            let since = join.checking_since.unwrap_or_else(Instant::now);
            if since.elapsed() < DEDICATED_CHECK {
                return Ok(Step::CheckDedicated(Box::new(DedicatedJoin {
                    tunnel: Some(handle.clone()),
                    checking_since: Some(since),
                    ..join.clone()
                })));
            }
        }
        Ok(Step::after_qos(ready, Step::RequeueDedicated, || {
            let mut row = join.row.clone();
            join.route.apply(&mut row);
            self.saw(std::slice::from_ref(&row));
            Outcome::Join {
                rows: vec![row],
                frames_from_host: join.frames_from_host,
                dedicated: Some(DedicatedMatch {
                    hopper: join.hopper,
                    route: join.route.clone(),
                }),
                tunnel,
            }
        }))
    }
    fn matches_request(
        &self,
        user: &Identity,
        request: MatchRequest,
    ) -> Result<Vec<live_proto::session::Session>, Error> {
        use live_proto::session;
        let items = match request {
            MatchRequest::Create {
                session: new,
                assignment,
            } => {
                vec![self.create_match(Writer::Account(user), &new, assignment.as_deref())?]
            }
            MatchRequest::Queue { .. }
            | MatchRequest::JoinDedicated(_)
            | MatchRequest::PreparePlaylist(_)
            | MatchRequest::Browse { .. } => {
                return Err(Error::Protocol);
            }
            MatchRequest::Update { id, update } => {
                self.write_match_update(Writer::Account(user), &id, &update)?;
                self.fetch_match(user, &id)?
            }
            MatchRequest::Delete(id) => {
                self.match_event(user, &id, session::DELETED, json!({"reason":"closed"}))?;
                Vec::new()
            }
            MatchRequest::Players { id, joined, left } => {
                self.match_players(Writer::Account(user), &id, &joined, &left)?;
                Vec::new()
            }
            MatchRequest::Find(id) => match self.fetch_match(user, &id) {
                Err(Error::Status(404)) => Vec::new(),
                // Finding a session by id is how a join starts: its map is
                // made ready first, or the session is not found.
                Ok(items) => items
                    .into_iter()
                    .filter(|s| self.map_ready(s, true))
                    .collect(),
                Err(e) => return Err(e),
            },
            MatchRequest::Search {
                limit,
                attributes,
                optimatch,
            } => {
                // A party searches here, not in the queue. One that cannot
                // have a map of the playlist joins no one: it hosts, and its
                // host draws from the entries that are left.
                if limit != 0
                    && let Some(hopper) = optimatch.as_ref().and_then(|q| u32::try_from(q.hopper).ok())
                    && !self.playlist_ready(hopper)
                {
                    return Ok(Vec::new());
                }
                let attributes = serde_json::to_string(&attributes).map_err(|_| Error::Protocol)?;
                let search = |optimatch: Option<&str>| {
                    let mut filter = url::form_urlencoded::Serializer::new(String::new());
                    filter.append_pair("attributes", &attributes);
                    if let Some(optimatch) = optimatch {
                        filter.append_pair("optimatch", optimatch);
                    }
                    self.team_json::<live_proto::Page<session::Session>>(
                        user,
                        &format!("/sessions?state=open&limit={}&{}", limit.max(1), filter.finish()),
                    )
                };
                let page = if let Some(q) = optimatch {
                    let query = serde_json::to_string(&q).map_err(|_| Error::Protocol)?;
                    match search(Some(&query)) {
                        Err(Error::Status(400)) => search(Some(&without_map_pack(&q)?)),
                        result => result,
                    }?
                } else {
                    search(None)?
                };
                if page.items.len() > limit as usize && limit != 0 {
                    return Err(Error::Protocol);
                }
                if limit == 0 {
                    Vec::new()
                } else {
                    page.items
                        .into_iter()
                        .filter(|s| self.map_ready(s, false))
                        .collect()
                }
            }
        };
        self.remember_matches(&items)?;
        Ok(items)
    }

    fn browse_matches(
        &self,
        user: &Identity,
        limit: u32,
        query: &live_proto::optimatch::Query,
        filters: &live_proto::session::BrowserFilters,
    ) -> Result<Reply, Error> {
        let query_json = serde_json::to_string(query).map_err(|_| Error::Protocol)?;
        let filters_json = serde_json::to_string(filters).map_err(|_| Error::Protocol)?;
        let search = |query: &str| {
            let mut params = url::form_urlencoded::Serializer::new(String::new());
            params
                .append_pair("state", "open")
                .append_pair("limit", &limit.max(1).to_string())
                .append_pair("optimatch", query)
                .append_pair("browser_variants", "true");
            if filters != &live_proto::session::BrowserFilters::default() {
                params.append_pair("filters", &filters_json);
            }
            self.team_json::<BrowserPage>(user, &format!("/sessions?{}", params.finish()))
        };
        let mut page = match search(&query_json) {
            Err(Error::Status(400)) => search(&without_map_pack(query)?),
            result => result,
        }?;
        if page.items.len() > limit as usize && limit != 0 {
            return Err(Error::Protocol);
        }
        if limit == 0 {
            page.items.clear();
        }
        page.items.retain(|s| self.map_ready(s, false));
        self.remember_matches(&page.items)?;
        Ok(Reply::BrowserMatches(page))
    }

    fn remember_matches(&self, items: &[live_proto::session::Session]) -> Result<(), Error> {
        use live_proto::session;
        for item in items {
            item.advertisement.validate().map_err(|_| Error::Protocol)?;
            if !session::valid_id(&item.session_id)
                || item.xnkid != item.session_id
                || !crate::matchmaking::valid_address(item.endpoint.addr, item.endpoint.port)
            {
                return Err(Error::Protocol);
            }
        }
        self.saw(items);
        Ok(())
    }
    /// Keeps recent sessions, for a guest's game start (the host's
    /// skulls) and its co-op join screen (the campaign, the host).
    fn saw(&self, sessions: &[live_proto::session::Session]) {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        for s in sessions {
            seen.remember(s);
        }
    }
    /// Whether a session's map can be had (docs/formats/content/maps.md §5): checked for a
    /// search result, made ready (downloaded) for a join. A refusal is
    /// printed with its reason and the session is dropped; a refused join of
    /// a custom game on a map variant is told to its host
    /// (`crate::rtc::refusals`).
    fn map_ready(&self, s: &live_proto::session::Session, join: bool) -> bool {
        if s.advertisement.hopper_id.is_some()
            && self.maps.as_ref().is_none_or(|gate| !gate.has_map_pack())
            && let Some(map) = s
                .advertisement
                .map
                .as_deref()
                .filter(|map| content::map_pack::is_map_name(map))
        {
            eprintln!(
                "live: not joining {}'s game: {map:?} requires the Multiplayer Map Pack (h2 import-mappack)",
                s.host_gamertag,
            );
            return false;
        }
        let (Some(gate), Some(c)) = (&self.maps, &self.connection) else {
            return true;
        };
        // A join may download a layer of tens of MB: not under the worker's
        // whole-request timeout ([`crate::maps::download_agent`]).
        let downloads = join.then(crate::maps::download_agent);
        let fetch = crate::maps::HttpFetch {
            agent: downloads.as_ref().unwrap_or(&self.agent),
            api: &c.api,
            // A join that installs the map counts as its download.
            reader: join.then(|| self.reader()).flatten(),
        };
        // The host of a playlist's session draws the entry after the players
        // are in: its map variants are made ready now, whichever is drawn.
        if join
            && let Some(hopper) = s.advertisement.hopper_id
            && let Err(why) = gate.playlists().ensure(gate, &fetch, hopper)
        {
            eprintln!("live: not joining {}'s game: {why}", s.host_gamertag);
            return false;
        }
        if s.advertisement.map_id.is_none() {
            return true;
        }
        let result = if join {
            gate.prepare(&fetch, &s.advertisement).map(|dir| {
                if let Some(dir) = dir {
                    eprintln!(
                        "live: {}'s map is ready in {}",
                        s.host_gamertag,
                        dir.display()
                    );
                }
            })
        } else {
            gate.check(&fetch, &s.advertisement).map(|_| ())
        };
        match result {
            Ok(()) => true,
            Err(why) => {
                eprintln!("live: not joining {}'s game: {why}", s.host_gamertag);
                if join {
                    crate::rtc::refusals::say(s, &why);
                }
                false
            }
        }
    }
    fn fetch_match(
        &self,
        user: &Identity,
        id: &str,
    ) -> Result<Vec<live_proto::session::Session>, Error> {
        #[derive(serde::Deserialize)]
        struct Detail {
            session: live_proto::session::Session,
        }
        let detail: Detail = self.team_json(user, &format!("/sessions/{id}"))?;
        if detail.session.session_id != id {
            return Err(Error::Protocol);
        }
        self.saw(std::slice::from_ref(&detail.session));
        Ok(if detail.session.state == "open" {
            vec![detail.session]
        } else {
            Vec::new()
        })
    }
    fn match_players(
        &self,
        writer: Writer<'_>,
        id: &str,
        joined: &[Xuid],
        left: &[Xuid],
    ) -> Result<(), Error> {
        use live_proto::session;
        let events = left
            .iter()
            .map(|x| (session::LEFT, x))
            .chain(joined.iter().map(|x| (session::JOINED, x)));
        let mut last = Ok(());
        for (kind, xuid) in events {
            if let Err(e) = self.write_match_event(writer, id, kind, json!({ "xuid": xuid })) {
                let why = match e {
                    Error::Status(n) => format!("status {n}"),
                    _ => "no answer".to_owned(),
                };
                eprintln!("live: session {id}: {kind} for {xuid} refused ({why})");
                last = Err(e);
            }
        }
        last
    }

    fn write_match_update(
        &self,
        writer: Writer<'_>,
        id: &str,
        update: &live_proto::session::Update,
    ) -> Result<(), Error> {
        let write = |update: &live_proto::session::Update| {
            let data = serde_json::to_value(update).map_err(|_| Error::Protocol)?;
            self.write_match_event(writer, id, live_proto::session::UPDATED, data)
        };
        match write(update) {
            // The old strict payload decoder rejects unknown fields.
            Err(Error::Status(400)) if update.browser.is_some() => {
                write(&live_proto::session::Update { browser: None, ..update.clone() })
            }
            result => result,
        }
    }

    fn match_event(
        &self,
        user: &Identity,
        id: &str,
        kind: &str,
        data: serde_json::Value,
    ) -> Result<(), Error> {
        self.write_match_event(Writer::Account(user), id, kind, data)
    }

    fn write_match_event(
        &self,
        writer: Writer<'_>,
        id: &str,
        kind: &str,
        data: serde_json::Value,
    ) -> Result<(), Error> {
        let (author, key) = writer.signer(self);
        let body = EventBody::new(
            key,
            &author,
            &live_proto::session::stream(id),
            kind,
            data,
            time::OffsetDateTime::now_utc(),
        );
        let jws = live_proto::sign::sign_batch(key, &[body]);
        let path = format!("/sessions/{id}/events");
        self.retried(
            || {
                writer
                    .post(self, &path)
                    .set("content-type", "application/jose")
            },
            Some(&jws),
            MAX_FILE,
        )?;
        Ok(())
    }

    fn social_event(
        &self,
        user: &Identity,
        recipient: Xuid,
        kind: &str,
        data: serde_json::Value,
    ) -> Result<(), Error> {
        self.signed_event(user, &live_proto::mailbox::stream(recipient), kind, data)
    }
    fn friend_requested(&self, user: &Identity, to: Xuid) -> Result<(), Error> {
        self.account_event(
            user,
            types::FRIEND_REQUESTED,
            serde_json::to_value(live_proto::FriendEventData {
                from: Xuid(user.xuid),
                to,
            })
            .map_err(|_| Error::Protocol)?,
        )
    }
    /// A friend event on the player's own account stream.
    fn account_event(
        &self,
        user: &Identity,
        kind: &str,
        data: serde_json::Value,
    ) -> Result<(), Error> {
        self.signed_event(user, &streams::account(Xuid(user.xuid)), kind, data)
    }
    fn signed_event(
        &self,
        user: &Identity,
        stream: &str,
        kind: &str,
        data: serde_json::Value,
    ) -> Result<(), Error> {
        let body = EventBody::new(
            &user.key,
            &self.author(user),
            stream,
            kind,
            data,
            time::OffsetDateTime::now_utc(),
        )
        .sign(&user.key);
        self.retried(
            || {
                self.request("POST", "/events", user, lxm::EVENTS_WRITE)
                    .set("content-type", "application/jose")
            },
            Some(&body),
            MAX_FILE,
        )?;
        Ok(())
    }
    /// The player's pending invitations and text messages.
    fn mailbox(
        &self,
        user: &Identity,
    ) -> Result<
        (
            Vec<live_proto::mailbox::Invite>,
            Vec<live_proto::mailbox::TextMessage>,
        ),
        Error,
    > {
        let page: live_proto::mailbox::Mailbox = self.team_json(
            user,
            &format!("/accounts/by-xuid/{}/mailbox", Xuid(user.xuid)),
        )?;
        if page.items.len() > 100
            || page.items.iter().any(|v| {
                v.to != Xuid(user.xuid)
                    || !live_proto::session::valid_id(&v.session_id)
                    || v.gamertag.len() > 15
                    || !v.gamertag.is_ascii()
            })
        {
            return Err(Error::Protocol);
        }
        if page.messages.len() > live_proto::mailbox::TEXT_BOX_MAX
            || page.messages.iter().any(|v| {
                v.to != Xuid(user.xuid)
                    || v.gamertag.len() > 15
                    || !v.gamertag.is_ascii()
                    || !live_proto::mailbox::valid_text(&v.text)
            })
        {
            return Err(Error::Protocol);
        }
        Ok((page.items, page.messages))
    }
    fn friends_for(&self, user: &Identity) -> Result<live_proto::Friends, Error> {
        self.team_json(
            user,
            &format!(
                "/accounts/{}/friends",
                url::form_urlencoded::byte_serialize(user.gamertag.as_bytes()).collect::<String>()
            ),
        )
    }
    fn social_request(&self, user: &Identity, request: &SocialRequest) -> Result<Reply, Error> {
        use live_proto::mailbox::{self, Answer};
        match request {
            SocialRequest::Refresh => {
                let friends = self.friends_for(user)?;
                let (invites, messages) = self.mailbox(user)?;
                let sessions = self.matches_request(
                    user,
                    MatchRequest::Search {
                        limit: 1000,
                        attributes: BTreeMap::new(),
                        optimatch: None,
                    },
                )?;
                Ok(Reply::Social(SocialSnapshot {
                    friends,
                    invites,
                    messages,
                    sessions,
                }))
            }
            SocialRequest::Send { to, session_id } => {
                for recipient in to {
                    self.social_event(
                        user,
                        *recipient,
                        mailbox::SENT,
                        json!({"from":Xuid(user.xuid),"session_id":session_id}),
                    )?;
                }
                Ok(Reply::Done)
            }
            SocialRequest::Text { to, text } => {
                let text: String = text.chars().take(live_proto::mailbox::TEXT_MAX).collect();
                for recipient in to {
                    self.social_event(
                        user,
                        *recipient,
                        mailbox::TEXT_SENT,
                        json!({"from":Xuid(user.xuid),"text":text}),
                    )
                    // Only friends may message: say so as an unknown friend.
                    .map_err(|e| match e {
                        Error::Status(403) => Error::Status(404),
                        e => e,
                    })?;
                }
                Ok(Reply::Done)
            }
            SocialRequest::TextDelete(deleted) => {
                self.social_event(
                    user,
                    Xuid(user.xuid),
                    mailbox::TEXT_DELETED,
                    serde_json::to_value(deleted).map_err(|_| Error::Protocol)?,
                )?;
                Ok(Reply::Done)
            }
            SocialRequest::Answer(answer) => {
                let invite = self
                    .mailbox(user)?
                    .0
                    .into_iter()
                    .find(|v| v.id == answer.invite_id && v.session_id == answer.session_id)
                    .ok_or(Error::Status(404))?;
                self.social_event(
                    user,
                    Xuid(user.xuid),
                    mailbox::ANSWERED,
                    serde_json::to_value(answer).map_err(|_| Error::Protocol)?,
                )?;
                Ok(if answer.answer == Answer::Accept {
                    Reply::InviteAccepted(invite)
                } else {
                    Reply::Done
                })
            }
            SocialRequest::FriendAnswer { from, accept } => {
                self.account_event(
                    user,
                    if *accept {
                        types::FRIEND_ACCEPTED
                    } else {
                        types::FRIEND_DECLINED
                    },
                    serde_json::to_value(live_proto::FriendEventData {
                        from: *from,
                        to: Xuid(user.xuid),
                    })
                    .map_err(|_| Error::Protocol)?,
                )?;
                Ok(Reply::Done)
            }
            SocialRequest::FriendRequest { to } => {
                self.friend_requested(user, *to)?;
                Ok(Reply::Done)
            }
            SocialRequest::FriendRequestByName(tag) => {
                #[derive(serde::Deserialize)]
                struct Found {
                    xuid: Xuid,
                }
                let found: Found = self.team_json(
                    user,
                    &format!(
                        "/accounts/{}",
                        url::form_urlencoded::byte_serialize(tag.as_bytes())
                            .collect::<String>()
                            .replace('+', "%20")
                    ),
                )?;
                self.friend_requested(user, found.xuid)?;
                Ok(Reply::Done)
            }
            SocialRequest::FriendRemove { friend } => {
                self.account_event(
                    user,
                    types::FRIEND_REMOVED,
                    serde_json::to_value(live_proto::FriendRemovedData {
                        by: Xuid(user.xuid),
                        friend: *friend,
                    })
                    .map_err(|_| Error::Protocol)?,
                )?;
                Ok(Reply::Done)
            }
            SocialRequest::Join { from, session_id } => {
                let friends = self.friends_for(user)?;
                if !friends.friends.iter().any(|f| f.xuid == *from) {
                    return Err(Error::Status(403));
                }
                let row = self
                    .fetch_match(user, session_id)?
                    .into_iter()
                    .find(|v| v.host_xuid == *from)
                    .ok_or(Error::Status(404))?;
                Ok(Reply::InviteAccepted(crate::join_resolver::friend_join(
                    row,
                    Xuid(user.xuid),
                )))
            }
            SocialRequest::JoinLink(id) => {
                let Some(row) = self.fetch_match(user, id)?.into_iter().next() else {
                    return Ok(Reply::JoinLink(Err(
                        "This game is no longer available.".into()
                    )));
                };
                let friend =
                    if row.advertisement.visibility == live_proto::session::Visibility::Friends {
                        self.friends_for(user)?
                            .friends
                            .iter()
                            .any(|f| f.xuid == row.host_xuid)
                    } else {
                        false
                    };
                let viewer = Xuid(user.xuid);
                if !crate::matchmaking::valid_address(row.endpoint.addr, row.endpoint.port) {
                    return Ok(Reply::JoinLink(Err(
                        "This game has an invalid host address.".into(),
                    )));
                }
                Ok(Reply::JoinLink(
                    row.check_join_link(Some(viewer), |_, _| friend)
                        .map(|()| crate::join_resolver::friend_join(row, viewer)),
                ))
            }
        }
    }
    /// Runs one command and answers it.
    fn handle(&mut self, mut command: Command) {
        let result = self.run(&command);
        if result.is_ok()
            && let Work::Presence { user, .. } = &command.work
            && let Some(active) = self.active.as_mut()
        {
            // A newer presence went through: nothing older is owed.
            active.unsent.remove(user);
        }
        if let Err(error) = result
            && !command.session.cancelled()
        {
            self.metrics.last_error.store(error, Ordering::Release);
            if let Work::Presence { user, value } = &command.work {
                self.presence_failed(&command.session, *user, value, error);
            }
        }
        if let Some(then) = command.then.take() {
            then(result.clone());
        }
        command.result.finish(result);
    }
    fn run(&mut self, c: &Command) -> Result<Reply, u32> {
        if matches!(c.work, Work::Wake) {
            self.cancelled();
            return Ok(Reply::Done);
        }
        if c.session.cancelled() {
            return Err(NO_SESSION);
        }
        if self.publisher.is_some() {
            match &c.work {
                Work::Match(request) => return self.publish_host_match(&c.session, request),
                Work::Logon(accounts) if accounts.is_empty() => {}
                _ => return Err(NO_USER),
            }
        }
        match &c.work {
            Work::Logon(accounts) => {
                self.sign_out();
                self.discover().map_err(Error::result)?;
                let users = self.identities(accounts).map_err(Error::result)?;
                let mut signed = Vec::new();
                for user in users.values() {
                    if c.session.cancelled() {
                        break;
                    }
                    if let Err(e) = self.event(user, types::SIGNED_IN, &Presence::default()) {
                        for user in signed {
                            let _ = self.event(user, types::SIGNED_OUT, &Presence::default());
                        }
                        return Err(e.result());
                    }
                    signed.push(user);
                }
                if c.session.cancelled() {
                    for user in signed {
                        let _ = self.event(user, types::SIGNED_OUT, &Presence::default());
                    }
                    return Err(NO_SESSION);
                }
                self.active = Some(Active {
                    published: None,
                    session: c.session.clone(),
                    presence: users.keys().map(|u| (*u, Presence::default())).collect(),
                    users,
                    matches: BTreeMap::new(),
                    unsent: BTreeMap::new(),
                    failing_since: None,
                });
                // The first signed-in account signals for the console's
                // WebRTC links (crate::rtc).
                if let (Some(user), Some(connection)) = (
                    self.active.as_ref().and_then(|a| a.users.values().next()),
                    self.connection.as_ref(),
                ) {
                    crate::rtc::set_signer(Some(crate::rtc::Signer::new(
                        &connection.api,
                        &connection.id,
                        Xuid(user.xuid),
                        user.key.clone(),
                    )));
                }
                c.session.status.store(CONNECTED, Ordering::Release);
                Ok(Reply::Logon)
            }
            Work::Change(accounts) => {
                if self
                    .active
                    .as_ref()
                    .is_none_or(|a| a.session.id != c.session.id)
                {
                    return Err(NO_SESSION);
                }
                let users = self.identities(accounts).map_err(Error::result)?;
                let old = self.active.as_ref().unwrap();
                let added: Vec<_> = users
                    .values()
                    .filter(|u| !old.users.contains_key(&u.xuid))
                    .cloned()
                    .collect();
                let removed: Vec<_> = old
                    .users
                    .values()
                    .filter(|u| !users.contains_key(&u.xuid))
                    .cloned()
                    .collect();
                let mut signed = Vec::new();
                let changed = (|| {
                    for user in &added {
                        if c.session.cancelled() {
                            return Err(NO_SESSION);
                        }
                        self.event(user, types::SIGNED_IN, &Presence::default())
                            .map_err(Error::result)?;
                        signed.push(user);
                    }
                    for user in &removed {
                        let ids: Vec<_> = self
                            .active
                            .as_ref()
                            .unwrap()
                            .matches
                            .iter()
                            .filter(|(_, uid)| **uid == user.xuid)
                            .map(|(id, _)| id.clone())
                            .collect();
                        for id in ids {
                            self.match_event(
                                user,
                                &id,
                                live_proto::session::DELETED,
                                json!({"reason":"host_left"}),
                            )
                            .map_err(Error::result)?;
                            self.active.as_mut().unwrap().matches.remove(&id);
                        }
                        if c.session.cancelled() {
                            return Err(NO_SESSION);
                        }
                        self.event(user, types::SIGNED_OUT, &Presence::default())
                            .map_err(Error::result)?;
                    }
                    Ok(())
                })();
                if let Err(error) = changed {
                    // Do not leave newly signed-in accounts orphaned or claim
                    // that a partially applied controller change succeeded.
                    for user in signed {
                        let _ = self.event(user, types::SIGNED_OUT, &Presence::default());
                    }
                    self.sign_out();
                    c.session.status.store(CONNECTION_LOST, Ordering::Release);
                    return Err(error);
                }
                let active = self.active.as_mut().unwrap();
                active.presence.retain(|u, _| users.contains_key(u));
                for user in users.keys() {
                    active.presence.entry(*user).or_default();
                }
                active.users = users;
                Ok(Reply::Done)
            }
            Work::Presence { user, value } => {
                let Some(active) = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                else {
                    return Err(NO_SESSION);
                };
                let identity = active.users.get(user).ok_or(INVALID_USER)?.clone();
                if active.presence.get(user) != Some(value) {
                    self.event(&identity, types::PRESENCE_CHANGED, value)
                        .map_err(Error::result)?;
                    self.active
                        .as_mut()
                        .unwrap()
                        .presence
                        .insert(*user, value.clone());
                }
                Ok(Reply::Done)
            }
            Work::File(name, id) => {
                let Some(active) = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                else {
                    return Err(NO_SESSION);
                };
                let user = active.users.values().next().ok_or(NO_USER)?;
                self.fetch(user, name, *id)
                    .map(Reply::File)
                    .map_err(|e| match e {
                        Error::Status(404) => STORAGE_FILE_NOT_FOUND,
                        _ => e.result(),
                    })
            }
            Work::Match(request) => {
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.values().next().ok_or(NO_USER)?.clone();
                if let MatchRequest::Queue { ticket, waiting } = request {
                    return self.matchmaking(&user, ticket, waiting.as_ref()).map_err(Error::result);
                }
                if let MatchRequest::JoinDedicated(join) = request {
                    return self
                        .join_dedicated(&user, join)
                        .map(|step| Reply::Matchmaking(Box::new(step)))
                        .map_err(Error::result);
                }
                if let MatchRequest::Browse { limit, query, filters } = request {
                    return self
                        .browse_matches(&user, *limit, query, filters)
                        .map_err(Error::result);
                }
                let hosts = match request {
                    MatchRequest::PreparePlaylist(hopper) => Some(*hopper),
                    MatchRequest::Search { limit, optimatch: Some(query), .. } if *limit != 0 => {
                        u32::try_from(query.hopper).ok()
                    }
                    _ => None,
                };
                if let Some(reason) = hosts.and_then(|hopper| self.playlist_unread(hopper)) {
                    use crate::matchmaking::{Outcome, Step};
                    return Ok(Reply::Matchmaking(Box::new(Step::Complete(Outcome::MapUnavailable(reason)))));
                }
                if let MatchRequest::PreparePlaylist(hopper) = request {
                    // One that cannot be had is left out of the draw.
                    self.playlist_ready(*hopper);
                    return Ok(Reply::Matches(Vec::new()));
                }
                let rows = self
                    .matches_request(&user, request.clone())
                    .map_err(|e| match e {
                        Error::Status(404 | 409) => MATCH_INVALID_SESSION,
                        Error::Status(400 | 413 | 422) => INVALID_ARGUMENT,
                        _ => e.result(),
                    })?;
                let active = self.active.as_mut().unwrap();
                match request {
                    MatchRequest::Create { .. } => {
                        if let Some(row) = rows.first() {
                            active.matches.insert(row.session_id.clone(), user.xuid);
                        }
                    }
                    MatchRequest::Delete(id) => {
                        active.matches.remove(id);
                    }
                    _ => {}
                }
                Ok(Reply::Matches(rows))
            }
            Work::Social { user, request } => {
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.get(user).ok_or(NO_USER)?;
                self.social_request(user, request).map_err(|e| match e {
                    Error::Status(404) => FRIEND_NOT_FOUND,
                    Error::Status(400 | 403 | 409) => INVALID_ARGUMENT,
                    _ => e.result(),
                })
            }
            Work::Report { user, request } => {
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.get(user).ok_or(NO_USER)?;
                let body = serde_json::to_string(&request.body).map_err(|_| INVALID_ARGUMENT)?;
                self.response(
                    self.request(
                        "POST",
                        &format!("/accounts/by-xuid/{}/report", request.target),
                        user,
                        lxm::REPORTS_WRITE,
                    )
                    .set("content-type", "application/json"),
                    Some(&body),
                    64 * 1024,
                )
                .map(|_| Reply::Done)
                .map_err(|e| match e {
                    Error::Status(404) => INVALID_USER,
                    Error::Status(400 | 422) => INVALID_ARGUMENT,
                    _ => e.result(),
                })
            }
            Work::MuteList { user } => {
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.get(user).ok_or(NO_USER)?;
                let path = format!("/accounts/by-xuid/{}/mutes", Xuid(user.xuid));
                let list: live_proto::mutes::MuteList = self
                    .json(|| self.request("GET", &path, user, lxm::READ))
                    .map_err(Error::result)?;
                Ok(Reply::Mutes(list.items.iter().map(|e| e.xuid.0).collect()))
            }
            Work::Arbitration { path, body } => {
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                if active.users.is_empty() {
                    return Err(NO_USER);
                }
                let url = format!("/arbitration/{path}");
                // A second registration or report writes nothing on the
                // server, so those ride out an outage; an extension is sent
                // once.
                let repeatable = !path.ends_with("/extend");
                for user in active.users.values() {
                    let build = || self.request("POST", &url, user, lxm::GAMES_WRITE);
                    let sent = if repeatable {
                        self.retried(build, Some(body), 64 * 1024)
                    } else {
                        self.response(build(), Some(body), 64 * 1024)
                    };
                    if let Err(e) = sent {
                        // The title ends a matchmaking lobby whose
                        // registration failed (docs/live/live-hle/live-matchmaking.md
                        // "Arbitration (built)"), so say which call and why.
                        eprintln!(
                            "live: arbitration {path} for {} failed: {}",
                            user.gamertag,
                            e.describe()
                        );
                        return Err(e.result());
                    }
                }
                Ok(Reply::Done)
            }
            Work::Mute { user, target, mute } => {
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.get(user).ok_or(NO_USER)?;
                let path = format!(
                    "/accounts/by-xuid/{}/mutes/{}",
                    Xuid(user.xuid),
                    Xuid(*target)
                );
                let method = if *mute { "PUT" } else { "DELETE" };
                self.retried(
                    || self.request(method, &path, user, lxm::MUTES_WRITE),
                    Some(""),
                    64 * 1024,
                )
                .map(|_| Reply::Done)
                .map_err(Error::result)
            }
            Work::Teams { user, request } => {
                let active = self
                    .active
                    .as_ref()
                    .filter(|s| s.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.get(user).ok_or(NO_USER)?;
                self.teams_request(user, request.clone())
                    .map(Reply::Teams)
                    .map_err(Error::result)
            }
            Work::Ranks {
                leaderboards,
                xuids,
                game_session,
            } => {
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.values().next().ok_or(NO_USER)?;
                let boards: Vec<String> = leaderboards.iter().map(u32::to_string).collect();
                let xuids: Vec<String> = xuids.iter().map(|x| Xuid(*x).to_string()).collect();
                let mut path = format!(
                    "/rank-stats?leaderboards={}&xuids={}",
                    boards.join(","),
                    xuids.join(","),
                );
                if let Some(id) = game_session {
                    path.push_str(&format!("&session={id}"));
                }
                #[derive(serde::Deserialize)]
                struct Rows {
                    items: Vec<live_proto::rank::LeaderboardRow>,
                }
                self.team_json::<Rows>(user, &path)
                    .map(|r| Reply::Ranks(r.items))
                    .map_err(Error::result)
            }
            Work::Bots(request) => {
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                // The account that made the session hosts it.
                let user = active
                    .matches
                    .get(&request.session_id)
                    .and_then(|x| active.users.get(x))
                    .or_else(|| active.users.values().next())
                    .ok_or(NO_USER)?;
                let body = serde_json::to_string(request).map_err(|_| INVALID_ARGUMENT)?;
                self.roster(user, &request.session_id, &body)
            }
            Work::BotCard(xuid) => {
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.values().next().ok_or(NO_USER)?;
                self.team_json(user, &format!("/games/bots/{xuid}"))
                    .map(Reply::BotCard)
                    .map_err(Error::result)
            }
            Work::ReadPresence => {
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.values().next().ok_or(NO_USER)?;
                self.team_json::<live_proto::Page<live_proto::Presence>>(user, "/presence")
                    .map(|p| Reply::Presence(p.items))
                    .map_err(Error::result)
            }
            Work::Mods { limit, cursor } => {
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.values().next().ok_or(NO_USER)?;
                let page = match self.team_json::<crate::mods::PackPage>(user, "/mod-packs") {
                    Ok(packs) => Ok(packs.page(*limit, cursor.as_deref())),
                    Err(Error::Status(404)) => {
                        let path = crate::mods::list_path(*limit, cursor.as_deref());
                        self.team_json::<crate::mods::ModPage>(user, &path)
                    }
                    Err(error) => Err(error),
                };
                page.map(Reply::Mods)
                    .map_err(Error::result)
            }
            Work::ClankerHoppers => {
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.values().next().ok_or(NO_USER)?;
                let path = live_proto::hopper::clankers::PATH;
                self.team_json::<live_proto::hopper::clankers::ClankerHoppers>(user, path)
                    .map(Reply::ClankerHoppers)
                    .map_err(Error::result)
            }
            Work::GameTypes => {
                use crate::game_variants::{MAX_LIST, list_path};
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.values().next().ok_or(NO_USER)?;
                let path = list_path(Xuid(user.xuid));
                let bytes = self
                    .retried(|| self.request("GET", &path, user, lxm::READ), None, MAX_LIST)
                    .map_err(Error::result)?;
                serde_json::from_slice::<live_proto::rules::ScriptList>(&bytes)
                    .map(|l| Reply::GameTypes(l.items))
                    .map_err(|_| Error::Protocol.result())
            }
            Work::PresetVariant(hash, name) => {
                use crate::game_variants::{FetchError, MAX_PRESET_FILE, preset_path};
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.values().next().ok_or(NO_USER)?;
                let path = preset_path(hash, name.as_deref());
                Ok(Reply::PresetVariant(
                    match self.retried(|| self.request("GET", &path, user, lxm::READ), None, MAX_PRESET_FILE) {
                        Ok(bytes) => Ok(bytes),
                        Err(Error::Status(404)) => Err(FetchError::NotFound),
                        Err(e) => Err(FetchError::Server(e.describe())),
                    },
                ))
            }
            Work::MapVariants => {
                use crate::map_variants::{MAX_LIST, MapVariantList, list_path};
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.values().next().ok_or(NO_USER)?;
                let path = list_path(Xuid(user.xuid));
                let bytes = self
                    .retried(|| self.request("GET", &path, user, lxm::READ), None, MAX_LIST)
                    .map_err(Error::result)?;
                serde_json::from_slice::<MapVariantList>(&bytes)
                    .map(|l| Reply::MapVariants(l.items))
                    .map_err(|_| Error::Protocol.result())
            }
            Work::MapVariantDoc(id) => {
                use crate::game_variants::FetchError;
                use crate::map_variants::{MAX_DOCUMENT, document_path};
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.values().next().ok_or(NO_USER)?;
                let path = document_path(id);
                Ok(Reply::MapVariantDoc(
                    match self.retried(|| self.request("GET", &path, user, lxm::READ), None, MAX_DOCUMENT) {
                        Ok(bytes) => Ok(bytes),
                        Err(Error::Status(404)) => Err(FetchError::NotFound),
                        Err(e) => Err(FetchError::Server(e.describe())),
                    },
                ))
            }
            Work::UploadMapVariant { body, private } => {
                use crate::game_variants::FetchError;
                use crate::map_variants::{LiveMapVariant, MAX_LIST, UPLOAD_PATH, share};
                let active = self
                    .active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = active.users.values().next().ok_or(NO_USER)?;
                let ask = |method: &str, path: &str, body: Option<&str>| {
                    let scope = if method == "GET" { lxm::READ } else { lxm::CONTENT_WRITE };
                    let send = || {
                        let request = self.request(method, path, user, scope);
                        match body {
                            Some(_) => request.set("content-type", "application/json"),
                            None => request,
                        }
                    };
                    self.retried(send, body, MAX_LIST).map_err(|e| {
                        // The server's own sentence, when it gave one.
                        let said = self.last_message.borrow().clone();
                        match e {
                            Error::Status(404) if method != "POST" => FetchError::NotFound,
                            Error::Status(_) if !said.is_empty() => FetchError::Server(said),
                            e => FetchError::Server(e.describe()),
                        }
                    })
                };
                Ok(Reply::MapVariantUploaded(match private {
                    Some(id) => share(id, body, Xuid(user.xuid), ask),
                    None => ask("POST", UPLOAD_PATH, Some(body.as_str())).and_then(|bytes| {
                        serde_json::from_slice::<LiveMapVariant>(&bytes)
                            .map_err(|_| FetchError::Server(Error::Protocol.describe()))
                    }),
                }))
            }
            Work::ContentApi => {
                self.active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let api = self.connection.as_ref().ok_or(NO_SESSION)?.api.clone();
                Ok(Reply::Content {
                    api,
                    gate: self.maps.clone(),
                    reader: self.reader(),
                })
            }
            Work::CoopRelay(session) => {
                self.active
                    .as_ref()
                    .filter(|a| a.session.id == c.session.id)
                    .ok_or(NO_SESSION)?;
                let user = self
                    .active
                    .as_ref()
                    .and_then(|a| a.users.values().next())
                    .ok_or(NO_USER)?;
                let connection = self.connection.as_ref().ok_or(NO_SESSION)?;
                let url = relay_url(&connection.api, session)
                    .ok_or(SERVICE_TEMPORARILY_UNAVAILABLE)?;
                let token = issue_token(
                    &user.key,
                    &self.author(user),
                    &connection.id,
                    lxm::SESSIONS_RELAY,
                    now(),
                );
                Ok(Reply::CoopRelay(Ok((url, token))))
            }
            Work::Wake => Ok(Reply::Done),
        }
    }
    fn cancelled(&mut self) {
        if self.active.as_ref().is_some_and(|a| a.session.cancelled()) {
            self.sign_out();
        }
    }
    fn sign_out(&mut self) {
        if let Some(active) = self.active.take() {
            crate::rtc::set_signer(None);
            crate::rtc::set_hosted(None);
            if let (Some(host), Some(row)) = (&self.publisher, active.published) {
                let _ = self.write_match_event(
                    Writer::Host(host),
                    &row.session_id,
                    live_proto::session::DELETED,
                    json!({"reason":"host_left"}),
                );
            }
            for (id, uid) in &active.matches {
                if let Some(user) = active.users.get(uid) {
                    let _ = self.match_event(
                        user,
                        id,
                        live_proto::session::DELETED,
                        json!({"reason":"host_left"}),
                    );
                }
            }
            for user in active.users.values() {
                let _ = self.event(user, types::SIGNED_OUT, &Presence::default());
            }
        }
    }
    /// The heartbeat. A failed one is not yet a lost connection: a Worker
    /// deploy or a blip passes, and the connection is lost only once the
    /// heartbeat has failed for [`Worker::grace`] (docs/live/live.md
    /// "Outages"). A refused account ends it at once.
    fn ping(&mut self) {
        let Some(active) = &self.active else {
            return;
        };
        let users: Vec<Identity> = active.users.values().cloned().collect();
        let outcomes = if self.ping_batch && (2..=live_proto::MAX_PING_BATCH).contains(&users.len()) {
            match self.keep_alive_batch(&users) {
                Ok(outcomes) => Some(outcomes),
                // A route-level 404 means the server only supports single pings.
                Err(Error::Status(404)) => {
                    self.ping_batch = false;
                    None
                }
                Err(e) => {
                    let result = e.result();
                    self.metrics.last_error.store(result, Ordering::Release);
                    return self.health(Some(result));
                }
            }
        } else {
            None
        };
        let mut failure = None;
        for (index, user) in users.iter().enumerate() {
            let ping = match &outcomes {
                Some(outcomes) => outcomes[index],
                None => self.keep_alive(user),
            };
            let ping = match ping {
                // An expired presence is restored with the last known state.
                Err(Error::Status(404)) => self.announce(user),
                other => other,
            };
            match ping.and_then(|()| self.flush_unsent(user)) {
                Ok(()) => {
                    self.metrics.pings.fetch_add(1, Ordering::AcqRel);
                }
                Err(e) => {
                    let result = e.result();
                    self.metrics.last_error.store(result, Ordering::Release);
                    if failure.is_none_or(|f| !refused(f)) {
                        failure = Some(result);
                    }
                }
            }
        }
        self.health(failure);
    }
    fn keep_alive(&self, user: &Identity) -> Result<(), Error> {
        self.retried(
            || self.request("POST", "/presence/ping", user, lxm::EVENTS_WRITE),
            Some(""),
            64 * 1024,
        )
        .map(|_| ())
    }
    /// Every signed-in account's heartbeat in one request
    /// (`POST /v1/presence/ping/batch`): each account is its own
    /// `events.write` token, answered in order, so a console of four costs
    /// one request a heartbeat instead of four. Per account the outcome is
    /// its single ping's: ok, `404` to sign in again, or the failure.
    fn keep_alive_batch(&self, users: &[Identity]) -> Result<Vec<Result<(), Error>>, Error> {
        let c = self.connection.as_ref().unwrap();
        let url = format!("{}/presence/ping/batch", c.api);
        let bytes = self.retry_response(|| {
            // An attempt may have reached the server and spent its tokens.
            let now = now();
            let tokens = users
                .iter()
                .map(|u| issue_token(&u.key, &self.author(u), &c.id, lxm::EVENTS_WRITE, now))
                .collect();
            let body = serde_json::to_string(&live_proto::PingBatch { tokens })
                .map_err(|_| Error::Protocol)?;
            let request = self.agent.post(&url).set("content-type", "application/json");
            self.response(request, Some(&body), 64 * 1024)
        })?;
        let reply: live_proto::PingBatchReply =
            serde_json::from_slice(&bytes).map_err(|_| Error::Protocol)?;
        if reply.results.len() != users.len() {
            return Err(Error::Protocol);
        }
        Ok(reply
            .results
            .into_iter()
            .map(|outcome| match outcome {
                live_proto::PingOutcome::Ok { .. } => Ok(()),
                live_proto::PingOutcome::Failed {
                    error: live_proto::ErrorCode::Banned,
                    ..
                } => Err(Error::Banned),
                live_proto::PingOutcome::Failed { status, .. } => Err(Error::Status(status)),
            })
            .collect())
    }
    /// The presence the game set while the server could not be reached,
    /// after a good heartbeat.
    fn flush_unsent(&mut self, user: &Identity) -> Result<(), Error> {
        let unsent = self
            .active
            .as_mut()
            .and_then(|a| a.unsent.remove(&user.xuid));
        if let Some(presence) = unsent {
            if let Err(e) = self.event(user, types::PRESENCE_CHANGED, &presence) {
                if let Some(a) = self.active.as_mut() {
                    a.unsent.entry(user.xuid).or_insert(presence);
                }
                return Err(e);
            }
            if let Some(a) = self.active.as_mut() {
                a.presence.insert(user.xuid, presence);
            }
        }
        Ok(())
    }
    /// Signs `user` in again with the presence the server last took.
    fn announce(&self, user: &Identity) -> Result<(), Error> {
        let presence = self
            .active
            .as_ref()
            .and_then(|a| a.presence.get(&user.xuid))
            .cloned()
            .unwrap_or_default();
        self.event(user, types::SIGNED_IN, &Presence::default())?;
        if presence != Presence::default() {
            self.event(user, types::PRESENCE_CHANGED, &presence)?;
        }
        Ok(())
    }
    /// A presence change the server did not take: kept for the next good
    /// heartbeat, and counted as a failed heartbeat.
    fn presence_failed(&mut self, session: &Session, user: u64, value: &Presence, error: u32) {
        let Some(active) = self
            .active
            .as_mut()
            .filter(|a| a.session.id == session.id)
        else {
            return;
        };
        if refused(error) {
            return self.health(Some(error));
        }
        // Anything else is the game's own mistake, not an outage.
        if !matches!(error, CANNOT_ACCESS_SERVICE | SERVERS_BUSY) {
            return;
        }
        if active.users.contains_key(&user) {
            active.unsent.insert(user, value.clone());
        }
        self.health(Some(error));
    }
    /// Notes a heartbeat's outcome (`None`: it was answered) and loses the
    /// connection when the account was refused or the grace has run out.
    fn health(&mut self, failure: Option<u32>) {
        let grace = self.grace;
        let Some(active) = self.active.as_mut() else {
            return;
        };
        let Some(result) = failure else {
            active.failing_since = None;
            return;
        };
        let since = *active.failing_since.get_or_insert_with(Instant::now);
        if refused(result) || since.elapsed() >= grace {
            active.session.status.store(lost(result), Ordering::Release);
        }
    }
}

fn path_part(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char)
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

/// A presence event's data. Optional activity, appearance and software
/// fields are omitted when unavailable. `software` is None for a sign-out.
pub(crate) fn presence_data(
    xuid: Xuid,
    presence: &Presence,
    software: Option<&Software>,
) -> serde_json::Value {
    let mut data = json!({"xuid": xuid, "state": presence.state, "game_id": presence.game_id});
    if let Some(a) = &presence.activity {
        data["activity"] = json!(a);
    }
    if let Some(s) = software {
        if let Some(look) = presence.look {
            data["look"] = json!(look);
        }
        if let Some(b) = &s.build {
            data["build"] = json!(b);
        }
        if !s.capabilities.is_empty() {
            data["capabilities"] = json!(s.capabilities);
        }
    }
    data
}

#[cfg(test)]
mod tests {
    /// The browser's step wakes the worker only once the heartbeat is
    /// due, and a ping moves the next one a heartbeat on.
    #[test]
    fn the_browser_wakes_the_worker_only_when_its_heartbeat_is_due() {
        let start = super::Instant::now();
        let heartbeat = std::time::Duration::from_secs(30);
        let next = super::NextPing::new(start + heartbeat);
        let shared = next.clone();
        assert!(!next.due(start));
        assert!(!next.due(start + heartbeat / 2));
        assert!(next.due(start + heartbeat));
        // The worker pinged at 31 s: the tick's copy sees the new time.
        shared.set(start + heartbeat * 2 + std::time::Duration::from_secs(1));
        assert!(!next.due(start + heartbeat * 2));
        assert!(next.due(start + heartbeat * 3));
    }

    #[test]
    fn presence_carries_the_profile_look_but_not_a_sign_out() {
        let look = live_proto::PlayerLook::from_bytes([3, 17, 255, 1, 1, 63, 31, 4]).unwrap();
        let presence = Presence { look: Some(look), ..Presence::default() };
        let software = Software { build: None, capabilities: Vec::new() };
        let data = presence_data(Xuid(7), &presence, Some(&software));
        assert_eq!(data["look"], json!([3, 17, 255, 1, 1, 63, 31, 4]));
        assert!(presence_data(Xuid(7), &presence, None).get("look").is_none());
        assert!(live_proto::PlayerLook::from_bytes([18, 0, 0, 0, 0, 0, 0, 0]).is_none());
    }

    #[test]
    fn synchronous_completion_consumes_one_reply_and_keeps_late_answers() {
        let p = super::Pending::new();
        assert!(p.wait(std::time::Duration::ZERO).is_none());
        let worker = p.clone();
        let done = std::thread::spawn(move || worker.finish(Err(42)));
        assert!(matches!(p.wait(std::time::Duration::from_secs(5)), Some(Err(42))));
        done.join().unwrap();
        assert!(p.take().is_none());
        p.finish(Err(17));
        assert!(matches!(p.wait(std::time::Duration::ZERO), Some(Err(17))));
    }

    /// The browser's reads ([`super::Waits::Poll`]): a read whose answer is
    /// not there returns at once and keeps its request; the worker answers
    /// between steps; a later read takes that answer without asking again.
    #[test]
    fn a_polled_read_returns_pending_and_takes_its_answer_on_a_later_call() {
        use super::{Asked, Pending, Reply, Waits};
        let asked = Asked::<String>::new(Waits::Poll);
        let sent: std::cell::RefCell<Vec<Pending>> = Default::default();
        let ask = || -> Result<Pending, ()> {
            let p = Pending::new();
            sent.borrow_mut().push(p.clone());
            Ok(p)
        };
        // A long timeout: a polled read must not spend it.
        let long = std::time::Duration::from_secs(60);
        let started = std::time::Instant::now();
        assert!(asked.answer("a".into(), long, ask).unwrap().is_none(), "no answer yet");
        assert!(asked.answer("a".into(), long, ask).unwrap().is_none(), "still none");
        assert!(started.elapsed() < std::time::Duration::from_secs(1), "a polled read never waits");
        assert_eq!(sent.borrow().len(), 1, "the request in flight is not sent again");
        // The worker, on a later step.
        sent.borrow()[0].finish(Ok(Reply::Done));
        assert!(matches!(asked.answer("a".into(), long, ask), Ok(Some(Ok(Reply::Done)))));
        assert_eq!(sent.borrow().len(), 1, "the answer is the first request's");
        // Answered, the next read asks again; another key lets the old go.
        assert!(asked.answer("a".into(), long, ask).unwrap().is_none());
        assert_eq!(sent.borrow().len(), 2);
        assert!(asked.answer("b".into(), long, ask).unwrap().is_none());
        assert_eq!(sent.borrow().len(), 3, "a read for another key asks for it");
        sent.borrow()[1].finish(Err(5));
        assert!(asked.answer("b".into(), long, ask).unwrap().is_none(), "not b's answer");
        sent.borrow()[2].finish(Err(7));
        assert!(matches!(asked.answer("b".into(), long, ask), Ok(Some(Err(7)))));
        // A request that could not be sent is the caller's error, kept nowhere.
        assert!(matches!(asked.answer("c".into(), long, || Err::<Pending, _>("busy")), Err("busy")));
    }

    /// Natively ([`super::Waits::Block`]) a read waits up to its timeout and
    /// lets an unanswered request go, so the next read asks afresh.
    #[test]
    fn a_blocking_read_waits_and_lets_an_unanswered_request_go() {
        use super::{Asked, Pending, Reply, WAITS, Waits};
        assert_eq!(WAITS, Waits::Block, "a host with threads blocks");
        let asked = Asked::<()>::new(Waits::Block);
        let mut sent = 0;
        let none = asked.answer((), std::time::Duration::ZERO, || {
            sent += 1;
            Ok::<_, ()>(Pending::new())
        });
        assert!(none.unwrap().is_none());
        let answer = asked.answer((), std::time::Duration::from_secs(5), || {
            sent += 1;
            let p = Pending::new();
            let worker = p.clone();
            std::thread::spawn(move || worker.finish(Ok(Reply::Done)));
            Ok::<_, ()>(p)
        });
        assert!(matches!(answer, Ok(Some(Ok(Reply::Done)))));
        assert_eq!(sent, 2, "the unanswered request was let go");
    }

    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    #[test]
    fn a_console_heartbeat_batches_accounts_and_renews_tokens_on_retry() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let users: BTreeMap<_, _> = [1, 2]
            .into_iter()
            .map(|xuid| {
                let user = Identity {
                    xuid,
                    gamertag: format!("Player{xuid}"),
                    key: Arc::new(KeyPair::generate()),
                };
                (xuid, user)
            })
            .collect();
        let expected: Vec<_> = users.values().cloned().collect();
        let server = std::thread::spawn(move || {
            let mut seen_nonces = std::collections::HashSet::new();
            for (status, reply) in [
                ("200 OK", r#"{"results":[{"ttl":90},{"ttl":90}]}"#),
                ("503 Service Unavailable", r#"{"error":"unavailable"}"#),
                ("200 OK", r#"{"results":[{"ttl":90},{"ttl":90}]}"#),
            ] {
                let (mut conn, _) = listener.accept().unwrap();
                conn.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut request = BufReader::new(&conn);
                let mut line = String::new();
                request.read_line(&mut line).unwrap();
                assert_eq!(line.trim_end(), "POST /v1/presence/ping/batch HTTP/1.1");
                let mut length = None;
                loop {
                    line.clear();
                    assert_ne!(request.read_line(&mut line).unwrap(), 0);
                    if line.trim_end().is_empty() {
                        break;
                    }
                    let (name, value) = line.split_once(':').unwrap();
                    if name.eq_ignore_ascii_case("content-length") {
                        length = Some(value.trim().parse::<usize>().unwrap());
                    }
                }
                let mut body = vec![0; length.unwrap()];
                request.read_exact(&mut body).unwrap();
                let batch: live_proto::PingBatch = serde_json::from_slice(&body).unwrap();
                assert_eq!(batch.tokens.len(), expected.len());
                for (raw, user) in batch.tokens.iter().zip(&expected) {
                    let token = live_proto::sign::Token::parse(raw).unwrap();
                    token
                        .verify(user.key.public(), "live.test", lxm::EVENTS_WRITE, now())
                        .unwrap();
                    assert_eq!(
                        token.claims.iss,
                        Author::Account {
                            xuid: Xuid(user.xuid),
                            server: "live.test".into(),
                        }
                        .to_string()
                    );
                    assert!(seen_nonces.insert(token.claims.jti), "spent token reused");
                }
                write!(
                    conn,
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
            }
        });
        let mut worker = Worker {
            publisher: None,
            replication: crate::qos::Version::default(),
            base: base.clone(),
            maps: None,
            addon_hoppers: Arc::new(AtomicU32::new(0)),
            software: Software::default(),
            agent: live_net::http::AgentBuilder::new().timeout(Duration::from_secs(2)).build(),
            connection: Some(Connection {
                api: format!("{base}/v1"),
                id: "live.test".into(),
            }),
            active: Some(Active {
                published: None,
                session: Session::new(1),
                users,
                presence: BTreeMap::new(),
                matches: BTreeMap::new(),
                unsent: BTreeMap::new(),
                failing_since: None,
            }),
            metrics: Arc::new(Metrics::default()),
            seen: Seen::default(),
            retry: Retry {
                attempts: 2,
                backoff: Duration::ZERO,
                max_wait: Duration::ZERO,
            },
            grace: Duration::from_secs(90),
            ping_batch: true,
            retry_after: Cell::new(None),
            last_message: RefCell::new(String::new()),
        };
        worker.ping();
        assert_eq!(worker.metrics.pings.load(Ordering::Acquire), 2);
        worker.ping();
        assert_eq!(worker.metrics.pings.load(Ordering::Acquire), 4);
        assert_eq!(worker.metrics.last_error.load(Ordering::Acquire), 0);
        assert!(worker.active.as_ref().unwrap().failing_since.is_none());
        server.join().unwrap();
    }

    #[test]
    fn hopper_download_keeps_the_full_rotation_only_when_installed() {
        use live_proto::hopper::HopperFile;

        let mut file = HopperFile::default_set();
        let base = file.entry(0, 0).unwrap();
        let mut addon = base.clone();
        addon.map_id = 0x12345;
        file.set_entries(0, &[addon, base]).unwrap();
        let bytes = file.build_checked().unwrap();

        let (full, hoppers) = console_hopper_file(bytes.clone(), true).unwrap();
        assert_eq!(full, bytes);
        assert_eq!(hoppers, 0xffff, "every default playlist has pack entries");
        let (disc, hoppers) = console_hopper_file(bytes, false).unwrap();
        assert_eq!(hoppers, 0xffff, "the client still sees which slots need the queue");
        let disc = HopperFile::parse(&disc).unwrap();
        assert_eq!(disc.entry_count(0).unwrap(), 1);
        assert_eq!(disc.slot(0, 0).unwrap(), file.slot(0, 1).unwrap());
    }

    #[test]
    fn the_legacy_retry_removes_only_the_map_pack_field() {
        let query = json!({"hopper": 2, "party": 1, "has_map_pack": true});
        let retry = without_map_pack(&query).ok().unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&retry).unwrap(), json!({"hopper": 2, "party": 1}));
    }

    #[test]
    fn the_relay_url_makes_the_api_base_a_websocket_one() {
        assert_eq!(
            relay_url("https://live.example/v1", "0123456789abcdef").as_deref(),
            Some("wss://live.example/v1/sessions/0123456789abcdef/relay")
        );
        assert_eq!(
            relay_url("http://127.0.0.1:8074/v1", "0123456789abcdef").as_deref(),
            Some("ws://127.0.0.1:8074/v1/sessions/0123456789abcdef/relay")
        );
        assert_eq!(relay_url("https://live.example/v1", ""), None);
        assert_eq!(relay_url("ftp://live.example/v1", "0123456789abcdef"), None);
    }

    #[test]
    fn recent_session_cache_bounds_churn_and_keeps_refreshed_rows() {
        let mut seen = SessionCache::default();
        let mut row: live_proto::session::Session = serde_json::from_value(json!({
            "session_id": "", "host": "acct:0009000000000001@live.test",
            "host_xuid": "0009000000000001", "host_gamertag": "Host", "xnkid": "",
            "endpoint": {"addr": "127.0.0.1", "port": 1000, "source": "observed"},
            "advertisement": {
                "port": 1000, "host_address": [], "attributes": {},
                "slots": live_proto::session::Slots::default()
            },
            "since": "", "last_activity": 0, "state": "open"
        }))
        .unwrap();
        let id = |n: usize| format!("{n:016x}");
        for n in 0..MAX_SEEN_SESSIONS {
            row.session_id = id(n);
            seen.remember(&row);
        }

        row.session_id = id(0);
        row.advertisement.name = Some("Refreshed".into());
        seen.remember(&row);
        row.session_id = id(MAX_SEEN_SESSIONS);
        seen.remember(&row);

        assert_eq!(seen.by_id.len(), MAX_SEEN_SESSIONS);
        assert_eq!(seen.by_age.len(), MAX_SEEN_SESSIONS);
        assert!(seen.get(&id(1)).is_none());
        assert_eq!(
            seen.get(&id(0)).unwrap().advertisement.name.as_deref(),
            Some("Refreshed")
        );
        assert_eq!(seen.get(&id(MAX_SEEN_SESSIONS)), Some(&row));
    }
}
