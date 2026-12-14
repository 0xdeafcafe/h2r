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

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agent_proto::Endpoint;
use agent_proto::firefight::{Kit, Role, State as FfState, method as ff};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::actions::{Action, Reply, Source};
use super::brain::{Brain, BrainError, BrainEvent, Push, PushKind};
use super::gate::apply::confirm;
use super::gate::{Applied, Catalogue as GateCatalogue, Gate, GateTuning, Verdict, VerdictKind};
use super::obs::{
    Builder, Catalogue as KitCatalogue, ClientLink, GameLink, Inputs, LastAction, Obs, PaceTuning,
};
use super::plan::{self, Plan};
use super::policy::{Policy, Triggers};
use super::trace::{
    ApplyRow, DecisionRow, FallbackRow, GateRow, PlanRow, PushRow, Row, RunRow, TurnRow, WindowRow,
    Windows, Writer, run_id, score_of,
};

#[cfg(test)]
mod tests;

/// Seconds a turn may last before the loop writes a fallback.
const TURN_TIMEOUT_S: u32 = 30;
/// The most a turn's last words keep in its `TurnRow`.
const TURN_REPLY_BYTES: usize = 300;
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
/// a scripted [`Brain`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Off,
    Policy,
    Scripted,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        Some(match s {
            "off" => Mode::Off,
            "policy" => Mode::Policy,
            "scripted" => Mode::Scripted,
            _ => return None,
        })
    }

    /// The trace's source: a scripted brain stands where the model will.
    pub fn source(self) -> Source {
        match self {
            Mode::Off => Source::Off,
            Mode::Policy => Source::Policy,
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
        actions: Vec<Action>,
        why: Option<String>,
        reply: Sender<Result<Value, String>>,
    },
}

/// What a run has used and how it went.
#[derive(Clone, Debug, Default)]
pub struct Meter {
    pub pushes: u32,
    pub turns: u32,
    pub max_turns: u16,
    /// Length of each turn that ended.
    pub turn_ms: Vec<u32>,
    pub stale: u32,
    pub refused: u32,
    pub fallbacks: u32,
}

impl Meter {
    fn percentile(&self, p: usize) -> u32 {
        let mut v = self.turn_ms.clone();
        v.sort_unstable();
        match v.len() {
            0 => 0,
            n => v[(n - 1) * p / 100],
        }
    }

    /// Pushes left of `max_turns`.
    pub fn turns_left(&self) -> u16 {
        u32::from(self.max_turns)
            .saturating_sub(self.pushes)
            .min(u32::from(u16::MAX)) as u16
    }

