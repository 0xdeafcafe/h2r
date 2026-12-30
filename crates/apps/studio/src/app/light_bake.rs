//! The Light tool's Bake (docs/apps/studio/light-lens.md, "Bake"): the
//! map's lightmaps baked by `h2 lighting lightmaps` as a background job
//! (`app::jobs`, catalogue key [`BAKE_LIGHTMAPS`]), its log read into
//! each BSP's phases and outcome, and the paired game told to reread
//! `<data>/lightmaps` (`lighting.reload`) when a bake succeeds.
//!
//! ```text
//! lighting.bake ──> job bake-lightmaps ──> h2 lighting lightmaps <map> [--bsp N | --all] --tier T --data D
//!       │                                        │ stdout/stderr lines (the job's log)
//!       └─ BakeRun {job, map, ...}  <── parse ───┘ "baking at", "phases, memory", "baked in"
//! success ──> reload outbox ──> Play: lighting.reload on the paired game ──> reload state
//!             (the baked map only)            on another map: skipped (`LightBake::reload_refusal`)
//!                                                      └─ answered: the run's `applied_ms`
//! ```
//!
//! The game never bakes; Studio runs the bake beside it and the game's
//! active BSP swaps in the new lighting (the map stays loaded). No button
//! asks for it. With no game paired nothing is sent: the next game start
//! reads the bundle. `lighting.reload` also takes `pages` for a swap of
//! some lightmap pages at a time (docs/extensions/agent/agent-api.md).
//!
//! Only a level made in ick bakes ([`gate`]): Halo 1, 2 and 3 maps keep the
//! lighting they shipped with, and [`App::light_bake_start`] and
//! [`App::light_recipe_write`] refuse them, whoever asks.
use std::path::PathBuf;

use agent_proto::discover::MapMatch;
use serde_json::{Value, json};

use super::App;
use super::jobs::BAKE_LIGHTMAPS;
use super::light_recipe::{self, RecipeEdit};

pub mod gate;
pub mod play_copy;

/// The tiers `h2 lighting lightmaps --tier` takes
/// (`level_packs::lightmap_recipe::Tier`).
pub const TIERS: [&str; 3] = ["draft", "standard", "final"];
/// The tier a bake from the lens runs at unless asked otherwise.
pub const DEFAULT_TIER: &str = "standard";
/// The longest `lighting.bake.result {wait_ms}` holds the call.
pub const MAX_WAIT_MS: u64 = 60_000;

/// Which BSPs a bake takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bsps {
    One(u16),
    All,
}

/// What a bake is asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct BakeAsk {
    /// The map's bare name (`ascension`).
    pub map: String,
    pub bsps: Bsps,
    pub tier: String,
    /// Only these lightmap pages of the BSP (`--pages`); empty: all.
    pub pages: Vec<u32>,
    /// Run low: niced, a share of the GPU (`--gpu-share low`, `--memory low`).
    pub background: bool,
    /// `--memory` (`low`, `balanced`, `high`); `None`: the verb's default.
    /// A background bake's `low` wins.
    pub memory: Option<String>,
    /// `--resume`: a bundle of the same tier of the same state is kept too
    /// (the queue's "Skip maps already up to date").
    pub resume: bool,
}

impl BakeAsk {
    /// What the Bake confirm asks, in the editor's words.
    pub fn question(&self) -> String {
        let which = match self.bsps {
            Bsps::All => "every BSP of".to_owned(),
            Bsps::One(n) => format!("BSP {n} of"),
        };
        format!("Bake {which} {} at {}? About 6 seconds a BSP.", self.map, self.tier)
    }
}

/// One bake Studio started: its background job and what it was asked.
#[derive(Clone, Debug)]
pub struct BakeRun {
    pub job: u64,
    pub ask: BakeAsk,
    /// The recipe saves before it started (`LightBake::recipe_saves`): a
    /// success clears "rebake needed" for saves it covers.
    recipe_saves: u64,
    /// Its success has been handed on (the reload asked, the mark cleared).
    settled: bool,
    /// When the paired game took the bundle (unix ms), once it answered
    /// the swap (`lighting.reload`); none with no game paired.
    pub applied_ms: Option<u64>,
    /// Why its swap was not asked of the paired game: the game plays
    /// another map, or none known (`Play::send_lighting_reload`).
    pub reload_skipped: Option<String>,
}

/// How far a finished bake's lightmaps have got: on disk, on their way to
/// the paired game, or in it.
#[derive(Clone, Debug, PartialEq)]
pub enum Landing {
    /// The bundle is written; no game has it (none paired, or no answer).
    Written,
    /// Written; the paired game has been asked, or will be, and has not answered.
    Waiting,
    /// The paired game swapped the bundle in.
    Applied,
    /// Written; the paired game plays another map, and why.
    Skipped(String),
}

