//! Step (the Session menu, `game.control {action: "step", ticks}`): run a
//! set number of game ticks and stop again
//! (docs/extensions/agent/agent-api-session.md, "Stepping a game at rest").
//!
//! Two games, two ways:
//!
//! ```text
//!  own game, simulation unmounted (Edit at rest, or paused in place)
//!    └─ cinematic.step {ticks} ── the gate runs N ticks as a burst, then holds
//!       poll cinematic.seek {} until left = 0 ── "stepped N ticks"
//!       sim.mount stays false; the editor camera stays live
//!  any game paused with session.pause
//!    └─ session.step {ticks}  (the claim's own step)
//! ```
//!
//! `session.step` cannot step an unmounted simulation: it counts the ticks
//! the game runs, and `game_core::sim_mount` answers every unmounted frame
//! with none (one for queued agent calls, which runs no simulation), so it
//! would wait out its timeout. The gate's own burst (`cinematic.step`, the
//! cinematics scrub's `Gate::run`) is the one way to tick a held game.
//!
//! A step is only ever sent to the game Studio started (`own_game`): a
//! paired game someone else runs is never stepped this way. A step still
//! running is dropped (`cinematic.pause {on: true}`, which empties the
//! burst and keeps the simulation held) when the game resumes, is stopped,
//! goes away or changes map, so a burst left over never runs on the next
//! map or after the next hold.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::Play;
use super::link::Purpose;
use crate::App;

/// Runs a held game's ticks (the cinematics scrub, `agent::cinematic`).
pub const REST_STEP: &str = "cinematic.step";
/// Reads where a burst stands with `{}` (no `tick`: nothing is sought).
pub const REST_READ: &str = "cinematic.seek";
/// `{on: true}` drops a burst left and keeps the simulation held.
pub const REST_HOLD: &str = "cinematic.pause";

/// The most ticks one step runs (`agent_proto::cinematic::MAX_STEP`,
/// the API's `game.control` bound).
pub const MAX_STEP: u64 = 600;

/// The control names the answers come back under.
pub(super) const SENT: &str = "rest step";
pub(super) const READ: &str = "rest step read";
pub(super) const DROP: &str = "rest step drop";

/// How often a running step is read.
const READ_EVERY: Duration = Duration::from_millis(100);

/// Which way a step goes, or why it cannot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// The own game's unmounted simulation: `cinematic.step`.
    Rest,
    /// A game paused by `session.pause`: `session.step`.
    Session,
    Refused(&'static str),
}

impl Route {
    pub fn refusal(self) -> Option<&'static str> {
        match self {
            Route::Refused(why) => Some(why),
            _ => None,
        }
    }
}

/// What the route is chosen from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub paired: bool,
    /// The game Studio started is the paired one.
    pub own: bool,
    /// It offers `sim.mount`.
    pub mounts: bool,
    /// It offers `cinematic.step` and `cinematic.seek`.
    pub rest_step: bool,
    /// Studio holds its simulation unmounted: Edit at rest
    /// (`pairing.held`) or paused in place (`sim_paused`).
    pub unmounted: bool,
    /// An unmount is on its way (the Spartan is being read first).
    pub unmounting: bool,
    /// Paused by `session.pause`.
    pub session_paused: bool,
    /// Why `session.step` cannot be sent (`Play::controls`).
    pub session_step: Option<&'static str>,
    /// A step is still running.
    pub busy: bool,
}

/// The route for `ticks` given `f`.
pub fn route(f: Facts, ticks: u64) -> Route {
    if !(1..=MAX_STEP).contains(&ticks) {
        return Route::Refused("ticks must be between 1 and 600");
    }
    if !f.paired {
        return Route::Refused("pair with a game first");
    }
    if f.busy {
        return Route::Refused("a step is still running");
    }
    if f.own && f.mounts && f.unmounting {
        return Route::Refused("the game is still pausing");
    }
    if f.own && f.mounts && f.unmounted {
        return if f.rest_step {
            Route::Rest
        } else {
            Route::Refused("this game build cannot step a simulation at rest (no cinematic.step)")
        };
    }
    if f.session_paused {
        return match f.session_step {
            None => Route::Session,
            Some(why) => Route::Refused(why),
        };
    }
    Route::Refused("pause the game before stepping")
}

