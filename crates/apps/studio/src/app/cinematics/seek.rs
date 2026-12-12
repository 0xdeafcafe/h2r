//! Seek in the game (docs/apps/studio/cinematics.md, "Seek in the game"):
//! the playhead moves a cutscene in Studio's own held game to any tick,
//! forwards or back, and Stop puts the game back as it was.
//!
//! The game holds its simulation and runs a cutscene's ticks in bursts
//! (`cinematic.seek`, `agent::cinematic::scrub`). Machine snapshots are
//! Studio's to ask for, one `state.save` or `state.load` a call
//! (`agent::exec::snap`), so this module is the plan:
//!
//! ```text
//!  first seek   state.save start ── cinematic.seek {tick} ── poll ── land
//!  forward      cinematic.seek {tick, from: here}        (no load)
//!  backward     state.load the nearest checkpoint ≤ tick ── cinematic.seek {from: its tick}
//!  on the way   a state.save every INTERVAL ticks, at most MAX_CHECKPOINTS kept
//!  Stop         state.load start ── cinematic.restore ── state.drop each
//! ```
//!
//! [`plan`], [`stops`] and [`evict`] are the choices, pure; [`Session`] is
//! the calls, over a [`Game`] a test can fake; [`Driver`] runs a session on
//! a thread so a drag never waits on the game, with the debounce.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use agent_proto::cinematic::{self as wire, Scrub};
use agent_proto::state::method as state;
use agent_proto::{CallError, Client, Endpoint};
use serde_json::{Value, json};

use crate::play::mode_switch::Stance;

/// Ticks between the checkpoints a forward run leaves (5 seconds).
pub const INTERVAL: u32 = 150;
/// Checkpoints kept besides the start: each is a whole machine snapshot.
pub const MAX_CHECKPOINTS: usize = 6;
/// A drag's live seeks are at least this far apart (about three a second).
pub const LIVE_EVERY: Duration = Duration::from_millis(330);
/// How long one job may take: a long run and the snapshots it leaves.
pub const JOB_TIMEOUT: Duration = Duration::from_secs(120);
/// The ticks `state.save` and `state.load` may wait for a quiet boundary.
const SNAP_TICKS: u64 = 300;

/// A snapshot of the game held at a cutscene tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    pub tick: u32,
    /// The snapshot's name in the game's store.
    pub state: String,
}

/// Where a seek begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The machine as it is: no load.
    Here,
    /// `state.load` this checkpoint (an index into the list, 0 the start).
    Checkpoint(usize),
}

/// What a seek does first and how many ticks it then runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub origin: Origin,
    /// The cutscene tick the machine is at once the origin is in place.
    pub from: u32,
    /// Ticks from there to the target.
    pub run: u32,
}

/// The cheapest way to `target`: the latest of the machine where it is
/// (`here`, if it is not past the target) and the checkpoints at or before
/// it (`ticks`, ascending, the start first). A tie keeps the machine where
/// it is, which costs no load.
pub fn plan(here: Option<u32>, target: u32, ticks: &[u32]) -> Plan {
    let best = ticks
        .iter()
        .enumerate()
        .rev()
        .find(|(_, t)| **t <= target)
        .map_or((0, 0), |(i, t)| (i, *t));
    match here {
        Some(h) if h <= target && h >= best.1 => Plan { origin: Origin::Here, from: h, run: target - h },
        _ => Plan { origin: Origin::Checkpoint(best.0), from: best.1, run: target - best.1 },
    }
}

