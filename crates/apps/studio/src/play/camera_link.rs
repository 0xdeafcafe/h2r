//! The editor camera's own connection to the game
//! (docs/apps/studio/game-view.md, "Live camera and latency").
//!
//! `render.view.live` is a connection read: the game answers it on the
//! connection when it arrives, never at a game boundary. On the pairing's
//! link it waited its turn behind every other call (a status poll while the
//! game loads, a `render.view` waiting for a drawn frame, an edit batch),
//! so the camera froze and then jumped. Here it has a connection and a
//! thread of its own, fed through a latest-wins slot ([`Latest`]): the
//! newest pose goes as soon as the last one is answered, and poses the
//! game had no time for are replaced, never queued.
//!
//! The placement (`render.view`) stays on the pairing's link, ordered with
//! the calls around it: [`LiveCamera::placed`] holds the moves on the link
//! until the game has answered it, so a move never reaches the game before
//! the view it moves.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use agent_proto::{CallError, Client, Endpoint};
use agent_proto_render::method;
use serde_json::Value;

use super::latest::{Latest, Taken};

/// How long connecting may take.
const CONNECT: Duration = Duration::from_secs(2);
/// How long one move may wait for its answer before the next is sent.
const CALL: Duration = Duration::from_secs(2);
/// How long after the connection broke it is opened again.
pub const RETRY: Duration = Duration::from_secs(1);

/// What `game.status`' `live.camera` reports.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// Moves answered.
    pub sent: u64,
    /// Moves replaced by a newer one before they were sent.
    pub superseded: u64,
    /// Moves the game refused (no placed view: it is placed again).
    pub refused: u64,
    /// Moves with no answer within [`CALL`].
    pub timeouts: u64,
    /// The newest move's round trip, in milliseconds.
    pub rtt_ms: Option<f64>,
    /// The slowest round trip since the connection opened.
    pub rtt_max_ms: f64,
    /// Why the connection ended, once it has.
    pub failed: Option<String>,
}

#[derive(Debug, Default)]
struct Shared {
    stats: Stats,
    /// A refusal not yet read by [`CameraLink::take_refusal`].
    refusal: Option<String>,
    done: bool,
}