/// A step sent to the game at rest and not yet seen to end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub ticks: u32,
    /// The game and its map when it was sent.
    pub game: Option<String>,
    pub map: Option<String>,
    pub sent: Instant,
    /// The ticks the game last said were left.
    pub left: Option<u32>,
    /// A read is out.
    pub reading: bool,
    pub last_read: Option<Instant>,
}

/// How long a step of `ticks` may take: the gate runs 60 a frame, so a
/// burst is a few frames; a slow load or a stuck frame loop gets 5 s plus
/// 0.2 s a tick (as `host.step`).
pub fn deadline(ticks: u32) -> Duration {
    Duration::from_secs(5) + Duration::from_millis(200) * ticks
}

/// What the game said about the burst (`agent_proto::cinematic::Scrub`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Said {
    pub left: u32,
    pub held: bool,
}

pub fn said(v: &Value) -> Result<Said, String> {
    let left = v.get("left").and_then(Value::as_u64).ok_or("the game's answer has no left")?;
    let held = v.get("held").and_then(Value::as_bool).unwrap_or(true);
    Ok(Said { left: u32::try_from(left).unwrap_or(u32::MAX), held })
}

/// The last step at rest, for `game.status`'s `step`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RestStep {
    pub pending: Option<Pending>,
    /// Ticks the last finished step ran.
    pub last: Option<u32>,
    /// Why the last step did not finish.
    pub failed: Option<String>,
}

/// What a pump should do for `p` at `now`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pump {
    Wait,
    Read,
    /// The game or its map changed under the step.
    Moved,
    TimedOut,
}

pub fn pump(p: &Pending, game: Option<&str>, map: Option<&str>, now: Instant) -> Pump {
    if p.game.as_deref() != game || (p.map.is_some() && p.map.as_deref() != map) {
        return Pump::Moved;
    }
    if now.duration_since(p.sent) > deadline(p.ticks) {
        return Pump::TimedOut;
    }
    if p.reading || p.last_read.is_some_and(|t| now.duration_since(t) < READ_EVERY) {
        return Pump::Wait;
    }
    Pump::Read
}

impl RestStep {
    /// A step answered or read: `Some(ticks)` once it ran them all.
    pub fn heard(&mut self, s: Said, now: Instant) -> Option<u32> {
        let p = self.pending.as_mut()?;
        p.reading = false;
        p.last_read = Some(now);
        p.left = Some(s.left);
        if s.left > 0 {
            return None;
        }
        let ran = p.ticks;
        self.pending = None;
        self.last = Some(ran);
        self.failed = None;
        Some(ran)
    }

    /// The step ends unfinished.
    pub fn fail(&mut self, why: impl Into<String>) -> Option<Pending> {
        self.failed = Some(why.into());
        self.pending.take()
    }

    pub fn status(&self) -> Value {
        json!({
            "running": self.pending.is_some(),
            "ticks": self.pending.as_ref().map(|p| p.ticks),
            "left": self.pending.as_ref().and_then(|p| p.left),
            "last": self.last,
            "failed": self.failed,
        })
    }
}

impl Play {
    fn step_facts(&self, app: &App) -> Facts {
        Facts {
            paired: self.is_paired(),
            own: self.own_game(),
            mounts: self.has_method(super::SIM_MOUNT),
            rest_step: self.has_method(REST_STEP) && self.has_method(REST_READ) && self.has_method(REST_HOLD),
            unmounted: app.pairing.held || self.sim_paused,
            unmounting: self.figure_wait.is_some(),
            session_paused: self.paused,
            session_step: self.controls().step,
            busy: self.rest_step.pending.is_some(),
        }
    }

