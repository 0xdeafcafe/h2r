//! The rebake beside the running game
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "Rebake from the
//! game"): `lighting.rebake` and the debug menu's Game > Lightmaps >
//! Rebake run `h2 lighting lightmaps` as a background child process, one
//! BSP at a time, and swap the new bundle in when it ends. The game's own
//! process bakes nothing and its game thread never waits on the bake.
//!
//! ```text
//!  lighting.rebake ──> start: Idle/Done/Failed/Cancelled ──> Running
//!                        the baked BSPs draw retail ("held"); the active
//!                        one's world reloads at once (lighting.reload's path)
//!  thread "rebake" ──> per BSP: nice -n 10 h2 lighting lightmaps <map> --bsp N
//!                        --memory low --gpu-share low --disc --data --out
//!                        H2_BAKE_PRESSURE=<file>, which thread "rebake pressure"
//!                          writes every 100 ms: the game's frame interval now and
//!                          before the bake (agent_proto::rebake::pressure_line)
//!                        stdout+stderr lines ──> Job::line (phase, percent, time
//!                          left, log tail)
//!                        exit ──> Job::exited
//!  all ended / cancelled ──> Job::finish: the hold is dropped
//!                        active BSP baked ──> world reload ──> Reloading ──> its load ──> Done
//!                        a BSP failed ──> Failed (the error kept; the world reloads to
//!                                          what is on disk, the old bundle if none was written)
//!                        cancelled ──> Cancelled (the same reload, the old bundle)
//! ```
//!
//! [`Job`] is the pure state machine and [`parse_line`] the reader of the
//! bake's phase lines; the statics and the thread below drive them.
//!
//! The niceness keeps the bake off the game's CPU; `--gpu-share low` keeps
//! it off the game's GPU (`light_bake::pace`): small pieces, a 12% duty
//! cycle, and a hold while the game's frame interval is over its interval
//! before the bake.
use std::collections::{BTreeSet, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use agent_proto::rebake::{BakeEnv, Handoff};
use level_packs::lightmap_recipe as recipe;
use serde_json::{Value, json};

/// What a held BSP's lightmaps say while its rebake runs.
pub(crate) const BAKING_WHY: &str = "baking: retail lightmaps until done";
/// Lines of the bake's output `lighting.state` keeps.
pub(crate) const TAIL: usize = 12;
/// A kept line's longest, in chars.
const LINE_MAX: usize = 240;
/// The bake's niceness: below the game's threads, so the game keeps its
/// frame rate while the bake takes the rest of the CPU.
pub(crate) const NICE: &str = "10";
const NICE_BIN: &str = "/usr/bin/nice";
/// The variable naming the pressure file (`light_bake::pace::PRESSURE_ENV`).
pub(crate) const PRESSURE_ENV: &str = "H2_BAKE_PRESSURE";
/// How often the pressure file is written.
const PRESSURE_EVERY: Duration = Duration::from_millis(100);

/// Where a rebake stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Idle,
    /// A BSP's bake process runs (or the next is starting).
    Running,
    /// Every bake ended; the active BSP's world reloads with the new bundle.
    Reloading,
    Done,
    Failed,
    Cancelled,
}

impl State {
    pub(crate) fn name(self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Running => "running",
            State::Reloading => "reloading",
            State::Done => "done",
            State::Failed => "failed",
            State::Cancelled => "cancelled",
        }
    }
}

/// One line of `h2 lighting lightmaps`' output, read
/// (`crates/apps/cmd-live/src/lighting/gi/lightmaps.rs`, `MapBake::run`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Line {
    /// `lightmaps: booting the game to its files (...)`
    Booting,
    /// `lightmaps: <map> BSP N: baking at <tier>`
    Starting { bsp: u16 },
    /// `<map> BSP N: transport T s, fit F s, cached in ...`
    Transport { bsp: u16 },
    /// `<map> BSP N: preview T s, written; refining to standard`
    Preview { bsp: u16 },
    /// `lightmaps: <map> BSP N <tier>: <baked|kept> in S s, B bytes`
    Ended { bsp: u16, status: String },
    /// `lightmaps: <map> BSP N: no lightmap`
    NoLightmap { bsp: u16 },
    /// `lightmaps: progress P%[, about S s left]`, a paced bake's
    /// (`light_bake::pace::progress_line`).
    Progress { percent: u8, left_s: Option<u64> },
    /// `lightmaps: <map> BSP N: failed in S s: why`, or the verb's
    /// `error: why` (no BSP).
    Failed { bsp: Option<u16>, why: String },
    Other,
}