/// Whether `a` and `b` name one map (case, path and `.map` ignored).
pub fn same_map(a: &str, b: &str) -> bool {
    MapMatch::of(Some(a), Some(b)) == MapMatch::Same
}

/// The Bake pane's progress line for a bake of `bake_map`, seen from the
/// open map `open`: the bake's own progress when it is `open`'s, else it
/// says which map bakes (`B is not baking · A is baking: Baking BSP 0 ...`).
pub fn progress_line(open: &str, bake_map: &str, progress: &str) -> String {
    if same_map(open, bake_map) {
        progress.to_owned()
    } else {
        format!("{open} is not baking \u{b7} {bake_map} is baking: {progress}")
    }
}

/// The Cancel button's text: it stops the bake of `bake_map` (a queue's
/// whole queue), and names that map when it is not the open one.
pub fn cancel_label(open: &str, bake_map: &str, queued: bool) -> String {
    match (same_map(open, bake_map), queued) {
        (true, false) => "Cancel".to_owned(),
        (true, true) => "Cancel queue".to_owned(),
        (false, false) => format!("Cancel {bake_map}'s bake"),
        (false, true) => format!("Cancel queue ({bake_map} is baking)"),
    }
}

/// Why Bake of `open` is off: its own bake runs, another map's does
/// (`other`), or a queue has the GPU. `None` when it may start.
pub fn bake_off_reason(open: &str, own_running: bool, other: Option<&str>, queued: bool) -> Option<String> {
    if let Some(other) = other {
        Some(format!("{other} is baking: cancel it or wait, then bake {open}"))
    } else if queued {
        Some("A bake queue is running".to_owned())
    } else if own_running {
        Some(format!("{open} is baking"))
    } else {
        None
    }
}

/// The head line of a finished bake of `map`: the outcome with the map's
/// name, and for a success where its lightmaps are (`landing`).
pub fn result_head(map: &str, state: &str, error: Option<&str>, seconds: f64, landing: &Landing) -> String {
    match (state, error) {
        ("success", _) => {
            let end = match landing {
                Landing::Applied => "live in the game".to_owned(),
                Landing::Waiting => "written, waiting for the game to reload".to_owned(),
                Landing::Skipped(why) => format!("written, not live: {why}"),
                Landing::Written => "written".to_owned(),
            };
            format!("Baked {map} in {seconds:.1} s \u{b7} {end}")
        }
        ("stopped", _) => format!("Cancelled {map} after {seconds:.1} s"),
        (_, Some(e)) => format!("{map} failed: {e}"),
        _ => format!("{map} failed (see Jobs)"),
    }
}

impl BakeRun {
    /// Where this bake's lightmaps are, once it has succeeded; `pending`
    /// when the paired game's reload of it is queued or in flight.
    pub fn landing(&self, pending: bool) -> Landing {
        match (self.applied_ms, &self.reload_skipped) {
            (Some(_), _) => Landing::Applied,
            (None, Some(why)) => Landing::Skipped(why.clone()),
            _ if pending || !self.settled => Landing::Waiting,
            _ => Landing::Written,
        }
    }

    /// The reload phase: `applied`, `skipped` (another map), `waiting`
    /// (the bake runs) or `not_applied` (no game, or no answer yet).
    pub fn reload_json(&self) -> Value {
        match (self.applied_ms, &self.reload_skipped) {
            (Some(at), _) => json!({"state": "applied", "at_ms": at}),
            (None, Some(why)) => json!({"state": "skipped", "why": why}),
            _ if !self.settled => json!({"state": "waiting"}),
            _ => json!({"state": "not_applied"}),
        }
    }
}

/// Where the last `lighting.reload` of the paired game stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Reload {
    #[default]
    Idle,
    /// Asked; waiting for the game's answer.
    Sending,
    /// The game reloads the active BSP's world; its `lighting.state`
    /// answer as it was when asked.
    Done(Value),
    /// Not sent, or refused, and why.
    Refused(String),
}

impl Reload {
    pub fn json(&self) -> Value {
        match self {
            Reload::Idle => json!({"state": "idle"}),
            Reload::Sending => json!({"state": "sending"}),
            Reload::Done(v) => json!({"state": "done", "bsps": bsp_hashes(v)}),
            Reload::Refused(why) => json!({"state": "refused", "why": why}),
        }
    }

    /// One line for the lens.
    pub fn line(&self) -> Option<String> {
        match self {
            Reload::Idle => None,
            Reload::Sending => Some("Reloading the game's lightmaps...".into()),
            Reload::Done(_) => Some("The game takes the new lightmaps".into()),
            Reload::Refused(why) => Some(format!("Not reloaded: {why}")),
        }
    }
}