/// The ticks in `(from, to]` a checkpoint is wanted at: the multiples of
/// `interval` that `have` does not hold.
pub fn stops(from: u32, to: u32, have: &[u32], interval: u32) -> Vec<u32> {
    if interval == 0 || to <= from {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut at = (from / interval + 1) * interval;
    while at <= to {
        if !have.contains(&at) {
            out.push(at);
        }
        at += interval;
    }
    out
}

/// Keep at most `max` checkpoints besides the start (index 0): while there
/// are more, drop the one nearest its predecessor, which spreads what is
/// left over the cutscene. Returns the dropped.
pub fn evict(checkpoints: &mut Vec<Checkpoint>, max: usize) -> Vec<Checkpoint> {
    let mut gone = Vec::new();
    while checkpoints.len() > max + 1 {
        let (i, _) = (1..checkpoints.len())
            .map(|i| (i, checkpoints[i].tick - checkpoints[i - 1].tick))
            .min_by_key(|(_, gap)| *gap)
            .expect("more than one checkpoint");
        gone.push(checkpoints.remove(i));
    }
    gone
}

/// Why the playhead cannot seek the game, from the one stance Studio
/// publishes (`play::mode_switch::stance`): an owned, current, ready,
/// writable game that is unmounted (Edit) and not session-paused.
pub fn gate(stance: Stance) -> Result<(), String> {
    match stance {
        Stance::Edit => Ok(()),
        Stance::Foreign(why) => Err(format!(
            "seeking runs in Studio's own game: start it from the Game panel ({why})"
        )),
        Stance::Playing => Err("the game is playing: Stop it, so the simulation is held, and seek then".into()),
        Stance::SessionPaused => {
            Err("the game is paused: the call answers on its next tick (resume or step it)".into())
        }
    }
}

/// The game, as a session talks to it.
pub trait Game {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String>;
}

struct Link(Client);

impl Game for Link {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.0.call(method, params).map_err(|e| match e {
            CallError::Rpc(e) => format!("{method}: {}", e.message),
            e => format!("{method}: {e}"),
        })
    }
}

/// What a seek, pause, step or restore left.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub name: Option<String>,
    /// The cutscene tick the game is at.
    pub tick: u32,
    pub held: bool,
    /// The checkpoint the seek loaded, if it went back.
    pub loaded: Option<u32>,
    /// Ticks the seek ran.
    pub ran: u32,
    /// Checkpoints left behind on the way.
    pub saved: Vec<u32>,
    /// Checkpoints held now, the start included.
    pub checkpoints: usize,
    /// The game was put back as before the first seek.
    pub restored: bool,
}

impl Report {
    /// The line the panel shows.
    pub fn line(&self) -> String {
        let name = self.name.as_deref().unwrap_or("the cutscene");
        if self.restored {
            return format!("{name}: the game is back as it was before the seek");
        }
        let how = match (self.loaded, self.ran) {
            (Some(t), r) => format!(", from the checkpoint at tick {t}, {r} ticks run"),
            (None, 0) => String::new(),
            (None, r) => format!(", {r} ticks run"),
        };
        let held = if self.held { "held" } else { "running" };
        format!("{name} at tick {} in the game ({held}{how})", self.tick)
    }
}

static NEXT_SESSION: AtomicU32 = AtomicU32::new(1);

/// The scrub of one cutscene: the checkpoints taken and where the machine is.
pub struct Session {
    id: u32,
    name: Option<String>,
    checkpoints: Vec<Checkpoint>,
    /// The cutscene tick the machine is at; `None` when it is not known.
    here: Option<u32>,
    poll: Duration,
    timeout: Duration,
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

impl Session {
    pub fn new() -> Self {
        Session {
            id: NEXT_SESSION.fetch_add(1, Ordering::Relaxed),
            name: None,
            checkpoints: Vec::new(),
            here: None,
            poll: Duration::from_millis(20),
            timeout: JOB_TIMEOUT,
        }
    }

    /// The cutscene being scrubbed, once a seek began.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The checkpoints held, start first.
    pub fn checkpoints(&self) -> &[Checkpoint] {
        &self.checkpoints
    }

    fn state_name(&self, tick: u32) -> String {
        format!("studio-cine-{}-{}-{tick}", std::process::id(), self.id)
    }

    fn ticks(&self) -> Vec<u32> {
        self.checkpoints.iter().map(|c| c.tick).collect()
    }

    fn parse(v: Value) -> Result<Scrub, String> {
        serde_json::from_value(v).map_err(|e| format!("the game's scrub answer does not read: {e}"))
    }

    /// Poll until the burst is spent.
    fn settle(&self, g: &mut dyn Game, mut now: Scrub) -> Result<Scrub, String> {
        let start = Instant::now();
        while now.running {
            if start.elapsed() > self.timeout {
                return Err(format!("the game ran {} ticks of the seek and no more in {:?}", now.tick, self.timeout));
            }
            std::thread::sleep(self.poll);
            now = Self::parse(g.call(wire::SEEK, json!({}))?)?;
        }
        Ok(now)
    }

