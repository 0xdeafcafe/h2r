//! The agent session's scope (docs/apps/studio/studio-agent.md, "Fence 3:
//! the scope", the "Scoped read" slice): grants, the agent listener's bind
//! gate, the positive list of admitted methods and the journal.
//!
//! - [`Grants`]: this Studio window's grants. A grant is a bearer token
//!   tied to this window, one session, a project (package ids), a mode and
//!   an expiry. Studio keeps only the token's SHA-256 (the verifier) and
//!   whether it is revoked; the raw token goes to the session's
//!   environment (`$H2_STUDIO_AGENT`) once, from [`Grants::issue`].
//! - [`gate`]: the agent listener's connection thread runs every request
//!   through it before anything is queued, so the memory fast path,
//!   notifications and the `review.wait` special case never see an
//!   unbound or unchecked request. The first request must be
//!   `session.bind {token}`; anything else, a bad grant or a second bind
//!   closes the connection.
//! - [`ADMITTED`] and `Api::call_as`: on the app's thread, each bound call
//!   is checked again (revoked, expired), then admitted only if its method
//!   is on the list and its target resolves inside the session's project.
//!   No method is admitted by default: a new one stays closed until it is
//!   traced and added here.
//! - The journal: every admitted or refused call, never the token, in
//!   memory ([`Grants::journal`]) and, when [`Grants::set_journal_dir`]
//!   names one, as JSON lines in `<dir>/<session>.jsonl`.
//!
//! An ordinary listener's connections carry [`Actor::Owner`] and none of
//! this applies: the owner's tokenless clients keep the ordinary API.
//!
//! The assistant's listener (`server::Listener::chat`) carries [`Actor::Chat`]:
//! the whole API except [`OWNER_ONLY`] and writes to the expedition
//! ([`chat_call_refusal`], docs/apps/studio/assistant.md).
//!
//! The Director's listener (`server::Listener::director`) carries
//! [`Actor::Director`]: the Director's Rush session, which calls
//! [`DIRECTOR_ADMITTED`] and nothing else ([`director_refusal`]).

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agent_proto::{Request, Response, RpcError};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use studio_proto::{code, method as m};

use super::{Api, P, Reply, describe, err};
use crate::App;

/// The methods an agent session may call, each traced for what it reads
/// and writes. Everything else is refused (`not_admitted`).
///
/// - `session.bind`: answered by [`gate`] on the connection thread.
/// - `session.methods`: this list's definitions only.
/// - `project.read`: reads one project's resolution and writes nothing;
///   admitted when the project it names resolves to a package of the
///   session's project.
pub const ADMITTED: &[&str] = &[m::SESSION_BIND, m::METHODS, m::PROJECT_READ];

/// Rows kept in memory; the journal file keeps every row.
const JOURNAL_ROWS: usize = 1024;

/// What an agent session may do beyond reads, once later slices admit
/// edits and play (studio-agent.md, the admitted operation table). The
/// read this slice admits runs in every mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Ask,
    Edit,
    Auto,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Ask => "ask",
            Mode::Edit => "edit",
            Mode::Auto => "auto",
        }
    }
}

/// What the owner grants a session.
#[derive(Clone, Debug)]
pub struct Grant {
    /// The session's id (Rush's session UUID in the panel).
    pub session: String,
    /// The package ids the session's project holds.
    pub project: Vec<String>,
    pub mode: Mode,
    /// How long the token binds for.
    pub ttl: Duration,
}

/// Who sent a queued request.
#[derive(Clone, Debug)]
pub enum Actor {
    /// The window, or a client of the ordinary socket: the owner.
    Owner,
    /// A connection of the agent listener, bound to a session.
    Agent(Binding),
    /// A connection of the assistant's listener: the assistant. It
    /// calls what the owner can but [`OWNER_ONLY`].
    Chat,
    /// A connection of the Director's listener: the Director's Rush
    /// session. It calls [`DIRECTOR_ADMITTED`] and nothing else.
    Director,
    /// A match-specific Director socket. The transport supplies the run id.
    Incursion(String),
}

