//! The studio's socket: a local Unix socket only (never TCP), readable and
//! writable by the user alone. One thread accepts; one per connection reads
//! lines, answers process-memory reads, and queues document calls. Nothing here touches
//! the [`App`](crate::App): whoever owns it answers the queue
//! ([`super::Api::pump`]), so a window answers between frames and the
//! user sees each edit as it lands.
//!
//! An agent listener ([`Listener::agent`]) shares the queue: its
//! connections run every request through [`super::scope::gate`] first, so
//! nothing is queued (or answered from memory) before the connection binds
//! to a grant, and each queued request carries its [`Actor`].

use std::io::{BufRead, BufReader, Read, Write};
#[cfg(any(unix, windows))]
use agent_proto::local_socket::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;

#[cfg(any(unix, windows))]
use agent_proto::Progress;
use agent_proto::{Request, Response, RpcError};
use serde_json::Value;
use studio_proto::code;

pub use super::scope::Actor;
use super::scope::{self, Grants};

/// Longest request line accepted (16 MiB: a variant's text or a long
/// script line); longer closes the connection.
const MAX_LINE: u64 = 16 << 20;

/// How often a client that asked for progress is told what a slow call is
/// doing ([`super::doing`]).
#[cfg(any(unix, windows))]
const TELL: std::time::Duration = std::time::Duration::from_millis(if cfg!(test) { 20 } else { 5000 });

#[cfg(any(unix, windows))]
static PENDING_REQUESTS: mem_watch::Counter =
    mem_watch::Counter::new("studio.agent.pending_requests");
#[cfg(any(unix, windows))]
static REPLY_BYTES: mem_watch::Counter = mem_watch::Counter::new("studio.agent.reply_buffer_bytes");

/// What a queued request calls to wake whoever answers the queue: the
/// window's event loop, idle between frames (`main.rs`).
static WAKER: std::sync::OnceLock<std::sync::Mutex<Box<dyn Fn() + Send>>> =
    std::sync::OnceLock::new();

/// Sets the wake call for queued requests (once; later calls are ignored).
pub fn set_waker(wake: impl Fn() + Send + 'static) {
    let _ = WAKER.set(std::sync::Mutex::new(Box::new(wake)));
}

/// Wake Studio's event loop when a socket request or Rules page event arrives.
#[cfg(any(unix, windows))]
pub fn wake() {
    if let Some(w) = WAKER.get()
        && let Ok(w) = w.lock()
    {
        w();
    }
}

/// One request waiting for the app, and where its answer goes.
pub struct Incoming {
    pub request: Request,
    reply: mpsc::Sender<Option<Response>>,
    /// Gone when the connection is.
    client: std::sync::Weak<()>,
    /// Who sent it: the owner (the ordinary socket) or a bound agent
    /// session (the agent listener).
    pub actor: Actor,
}

impl Incoming {
    /// Sends the answer back to the connection (`None`: a notification).
    pub fn answer(&self, r: Option<Response>) {
        let _ = self.reply.send(r);
    }

    /// Whether whoever asked has hung up. A client that asked for progress
    /// is found to have when it is next told some.
    pub(super) fn abandoned(&self) -> bool {
        self.client.strong_count() == 0
    }
}

/// The listening socket. Dropping it stops accepting and removes the file.
pub struct Listener {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    acceptor: Option<thread::JoinHandle<()>>,
    /// The queue its connections feed, which an agent listener beside it
    /// joins.
    queue: mpsc::Sender<Incoming>,
}