/// Each BSP of a `lighting.state` answer: its map, index, source and hashes.
fn bsp_hashes(state: &Value) -> Value {
    let bsps = state["bsps"].as_array().cloned().unwrap_or_default();
    Value::Array(
        bsps.iter()
            .map(|b| {
                json!({"map": b["map"], "bsp": b["bsp"], "source": b["source"],
                       "hash": b["hash"], "bundle_hash": b["bundle_hash"], "tier": b["tier"]})
            })
            .collect(),
    )
}

/// The lens's bake state, kept on the app so the window and the API share it.
pub struct LightBake {
    runs: Vec<BakeRun>,
    pub reload: Reload,
    /// A reload of the paired game waits for the link (`play` takes it).
    pub reload_outbox: bool,
    /// The bake whose swap `reload_outbox` asks, and the one in flight.
    pub reload_for: Option<u64>,
    pub reload_inflight: Option<u64>,
    /// The lens's picks: one BSP or all, and the tier.
    pub pick_bsp: i32,
    pub pick_all: bool,
    pub pick_tier: usize,
    /// The lens's last refusal or save, under its rows.
    pub note: Option<String>,
    /// A Bake the Light tool's button asked and the confirm dialog is
    /// waiting on; `lighting.bake {confirm}` settles it.
    pub confirm: Option<BakeAsk>,
    /// A bake failed: the window opens its log in Jobs (`ui`
    /// takes this once).
    pub show_log: Option<u64>,
    /// The recipe editor of the tool's map, read on first show.
    pub recipe: Option<Result<RecipeEdit, String>>,
    /// Recipe writes so far; a bake started after the last one clears
    /// [`Self::rebake_needed`] when it succeeds.
    recipe_saves: u64,
    pub rebake_needed: bool,
    /// Where recipes are read and written (`light_recipe::RecipeStore`).
    pub store: Box<dyn light_recipe::RecipeStore>,
    /// The level's lighting kept current in the background (`light_bake_auto`).
    pub auto: super::light_bake_auto::Auto,
    /// The "Generate lightmaps" queue and its dialog (`light_queue`).
    pub queue: super::light_queue::Queue,
    pub dialog: super::light_queue::Dialog,
    /// Which maps bake, read from their packages ([`gate`]).
    pub gate: gate::Gate,
    /// The last copy shown and the bake it is lit by ([`play_copy`]).
    pub shown: play_copy::Shown,
}

impl Default for LightBake {
    fn default() -> Self {
        Self {
            runs: Vec::new(),
            reload: Reload::Idle,
            reload_outbox: false,
            reload_for: None,
            reload_inflight: None,
            pick_bsp: 0,
            pick_all: false,
            pick_tier: TIERS.iter().position(|t| *t == DEFAULT_TIER).unwrap_or(1),
            note: None,
            confirm: None,
            show_log: None,
            recipe: None,
            recipe_saves: 0,
            rebake_needed: false,
            store: Box::new(light_recipe::PackageStore::default()),
            auto: Default::default(),
            queue: Default::default(),
            dialog: Default::default(),
            gate: Default::default(),
            shown: Default::default(),
        }
    }
}

impl LightBake {
    /// The newest bake started, if any.
    pub fn last(&self) -> Option<&BakeRun> {
        self.runs.last()
    }

    /// The bake of background job `job`.
    pub fn run(&self, job: u64) -> Option<&BakeRun> {
        self.runs.iter().find(|r| r.job == job)
    }

    /// The newest bake of `map` (any map name form [`same_map`] equates).
    pub fn run_for(&self, map: &str) -> Option<&BakeRun> {
        self.runs.iter().rev().find(|r| same_map(&r.ask.map, map))
    }

    /// Where bake `job`'s lightmaps are (see [`Landing`]).
    pub fn landing(&self, job: u64) -> Option<Landing> {
        let pending = (self.reload_outbox && self.reload_for == Some(job)) || self.reload_inflight == Some(job);
        self.run(job).map(|r| r.landing(pending))
    }

    /// Recipe writes so far.
    pub fn recipe_saves(&self) -> u64 {
        self.recipe_saves
    }

    /// The newest bake's job.
    pub fn running_job(&self) -> Option<u64> {
        self.runs.iter().rev().find(|r| !r.settled).map(|r| r.job)
    }

    /// A recipe was written: the bundles on disk are of another state.
    pub fn recipe_saved(&mut self) {
        self.recipe_saves += 1;
        self.rebake_needed = true;
    }

    /// Why the paired game is not asked to reload bake `job`, or `None`
    /// when it may be: a reload only applies to its own map. `game` is the
    /// paired game's map; a reload not tied to a bake (`job` none) is sent.
    pub fn reload_refusal(&self, job: Option<u64>, game: Option<&str>) -> Option<String> {
        let map = self.run(job?)?.ask.map.as_str();
        match (MapMatch::of(Some(map), game), game) {
            (MapMatch::Same, _) => None,
            (_, Some(game)) if !game.is_empty() => {
                Some(format!("the bake is of {map}; the paired game plays {game}"))
            }
            _ => Some(format!("the bake is of {map}; the paired game's map is not known")),
        }
    }

