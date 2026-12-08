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
//! The launch rebuild's `menu` share is for menus: pieces of about 4 ms at
//! an 80% duty, held only past 50 ms frames, on `--memory balanced`.
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use agent_proto::rebake::{BakeEnv, Handoff};
use level_packs::lightmap_recipe as recipe;
use serde_json::{Value, json};

// The pure parts live in `level-light` (the state machine and the line reader).
pub(crate) use level_light::rebake_job::{BAKING_WHY, Exit, Job, Plan, State};

/// The bake's niceness: below the game's threads, so the game keeps its
/// frame rate while the bake takes the rest of the CPU.
pub(crate) const NICE: &str = "10";
pub(crate) const NICE_BIN: &str = "/usr/bin/nice";
/// The variable naming the pressure file (`light_bake::pace::PRESSURE_ENV`).
pub(crate) const PRESSURE_ENV: &str = "H2_BAKE_PRESSURE";
/// How often the pressure file is written.
const PRESSURE_EVERY: Duration = Duration::from_millis(100);

/// The command that bakes `map`'s BSP `bsp` with `env`, under `nice` where
/// the system has it, reading the game's frame times from `pressure`.
pub(crate) fn command(env: &BakeEnv, map: &str, bsp: u16, nice: bool, pressure: Option<&std::path::Path>) -> Command {
    command_with(env, map, bsp, nice, pressure, Opts::default())
}

/// How a bake runs: its GPU share and whether it keeps a bundle of the
/// BSP's state of the same tier (`--resume`). `lighting.rebake` and the
/// debug menu run at `low` with no resume; the rebuild at launch
/// (`auto_rebake`) picks the share by the game's phase and resumes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Opts {
    pub share: &'static str,
    pub resume: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { share: "low", resume: false }
    }
}

/// [`command`] with `opts`.
pub(crate) fn command_with(env: &BakeEnv, map: &str, bsp: u16, nice: bool, pressure: Option<&std::path::Path>, opts: Opts) -> Command {
    let mut c = if nice {
        let mut c = Command::new(NICE_BIN);
        c.args(["-n", NICE]).arg(&env.exe);
        c
    } else {
        Command::new(&env.exe)
    };
    c.args(env.bake_args_with(map, bsp, opts.share, opts.resume)).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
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
    start_with(plan, env, hooks, Opts::default())
}

/// [`start`] with `opts` (the rebuild at launch's share and resume).
pub(crate) fn start_with(plan: Handoff, env: BakeEnv, hooks: Hooks, opts: Opts) -> Result<(), String> {
    job(|j| j.start(&Plan { map: plan.map.clone(), bsps: plan.bsps.clone() }))?;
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
    let spawned = std::thread::Builder::new().name("rebake".into()).spawn(move || run(&plan, &env, &hooks, opts));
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
fn run(plan: &Handoff, env: &BakeEnv, hooks: &Hooks, opts: Opts) {
    let nice = cfg!(unix) && std::path::Path::new(NICE_BIN).is_file();
    for &bsp in &plan.bsps {
        if CANCEL.load(Ordering::SeqCst) {
            break;
        }
        let exit = bake_one(env, &plan.map, bsp, nice, opts);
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
fn bake_one(env: &BakeEnv, map: &str, bsp: u16, nice: bool, opts: Opts) -> Exit {
    let pressure = pressure_path();
    let mut child = match command_with(env, map, bsp, nice, Some(&pressure), opts).spawn() {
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
/// (`relight::level_bake`).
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

/// While a bake runs, how far its BSP is (0 to 1) and the time it said it
/// has left (`auto_rebake`'s progress).
pub(crate) fn progress() -> Option<(f32, Option<u64>)> {
    job(|j| (j.state == State::Running).then_some((j.frac, j.left_s)))
}

/// How the last bake ended: its state, each BSP's result and its error.
pub(crate) fn outcome() -> (State, Vec<(u16, String)>, Option<String>) {
    job(|j| (j.state, j.results.clone(), j.error.clone()))
}

#[cfg(test)]
mod tests;