/// `" BSP N<rest>"` in `s`: N and the rest after it.
fn bsp_of(s: &str) -> Option<(u16, &str)> {
    let at = s.find(" BSP ")? + " BSP ".len();
    let tail = &s[at..];
    let digits = tail.find(|c: char| !c.is_ascii_digit()).unwrap_or(tail.len());
    Some((tail[..digits].parse().ok()?, &tail[digits..]))
}

/// Reads one line of the bake's stdout or stderr.
pub(crate) fn parse_line(line: &str) -> Line {
    let line = line.trim_end();
    if let Some(why) = line.strip_prefix("error: ") {
        return Line::Failed { bsp: None, why: why.to_owned() };
    }
    if let Some(rest) = line.strip_prefix("lightmaps: ") {
        if rest.starts_with("booting the game") {
            return Line::Booting;
        }
        if let Some(p) = rest.strip_prefix("progress ") {
            let (pct, tail) = p.split_once('%').unwrap_or((p, ""));
            let Ok(percent) = pct.parse::<u8>() else { return Line::Other };
            let left_s = tail
                .strip_prefix(", about ")
                .and_then(|t| t.strip_suffix(" s left"))
                .and_then(|t| t.parse().ok());
            return Line::Progress { percent: percent.min(100), left_s };
        }
        let Some((bsp, r)) = bsp_of(rest) else { return Line::Other };
        if r.starts_with(": baking at ") {
            return Line::Starting { bsp };
        }
        if r == ": no lightmap" {
            return Line::NoLightmap { bsp };
        }
        if let Some(failed) = r.strip_prefix(": failed in ") {
            let why = failed.split_once(" s: ").map_or(failed, |(_, w)| w);
            return Line::Failed { bsp: Some(bsp), why: why.to_owned() };
        }
        // ` <tier>: <status> in <s> s, <bytes> bytes`
        if let Some((_, said)) = r.strip_prefix(' ').and_then(|e| e.split_once(": ")) {
            if let Some((status, _)) = said.split_once(" in ") {
                return Line::Ended { bsp, status: status.to_owned() };
            }
        }
        return Line::Other;
    }
    match bsp_of(line) {
        Some((bsp, r)) if r.starts_with(": transport ") && !r.starts_with(": transport phases") => Line::Transport { bsp },
        Some((bsp, r)) if r.starts_with(": preview ") => Line::Preview { bsp },
        _ => Line::Other,
    }
}

/// How one BSP's bake process ended.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Exit {
    Ok,
    /// Its exit status, as said (`exit status: 1`, `signal: 9`).
    Status(String),
    /// It could not be started.
    Spawn(String),
}

/// One rebake: its BSPs, where it is, the output's last lines and the
/// outcome. Pure: [`start`] and the thread feed it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Job {
    pub state: State,
    /// The map's bare name (`ascension`).
    pub map: String,
    pub bsps: Vec<u16>,
    /// Index in `bsps` of the BSP baking (`bsps.len()` once all ended).
    pub at: usize,
    /// How far the BSP baking is, 0 to 1, by its phase lines, or by its
    /// progress lines once it prints them.
    pub frac: f32,
    /// The BSP baking printed a progress line: its phase lines no longer
    /// set [`Job::frac`].
    progressed: bool,
    /// The time the BSP baking said it has left, in seconds.
    pub left_s: Option<u64>,
    pub phase: String,
    pub log_tail: VecDeque<String>,
    pub error: Option<String>,
    /// Each ended BSP and how (`baked`, `kept`, `no lightmap`, `failed`).
    pub results: Vec<(u16, String)>,
    /// The BSPs drawing retail lightmaps while this bake runs.
    pub held: BTreeSet<u16>,
    /// The BSP whose world reload ends [`State::Reloading`].
    pub awaiting: Option<u16>,
    /// The last line that read as a failure, for an exit that says nothing.
    last_failure: Option<String>,
    /// How the BSP baking said it ended (`baked`, `kept`, `no lightmap`).
    ended: Option<String>,
}

