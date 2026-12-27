//! A run: the worker thread that watches the paired game once a second,
//! applies the plan's local policy, pushes to a [`Brain`] when a trigger
//! fires, judges every act through the gate and traces it; and the app's
//! [`Handle`] over it.
//!
//! The API thread only locks the shared state and sends a [`Cmd`]. One
//! worker owns the game connection, the observation builder, the gate and
//! the trace file; one brain thread takes the worker's [`Push`]es, so a slow
//! brain never holds a second of the watch. The firefight director is never
//! held: the loop sends commands and nothing else.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agent_proto::Endpoint;
use agent_proto::firefight::{Kit, Role, State as FfState, method as ff};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::actions::{Action, Reply, Source};
use super::brain::text::{Mine, event_text, first_message, plan_text, push_text};
use super::brain::{Brain, BrainError, BrainEvent, Push, PushKind, Word};
use super::gate::apply::confirm;
use super::gate::slots::SLOTS;
use super::gate::{Applied, Catalogue as GateCatalogue, Gate, GateTuning, Verdict, VerdictKind};
use super::obs::{
    Builder, Catalogue as KitCatalogue, ClientLink, GameLink, Inputs, LastAction, Obs, PaceTuning,
};
use super::places;
use super::plan::{self, Plan};
use super::policy::{Policy, Triggers};
use super::terrain::{self, Fail};
use crate::app::rush_run::{Probe, Runner};

use super::trace::{
    ApplyRow, DecisionRow, FallbackRow, GateRow, PlanRow, PlaceRow, PushRow, Row, RunRow, SessionRow, TurnRow,
    WindowRow, Windows, WordItem, WordsRow, Writer, run_id, score_of,
};

#[cfg(test)]
mod tests;

/// Seconds a turn may last before the loop writes a fallback.
const TURN_TIMEOUT_S: u32 = 30;
/// Seconds the session's opening turn (its first message) may last before
/// the loop pushes anyway.
const OPENING_TIMEOUT_S: u32 = 60;
/// The most a turn's last words keep in its `TurnRow`.
const TURN_REPLY_BYTES: usize = 300;
/// The most characters of one entry's text a `WordsRow` keeps.
const WORDS_TEXT_CHARS: usize = 4000;
/// The most of an empty turn's reply a `Wait` decision keeps.
const WAIT_REASON_BYTES: usize = 160;
/// Seconds a finished account check stays good.
const ACCOUNT_KEEP_S: u64 = 60;
/// How long a stop waits for the brain's thread (`rush session stop`)
/// before it leaves the thread to finish by itself.
const BRAIN_STOP_WAIT: Duration = Duration::from_secs(5);
/// The ceilings of a squad's `count` and `weapon_tier` the gate checks
/// (the kit carries neither).
const MAX_COUNT: u8 = 8;
const MAX_TIER: u8 = 3;
/// Decisions kept for `director.decisions`, and pace points kept.
const KEEP_DECISIONS: usize = 500;
const KEEP_PACE: usize = 600;
/// Samples that fail one after another before the run ends.
const MAX_ERRORS: u32 = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Idle,
    Watching,
    Running,
    Stopping,
}

/// Who decides in a run: nobody (watch), the plan's rules, or the rules and
/// a [`Brain`]: the owner's Rush session, or a scripted one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Off,
    Policy,
    Rush,
    Scripted,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        Some(match s {
            "off" => Mode::Off,
            "policy" => Mode::Policy,
            "rush" => Mode::Rush,
            "scripted" => Mode::Scripted,
            _ => return None,
        })
    }

    /// The trace's source, one to one with the mode.
    pub fn source(self) -> Source {
        match self {
            Mode::Off => Source::Off,
            Mode::Policy => Source::Policy,
            Mode::Rush => Source::Rush,
            Mode::Scripted => Source::Scripted,
        }
    }
}

/// What `director.status` reports of the run itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Mode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
}

/// What `director.start` asks for.
#[derive(Clone, Debug)]
pub struct StartOpts {
    pub mode: Mode,
    pub plan: Option<String>,
    /// Pushes a run may make (1..=400).
    pub max_turns: u16,
    pub cadence_s: u16,
    pub dry_run: bool,
    /// `director.start`'s `agent`, `model` and `effort`, kept in the run row.
    pub agent: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Wall time between two samples (a second).
    pub period: Duration,
}

impl Default for StartOpts {
    fn default() -> Self {
        StartOpts {
            mode: Mode::Off,
            plan: None,
            max_turns: 150,
            cadence_s: 15,
            dry_run: false,
            agent: None,
            model: None,
            effort: None,
            period: Duration::from_secs(1),
        }
    }
}

/// What the API asks of a run.
pub enum Cmd {
    Stop {
        reply: Sender<Value>,
    },
    Act {
        /// The run the caller means; required from the Director's session.
        run: Option<String>,
        actions: Vec<Action>,
        why: Option<String>,
        /// `Rush` from the Director's socket, `Manual` from the owner's.
        source: Source,
        reply: Sender<Result<Value, String>>,
    },
    /// `director.terrain` with `apply` from the Director's socket: judged by
    /// the gate's clear and cell checks, then built and sent on the run's link.
    Terrain {
        spec: terrain::Spec,
        prefix: String,
        reply: Sender<Result<Value, Fail>>,
    },
}

/// What a run has used and how it went (`director.status`, `meter`).
#[derive(Clone, Debug, Default)]
pub struct Meter {
    /// Messages sent to the session, the events into a turn included.
    pub pushes: u32,
    /// Of those, the events sent into a turn under way.
    pub mid_turn: u32,
    /// Cadence, idle and pace triggers that fired in a turn under way.
    pub skipped: u32,
    pub turns: u32,
    /// `director.act` calls of the session.
    pub acts: u32,
    /// Verdicts of each kind, whoever acted.
    pub ok: u32,
    pub clipped: u32,
    pub stale: u32,
    pub refused: u32,
    /// Turns that ended with no call.
    pub waits: u32,
    pub interrupts: u32,
    pub fallbacks: u32,
    pub max_turns: u16,
    /// The `cadence_s` the run was started with.
    pub cadence_base: u16,
    /// The gate's stale window in milliseconds.
    pub stale_ms: u32,
    /// Length of each turn that ended.
    pub turn_ms: Vec<u32>,
    /// Push to the turn's first call, for each turn that had one.
    pub act_ms: Vec<u32>,
}

fn percentile(values: &[u32], p: usize) -> u32 {
    let mut v = values.to_vec();
    v.sort_unstable();
    match v.len() {
        0 => 0,
        n => v[(n - 1) * p / 100],
    }
}

impl Meter {
    /// Pushes left of `max_turns`.
    pub fn turns_left(&self) -> u16 {
        u32::from(self.max_turns)
            .saturating_sub(self.pushes)
            .min(u32::from(u16::MAX)) as u16
    }

    /// Seconds between two cadence pushes: `cadence_s`, stretched to one and
    /// a half times the turn's median length.
    pub fn cadence_in_use(&self) -> u16 {
        let stretched = (percentile(&self.turn_ms, 50) as f64 * 1.5 / 1000.0).ceil();
        self.cadence_base
            .max(stretched.min(f64::from(u16::MAX)) as u16)
    }

    /// Push to first call is over half the stale window, so a call is often
    /// judged for a fight that has moved on.
    pub fn slow(&self) -> bool {
        !self.act_ms.is_empty() && percentile(&self.act_ms, 50) > self.stale_ms / 2
    }