/// Reject old connections as well as requests naming a different run.
/// Only the two Incursion tools are exposed, never the Firefight tools.
pub fn incursion_refusal(request: &Request, bound: &str, active: Option<&str>) -> Option<RpcError> {
    let why = if !matches!(request.method.as_str(), m::INCURSION_OBS | m::INCURSION_ACT) {
        "not_admitted"
    } else if request.id.is_none() {
        "notification"
    } else if active != Some(bound) || request.params["run"].as_str() != Some(bound) {
        "wrong_run"
    } else {
        return None;
    };
    let mut e = err(code::REFUSED, format!("Incursion Director refused {} ({why})", request.method));
    e.data = Some(json!({"scope":"incursion","why":why,"method":request.method}));
    Some(e)
}

/// The methods the Director's session may call: its acts, its terrain and its reads of
/// the observation, the builders and the map's places. Every other method is refused.
pub const DIRECTOR_ADMITTED: &[&str] = &[
    m::DIRECTOR_ACT,
    m::DIRECTOR_OBS,
    m::DIRECTOR_TERRAIN,
    m::DIRECTOR_SITE,
    m::DIRECTOR_PLACES,
    m::DIRECTOR_TEMPLATES,
];

/// The Director's refusal of a method it is not admitted to: `REFUSED`
/// with `data: {scope: "director", why: "not_admitted", method}`; `None`
/// for [`DIRECTOR_ADMITTED`].
pub fn director_refusal(method: &str) -> Option<RpcError> {
    if DIRECTOR_ADMITTED.contains(&method) {
        return None;
    }
    let mut e = err(
        code::REFUSED,
        format!("{method} is not one of the Director's: its session calls director.act, director.obs, director.terrain, director.site, director.places and director.templates only"),
    );
    e.data = Some(json!({"scope": "director", "why": "not_admitted", "method": method}));
    Some(e)
}

/// The owner's verdicts (the Studio agent skill's owner-only steps):
/// Accept, Key, Settle, resolving a review, approving, enabling or
/// exporting a package. The assistant stages the work, puts it up
/// with `review.add` and stops; the owner decides in the window.
pub const OWNER_ONLY: &[&str] = &[
    m::PLAN_ACCEPT,
    m::LOOK_ACCEPT,
    m::CONCEPT_SETTLE,
    m::REVIEW_RESOLVE,
    m::IMAGE_ACCEPT,
    m::IMAGE_APPLY,
    m::MAKE_PICTURE_KEEP,
    m::MAKE_LIKE_KEEP,
    m::MAKE_CODE_KEEP,
    "asset.new.keep",
    "codex.sign_in",
    "codex.sign_out",
    super::assistant::OWNERS[0],
    super::assistant::OWNERS[1],
    super::assistant::OWNERS[2],
    m::PACKAGE_ENABLE,
    m::PACKAGE_EXPORT,
    m::PACKAGE_SHARE,
    m::PACKAGE_SHARE_WORDS,
    m::PLAYLIST_LIVE_PUBLISH,
    m::PLAYLIST_LIVE_RESTORE,
    m::DIRECTOR_START,
    m::INCURSION_ACT,
    m::DIRECTOR_ACT,
    m::DIRECTOR_TERRAIN,
    m::DIRECTOR_SITE,
    m::DIRECTOR_TEMPLATE,
    m::DIRECTOR_RATE,
];

/// Expedition reads and writes share a method. Only status and offline
/// checks are open to the assistant, including status with omitted params.
pub fn chat_call_refusal(request: &Request) -> Option<RpcError> {
    let method = request.method.as_str();
    if method == m::COPY_SETTING && request.params.get("works_in").is_some() {
        let mut e = err(code::REFUSED, "Only you can change where assistants edit");
        e.data = Some(json!({"scope": "chat", "why": "owner_only", "method": method}));
        return Some(e);
    }
    if matches!(method, m::DIRECTOR_INCURSION | m::DIRECTOR_EXPEDITION)
        && request.params.get("action").is_some_and(|a| a != "status" && a != "check")
    {
        let mut e = err(code::REFUSED, "Only the owner can start or stop this run in the Director tab");
        e.data = Some(json!({"scope": "chat", "why": "owner_only", "method": method}));
        return Some(e);
    }
    // The owner's bar sends what it does not run to this very session, and
    // runs commands past the Agent request's gate: the assistant calls the
    // method itself (`command.run`, or the method a row names).
    if method == m::SHELL_COMMAND {
        let mut e = err(
            code::REFUSED,
            "shell.command is the owner's command pane: call command.run or the method itself",
        );
        e.data = Some(json!({"scope": "chat", "why": "owner_bar", "method": method}));
        return Some(e);
    }
    chat_refusal(method)
}