    // slice 11: the rest of section 4's meter (mid_turn, skipped, acts,
    // ok, clipped, waits, approvals, denials, interrupts, act_ms_*,
    // cadence_s, slow).
    pub fn to_json(&self) -> Value {
        json!({
            "pushes": self.pushes, "turns": self.turns, "turns_left": self.turns_left(),
            "turn_ms_p50": self.percentile(50), "turn_ms_p95": self.percentile(95),
            "stale": self.stale, "refused": self.refused, "fallbacks": self.fallbacks,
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
}

#[derive(Debug)]
struct Worker {
    cmds: Sender<Cmd>,
    join: JoinHandle<()>,
    brain: Option<JoinHandle<()>>,
}

/// The app's hold on the Director: idle until a run starts.
#[derive(Debug, Default)]
pub struct Handle {
    shared: Arc<Mutex<Shared>>,
    worker: Option<Worker>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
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
        self.reap()?;
        let link = ClientLink::connect(endpoint)?;
        self.start_with(Box::new(link), opts, brain, dir)
    }

    pub(crate) fn start_with(
        &mut self,
        link: Box<dyn GameLink + Send>,
        opts: StartOpts,
        brain: Option<Box<dyn Brain>>,
        dir: PathBuf,
    ) -> Result<Value, String> {
        self.reap()?;
        let (ask_tx, ask_rx) = mpsc::channel::<Push>();
        let (ans_tx, ans_rx) = mpsc::channel();
        let scripted = opts.mode == Mode::Scripted && brain.is_some();
        let period = opts.period;
        let (core, started) = prepare(
            link,
            &opts,
            &dir,
            Arc::clone(&self.shared),
            scripted.then_some(ask_tx),
            ans_rx,
        )?;
        let brain_join = match brain {
            Some(mut b) if scripted => Some(
                thread::Builder::new()
                    .name("director-brain".into())
                    .spawn(move || {
                        loop {
                            match ask_rx.recv_timeout(Duration::from_millis(50)) {
                                Ok(p) => {
                                    if let Err(e) = b.push(&p)
                                        && ans_tx.send(Err(e)).is_err()
                                    {
                                        break;
                                    }
                                }
                                Err(RecvTimeoutError::Timeout) => {}
                                Err(RecvTimeoutError::Disconnected) => break,
                            }
                            let events = b.poll();
                            if !events.is_empty() && ans_tx.send(Ok(events)).is_err() {
                                break;
                            }
                        }
                        b.stop();
                    })
                    .map_err(|e| format!("starting the brain thread: {e}"))?,
            ),
            _ => None,
        };
        let (cmds, cmd_rx) = mpsc::channel();
        let join = thread::Builder::new()
            .name("director".into())
            .spawn(move || work(core, cmd_rx, period))
            .map_err(|e| format!("starting the director thread: {e}"))?;
        self.worker = Some(Worker {
            cmds,
            join,
            brain: brain_join,
        });
        Ok(started)
    }

    /// Joins a run that ended by itself; refuses when one is on.
    fn reap(&mut self) -> Result<(), String> {
        if lock(&self.shared).snapshot.state != State::Idle {
            return Err("a run is already on (director.stop ends it)".to_owned());
        }
        if let Some(w) = self.worker.take() {
            let _ = w.join.join();
            if let Some(b) = w.brain {
                let _ = b.join();
            }
        }
        Ok(())
    }

    /// Ends the run and joins its threads: `{run, seconds, decisions,
    /// applied, turns, score}`.
    pub fn stop(&mut self) -> Result<Value, String> {
        let w = self.worker.take().ok_or("no run is on")?;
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
        drop(w.cmds);
        let _ = w.join.join();
        if let Some(b) = w.brain {
            let _ = b.join();
        }
        out
    }

    /// Sends actions through the gate as a manual decision.
    pub fn act(&self, actions: Vec<Action>, why: Option<String>) -> Result<Value, String> {
        let w = self.worker.as_ref().ok_or("no run is on")?;
        let (tx, rx) = mpsc::channel();
        w.cmds
            .send(Cmd::Act {
                actions,
                why,
                reply: tx,
            })
            .map_err(|_| "the run has ended".to_owned())?;
        rx.recv_timeout(Duration::from_secs(10))
            .map_err(|_| "the run did not answer in time".to_owned())?
    }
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
    asks: Option<Sender<Push>>,
    answers: Answers,
) -> Result<(Core, Value), String> {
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
    let gate_catalogue = GateCatalogue {
        classes: catalogue.classes.values().cloned().collect(),
        zones: catalogue.zones.iter().map(|(id, _)| *id).collect(),
        max_count: MAX_COUNT,
        max_tier: MAX_TIER,
    };
    let (unix, salt) = unix_now();
    let run = run_id(unix, salt);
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
        // slice 10: the Rush session's id and the first message's digest.
        session: None,
        first_sha256: None,
        catalogue_sha256: crate::ai::cache::sha256_hex(format!("{catalogue:?}").as_bytes()),
        players,
        difficulty: None,
        max_turns: opts.max_turns,
        cadence_s: opts.cadence_s,
        tuning: json!({"pace": PaceTuning::default(), "gate": GateTuning::default()}),
        film: None,
    };
    let writer = Writer::create(dir, &row).map_err(|e| format!("creating the run file: {e}"))?;
    let started = json!({
        "run": run,
        "trace": writer.path().display().to_string(),
        "source": opts.mode,
        "plan": plans[named.unwrap_or(0)].plan.id,
        "catalogue": {
            "zones": catalogue.zones.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            "classes": catalogue.classes.values().cloned().collect::<Vec<_>>(),
        },
    });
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
        max_turns: opts.max_turns,
        cadence_s: opts.cadence_s,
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
            ..Meter::default()
        },
        next_decision: 0,
        push_seq: 0,
        in_flight: None,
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
    core.publish_start(&first, &opts.mode);
    Ok((core, started))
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
    max_turns: u16,
    cadence_s: u16,
    dry_run: bool,
    /// The scenario squad of each kit slot.
    slot_squads: Vec<Option<u16>>,
    shared: Arc<Mutex<Shared>>,
    asks: Option<Sender<Push>>,
    answers: Answers,
    run: String,
    policy: Policy,
    triggers: Triggers,
    windows: Windows,
    meter: Meter,
    next_decision: u32,
    push_seq: u32,
    /// `(push id, second pushed)` of the turn under way.
    in_flight: Option<(u32, u32)>,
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
    fn publish_start(&mut self, plan: &str, mode: &Mode) {
        let mut s = lock(&self.shared);
        s.snapshot = Snapshot {
            state: if *mode == Mode::Off {
                State::Watching
            } else {
                State::Running
            },
            source: Some(*mode),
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

    /// Push to the brain when a trigger fired, no turn is under way and
    /// the run has turns left.
    fn maybe_ask(&mut self, obs: &Obs) {
        let Some(tx) = self.asks.clone() else { return };
        let Some(trigger) = self.triggers.check(obs, self.cadence_s) else {
            return;
        };
        if self.in_flight.is_some() {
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
        // slice 10: `brain::text::push_text` builds the text the model reads.
        let text = serde_json::to_string(obs).unwrap_or_default();
        let row = PushRow {
            id,
            tick: obs.tick,
            sent_ms: u64::from(obs.t) * 1000,
            trigger: trigger.to_owned(),
            mid_turn: false,
            bytes: text.len().min(u32::MAX as usize) as u32,
            text_sha256: crate::ai::cache::sha256_hex(text.as_bytes()),
        };
        let push = Push {
            id,
            tick: obs.tick,
            kind: PushKind::Obs,
            text,
        };
        if tx.send(push).is_ok() {
            self.meter.pushes += 1;
            self.in_flight = Some((id, obs.t));
            self.put(Row::Push(row));
            lock(&self.shared).meter = self.meter.clone();
        } else {
            self.fallback("session_gone", Some(id), obs.tick);
        }
    }

    fn take_answers(&mut self, obs: &Obs) {
        while let Ok(result) = self.answers.try_recv() {
            match result {
                Ok(events) => {
                    for event in events {
                        match event {
                            BrainEvent::TurnEnded { reply } => self.end_turn(obs, reply, false),
                            // slice 10: counted into the turn's approvals and denials.
                            BrainEvent::Approved { .. } | BrainEvent::Denied { .. } => {}
                            BrainEvent::Gone => {
                                let push = self.in_flight.take().map(|(i, _)| i);
                                self.fallback("session_gone", push, obs.tick);
                            }
                        }
                    }
                }
                Err(e) => {
                    let push = self.in_flight.take().map(|(i, _)| i);
                    self.fallback(&e.why(), push, obs.tick);
                }
            }
        }
        if let Some((id, since)) = self.in_flight
            && obs.t > since + TURN_TIMEOUT_S
        {
            // slice 10: interrupt the session; the next trigger pushes.
            self.end_turn(obs, String::new(), true);
            self.fallback("turn_timeout", Some(id), obs.tick);
        }
    }

    /// The turn under way ended: one `Turn` row.
    fn end_turn(&mut self, obs: &Obs, reply: String, interrupted: bool) {
        let Some((push, since)) = self.in_flight.take() else {
            return;
        };
        let length_ms = obs.t.saturating_sub(since).saturating_mul(1000);
        self.meter.turns += 1;
        self.meter.turn_ms.push(length_ms);
        let mut end = reply.len().min(TURN_REPLY_BYTES);
        while !reply.is_char_boundary(end) {
            end -= 1;
        }
        self.put(Row::Turn(TurnRow {
            push,
            ended_ms: u64::from(obs.t) * 1000,
            length_ms,
            // slice 10: the calls, approvals and denials of the turn.
            acts: 0,
            approvals: 0,
            denials: 0,
            reply: reply[..end].to_owned(),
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
        // `(push id, obs tick, second pushed)`: slice 10 passes it for a
        // call of the session.
        push: Option<(u32, u64, u32)>,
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
            asked_ms: push.map_or(u64::from(obs.t) * 1000, |p| u64::from(p.2) * 1000),
            replied_ms: u64::from(obs.t) * 1000,
            latency_ms: push.map_or(0, |p| obs.t.saturating_sub(p.2).saturating_mul(1000)),
            trigger: trigger.to_owned(),
            reply: reply.clone(),
        };
        self.put(Row::Decision(row.clone()));
        self.put(Row::Gate(GateRow {
            decision: id,
            verdicts: verdicts.clone(),
        }));
        let mut applies = Vec::new();
        for v in &verdicts {
            match v.kind {
                VerdictKind::Stale => self.meter.stale += 1,
                VerdictKind::Refused => self.meter.refused += 1,
                _ => {}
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

    /// `director.act`: actions through the gate, source manual.
    fn act(&mut self, actions: Vec<Action>, why: Option<String>) -> Result<Value, String> {
        if self.mode == Mode::Off {
            return Err("this run only watches (source off): start one with policy".to_owned());
        }
        let obs = self.obs.clone().ok_or("the run has no observation yet")?;
        let reply = Reply {
            based_on_tick: obs.tick,
            plan: obs.plan.clone(),
            actions,
            why: why.unwrap_or_else(|| "manual".to_owned()),
        };
        let (decision, verdicts) = self.decide(Source::Manual, reply, "manual", None, &obs);
        Ok(json!({ "decision": decision, "verdicts": verdicts }))
    }

    /// Writes the `Score` row and answers `director.stop`.
    fn finish(&mut self) -> Value {
        lock(&self.shared).snapshot.state = State::Stopping;
        let mut score = score_of(&self.rows);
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

fn target(t: &[f32; 5], wave: u8) -> f32 {
    t[usize::from(wave).min(4)]
}

fn work(mut core: Core, cmds: Receiver<Cmd>, period: Duration) {
    let mut n: u64 = 0;
    let mut next = Instant::now();
    loop {
        match cmds.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Cmd::Stop { reply }) => {
                let out = core.finish();
                let _ = reply.send(out);
                return;
            }
            Ok(Cmd::Act {
                actions,
                why,
                reply,
            }) => {
                let _ = reply.send(core.act(actions, why));
            }
            Err(RecvTimeoutError::Timeout) => {
                next += period;
                let _ = core.step(n * 1000);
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