impl Listener {
    /// A new match binds a fresh socket to this queue. Connections keep
    /// their original run identity even after the listener is dropped.
    pub fn incursion_door(&self) -> IncursionDoor {
        IncursionDoor(self.queue.clone(), self.path.clone())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The agent listener at `path` beside this one: its calls join this
    /// listener's queue, and every connection must bind to one of
    /// `grants` before anything it sends is queued
    /// (docs/apps/studio/studio-agent.md, "Fence 3: the scope").
    /// Dropping it stops accepting and removes the file.
    #[cfg(any(unix, windows))]
    pub fn agent(&self, path: &Path, grants: Arc<Grants>) -> std::io::Result<Listener> {
        open(path, Door::Agent(grants), self.queue.clone())
    }

    #[cfg(not(any(unix, windows)))]
    pub fn agent(&self, path: &Path, _grants: Arc<Grants>) -> std::io::Result<Listener> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            format!("{}: no Unix sockets here", path.display()),
        ))
    }

    /// The listener of the assistant's tools at `path`: its calls join this
    /// listener's queue as [`Actor::Chat`], the owner's API but the
    /// owner's verdicts (docs/apps/studio/assistant.md, "Scope").
    /// Dropping it stops accepting and removes the file.
    #[cfg(any(unix, windows))]
    pub fn chat(&self, path: &Path) -> std::io::Result<Listener> {
        open(path, Door::Chat, self.queue.clone())
    }

    #[cfg(not(any(unix, windows)))]
    pub fn chat(&self, path: &Path) -> std::io::Result<Listener> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            format!("{}: no Unix sockets here", path.display()),
        ))
    }

    /// The Director's listener at `path` beside this one: its calls join
    /// this listener's queue as [`Actor::Director`], which admits
    /// `director.act` and `director.obs` only. Dropping it stops
    /// accepting and removes the file.
    #[cfg(any(unix, windows))]
    pub fn director(&self, path: &Path) -> std::io::Result<Listener> {
        open(path, Door::Director, self.queue.clone())
    }

    #[cfg(not(any(unix, windows)))]
    pub fn director(&self, path: &Path) -> std::io::Result<Listener> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            format!("{}: no Unix sockets here", path.display()),
        ))
    }
}

#[derive(Clone, Debug)]
pub struct IncursionDoor(mpsc::Sender<Incoming>, PathBuf);

impl IncursionDoor {
    /// macOS has a 104-byte sun_path including the terminator. Use the
    /// ordinary socket directory even when the run data path is much longer.
    pub(crate) fn path(&self, run: &str) -> Result<PathBuf, String> {
        let name = format!("i-{}", crate::app::rush_session::short_id(run));
        let path = self.1.with_file_name(&name);
        if cfg!(unix) && path.as_os_str().len() >= 104 {
            let path = std::env::temp_dir().join(name);
            if path.as_os_str().len() >= 104 {
                return Err("Incursion socket path is too long. Start ick with a shorter --socket path.".into());
            }
            return Ok(path);
        }
        Ok(path)
    }

    #[cfg(any(unix, windows))]
    pub(crate) fn listen(&self, path: &Path, run: &str) -> std::io::Result<Listener> {
        open(path, Door::Incursion(run.to_owned()), self.0.clone())
    }

    #[cfg(not(any(unix, windows)))]
    pub(crate) fn listen(&self, _: &Path, _: &str) -> std::io::Result<Listener> {
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "No local sockets"))
    }
}

/// The Director's listener beside the ordinary socket: `studio.sock` gives
/// `studio-director.sock`.
pub fn director_socket(ordinary: &Path) -> std::path::PathBuf {
    beside(ordinary, "director")
}

/// The listener of the assistant's tools: `studio-chat.sock`.
pub fn chat_socket(ordinary: &Path) -> std::path::PathBuf {
    beside(ordinary, "chat")
}

fn beside(ordinary: &Path, what: &str) -> std::path::PathBuf {
    let stem = ordinary.file_stem().and_then(|s| s.to_str()).unwrap_or("studio");
    let name = match ordinary.extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("{stem}-{what}.{ext}"),
        None => format!("{stem}-{what}"),
    };
    ordinary.with_file_name(name)
}

/// Which listener a connection came in on.
#[derive(Clone)]
enum Door {
    /// The ordinary socket: the owner's clients, no binding.
    Ordinary,
    /// The agent listener: bind first, then the scope.
    Agent(Arc<Grants>),
    /// The assistant's tools: no binding; the owner's verdicts refused.
    Chat,
    /// The Director's listener: no binding; only its three methods admitted.
    Director,
    /// One match's Incursion Director. Never inherits an owner's tools.
    Incursion(String),
}

/// Listens at `path` and queues requests on the returned receiver. A
/// socket file left by an editor that's gone is replaced; one something
/// still answers on is an error, as is anything that isn't a socket.
#[cfg(any(unix, windows))]
pub fn listen(path: &Path) -> std::io::Result<(Listener, mpsc::Receiver<Incoming>)> {
    let (tx, rx) = mpsc::channel();
    Ok((open(path, Door::Ordinary, tx)?, rx))
}