    /// Records that bake `job`'s reload was not asked, and why.
    pub fn skip_reload(&mut self, job: u64, why: String) {
        if let Some(run) = self.runs.iter_mut().find(|r| r.job == job) {
            run.reload_skipped = Some(why);
        }
    }
}

/// A parsed BSP of a bake's log.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BspOutcome {
    pub bsp: u16,
    /// `running`, `baked`, `kept`, `none` (no lightmap) or `failed`.
    pub state: String,
    pub tier: Option<String>,
    pub seconds: Option<f64>,
    pub bytes: Option<u64>,
    /// The bake's memory profile and its steps (`  phases, memory M: ...`).
    pub memory: Option<String>,
    pub phases: Option<String>,
    /// The transport's steps, when this run traced it (the first bake
    /// after a trace change).
    pub transport_phases: Option<String>,
    /// The `.h2lm` written.
    pub bundle: Option<PathBuf>,
    pub error: Option<String>,
}

impl BspOutcome {
    pub fn json(&self) -> Value {
        json!({
            "bsp": self.bsp,
            "state": self.state,
            "tier": self.tier,
            "seconds": self.seconds,
            "bytes": self.bytes,
            "memory": self.memory,
            "phases": self.phases.as_deref().map(phase_list),
            "phases_line": self.phases,
            "transport_phases": self.transport_phases,
            "bundle": self.bundle,
            "error": self.error,
        })
    }

    /// One line for the lens.
    pub fn line(&self) -> String {
        let tier = self.tier.as_deref().unwrap_or("");
        match self.state.as_str() {
            "running" => format!("BSP {}: baking", self.bsp),
            "none" => format!("BSP {}: no lightmap", self.bsp),
            "failed" => {
                format!("BSP {}: failed: {}", self.bsp, self.error.as_deref().unwrap_or("see Jobs"))
            }
            state => format!(
                "BSP {} {tier}: {state} in {:.1} s, {}",
                self.bsp,
                self.seconds.unwrap_or(0.0),
                megabytes(self.bytes.unwrap_or(0))
            ),
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

/// A phases line's steps: `setup 0.12 s, raster 0.30 s, ...; 3 groups`
/// as `[{name, seconds}]`, with the text after `;` dropped.
pub fn phase_list(line: &str) -> Value {
    let steps = line.split(';').next().unwrap_or("");
    Value::Array(
        steps
            .split(", ")
            .filter_map(|step| {
                let step = step.trim();
                let step = step.strip_suffix(" s").unwrap_or(step);
                let (name, secs) = step.rsplit_once(' ')?;
                let seconds: f64 = secs.parse().ok()?;
                Some(json!({"name": name, "seconds": seconds}))
            })
            .collect(),
    )
}

/// `<name> BSP <n><rest>`: the BSP index and what follows its digits.
fn bsp_of(text: &str) -> Option<(u16, &str)> {
    let (_, after) = text.split_once(" BSP ")?;
    let digits = after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len());
    let n = after[..digits].parse().ok()?;
    Some((n, &after[digits..]))
}

/// The first bake of a version gets the game ready before it bakes, which
/// can take minutes: true while the log shows that and no BSP has begun.
pub fn getting_game_ready<'a>(lines: impl IntoIterator<Item = &'a str>) -> bool {
    let mut ready = false;
    for line in lines {
        if line.starts_with("lightmaps: ") {
            return false;
        }
        ready |= line.starts_with("lift: ") || line.starts_with("tier: clang's background build is running");
    }
    ready
}

/// Each BSP's outcome from a bake's log lines, in the order they started
/// (`h2 lighting lightmaps` prints "baking at" as a BSP starts, its
/// bundle path and "phases, memory" lines, then "<status> in <s> s,
/// <bytes> bytes" as it ends).
pub fn parse_log<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<BspOutcome> {
    let mut out: Vec<BspOutcome> = Vec::new();
    let mut current: Option<usize> = None;
    let index = |out: &mut Vec<BspOutcome>, bsp: u16| match out.iter().position(|o| o.bsp == bsp) {
        Some(i) => i,
        None => {
            out.push(BspOutcome { bsp, state: "running".into(), ..Default::default() });
            out.len() - 1
        }
    };
    for line in lines {
        if let Some(rest) = line.strip_prefix("  ") {
            let Some(i) = current else { continue };
            let rest = rest.trim();
            if let Some(phases) = rest.strip_prefix("phases, memory ") {
                if let Some((memory, steps)) = phases.split_once(": ") {
                    out[i].memory = Some(memory.to_owned());
                    out[i].phases = Some(steps.to_owned());
                }
            } else if rest.ends_with(".h2lm") {
                out[i].bundle = Some(PathBuf::from(rest));
            }
            continue;
        }
        let tagged = line.strip_prefix("lightmaps: ");
        let Some((bsp, rest)) = bsp_of(tagged.unwrap_or(line)) else { continue };
        if tagged.is_none() {
            if let Some(phases) = rest.strip_prefix(": transport phases: ") {
                let i = index(&mut out, bsp);
                out[i].transport_phases = Some(phases.to_owned());
            }
            continue;
        }
        let i = index(&mut out, bsp);
        current = Some(i);
        let o = &mut out[i];
        if let Some(tier) = rest.strip_prefix(": baking at ") {
            o.state = "running".into();
            o.tier = Some(tier.to_owned()).filter(|t| TIERS.contains(&t.as_str()));
        } else if rest == ": no lightmap" {
            o.state = "none".into();
        } else if let Some(failed) = rest.strip_prefix(": failed in ") {
            o.state = "failed".into();
            let (secs, why) = failed.split_once(" s: ").unwrap_or((failed, ""));
            o.seconds = secs.parse().ok();
            o.error = Some(why.to_owned()).filter(|w| !w.is_empty());
        } else if let Some(end) = rest.strip_prefix(' ') {
            // `<tier>: <status> in <s> s, <bytes> bytes`
            let Some((tier, said)) = end.split_once(": ") else { continue };
            let Some((status, rest)) = said.split_once(" in ") else { continue };
            o.state = status.to_owned();
            o.tier = Some(tier.to_owned());
            let (secs, bytes) = rest.split_once(" s, ").unwrap_or((rest, ""));
            o.seconds = secs.parse().ok();
            o.bytes = bytes.strip_suffix(" bytes").and_then(|b| b.parse().ok());
        }
    }
    out
}

/// A bake's life as separate phases, read from its job's log
/// (docs/apps/studio/light-bake-background.md, "A bake's phases"). Each
/// is kept apart so a failure says where it happened: a bake that never
/// started, one that panicked, one cleaned up after a stop, one that wrote
/// its bundles, and the game's reload of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Phases {
    /// The bake process started (unix ms): the job's `<label> started, pid
    /// N` line (`jobs::task::ChildJob`).
    pub started_ms: Option<u64>,
    /// The first panic on stderr (unix ms, the panic line and its message).
    /// Later stderr lines are the unwind's, not the cause.
    pub panic: Option<(u64, String)>,
    /// The job ended and its process was reaped (unix ms) and how:
    /// `success`, `failed` or `stopped`.
    pub cleanup: Option<(u64, String)>,
    /// The bundles written.
    pub output: Vec<PathBuf>,
}

