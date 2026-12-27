//! The Engine pages' live reads (docs/apps/studio/frame-world.md, "Engine
//! pages"): Session, Rendering and Objects are what the paired game says of
//! itself through its agent API, never the open scenario.
//!
//! * A worker thread with a connection of its own runs the reads, so the
//!   window never waits on the game and a long `world.query` never holds
//!   the link's one connection (`play::link`).
//! * The reads are keyed by the game session (`play::session`, its nonce),
//!   not by the socket: a new process at the same socket is a new session,
//!   with a new worker, and every reply of the old one is dropped.
//! * One refresh per page is in flight at a time. A page is read only while
//!   it is shown: a draw or `engine.live` sets its `wanted`, the pump takes
//!   it. With no page shown for [`IDLE`] the worker ends and its connection
//!   closes.
//! * Only read methods are called.
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use agent_proto::{CallError, Client, Endpoint};
use serde_json::{Value, json};

/// How often a shown page is read again.
pub const EVERY: Duration = Duration::from_secs(1);
/// How long the worker keeps its connection with no page shown.
pub const IDLE: Duration = Duration::from_secs(5);
/// The object table's page: one `world.query` of at most this many rows.
pub const PAGE: u64 = 250;
const CONNECT: Duration = Duration::from_secs(3);
const CALL: Duration = Duration::from_secs(5);

/// One Engine page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Session,
    Rendering,
    Objects,
}

impl Which {
    pub const ALL: [Which; 3] = [Which::Session, Which::Rendering, Which::Objects];

    pub fn name(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Rendering => "rendering",
            Self::Objects => "objects",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.name() == text)
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// What the Objects page asks `world.query` for, and the object it follows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    /// The filter's words that name a kind (`weapon`, `vehicle`): the
    /// query's `kind`.
    pub kinds: Vec<String>,
    /// The filter's other words: part of the definition tag's name, or its
    /// datum (the query's `tag`).
    pub tag: String,
    /// The first row of the page.
    pub offset: u64,
    /// The selected object's id (`weapon.e0000002`), read with
    /// `world.object` each refresh. It stays selected when it leaves the
    /// page or the world.
    pub selected: Option<String>,
}

impl Query {
    /// Splits a typed filter into kinds and the tag text.
    pub fn split(text: &str) -> (Vec<String>, String) {
        let mut kinds = Vec::new();
        let mut rest = Vec::new();
        for word in text.split_whitespace() {
            let lower = word.to_ascii_lowercase();
            match agent_proto::Kind::ALL.iter().find(|k| k.as_str() == lower) {
                Some(k) if !kinds.iter().any(|n| n == k.as_str()) => kinds.push(k.as_str().to_owned()),
                Some(_) => {}
                None => rest.push(word),
            }
        }
        (kinds, rest.join(" "))
    }

    /// Whether the query keeps only some objects.
    pub fn filtered(&self) -> bool {
        !self.kinds.is_empty() || !self.tag.is_empty()
    }

    /// `world.query`'s params: one bounded page.
    pub fn params(&self) -> Value {
        let mut p = json!({"fields": ["pos", "tag", "tag_name", "team"], "limit": PAGE, "offset": self.offset});
        if !self.kinds.is_empty() {
            p["kind"] = json!(self.kinds);
        }
        if !self.tag.is_empty() {
            p["tag"] = json!(self.tag);
        }
        p
    }
}

/// One read the worker runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    Session,
    Rendering,
    Objects(Query),
}

impl Job {
    pub fn which(&self) -> Which {
        match self {
            Self::Session => Which::Session,
            Self::Rendering => Which::Rendering,
            Self::Objects(_) => Which::Objects,
        }
    }
}

/// A call the game did not answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Failed {
    /// The game's error code; `None` when the connection failed.
    pub code: Option<i64>,
    /// `method: why`.
    pub message: String,
    /// The game took longer over it than a call waits: it is busy.
    pub late: bool,
}

impl Failed {
    /// Nothing is wrong: the game loads a level, and answers once it is done.
    pub fn loading(&self) -> bool {
        self.late || self.code == Some(agent_proto::code::LOADING)
    }

    /// The game does not offer the method (another host, an older build).
    pub fn absent(&self) -> bool {
        self.code == Some(agent_proto::code::METHOD_NOT_FOUND)
    }

    /// `world.object`'s answer for an object no longer in the world.
    pub fn gone(&self) -> bool {
        self.code == Some(agent_proto::code::GONE)
    }
}

/// One call of a read and what it gave.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub method: &'static str,
    pub result: Result<Value, Failed>,
}

/// A worker's reply: the session and request it answers.
#[derive(Clone, Debug)]
pub struct Done {
    pub nonce: u64,
    pub id: u64,
    pub job: Job,
    pub answers: Vec<Answer>,
}

