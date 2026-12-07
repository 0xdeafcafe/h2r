//! Held methods ([`Agent::add_held_method`]): a call whose answer waits
//! for a window to pass, longer than a deferred answer may wait
//! ([`DEFER_TICKS_MAX`]). `profile.gpu` is one (game-render's
//! `render_gpu_profile`): it arms the renderer's timestamp queries, takes
//! what they read back at each boundary, and answers when its ticks or
//! milliseconds have passed (docs/extensions/agent/agent-api.md,
//! "Registering methods").
//!
//! One call of a held method runs at a time; a second is refused until it
//! answers. The executor settles it at every tick boundary (a paused game
//! too) and between slices, cancels it when its connection closes, and
//! answers it `SHUTDOWN` when the game exits.

use std::path::Path;

use super::*;

/// What a held method's calls get besides their params.
pub struct HeldCtx<'a> {
    /// Game ticks the agent has seen ([`At::ticks`]).
    pub ticks: u64,
    /// The stamp of this boundary.
    pub at: At,
    /// The agent's output directory (`H2_AGENT_OUT`); captures go under
    /// `captures/`.
    pub dir: &'a Path,
}

/// A method answered when its window has passed. It runs on the game's
/// thread with the agent's state locked, as a host method does: quick, and
/// never calling the [`Agent`].
pub trait HeldMethod: Send {
    /// Checks `params` and starts. An error answers the call at once.
    fn start(&mut self, params: Value, ctx: &HeldCtx<'_>) -> Result<(), RpcError>;
    /// Runs at each boundary while a call is running; `Some` is its answer.
    fn settle(&mut self, ctx: &HeldCtx<'_>) -> Option<Result<Value, RpcError>>;
    /// Stops the running call unanswered: its connection closed, or the
    /// game is exiting.
    fn cancel(&mut self);
}

/// A registered held method and the call it is running.
pub(super) struct Held {
    access: Access,
    method: Box<dyn HeldMethod>,
    running: Option<(ConnId, Value)>,
}

impl Agent {
    /// Answers `name` with `method`, whose answer comes when its window has
    /// passed ([`HeldMethod`]); `session.methods` lists it. Replaces an
    /// earlier one of that name. Core methods can't be replaced.
    pub fn add_held_method(&self, name: &str, access: Access, method: Box<dyn HeldMethod>) {
        assert!(
            !agent_proto::method::ALL.contains(&name),
            "{name} is a core method of the agent API"
        );
        self.lock().held.insert(name.to_owned(), Held { access, method, running: None });
    }
}

impl State {
    pub(super) fn start_held(
        &mut self,
        conn: ConnId,
        id: Option<Value>,
        m: &str,
        p: Value,
    ) -> Option<Result<Value, RpcError>> {
        let (ticks, at, dir) = (self.ticks, self.at(), self.dir());
        let controller = self.controller;
        let h = self.held.get_mut(m)?;
        if let Err(e) = h.access.check(controller, conn) {
            return Some(Err(e));
        }
        if h.running.is_some() {
            return Some(Err(RpcError::new(
                code::UNAVAILABLE,
                format!("a {m} is already running; one at a time"),
            )));
        }
        let id = id?;
        let ctx = HeldCtx { ticks, at, dir: &dir };
        match h.method.start(p, &ctx) {
            Ok(()) => {
                h.running = Some((conn, id));
                None
            }
            Err(e) => Some(Err(e)),
        }
    }

    /// Settles every running held call, answering the ones that are done.
    pub(super) fn settle_held(&mut self) {
        if self.held.values().all(|h| h.running.is_none()) {
            return;
        }
        let (ticks, at, dir) = (self.ticks, self.at(), self.dir());
        let ctx = HeldCtx { ticks, at, dir: &dir };
        let mut answers = Vec::new();
        for h in self.held.values_mut().filter(|h| h.running.is_some()) {
            if let Some(r) = h.method.settle(&ctx) {
                let (conn, id) = h.running.take().expect("filtered on running");
                answers.push((conn, id, r));
            }
        }
        for (conn, id, r) in answers {
            let r = match r {
                Ok(v) => Response::ok(id, v),
                Err(e) => Response::err(id, e),
            };
            self.send(conn, r);
        }
    }

    /// Cancels the held calls whose connection has gone.
    pub(super) fn prune_held(&mut self) {
        let conns = &self.conns;
        for h in self.held.values_mut() {
            if h.running.as_ref().is_some_and(|(c, _)| !conns.contains_key(c)) {
                h.method.cancel();
                h.running = None;
            }
        }
    }

    /// The game is exiting: every running held call is cancelled and
    /// answered `SHUTDOWN`.
    pub(super) fn cancel_held_all(&mut self) {
        let mut stopped = Vec::new();
        for h in self.held.values_mut() {
            if let Some((conn, id)) = h.running.take() {
                h.method.cancel();
                stopped.push((conn, id));
            }
        }
        for (conn, id) in stopped {
            self.send(conn, Response::err(id, RpcError::new(code::SHUTDOWN, "the game is exiting")));
        }
    }
}