/// The assistant's refusal of an owner's verdict: `REFUSED` with
/// `data: {scope: "chat", why: "owner_only", method}`; `None` for any
/// other method.
pub fn chat_refusal(method: &str) -> Option<RpcError> {
    if !OWNER_ONLY.contains(&method) {
        return None;
    }
    let mut e = err(
        code::REFUSED,
        format!(
            "{method} is the owner's verdict: the assistant stages the work, puts it up with review.add and \
             stops; the owner decides in the window"
        ),
    );
    e.data = Some(json!({"scope": "chat", "why": "owner_only", "method": method}));
    Some(e)
}

/// A bound agent connection: its session and the grant it bound with.
#[derive(Clone, Debug)]
pub struct Binding {
    pub session: String,
    /// The connection's number on the agent listener (the journal's
    /// `conn`).
    pub conn: u64,
    verifier: [u8; 32],
}

/// Why the scope refused a call: `data.why` of the `REFUSED` error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The agent listener's first request was not `session.bind`.
    Unbound,
    /// `session.bind` with no token.
    NoGrant,
    /// A token this window never issued.
    UnknownGrant,
    /// A token another Studio window issued.
    WrongWindow,
    Expired,
    Revoked,
    /// A second `session.bind` on a bound connection.
    Rebind,
    /// A notification (no id): the agent listener runs none.
    Notification,
    /// A method off [`ADMITTED`].
    NotAdmitted,
    /// A target that does not resolve inside the session's project.
    OutsideProject,
    /// An admitted method's params that do not fit its shape: the error is
    /// the method's own INVALID_PARAMS.
    Params,
}

impl Why {
    pub fn as_str(self) -> &'static str {
        match self {
            Why::Unbound => "unbound",
            Why::NoGrant => "no_grant",
            Why::UnknownGrant => "unknown_grant",
            Why::WrongWindow => "wrong_window",
            Why::Expired => "expired",
            Why::Revoked => "revoked",
            Why::Rebind => "rebind",
            Why::Notification => "notification",
            Why::NotAdmitted => "not_admitted",
            Why::OutsideProject => "outside_project",
            Why::Params => "params",
        }
    }

    /// The text the agent reads (studio-agent.md, "Refusals").
    fn text(self, method: &str) -> String {
        match self {
            Why::Unbound => "the agent socket answers only after session.bind {token}".into(),
            Why::NoGrant => "session.bind needs the session's token ($H2_STUDIO_AGENT)".into(),
            Why::UnknownGrant => "this token is not a grant of this ick".into(),
            Why::WrongWindow => "this token was granted by another ick window".into(),
            Why::Expired => {
                "this session's grant has expired. The owner can start the session again".into()
            }
            Why::Revoked => "this session's grant was revoked".into(),
            Why::Rebind => "this connection is already bound".into(),
            Why::Notification => "the agent socket answers requests only, not notifications".into(),
            Why::NotAdmitted => format!("{method} is not open to the agent session"),
            // Refusals name the project ([`Api::call_as`]); this is the
            // text when none is at hand.
            Why::OutsideProject => format!("{method} names something outside this session's project"),
            Why::Params => format!("{method}: params that do not fit its shape"),
        }
    }
}

/// The scope's `REFUSED` error: `data: {scope: "agent", why, method}`.
pub fn refused(why: Why, method: &str, message: String) -> RpcError {
    let mut e = err(code::REFUSED, message);
    e.data = Some(json!({"scope": "agent", "why": why.as_str(), "method": method}));
    e
}