/// Whether the last call found no game at the other end.
fn lost(out: &[Answer]) -> bool {
    out.last().is_some_and(|a| a.result.as_ref().is_err_and(|f| f.code.is_none()))
}

fn ask(
    out: &mut Vec<Answer>,
    call: &mut dyn FnMut(&'static str, Value) -> Result<Value, Failed>,
    method: &'static str,
    params: Value,
) -> Option<Value> {
    if lost(out) {
        return None;
    }
    let result = call(method, params);
    let ok = result.as_ref().ok().cloned();
    out.push(Answer { method, result });
    ok
}

/// Runs `job` with `call`, each call in order. One the game refuses does
/// not stop the others. One that gets no answer does: each of the others
/// would wait as long, and the page would say nothing all that time.
pub fn run(job: &Job, call: &mut dyn FnMut(&'static str, Value) -> Result<Value, Failed>) -> Vec<Answer> {
    let mut out = Vec::new();
    match job {
        Job::Session => {
            let status = ask(&mut out, call, "session.status", json!({}));
            ask(&mut out, call, "session.takeover_info", json!({}));
            ask(&mut out, call, "game.code", json!({}));
            ask(&mut out, call, "load.progress", json!({}));
            ask(&mut out, call, agent_proto::method::HOST_MEMORY, json!({}));
            // A load refuses the level's reads; the players wait for its end.
            if status.is_some_and(|s| s["load"].is_null()) {
                ask(&mut out, call, "world.query", json!({"kind": ["player"], "fields": ["name", "team"], "limit": 16}));
            }
        }
        Job::Rendering => {
            ask(&mut out, call, "host.memory.gpu", json!({}));
        }
        Job::Objects(q) => {
            ask(&mut out, call, "world.pools", json!({}));
            ask(&mut out, call, agent_proto::method::HOST_MEMORY, json!({}));
            ask(&mut out, call, "world.query", q.params());
            if let Some(id) = &q.selected {
                ask(&mut out, call, "world.object", json!({"id": id}));
            }
        }
    }
    out
}

/// The answer of `method` in a read, when it gave one.
fn answer<'a>(answers: &'a [Answer], method: &str) -> Option<&'a Value> {
    answers.iter().find(|a| a.method == method).and_then(|a| a.result.as_ref().ok())
}

// ---- what the pages show -------------------------------------------------

/// A value and when the game gave it: a part of a page that failed keeps
/// its last value, and its own age.
#[derive(Clone, Debug, PartialEq)]
pub struct Part<T> {
    pub value: T,
    pub at: Instant,
}

/// One data array of `world.pools`: how many are live of how many fit.
#[derive(Clone, Debug, PartialEq)]
pub struct PoolBar {
    pub name: String,
    /// `None` for a pool that is not allocated or did not read (`null`).
    pub used: Option<u64>,
    /// `None` where the game names no maximum.
    pub capacity: Option<u64>,
}

impl PoolBar {
    pub fn fraction(&self) -> Option<f32> {
        let (u, c) = (self.used?, self.capacity?);
        (c > 0).then(|| (u as f64 / c as f64) as f32)
    }
}

/// `world.pools`: `{at, actors, decals, particles, capacity: {decals, particles}}`.
pub fn parse_pools(v: &Value) -> Vec<PoolBar> {
    ["actors", "decals", "particles"]
        .iter()
        .map(|name| PoolBar {
            name: (*name).to_owned(),
            used: v[*name].as_u64(),
            capacity: v["capacity"][*name].as_u64(),
        })
        .collect()
}

/// `host.memory`, as the pages show it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryView {
    pub footprint: u64,
    pub peak: u64,
    /// The process limits; zero is disabled.
    pub soft: u64,
    pub hard: u64,
    pub growth_per_min: Option<f64>,
    /// Milliseconds since the watchdog started, from its newest sample.
    pub uptime_ms: Option<u64>,
    /// The named subsystem counts, by name.
    pub probes: Vec<(String, f64)>,
}

impl MemoryView {
    /// The footprint over the limit that bounds it: the soft one, else the
    /// hard one, else the peak.
    pub fn fraction(&self) -> Option<(f32, &'static str)> {
        let (limit, what) = if self.soft > 0 {
            (self.soft, "soft limit")
        } else if self.hard > 0 {
            (self.hard, "hard limit")
        } else if self.peak > 0 {
            (self.peak, "peak")
        } else {
            return None;
        };
        Some(((self.footprint as f64 / limit as f64) as f32, what))
    }
}