/// The marker `jobs::task::ChildJob` logs once its process runs.
pub const STARTED: &str = " started, pid ";

impl Phases {
    /// The phases of a job's log lines (`{at, stream, text}`) and its BSPs.
    pub fn read(lines: &[Value], bsps: &[BspOutcome]) -> Phases {
        let at = |l: &Value| l["at"].as_u64().unwrap_or(0);
        let text = |l: &Value| l["text"].as_str().unwrap_or_default().to_owned();
        let system = |l: &&Value| l["stream"] == "system";
        let started_ms = lines.iter().filter(system).find(|l| text(l).contains(STARTED)).map(at);
        let stderr: Vec<&Value> = lines.iter().filter(|l| l["stream"] == "stderr").collect();
        let panic = stderr.iter().position(|l| text(l).contains("panicked at")).map(|i| {
            let line = text(stderr[i]);
            // Rust writes the message on the next line when the location
            // ends with a colon.
            let message = match stderr.get(i + 1) {
                Some(next) if line.trim_end().ends_with(':') => format!("{} {}", line.trim_end(), text(next)),
                _ => line,
            };
            (at(stderr[i]), message)
        });
        let cleanup = lines
            .iter()
            .filter(system)
            .rfind(|l| matches!(l["text"].as_str(), Some("success" | "failed" | "stopped")))
            .map(|l| (at(l), text(l)));
        let output = bsps.iter().filter_map(|b| b.bundle.clone()).collect();
        Phases { started_ms, panic, cleanup, output }
    }

    pub fn json(&self, run: &BakeRun) -> Value {
        json!({
            "started_ms": self.started_ms,
            "panic": self.panic.as_ref().map(|(at, text)| json!({"at_ms": at, "text": text})),
            "cleanup": self.cleanup.as_ref().map(|(at, how)| json!({"at_ms": at, "how": how})),
            "output": self.output,
            "reload": run.reload_json(),
        })
    }
}