    pub fn to_json(&self) -> Value {
        json!({
            "pushes": self.pushes, "mid_turn": self.mid_turn, "skipped": self.skipped,
            "turns": self.turns, "acts": self.acts, "ok": self.ok, "clipped": self.clipped,
            "refused": self.refused, "stale": self.stale, "waits": self.waits,
            "interrupts": self.interrupts, "fallbacks": self.fallbacks,
            "act_ms_p50": percentile(&self.act_ms, 50), "act_ms_p95": percentile(&self.act_ms, 95),
            "turn_ms_p50": percentile(&self.turn_ms, 50), "turn_ms_p95": percentile(&self.turn_ms, 95),
            "cadence_s": self.cadence_in_use(), "slow": self.slow(),
            "turns_left": self.turns_left(),
        })
    }
}

/// One decision as `director.decisions` lists it.
#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    pub decision: DecisionRow,
    pub gate: Vec<Verdict>,
    pub applies: Vec<Applied>,
    pub outcomes: Vec<WindowRow>,
    /// Judged only: the run is a dry one.
    pub dry: bool,
}

#[derive(Debug, Default)]
struct Shared {
    snapshot: Snapshot,
    obs: Option<Obs>,
    /// `[t, now, target]`.
    pace: VecDeque<[f32; 3]>,
    entries: VecDeque<Entry>,
    meter: Meter,
    trace: Option<String>,
    last_run: Option<String>,
    /// Why the last run ended by itself.
    error: Option<String>,
    /// The agent, model and session of a run with a brain.
    agent: Option<String>,
    model: Option<String>,
    session: Option<String>,
    /// The paired game's map name, and the ids of the places open in it.
    map: Option<String>,
    open: Vec<String>,
}

/// What the loop sends the brain's thread.
pub enum Ask {
    Push(Push),
    /// End the turn under way.
    Interrupt,
}

/// What a brain needs to be made once the run's game has been read.
#[derive(Clone, Debug)]
pub struct BrainCtx {
    pub run_id: String,
    /// `{zones, classes}`, as `director.start` answers it.
    pub catalogue: Value,
    /// The first plan, as `director.plans` lists it.
    pub plan: Value,
    /// The places of the map, one line each, all closed.
    pub places: Vec<String>,
    /// Where a scripted brain sends its calls, as the Director's socket
    /// would; set once the run's worker exists.
    pub acts: Option<ActPort>,
}

/// A way to send `director.act` to a run from a thread of its own.
#[derive(Clone, Debug)]
pub struct ActPort(Sender<Cmd>);

impl ActPort {
    /// The call the Director's session makes: judged as source `Rush`.
    pub fn act(
        &self,
        run: &str,
        actions: Vec<Action>,
        why: Option<String>,
    ) -> Result<Value, String> {
        send_act(&self.0, Some(run.to_owned()), actions, why, Source::Rush)
    }
}

fn send_act(
    cmds: &Sender<Cmd>,
    run: Option<String>,
    actions: Vec<Action>,
    why: Option<String>,
    source: Source,
) -> Result<Value, String> {
    let (tx, rx) = mpsc::channel();
    cmds.send(Cmd::Act {
        run,
        actions,
        why,
        source,
        reply: tx,
    })
    .map_err(|_| "the run has ended".to_owned())?;
    rx.recv_timeout(Duration::from_secs(10))
        .map_err(|_| "the run did not answer in time".to_owned())?
}

/// A brain the thread made, and the session it talks to, when it has one.
pub struct Made {
    pub brain: Box<dyn Brain>,
    pub session: Option<String>,
}

/// A brain made on its own thread, so the API thread never waits on
/// `rush session start`.
pub type MakeBrain = Box<dyn FnOnce(&BrainCtx) -> Result<Made, BrainError> + Send>;

/// The brain a run starts with.
pub enum Seat {
    Ready(Box<dyn Brain>),
    Make(MakeBrain),
}

impl Seat {
    /// Ends a brain that was never used.
    fn drop_unused(self) {
        if let Seat::Ready(mut b) = self {
            b.stop();
        }
    }
}

/// The brain's thread, and what stops it.
struct BrainThread {
    join: JoinHandle<()>,
    stop: Arc<AtomicBool>,
}

impl BrainThread {
    /// Asks the thread to end the session; it does so at once.
    fn signal(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// Waits for the session to end; a stop that takes longer than
    /// [`BRAIN_STOP_WAIT`] is left to finish on its own.
    fn finish(self) {
        self.signal();
        let until = Instant::now() + BRAIN_STOP_WAIT;
        while !self.join.is_finished() && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        if self.join.is_finished() {
            let _ = self.join.join();
        }
    }
}

struct Worker {
    cmds: Sender<Cmd>,
    join: JoinHandle<()>,
    brain: Option<BrainThread>,
}

impl Worker {
    /// Ends the brain, then the worker, and joins both.
    fn shut_down(self) {
        if let Some(b) = &self.brain {
            b.signal();
        }
        // A worker that has not ended writes its score now; one that has
        // ended has dropped its receiver, and the send fails.
        let (tx, _rx) = mpsc::channel();
        let _ = self.cmds.send(Cmd::Stop { reply: tx });
        drop(self.cmds);
        let _ = self.join.join();
        if let Some(b) = self.brain {
            b.finish();
        }
    }
}

impl std::fmt::Debug for Worker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Worker").finish_non_exhaustive()
    }
}

/// The Rush account check's last answer.
#[derive(Debug, Default)]
struct AccountCell {
    /// A check is on a thread now.
    checking: bool,
    last: Option<(Probe, Instant)>,
}

/// The app's hold on the Director: idle until a run starts.
#[derive(Debug, Default)]
pub struct Handle {
    shared: Arc<Mutex<Shared>>,
    worker: Option<Worker>,
    account: Arc<Mutex<AccountCell>>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        if let Some(w) = self.worker.take() {
            w.shut_down();
        }
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

type Answers = Receiver<Result<Vec<BrainEvent>, BrainError>>;

impl Handle {
    pub fn snapshot(&self) -> Snapshot {
        lock(&self.shared).snapshot.clone()
    }

    /// The id of the run on, else of the last one.
    pub fn last_run(&self) -> Option<String> {
        lock(&self.shared).last_run.clone()
    }

    pub fn obs(&self) -> Option<Obs> {
        let s = lock(&self.shared);
        if s.snapshot.state == State::Idle {
            return None;
        }
        s.obs.clone()
    }

    /// The map the run's game has loaded and the ids of the places open in
    /// it; `None` with no run on.
    pub fn places_open(&self) -> Option<(Option<String>, Vec<String>)> {
        let s = lock(&self.shared);
        (s.snapshot.state != State::Idle).then(|| (s.map.clone(), s.open.clone()))
    }

    /// The run's agent, model and session, once it has them.
    pub fn brain_info(&self) -> (Option<String>, Option<String>, Option<String>) {
        let s = lock(&self.shared);
        (s.agent.clone(), s.model.clone(), s.session.clone())
    }

    /// Starts the account check on a thread unless one is on or the last
    /// answer is under a minute old. Never waits on it.
    pub fn check_account(&self, run: Runner) {
        self.check_account_with(run, crate::app::rush_run::find_rush);
    }