/// `None` when the reply has no footprint.
pub fn parse_memory(v: &Value) -> Option<MemoryView> {
    let footprint = v["footprint_bytes"].as_u64()?;
    let mut probes: Vec<(String, f64)> = v["probes"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, n)| Some((k.clone(), n.as_f64()?)))
        .collect();
    probes.sort_by(|a, b| a.0.cmp(&b.0));
    Some(MemoryView {
        footprint,
        peak: v["peak_bytes"].as_u64().unwrap_or(footprint),
        soft: v["soft"].as_u64().unwrap_or(0),
        hard: v["hard"].as_u64().unwrap_or(0),
        growth_per_min: v["growth_bytes_per_min"].as_f64(),
        uptime_ms: v["samples"].as_array().and_then(|s| s.last()).and_then(|s| s[0].as_u64()),
        probes,
    })
}

/// One row of the object table.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectRow {
    /// The id `world.query` gives (`scenery.e3d00161`).
    pub id: String,
    pub kind: String,
    /// The definition tag's path, else its datum.
    pub definition: String,
    pub position: Option<[f64; 3]>,
    pub team: Option<i64>,
}

/// One page of the object table.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    /// The query it answers.
    pub query: Query,
    /// Objects matching the query in the game.
    pub total: u64,
    pub offset: u64,
    pub more: bool,
    /// The game tick it was read at.
    pub tick: Option<u64>,
    /// In the game's order.
    pub rows: Vec<ObjectRow>,
}

impl Table {
    /// Whether the page holds fewer rows than match.
    pub fn truncated(&self) -> bool {
        self.more || self.total > self.offset + self.rows.len() as u64
    }

    /// A read with no filter that found nothing: the game's world is empty.
    pub fn empty(&self) -> bool {
        self.total == 0 && self.rows.is_empty()
    }
}

fn position(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array().filter(|a| a.len() >= 3)?;
    Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?])
}

/// A `world.query` page.
pub fn parse_table(v: &Value, query: Query) -> Table {
    let rows = v["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|o| ObjectRow {
            id: o["id"].as_str().unwrap_or("").to_owned(),
            kind: o["kind"].as_str().unwrap_or("?").to_owned(),
            definition: o["tag_name"].as_str().or_else(|| o["tag"].as_str()).unwrap_or("").to_owned(),
            position: position(&o["pos"]),
            team: o["team"].as_i64(),
        })
        .collect();
    Table {
        query,
        total: v["total"].as_u64().unwrap_or(0),
        offset: v["offset"].as_u64().unwrap_or(0),
        more: v["more"].as_bool().unwrap_or(false),
        tick: v["at"]["tick"].as_u64(),
        rows,
    }
}

/// The selected object as `world.object` last read it.
#[derive(Clone, Debug, PartialEq)]
pub enum Selected {
    /// Every field the game's reader has for it.
    Object(Value),
    /// It left the world (`GONE`): its slot is empty or holds another object.
    Gone,
}

/// The Objects page: the game's data arrays, its process memory, a page
/// of its objects and the selected one, each with its own age.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectsView {
    pub pools: Option<Part<Vec<PoolBar>>>,
    pub memory: Option<Part<MemoryView>>,
    pub table: Option<Part<Table>>,
    pub selected: Option<Part<Selected>>,
}

/// The Session page: what the game says about its process and its level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionView {
    pub map: Option<String>,
    pub mode: Option<String>,
    pub phase: Option<String>,
    pub paused: Option<bool>,
    pub tick: Option<u64>,
    pub map_ticks: Option<u64>,
    pub present: Option<u64>,
    pub fps: Option<f64>,
    pub protocol: Option<u64>,
    /// A map load in flight: its stage and fraction.
    pub load: Option<(String, f64)>,
    /// Loads ended since the process started.
    pub loads: Option<u64>,
    pub pid: Option<u64>,
    pub windowed: Option<bool>,
    pub footprint: Option<u64>,
    pub uptime_ms: Option<u64>,
    /// The game has said how its code was built.
    pub code_read: bool,
    /// `game.code`: the tier (`clang`, `fast`, `bridge`) and its build stamp.
    pub tier: Option<String>,
    pub build: Option<String>,
    /// The full-speed module's background build, when one runs.
    pub background: Option<String>,
    /// The players' names; `None` while a load holds the level.
    pub players: Option<Vec<String>>,
}

/// The Session page's read over the last one: a call that gave nothing
/// leaves its part as it was.
pub fn session_view(answers: &[Answer], last: Option<SessionView>) -> SessionView {
    let read = |method: &str| answer(answers, method).is_some();
    let new = session_read(answers);
    let mut view = last.unwrap_or_default();
    let was = view.map.clone();
    if read("session.status") {
        view = SessionView {
            map: new.map,
            mode: new.mode,
            phase: new.phase,
            paused: new.paused,
            tick: new.tick,
            map_ticks: new.map_ticks,
            present: new.present,
            fps: new.fps,
            protocol: new.protocol,
            load: new.load,
            ..view
        };
    } else if read("load.progress") {
        view.load = new.load;
    }
    if read("load.progress") {
        view.loads = new.loads;
    }
    if read("session.takeover_info") {
        view.pid = new.pid;
        view.windowed = new.windowed;
    }
    if new.footprint.is_some() {
        view.footprint = new.footprint;
        view.uptime_ms = new.uptime_ms;
    }
    if read("game.code") {
        view.code_read = true;
        view.tier = new.tier;
        view.build = new.build;
        view.background = new.background;
    }
    // The players of another level are not this one's.
    if new.players.is_some() || view.load.is_some() || view.map != was {
        view.players = new.players;
    }
    view
}