fn refusal(why: Why, method: &str) -> RpcError {
    refused(why, method, why.text(method))
}

/// One journal row.
#[derive(Clone, Debug)]
pub struct Row {
    pub i: u64,
    pub at_ms: u64,
    /// None before a bind.
    pub session: Option<String>,
    pub conn: u64,
    pub method: String,
    pub admitted: bool,
    pub why: Option<Why>,
    /// What an admitted call resolved to (a package id).
    pub target: Option<String>,
}

impl Row {
    pub fn json(&self) -> Value {
        let mut v = json!({
            "i": self.i,
            "at_ms": self.at_ms,
            "session": self.session,
            "conn": self.conn,
            "method": self.method,
            "verdict": if self.admitted { "admitted" } else { "refused" },
        });
        if let Some(why) = self.why {
            v["why"] = json!(why.as_str());
        }
        if let Some(t) = &self.target {
            v["target"] = json!(t);
        }
        v
    }
}

struct Entry {
    session: String,
    project: Vec<String>,
    mode: Mode,
    expires: Instant,
    revoked: bool,
}

#[derive(Default)]
struct Inner {
    grants: HashMap<[u8; 32], Entry>,
    journal: VecDeque<Row>,
    next_row: u64,
    dir: Option<PathBuf>,
}

/// One Studio window's grants and journal, shared by its agent listener's
/// connection threads and the app's thread.
pub struct Grants {
    window: String,
    next_conn: AtomicU64,
    inner: Mutex<Inner>,
}

impl Default for Grants {
    fn default() -> Self {
        Self::new()
    }
}

/// A live grant as a call sees it.
pub(crate) struct Live {
    pub project: Vec<String>,
    pub mode: Mode,
}

impl Grants {
    /// A window's grants, none issued, under a fresh window id.
    pub fn new() -> Self {
        let window = match random::<8>() {
            Ok(b) => hex(&b),
            // The window id is not secret: it tells grants of two windows
            // apart.
            Err(_) => format!(
                "{:08x}{:08x}",
                std::process::id(),
                SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.subsec_nanos())
            ),
        };
        Grants {
            window,
            next_conn: AtomicU64::new(1),
            inner: Mutex::new(Inner::default()),
        }
    }

    /// This window's id, the second part of every token it issues.
    pub fn window(&self) -> &str {
        &self.window
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Issues a grant: the raw token, `h2sa.<window>.<secret>`, returned
    /// once and kept nowhere in Studio (only its SHA-256 is).
    pub fn issue(&self, g: Grant) -> std::io::Result<String> {
        let token = format!("h2sa.{}.{}", self.window, hex(&random::<32>()?));
        let entry = Entry {
            session: g.session,
            project: g.project,
            mode: g.mode,
            expires: Instant::now() + g.ttl,
            revoked: false,
        };
        self.lock().grants.insert(verifier(&token), entry);
        Ok(token)
    }

    /// Revokes every grant of `session`: its tokens no longer bind, and
    /// its bound connections' next calls are refused, queued ones
    /// included. Returns how many grants it revoked.
    pub fn revoke(&self, session: &str) -> usize {
        let mut inner = self.lock();
        let mut n = 0;
        for e in inner.grants.values_mut().filter(|e| e.session == session && !e.revoked) {
            e.revoked = true;
            n += 1;
        }
        n
    }

    /// Changes the project of every grant of `session` (the owner's
    /// decision only: no socket method calls this).
    pub fn set_project(&self, session: &str, project: Vec<String>) {
        for e in self.lock().grants.values_mut().filter(|e| e.session == session) {
            e.project = project.clone();
        }
    }

    /// Where the journal is also written: `<dir>/<session>.jsonl`, and
    /// `<dir>/unbound.jsonl` for rows before a bind. None: memory only.
    pub fn set_journal_dir(&self, dir: Option<PathBuf>) {
        self.lock().dir = dir;
    }

    /// The journal's rows in memory, oldest first.
    pub fn journal(&self) -> Vec<Row> {
        self.lock().journal.iter().cloned().collect()
    }

    fn next_conn(&self) -> u64 {
        self.next_conn.fetch_add(1, Ordering::Relaxed)
    }

    /// The grant `token` names, checked: this window's, known, unexpired
    /// and not revoked.
    fn bind(&self, token: &str, conn: u64) -> Result<Binding, Why> {
        let mut parts = token.splitn(3, '.');
        let (Some("h2sa"), Some(window), Some(_)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(Why::UnknownGrant);
        };
        let v = verifier(token);
        let inner = self.lock();
        let Some(e) = inner.grants.get(&v) else {
            return Err(if window != self.window {
                Why::WrongWindow
            } else {
                Why::UnknownGrant
            });
        };
        check(e)?;
        Ok(Binding {
            session: e.session.clone(),
            conn,
            verifier: v,
        })
    }

    /// The grant `b` bound with, as it stands now.
    pub(crate) fn live(&self, b: &Binding) -> Result<Live, Why> {
        let inner = self.lock();
        let e = inner.grants.get(&b.verifier).ok_or(Why::Revoked)?;
        check(e)?;
        Ok(Live {
            project: e.project.clone(),
            mode: e.mode,
        })
    }

    /// Adds a journal row (and its file line).
    pub(crate) fn record(
        &self,
        session: Option<&str>,
        conn: u64,
        method: &str,
        verdict: Result<Option<String>, Why>,
    ) {
        let mut inner = self.lock();
        inner.next_row += 1;
        let (admitted, why, target) = match verdict {
            Ok(target) => (true, None, target),
            Err(why) => (false, Some(why), None),
        };
        let row = Row {
            i: inner.next_row,
            at_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64),
            session: session.map(str::to_owned),
            conn,
            method: method.to_owned(),
            admitted,
            why,
            target,
        };
        if let Some(dir) = &inner.dir {
            let name = format!("{}.jsonl", file_name(session.unwrap_or("unbound")));
            let _ = std::fs::create_dir_all(dir);
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join(name))
            {
                let _ = writeln!(f, "{}", row.json());
            }
        }
        if inner.journal.len() == JOURNAL_ROWS {
            inner.journal.pop_front();
        }
        inner.journal.push_back(row);
    }
}