    /// [`Self::check_account`] with the search for `rush` given.
    pub fn check_account_with(
        &self,
        run: Runner,
        find: impl FnOnce() -> Result<PathBuf, String> + Send + 'static,
    ) {
        {
            let mut cell = lock(&self.account);
            let fresh = cell
                .last
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed() < Duration::from_secs(ACCOUNT_KEEP_S));
            if cell.checking || fresh {
                return;
            }
            cell.checking = true;
        }
        let cell = Arc::clone(&self.account);
        let spawned = thread::Builder::new()
            .name("director-account".into())
            .spawn({
                let cell = Arc::clone(&cell);
                move || {
                    let probe = crate::app::rush_run::probe_with(&run, find());
                    let mut c = lock(&cell);
                    c.last = Some((probe, Instant::now()));
                    c.checking = false;
                }
            });
        if spawned.is_err() {
            lock(&cell).checking = false;
        }
    }

    /// The last account check's answer, if there has been one.
    pub fn account(&self) -> Option<Probe> {
        lock(&self.account).last.as_ref().map(|(p, _)| p.clone())
    }

    /// The run's fields for `director.status`: the snapshot, the latest
    /// observation, the pace line, the last decisions, the meter, the trace.
    pub fn status(&self) -> Value {
        let s = lock(&self.shared);
        let mut v = serde_json::to_value(&s.snapshot).unwrap_or_else(|_| json!({}));
        let on = s.snapshot.state != State::Idle;
        if on && let Some(o) = &s.obs {
            v["obs"] = serde_json::to_value(o).unwrap_or_default();
        }
        v["pace"] = json!(s.pace);
        let from = s.entries.len().saturating_sub(8);
        v["decisions"] = json!(s.entries.iter().skip(from).collect::<Vec<_>>());
        v["meter"] = s.meter.to_json();
        if let Some(t) = &s.trace {
            v["trace"] = json!(t);
        }
        if !on && let Some(e) = &s.error {
            v["ended"] = json!(e);
        }
        v
    }

    /// `{rows, next}`: the decisions with an id from `since`, at most `limit`.
    pub fn decisions(&self, since: u32, limit: usize) -> Value {
        let s = lock(&self.shared);
        let rows: Vec<&Entry> = s
            .entries
            .iter()
            .filter(|e| e.decision.id >= since)
            .take(limit)
            .collect();
        let next = rows.last().map_or(since, |e| e.decision.id + 1);
        json!({ "rows": rows, "next": next })
    }

    /// Starts a run on the game at `endpoint`.
    pub fn start(
        &mut self,
        endpoint: &Endpoint,
        opts: StartOpts,
        brain: Option<Box<dyn Brain>>,
        dir: PathBuf,
    ) -> Result<Value, String> {
        self.start_seat(endpoint, opts, brain.map(Seat::Ready), dir)
    }

    /// [`Self::start`] with a brain that may be made on its own thread.
    pub fn start_seat(
        &mut self,
        endpoint: &Endpoint,
        opts: StartOpts,
        seat: Option<Seat>,
        dir: PathBuf,
    ) -> Result<Value, String> {
        if let Err(e) = self.reap() {
            if let Some(s) = seat {
                s.drop_unused();
            }
            return Err(e);
        }
        let link = match ClientLink::connect(endpoint) {
            Ok(l) => l,
            Err(e) => {
                if let Some(s) = seat {
                    s.drop_unused();
                }
                return Err(e);
            }
        };
        self.start_link(Box::new(link), opts, seat, dir)
    }

    #[cfg(test)]
    pub(crate) fn start_with(
        &mut self,
        link: Box<dyn GameLink + Send>,
        opts: StartOpts,
        brain: Option<Box<dyn Brain>>,
        dir: PathBuf,
    ) -> Result<Value, String> {
        self.start_link(link, opts, brain.map(Seat::Ready), dir)
    }

    pub(crate) fn start_link(
        &mut self,
        link: Box<dyn GameLink + Send>,
        opts: StartOpts,
        seat: Option<Seat>,
        dir: PathBuf,
    ) -> Result<Value, String> {
        if let Err(e) = self.reap() {
            if let Some(s) = seat {
                s.drop_unused();
            }
            return Err(e);
        }
        let wants = matches!(opts.mode, Mode::Scripted | Mode::Rush);
        if opts.mode == Mode::Rush && seat.is_none() {
            return Err("source rush needs a session to talk to".to_owned());
        }
        let seat = match seat {
            Some(s) if wants => Some(s),
            Some(s) => {
                s.drop_unused();
                None
            }
            None => None,
        };
        let (ask_tx, ask_rx) = mpsc::channel::<Ask>();
        let (ans_tx, ans_rx) = mpsc::channel();
        let period = opts.period;
        let (core, started, ctx) = match prepare(
            link,
            &opts,
            &dir,
            Arc::clone(&self.shared),
            seat.is_some().then_some(ask_tx),
            ans_rx,
        ) {
            Ok(x) => x,
            Err(e) => {
                if let Some(s) = seat {
                    s.drop_unused();
                }
                return Err(e);
            }
        };
        let (cmds, cmd_rx) = mpsc::channel();
        let mut ctx = ctx;
        ctx.acts = Some(ActPort(cmds.clone()));
        let shared = Arc::clone(&self.shared);
        let brain_thread = match seat {
            Some(seat) => {
                let stop = Arc::new(AtomicBool::new(false));
                let flag = Arc::clone(&stop);
                let join = thread::Builder::new()
                    .name("director-brain".into())
                    .spawn(move || brain_loop(seat, ctx, ask_rx, ans_tx, flag, shared))
                    .map_err(|e| format!("starting the brain thread: {e}"))?;
                Some(BrainThread { join, stop })
            }
            None => None,
        };
        let join = thread::Builder::new()
            .name("director".into())
            .spawn(move || work(core, cmd_rx, period))
            .map_err(|e| format!("starting the director thread: {e}"))?;
        self.worker = Some(Worker {
            cmds,
            join,
            brain: brain_thread,
        });
        Ok(started)
    }

    /// Joins a run that ended by itself; refuses when one is on.
    fn reap(&mut self) -> Result<(), String> {
        if lock(&self.shared).snapshot.state != State::Idle {
            return Err("a run is already on (director.stop ends it)".to_owned());
        }
        if let Some(w) = self.worker.take() {
            w.shut_down();
        }
        Ok(())
    }

    /// Ends the run and joins its threads: `{run, seconds, decisions,
    /// applied, turns, score}`. The brain's session is stopped first.
    pub fn stop(&mut self) -> Result<Value, String> {
        let w = self.worker.take().ok_or("no run is on")?;
        if let Some(b) = &w.brain {
            b.signal();
        }
        let (tx, rx) = mpsc::channel();
        let out = if w.cmds.send(Cmd::Stop { reply: tx }).is_ok() {
            rx.recv_timeout(Duration::from_secs(30))
                .map_err(|_| "the run did not answer".to_owned())
        } else {
            Err(lock(&self.shared)
                .error
                .clone()
                .unwrap_or_else(|| "the run had ended".to_owned()))
        };
        w.shut_down();
        out
    }

    /// `director.terrain` with `apply` from the Director's session: the
    /// same clear and cell-budget checks as `open_place`, against the
    /// latest observation, then the terrain is sent on the run's link.
    pub fn terrain(&self, spec: terrain::Spec, prefix: String) -> Result<Value, Fail> {
        let w = self
            .worker
            .as_ref()
            .ok_or_else(|| Fail::Game("no run is on".to_owned()))?;
        let (tx, rx) = mpsc::channel();
        w.cmds
            .send(Cmd::Terrain {
                spec,
                prefix,
                reply: tx,
            })
            .map_err(|_| Fail::Game("the run has ended".to_owned()))?;
        rx.recv_timeout(Duration::from_secs(60))
            .map_err(|_| Fail::Game("the run did not answer in time".to_owned()))?
    }