    fn save(&mut self, g: &mut dyn Game, tick: u32) -> Result<(), String> {
        let name = self.state_name(tick);
        g.call(state::SAVE, json!({"name": name, "replace": true, "max_ticks": SNAP_TICKS}))?;
        self.checkpoints.push(Checkpoint { tick, state: name });
        self.checkpoints.sort_by_key(|c| c.tick);
        self.checkpoints.dedup_by_key(|c| c.tick);
        for gone in evict(&mut self.checkpoints, MAX_CHECKPOINTS) {
            // A snapshot that will not drop is a file left in the cache.
            let _ = g.call(state::DROP, json!({"name": gone.state}));
        }
        Ok(())
    }

    /// The first seek: the game must be held; its state now is the start.
    fn begin(&mut self, g: &mut dyn Game, name: &str) -> Result<(), String> {
        self.forget(g);
        let mount = g.call(crate::play::SIM_MOUNT, json!({}))?;
        if mount["mounted"] != json!(false) {
            return Err("the simulation is running: Stop the game first, so it is held".into());
        }
        let start = self.state_name(0);
        g.call(state::SAVE, json!({"name": start, "replace": true, "max_ticks": SNAP_TICKS}))?;
        self.checkpoints = vec![Checkpoint { tick: 0, state: start }];
        self.name = Some(name.to_owned());
        self.here = Some(0);
        Ok(())
    }

    /// Run the game from cutscene tick `from` to `to`.
    fn run(&mut self, g: &mut dyn Game, name: &str, from: u32, to: u32) -> Result<Scrub, String> {
        let said = g.call(wire::SEEK, json!({"name": name, "tick": to, "from": from}))?;
        let landed = self.settle(g, Self::parse(said)?)?;
        if landed.tick != to {
            return Err(format!("the game stopped at tick {} of {to}", landed.tick));
        }
        self.here = Some(to);
        Ok(landed)
    }

    /// Land the cutscene `name` on `target`.
    pub fn seek(&mut self, g: &mut dyn Game, name: &str, target: u32) -> Result<Report, String> {
        if self.name.as_deref() != Some(name) || self.checkpoints.is_empty() {
            self.begin(g, name)?;
        }
        let result = self.seek_from(g, name, target);
        if result.is_err() {
            self.here = None;
        }
        result
    }

    fn seek_from(&mut self, g: &mut dyn Game, name: &str, target: u32) -> Result<Report, String> {
        let plan = plan(self.here, target, &self.ticks());
        let mut report = Report { ran: plan.run, ..Report::default() };
        if let Origin::Checkpoint(i) = plan.origin {
            let cp = self.checkpoints[i].clone();
            g.call(state::LOAD, json!({"name": cp.state, "max_ticks": SNAP_TICKS}))?;
            self.here = Some(cp.tick);
            report.loaded = Some(cp.tick);
        }
        let wanted = stops(plan.from, target, &self.ticks(), INTERVAL);
        let mut at = plan.from;
        let mut last = None;
        for stop in wanted.iter().copied().chain((wanted.last() != Some(&target)).then_some(target)) {
            last = Some(self.run(g, name, at, stop)?);
            at = stop;
            if wanted.contains(&stop) {
                self.save(g, stop)?;
                report.saved.push(stop);
            }
        }
        let landed = last.expect("at least the target is run");
        report.name = landed.name;
        report.tick = landed.tick;
        report.held = landed.held;
        report.checkpoints = self.checkpoints.len();
        Ok(report)
    }

    fn report(&self, scrub: Scrub) -> Report {
        Report {
            name: scrub.name.or_else(|| self.name.clone()),
            tick: scrub.tick,
            held: scrub.held,
            checkpoints: self.checkpoints.len(),
            ..Report::default()
        }
    }

    /// Hold the game (`on`) or run it in real time again.
    pub fn pause(&mut self, g: &mut dyn Game, on: bool) -> Result<Report, String> {
        let said = Self::parse(g.call(wire::PAUSE, json!({"on": on}))?)?;
        if !on {
            self.here = None;
        }
        Ok(self.report(said))
    }

    /// Run a held game `ticks` and hold again.
    pub fn step(&mut self, g: &mut dyn Game, ticks: u32) -> Result<Report, String> {
        let said = Self::parse(g.call(wire::STEP, json!({"ticks": ticks}))?)?;
        let landed = self.settle(g, said)?;
        self.here = self.name.as_ref().map(|_| landed.tick);
        Ok(self.report(landed))
    }

