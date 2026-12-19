//! One watching Director per Incursion game. The game loop never waits on
//! Rush. An accepted plan builds off-map and stays replaceable until the
//! current location releases its exit. Only the game worker publishes it.

use studio_director::director::live::{creative, gate, place, watch};
mod brain;
mod config;
mod play;

use super::obs::{ClientLink, Game, Shutdown};
pub use brain::{Brain, BrainFactory, BrainSource, Fixture, Scripted};
pub use config::{Config, Force};
pub use gate::MenuOptions;
use gate::{Gate, Plan};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::Write,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

pub use place::neural::Preferences;
pub use place::survey;

pub fn compose(p: &Value) -> Result<Value, String> {
    creative::compose(p)
}

pub fn check(training: Option<Preferences>) -> Result<Value, String> {
    let opening = place::canyon()?;
    if let Some(preferences) = training {
        return place::sweep(&opening, preferences);
    }
    let plan = Plan::default();
    let spare = place::build(1, &plan.design)?;
    let neural = place::neural::inspect(&spare, None)?;
    Ok(
        json!({"canyon":opening.report, "fallback":spare.report, "plan":plan,
              "max_destinations":place::MAX_INDEX,"neural":neural}),
    )
}

/// The same checked, world-space payload used by expedition::publish,
/// without the upload, gate removals or any run state.
pub fn geometry(
    index: u32,
    design: Option<&Value>,
    model: Option<&Value>,
) -> Result<Value, String> {
    if index == 0 && model.is_some() {
        return Err("only destinations accept a model".into());
    }
    let place = match (index, design) {
        (0, None) => place::canyon()?,
        (_, Some(value)) if !value.is_object() => return Err("design must be an object".into()),
        (_, design) => {
            let design = design
                .cloned()
                .map(serde_json::from_value::<place::Design>)
                .transpose()
                .map_err(|e| format!("design: {e}"))?
                .unwrap_or_default();
            if index == 0 { place::opening(design)? } else { place::build(index, &design)? }
        }
    };
    let patches: Vec<_> = place.patches.iter().map(|patch| patch.wire()).collect();
    let mut reply = json!({"report":place.report, "patches":patches, "instances":place.instances});
    if index != 0 {
        reply["neural"] = place::neural::inspect(&place, model)?;
    }
    Ok(reply)
}

type Shared = Arc<Mutex<State>>;

/// Receives each acknowledged action the player can rate (direct play's votes).
pub type ActionSink = Arc<dyn Fn(&Value) + Send + Sync>;

// Calls are serviced at game boundaries. A cold frame can be much longer
// than the ordinary Studio client's ten-second read timeout.
const GAME_REPLY_TIMEOUT: Duration = Duration::from_secs(45);
// Leave time for direct play's seven-second drain and final status (companion.rs).
const STOP_GRACE: Duration = Duration::from_secs(5);

struct State {
    phase: &'static str,
    info: Value,
    observation: Value,
    gate: Gate,
    session_open: bool,
    trace: File,
    started: Instant,
    stop_timer: Option<mpsc::Sender<()>>,
    action_sink: Option<ActionSink>,
    // A one-element mailbox. If session start or send is slow, replace the
    // unsent sample with the latest, never queue a backlog of stale pushes.
    push: Option<Value>,
}

impl State {
    fn new(config: &Config) -> Result<Self, String> {
        fs::create_dir_all(&config.dir).map_err(|e| e.to_string())?;
        let path = config.dir.join("incursion.jsonl");
        let trace = File::create_new(&path).map_err(|e| e.to_string())?;
        let mut info = json!({"run":config.run_id, "trace":path, "observe_only":config.observe_only,
            "mode":config.mode(), "traversal":config.traversal && !config.native,
            "native":config.native,
            "source":config.source()});
        if let Some(seed) = config.neural_seed {
            info["seed"] = json!(seed);
        }
        if config.menu != MenuOptions::default() {
            info["menu"] = json!(config.menu);
        }
        let mut state = Self {
            phase: "starting",
            info,
            observation: Value::Null,
            gate: Gate::default(),
            session_open: false,
            trace,
            started: Instant::now(),
            stop_timer: None,
            action_sink: None,
            push: None,
        };
        state.record(json!({"kind":"run","version":1,"config":state.info}));
        Ok(state)
    }