/// A bake's job as `lighting.bake.result` reads it.
#[derive(Clone, Debug)]
pub struct BakeStatus {
    pub job: u64,
    /// The job's state: `running`, `success`, `failed` or `stopped`.
    pub state: String,
    pub done: bool,
    pub failed: bool,
    pub seconds: f64,
    /// The game is still being built for this bake; no light has been worked out.
    pub getting_ready: bool,
    pub bsps: Vec<BspOutcome>,
    /// Why it failed: the job's error line, else its last stderr line.
    pub error: Option<String>,
    pub log_path: Option<String>,
    /// Start, first panic, cleanup and output, apart.
    pub phases: Phases,
}

impl BakeStatus {
    pub fn json(&self, run: &BakeRun, reload: &Reload) -> Value {
        let bundles: Vec<&PathBuf> = self.bsps.iter().filter_map(|b| b.bundle.as_ref()).collect();
        let bsp = match run.ask.bsps {
            Bsps::One(n) => json!(n),
            Bsps::All => Value::Null,
        };
        json!({
            "id": self.job,
            "map": run.ask.map,
            "bsp": bsp,
            "all": run.ask.bsps == Bsps::All,
            "tier": run.ask.tier,
            "state": self.state,
            "done": self.done,
            "failed": self.failed,
            "seconds": (self.seconds * 10.0).round() / 10.0,
            "getting_ready": self.getting_ready,
            "progress": if self.done { self.state.clone() } else { self.progress() },
            "percent": self.percent(&run.ask),
            "bsps": self.bsps.iter().map(BspOutcome::json).collect::<Vec<_>>(),
            "outputs": bundles,
            "error": self.error,
            "log_path": self.log_path,
            "reload": reload.json(),
            "applied": run.applied_ms.is_some(),
            "applied_at_ms": run.applied_ms,
            "lifecycle": self.phases.json(run),
        })
    }

    /// BSPs finished of those asked, as a percent: 100 when done and
    /// well; `All` does not know the count, so a running one reads the
    /// finished BSPs against the ones the log has met plus one.
    pub fn percent(&self, ask: &BakeAsk) -> u32 {
        if self.done {
            return if self.failed { 0 } else { 100 };
        }
        let finished = self.bsps.iter().filter(|b| b.state != "running").count() as u32;
        match ask.bsps {
            Bsps::One(_) => 0,
            Bsps::All => finished * 100 / (self.bsps.len() as u32 + 1),
        }
    }

    /// The bake's progress for the lens: the BSP baking and the time.
    pub fn progress(&self) -> String {
        let finished = self.bsps.iter().filter(|b| b.state != "running").count();
        match self.bsps.iter().find(|b| b.state == "running") {
            Some(b) => format!("Baking BSP {} ({finished} done) \u{b7} {:.0} s", b.bsp, self.seconds),
            None if self.getting_ready => format!("Getting the game ready, the first time only \u{b7} {:.0} s", self.seconds),
            None => format!("Starting the bake \u{b7} {:.0} s", self.seconds),
        }
    }
}

impl App {
    /// Settles the Bake confirm: `go` starts the bake it holds (its job id),
    /// else it is dropped. Refused when none waits.
    pub fn light_bake_confirm(&mut self, go: bool) -> Result<Option<u64>, String> {
        let Some(ask) = self.light_bake.confirm.take() else {
            return Err("no bake waits for its confirm: ask with lighting.bake {ask: true}".into());
        };
        if !go {
            return Ok(None);
        }
        let started = self.light_bake_start(ask);
        self.light_bake.note = started.as_ref().err().cloned();
        started.map(Some)
    }

    /// Starts `ask` as the background job [`BAKE_LIGHTMAPS`]; its id. Refused
    /// while another bake runs (one GPU bake at a time), and for a map that
    /// is not a custom one ([`gate`]).
    pub fn light_bake_start(&mut self, ask: BakeAsk) -> Result<u64, String> {
        if !TIERS.contains(&ask.tier.as_str()) {
            return Err(format!("tier is draft, standard or final, not {:?}", ask.tier));
        }
        if ask.map.trim().is_empty() {
            return Err("no level to bake: open a level or name one".into());
        }
        self.light_bake_verdict(&ask.map)?;
        self.poll_jobs();
        if let Some(run) = self.light_bake.runs.iter().rev().find(|r| self.light_bake_status(r.job).is_ok_and(|s| !s.done)) {
            return Err(format!("bake {} of {} is running: cancel it or wait for it", run.job, run.ask.map));
        }
        let mut params = json!({"map": ask.map, "tier": ask.tier});
        match ask.bsps {
            Bsps::One(n) => params["bsp"] = json!(n.to_string()),
            Bsps::All => params["all"] = json!("true"),
        }
        if !ask.pages.is_empty() {
            if !matches!(ask.bsps, Bsps::One(_)) {
                return Err("pages are of one BSP".into());
            }
            params["pages"] = json!(ask.pages.iter().map(u32::to_string).collect::<Vec<_>>().join(","));
        }
        if let Some(memory) = &ask.memory {
            params["memory"] = json!(memory);
        }
        if ask.resume {
            params["resume"] = json!("true");
        }
        if ask.background {
            params["gpu_share"] = json!("low");
            params["memory"] = json!("low");
        }
        let job = self.start_job(BAKE_LIGHTMAPS, &params)?;
        // A queue that ended says nothing of this bake: the Lightmaps page
        // would go on showing it as stopped.
        if !ask.background && !self.light_bake.queue.active() {
            self.light_bake.queue = super::light_queue::Queue::default();
        }
        let recipe_saves = self.light_bake.recipe_saves;
        self.light_bake.runs.push(BakeRun { job, ask, recipe_saves, settled: false, applied_ms: None, reload_skipped: None });
        Ok(job)
    }