#[cfg(any(unix, windows))]
fn open(path: &Path, door: Door, tx: mpsc::Sender<Incoming>) -> std::io::Result<Listener> {
    let invalid = |m: String| std::io::Error::new(std::io::ErrorKind::InvalidInput, m);
    if path.to_str().is_some_and(|s| s.starts_with("tcp:")) {
        return Err(invalid(format!(
            "{}: the studio listens on a local Unix socket only",
            path.display()
        )));
    }
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let listener = agent_proto::local_socket::listen(path)?;
    let queue = tx.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let s = Arc::clone(&stop);
    let acceptor = thread::Builder::new()
        .name("studio-accept".into())
        .spawn(move || {
            for conn in listener.incoming() {
                if s.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(conn) = conn else { continue };
                let tx = tx.clone();
                let door = door.clone();
                let _ = thread::Builder::new()
                    .name("studio-conn".into())
                    .spawn(move || serve(conn, tx, door));
            }
        })?;
    Ok(Listener {
        path: path.to_path_buf(),
        stop,
        acceptor: Some(acceptor),
        queue,
    })
}

#[cfg(not(any(unix, windows)))]
pub fn listen(path: &Path) -> std::io::Result<(Listener, mpsc::Receiver<Incoming>)> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        format!("{}: no Unix sockets here", path.display()),
    ))
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        #[cfg(any(unix, windows))]
        if UnixStream::connect(&self.path).is_ok() && let Some(thread) = self.acceptor.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// One connection: a line in, its answer out, in order.
#[cfg(any(unix, windows))]
fn serve(conn: UnixStream, tx: mpsc::Sender<Incoming>, door: Door) {
    let _connection = mem_watch::agent_activity::connection();
    let _scope = mem_watch::scope("agent.socket");
    let Ok(mut out) = conn.try_clone() else {
        return;
    };
    let mut lines = BufReader::new(conn);
    let mut agent = match &door {
        Door::Ordinary | Door::Chat | Door::Director | Door::Incursion(_) => None,
        Door::Agent(grants) => Some(scope::Conn::new(grants)),
    };
    loop {
        let mut line = String::new();
        match (&mut lines).take(MAX_LINE).read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) if !line.ends_with('\n') && line.len() as u64 >= MAX_LINE => return,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        let parsed = serde_json::from_str::<Request>(&line);
        // The agent listener's gate: before the memory fast path and the
        // queue. A request that closes the connection is answered first.
        let (parsed, actor) = match (parsed, &door, agent.as_mut()) {
            (Ok(request), Door::Agent(grants), Some(conn)) => match scope::gate(grants, conn, request) {
                scope::Gate::Pass(request, actor) => (Ok(request), actor),
                scope::Gate::Answer(r) => {
                    if write(&mut out, &r).is_err() {
                        return;
                    }
                    continue;
                }
                scope::Gate::Close(r) => {
                    if let Some(r) = r {
                        let _ = write(&mut out, &r);
                    }
                    return;
                }
            },
            // Unparsed on the agent listener: the parse error, and an
            // unbound connection closes.
            (Err(e), Door::Agent(_), Some(conn)) => {
                let r = Response::err(Value::Null, RpcError::new(code::PARSE, format!("not a request: {e}")));
                if write(&mut out, &r).is_err() || conn.bound.is_none() {
                    return;
                }
                continue;
            }
            (parsed, Door::Chat, _) => (parsed, Actor::Chat),
            (parsed, Door::Director, _) => (parsed, Actor::Director),
            (parsed, Door::Incursion(run), _) => (parsed, Actor::Incursion(run.clone())),
            (parsed, _, _) => (parsed, Actor::Owner),
        };
        let reply = match parsed {
            Err(e) => Some(Response::err(
                Value::Null,
                RpcError::new(code::PARSE, format!("not a request: {e}")),
            )),
            Ok(request) => {
                mem_watch::agent_activity::served();
                if matches!(actor, Actor::Owner | Actor::Chat) && agent_proto::memory_serve::supports(&request.method) {
                    let result = agent_proto::memory_serve::call(&request.method, request.params);
                    request.id.map(|id| match result {
                        Ok(v) => Response::ok(id, v),
                        Err(e) => Response::err(id, e),
                    })
                } else {
                    let (rtx, rrx) = mpsc::channel();
                    let here = Arc::new(());
                    let _pending = PENDING_REQUESTS.track(1);
                    let told = request.id.clone().filter(|_| request.progress);
                    if tx
                        .send(Incoming {
                            request,
                            reply: rtx,
                            client: Arc::downgrade(&here),
                            actor,
                        })
                        .is_err()
                    {
                        return;
                    }
                    wake();
                    loop {
                        match rrx.recv_timeout(TELL) {
                            Ok(r) => break r,
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                        }
                        // A step says that it is under way, not that Studio
                        // hangs, so the client goes on waiting for it.
                        if let (Some(id), Some((what, since))) = (&told, super::doing::now())
                            && send(&mut out, &Progress::new(id.clone(), what, since.as_secs())).is_err()
                        {
                            return;
                        }
                    }
                }
            }
        };
        if let Some(r) = reply
            && write(&mut out, &r).is_err()
        {
            return;
        }
    }
}