/// What one read of the Session page gave.
fn session_read(answers: &[Answer]) -> SessionView {
    let text = |v: &Value| v.as_str().map(str::to_owned);
    let status = answer(answers, "session.status");
    let at = status.map(|s| &s["at"]);
    let progress = answer(answers, "load.progress");
    let code = answer(answers, "game.code");
    let takeover = answer(answers, "session.takeover_info");
    let memory = answer(answers, agent_proto::method::HOST_MEMORY).and_then(parse_memory);
    let load = status
        .filter(|s| s["load"].is_object())
        .map(|s| (s["load"]["stage"].as_str().unwrap_or("loading").to_owned(), s["load"]["fraction"].as_f64().unwrap_or(0.0)))
        .or_else(|| {
            progress
                .filter(|p| p["phase"].as_str().is_some_and(|ph| ph != "idle"))
                .map(|p| (p["phase"].as_str().unwrap_or("").to_owned(), p["fraction"].as_f64().unwrap_or(0.0)))
        });
    SessionView {
        map: at.and_then(|a| text(&a["map"])),
        mode: at.and_then(|a| text(&a["mode"])),
        phase: at.and_then(|a| text(&a["phase"])),
        paused: at.and_then(|a| a["paused"].as_bool()),
        tick: at.and_then(|a| a["tick"].as_u64().or_else(|| a["ticks"].as_u64())),
        map_ticks: at.and_then(|a| a["map_ticks"].as_u64()),
        present: at.and_then(|a| a["present"].as_u64()),
        fps: status.and_then(|s| s["fps"].as_f64()),
        protocol: status.and_then(|s| s["protocol"].as_u64()),
        load,
        loads: progress.and_then(|p| p["loads"].as_u64()),
        pid: takeover.and_then(|t| t["pid"].as_u64()),
        windowed: takeover.and_then(|t| t["window"].as_bool()),
        footprint: memory.as_ref().map(|m| m.footprint),
        uptime_ms: memory.as_ref().and_then(|m| m.uptime_ms),
        code_read: code.is_some(),
        tier: code.and_then(|c| text(&c["tier"])),
        build: code.and_then(|c| c["stamp"].as_str().and_then(|s| s.lines().next()).map(str::to_owned)),
        background: code.and_then(|c| text(&c["background"]["state"])).filter(|s| s != "none"),
        players: answer(answers, "world.query").map(|p| {
            p["objects"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|o| o["name"].as_str().or_else(|| o["id"].as_str()).unwrap_or("player").to_owned())
                .collect()
        }),
    }
}

/// The Rendering page's census (`host.memory.gpu`): each name and value,
/// by name; names ending `_bytes` are bytes, the rest counts.
pub fn gpu_census(v: &Value) -> Vec<(String, f64)> {
    let mut rows: Vec<(String, f64)> = v
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, n)| Some((k.clone(), n.as_f64()?)))
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows
}

/// A byte count as `1.4 GiB`.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u + 1 < UNITS.len() {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{n} B") } else { format!("{v:.1} {}", UNITS[u]) }
}

/// A span in milliseconds as `2h 03m`, `4m 10s` or `7s`.
pub fn span(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m {:02}s", s / 60, s % 60),
        _ => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
    }
}

// ---- the reads' state ----------------------------------------------------

/// Where a page's read stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// No game is paired.
    Offline,
    /// Asked, nothing answered yet.
    Waiting,
    /// Nothing answered: `failed` says why.
    Failed,
    /// Something answered (parts may have failed since).
    Ready,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::Waiting => "waiting",
            Self::Failed => "failed",
            Self::Ready => "ready",
        }
    }
}