    fn active(&self) -> bool {
        matches!(self.phase, "starting" | "playing" | "observing")
    }

    fn accepts_session(&self) -> bool {
        self.session_open && matches!(self.phase, "observing" | "playing")
    }

    fn close_session(&mut self, error: Option<String>) {
        self.session_open = false;
        if let Some(decision) = self.gate.queued.take_if(|d| d.source == "rush") {
            self.record(
                json!({"kind":"cancel","source":"rush","decision":decision.id,
                "reason":"session ended before the next game sample"}),
            );
        }
        if let Some(error) = error {
            self.info["brain_error"] = json!(error);
            self.record(json!({"kind":"disconnect","error":error}));
        }
    }

    fn record(&mut self, mut row: Value) {
        row["elapsed_ms"] = json!(self.started.elapsed().as_millis() as u64);
        // Once the world is live, a full disk must not close an earned exit.
        if self.info["trace_error"].is_null()
            && let Err(error) = writeln!(self.trace, "{row}")
        {
            self.info["trace_error"] = json!(error.to_string());
        }
        if let Some(send) = self.action_sink.clone()
            && let Some(action) = visible_action(&self.info, &row)
        {
            send(&action);
        }
    }

    fn act(&mut self, source: &'static str, input: Value) -> Result<Value, String> {
        // An accepted socket or a request already past API admission can
        // outlive the session. Recheck under the same lock as submission.
        if source == "rush" && !self.accepts_session() {
            return Err("The Incursion Director session is closed".into());
        }
        if !matches!(self.phase, "observing" | "playing") {
            return Err("Incursion is not taking decisions".into());
        }
        let decision = self.gate.submit(source, &input, &self.observation);
        self.record(
            json!({"kind":"decision", "source":source, "tick":self.observation["tick"],
            "decision":decision.as_ref().ok(), "error":decision.as_ref().err(), "request":input}),
        );
        Ok(
            json!({"queued":true,"decision":decision?, "observation":input["observation"],
            "revision":input["revision"]}),
        )
    }

    fn finish(&mut self, result: Result<(), String>) {
        self.phase = match result {
            Ok(()) if self.phase == "stopping" => "stopped",
            Ok(()) => "completed",
            Err(error) => {
                self.info["error"] = json!(error);
                "failed"
            }
        };
        self.record(json!({"kind":"end","state":self.phase,"error":self.info["error"]}));
    }

    fn status(&self) -> Value {
        let mut status = self.info.clone();
        if let Some(obs) = self.observation.as_object() {
            status.as_object_mut().unwrap().extend(obs.clone());
        }
        status["state"] = json!(self.phase);
        status
    }
}

// Keep the socket open for an outstanding commit and native retirement.
// On completion dropping the sender disarms the timer, even during grace.
// Shutdown only breaks local I/O. It cannot revoke a submitted host edit.
fn watch_stop(rx: mpsc::Receiver<()>, socket: Shutdown, grace: Duration) {
    if rx.recv().is_ok() && matches!(rx.recv_timeout(grace), Err(mpsc::RecvTimeoutError::Timeout)) {
        socket.shutdown();
    }
}

fn with_game(
    game: &Game,
    task: &Shared,
    run: impl FnOnce(ClientLink) -> Result<(), String>,
) -> Result<(), String> {
    let (mut link, socket) = ClientLink::incursion(game, GAME_REPLY_TIMEOUT)?;
    let (tx, rx) = mpsc::channel();
    {
        let mut state = task.lock().unwrap();
        if !state.active() {
            return Ok(());
        }
        state.stop_timer = Some(tx);
    }
    let timer = thread::Builder::new()
        .name("incursion-stop".into())
        .spawn(move || watch_stop(rx, socket, STOP_GRACE))
        .map_err(|e| e.to_string())?;
    let result = link.discover().and_then(|()| {
        if task.lock().unwrap().active() {
            run(link)
        } else {
            Ok(())
        }
    });
    task.lock().unwrap().stop_timer.take();
    let _ = timer.join();
    result
}