/// The UI's end of the camera connection. Dropping it ends the thread.
#[derive(Debug)]
pub struct CameraLink {
    endpoint: Endpoint,
    slot: Arc<Latest<Value>>,
    shared: Arc<Mutex<Shared>>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

impl CameraLink {
    pub fn open(endpoint: Endpoint) -> CameraLink {
        let slot = Arc::new(Latest::default());
        let shared = Arc::new(Mutex::new(Shared::default()));
        let started = thread::Builder::new().name("h2-editor-camera".into()).spawn({
            let (endpoint, slot, shared) = (endpoint.clone(), Arc::clone(&slot), Arc::clone(&shared));
            move || {
                let why = run(&endpoint, &slot, &shared);
                let mut s = lock(&shared);
                s.stats.failed = Some(why);
                s.done = true;
            }
        });
        if let Err(e) = started {
            let mut s = lock(&shared);
            s.stats.failed = Some(e.to_string());
            s.done = true;
        }
        CameraLink { endpoint, slot, shared }
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Sends `params` (a `render.view.live` pose) once the move before it
    /// is answered, unless a newer one comes first.
    pub fn send(&self, params: Value) {
        self.slot.put(params);
    }

    /// The game refused a move since the last call: its view is not placed.
    pub fn take_refusal(&self) -> Option<String> {
        lock(&self.shared).refusal.take()
    }

    /// The connection ended: open another.
    pub fn dead(&self) -> bool {
        lock(&self.shared).done
    }

    pub fn stats(&self) -> Stats {
        let mut stats = lock(&self.shared).stats.clone();
        stats.superseded = self.slot.counts().1;
        stats
    }
}

impl Drop for CameraLink {
    fn drop(&mut self) {
        self.slot.close();
    }
}

/// The thread: connect, then send the newest pose whenever one waits.
fn run(endpoint: &Endpoint, slot: &Latest<Value>, shared: &Mutex<Shared>) -> String {
    let mut client = match Client::connect_with_timeout(endpoint, Some(CONNECT)) {
        Ok(c) => c,
        Err(e) => return format!("connecting to {endpoint}: {e}"),
    };
    if let Err(e) = client.set_timeout(Some(CALL)) {
        return e.to_string();
    }
    loop {
        let params = match slot.take(Duration::from_millis(500)) {
            Taken::Value(params) => params,
            Taken::Empty => continue,
            Taken::Closed => return "closed".into(),
        };
        let t0 = Instant::now();
        match client.call(method::RENDER_VIEW_LIVE, params) {
            Ok(_) => {
                let ms = t0.elapsed().as_secs_f64() * 1000.0;
                let mut s = lock(shared);
                s.stats.sent += 1;
                s.stats.rtt_ms = Some(ms);
                s.stats.rtt_max_ms = s.stats.rtt_max_ms.max(ms);
            }
            Err(CallError::Rpc(e)) => {
                let mut s = lock(shared);
                s.stats.refused += 1;
                s.refusal = Some(e.message);
            }
            // A busy game answers late: the late reply is skipped by the
            // next call, and the next move is the newest.
            Err(e) if e.is_timeout() => lock(shared).stats.timeouts += 1,
            Err(e) => return format!("the camera's connection: {e}"),
        }
    }
}

/// The camera's connection as the pairing holds it: open while an own
/// game shows the editor camera, opened again [`RETRY`] after it broke.
#[derive(Debug, Default)]
pub struct LiveCamera {
    link: Option<CameraLink>,
    retry_at: Option<Instant>,
    /// The game answered the last `render.view`: moves may go on the
    /// camera's connection. Set from the link's answer, cleared when a
    /// placement or a reset is sent.
    pub placed: AtomicBool,
    /// World frames drawn with the camera predicted over a late game frame
    /// (`play::predict`, `ui::game_view`).
    pub predicted: AtomicU64,
}

impl LiveCamera {
    /// Keeps a connection to `endpoint` open (`None`: there is no game to
    /// move the camera of, and the connection is closed).
    pub fn keep(&mut self, endpoint: Option<&Endpoint>, now: Instant) {
        let Some(endpoint) = endpoint.filter(|e| !matches!(e, Endpoint::Lab { .. })) else {
            self.link = None;
            self.retry_at = None;
            self.placed.store(false, Ordering::Relaxed);
            return;
        };
        if self.link.as_ref().is_some_and(|l| l.endpoint() != endpoint) {
            self.link = None;
            self.placed.store(false, Ordering::Relaxed);
        }
        if self.link.as_ref().is_some_and(CameraLink::dead) {
            self.link = None;
            self.retry_at = Some(now + RETRY);
        }
        if self.link.is_none() && self.retry_at.is_none_or(|t| now >= t) {
            self.link = Some(CameraLink::open(endpoint.clone()));
            self.retry_at = None;
        }
    }

    /// Sends a move on the camera's connection. False when it has to go on
    /// the pairing's link: no connection, or the view is not placed yet.
    pub fn send(&self, params: &Value) -> bool {
        match self.link.as_ref().filter(|l| self.placed.load(Ordering::Relaxed) && !l.dead()) {
            Some(link) => {
                link.send(params.clone());
                true
            }
            None => false,
        }
    }

    /// A refusal from the game since the last call.
    pub fn take_refusal(&self) -> Option<String> {
        self.link.as_ref().and_then(CameraLink::take_refusal)
    }

    /// `game.status`' `live.camera`.
    pub fn json(&self) -> Value {
        let predicted = self.predicted.load(Ordering::Relaxed);
        let Some(link) = &self.link else {
            return serde_json::json!({"connection": "link", "predicted_draws": predicted});
        };
        let s = link.stats();
        serde_json::json!({
            "connection": if link.dead() { "reopening" } else if self.placed.load(Ordering::Relaxed) { "own" } else { "placing" },
            "sent": s.sent,
            "superseded": s.superseded,
            "refused": s.refused,
            "timeouts": s.timeouts,
            "rtt_ms": s.rtt_ms,
            "rtt_max_ms": s.rtt_max_ms,
            "failed": s.failed,
            "predicted_draws": predicted,
        })
    }
}

#[cfg(all(test, unix))]
mod tests;