/// One page's reads.
#[derive(Debug, Default)]
pub struct Gate {
    /// Set by a draw or `engine.live`, taken by [`Live::pump`].
    pub wanted: bool,
    /// Read again at the next pump, whatever the period (the query changed).
    pub dirty: bool,
    /// When the last read with an answer came back.
    pub answered: Option<Instant>,
    /// When the last read came back with nothing left out for a load.
    pub whole: Option<Instant>,
    /// The game was too busy with a level for the last read, or for a part
    /// of it: what is shown is as it was, and nothing is wrong.
    pub loading: bool,
    /// The calls of the last read that gave nothing, as lines, those left
    /// out for a load too.
    pub failures: Vec<String>,
    /// The lines of `failures` that a load does not account for.
    pub refused: Vec<String>,
    /// The methods the game does not offer.
    pub absent: Vec<&'static str>,
    /// Why the last read gave nothing at all, unless the game was loading.
    pub failed: Option<String>,
    in_flight: Option<u64>,
    asked: Option<Instant>,
    /// When the first read since the last answer went out.
    since: Option<Instant>,
    /// When the first read went out since the game last said anything at
    /// all, a refusal too.
    silent: Option<Instant>,
}

impl Gate {
    pub fn in_flight(&self) -> bool {
        self.in_flight.is_some()
    }
}

/// The worker of one session.
#[derive(Debug)]
struct Worker {
    jobs: Sender<(u64, Job)>,
    done: Receiver<Done>,
}

impl Worker {
    fn spawn(nonce: u64, endpoint: Endpoint) -> Worker {
        let (jobs, rx) = mpsc::channel::<(u64, Job)>();
        let (tx, done) = mpsc::channel();
        // A failed spawn drops `rx`: the first send fails and the page says so.
        let _ = std::thread::Builder::new()
            .name("engine-live".into())
            .spawn(move || serve(nonce, &endpoint, rx, tx));
        Worker { jobs, done }
    }
}

/// The worker's connection: a lab game's through its relay child.
/// A connection of its own to the game: a long call on it holds up nothing
/// else (`play::profiler` has some too).
pub(in crate::play) struct Conn {
    client: Client,
    #[cfg(unix)]
    _relay: Option<crate::play::link::LabHold>,
}

impl Conn {
    pub(in crate::play) fn open(endpoint: &Endpoint) -> Result<Conn, String> {
        #[cfg(unix)]
        if matches!(endpoint, Endpoint::Lab { .. }) {
            let (client, relay) = crate::play::link::lab_client(endpoint, Duration::from_secs(10))?;
            client.set_timeout(Some(CALL)).map_err(|e| format!("{endpoint}: {e}"))?;
            return Ok(Conn { client, _relay: Some(relay) });
        }
        let client = Client::connect_with_timeout(endpoint, Some(CONNECT))
            .map_err(|e| format!("connecting to the game at {endpoint}: {e}"))?;
        client.set_timeout(Some(CALL)).map_err(|e| format!("{endpoint}: {e}"))?;
        Ok(Conn {
            client,
            #[cfg(unix)]
            _relay: None,
        })
    }

    /// Wait this long for each answer.
    pub(in crate::play) fn patience(&self, time: Duration) -> Result<(), String> {
        self.client.set_timeout(Some(time)).map_err(|e| e.to_string())
    }

    /// One call; a failure of the connection itself (not the game's
    /// refusal) sets `broken`, and the next read connects again.
    pub(in crate::play) fn call(&mut self, method: &str, params: Value, broken: &mut bool) -> Result<Value, Failed> {
        self.client.call(method, params).map_err(|e| match e {
            CallError::Rpc(e) => Failed { code: Some(e.code), message: format!("{method}: {}", e.message), late: false },
            e => {
                *broken = true;
                Failed { code: None, message: format!("{method}: {e}"), late: e.is_timeout() }
            }
        })
    }
}

/// The worker's loop: one job at a time until its session's [`Live`] drops
/// the sender.
fn serve(nonce: u64, endpoint: &Endpoint, jobs: Receiver<(u64, Job)>, done: Sender<Done>) {
    let mut conn: Option<Conn> = None;
    while let Ok((id, job)) = jobs.recv() {
        if conn.is_none() {
            match Conn::open(endpoint) {
                Ok(c) => conn = Some(c),
                Err(e) => {
                    let answers = vec![Answer { method: "connect", result: Err(Failed { code: None, message: e, late: false }) }];
                    if done.send(Done { nonce, id, job, answers }).is_err() {
                        return;
                    }
                    continue;
                }
            }
        }
        let Some(c) = conn.as_mut() else { continue };
        let mut broken = false;
        let answers = run(&job, &mut |method, params| c.call(method, params, &mut broken));
        if broken {
            conn = None;
        }
        if done.send(Done { nonce, id, job, answers }).is_err() {
            return;
        }
    }
}

/// The Engine pages' reads of the paired game, on the
/// [`Bridge`](crate::play::pair::Bridge).
#[derive(Debug, Default)]
pub struct Live {
    pub session: Option<SessionView>,
    pub rendering: Option<Vec<(String, f64)>>,
    pub objects: ObjectsView,
    /// The Objects page's filter as typed; [`Query::split`] makes `query`'s
    /// kinds and tag of it.
    pub filter: String,
    pub query: Query,
    /// Held: the Objects page's background refresh pauses and it keeps
    /// what it shows. An explicit change (a selection, the filter, a page)
    /// is still read, once, as is a page with nothing read yet, so nothing
    /// waits on a read that never starts.
    pub hold: bool,
    gates: [Gate; 3],
    /// The session the reads are of (its nonce).
    key: Option<u64>,
    worker: Option<Worker>,
    next_id: u64,
    last_wanted: Option<Instant>,
    #[cfg(test)]
    posed: bool,
}