/// Tells a client what its call waits for.
#[cfg(any(unix, windows))]
fn send(out: &mut UnixStream, progress: &Progress) -> std::io::Result<()> {
    out.write_all(format!("{}\n", progress.line()).as_bytes())
}

/// Writes one answer line.
#[cfg(any(unix, windows))]
fn write(out: &mut UnixStream, r: &Response) -> std::io::Result<()> {
    let _scope = mem_watch::scope("agent.reply");
    let mut text = serde_json::to_string(r).map_err(std::io::Error::other)?;
    text.push('\n');
    let _reply_buffer = REPLY_BYTES.track(text.capacity() as u64);
    out.write_all(text.as_bytes())
}

#[cfg(all(test, unix))]
mod progress_tests {
    use std::sync::mpsc::channel;

    use super::*;
    use crate::api::doing::doing;

    /// A client that asks is told what its call waits for, and one that
    /// doesn't gets its answer alone. A step inside another ends into it.
    #[test]
    fn a_client_is_told_what_its_slow_call_is_doing() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("s.sock");
        let (_listener, rx) = listen(&sock).unwrap();
        let (tx, told) = channel();
        let client = thread::spawn(move || {
            let mut c = studio_proto::cli::connect(&sock).unwrap();
            let plain = c.call("one", Value::Null).unwrap();
            c.on_progress(move |p| {
                let _ = tx.send(p.clone());
            });
            [plain, c.call("two", Value::Null).unwrap()]
        });
        let answer = |inc: Incoming, text: &str| {
            let id = inc.request.id.clone().unwrap();
            inc.answer(Some(Response::ok(id, Value::from(text))));
        };

        let one = rx.recv().unwrap();
        let step = doing("reading a test's model");
        thread::sleep(TELL * 4);
        answer(one, "a");

        let two = rx.recv().unwrap();
        // Other tests' calls have steps of their own between these.
        let hears = |what: &str| {
            let mut told = std::iter::from_fn(|| told.recv_timeout(std::time::Duration::from_secs(30)).ok());
            let p = told.by_ref().take(1000).find(|p| p.doing == what).unwrap_or_else(|| panic!("nobody said {what}"));
            assert_eq!(Some(p.id), two.request.id);
        };
        hears("reading a test's model");
        let inner = doing("making its pipelines");
        hears("making its pipelines");
        drop(inner);
        hears("reading a test's model");
        drop(step);
        answer(two, "b");
        assert_eq!(client.join().unwrap(), [Value::from("a"), Value::from("b")]);
    }
}

#[cfg(all(test, unix))]
mod incursion_tests {
    use super::*;

    #[test]
    fn match_socket_respects_macos_byte_limit_and_uses_a_new_name_each_run() {
        let (queue, _rx) = mpsc::channel();
        let door = IncursionDoor(queue.clone(), PathBuf::from("studio.sock"));
        let a = door.path("12345678-abcd").unwrap();
        assert_ne!(a, door.path("12345679-abcd").unwrap());
        let long = IncursionDoor(queue, PathBuf::from("é".repeat(65)).join("studio.sock"));
        match long.path("12345678-abcd") {
            Ok(path) => assert!(path.as_os_str().len() < 104),
            Err(_) => assert!(std::env::temp_dir().join("i-12345678").as_os_str().len() >= 104),
        }
    }
}