    /// Sends actions through the gate: `Manual` from the owner, `Rush` from
    /// the Director's socket, whose `run` must be the run on.
    pub fn act(
        &self,
        run: Option<String>,
        actions: Vec<Action>,
        why: Option<String>,
        source: Source,
    ) -> Result<Value, String> {
        let w = self.worker.as_ref().ok_or("no run is on")?;
        send_act(&w.cmds, run, actions, why, source)
    }
}

/// The brain's thread: makes the brain if it was not given one, sends it
/// the loop's pushes, hands the loop what it reports, and stops it when the
/// loop's channel closes or the run is stopped.
fn brain_loop(
    seat: Seat,
    ctx: BrainCtx,
    asks: Receiver<Ask>,
    answers: Sender<Result<Vec<BrainEvent>, BrainError>>,
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<Shared>>,
) {
    let mut brain = match seat {
        Seat::Ready(b) => b,
        Seat::Make(make) => match make(&ctx) {
            Ok(made) => {
                lock(&shared).session = made.session;
                made.brain
            }
            Err(e) => {
                let _ = answers.send(Err(e));
                return;
            }
        },
    };
    while !stop.load(Ordering::SeqCst) {
        match asks.recv_timeout(Duration::from_millis(50)) {
            Ok(Ask::Push(p)) => {
                if let Err(e) = brain.push(&p)
                    && answers.send(Err(e)).is_err()
                {
                    break;
                }
            }
            Ok(Ask::Interrupt) => brain.interrupt(),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let events = brain.poll();
        if !events.is_empty() && answers.send(Ok(events)).is_err() {
            break;
        }
    }
    brain.stop();
}

fn unix_now() -> (u64, u16) {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (d.as_secs(), (d.subsec_nanos() & 0xffff) as u16)
}

/// Checks the game, reads its kit and builds the run's [`Core`]; the file
/// is created here. Returns the answer of `director.start`.
fn prepare(
    mut link: Box<dyn GameLink + Send>,
    opts: &StartOpts,
    dir: &Path,
    shared: Arc<Mutex<Shared>>,
    asks: Option<Sender<Ask>>,
    answers: Answers,
) -> Result<(Core, Value, BrainCtx), String> {
    if !link.has(ff::STATE) {
        return Err(format!("the paired game does not list {}", ff::STATE));
    }
    let state: FfState = serde_json::from_value(link.call(ff::STATE, Value::Null)?)
        .map_err(|e| format!("{} answered something else: {e}", ff::STATE))?;
    if !state.running {
        return Err(state
            .refused
            .unwrap_or_else(|| "Firefight is not running in the paired game".to_owned()));
    }
    if state.role != Some(Role::Host) {
        return Err(format!(
            "the game is not the Firefight host (role {:?}): firefight.command is refused there",
            state.role
        ));
    }
    let players = state.director.as_ref().map_or(1, |d| d.players);
    let catalogue = KitCatalogue::read(&mut *link)?;
    let kit: Kit = serde_json::from_value(link.call(ff::KIT, Value::Null)?)
        .map_err(|e| format!("{} answered something else: {e}", ff::KIT))?;
    let plans = plan::load();
    let named = match &opts.plan {
        Some(id) => Some(
            plans
                .iter()
                .position(|p| &p.plan.id == id)
                .ok_or_else(|| format!("no plan named {id} (director.plans lists them)"))?,
        ),
        None => None,
    };
    // The map's name is `edit.map`'s; a game that does not answer it has
    // no places.
    let map_name = if link.has("edit.map") {
        link.call("edit.map", json!({}))
            .ok()
            .and_then(|v| v["name"].as_str().map(str::to_owned))
    } else {
        None
    };
    let map_places = map_name.as_deref().map(places::for_map).unwrap_or_default();
    {
        let mut s = lock(&shared);
        s.map = map_name.clone();
        s.open.clear();
    }
    let gate_catalogue = GateCatalogue {
        classes: catalogue.classes.values().cloned().collect(),
        zones: catalogue.zones.iter().map(|(id, _)| *id).collect(),
        max_count: MAX_COUNT,
        max_tier: MAX_TIER,
        places: map_places,
    };
    let place_lines: Vec<String> = gate_catalogue
        .places
        .iter()
        .map(|p| places::line(p, false))
        .collect();
    let (unix, salt) = unix_now();
    let run = run_id(unix, salt);
    let catalogue_json = json!({
        "zones": catalogue.zones.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        "classes": catalogue.classes.values().cloned().collect::<Vec<_>>(),
    });
    let first_plan = plans[named.unwrap_or(0)].to_json();
    let first_sha256 = (opts.mode == Mode::Rush).then(|| {
        crate::ai::cache::sha256_hex(first_message(&catalogue_json, &first_plan, &place_lines, &run).as_bytes())
    });
    let row = RunRow {
        v: 1,
        run: run.clone(),
        started_unix: unix,
        studio_commit: env!("CARGO_PKG_VERSION").to_owned(),
        game_commit: None,
        obs_v: 1,
        actions_v: 1,
        source: opts.mode.source(),
        agent: opts.agent.clone(),
        model: opts.model.clone(),
        effort: opts.effort.clone(),
        // The session is made on the brain's thread after this row is
        // written, so its id is in `director.status`, not here.
        session: None,
        first_sha256,
        catalogue_sha256: crate::ai::cache::sha256_hex(format!("{catalogue:?}").as_bytes()),
        players,
        difficulty: None,
        max_turns: opts.max_turns,
        cadence_s: opts.cadence_s,
        tuning: json!({"pace": PaceTuning::default(), "gate": GateTuning::default()}),
        film: None,
        original: false,
        stock_variant: None,
    };
    let writer = Writer::create(dir, &row).map_err(|e| format!("creating the run file: {e}"))?;
    let mut started = json!({
        "run": run,
        "trace": writer.path().display().to_string(),
        "source": opts.mode,
        "plan": plans[named.unwrap_or(0)].plan.id,
        "catalogue": catalogue_json.clone(),
    });
    for (k, v) in [
        ("agent", &opts.agent),
        ("model", &opts.model),
        ("effort", &opts.effort),
    ] {
        if let Some(v) = v {
            started[k] = json!(v);
        }
    }
    let ctx = BrainCtx {
        run_id: run.clone(),
        catalogue: catalogue_json,
        plan: first_plan,
        places: place_lines,
        acts: None,
    };
    let builder = Builder::new(catalogue, PaceTuning::default());
    let gate = Gate::new(gate_catalogue, GateTuning::default());
    let first = plans[named.unwrap_or(0)].plan.id.clone();
    let mut core = Core {
        link,
        builder,
        gate,
        writer,
        rows: vec![Row::Run(row)],
        plans,
        named,
        plan_idx: named.unwrap_or(0),
        planned: false,
        mode: opts.mode,
        dry_run: opts.dry_run,
        slot_squads: kit.slots,
        shared,
        asks,
        answers,
        run: run.clone(),
        policy: Policy::new(),
        triggers: Triggers::new(),
        windows: Windows::default(),
        meter: Meter {
            max_turns: opts.max_turns,
            cadence_base: opts.cadence_s,
            stale_ms: (GateTuning::default().stale_ticks.saturating_mul(1000) / 30)
                .min(u64::from(u32::MAX)) as u32,
            ..Meter::default()
        },
        clock_ms: 0,
        next_decision: 0,
        push_seq: 0,
        in_flight: None,
        last_push: None,
        opening: opts.mode == Mode::Rush,
        opening_since: None,
        words: None,
        wall0_ms: 0,
        session_noted: false,
        pending_plan: false,
        prev_pushed: None,
        closed: Vec::new(),
        squads: BTreeMap::new(),
        turns_noted: false,
        last: VecDeque::new(),
        applied_ts: Vec::new(),
        last_action_t: None,
        threat_spent: 0,
        round: None,
        wave: 0,
        pending_confirm: Vec::new(),
        obs: None,
        errors: 0,
        applied_n: 0,
        sun_due: false,
    };
    core.publish_start(&first, opts);
    Ok((core, started, ctx))
}

/// A turn under way: from its first push to its end.
#[derive(Clone, Debug)]
struct InFlight {
    push: u32,
    /// `obs.t` when it was pushed.
    since: u32,
    sent_ms: u64,
    /// `director.act` calls so far.
    acts: u8,
}

/// The latest push to the session.
#[derive(Clone, Debug)]
struct LastPush {
    id: u32,
    tick: u64,
    sent_ms: u64,
    trigger: String,
}

/// Everything one run owns.
struct Core {
    link: Box<dyn GameLink + Send>,
    builder: Builder,
    gate: Gate,
    writer: Writer,
    rows: Vec<Row>,
    plans: Vec<Plan>,
    /// Index of the plan `director.start` named.
    named: Option<usize>,
    plan_idx: usize,
    /// A `Row::Plan` was written.
    planned: bool,
    mode: Mode,
    dry_run: bool,
    /// The scenario squad of each kit slot.
    slot_squads: Vec<Option<u16>>,
    shared: Arc<Mutex<Shared>>,
    asks: Option<Sender<Ask>>,
    answers: Answers,
    run: String,
    policy: Policy,
    triggers: Triggers,
    windows: Windows,
    meter: Meter,
    /// Run time in milliseconds: the second's start in a step, and the part of
    /// the second gone when a call arrives between two.
    clock_ms: u64,
    next_decision: u32,
    push_seq: u32,
    /// The turn under way.
    in_flight: Option<InFlight>,
    /// The latest push, whose tick a call of the session is based on.
    last_push: Option<LastPush>,
    /// The session's first message is still being answered: nothing is
    /// pushed until that turn ends.
    opening: bool,
    opening_since: Option<u32>,
    /// What the brain read of the turn that just ended, until its
    /// `TurnEnded` comes.
    words: Option<Result<Vec<Word>, String>>,
    /// Unix milliseconds at the loop clock's zero, as of the last step.
    wall0_ms: u64,
    /// The `Session` row is written.
    session_noted: bool,
    /// A new round changed the plan: the next push carries it.
    pending_plan: bool,
    /// The observation of the last obs push, for `push_text`'s changes.
    prev_pushed: Option<Obs>,
    /// Windows closed since the last obs push.
    closed: Vec<WindowRow>,
    /// Count of the squad the director placed in each slot.
    squads: BTreeMap<u8, u8>,
    /// The `out_of_turns` fallback was written.
    turns_noted: bool,
    last: VecDeque<LastAction>,
    applied_ts: Vec<u32>,
    last_action_t: Option<u32>,
    threat_spent: u16,
    round: Option<u8>,
    wave: u8,
    pending_confirm: Vec<(u32, Vec<Verdict>)>,
    obs: Option<Obs>,
    errors: u32,
    applied_n: u32,
    /// The plan's sun is to be applied this second.
    sun_due: bool,
}

impl Core {
    fn publish_start(&mut self, plan: &str, opts: &StartOpts) {
        let mode = opts.mode;
        let mut s = lock(&self.shared);
        s.snapshot = Snapshot {
            state: if mode == Mode::Off {
                State::Watching
            } else {
                State::Running
            },
            source: Some(mode),
            run: Some(self.run.clone()),
            t: Some(0),
            plan: Some(plan.to_owned()),
        };
        s.obs = None;
        s.pace.clear();
        s.entries.clear();
        s.meter = self.meter.clone();
        s.trace = Some(self.writer.path().display().to_string());
        s.last_run = Some(self.run.clone());
        s.error = None;
        s.agent = opts.agent.clone().filter(|_| mode == Mode::Rush);
        s.model = opts.model.clone().filter(|_| mode == Mode::Rush);
        s.session = None;
    }

    fn put(&mut self, row: Row) {
        if let Err(e) = self.writer.push(&row) {
            lock(&self.shared).error = Some(format!("writing the run file: {e}"));
        }
        self.rows.push(row);
    }

    fn plan(&self) -> &Plan {
        &self.plans[self.plan_idx]
    }

    /// One second of the run at `now_ms` on the loop's clock.
    pub(crate) fn step(&mut self, now_ms: u64) -> Result<(), String> {
        self.clock_ms = now_ms;
        self.wall0_ms = unix_ms().saturating_sub(now_ms);
        self.note_session();
        let plan = self.plan().plan.clone();
        let next_t = self.obs.as_ref().map_or(0, |o| o.t + 1);
        self.applied_ts.retain(|t| t + 10 > next_t);
        self.builder.inputs = Inputs {
            plan: plan.id.clone(),
            target: target(&plan.pace_target, self.wave),
            threat_left: plan.threat_points.saturating_sub(self.threat_spent),
            actions_left_10s: self
                .gate
                .tuning
                .actions_per_10s
                .saturating_sub(self.applied_ts.len().min(255) as u8),
            turns_left: if self.asks.is_some() {
                self.meter.turns_left()
            } else {
                0
            },
            last: self.last.iter().cloned().collect(),
            since_action: next_t.saturating_sub(self.last_action_t.unwrap_or(0)),
            withdrawn: 0,
        };
        self.builder.mine_squads = (0..SLOTS)
            .filter(|slot| self.gate.slots.mine(*slot).is_some_and(|m| m.alive))
            .filter_map(|slot| self.slot_squads.get(usize::from(slot)).copied().flatten())
            .collect();
        let mut obs = match self.builder.sample(&mut *self.link, now_ms) {
            Ok(o) => {
                self.errors = 0;
                o
            }
            Err(e) => {
                self.errors += 1;
                lock(&self.shared).error = Some(e.clone());
                return Err(e);
            }
        };

        // The plan in force: named, else by round.
        let round_changed = self.round.is_some_and(|r| r != obs.round);
        let want = self.named.unwrap_or(obs.round as usize % self.plans.len());
        if !self.planned || want != self.plan_idx || round_changed {
            let changed = want != self.plan_idx || !self.planned;
            self.plan_idx = want;
            if changed {
                self.policy.reset();
            }
            self.threat_spent = 0;
            let first = if self.named.is_some() {
                "named"
            } else {
                "start"
            };
            let reason = if self.planned {
                format!("round {}", obs.round)
            } else {
                first.to_owned()
            };
            self.sun_due = changed;
            if changed && self.planned {
                self.pending_plan = true;
            }
            let p = self.plan().plan.clone();
            obs.plan = p.id.clone();
            obs.pace.target = target(&p.pace_target, obs.wave);
            self.planned = true;
            self.put(Row::Plan(PlanRow {
                tick: obs.tick,
                plan: p,
                reason,
            }));
        }
        self.round = Some(obs.round);
        self.wave = obs.wave;

        let live: Vec<u8> = self
            .slot_squads
            .iter()
            .enumerate()
            .filter(|(_, sq)| sq.is_some_and(|q| self.builder.live_squads.contains(&q)))
            .map(|(i, _)| i as u8)
            .collect();
        self.gate.slots.refresh(&live, obs.tick, obs.team.lives);

        self.put(Row::Obs(obs.clone()));
        for row in self.windows.observe(&obs) {
            if let Row::Outcome(w) = &row {
                self.closed.push(w.clone());
                let mut s = lock(&self.shared);
                if let Some(e) = s.entries.iter_mut().find(|e| e.decision.id == w.decision) {
                    e.outcomes.push(w.clone());
                }
            }
            self.put(row);
        }
        self.confirm();
        {
            let mut s = lock(&self.shared);
            s.obs = Some(obs.clone());
            s.pace
                .push_back([obs.t as f32, obs.pace.now, obs.pace.target]);
            while s.pace.len() > KEEP_PACE {
                s.pace.pop_front();
            }
            s.snapshot.t = Some(obs.t);
            s.snapshot.plan = Some(obs.plan.clone());
        }
        self.obs = Some(obs.clone());

        self.take_answers(&obs);
        if self.mode != Mode::Off {
            if std::mem::take(&mut self.sun_due)
                && let Some(sun) = self.plan().plan.sun.clone()
            {
                self.policy_decision("rule:sun", sun, &obs);
            }
            let (reach, min_wu) = (self.gate.tuning.reach_s, self.gate.tuning.min_wu);
            if let Some((i, action)) =
                self.policy
                    .step(&self.plans[self.plan_idx], &obs, reach, min_wu)
            {
                let action = super::policy::fit_class(
                    action,
                    &self.gate.catalogue.classes,
                    &self.gate.tuning.class_cost,
                );
                self.policy_decision(&format!("rule:{i}"), action, &obs);
            }
            self.maybe_ask(&obs);
        }
        Ok(())
    }

    fn policy_decision(&mut self, trigger: &str, action: Action, obs: &Obs) {
        let reply = Reply {
            based_on_tick: obs.tick,
            plan: obs.plan.clone(),
            actions: vec![action],
            why: trigger.to_owned(),
        };
        self.decide(Source::Policy, reply, trigger, None, obs);
    }

    /// The squads the director placed that are still there, for the push's
    /// `mine:` line.
    fn mine(&self) -> Vec<Mine> {
        (0..SLOTS)
            .filter_map(|slot| {
                let m = self.gate.slots.mine(slot).filter(|m| m.alive)?;
                Some(Mine {
                    slot: u16::from(slot),
                    class: m.class.clone(),
                    count: self.squads.get(&slot).copied().unwrap_or(0),
                    zone: m.zone,
                })
            })
            .collect()
    }

    /// Push to the brain when a trigger fired. With no turn under way the
    /// push opens one; a death or a new wave is sent into a turn under
    /// way; any other trigger in a turn is skipped and counted.
    fn maybe_ask(&mut self, obs: &Obs) {
        let Some(tx) = self.asks.clone() else { return };
        if self.opening {
            let since = *self.opening_since.get_or_insert(obs.t);
            if obs.t <= since + OPENING_TIMEOUT_S {
                return;
            }
            self.opening = false;
            self.fallback("opening_timeout", None, obs.tick);
        }
        let Some(trigger) = self.triggers.check(obs, self.meter.cadence_in_use()) else {
            return;
        };
        let mid_turn = self.in_flight.is_some();
        if mid_turn && !matches!(trigger, "death" | "wave") {
            self.meter.skipped += 1;
            let push = self.in_flight.as_ref().map(|t| t.push);
            self.put(Row::Fallback(FallbackRow {
                tick: obs.tick,
                why: "skipped".to_owned(),
                push,
            }));
            lock(&self.shared).meter = self.meter.clone();
            return;
        }
        if self.meter.turns_left() == 0 {
            if !self.turns_noted {
                self.turns_noted = true;
                self.fallback("out_of_turns", None, obs.tick);
            }
            return;
        }
        let id = self.push_seq;
        self.push_seq += 1;
        let (kind, mut text) = if mid_turn {
            let what = if trigger == "death" {
                "a player died".to_owned()
            } else {
                format!("round {} wave {} began", obs.round, obs.wave)
            };
            (PushKind::Event, event_text(obs, &what))
        } else {
            let mine = self.mine();
            let text = push_text(self.prev_pushed.as_ref(), obs, &self.closed, &mine);
            (PushKind::Obs, text)
        };
        if std::mem::take(&mut self.pending_plan) {
            text = format!("{}\n{text}", plan_text(&self.plan().plan, &self.gate.place_lines()));
        }
        let row = PushRow {
            id,
            tick: obs.tick,
            sent_ms: self.clock_ms,
            trigger: trigger.to_owned(),
            mid_turn,
            bytes: text.len().min(u32::MAX as usize) as u32,
            text_sha256: crate::ai::cache::sha256_hex(text.as_bytes()),
        };
        let push = Push {
            id,
            tick: obs.tick,
            kind,
            text,
        };
        if tx.send(Ask::Push(push)).is_err() {
            self.asks = None;
            self.fallback("session_gone", Some(id), obs.tick);
            return;
        }
        self.meter.pushes += 1;
        if mid_turn {
            self.meter.mid_turn += 1;
        } else {
            self.prev_pushed = Some(obs.clone());
            self.closed.clear();
            self.in_flight = Some(InFlight {
                push: id,
                since: obs.t,
                sent_ms: self.clock_ms,
                acts: 0,
            });
        }
        self.last_push = Some(LastPush {
            id,
            tick: obs.tick,
            sent_ms: self.clock_ms,
            trigger: trigger.to_owned(),
        });
        self.put(Row::Push(row));
        lock(&self.shared).meter = self.meter.clone();
    }

    fn take_answers(&mut self, obs: &Obs) {
        while let Ok(result) = self.answers.try_recv() {
            match result {
                Ok(events) => {
                    for event in events {
                        match event {
                            BrainEvent::Words(w) => self.words = Some(w),
                            BrainEvent::TurnEnded { reply } => {
                                let words = self.words.take();
                                if self.opening {
                                    // The session's first message was answered.
                                    self.opening = false;
                                } else {
                                    let turn = self.in_flight.as_ref().map(|t| (t.push, t.sent_ms));
                                    self.end_turn(obs, reply, false);
                                    if let (Some((push, sent_ms)), Some(w)) = (turn, words) {
                                        self.put_words(push, sent_ms, w);
                                    }
                                }
                            }
                            BrainEvent::Gone => self.session_lost(obs, "session_gone"),
                        }
                    }
                }
                Err(e) => self.session_lost_for(obs, &e),
            }
        }
        if let Some(turn) = &self.in_flight
            && obs.t > turn.since + TURN_TIMEOUT_S
        {
            let id = turn.push;
            if let Some(tx) = &self.asks {
                let _ = tx.send(Ask::Interrupt);
            }
            self.meter.interrupts += 1;
            self.end_turn(obs, String::new(), true);
            self.fallback("turn_timeout", Some(id), obs.tick);
        }
    }

    /// The session ended: the turn under way is lost, and nothing more is
    /// pushed; the plan's rules carry the run.
    fn session_lost(&mut self, obs: &Obs, why: &str) {
        let push = self.in_flight.take().map(|t| t.push);
        self.opening = false;
        self.asks = None;
        self.fallback(why, push, obs.tick);
    }

    /// A push did not go, or the session never started.
    fn session_lost_for(&mut self, obs: &Obs, e: &BrainError) {
        let never_started = self.opening;
        let push = self.in_flight.take().map(|t| t.push);
        self.opening = false;
        if never_started {
            self.asks = None;
        }
        self.fallback(&e.why(), push, obs.tick);
    }

    /// The `Session` row, once the brain's thread has made the session.
    fn note_session(&mut self) {
        if self.session_noted {
            return;
        }
        let session = lock(&self.shared).session.clone();
        if let Some(session) = session {
            self.session_noted = true;
            self.put(Row::Session(SessionRow { session }));
        }
    }

    /// The `Words` row of the turn that answered `push`, sent at `sent_ms`.
    /// An entry's time is clamped between the push and now.
    fn put_words(&mut self, push: u32, sent_ms: u64, words: Result<Vec<Word>, String>) {
        let row = match words {
            Err(error) => WordsRow {
                push,
                items: None,
                error: Some(error),
            },
            Ok(words) => WordsRow {
                push,
                items: Some(
                    words
                        .into_iter()
                        .map(|w| WordItem {
                            at_ms: w
                                .at_unix_ms
                                .map_or(self.clock_ms, |u| u.saturating_sub(self.wall0_ms))
                                .clamp(sent_ms, self.clock_ms.max(sent_ms)),
                            role: w.role,
                            text: w.text.map(|t| t.chars().take(WORDS_TEXT_CHARS).collect()),
                            tool: w.tool,
                            args: w.args,
                            result: w.result,
                        })
                        .collect(),
                ),
                error: None,
            },
        };
        self.put(Row::Words(row));
    }

    /// The turn under way ended: one `Turn` row, and, when it made no
    /// call, one `Wait` decision holding the reply's first words.
    fn end_turn(&mut self, obs: &Obs, reply: String, interrupted: bool) {
        let Some(turn) = self.in_flight.take() else {
            return;
        };
        let length_ms = self
            .clock_ms
            .saturating_sub(turn.sent_ms)
            .min(u64::from(u32::MAX)) as u32;
        self.meter.turns += 1;
        self.meter.turn_ms.push(length_ms);
        let trigger = self
            .last_push
            .as_ref()
            .map_or_else(String::new, |p| p.trigger.clone());
        if turn.acts == 0 && !interrupted {
            self.meter.waits += 1;
            let reason = clip(reply.lines().next().unwrap_or("").trim(), WAIT_REASON_BYTES);
            let wait = Reply {
                based_on_tick: obs.tick,
                plan: obs.plan.clone(),
                actions: vec![Action::Wait {
                    reason: reason.clone(),
                }],
                why: reason,
            };
            let at = Some((turn.push, obs.tick, turn.sent_ms));
            self.decide(Source::Rush, wait, &trigger, at, obs);
        }
        self.put(Row::Turn(TurnRow {
            push: turn.push,
            ended_ms: self.clock_ms,
            length_ms,
            acts: turn.acts,
            // Rush asks nothing of Studio, so there is nothing to approve.
            approvals: 0,
            denials: 0,
            reply: clip(&reply, TURN_REPLY_BYTES),
            interrupted,
        }));
        lock(&self.shared).meter = self.meter.clone();
    }

    fn fallback(&mut self, why: &str, push: Option<u32>, tick: u64) {
        self.meter.fallbacks += 1;
        self.put(Row::Fallback(FallbackRow {
            tick,
            why: why.to_owned(),
            push,
        }));
        lock(&self.shared).meter = self.meter.clone();
    }

    /// Judge a reply (and send what passed, unless the run is dry), trace
    /// it, open its windows. Returns the decision's id and verdicts.
    fn decide(
        &mut self,
        source: Source,
        reply: Reply,
        trigger: &str,
        // `(push id, obs tick, ms pushed)` for a call of the session.
        push: Option<(u32, u64, u64)>,
        obs: &Obs,
    ) -> (u32, Vec<Verdict>) {
        let plan = self.plan().plan.clone();
        let id = self.next_decision;
        self.next_decision += 1;
        let verdicts = if self.dry_run {
            self.gate.judge(&reply, obs, &plan, source)
        } else {
            self.gate.run(&mut *self.link, &reply, obs, &plan, source)
        };
        let row = DecisionRow {
            id,
            source,
            push: push.map(|p| p.0),
            obs_tick: push.map_or(obs.tick, |p| p.1),
            asked_ms: push.map_or(u64::from(obs.t) * 1000, |p| p.2),
            replied_ms: push.map_or(u64::from(obs.t) * 1000, |_| self.clock_ms),
            latency_ms: push.map_or(0, |p| {
                self.clock_ms.saturating_sub(p.2).min(u64::from(u32::MAX)) as u32
            }),
            trigger: trigger.to_owned(),
            reply: reply.clone(),
        };
        self.put(Row::Decision(row.clone()));
        self.put(Row::Gate(GateRow {
            decision: id,
            verdicts: verdicts.clone(),
        }));
        for v in &verdicts {
            let Some(Action::OpenPlace { place }) = reply.actions.get(usize::from(v.index)) else {
                continue;
            };
            let cells = self
                .gate
                .catalogue
                .places
                .iter()
                .find(|p| p.id == *place)
                .map_or(0, |p| p.cells());
            let failed = v.applied.as_ref().and_then(|a| a.engine_error.clone());
            let (verdict, reason) = match failed {
                Some(e) => (VerdictKind::Refused, e),
                None => (v.kind, v.reason.clone()),
            };
            self.put(Row::Place(PlaceRow {
                id: place.clone(),
                cells,
                source,
                verdict,
                reason: clip(&reason, 120),
            }));
        }
        let mut applies = Vec::new();
        for v in &verdicts {
            match v.kind {
                VerdictKind::Ok => self.meter.ok += 1,
                VerdictKind::Clipped => self.meter.clipped += 1,
                VerdictKind::Stale => self.meter.stale += 1,
                VerdictKind::Refused => self.meter.refused += 1,
            }
            let Some(applied) = &v.applied else { continue };
            applies.push(applied.clone());
            self.put(Row::Apply(ApplyRow {
                decision: id,
                index: v.index,
                applied: applied.clone(),
            }));
            self.applied_n += 1;
            self.applied_ts.push(obs.t);
            self.last_action_t = Some(obs.t);
            let action = reply.actions.get(usize::from(v.index));
            let zone = match action {
                Some(Action::SpawnSquad { zone, .. }) => Some(*zone),
                _ => None,
            };
            if let Some(Action::SpawnSquad { class, count, .. }) = action {
                if let Some(slot) = applied.slot {
                    self.squads.insert(slot, (*count).min(MAX_COUNT));
                }
                let cost = self.gate.tuning.class_cost.get(class).copied().unwrap_or(1);
                self.threat_spent = self
                    .threat_spent
                    .saturating_add(cost.saturating_mul(u16::from(*count)));
            }
            self.windows.open(id, v.index, zone, obs);
            self.last.push_back(LastAction {
                verb: action.map_or("none", |a| a.verb()).to_owned(),
                tick: if applied.tick > 0 {
                    applied.tick
                } else {
                    obs.tick
                },
                gate: v.kind,
                out: applied.engine_error.clone(),
            });
            while self.last.len() > 4 {
                self.last.pop_front();
            }
        }
        if verdicts
            .iter()
            .any(|v| v.applied.as_ref().is_some_and(|a| a.seq.is_some()))
        {
            self.pending_confirm.push((id, verdicts.clone()));
        }
        self.share_open();
        let mut s = lock(&self.shared);
        s.entries.push_back(Entry {
            decision: row,
            gate: verdicts.clone(),
            applies,
            outcomes: Vec::new(),
            dry: self.dry_run,
        });
        while s.entries.len() > KEEP_DECISIONS {
            s.entries.pop_front();
        }
        s.meter = self.meter.clone();
        (id, verdicts)
    }

    /// Read `firefight.state` again for the engine's refusals of what was
    /// applied: a new `engine_error` writes a second `Apply` row.
    fn confirm(&mut self) {
        if self.pending_confirm.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_confirm);
        if !self.link.has(ff::STATE) {
            return;
        }
        let Ok(v) = self.link.call(ff::STATE, Value::Null) else {
            return;
        };
        let Ok(state) = serde_json::from_value::<FfState>(v) else {
            return;
        };
        for (id, mut verdicts) in pending {
            let before: Vec<Option<String>> = verdicts
                .iter()
                .map(|v| v.applied.as_ref().and_then(|a| a.engine_error.clone()))
                .collect();
            confirm(&state, &mut verdicts);
            for (v, was) in verdicts.iter().zip(before) {
                let Some(a) = &v.applied else { continue };
                if a.engine_error == was {
                    continue;
                }
                {
                    let mut s = lock(&self.shared);
                    if let Some(e) = s.entries.iter_mut().find(|e| e.decision.id == id) {
                        e.applies.push(a.clone());
                    }
                }
                self.put(Row::Apply(ApplyRow {
                    decision: id,
                    index: v.index,
                    applied: a.clone(),
                }));
            }
        }
    }

    /// `director.act`: actions through the gate. From the Director's socket
    /// (`Source::Rush`) the reply is based on the last push's tick and the
    /// run's id is required; from the owner (`Source::Manual`) it is based on
    /// the tick now.
    fn act(
        &mut self,
        run: Option<String>,
        actions: Vec<Action>,
        why: Option<String>,
        source: Source,
    ) -> Result<Value, String> {
        if self.mode == Mode::Off {
            return Err("this run only watches (source off): start one with policy".to_owned());
        }
        match (&run, source) {
            (Some(asked), _) if *asked != self.run => {
                return Err(format!("run {asked} is not the run on ({})", self.run));
            }
            (None, Source::Rush) => {
                return Err(format!("run is required: this run is {}", self.run));
            }
            _ => {}
        }
        let obs = self.obs.clone().ok_or("the run has no observation yet")?;
        let from_session = source == Source::Rush;
        let based_on = match (&self.last_push, from_session) {
            (Some(p), true) => p.tick,
            _ => obs.tick,
        };
        let reply = Reply {
            based_on_tick: based_on,
            plan: obs.plan.clone(),
            actions,
            why: why.unwrap_or_else(|| "manual".to_owned()),
        };
        let at = self
            .last_push
            .as_ref()
            .filter(|_| from_session)
            .map(|p| (p.id, p.tick, p.sent_ms));
        let trigger = match (&self.last_push, from_session) {
            (Some(p), true) => p.trigger.clone(),
            _ => "manual".to_owned(),
        };
        if from_session {
            self.meter.acts += 1;
            if let Some(turn) = &mut self.in_flight {
                if turn.acts == 0 {
                    let ms = self.clock_ms.saturating_sub(turn.sent_ms);
                    self.meter.act_ms.push(ms.min(u64::from(u32::MAX)) as u32);
                }
                turn.acts = turn.acts.saturating_add(1);
            }
        }
        let spawned: u16 = reply
            .actions
            .iter()
            .map(|a| match a {
                Action::SpawnSquad { count, .. } => u16::from(*count),
                _ => 0,
            })
            .sum();
        let (decision, verdicts) = self.decide(source, reply, &trigger, at, &obs);
        let plan = self.plan().plan.clone();
        let now = json!({
            "tick": obs.tick,
            "phase": obs.phase,
            "wave": obs.wave,
            "pace": obs.pace.now,
            "actors_free": obs.budget.actors_free.saturating_sub(spawned),
            "threat_left": plan.threat_points.saturating_sub(self.threat_spent),
            "actions_left_10s": self
                .gate
                .tuning
                .actions_per_10s
                .saturating_sub(self.applied_ts.len().min(255) as u8),
        });
        Ok(json!({ "decision": decision, "verdicts": verdicts, "now": now }))
    }

    /// Tells the API thread which places are open.
    fn share_open(&self) {
        lock(&self.shared).open = self.gate.open_ids().map(str::to_owned).collect();
    }

    /// The Director's own `director.terrain` with `apply`: the gate's clear
    /// and cell checks against the latest observation, then the build. One
    /// `place` row says how it went.
    fn terrain(&mut self, spec: terrain::Spec, prefix: String) -> Result<Value, Fail> {
        if self.mode == Mode::Off {
            return Err(Fail::Game(
                "this run only watches (source off): start one with policy".to_owned(),
            ));
        }
        let obs = self
            .obs
            .clone()
            .ok_or_else(|| Fail::Game("the run has no observation yet".to_owned()))?;
        let cells = spec.cells.len();
        let row = |verdict, reason: &str| {
            Row::Place(PlaceRow {
                id: prefix.clone(),
                cells,
                source: Source::Rush,
                verdict,
                reason: clip(reason, 120),
            })
        };
        if let Err((_, why)) = self.gate.terrain_check(&obs, &spec) {
            self.put(row(VerdictKind::Refused, &why));
            return Err(Fail::Game(clip(&why, 120)));
        }
        let out = if self.dry_run {
            terrain::run(None, &spec, &prefix)
        } else {
            terrain::run(Some(&mut *self.link), &spec, &prefix)
        };
        match out {
            Ok(v) => {
                self.gate.note_open(&prefix, cells);
                self.share_open();
                self.put(row(VerdictKind::Ok, ""));
                Ok(v)
            }
            Err(Fail::Invalid(e) | Fail::Game(e)) => {
                self.put(row(VerdictKind::Refused, &e));
                Err(Fail::Game(e))
            }
        }
    }

    /// Writes the `Score` row and answers `director.stop`.
    fn finish(&mut self) -> Value {
        lock(&self.shared).snapshot.state = State::Stopping;
        let score = score_of(&self.rows);
        self.put(Row::Score(score.clone()));
        let out = json!({
            "run": self.run,
            "seconds": score.seconds,
            "decisions": self.next_decision,
            "applied": self.applied_n,
            "turns": self.meter.turns,
            "score": score,
        });
        let mut s = lock(&self.shared);
        s.snapshot = Snapshot::default();
        s.meter = self.meter.clone();
        out
    }
}