impl Live {
    /// The session the pages show, by its nonce; `None`: no game paired.
    pub fn session_key(&self) -> Option<u64> {
        self.key
    }

    pub fn gate(&self, which: Which) -> &Gate {
        &self.gates[which.index()]
    }

    /// A page is shown: it is read at the next pump when due.
    pub fn want(&mut self, which: Which) {
        self.gates[which.index()].wanted = true;
    }

    /// The Objects page's filter: kinds and tag text go to the game, from
    /// the first row.
    pub fn set_filter(&mut self, text: &str) {
        if self.filter == text {
            return;
        }
        self.filter = text.to_owned();
        let (kinds, tag) = Query::split(text);
        if kinds != self.query.kinds || tag != self.query.tag {
            self.query.kinds = kinds;
            self.query.tag = tag;
            self.query.offset = 0;
            self.gates[Which::Objects.index()].dirty = true;
        }
    }

    /// The Objects page's first row, rounded down to a page.
    pub fn set_offset(&mut self, offset: u64) {
        let offset = offset / PAGE * PAGE;
        if self.query.offset != offset {
            self.query.offset = offset;
            self.gates[Which::Objects.index()].dirty = true;
        }
    }

    /// Selects an object by id (`None` clears): it stays selected through
    /// refreshes, paging and filters until another is chosen.
    pub fn select(&mut self, id: Option<String>) {
        if self.query.selected != id {
            self.query.selected = id;
            self.objects.selected = None;
            self.gates[Which::Objects.index()].dirty = true;
        }
    }

    /// How long the game has been asked for the page and not answered.
    pub fn waited(&self, which: Which, now: Instant) -> Option<Duration> {
        self.gate(which).since.map(|t| now.saturating_duration_since(t))
    }

    /// How long the game has been asked for the page and said nothing at
    /// all, not even that it is loading.
    pub fn silent(&self, which: Which, now: Instant) -> Option<Duration> {
        self.gate(which).silent.map(|t| now.saturating_duration_since(t))
    }

    pub fn state(&self, which: Which) -> State {
        let gate = self.gate(which);
        let shown = match which {
            Which::Session => self.session.is_some(),
            Which::Rendering => self.rendering.is_some(),
            Which::Objects => {
                let o = &self.objects;
                o.pools.is_some() || o.memory.is_some() || o.table.is_some()
            }
        };
        if self.key.is_none() {
            State::Offline
        } else if shown {
            State::Ready
        } else if gate.failed.is_some() {
            State::Failed
        } else {
            State::Waiting
        }
    }

    /// The reads are now of `nonce`'s session: what the last one showed is
    /// dropped, its worker ends and its replies are ignored. The pages
    /// that were shown stay wanted.
    pub fn rekey(&mut self, nonce: Option<u64>) {
        if self.key == nonce {
            return;
        }
        self.key = nonce;
        self.worker = None;
        self.session = None;
        self.rendering = None;
        self.objects = ObjectsView::default();
        for gate in &mut self.gates {
            *gate = Gate { wanted: gate.wanted, ..Gate::default() };
        }
        // An id of another process names nothing in this one.
        self.query.offset = 0;
        self.query.selected = None;
    }

    /// Once a frame: follows the session, takes the worker's replies and
    /// asks again for each page shown whose last read is [`EVERY`] old or
    /// whose query changed, one read per page in flight.
    pub fn pump(&mut self, session: Option<(u64, Endpoint)>, now: Instant) {
        self.rekey(session.as_ref().map(|s| s.0));
        let mut replies = Vec::new();
        if let Some(w) = &self.worker {
            while let Ok(done) = w.done.try_recv() {
                replies.push(done);
            }
        }
        for done in replies {
            self.accept(done, now);
        }
        let wanted: Vec<Which> = Which::ALL
            .into_iter()
            .filter(|w| std::mem::take(&mut self.gates[w.index()].wanted))
            .collect();
        let Some((nonce, endpoint)) = session else { return };
        if wanted.is_empty() {
            // No page shown for a while: the connection closes.
            let busy = self.gates.iter().any(Gate::in_flight);
            if !busy && self.last_wanted.is_none_or(|t| now.duration_since(t) >= IDLE) {
                self.worker = None;
            }
            return;
        }
        self.last_wanted = Some(now);
        for which in wanted {
            let gate = &self.gates[which.index()];
            // Hold pauses the clock's reads, not the ones asked for, nor a
            // page's first read (of a new session too).
            if which == Which::Objects && self.hold && !gate.dirty && gate.asked.is_some() {
                continue;
            }
            let due = gate.dirty || gate.asked.is_none_or(|t| now.duration_since(t) >= EVERY);
            if gate.in_flight() || !due {
                continue;
            }
            let job = match which {
                Which::Session => Job::Session,
                Which::Rendering => Job::Rendering,
                Which::Objects => Job::Objects(self.query.clone()),
            };
            self.send(nonce, &endpoint, job, now);
        }
    }