impl Job {
    pub(crate) const fn idle() -> Self {
        Job {
            state: State::Idle,
            map: String::new(),
            bsps: Vec::new(),
            at: 0,
            frac: 0.0,
            progressed: false,
            left_s: None,
            phase: String::new(),
            log_tail: VecDeque::new(),
            error: None,
            results: Vec::new(),
            held: BTreeSet::new(),
            awaiting: None,
            last_failure: None,
            ended: None,
        }
    }

    /// Starts `plan`: every BSP of it is held on retail lightmaps. Refused
    /// while a bake runs; a reload still waiting is left to finish.
    pub(crate) fn start(&mut self, plan: &Handoff) -> Result<(), String> {
        if self.state == State::Running {
            return Err(format!(
                "a bake is running ({} BSP {}, {}%): lighting.rebake.cancel stops it",
                self.map,
                self.bsp().map_or("-".into(), |b| b.to_string()),
                self.percent()
            ));
        }
        if plan.bsps.is_empty() {
            return Err("no BSP to bake".into());
        }
        *self = Job {
            state: State::Running,
            map: recipe::bare_map(&plan.map),
            bsps: plan.bsps.clone(),
            phase: "starting".into(),
            held: plan.bsps.iter().copied().collect(),
            ..Job::idle()
        };
        Ok(())
    }

    /// The BSP baking, while one is.
    pub(crate) fn bsp(&self) -> Option<u16> {
        (self.state == State::Running).then(|| self.bsps.get(self.at).copied()).flatten()
    }

    /// One line of the bake's output.
    pub(crate) fn line(&mut self, text: &str) {
        if self.state != State::Running {
            return;
        }
        let kept: String = text.trim_end().chars().take(LINE_MAX).collect();
        if kept.is_empty() {
            return;
        }
        let line = parse_line(text);
        // Progress lines come every 2 s: they move the percent, and would
        // push the lines worth reading out of the tail.
        if !matches!(line, Line::Progress { .. }) {
            if self.log_tail.len() == TAIL {
                self.log_tail.pop_front();
            }
            self.log_tail.push_back(kept);
        }
        let current = self.bsps.get(self.at).copied();
        let mine = |b: u16| current == Some(b);
        match line {
            Line::Booting => self.step(0.02, "booting the game to its files"),
            Line::Starting { bsp } if mine(bsp) => self.step(0.05, "tracing the transport and baking"),
            Line::Transport { bsp } if mine(bsp) => self.step(0.5, "transport traced; baking the pages"),
            Line::Preview { bsp } if mine(bsp) => self.step(0.6, "preview written; refining"),
            Line::Ended { bsp, status } if mine(bsp) => {
                self.step(0.98, &status);
                self.ended = Some(status);
            }
            Line::NoLightmap { bsp } if mine(bsp) => {
                self.step(0.98, "no lightmap");
                self.ended = Some("no lightmap".into());
            }
            Line::Progress { percent, left_s } => {
                // Between the start's 5% and the end's 98%.
                self.frac = self.frac.max(0.05 + 0.93 * f32::from(percent) / 100.0);
                self.progressed = true;
                self.left_s = left_s;
            }
            Line::Failed { why, .. } => self.last_failure = Some(why),
            _ => {}
        }
    }

    /// A phase line: its name, and its fraction until progress lines say it.
    fn step(&mut self, frac: f32, phase: &str) {
        if !self.progressed || frac >= 0.98 {
            self.frac = self.frac.max(frac);
        }
        self.phase = phase.to_owned();
    }