    /// Put the game back as the first seek found it: its camera, its
    /// letterbox and its objects.
    pub fn restore(&mut self, g: &mut dyn Game) -> Result<Report, String> {
        // Whatever fails, the scrub ends: the game's snapshots go and the
        // next seek begins again.
        let loaded = match self.checkpoints.first().cloned() {
            Some(start) => g
                .call(state::LOAD, json!({"name": start.state, "max_ticks": SNAP_TICKS}))
                .map(|_| ()),
            None => Ok(()),
        };
        let ended = g.call(wire::RESTORE, json!({})).map(|_| ());
        let was = self.name.take();
        self.forget(g);
        loaded?;
        ended?;
        Ok(Report { name: was, held: true, restored: true, ..Report::default() })
    }

    /// Drop every snapshot this session took.
    fn forget(&mut self, g: &mut dyn Game) {
        for cp in self.checkpoints.drain(..) {
            let _ = g.call(state::DROP, json!({"name": cp.state}));
        }
        self.here = None;
    }

    /// Whether a seek has begun and the game still holds its start.
    pub fn active(&self) -> bool {
        self.name.is_some() && !self.checkpoints.is_empty()
    }
}

/// What the driver asks of a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Seek { name: String, tick: u32 },
    Pause(bool),
    Step(u32),
    Restore,
}

/// One job for the driver's thread.
#[derive(Debug, Clone)]
pub struct Job {
    pub endpoint: Endpoint,
    pub op: Op,
    /// A drag's seek, held to the live rate; a release or a call is not.
    pub live: bool,
}

type Outcome = Result<Report, String>;

fn run_job(session: &mut Session, job: &Job) -> Outcome {
    let mut client = Client::connect_with_timeout(&job.endpoint, Some(Duration::from_secs(5)))
        .map_err(|e| format!("connecting to the game: {e}"))?;
    client
        .set_timeout(Some(JOB_TIMEOUT))
        .map_err(|e| format!("the game socket: {e}"))?;
    let mut link = Link(client);
    let methods = link.call(agent_proto::method::METHODS, Value::Null)?;
    if !methods.as_array().is_some_and(|l| l.iter().any(|m| m == wire::SEEK)) {
        return Err("the game does not list cinematic.seek (a build before it)".into());
    }
    match &job.op {
        Op::Seek { name, tick } => session.seek(&mut link, name, *tick),
        Op::Pause(on) => session.pause(&mut link, *on),
        Op::Step(n) => session.step(&mut link, *n),
        Op::Restore => session.restore(&mut link),
    }
}

/// Whether a live seek may go now, `last` being when one last did.
pub fn due(live: bool, last: Option<Instant>, now: Instant) -> bool {
    !live || last.is_none_or(|t| now.saturating_duration_since(t) >= LIVE_EVERY)
}

/// A session on a thread of its own. Requests while one is running are
/// kept as the latest only, so a drag ends on the playhead's last tick.
#[derive(Default)]
pub struct Driver {
    tx: Option<Sender<Job>>,
    rx: Option<Receiver<Outcome>>,
    in_flight: bool,
    queued: Option<Job>,
    last: Option<Instant>,
}

impl Driver {
    /// A job is running or waiting.
    pub fn busy(&self) -> bool {
        self.in_flight || self.queued.is_some()
    }

    fn ensure(&mut self) {
        if self.tx.is_some() {
            return;
        }
        let (tx, jobs) = mpsc::channel::<Job>();
        let (done, rx) = mpsc::channel::<Outcome>();
        std::thread::spawn(move || {
            let mut session = Session::new();
            while let Ok(job) = jobs.recv() {
                if done.send(run_job(&mut session, &job)).is_err() {
                    break;
                }
            }
        });
        self.tx = Some(tx);
        self.rx = Some(rx);
    }

    fn send(&mut self, job: Job, now: Instant) {
        self.ensure();
        if self.tx.as_ref().is_some_and(|tx| tx.send(job).is_ok()) {
            self.in_flight = true;
            self.last = Some(now);
        } else {
            // The thread is gone: the next request starts another.
            self.tx = None;
            self.rx = None;
            self.in_flight = false;
        }
    }

    fn flush(&mut self, now: Instant) {
        if self.in_flight || !self.queued.as_ref().is_some_and(|j| due(j.live, self.last, now)) {
            return;
        }
        if let Some(job) = self.queued.take() {
            self.send(job, now);
        }
    }