    fn send(&mut self, nonce: u64, endpoint: &Endpoint, job: Job, now: Instant) {
        let worker = self.worker.get_or_insert_with(|| Worker::spawn(nonce, endpoint.clone()));
        self.next_id += 1;
        let id = self.next_id;
        let which = job.which();
        let sent = worker.jobs.send((id, job)).is_ok();
        let gate = &mut self.gates[which.index()];
        gate.asked = Some(now);
        gate.since.get_or_insert(now);
        gate.silent.get_or_insert(now);
        gate.dirty = false;
        if sent {
            gate.in_flight = Some(id);
        } else {
            gate.failed = Some("the reader could not start".to_owned());
            self.worker = None;
        }
    }

    /// A worker's reply. One of another session, or not the read in
    /// flight, is dropped.
    pub fn accept(&mut self, done: Done, now: Instant) {
        if Some(done.nonce) != self.key {
            return;
        }
        let which = done.job.which();
        let gate = &mut self.gates[which.index()];
        if gate.in_flight != Some(done.id) {
            return;
        }
        gate.in_flight = None;
        // A code is the game's own word, if only that it is loading.
        if done.answers.iter().any(|a| a.result.as_ref().map_or_else(|f| f.code.is_some(), |_| true)) {
            gate.silent = None;
        }
        let failures: Vec<&Failed> =
            done.answers.iter().filter_map(|a| a.result.as_ref().err()).filter(|f| !f.absent() && !f.gone()).collect();
        gate.loading = failures.iter().any(|f| f.loading());
        gate.refused = failures.iter().filter(|f| !f.loading()).map(|f| f.message.clone()).collect();
        gate.failures = failures.iter().map(|f| f.message.clone()).collect();
        gate.absent = done
            .answers
            .iter()
            .filter(|a| a.result.as_ref().err().is_some_and(Failed::absent))
            .map(|a| a.method)
            .collect();
        // `GONE` is the game's answer about the selected object, not a
        // failed read.
        let answered = done.answers.iter().any(|a| a.result.as_ref().map_or_else(Failed::gone, |_| true));
        if !answered {
            gate.failed = if !gate.refused.is_empty() {
                Some(gate.refused.join("; "))
            } else if gate.loading {
                None
            } else {
                Some(format!("the game offers none of {}", gate.absent.join(", ")))
            };
            return;
        }
        gate.failed = None;
        gate.since = None;
        gate.answered = Some(now);
        if !gate.loading {
            gate.whole = Some(now);
        }
        match done.job {
            Job::Session => self.session = Some(session_view(&done.answers, self.session.take())),
            Job::Rendering => {
                self.rendering = Some(answer(&done.answers, "host.memory.gpu").map(gpu_census).unwrap_or_default())
            }
            Job::Objects(query) => {
                let o = &mut self.objects;
                if let Some(v) = answer(&done.answers, "world.pools") {
                    o.pools = Some(Part { value: parse_pools(v), at: now });
                }
                if let Some(m) = answer(&done.answers, agent_proto::method::HOST_MEMORY).and_then(parse_memory) {
                    o.memory = Some(Part { value: m, at: now });
                }
                let selected = query.selected.clone();
                if let Some(v) = answer(&done.answers, "world.query") {
                    o.table = Some(Part { value: parse_table(v, query), at: now });
                }
                // The object read for a selection since changed is not this one's.
                if selected.is_some() && selected == self.query.selected {
                    let read = done.answers.iter().find(|a| a.method == "world.object").map(|a| &a.result);
                    match read {
                        Some(Ok(v)) => o.selected = Some(Part { value: Selected::Object(v["object"].clone()), at: now }),
                        Some(Err(f)) if f.gone() => o.selected = Some(Part { value: Selected::Gone, at: now }),
                        _ => {}
                    }
                }
            }
        }
    }