    /// The BSP baking ended: the next one is up.
    pub(crate) fn exited(&mut self, exit: Exit) {
        let Some(bsp) = self.bsp() else { return };
        let said = self.ended.take();
        let outcome = match exit {
            Exit::Ok => said.unwrap_or_else(|| "baked".into()),
            Exit::Status(s) => {
                let why = self.last_failure.take().unwrap_or_else(|| format!("the bake ended ({s})"));
                self.error.get_or_insert_with(|| format!("BSP {bsp}: {why}"));
                "failed".into()
            }
            Exit::Spawn(e) => {
                self.error.get_or_insert_with(|| format!("BSP {bsp}: the bake could not start ({e})"));
                "failed".into()
            }
        };
        self.results.push((bsp, outcome));
        self.last_failure = None;
        self.at += 1;
        self.frac = 0.0;
        self.progressed = false;
        self.left_s = None;
    }

    /// Every bake ended or the bake was `cancelled`: the hold is dropped.
    /// `active` is the map's BSP drawn now. True when its world must reload
    /// (it was held on retail, or has a new bundle).
    pub(crate) fn finish(&mut self, cancelled: bool, active: Option<(&str, u16)>) -> bool {
        if self.state != State::Running {
            return false;
        }
        let active = active.filter(|(m, _)| recipe::bare_map(m) == self.map).map(|(_, b)| b);
        let reload = active.is_some_and(|b| self.held.contains(&b));
        self.held.clear();
        self.frac = 0.0;
        self.left_s = None;
        if cancelled {
            self.state = State::Cancelled;
            self.phase = "cancelled; back to the lightmaps it had".into();
        } else if self.error.is_some() || self.results.iter().any(|(_, r)| r == "failed") {
            self.state = State::Failed;
            self.phase = "failed; the game keeps the lightmaps it had".into();
        } else if reload {
            self.state = State::Reloading;
            self.awaiting = active;
            self.phase = "swapping the new lightmaps in".into();
        } else {
            self.state = State::Done;
            self.phase = "baked; the other BSPs take theirs at their next load".into();
        }
        reload
    }

    /// `map`'s BSP `bsp` loaded its world: a reload waiting on it is done.
    pub(crate) fn loaded(&mut self, map: &str, bsp: u16) {
        if self.state == State::Reloading && self.awaiting == Some(bsp) && recipe::bare_map(map) == self.map {
            self.state = State::Done;
            self.awaiting = None;
            self.phase = "swapped in".into();
        }
    }

    /// Whether `map`'s BSP `bsp` draws retail lightmaps for this bake.
    /// Never under Dynamic, which draws no baked page: it keeps drawing the
    /// live sun and sky while the bake runs (`holds_in`).
    pub(crate) fn holds(&self, map: &str, bsp: u16) -> bool {
        self.holds_in(map, bsp, crate::dynamic_prep::chosen())
    }

    pub(crate) fn holds_in(&self, map: &str, bsp: u16, dynamic: bool) -> bool {
        !dynamic && self.state == State::Running && self.held.contains(&bsp) && recipe::bare_map(map) == self.map
    }

    /// The whole bake's progress, 0 to 100.
    pub(crate) fn percent(&self) -> u8 {
        match self.state {
            State::Idle => 0,
            State::Reloading | State::Done => 100,
            _ => {
                let n = self.bsps.len().max(1) as f32;
                let done = (self.at as f32 + self.frac) / n;
                (done * 100.0).clamp(0.0, 99.0) as u8
            }
        }
    }

    /// `lighting.state`'s `rebake` fields.
    pub(crate) fn json(&self) -> Value {
        json!({
            "state": self.state.name(),
            "running": self.state == State::Running,
            "map": (!self.map.is_empty()).then_some(&self.map),
            "bsps": self.bsps,
            "bsp": self.bsp(),
            "phase": self.phase,
            "percent": self.percent(),
            "bsp_seconds_left": self.left_s,
            "log_tail": self.log_tail,
            "error": self.error,
            "results": self.results.iter().map(|(b, r)| json!({"bsp": b, "result": r})).collect::<Vec<_>>(),
            "retail_while_baking": self.held,
            "note": (self.state == State::Running).then_some(BAKING_WHY),
        })
    }
}

