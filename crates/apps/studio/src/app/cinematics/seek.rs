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
//!  Stop         state.load start ── cinematic.restore {loaded} ── state.drop each
//! ```
//!
//! The start is the scrub's baseline: nothing is active until it is saved,
//! and a start that will not load is kept for a retry. A checkpoint on the
//! way is optional (a busy boundary skips it). Every job carries the game
//! it was asked of and the map's content revision ([`Binding`]); a
//! checkpoint taken under another is dropped and never loaded, and Play,
//! Stop, a reload or an edit make what was asked stale
//! ([`Driver::invalidate`]).
//!
//! [`plan`], [`stops`] and [`evict`] are the choices, pure; [`Session`] is
//! the calls, over a [`Game`] a test can fake; [`Driver`] runs a session on
//! a thread so a drag never waits on the game, with the debounce.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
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
/// are more, drop the one whose loss leaves the smallest gap between its
/// neighbours for its age (the gap over the distance of its predecessor
/// from the newest checkpoint, plus an [`INTERVAL`]), never the start and
/// never the newest. The playhead's end of the cutscene keeps the
/// [`INTERVAL`] spacing, so a rewind there costs at most one interval;
/// older checkpoints thin out, and a rewind from far back costs the gap it
/// falls in ([`rewind_cost`]). While the cutscene fits `max` intervals
/// nothing is dropped and every rewind costs at most one. Returns the
/// dropped.
pub fn evict(checkpoints: &mut Vec<Checkpoint>, max: usize) -> Vec<Checkpoint> {
    let mut gone = Vec::new();
    while checkpoints.len() > max + 1 && checkpoints.len() > 2 {
        let newest = checkpoints[checkpoints.len() - 1].tick;
        let (i, _) = (1..checkpoints.len() - 1)
            .map(|i| {
                let span = f64::from(checkpoints[i + 1].tick - checkpoints[i - 1].tick);
                let age = f64::from(newest - checkpoints[i - 1].tick + INTERVAL);
                (i, span / age)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .expect("an interior checkpoint");
        gone.push(checkpoints.remove(i));
    }
    gone
}

/// The most ticks a rewind from `at` runs after its load: the distance to
/// the checkpoint at or before it.
pub fn rewind_cost(checkpoints: &[Checkpoint], at: u32) -> u32 {
    let base = checkpoints.iter().rev().find(|c| c.tick <= at).map_or(0, |c| c.tick);
    at - base
}

/// The game's BSP switch (`sim.bsp.switch`), as the World's Rendered BSP
/// sends it.
const BSP_SWITCH: &str = agent_proto::sim::method::BSP_SWITCH;

/// What a start that would not save says: what failed, that nothing
/// changed, and what to do. A busy game names what held it.
pub fn start_failed(why: &str) -> String {
    format!(
        "the game could not save its state before the seek, so nothing was changed and the playhead moves only ick's view. Seek again; if it keeps failing, Stop the scene and seek again ({why})"
    )
}

/// Why the playhead cannot seek the game, from the one stance Studio
/// publishes (`play::mode_switch::stance`): an owned, current, ready,
/// writable game that is unmounted (Edit) and not session-paused.
pub fn gate(stance: Stance) -> Result<(), String> {
    match stance {
        Stance::Edit => Ok(()),
        Stance::Foreign(why) => Err(format!(
            "seeking runs in ick's own game: start it from the Game panel ({why})"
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
    /// Checkpoints the game could not take (a busy boundary): the seek
    /// went on without them.
    pub skipped: Vec<u32>,
    /// Checkpoints held now, the start included.
    pub checkpoints: usize,
    /// The game was put back as before the first seek.
    pub restored: bool,
    /// The scrub is over (a restore's answer): put back or, with no
    /// baseline or one from other content, simply ended.
    pub ended: bool,
}

impl Report {
    /// The line the panel shows.
    pub fn line(&self) -> String {
        let name = self.name.as_deref().unwrap_or("the cutscene");
        if self.restored {
            return format!("{name}: the game is back as it was before the seek");
        }
        if self.ended {
            return format!("{name}: the scrub ended, nothing was put back (no start was taken, or the map changed under it)");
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

/// What a scrub's snapshots belong to: the game instance (its socket) and
/// the content revision the open map is at. A checkpoint taken under one
/// is never loaded under another.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Binding {
    pub endpoint: String,
    pub rev: u64,
}

/// The scrub of one cutscene: the checkpoints taken and where the machine is.
pub struct Session {
    id: u32,
    name: Option<String>,
    checkpoints: Vec<Checkpoint>,
    /// The cutscene tick the machine is at; `None` when it is not known.
    here: Option<u32>,
    /// The game and content the checkpoints belong to.
    binding: Option<Binding>,
    /// Counts the starts: each start's snapshots are named afresh, so a
    /// snapshot of an earlier start (an older revision) is never written
    /// over or taken for one of this start's.
    start: u32,
    /// The structure BSP the scene plays in, when the game is in another:
    /// switched to after the start is saved, so Stop's load puts the old
    /// one back ([`Job::bsp`]).
    pub bsp: Option<u16>,
    /// Set from outside to end the job running between its segments.
    cancel: Arc<AtomicBool>,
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
            binding: None,
            start: 0,
            bsp: None,
            cancel: Arc::new(AtomicBool::new(false)),
            poll: Duration::from_millis(20),
            timeout: JOB_TIMEOUT,
        }
    }

    /// A session whose running job `cancel` ends between segments.
    pub fn with_cancel(cancel: Arc<AtomicBool>) -> Self {
        Session { cancel, ..Session::new() }
    }

    fn cancelled(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::SeqCst) {
            Err("the seek was cancelled".into())
        } else {
            Ok(())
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
        format!("studio-cine-{}-{}-{}-{tick}", std::process::id(), self.id, self.start)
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
            if self.cancelled().is_err() {
                // The burst in the game stops with the job.
                let _ = g.call(wire::PAUSE, json!({"on": true}));
                return self.cancelled().map(|()| now);
            }
            if start.elapsed() > self.timeout {
                let _ = g.call(wire::PAUSE, json!({"on": true}));
                return Err(format!("the game ran {} ticks of the seek and no more in {:?}", now.tick, self.timeout));
            }
            std::thread::sleep(self.poll);
            now = Self::parse(g.call(wire::SEEK, json!({}))?)?;
        }
        Ok(now)
    }

    /// Take an intermediate checkpoint. The game may be busy at the
    /// boundary even after its own retries: the seek goes on without it.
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
    /// The scrub is not active until the baseline is taken: a start that
    /// cannot be saved (a busy game) is an error and leaves nothing begun.
    fn begin(&mut self, g: &mut dyn Game, name: &str) -> Result<(), String> {
        self.forget(g);
        self.name = None;
        let mount = g.call(crate::play::SIM_MOUNT, json!({}))?;
        if mount["mounted"] != json!(false) {
            return Err("the simulation is running: Stop the game first, so it is held".into());
        }
        let start = self.state_name(0);
        g.call(state::SAVE, json!({"name": start, "replace": true, "max_ticks": SNAP_TICKS}))
            .map_err(|why| start_failed(&why))?;
        self.checkpoints = vec![Checkpoint { tick: 0, state: start }];
        // The scene's own BSP, which the script that calls it switches to
        // first: the burst's ticks take the switch, Stop's load undoes it.
        if let Some(bsp) = self.bsp
            && let Err(why) = g.call(BSP_SWITCH, json!({"bsp": bsp, "queue": true}))
        {
            self.forget(g);
            return Err(format!(
                "the game did not switch to the scene's BSP {bsp}, so the seek did not run (nothing was changed; seek again): {why}"
            ));
        }
        self.name = Some(name.to_owned());
        self.here = Some(0);
        Ok(())
    }

    /// Run the game from cutscene tick `from` to `to`.
    fn run(&mut self, g: &mut dyn Game, name: &str, from: u32, to: u32) -> Result<Scrub, String> {
        self.cancelled()?;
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
        if self.active() && self.name.as_deref() != Some(name) {
            // Another scene: the old one's baseline goes back on this
            // connection before the new one is saved over its changes.
            self.restore(g)?;
        }
        if self.name.as_deref() != Some(name) || self.checkpoints.is_empty() {
            self.begin(g, name)?;
        }
        let result = self.seek_from(g, name, target);
        if result.is_err() {
            self.here = None;
        }
        result
    }

    /// [`Self::seek`] for the game and content `bind` names. Checkpoints
    /// taken under another game instance or another revision of the map
    /// (a reload, an edit, an undo) are obsolete: they are dropped and
    /// never loaded, and the seek begins again from the machine as it is.
    pub fn seek_in(&mut self, g: &mut dyn Game, bind: &Binding, name: &str, target: u32) -> Result<Report, String> {
        if self.binding.as_ref().is_some_and(|b| b != bind) {
            self.forget(g);
            self.name = None;
        }
        self.binding = Some(bind.clone());
        self.seek(g, name, target)
    }

    fn seek_from(&mut self, g: &mut dyn Game, name: &str, target: u32) -> Result<Report, String> {
        let plan = plan(self.here, target, &self.ticks());
        let mut report = Report { ran: plan.run, ..Report::default() };
        if let Origin::Checkpoint(i) = plan.origin {
            let cp = self.checkpoints[i].clone();
            // A game left running (Play, `pause {on: false}`) is held again
            // before the load, so the batch that goes on is a held one.
            if self.here.is_none() {
                g.call(wire::PAUSE, json!({"on": true}))?;
            }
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
                // A busy boundary is not the seek's failure: no checkpoint.
                match self.save(g, stop) {
                    Ok(()) => report.saved.push(stop),
                    Err(_) => report.skipped.push(stop),
                }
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

    /// Land `name` on `target`, then let the game run on from there in
    /// real time: Studio's own play from the playhead. The next seek holds
    /// it and loads, its place no longer known.
    pub fn run_from(&mut self, g: &mut dyn Game, bind: &Binding, name: &str, target: u32) -> Result<Report, String> {
        let landed = self.seek_in(g, bind, name, target)?;
        let ran = self.pause(g, false)?;
        Ok(Report { held: ran.held, ..landed })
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

    /// [`Self::restore`] for the game and content `bind` names. A baseline
    /// taken under another game or revision of the map is never loaded over
    /// the new document: the scrub ends, its snapshots drop and the report
    /// says `restored: false`.
    pub fn restore_in(&mut self, g: &mut dyn Game, bind: &Binding) -> Result<Report, String> {
        if self.active() && self.binding.as_ref().is_some_and(|b| b != bind) {
            let was = self.name.take();
            self.forget(g);
            g.call(wire::RESTORE, json!({}))?;
            return Ok(Report { name: was, held: true, ended: true, ..Report::default() });
        }
        self.restore(g)
    }

    /// Put the game back as the first seek found it: its camera, its
    /// letterbox and its objects.
    ///
    /// Without a baseline (the start was never taken) nothing was changed
    /// and nothing is put back: the report says `restored: false`. When the
    /// baseline will not load the scrub keeps its checkpoints and the error
    /// says to try again: the start is the only way back.
    pub fn restore(&mut self, g: &mut dyn Game) -> Result<Report, String> {
        let Some(start) = self.checkpoints.first().cloned() else {
            let was = self.name.take();
            self.here = None;
            return Ok(Report { name: was, held: true, ended: true, ..Report::default() });
        };
        g.call(state::LOAD, json!({"name": start.state, "max_ticks": SNAP_TICKS}))
            .map_err(|why| format!("the game was not put back, the start is kept (try Stop again): {why}"))?;
        // The machine is the baseline: the game ends only its scrub state,
        // not the scripts that played before it.
        let ended = g.call(wire::RESTORE, json!({"loaded": true}));
        let was = self.name.take();
        self.forget(g);
        ended?;
        Ok(Report { name: was, held: true, restored: true, ended: true, ..Report::default() })
    }

    /// Drop every snapshot this session took.
    fn forget(&mut self, g: &mut dyn Game) {
        for cp in self.checkpoints.drain(..) {
            let _ = g.call(state::DROP, json!({"name": cp.state}));
        }
        self.start = self.start.wrapping_add(1);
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
    /// Seek, then run in real time from there (Studio's own play).
    Run { name: String, tick: u32 },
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
    /// The open map's content revision the job was asked at.
    pub rev: u64,
    /// The driver's epoch when the job was asked ([`Driver::invalidate`]);
    /// a job from an earlier one is refused.
    pub epoch: u64,
    /// The BSP the scene plays in, when the game renders another
    /// ([`Session::bsp`]).
    pub bsp: Option<u16>,
}

impl Job {
    pub fn new(endpoint: Endpoint, op: Op, live: bool, rev: u64) -> Self {
        Job { endpoint, op, live, rev, epoch: 0, bsp: None }
    }

    /// The job with the scene's BSP to switch to ([`Session::bsp`]).
    pub fn with_bsp(mut self, bsp: Option<u16>) -> Self {
        self.bsp = bsp;
        self
    }

    fn binding(&self) -> Binding {
        Binding { endpoint: self.endpoint.to_string(), rev: self.rev }
    }
}

type Outcome = Result<Report, String>;

/// What the thread answers: the outcome, and whether it was a restore's.
#[derive(Debug)]
pub struct Done {
    pub restore: bool,
    pub out: Outcome,
}

fn run_job(session: &mut Session, job: &Job) -> Outcome {
    let client = Client::connect_with_timeout(&job.endpoint, Some(Duration::from_secs(5)))
        .map_err(|e| format!("connecting to the game: {e}"))?;
    client
        .set_timeout(Some(JOB_TIMEOUT))
        .map_err(|e| format!("the game socket: {e}"))?;
    let mut link = Link(client);
    let methods = link.call(agent_proto::method::METHODS, Value::Null)?;
    if !methods.as_array().is_some_and(|l| l.iter().any(|m| m == wire::SEEK)) {
        return Err("the game does not list cinematic.seek (a build before it)".into());
    }
    session.bsp = job.bsp;
    match &job.op {
        Op::Seek { name, tick } => session.seek_in(&mut link, &job.binding(), name, *tick),
        Op::Run { name, tick } => session.run_from(&mut link, &job.binding(), name, *tick),
        Op::Pause(on) => session.pause(&mut link, *on),
        Op::Step(n) => session.step(&mut link, *n),
        Op::Restore => session.restore_in(&mut link, &job.binding()),
    }
}

/// Whether a live seek may go now, `last` being when one last did.
pub fn due(live: bool, last: Option<Instant>, now: Instant) -> bool {
    !live || last.is_none_or(|t| now.saturating_duration_since(t) >= LIVE_EVERY)
}

/// A session on a thread of its own. Requests while one is running are
/// kept as the latest only, so a drag ends on the playhead's last tick.
///
/// Every job carries the driver's `epoch` when it was asked. Anything that
/// takes the game from the scrub (Play, Stop, a reload) calls
/// [`Self::invalidate`], which makes jobs asked before it stale: the
/// thread refuses them and ends the one running between its segments.
#[derive(Default)]
pub struct Driver {
    tx: Option<Sender<Job>>,
    rx: Option<Receiver<Done>>,
    in_flight: bool,
    queued: Option<Job>,
    last: Option<Instant>,
    /// The last job handed to the thread: its op and BSP ([`Self::sent`]).
    sent: Option<(Op, Option<u16>)>,
    epoch: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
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
        let (done, rx) = mpsc::channel::<Done>();
        let (epoch, cancel) = (Arc::clone(&self.epoch), Arc::clone(&self.cancel));
        std::thread::spawn(move || {
            let mut session = Session::with_cancel(Arc::clone(&cancel));
            while let Ok(job) = jobs.recv() {
                // A job starts clean: the cancel that ended the one before
                // it is spent, and a job asked before the epoch moved is
                // not run.
                cancel.store(false, Ordering::SeqCst);
                let out = if job.epoch == epoch.load(Ordering::SeqCst) {
                    run_job(&mut session, &job)
                } else {
                    Err("the game changed since this seek was asked: it was not run".into())
                };
                if done.send(Done { restore: job.op == Op::Restore, out }).is_err() {
                    break;
                }
            }
        });
        self.tx = Some(tx);
        self.rx = Some(rx);
    }

    /// The last job handed to the game's thread, by its op and the BSP it
    /// switches to: what the playhead last asked of the game.
    pub fn sent(&self) -> Option<&(Op, Option<u16>)> {
        self.sent.as_ref()
    }

    fn send(&mut self, job: Job, now: Instant) {
        self.ensure();
        self.sent = Some((job.op.clone(), job.bsp));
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

    /// The game was taken from the scrub (Play, Stop, a reload or an edit):
    /// what was asked and is not yet done no longer applies. The job
    /// running ends between its segments, with the game's burst held.
    pub fn invalidate(&mut self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        if self.in_flight {
            self.cancel.store(true, Ordering::SeqCst);
        }
        self.queued = None;
    }

    /// The epoch a job asked now is stamped with.
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }

    /// Ask for `job`; it goes now or when the one running is done and a
    /// live seek's interval has passed. A later request replaces it.
    pub fn request(&mut self, mut job: Job, now: Instant) {
        job.epoch = self.epoch();
        self.queued = Some(job);
        self.flush(now);
    }

    /// Put `job` (a restore) first without waiting for the thread: what
    /// is running ends between its segments, what waits is dropped, and
    /// the job goes at once when the thread is free, else when the running
    /// one has ended ([`Self::pump`]).
    pub fn priority(&mut self, mut job: Job, now: Instant) {
        self.invalidate();
        job.live = false;
        job.epoch = self.epoch();
        self.queued = Some(job);
        self.flush(now);
    }

    /// The jobs done since the last call; sends the one waiting.
    pub fn pump(&mut self, now: Instant) -> Vec<Done> {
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

    /// Run `job` and wait for it, after the one running, which is ended
    /// between its segments. On a timeout the job is cancelled too, so
    /// the thread does not go on changing the game after the caller gave
    /// up.
    pub fn call(&mut self, mut job: Job, timeout: Duration) -> Outcome {
        self.queued = None;
        let start = Instant::now();
        if self.in_flight {
            self.cancel.store(true, Ordering::SeqCst);
        }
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
        job.epoch = self.epoch();
        self.send(job, Instant::now());
        let rx = self.rx.as_ref().ok_or("the seek thread is gone")?;
        match rx.recv_timeout(timeout.saturating_sub(start.elapsed())) {
            Ok(r) => {
                self.in_flight = false;
                r.out
            }
            Err(e) => {
                self.cancel.store(true, Ordering::SeqCst);
                Err(format!("the game did not answer the seek (it was cancelled): {e}"))
            }
        }
    }
}

impl crate::app::App {
    /// The own game's socket when the playhead may seek it.
    pub fn cinematic_seek_gate(&self) -> Result<Endpoint, String> {
        let (endpoint, _) = crate::api::preview::paired(self).map_err(|e| e.message)?;
        let published = self.pairing.published.as_ref();
        // The scrub also needs the link to be on the game Studio started.
        if !self.cinematic_can_look() {
            return Err(gate(Stance::Foreign("not the game ick started")).unwrap_err());
        }
        let stance = match published.and_then(|p| p["stance"].as_str()) {
            Some("edit") => Stance::Edit,
            Some("playing") => Stance::Playing,
            Some("session_paused") => Stance::SessionPaused,
            _ => {
                // The game's published reason, as gate words a foreign stance.
                let why = published.and_then(|p| p["stance_why"].as_str()).unwrap_or("not the game ick started");
                return Err(format!("seeking runs in ick's own game: start it from the Game panel ({why})"));
            }
        };
        gate(stance)?;
        Ok(endpoint)
    }

    /// The open map's content revision a job is asked at: checkpoints
    /// taken at another are obsolete.
    fn cinematic_seek_rev(&self) -> u64 {
        if self.session.is_open() { self.session.world_rev() } else { 0 }
    }

    /// The playhead moved: have the own game follow. `live` is a drag's
    /// step (held to a few a second, only the latest kept); a release
    /// is the last word. Without an own game of Studio's the scrub stays
    /// Studio's own, as it was, and nothing is said.
    pub fn cinematic_seek_follow(&mut self, live: bool) {
        self.cinematic_seek_to(self.cinematics.playhead, live);
    }

    /// Have the own game show `tick` of the shown cutscene: the playhead's
    /// follow, and a skim's. `live` holds it to the drag's rate.
    pub fn cinematic_seek_to(&mut self, tick: u32, live: bool) {
        self.cinematic_seek_op(|name| Op::Seek { name, tick }, live);
    }

    /// Studio's own play started at `tick`: the own game lands there and
    /// runs on in real time with it. A pause or the end lands it on the
    /// playhead again ([`Self::cinematic_seek_follow`]).
    pub fn cinematic_seek_play(&mut self, tick: u32) {
        self.cinematic_seek_op(|name| Op::Run { name, tick }, false);
    }

    /// Ask the own game for `op` on the shown cutscene, or say why not:
    /// on the page and in the status bar, once a cause
    /// ([`Self::cinematic_say`]). A playhead with no game paired at all is
    /// Studio's alone, as it always was, and says so once. A put back under
    /// way takes the game first: nothing else is asked meanwhile.
    fn cinematic_seek_op(&mut self, op: impl FnOnce(String) -> Op, live: bool) {
        if self.cinematics.restoring {
            return;
        }
        let paired = self.pairing.published.as_ref().is_some_and(|s| s["state"] == "connected");
        if !paired && !self.cinematic_can_look() {
            self.cinematic_note_once("The playhead moves ick's view only: no game is running. Start game plays and seeks the scene in it");
            return;
        }
        let Some(name) = self.cinematics.selected.clone() else {
            self.cinematic_say(Err("the game was not seeked: no cutscene is shown".into()));
            return;
        };
        match self.cinematic_seek_gate() {
            Ok(endpoint) => {
                let bsp = self.cinematic_game_bsp();
                let job = Job::new(endpoint, op(name), live, self.cinematic_seek_rev()).with_bsp(bsp);
                self.cinematics.scrubbing = true;
                self.cinematics.seek.request(job, Instant::now());
            }
            Err(why) => self.cinematic_say(Err(format!("the game did not follow the playhead: {why}"))),
        }
    }

    /// What the game said, on the page (`cinematics.game`). A failure also
    /// goes to the status bar and the Log, once a cause: the same text
    /// again (a drag, every frame of a held refusal) is not said again
    /// until something else was.
    pub fn cinematic_say(&mut self, said: Result<String, String>) {
        match &said {
            Ok(_) => self.cinematics.said = None,
            Err(why) => {
                if self.cinematics.said.as_deref() != Some(why.as_str()) {
                    self.cinematics.said = Some(why.clone());
                    self.error(format!("Cinematics: {}", super::words::sentence(why)));
                }
            }
        }
        self.cinematics.game = Some(said);
    }

    /// A line for the status bar, said once a cause.
    fn cinematic_note_once(&mut self, line: &str) {
        if self.cinematics.said.as_deref() != Some(line) {
            self.cinematics.said = Some(line.to_owned());
            self.info(format!("Cinematics: {line}"));
        }
    }

    /// The pointer skims the timeline at `tick`, or left it (`None`): the
    /// viewport and the stage show that instant
    /// ([`super::CinematicsTool::shown_tick`]); the playhead does not move.
    /// Only with **Skim the game** on (`skim_game`) does the own game seek
    /// to it, at the drag's rate, and land back on the playhead after.
    pub fn cinematic_skim(&mut self, tick: Option<u32>) {
        let ticks = self.cinematics.row().map_or(0, |r| r.timeline.ticks).max(self.cinematics.observed_end);
        let tick = tick.map(|t| t.min(ticks));
        let was = std::mem::replace(&mut self.cinematics.skim, tick);
        if was == tick {
            return;
        }
        self.cinematic_show();
        if !self.cinematics.skim_game {
            return;
        }
        match tick {
            Some(t) => self.cinematic_seek_to(t, true),
            None if self.cinematics.scrubbing => self.cinematic_seek_follow(false),
            None => {}
        }
    }

    /// Take what the game's thread finished: the panel's line. Called
    /// every frame the app draws while a job runs or a scrub is held, so a
    /// release lands with the preview off and the panel closed. Whether
    /// anything finished.
    pub fn cinematic_seek_pump(&mut self) -> bool {
        if !self.cinematics.seek.busy() && !self.cinematics.scrubbing {
            return false;
        }
        let done = self.cinematics.seek.pump(Instant::now());
        let any = !done.is_empty();
        for Done { restore, out } in done {
            if restore {
                self.cinematics.restoring = false;
                match out {
                    Ok(report) => {
                        self.cinematics.scrubbing = false;
                        self.cinematics.playing = None;
                        self.cinematic_say(Ok(report.line()));
                    }
                    // The start is kept: Stop again retries.
                    Err(why) => self.cinematic_say(Err(format!("the game was not put back (Stop again to retry): {why}"))),
                }
            } else if !self.cinematics.restoring {
                if let Ok(report) = &out {
                    // What ran past the static estimate is the cutscene's
                    // length as far as it is known.
                    self.cinematics.observed_end = self.cinematics.observed_end.max(report.tick);
                }
                self.cinematic_say(out.map(|r| r.line()));
            }
        }
        any
    }

    /// Run `op` on the own game and wait: the API's. A timeout cancels the
    /// job, so it does not go on changing the game after the caller gave up.
    pub fn cinematic_seek_call(&mut self, op: Op) -> Result<Report, String> {
        let endpoint = self.cinematic_seek_gate()?;
        if matches!(op, Op::Seek { .. } | Op::Run { .. }) {
            self.cinematics.scrubbing = true;
        }
        let job = Job::new(endpoint, op.clone(), false, self.cinematic_seek_rev());
        let report = self.cinematics.seek.call(job, JOB_TIMEOUT)?;
        if report.ended {
            self.cinematics.scrubbing = false;
            self.cinematics.restoring = false;
        }
        if matches!(op, Op::Seek { .. }) {
            self.cinematics.observed_end = self.cinematics.observed_end.max(report.tick);
        }
        Ok(report)
    }

    /// Put the game back without blocking the frame: what is running ends
    /// between its segments, what waits is dropped and the restore goes
    /// first. [`Self::cinematic_seek_pump`] takes its answer; a failed one
    /// keeps the scrub, so Stop again retries.
    pub fn cinematic_seek_restore(&mut self) -> Result<(), String> {
        let endpoint = self.cinematic_seek_gate()?;
        self.cinematics.restoring = true;
        let job = Job::new(endpoint, Op::Restore, false, self.cinematic_seek_rev());
        self.cinematics.seek.priority(job, Instant::now());
        Ok(())
    }

    /// The game was taken from the scrub (Play, a reload, an edit): jobs
    /// asked before are stale and the one running ends.
    pub fn cinematic_seek_invalidate(&mut self) {
        self.cinematics.seek.invalidate();
    }
}

#[cfg(test)]
#[path = "seek_tests.rs"]
mod tests;