    /// The bake in flight, of whichever map: the map it bakes and its
    /// status. `None` when none runs (a queue between two maps has none).
    pub fn light_bake_active(&self) -> Option<(String, BakeStatus)> {
        let run = self.light_bake.running_job().and_then(|job| self.light_bake.run(job))?;
        let status = self.light_bake_status(run.job).ok().filter(|s| !s.done)?;
        Some((run.ask.map.clone(), status))
    }

    /// The user's Cancel: stops bake `job`'s process (`job.stop`) and
    /// everything that would start after it. Of a queue's bake it cancels the
    /// whole queue (the maps waiting too), and the background bake is held:
    /// only a new Bake, Generate or `lighting.bake` starts one.
    pub fn light_bake_cancel(&mut self, job: u64) -> Result<(), String> {
        if self.light_bake.run(job).is_none() {
            return Err(format!("{job} is no bake of this session"));
        }
        self.light_bake_hold_auto();
        if self.light_bake.queue.active() {
            return self.light_queue_cancel().map(|_| ());
        }
        self.light_bake_stop(job)
    }

    /// Stops bake `job`'s process and nothing else (the scheduler's own
    /// cancel of a stale piece, which plans the next one itself).
    pub fn light_bake_stop(&mut self, job: u64) -> Result<(), String> {
        if self.light_bake.run(job).is_none() {
            return Err(format!("{job} is no bake of this session"));
        }
        self.jobs.stop(job)
    }

    /// Holds the background bake after a Cancel (`lighting.bake.auto
    /// {enabled: true}` lets it go on).
    pub fn light_bake_hold_auto(&mut self) {
        if let Some(s) = self.light_bake.auto.scheduler_mut() {
            s.hold();
        }
    }

    /// Bake `job` as its job's log reads now.
    pub fn light_bake_status(&self, job: u64) -> Result<BakeStatus, String> {
        let list = self.jobs.list();
        let summary = list
            .as_array()
            .and_then(|jobs| jobs.iter().find(|j| j["id"] == job))
            .ok_or_else(|| format!("job {job} is no longer kept (Jobs keeps the last 50)"))?;
        let log = self.jobs.log(job, 0)?;
        let lines = log["lines"].as_array().cloned().unwrap_or_default();
        let state = summary["state"].as_str().unwrap_or("running").to_owned();
        let done = state != "running";
        let started = summary["started_at"].as_u64().unwrap_or(0);
        let end = if done {
            lines.last().and_then(|l| l["at"].as_u64()).unwrap_or(started)
        } else {
            now_ms()
        };
        let texts = lines.iter().filter(|l| l["stream"] != "system").filter_map(|l| l["text"].as_str());
        let mut bsps = parse_log(texts.clone());
        let getting_ready = !done && getting_game_ready(texts);
        if done {
            // A BSP still "running" when the job ended was cut short.
            for b in bsps.iter_mut().filter(|b| b.state == "running") {
                b.state = if state == "stopped" { "stopped".into() } else { "failed".into() };
            }
        }
        let failed = matches!(state.as_str(), "failed" | "stopped") || bsps.iter().any(|b| b.state == "failed");
        let phases = Phases::read(&lines, &bsps);
        let error = failed.then(|| {
            // The first panic is the cause; stderr after it is the unwind's.
            if let Some((_, panic)) = &phases.panic {
                return panic.clone();
            }
            // What it said last is how far it was, not what went wrong.
            if state == "stopped" {
                return "cancelled".to_owned();
            }
            let system = lines
                .iter()
                .filter(|l| l["stream"] == "system")
                .filter_map(|l| l["text"].as_str())
                .filter_map(|t| t.strip_prefix("error: "))
                .next_back();
            let stderr = lines.iter().filter(|l| l["stream"] == "stderr").filter_map(|l| l["text"].as_str()).next_back();
            match (stderr, system) {
                (Some(e), _) if !e.trim().is_empty() => e.to_owned(),
                (_, Some(e)) => e.to_owned(),
                _ => "the bake failed (see Jobs)".to_owned(),
            }
        });
        Ok(BakeStatus {
            job,
            state,
            done,
            failed,
            seconds: end.saturating_sub(started) as f64 / 1000.0,
            getting_ready,
            bsps,
            error,
            phases,
            log_path: summary["log_path"].as_str().map(str::to_owned),
        })
    }