/// The command that bakes `map`'s BSP `bsp` with `env`, under `nice` where
/// the system has it, reading the game's frame times from `pressure`.
pub(crate) fn command(env: &BakeEnv, map: &str, bsp: u16, nice: bool, pressure: Option<&std::path::Path>) -> Command {
    let mut c = if nice {
        let mut c = Command::new(NICE_BIN);
        c.args(["-n", NICE]).arg(&env.exe);
        c
    } else {
        Command::new(&env.exe)
    };
    c.args(env.bake_args(map, bsp)).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(tier) = &env.tier {
        c.env("H2_TIER", tier);
    }
    if let Some(p) = pressure {
        c.env(PRESSURE_ENV, p);
    }
    c
}

/// The game's interval before this rebake, the pressure file's baseline:
/// taken at [`start`], or at the first write that has one.
static BASELINE: Mutex<Option<f32>> = Mutex::new(None);

/// The pressure file for this process's bakes.
fn pressure_path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("h2-rebake-{}.pressure", std::process::id()))
}

/// Writes the pressure file (staged and renamed, so the child never reads
/// half a line) every [`PRESSURE_EVERY`] until `stop`, then removes it.
fn write_pressure(path: std::path::PathBuf, stop: Arc<AtomicBool>) {
    let staged = path.with_extension("pressure.tmp");
    while !stop.load(Ordering::SeqCst) {
        let (recent, median) = agent_proto::rebake::frame_times();
        let baseline = {
            let mut b = BASELINE.lock().unwrap_or_else(|e| e.into_inner());
            if b.is_none() {
                *b = median;
            }
            *b
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let line = agent_proto::rebake::pressure_line(now, recent, baseline);
        if std::fs::write(&staged, line).is_ok() {
            let _ = std::fs::rename(&staged, &path);
        }
        std::thread::sleep(PRESSURE_EVERY);
    }
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&staged);
}

static JOB: Mutex<Job> = Mutex::new(Job::idle());
static CANCEL: AtomicBool = AtomicBool::new(false);
static CHILD: Mutex<Option<Child>> = Mutex::new(None);