// Only acknowledged actions the player can judge. Never expose a proposal
// or pending destination. The trace supplies the full plan via run and tick.
fn visible_action(info: &Value, row: &Value) -> Option<Value> {
    let (kind, index) = match row["kind"].as_str()? {
        "canyon" => ("canyon", 0),
        "reveal" => ("reveal", row["index"].as_u64()?),
        // Feedback labels the physical destination. The tick and elapsed
        // time keep a new challenge distinct from the original visit.
        "revisit" => ("reveal", row["site"].as_u64()?),
        "apply" if row["result"]["action"] == "redirect" && row["error"].is_null() => {
            ("redirect", info["index"].as_u64()?)
        }
        _ => return None,
    };
    Some(json!({
        "run":info["run"], "kind":kind, "index":index, "tick":row["tick"],
        "elapsed_ms":row["elapsed_ms"], "decision":row["decision"], "seed":info["seed"]
    }))
}

#[derive(Default)]
pub struct Handle {
    state: Option<Shared>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Handle {
    pub fn running(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }

    pub fn session_run_id(&self) -> Option<String> {
        let state = self.state.as_ref()?.lock().ok()?;
        if !self.running() || !state.accepts_session() {
            return None;
        }
        state.info["run"].as_str().map(str::to_owned)
    }

    pub fn start(&mut self, game: impl Into<Game>, config: Config) -> Result<Value, String> {
        self.start_with_actions(game, config, None)
    }

    /// Direct play supplies a local sink for the action the player can rate.
    pub fn start_with_actions(
        &mut self,
        game: impl Into<Game>,
        config: Config,
        action_sink: Option<ActionSink>,
    ) -> Result<Value, String> {
        if config.native
            && (config.neural_seed.is_none()
                || !config.traversal
                || config.observe_only
                || config.scripted)
        {
            return Err("Native Incursion needs a seeded neural run without the bot pilot".into());
        }
        if self.running() {
            return Err("An Incursion run is still active".into());
        }
        let game = game.into();
        let mut initial = State::new(&config)?;
        initial.action_sink = action_sink;
        let state = Arc::new(Mutex::new(initial));
        let task = state.clone();
        let worker = thread::Builder::new()
            .name("incursion".into())
            .spawn(move || {
                let result = with_game(&game, &task, |mut link| {
                    let (tx, rx) = mpsc::sync_channel(1);
                    // Neural proposals run on the game worker with its current sample.
                    // Never start a conversation or a listener for this source.
                    if config.neural_seed.is_some() {
                        return play::drive(&mut link, &task, &config, tx, Some(&game));
                    }
                    let ai = task.clone();
                    let session = config.clone();
                    let worker = thread::Builder::new()
                        .name("incursion-rush".into())
                        .spawn(move || send_observations(&ai, session, rx))
                        .map_err(|e| e.to_string())?;
                    let result = play::drive(&mut link, &task, &config, tx, None);
                    // No further game writes. Wait for this session to drop its
                    // scoped listener before a new run can acquire the same game.
                    let _ = worker.join();
                    result
                });
                task.lock().unwrap().finish(result);
            })
            .map_err(|e| e.to_string())?;
        self.worker = Some(worker);
        self.state = Some(state);
        Ok(self.status())
    }

    pub fn stop(&self) -> Value {
        if let Some(state) = &self.state {
            let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
            if state.active() {
                state.phase = "stopping";
                if let Some(timer) = &state.stop_timer {
                    let _ = timer.send(());
                }
                state.close_session(None);
            }
        }
        self.status()
    }

    pub fn status(&self) -> Value {
        let Some(shared) = &self.state else {
            return json!({"state":"idle"});
        };
        let state = shared.lock().unwrap_or_else(|e| e.into_inner());
        let mut status = state.status();
        if !self.running() && (state.active() || state.phase == "stopping") {
            status["state"] = json!("failed");
            status["error"] = json!("Incursion worker exited unexpectedly");
        }
        status
    }

    pub fn observe(&self, from_session: bool) -> Value {
        self.state.as_ref().map_or(Value::Null, |state| {
            let state = state.lock().unwrap();
            if from_session && !state.accepts_session() {
                return Value::Null;
            }
            state.observation.clone()
        })
    }

    pub fn act(&self, input: Value) -> Result<Value, String> {
        self.state
            .as_ref()
            .ok_or("no Incursion run")?
            .lock()
            .unwrap()
            .act("owner", input)
    }

    pub fn act_session(&self, input: Value) -> Result<Value, String> {
        self.state
            .as_ref()
            .ok_or("no Incursion run")?
            .lock()
            .unwrap()
            .act("rush", input)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

// The first wakeup follows a validated game sample. A failed connection
// never starts a paid conversation. Every later wakeup is non-blocking.
fn send_observations(shared: &Shared, config: Config, rx: mpsc::Receiver<()>) {
    if rx.recv().is_err() || !shared.lock().unwrap().active() {
        return;
    }
    match brain::start(&config) {
        Ok(brain) => run_session(shared, rx, brain),
        Err(error) => shared.lock().unwrap().close_session(Some(error)),
    }
}

fn run_session(shared: &Shared, rx: mpsc::Receiver<()>, mut brain: Box<dyn Brain>) {
    {
        let mut state = shared.lock().unwrap();
        if !state.active() {
            return;
        }
        state.session_open = state.info["source"] == "rush";
        let session = brain.session();
        state.info["session"] = json!(session);
        state.record(json!({"kind":"session","session":session}));
    }
    let result = pump_session(shared, rx, brain.as_mut());
    // Revoke the socket and pending decision atomically. Rush stop and
    // watcher join can block, so drop the brain only after unlocking.
    shared.lock().unwrap().close_session(result.err());
    drop(brain);
}

fn pump_session(
    shared: &Shared,
    rx: mpsc::Receiver<()>,
    brain: &mut dyn Brain,
) -> Result<(), String> {
    loop {
        let next = {
            let mut state = shared.lock().unwrap();
            if !state.active() {
                break;
            }
            // Keep only one pending wakeup while the session is busy. A
            // revision may have landed since it fired, so send the latest
            // stamped observation, never an earlier view of the same place.
            (brain.ready() && state.push.take().is_some()).then(|| state.observation.clone())
        };
        if let Some(obs) = next {
            brain.push(&obs)?;
            let mut state = shared.lock().unwrap();
            state
                .record(json!({"kind":"push","observation":obs["observation"],"tick":obs["tick"]}));
            if let Some(input) = brain.take_scripted() {
                let _ = state.act("scripted", input);
            }
        }
        if let Err(mpsc::RecvTimeoutError::Disconnected) = rx.recv_timeout(Duration::from_secs(1)) {
            break;
        }
        brain.poll()?;
    }
    Ok(())
}


/// A playing run with an open session, for a host's own brain tests
/// (Studio's Rush session). Not for production use.
#[doc(hidden)]
pub struct TestSession(Shared);

impl TestSession {
    pub fn playing(config: &Config, observation: Value) -> Result<Self, String> {
        let mut state = State::new(config)?;
        state.phase = "playing";
        state.session_open = true;
        state.observation = observation;
        Ok(Self(Arc::new(Mutex::new(state))))
    }

    /// The gate sees observation `id` at `tick`, planning allowed.
    pub fn observe(&self, id: u64, revision: u64, tick: u64) {
        self.0.lock().unwrap().gate.observe(id, revision, tick, None, true, false);
    }

    pub fn act(&self, source: &'static str, input: Value) -> Result<Value, String> {
        self.0.lock().unwrap().act(source, input)
    }

    /// Runs `brain` as the session; each send on the sender is a wakeup.
    pub fn run(&self, brain: Box<dyn Brain>) -> (Handle, mpsc::Sender<()>) {
        let (wake, rx) = mpsc::channel();
        let task = self.0.clone();
        let handle = Handle {
            state: Some(self.0.clone()),
            worker: Some(thread::spawn(move || run_session(&task, rx, brain))),
        };
        (handle, wake)
    }

    /// `None` while another thread holds the run's lock; else the
    /// recorded brain error and the queued decision's source.
    pub fn try_peek(&self) -> Option<(Option<String>, Option<String>)> {
        let state = self.0.try_lock().ok()?;
        let error = state.info["brain_error"].as_str().map(str::to_owned);
        Some((error, state.gate.queued.as_ref().map(|d| d.source.to_string())))
    }

    pub fn queued_source(&self) -> Option<String> {
        self.0.lock().unwrap().gate.queued.as_ref().map(|d| d.source.to_string())
    }
}

#[cfg(test)]
mod tests;