    /// A page as `engine.live` answers it, `now` giving the ages.
    pub fn json(&self, which: Which, now: Instant) -> Value {
        let gate = self.gate(which);
        let age = |at: Option<Instant>| at.map(|t| now.saturating_duration_since(t).as_millis() as u64);
        let mut v = json!({
            "page": which.name(),
            "paired": self.key.is_some(),
            "session": self.key,
            "state": self.state(which).name(),
            "age_ms": age(gate.answered),
            "in_flight": gate.in_flight(),
            "loading": gate.loading,
            "failures": gate.failures,
            "absent": gate.absent,
            "error": gate.failed,
        });
        match which {
            Which::Session => v["view"] = self.session.as_ref().map_or(Value::Null, session_json),
            Which::Rendering => {
                v["gpu"] = self.rendering.as_ref().map_or(Value::Null, |rows| {
                    rows.iter().map(|(name, value)| json!({"name": name, "value": value})).collect()
                })
            }
            Which::Objects => {
                let o = &self.objects;
                v["hold"] = json!(self.hold);
                v["filter"] = json!(self.filter);
                v["query"] = json!({"kinds": self.query.kinds, "tag": self.query.tag, "offset": self.query.offset, "page": PAGE});
                v["pools"] = o.pools.as_ref().map_or(Value::Null, |p| {
                    json!({
                        "age_ms": age(Some(p.at)),
                        "rows": p.value.iter().map(|b| json!({"name": b.name, "used": b.used, "capacity": b.capacity})).collect::<Vec<_>>(),
                    })
                });
                v["memory"] = o.memory.as_ref().map_or(Value::Null, |m| {
                    json!({
                        "age_ms": age(Some(m.at)),
                        "footprint_bytes": m.value.footprint,
                        "peak_bytes": m.value.peak,
                        "soft": m.value.soft,
                        "hard": m.value.hard,
                        "growth_bytes_per_min": m.value.growth_per_min,
                        "bound": m.value.fraction().map(|(f, what)| json!({"fraction": f, "of": what})),
                        "probes": m.value.probes.iter().map(|(n, x)| json!({"name": n, "value": x})).collect::<Vec<_>>(),
                    })
                });
                v["table"] = o.table.as_ref().map_or(Value::Null, |t| {
                    let table = &t.value;
                    json!({
                        "age_ms": age(Some(t.at)),
                        "total": table.total,
                        "offset": table.offset,
                        "more": table.more,
                        "truncated": table.truncated(),
                        "empty": table.empty() && !table.query.filtered(),
                        "no_matches": table.empty() && table.query.filtered(),
                        "tick": table.tick,
                        // Whether it answers the filter and page asked now.
                        "current": table.query.kinds == self.query.kinds
                            && table.query.tag == self.query.tag
                            && table.query.offset == self.query.offset,
                        "rows": table.rows.iter().map(|r| json!({
                            "id": r.id, "kind": r.kind, "definition": r.definition, "pos": r.position, "team": r.team,
                        })).collect::<Vec<_>>(),
                    })
                });
                v["selected"] = match (&self.query.selected, &o.selected) {
                    (None, _) => Value::Null,
                    (Some(id), None) => json!({"id": id, "state": "waiting"}),
                    (Some(id), Some(p)) => match &p.value {
                        Selected::Object(object) => json!({"id": id, "state": "live", "age_ms": age(Some(p.at)), "object": object}),
                        Selected::Gone => json!({"id": id, "state": "gone", "age_ms": age(Some(p.at))}),
                    },
                };
            }
        }
        v
    }
}

fn session_json(s: &SessionView) -> Value {
    json!({
        "map": s.map, "mode": s.mode, "phase": s.phase, "paused": s.paused,
        "tick": s.tick, "map_ticks": s.map_ticks, "present": s.present, "fps": s.fps,
        "protocol": s.protocol,
        "load": s.load.as_ref().map(|(stage, f)| json!({"stage": stage, "fraction": f})),
        "loads": s.loads, "pid": s.pid, "windowed": s.windowed,
        "footprint_bytes": s.footprint, "uptime_ms": s.uptime_ms,
        "tier": s.tier, "build": s.build, "background": s.background, "players": s.players,
    })
}

#[cfg(test)]
impl Live {
    /// Tests: a read of `which` for session `nonce` left in flight, as a
    /// pump would send it; its id.
    pub(crate) fn in_flight_for_test(&mut self, nonce: u64, which: Which) -> u64 {
        self.posed = true;
        self.rekey(Some(nonce));
        self.next_id += 1;
        self.gates[which.index()].in_flight = Some(self.next_id);
        self.next_id
    }

    /// Tests: what it holds stands for a game that is not there, so
    /// Studio's frame leaves it, and what is asked of that game, as they are.
    pub(crate) fn posed(&self) -> bool {
        self.posed
    }

    /// Tests: `answers` as the game's reply to a read of `job` for
    /// session `nonce`.
    pub(crate) fn answer_for_test(&mut self, nonce: u64, job: Job, answers: Vec<Answer>) {
        let id = self.in_flight_for_test(nonce, job.which());
        self.accept(Done { nonce, id, job, answers }, Instant::now());
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