fn job<T>(f: impl FnOnce(&mut Job) -> T) -> T {
    f(&mut JOB.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The game's side the thread calls: the map's BSP drawn now, and the
/// reload of its world (`lightmap_state`).
pub(crate) struct Hooks {
    pub active: fn() -> Option<(String, u16)>,
    pub reload: fn(),
}

/// Starts `plan` beside the game: holds its BSPs on retail, reloads the
/// active one's world when it is one of them, and bakes on a thread. Errs
/// while a bake runs or when the thread can't start.
pub(crate) fn start(plan: Handoff, env: BakeEnv, hooks: Hooks) -> Result<(), String> {
    job(|j| j.start(&plan))?;
    CANCEL.store(false, Ordering::SeqCst);
    // The game's pace before the bake, which the bake holds to.
    *BASELINE.lock().unwrap_or_else(|e| e.into_inner()) = agent_proto::rebake::frame_times().1;
    let map = recipe::bare_map(&plan.map);
    // The world reloads to hold retail lightmaps, which Dynamic never draws.
    if !crate::dynamic_prep::chosen() && (hooks.active)().is_some_and(|(m, b)| recipe::bare_map(&m) == map && plan.bsps.contains(&b)) {
        (hooks.reload)();
    }
    logging::info!(target: "native_world", "rebake: baking {} BSP {:?} beside the game; retail lightmaps until done", map, plan.bsps);
    let (active, reload) = (hooks.active, hooks.reload);
    let spawned = std::thread::Builder::new().name("rebake".into()).spawn(move || run(&plan, &env, &hooks));
    if let Err(e) = spawned {
        let why = format!("the bake's thread could not start ({e})");
        let now = active();
        let back = job(|j| {
            j.error = Some(why.clone());
            j.finish(false, now.as_ref().map(|(m, b)| (m.as_str(), *b)))
        });
        if back {
            reload();
        }
        return Err(why);
    }
    Ok(())
}

/// The thread: each BSP's bake in turn, then the swap.
fn run(plan: &Handoff, env: &BakeEnv, hooks: &Hooks) {
    let nice = cfg!(unix) && std::path::Path::new(NICE_BIN).is_file();
    for &bsp in &plan.bsps {
        if CANCEL.load(Ordering::SeqCst) {
            break;
        }
        let exit = bake_one(env, &plan.map, bsp, nice);
        if CANCEL.load(Ordering::SeqCst) {
            break;
        }
        job(|j| j.exited(exit));
    }
    let cancelled = CANCEL.load(Ordering::SeqCst);
    let active = (hooks.active)();
    let reload = job(|j| j.finish(cancelled, active.as_ref().map(|(m, b)| (m.as_str(), *b))));
    let said = job(|j| format!("rebake: {} ({})", j.state.name(), j.error.clone().unwrap_or_else(|| j.phase.clone())));
    logging::info!(target: "native_world", "{said}");
    if reload {
        (hooks.reload)();
    }
}

/// One BSP's bake process, its output fed to the job line by line.
fn bake_one(env: &BakeEnv, map: &str, bsp: u16, nice: bool) -> Exit {
    let pressure = pressure_path();
    let mut child = match command(env, map, bsp, nice, Some(&pressure)).spawn() {
        Ok(c) => c,
        Err(e) => return Exit::Spawn(e.to_string()),
    };
    let stop = Arc::new(AtomicBool::new(false));
    let writer = {
        let stop = stop.clone();
        std::thread::Builder::new()
            .name("rebake pressure".into())
            .spawn(move || write_pressure(pressure, stop))
            .ok()
    };
    let (tx, rx) = mpsc::channel::<String>();
    let readers: Vec<_> = [
        child.stdout.take().map(|o| Box::new(o) as Box<dyn Read + Send>),
        child.stderr.take().map(|e| Box::new(e) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(|pipe| {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(pipe).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        })
    })
    .collect();
    drop(tx);
    *CHILD.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
    if CANCEL.load(Ordering::SeqCst) {
        kill_child();
    }
    for line in rx {
        job(|j| j.line(&line));
    }
    for r in readers {
        let _ = r.join();
    }
    stop.store(true, Ordering::SeqCst);
    if let Some(w) = writer {
        let _ = w.join();
    }
    let Some(mut child) = CHILD.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return Exit::Status("gone".into());
    };
    match child.wait() {
        Ok(s) if s.success() => Exit::Ok,
        Ok(s) => Exit::Status(s.to_string()),
        Err(e) => Exit::Status(e.to_string()),
    }
}

fn kill_child() {
    if let Some(c) = CHILD.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let _ = c.kill();
    }
}

/// Stops the running bake: its process is killed, and the thread drops
/// the hold and reloads the active BSP's world to what it had. Errs when
/// no bake runs.
pub(crate) fn cancel() -> Result<Value, String> {
    if job(|j| j.state) != State::Running {
        return Err("no bake is running".into());
    }
    CANCEL.store(true, Ordering::SeqCst);
    kill_child();
    let mut v = state();
    v["cancelling"] = json!(true);
    Ok(v)
}

/// Whether a rebake runs now.
pub(crate) fn running() -> bool {
    job(|j| j.state == State::Running)
}

/// Whether `map`'s BSP `bsp` draws retail lightmaps while its rebake runs
/// (`relight::load_bundle`).
pub(crate) fn holds_retail(map: &str, bsp: u16) -> bool {
    job(|j| j.holds(map, bsp))
}

/// `map`'s BSP `bsp` loaded its world (`lightmap_state::loaded`).
pub(crate) fn loaded(map: &str, bsp: u16) {
    job(|j| j.loaded(map, bsp));
}

/// The rebake's state for `lighting.state`.
pub(crate) fn state() -> Value {
    job(|j| j.json())
}

#[cfg(test)]
mod tests;