    /// Marks bake `job` as taken by the paired game, now.
    pub fn light_bake_applied(&mut self, job: u64) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        if let Some(run) = self.light_bake.runs.iter_mut().find(|r| r.job == job) {
            run.applied_ms = Some(now);
        }
    }

    /// Hands on each bake that has succeeded since the last call: the
    /// paired game rereads its lightmaps (`lighting.reload`, sent by
    /// `play`), and a bake started after the last recipe write clears
    /// "rebake needed". The frame's game pump and `lighting.bake.result`
    /// call it.
    pub fn light_bake_settle(&mut self) {
        let mut studio_retake = false;
        let mut ended = Vec::new();
        for (i, run) in self.light_bake.runs.iter().enumerate() {
            if run.settled {
                continue;
            }
            match self.light_bake_status(run.job) {
                Ok(s) if s.done => ended.push((i, !s.failed, (s.failed && s.state != "stopped").then_some(s.error))),
                Ok(_) => {}
                Err(_) => ended.push((i, false, None)),
            }
        }
        for (i, ok, failure) in ended {
            let run = &mut self.light_bake.runs[i];
            run.settled = true;
            let (map, recipe_saves, job) = (run.ask.map.clone(), run.recipe_saves, run.job);
            if let Some(why) = failure {
                // One line, and the job log opens beside it.
                let why = why.unwrap_or_else(|| "the bake failed".into());
                let line = format!("Bake of {map} failed: {}", why.lines().next().unwrap_or_default());
                self.light_bake.note = Some(line.clone());
                self.light_bake.show_log = Some(job);
                self.error(line);
            }
            if !ok {
                continue;
            }
            if recipe_saves == self.light_bake.recipe_saves {
                self.light_bake.rebake_needed = false;
            }
            self.light_bake.auto.look_again();
            self.light_copies_again(&map);
            self.light_bake.reload_outbox = true;
            self.light_bake.reload_for = Some(job);
            // A bake of another map leaves the open level's World as it is.
            studio_retake |= MapMatch::of(Some(map.as_str()), self.loaded_map()) == MapMatch::Same;
        }
        // Studio's own World view takes the new bundle too, as the game's
        // world reload does (docs/apps/studio/frame.md, "One World").
        if studio_retake {
            self.pairing.level_view.light_baked();
            self.session.bake_roots = self.bake_roots();
            if let Err(why) = self.session.retake_bakes() {
                eprintln!("studio: the World view keeps its bake ({why})");
            }
        }
    }

    /// Where the native worlds take their bakes from: the recipe store's
    /// checkout and the data root (`Session::bake_roots`).
    pub fn bake_roots(&self) -> Option<scenario_edit::session::BakeRoots> {
        let checkout = self.light_bake.store.checkout()?;
        Some(scenario_edit::session::BakeRoots { checkout, data: self.data_root() })
    }

    /// The map the lens bakes: `map` when given, else the open level's,
    /// else the paired game's.
    pub fn light_bake_map(&self, map: Option<&str>) -> Option<String> {
        map.map(str::to_owned)
            .or_else(|| self.loaded_map().map(str::to_owned))
            .or_else(|| {
                self.pairing.engine.cloud_layer.as_ref().and_then(|l| l["map"].as_str()).map(str::to_owned)
            })
            .map(|m| level_packs::lightmap_recipe::level_key(&m))
            .filter(|m| !m.is_empty())
    }

    /// The recipe editor of `map`, read through the store.
    pub fn light_recipe_read(&self, map: &str) -> Result<RecipeEdit, String> {
        let data = self.data_root();
        self.light_bake.store.read(map, &data).map(RecipeEdit::new)
    }

    /// Writes `edit`'s changed fields through the store and reads the
    /// recipe back; marks a rebake needed when anything was written.
    /// Refused for a map that does not bake ([`gate`]): its recipe would
    /// feed no bake.
    pub fn light_recipe_write(&mut self, edit: &RecipeEdit) -> Result<RecipeEdit, String> {
        self.light_bake_verdict(&edit.file.map)?;
        let data = self.data_root();
        let wrote = self.light_bake.store.write(&edit.file, &edit.values)?;
        if wrote {
            self.light_bake.recipe_saved();
        }
        self.light_bake.store.read(&edit.file.map, &data).map(RecipeEdit::new)
    }
}

#[cfg(test)]
mod tests;