/// `text` cut to at most `max` bytes on a character boundary.
fn clip(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

fn target(t: &[f32; 5], wave: u8) -> f32 {
    t[usize::from(wave).min(4)]
}

fn work(mut core: Core, cmds: Receiver<Cmd>, period: Duration) {
    let mut n: u64 = 0;
    let mut next = Instant::now();
    let mut last_step = Instant::now();
    let mut step_ms: u64 = 0;
    loop {
        match cmds.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Cmd::Stop { reply }) => {
                let out = core.finish();
                let _ = reply.send(out);
                return;
            }
            Ok(Cmd::Act {
                run,
                actions,
                why,
                source,
                reply,
            }) => {
                // The part of the second gone, on the run's clock.
                let frac = (last_step.elapsed().as_secs_f64() / period.as_secs_f64().max(1e-9))
                    .clamp(0.0, 0.999);
                core.clock_ms = step_ms + (frac * 1000.0) as u64;
                let _ = reply.send(core.act(run, actions, why, source));
            }
            Ok(Cmd::Terrain {
                spec,
                prefix,
                reply,
            }) => {
                let _ = reply.send(core.terrain(spec, prefix));
            }
            Err(RecvTimeoutError::Timeout) => {
                next += period;
                last_step = Instant::now();
                step_ms = n * 1000;
                let _ = core.step(step_ms);
                n += 1;
                if core.errors >= MAX_ERRORS {
                    core.finish();
                    return;
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                core.finish();
                return;
            }
        }
    }
}