fn check(e: &Entry) -> Result<(), Why> {
    if e.revoked {
        return Err(Why::Revoked);
    }
    if Instant::now() >= e.expires {
        return Err(Why::Expired);
    }
    Ok(())
}

/// A session id as a file name: anything but letters, digits, `-` and `_`
/// becomes `_`.
fn file_name(session: &str) -> String {
    session
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

fn verifier(token: &str) -> [u8; 32] {
    let mut v = [0u8; 32];
    v.copy_from_slice(&Sha256::digest(token.as_bytes()));
    v
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// `N` bytes from the OS's random source.
fn random<const N: usize>() -> std::io::Result<[u8; N]> {
    let mut b = [0u8; N];
    host_shell::random(&mut b)?;
    Ok(b)
}

/// What the agent listener's connection thread does with a request.
pub(crate) enum Gate {
    /// Answer it here and keep reading.
    Answer(Response),
    /// Answer it (a request) or not (a notification), then close.
    Close(Option<Response>),
    /// Queue it for the app's thread as this actor.
    Pass(Request, Actor),
}

/// One agent connection's state: its number and, once bound, its binding.
pub(crate) struct Conn {
    pub id: u64,
    pub bound: Option<Binding>,
}

impl Conn {
    pub fn new(grants: &Grants) -> Self {
        Conn {
            id: grants.next_conn(),
            bound: None,
        }
    }
}

/// The agent listener's check of one request, before anything is queued.
pub(crate) fn gate(grants: &Grants, conn: &mut Conn, req: Request) -> Gate {
    let session = conn.bound.as_ref().map(|b| b.session.clone());
    let id = conn.id;
    let refuse = |why: Why, close: bool| {
        grants.record(session.as_deref(), id, &req.method, Err(why));
        let r = req.id.clone().map(|id| Response::err(id, refusal(why, &req.method)));
        match (close, r) {
            (false, Some(r)) => Gate::Answer(r),
            (_, r) => Gate::Close(r),
        }
    };
    if req.id.is_none() {
        return refuse(Why::Notification, true);
    }
    let Some(b) = conn.bound.clone() else {
        if req.method != m::SESSION_BIND {
            return refuse(Why::Unbound, true);
        }
        let token = req.params.get("token").and_then(Value::as_str).filter(|t| !t.is_empty());
        let Some(token) = token else {
            return refuse(Why::NoGrant, true);
        };
        return match grants.bind(token, id) {
            Err(why) => refuse(why, true),
            Ok(b) => {
                let Ok(live) = grants.live(&b) else {
                    return refuse(Why::Revoked, true);
                };
                grants.record(Some(&b.session), id, &req.method, Ok(None));
                let answer = json!({
                    "session": b.session,
                    "mode": live.mode.as_str(),
                    "project": live.project,
                    "window": grants.window(),
                });
                conn.bound = Some(b);
                Gate::Answer(Response::ok(req.id.clone().expect("checked above"), answer))
            }
        };
    };
    if req.method == m::SESSION_BIND {
        return refuse(Why::Rebind, true);
    }
    if let Err(why) = grants.live(&b) {
        return refuse(why, true);
    }
    Gate::Pass(req, Actor::Agent(b))
}

impl Api {
    /// This window's grants: whoever issues a session's grant, and the
    /// agent listener ([`super::server::Listener::agent`]).
    pub fn grants(&self) -> std::sync::Arc<Grants> {
        std::sync::Arc::clone(&self.grants)
    }

    /// Runs a bound agent connection's call: the grant checked again
    /// (queued work after a revoke is refused), then the method's place
    /// on [`ADMITTED`], then its target, each verdict journalled before
    /// the call runs.
    pub(crate) fn call_as(&mut self, app: &mut App, b: &Binding, method: &str, params: Value) -> Reply {
        let grants = self.grants();
        let refuse = |why: Why, e: RpcError| {
            grants.record(Some(&b.session), b.conn, method, Err(why));
            Err(e)
        };
        let live = match grants.live(b) {
            Ok(l) => l,
            Err(why) => return refuse(why, refusal(why, method)),
        };
        if !ADMITTED.contains(&method) || method == m::SESSION_BIND {
            return refuse(Why::NotAdmitted, refusal(Why::NotAdmitted, method));
        }
        match method {
            m::METHODS => {
                grants.record(Some(&b.session), b.conn, method, Ok(None));
                Ok(Value::Array(
                    self.method_table().ordered
                        .iter()
                        .filter(|d| ADMITTED.contains(&d.name))
                        .map(describe)
                        .collect(),
                ))
            }
            m::PROJECT_READ => {
                let params = match params {
                    Value::Null => json!({}),
                    p => p,
                };
                // The params' shape first: a malformed call is the
                // handler's INVALID_PARAMS, journalled as `params`.
                let which = (|| {
                    if let Some(d) = self.method_table().get(method) {
                        super::check_params(d, &params)?;
                    }
                    let p = P(&params);
                    Ok::<_, RpcError>(match p.opt_str("level")? {
                        Some(level) => format!("{}/{level}", p.str("project")?),
                        None => p.str("project")?.to_owned(),
                    })
                })();
                let which = match which {
                    Ok(w) => w,
                    Err(e) => return refuse(Why::Params, e),
                };
                let package = ::workspace::project::load(&app.project_roots(), &which)
                    .ok()
                    .map(|f| f.package)
                    .filter(|id| live.project.contains(id));
                let Some(package) = package else {
                    let text = format!(
                        "project \"{which}\" is not in this session's project ({}). Ask the owner to add it",
                        live.project.join(", ")
                    );
                    return refuse(Why::OutsideProject, refused(Why::OutsideProject, method, text));
                };
                grants.record(Some(&b.session), b.conn, method, Ok(Some(package)));
                self.call(app, method, params)
            }
            // A method put on the list without an arm here stays closed.
            _ => refuse(Why::NotAdmitted, refusal(Why::NotAdmitted, method)),
        }
    }
}