    /// Ask for `job`; it goes now or when the one running is done and a
    /// live seek's interval has passed. A later request replaces it.
    pub fn request(&mut self, job: Job, now: Instant) {
        self.queued = Some(job);
        self.flush(now);
    }

    /// The jobs done since the last call; sends the one waiting.
    pub fn pump(&mut self, now: Instant) -> Vec<Outcome> {
        let mut done = Vec::new();
        if let Some(rx) = &self.rx {
            while let Ok(r) = rx.try_recv() {
                done.push(r);
                self.in_flight = false;
            }
        }
        self.flush(now);
        done
    }

    /// Run `job` and wait for it, after the one running.
    pub fn call(&mut self, job: Job, timeout: Duration) -> Outcome {
        self.queued = None;
        let start = Instant::now();
        while self.in_flight {
            let rx = self.rx.as_ref().ok_or("the seek thread is gone")?;
            match rx.recv_timeout(timeout.saturating_sub(start.elapsed())) {
                Ok(_) => self.in_flight = false,
                Err(RecvTimeoutError::Timeout) => return Err("the seek running before this one did not finish".into()),
                Err(RecvTimeoutError::Disconnected) => {
                    self.in_flight = false;
                    self.tx = None;
                    self.rx = None;
                }
            }
        }
        self.send(job, Instant::now());
        let rx = self.rx.as_ref().ok_or("the seek thread is gone")?;
        let r = rx
            .recv_timeout(timeout.saturating_sub(start.elapsed()))
            .map_err(|e| format!("the game did not answer the seek: {e}"))?;
        self.in_flight = false;
        r
    }
}

impl crate::app::App {
    /// The own game's socket when the playhead may seek it.
    pub fn cinematic_seek_gate(&self) -> Result<Endpoint, String> {
        let (endpoint, _) = crate::api::preview::paired(self).map_err(|e| e.message)?;
        let published = self.pairing.published.as_ref();
        let stance = match published.and_then(|p| p["stance"].as_str()) {
            Some("edit") => Stance::Edit,
            Some("playing") => Stance::Playing,
            Some("session_paused") => Stance::SessionPaused,
            _ => Stance::Foreign(
                published
                    .and_then(|p| p["stance_why"].as_str())
                    .unwrap_or("not the game Studio started"),
            ),
        };
        // The scrub also needs the link to be on the game Studio started.
        if !self.cinematic_can_look() {
            return Err(gate(Stance::Foreign("not the game Studio started")).unwrap_err());
        }
        gate(stance)?;
        Ok(endpoint)
    }

    /// The playhead moved: have the own game follow. `live` is a drag's
    /// step (held to a few a second, only the latest kept); a release
    /// is the last word. Without an own game of Studio's the scrub stays
    /// Studio's own, as it was, and nothing is said.
    pub fn cinematic_seek_follow(&mut self, live: bool) {
        if !self.cinematic_can_look() {
            return;
        }
        let Some(name) = self.cinematics.selected.clone() else { return };
        match self.cinematic_seek_gate() {
            Ok(endpoint) => {
                let tick = self.cinematics.playhead;
                let job = Job { endpoint, op: Op::Seek { name, tick }, live };
                self.cinematics.scrubbing = true;
                self.cinematics.seek.request(job, Instant::now());
            }
            Err(why) if !live => self.cinematics.game = Some(Err(why)),
            Err(_) => {}
        }
    }

    /// Take what the game's thread finished: the panel's line.
    pub fn cinematic_seek_pump(&mut self) {
        if !self.cinematics.seek.busy() && !self.cinematics.scrubbing {
            return;
        }
        for outcome in self.cinematics.seek.pump(Instant::now()) {
            self.cinematics.game = Some(outcome.map(|r| r.line()));
        }
    }

    /// Run `op` on the own game and wait: the API's, and Stop's.
    pub fn cinematic_seek_call(&mut self, op: Op) -> Result<Report, String> {
        let endpoint = self.cinematic_seek_gate()?;
        if matches!(op, Op::Seek { .. }) {
            self.cinematics.scrubbing = true;
        }
        let restoring = op == Op::Restore;
        let report = self.cinematics.seek.call(Job { endpoint, op, live: false }, JOB_TIMEOUT)?;
        if restoring {
            self.cinematics.scrubbing = false;
        }
        Ok(report)
    }
}

#[cfg(test)]
#[path = "seek_tests.rs"]
mod tests;