    /// Which way a step of `ticks` would go now (`LinkView::step`).
    pub(crate) fn step_route(&self, app: &App, ticks: u64) -> Route {
        route(self.step_facts(app), ticks)
    }

    fn step_game(&self) -> Option<String> {
        self.endpoint().map(ToString::to_string)
    }

    /// Step `ticks` (the Session menu, `game.control`).
    pub(super) fn step_request(&mut self, app: &mut App, ticks: u64) {
        match self.step_route(app, ticks) {
            Route::Rest => {
                let n = ticks as u32;
                self.rest_step.failed = None;
                self.rest_step.pending = Some(Pending {
                    ticks: n,
                    game: self.step_game(),
                    map: self.map().map(str::to_owned),
                    sent: Instant::now(),
                    left: None,
                    reading: true,
                    last_read: None,
                });
                self.call(REST_STEP, json!({"ticks": n}), Purpose::Control(SENT));
            }
            Route::Session => self.step(ticks),
            Route::Refused(why) => {
                self.feedback.problem(app, format!("step: {why}"));
            }
        }
    }

    /// Once an update: read a running step until it ends, drop it when
    /// the game or its map changed, give up past its deadline.
    pub(super) fn pump_step(&mut self, app: &mut App, now: Instant) {
        let Some(p) = &self.rest_step.pending else { return };
        let game = self.step_game();
        match pump(p, game.as_deref(), self.map(), now) {
            Pump::Wait => {}
            Pump::Read => {
                if let Some(p) = &mut self.rest_step.pending {
                    p.reading = true;
                }
                self.call(REST_READ, json!({}), Purpose::Control(READ));
            }
            Pump::Moved => {
                // The burst belongs to the game it was sent to; a new game
                // has none, the same game on a new map must not run it.
                let same_game = p.game == game;
                self.rest_step.fail("the game changed map before the step ended");
                if same_game && self.is_paired() {
                    self.call(REST_HOLD, json!({"on": true}), Purpose::Control(DROP));
                }
            }
            Pump::TimedOut => {
                let ticks = p.ticks;
                self.rest_step.fail(format!("{ticks} ticks did not run in time"));
                if self.is_paired() {
                    self.call(REST_HOLD, json!({"on": true}), Purpose::Control(DROP));
                }
                self.feedback.problem(app, format!("step: {ticks} ticks did not run in time"));
            }
        }
    }

    /// Resume, Play or Stop: a step still running is dropped, so no burst
    /// is left over. `mounting` (Resume, Play) releases the gate, which
    /// mounts the simulation as the `sim.mount` sent with it does, in
    /// whatever order the two land; Stop holds it.
    pub(super) fn end_step(&mut self, why: &str, mounting: bool) {
        if self.rest_step.pending.is_none() {
            return;
        }
        self.rest_step.fail(why);
        if self.is_paired() && self.has_method(REST_HOLD) {
            self.call(REST_HOLD, json!({"on": !mounting}), Purpose::Control(DROP));
        }
    }

    /// The game went: its step went with it.
    pub(super) fn forget_step(&mut self) {
        if self.rest_step.pending.is_some() {
            self.rest_step.fail("the game ended before the step did");
        }
    }

    /// The game's answer to a step at rest or a read of it.
    pub(super) fn step_answer(&mut self, app: &mut App, what: &str, result: Result<Value, agent_proto::RpcError>) {
        if what == DROP {
            if let Err(e) = result {
                app.error(format!("step: could not drop the step: {e}"));
            }
            return;
        }
        if self.rest_step.pending.is_none() {
            return;
        }
        match result.map_err(|e| e.to_string()).and_then(|v| said(&v)) {
            Ok(s) => {
                if let Some(ran) = self.rest_step.heard(s, Instant::now()) {
                    app.info(format!("game: stepped {ran} tick{}", if ran == 1 { "" } else { "s" }));
                }
            }
            Err(why) => {
                self.rest_step.fail(why.clone());
                self.feedback.problem(app, format!("step: {why}"));
            }
        }
    }
}

#[cfg(test)]
#[path = "step_tests.rs"]
mod tests;
