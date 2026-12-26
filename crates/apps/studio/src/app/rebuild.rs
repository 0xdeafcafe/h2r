//! The engine edit loop's build (docs/apps/studio/engine-loop.md): cargo
//! builds the `h2` the open game was started from while that game runs on,
//! and what cargo says is read into progress and errors with their place.
//!
//! ```text
//! Building ─> Built ─> Restarting ─────────────> done
//!    │  │                   └─> GoingBack ─────> failed (start), the old game
//!    │  └─> failed (build): rows for the Error List, the old game runs on
//!    └─> Cancelling ─> cancelled
//! ```
//!
//! This half owns the build and the answer. The restart, the pictures and
//! the way back to the old binary are [`crate::play`]'s (`play::rebuild`),
//! which reads and moves [`Phase`]. One child runs at a time, as for a
//! device build ([`crate::device_build`]).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::JoinHandle;
use std::time::{Instant, SystemTime};

use serde_json::{Value, json};

use super::jobs::ChildJob;
use super::problems::Problem;
use super::rules_edit;
use crate::api::checks::Severity;

mod state_code;
use state_code::StateCode;

/// The Error List's area for compile errors.
pub const AREA: &str = "engine";
/// Most errors kept: past this the first ones are what to fix.
const MAX_ERRORS: usize = 200;
/// Lines of the build's output kept.
const TAIL: usize = 40;
/// Longest message kept, in bytes: a linker's error repeats its whole
/// command line.
const MAX_MESSAGE: usize = 2000;

/// Where the loop is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Nothing runs; [`Rebuild::last`] is how the last one ended.
    #[default]
    Idle,
    /// Cargo runs. The game runs on.
    Building,
    /// Cancel was asked for and the build has not ended yet.
    Cancelling,
    /// The new binary is there; the game link takes it from here.
    Built,
    /// The old game is stopped and the new one is on its way.
    Restarting,
    /// The new game did not start: the old binary is on its way.
    GoingBack,
}

/// How a rebuild ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    /// The build failed: the old game never stopped.
    BuildFailed,
    /// The build worked and its game did not start.
    StartFailed,
    Cancelled,
}

impl End {
    pub fn name(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::BuildFailed | Self::StartFailed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    /// The step a failure was in.
    fn stage(self) -> Option<&'static str> {
        match self {
            Self::BuildFailed => Some("build"),
            Self::StartFailed => Some("start"),
            Self::Done | Self::Cancelled => None,
        }
    }
}

/// The game that runs once a rebuild has ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Running {
    /// The game that ran before the build, or its binary started again.
    #[default]
    Old,
    New,
    /// None: none ran to restart, or neither binary's game came up.
    None,
}

impl Running {
    pub fn name(self) -> &'static str {
        match self {
            Self::Old => "old",
            Self::New => "new",
            Self::None => "none",
        }
    }
}

/// Whether the new game went on from where the old one was
/// (docs/apps/studio/engine-loop.md, "The moment").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moment {
    /// The old game's machine was put back, at this game tick.
    Held(u64),
    /// The level started afresh, and why.
    Fresh(String),
}

impl Moment {
    fn json(&self) -> Value {
        match self {
            Self::Held(tick) => json!({"held": true, "tick": tick, "why": null}),
            Self::Fresh(why) => json!({"held": false, "tick": null, "why": why}),
        }
    }
}

/// What a rebuild gave (`game.rebuild.status`' `result`).
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub end: End,
    /// One sentence: why it failed or was cancelled, or what of the
    /// restart was left out.
    pub why: Option<String>,
    pub check: bool,
    pub game: Running,
    pub build_s: f64,
    /// From the old game's stop to the new one in its level.
    pub boot_s: Option<f64>,
    /// From the old game's stop to the new one's first picture.
    pub first_picture_s: Option<f64>,
    /// The crates cargo compiled, in the order it began them.
    pub crates: Vec<String>,
    pub before: Option<PathBuf>,
    pub after: Option<PathBuf>,
    /// `None` when no game was started again.
    pub moment: Option<Moment>,
}

impl Outcome {
    fn json(&self) -> Value {
        let secs = |s: f64| (s * 10.0).round() / 10.0;
        json!({
            "state": self.end.name(),
            "stage": self.end.stage(),
            "why": self.why,
            "check": self.check,
            "game": self.game.name(),
            "build_s": secs(self.build_s),
            "boot_s": self.boot_s.map(secs),
            "first_picture_s": self.first_picture_s.map(secs),
            "crates": self.crates,
            "before": self.before,
            "after": self.after,
            "moment": self.moment.as_ref().map(Moment::json),
        })
    }

    /// One line for the Console.
    pub fn line(&self) -> String {
        let crates = match self.crates.len() {
            0 => "nothing to compile".to_owned(),
            1 => format!("1 crate ({})", self.crates[0]),
            n => format!("{n} crates"),
        };
        let mut out = match self.end {
            End::Done if self.check => format!("Rebuild: the check passed in {:.1} s, {crates}", self.build_s),
            End::Done => format!("Rebuild: built in {:.1} s, {crates}", self.build_s),
            End::BuildFailed if self.check => "Rebuild: the check failed".to_owned(),
            End::BuildFailed => "Rebuild: the build failed; the game runs on as it was".to_owned(),
            End::StartFailed => "Rebuild: built, but its game did not start".to_owned(),
            End::Cancelled => "Rebuild: cancelled".to_owned(),
        };
        if let Some(s) = self.first_picture_s {
            out.push_str(&format!(", first picture after {s:.1} s"));
        }
        match &self.moment {
            Some(Moment::Held(tick)) => out.push_str(&format!(", at the same moment (tick {tick})")),
            Some(Moment::Fresh(why)) => out.push_str(&format!(", the level started afresh ({})", why.trim_end_matches('.'))),
            None => {}
        }
        if let Some(why) = &self.why {
            out.push_str(". ");
            out.push_str(why);
        }
        out
    }
}

/// One compile error.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildError {
    /// `None` for an error of no file (the linker's, cargo's own).
    pub file: Option<PathBuf>,
    pub line: u32,
    pub col: u32,
    pub message: String,
    pub krate: String,
    /// `E0308`.
    pub code: Option<String>,
}

impl BuildError {
    fn json(&self) -> Value {
        let at = self.file.is_some();
        json!({
            "file": self.file,
            "line": at.then_some(self.line),
            "col": at.then_some(self.col),
            "message": self.message,
            "crate": self.krate,
            "code": self.code,
        })
    }

    fn problem(&self) -> Problem {
        Problem {
            source: "build",
            area: AREA.to_owned(),
            code: self.code.clone().unwrap_or_else(|| "engine.build".to_owned()),
            severity: Severity::Error,
            message: self.message.clone(),
            target: match &self.file {
                Some(file) => format!("{}:{}", file.file_name().unwrap_or_default().to_string_lossy(), self.line),
                None => self.krate.clone(),
            },
            path: self.file.as_ref().map(|f| f.display().to_string()),
            asset: None,
            tool: None,
            field: None,
            at: self.file.is_some().then_some((self.line, self.col)),
        }
    }
}

/// What is built, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The checkout cargo runs in.
    pub root: PathBuf,
    /// The target directory the binary lands under.
    pub target: PathBuf,
    /// Cargo's name for the profile (`dev`, `release`, `play`).
    pub profile: String,
    /// The binary the build writes.
    pub h2: PathBuf,
    pub check: bool,
    /// Nothing was built in this profile here before: cargo compiles every
    /// crate, not just the edited one and those above it.
    pub first: bool,
}

/// The profile a rebuild uses unless it is told another: made for the wait
/// after an edit (`Cargo.toml`).
const LOOP_PROFILE: &str = "engine-loop";

/// Whether the checkout has [`LOOP_PROFILE`]: an older one does not.
fn has_loop_profile(root: &Path) -> bool {
    std::fs::read_to_string(root.join("Cargo.toml"))
        .is_ok_and(|text| text.lines().any(|l| l.trim() == format!("[profile.{LOOP_PROFILE}]")))
}

/// A folder that is an h2recomp checkout with an `h2` to build.
fn is_checkout(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file() && dir.join("crates/apps/cli/Cargo.toml").is_file()
}

/// Whether two paths are one file, through links.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// The cargo profile directory `h2` is in, when cargo put it there.
fn profile_dir(h2: &Path) -> Option<PathBuf> {
    let real = std::fs::canonicalize(h2).ok();
    [Some(h2), real.as_deref()]
        .into_iter()
        .flatten()
        .filter_map(Path::parent)
        .find(|dir| dir.join(".fingerprint").is_dir() || dir.join(".cargo-lock").is_file())
        .map(Path::to_path_buf)
}

/// A profile's name as cargo takes it. `debug` is the folder `dev` builds in.
fn profile_name(name: &str) -> Result<String, String> {
    let ok = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c));
    match name {
        "debug" => Ok("dev".into()),
        _ if ok => Ok(name.to_owned()),
        _ => Err(format!("{name:?} is not a cargo profile's name")),
    }
}

impl Plan {
    /// Build the `h2` a game was started from: in its target directory, in
    /// the checkout it is under. One that cargo did not put where it is
    /// (`cargo install`, the lab's copy) is built in this checkout's
    /// `target`. The profile is [`LOOP_PROFILE`] unless one is named, the
    /// game is a `dev` build or the checkout has none: then the game's own.
    pub fn of(h2: &Path, profile: Option<&str>, check: bool) -> Result<Plan, String> {
        let dir = profile_dir(h2);
        let real = std::fs::canonicalize(h2).ok();
        let root = [Some(h2), real.as_deref()]
            .into_iter()
            .flatten()
            .flat_map(Path::ancestors)
            .find(|p| is_checkout(p))
            .map(Path::to_path_buf)
            .map_or_else(crate::device_build::checkout, Ok)?;
        let target = dir.as_deref().and_then(Path::parent).map_or_else(|| root.join("target"), Path::to_path_buf);
        let built = dir.as_deref().and_then(Path::file_name).and_then(|n| n.to_str()).unwrap_or("release");
        let usual = if built != "debug" && has_loop_profile(&root) { LOOP_PROFILE } else { built };
        let profile = profile_name(profile.unwrap_or(usual))?;
        let folder = if profile == "dev" { "debug" } else { profile.as_str() };
        let first = !target.join(folder).join(".fingerprint").is_dir();
        let h2 = target.join(folder).join(format!("h2{}", std::env::consts::EXE_SUFFIX));
        Ok(Plan { root, target, profile, h2, check, first })
    }

    fn args(&self) -> Vec<String> {
        let verb = if self.check { "check" } else { "build" };
        [verb, "-p", "cli", "--bin", "h2", "--profile", &self.profile, "--message-format=json"]
            .map(str::to_owned)
            .into()
    }

    /// Where the binary from before the build is kept.
    fn kept(&self) -> PathBuf {
        self.h2.with_file_name(format!("h2-before{}", std::env::consts::EXE_SUFFIX))
    }

    /// The command: `scripts/agent-build cargo ...` where the checkout has
    /// it, so the build is admitted beside the others on this machine.
    /// `builder` takes the place of both.
    fn command(&self, builder: Option<&Path>) -> Command {
        let admit = self.root.join("scripts/agent-build");
        let mut cmd = match builder {
            Some(program) => Command::new(program),
            None if admit.is_file() => {
                let mut cmd = Command::new(admit);
                cmd.arg("cargo");
                cmd
            }
            None => Command::new("cargo"),
        };
        cmd.args(self.args()).current_dir(&self.root);
        if self.profile == LOOP_PROFILE {
            // What `scripts/agent-build` sets for it too. The first is over
            // the shell's, the second keeps kache from dropping the state.
            cmd.env("CARGO_INCREMENTAL", "1").env("KACHE_PRESERVE_INCREMENTAL", "1");
        }
        crate::device_build::add_tool_paths(&mut cmd);
        // Cargo counts its units only on its progress line, which it draws
        // for a terminal unless it is told to.
        cmd.env("CARGO_TERM_PROGRESS_WHEN", "always")
            .env("CARGO_TERM_PROGRESS_WIDTH", "160")
            .env("CARGO_TERM_COLOR", "never");
        let here = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
        if here(&self.target) != here(&self.root.join("target")) {
            cmd.env("CARGO_TARGET_DIR", &self.target);
        }
        cmd
    }
}

/// What the build has said so far.
#[derive(Debug, Default)]
struct Output {
    /// A JSON line longer than one read, in pieces.
    partial: String,
    /// The crate cargo last began.
    krate: String,
    /// The last thing said that is no crate and no progress ("Blocking
    /// waiting for file lock").
    said: String,
    crates: Vec<String>,
    /// Units finished, from cargo's messages and from its progress line.
    units: u64,
    done: u64,
    total: u64,
    errors: Vec<BuildError>,
    warnings: usize,
    /// Cargo's own `error:` lines.
    complaints: Vec<String>,
    tail: VecDeque<String>,
}

impl Output {
    fn take(&mut self, root: &Path, stream: &str, line: &str) {
        if stream == "stdout" { self.message(root, line) } else { self.words(line) }
    }

    /// One line of `--message-format=json`, or a piece of one.
    fn message(&mut self, root: &Path, line: &str) {
        if line.starts_with("{\"reason\"") {
            self.partial.clear();
        } else if self.partial.is_empty() {
            return;
        }
        self.partial.push_str(line);
        let Ok(v) = serde_json::from_str::<Value>(&self.partial) else { return };
        self.partial.clear();
        match v["reason"].as_str() {
            Some("compiler-artifact" | "build-script-executed") => self.units += 1,
            Some("compiler-message") => self.diagnostic(root, &v),
            _ => {}
        }
    }

    fn diagnostic(&mut self, root: &Path, v: &Value) {
        let m = &v["message"];
        let text = m["message"].as_str().unwrap_or_default();
        match m["level"].as_str() {
            Some("warning") => self.warnings += 1,
            // rustc's closing count, not an error of its own.
            Some(level) if level.starts_with("error") && !text.starts_with("aborting due to") => {
                let mut e = BuildError {
                    message: short(text),
                    krate: v["target"]["name"].as_str().unwrap_or_default().to_owned(),
                    code: m["code"]["code"].as_str().map(str::to_owned),
                    ..BuildError::default()
                };
                let spans = m["spans"].as_array().map(Vec::as_slice).unwrap_or_default();
                if let Some(span) = spans.iter().find(|s| s["is_primary"] == true).or(spans.first()) {
                    if let Some(label) = span["label"].as_str().filter(|l| !l.is_empty()) {
                        e.message = short(&format!("{text}: {label}"));
                    }
                    // An error inside a macro of another crate: the first
                    // file out of it that is there to open.
                    let mut span = span;
                    while !root.join(span["file_name"].as_str().unwrap_or_default()).is_file()
                        && span["expansion"]["span"].is_object()
                    {
                        span = &span["expansion"]["span"];
                    }
                    e.file = span["file_name"].as_str().map(|f| root.join(f));
                    e.line = span["line_start"].as_u64().unwrap_or(1) as u32;
                    e.col = span["column_start"].as_u64().unwrap_or(1) as u32;
                }
                if self.errors.len() < MAX_ERRORS && !self.errors.contains(&e) {
                    self.errors.push(e);
                }
            }
            _ => {}
        }
    }

    /// Cargo's words for a person: crates, the progress line (drawn over
    /// itself with carriage returns) and its own errors.
    fn words(&mut self, line: &str) {
        for piece in line.split('\r') {
            let piece = piece.replace("\u{1b}[K", "");
            let piece = piece.trim();
            if piece.is_empty() {
                continue;
            }
            if let Some((_, rest)) = piece.strip_prefix("Building [").and_then(|r| r.split_once("] ")) {
                let count = rest.split(':').next().unwrap_or_default();
                if let Some((done, total)) = count.split_once('/')
                    && let (Ok(done), Ok(total)) = (done.trim().parse(), total.trim().parse())
                {
                    (self.done, self.total) = (done, total);
                }
                continue;
            }
            if let Some(name) = piece.strip_prefix("Compiling ").or_else(|| piece.strip_prefix("Checking ")) {
                let name = name.split(' ').next().unwrap_or_default().to_owned();
                if !self.crates.contains(&name) {
                    self.crates.push(name.clone());
                }
                self.krate = name;
                self.said.clear();
            } else {
                if piece.starts_with("error") {
                    self.complaints.push(short(piece));
                }
                self.said = short(piece);
            }
            if self.tail.len() == TAIL {
                self.tail.pop_front();
            }
            self.tail.push_back(short(piece));
        }
    }

    /// `(n, m)`: units finished of all, while cargo has counted them.
    fn count(&self) -> Option<(u64, u64)> {
        (self.total > 0).then(|| (self.done.max(self.units).min(self.total), self.total))
    }

    /// The errors of a failed build. One with none of rustc's says cargo's
    /// own words, so there is always a row.
    fn failure(&mut self, exit: &str) {
        if !self.errors.is_empty() {
            return;
        }
        let words = if self.complaints.is_empty() {
            self.tail.iter().rev().take(3).rev().cloned().collect::<Vec<_>>().join("\n")
        } else {
            self.complaints.join("\n")
        };
        self.errors.push(BuildError {
            message: if words.is_empty() { exit.to_owned() } else { short(&words) },
            krate: self.krate.clone(),
            ..BuildError::default()
        });
    }
}

/// `text` within [`MAX_MESSAGE`], with nothing Dear ImGui ends a string at.
fn short(text: &str) -> String {
    let mut out = text.trim().replace('\0', " ");
    if out.len() > MAX_MESSAGE {
        let mut end = MAX_MESSAGE;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        out.push('\u{2026}');
    }
    out
}

/// A binary as its file was: its length and its last change.
type Stamp = (u64, SystemTime);

fn stamp(file: &Path) -> Option<Stamp> {
    let meta = file.metadata().ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// The reading of the sources that write saved state, beside the build.
struct Reading {
    thread: JoinHandle<StateCode>,
    since: SystemTime,
    /// The binary of the game that runs; `None` when it is no longer there.
    running: Option<Stamp>,
}

/// The engine edit loop, on [`super::App::rebuild`].
#[derive(Default)]
pub struct Rebuild {
    /// Builds in place of cargo: the tests' invented builder.
    pub(crate) builder: Option<PathBuf>,
    /// Where the pictures go in place of the output directory: a test's folder.
    pub(crate) pictures: Option<PathBuf>,
    id: u64,
    phase: Phase,
    plan: Option<Plan>,
    child: Option<ChildJob>,
    started: Option<Instant>,
    build_s: f64,
    output: Output,
    last: Option<Outcome>,
    /// The `h2` the last game was started from, and whether its build can
    /// be found: the bar's button shows then.
    launched: Option<PathBuf>,
    offered: bool,
    /// The next start's `h2` in place of the one found: another profile's,
    /// or the old one after a build whose game did not start.
    run_instead: Option<PathBuf>,
    /// The binary that starts again when the new one does not: a copy from
    /// before the build, or another profile's, which the build leaves alone.
    old: Option<PathBuf>,
    /// The copy is what runs: the next build must not write the broken
    /// binary over it.
    on_kept: bool,
    /// The binary the running game was started from, as it was then.
    launched_as: Option<Stamp>,
    reading: Option<Reading>,
    /// The last build's binary, and the hash of the state code it is of.
    built_from: Option<(Stamp, u64)>,
    /// Whether this build is of other state code than the running game, or
    /// that cannot be told.
    state_code_changed: bool,
    /// The window asked for this one: its before and after open when it ends.
    from_window: bool,
    /// Taken by the window: show the before and after.
    pub(crate) show_compare: bool,
    /// The file and place the Error List last opened, and its editor's start.
    pub(crate) opened: Option<(PathBuf, u32, u32)>,
    opening: Option<rules_edit::Launched>,
}

impl Rebuild {
    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn busy(&self) -> bool {
        self.phase != Phase::Idle
    }

    pub fn last(&self) -> Option<&Outcome> {
        self.last.as_ref()
    }

    /// Whether the game's build is found, so a button for it can do something.
    pub fn offered(&self) -> bool {
        self.offered
    }

    /// The `h2` the next start runs in place of the one it finds.
    pub(crate) fn run_instead(&self) -> Option<&Path> {
        self.run_instead.as_deref()
    }

    /// A game was started from `h2`.
    pub(crate) fn launched_from(&mut self, h2: &Path) {
        let kept = self.on_kept && self.run_instead.as_deref() == Some(h2);
        self.launched_as = stamp(h2);
        if !kept && self.launched.as_deref() != Some(h2) {
            self.launched = Some(h2.to_owned());
            self.offered = profile_dir(h2).is_some();
        }
    }

    /// Another `h2` was named in the Game panel: the next start finds it.
    pub(crate) fn use_found(&mut self) {
        self.run_instead = None;
        self.on_kept = false;
    }

    /// Start a build: `game.rebuild` and the bar's **Rebuild game**. The
    /// game runs on until it has worked.
    pub fn start(&mut self, profile: Option<&str>, check: bool, from_window: bool) -> Result<(), String> {
        match self.phase {
            Phase::Idle => {}
            Phase::Building | Phase::Cancelling => {
                return Err("a rebuild is already running: game.rebuild.cancel stops it".into());
            }
            Phase::Built | Phase::Restarting | Phase::GoingBack => {
                return Err("the last rebuild's game is still starting".into());
            }
        }
        if cfg!(test) && self.builder.is_none() {
            return Err("a test names its builder: none is started here".into());
        }
        let h2 = match &self.launched {
            Some(h2) => h2.clone(),
            None => crate::play::launch::find_h2(None).ok_or(crate::play::launch::NO_H2)?,
        };
        let plan = Plan::of(&h2, profile, check)?;
        // Read before cargo starts: it writes over the file.
        let running = stamp(&h2).filter(|s| !self.on_kept && self.launched_as == Some(*s));
        if check || self.on_kept {
            // Nothing is written, or the copy from an earlier build runs.
        } else if plan.h2.is_file() && same_file(&plan.h2, &h2) {
            // Cargo writes over the binary the game runs. This copy is what
            // starts again when the new one does not (a clone on APFS). It
            // is a new file: macOS stops a program whose signed file is
            // written over.
            let _ = std::fs::remove_file(plan.kept());
            std::fs::copy(&plan.h2, plan.kept())
                .map_err(|e| format!("keeping {} from before the build: {e}", plan.h2.display()))?;
            self.old = Some(plan.kept());
        } else {
            self.old = Some(h2);
        }
        let job = ChildJob::spawn_command(plan.command(self.builder.as_deref()), "cargo")
            .map_err(|e| format!("Could not start the build. Check that cargo is installed. {e}"))?;
        self.reading = (!check).then(|| {
            let root = plan.root.clone();
            Reading { since: SystemTime::now(), thread: std::thread::spawn(move || StateCode::read(&root)), running }
        });
        self.id += 1;
        self.child = Some(job);
        self.plan = Some(plan);
        self.started = Some(Instant::now());
        self.output = Output::default();
        self.last = None;
        self.from_window = from_window;
        self.show_compare = false;
        self.phase = Phase::Building;
        Ok(())
    }

    /// Stop the build. The game was never touched.
    pub fn cancel(&mut self) -> Result<(), String> {
        match (self.phase, &mut self.child) {
            (Phase::Building, Some(job)) => {
                job.signal()?;
                self.phase = Phase::Cancelling;
                Ok(())
            }
            (Phase::Cancelling, _) => Ok(()),
            (Phase::Built | Phase::Restarting | Phase::GoingBack, _) => {
                Err("the build is done and its game is starting: game.stop ends it".into())
            }
            _ => Err("no rebuild is running".into()),
        }
    }

    /// Take in what the build said. True when the Error List's rows changed.
    fn poll(&mut self) -> bool {
        let Some(child) = &mut self.child else { return false };
        let Some(plan) = &self.plan else { return false };
        let output = &mut self.output;
        let had = output.errors.len();
        let ended = child.drain(|stream, line| output.take(&plan.root, stream, &line));
        if matches!(ended, Ok(None)) {
            return self.output.errors.len() != had;
        }
        self.child = None;
        self.build_s = self.started.take().map_or(0.0, |t| t.elapsed().as_secs_f64());
        let check = plan.check;
        match ended {
            _ if self.phase == Phase::Cancelling => {
                self.output.errors.clear();
                self.finish(End::Cancelled, None, Running::Old);
            }
            Ok(_) if check => self.finish(End::Done, None, Running::Old),
            Ok(_) => {
                self.judge_state_code();
                self.phase = Phase::Built;
            }
            Err(why) => {
                self.output.failure(&why);
                let n = self.output.errors.len();
                let first = self.output.errors[0].message.lines().next().unwrap_or_default().to_owned();
                let why = if n == 1 { first } else { format!("{n} errors; the first: {first}") };
                self.finish(End::BuildFailed, Some(why), Running::Old);
            }
        }
        true
    }

    /// The build is done: whether the game it gives reads the state the
    /// running one saves. Both are known by the sources they were built
    /// from; a running game Studio did not build is of these sources when
    /// none of them is newer than its binary.
    fn judge_state_code(&mut self) {
        self.state_code_changed = true;
        let Some(Reading { thread, since, running }) = self.reading.take() else { return };
        let Ok(code) = thread.join() else { return };
        let settled = code.unchanged_since(since);
        let before = running.and_then(|running| match self.built_from {
            Some((binary, hash)) if binary == running => Some(hash),
            _ => code.older_than(running.1).then_some(code.hash),
        });
        self.state_code_changed = !settled || before != Some(code.hash);
        let built = self.plan.as_ref().and_then(|p| stamp(&p.h2));
        self.built_from = built.filter(|_| settled).map(|binary| (binary, code.hash));
    }

    /// Whether the new game may read the running one's state wrongly.
    pub(crate) fn state_code_changed(&self) -> bool {
        self.state_code_changed
    }

    fn outcome(&self, end: End, why: Option<String>, game: Running) -> Outcome {
        Outcome {
            end,
            why,
            check: self.plan.as_ref().is_some_and(|p| p.check),
            game,
            build_s: self.build_s,
            boot_s: None,
            first_picture_s: None,
            crates: self.output.crates.clone(),
            before: None,
            after: None,
            moment: None,
        }
    }

    fn finish(&mut self, end: End, why: Option<String>, game: Running) {
        let outcome = self.outcome(end, why, game);
        self.finish_with(outcome);
    }

    fn finish_with(&mut self, outcome: Outcome) {
        self.show_compare = self.from_window && outcome.before.is_some() && outcome.after.is_some();
        self.last = Some(outcome);
        self.phase = Phase::Idle;
    }

    /// The restart ended with `game` running: the answer, with what the
    /// game link measured.
    pub(crate) fn settle(&mut self, end: End, why: Option<String>, game: Running, with: impl FnOnce(&mut Outcome)) {
        let mut outcome = self.outcome(end, why, game);
        with(&mut outcome);
        self.finish_with(outcome);
    }

    /// The old game is about to stop: the next start runs the new binary.
    /// It is named only when the usual search would not find it.
    pub(crate) fn begin_restart(&mut self) {
        self.phase = Phase::Restarting;
        self.on_kept = false;
        let Some(built) = self.plan.as_ref().map(|p| p.h2.clone()) else { return };
        let found = self.run_instead.is_none() && self.launched.as_deref().is_some_and(|h2| same_file(h2, &built));
        self.run_instead = (!found).then_some(built);
    }

    /// The new game did not start: the next start runs the old binary.
    /// False when there is none.
    pub(crate) fn go_back(&mut self) -> bool {
        let Some(old) = self.old.clone().filter(|p| p.is_file()) else { return false };
        self.on_kept = self.launched.as_ref() != Some(&old);
        self.run_instead = Some(old);
        self.phase = Phase::GoingBack;
        true
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    /// Where rebuild `id`'s picture from `before` or `after` is kept, out
    /// of the checkout. The process is in the name: two Studios can rebuild.
    pub(crate) fn picture_path(&self, id: u64, which: &str) -> PathBuf {
        self.pictures
            .clone()
            .unwrap_or_else(|| studio_proto::output_dir().join("game/rebuild"))
            .join(format!("{}-{id}-{which}.png", std::process::id()))
    }

    pub fn elapsed_s(&self) -> f64 {
        self.started.map_or(self.build_s, |t| t.elapsed().as_secs_f64())
    }

    pub fn count(&self) -> Option<(u64, u64)> {
        self.output.count()
    }

    /// What it is on now: the crate, or what cargo waits for.
    pub fn step(&self) -> String {
        match self.phase {
            Phase::Idle => String::new(),
            Phase::Cancelling => "stopping".into(),
            Phase::Built | Phase::Restarting => "starting the new game".into(),
            Phase::GoingBack => "starting the game from before the build".into(),
            Phase::Building if self.output.said.is_empty() => self.output.krate.clone(),
            Phase::Building => self.output.said.lines().next().unwrap_or_default().to_owned(),
        }
    }

    /// `game.rebuild.status`.
    pub fn json(&self) -> Value {
        let state = match self.phase {
            Phase::Idle => self.last.as_ref().map_or("idle", |o| o.end.name()),
            Phase::Building => "building",
            Phase::Cancelling => "cancelling",
            Phase::Built | Phase::Restarting => "restarting",
            Phase::GoingBack => "going_back",
        };
        let (done, total) = self.count().unzip();
        json!({
            "id": self.id,
            "state": state,
            "build": self.plan.as_ref().map(|p| json!({
                "h2": p.h2, "profile": p.profile, "target": p.target, "root": p.root, "check": p.check, "first": p.first,
            })),
            "progress": self.busy().then(|| json!({
                "crate": self.output.krate, "step": self.step(), "done": done, "total": total,
                "elapsed_s": (self.elapsed_s() * 10.0).round() / 10.0,
            })),
            "errors": self.output.errors.iter().map(BuildError::json).collect::<Vec<_>>(),
            "warnings": self.output.warnings,
            "log": self.output.tail,
            "result": self.last.as_ref().map(Outcome::json),
        })
    }

    pub(super) fn problem_rows(&self) -> Vec<Problem> {
        self.output.errors.iter().map(BuildError::problem).collect()
    }
}

impl super::App {
    /// Once a frame and each turn of `h2studio --serve`, beside the jobs.
    pub(super) fn poll_rebuild(&mut self) {
        let opened = self.rebuild.opening.as_ref().and_then(|slot| slot.lock().unwrap_or_else(|p| p.into_inner()).take());
        if let Some(opened) = opened {
            self.rebuild.opening = None;
            if opened.is_err() {
                self.error(rules_edit::no_editor(None));
            }
        }
        if !self.rebuild.poll() {
            return;
        }
        let rows = self.rebuild.problem_rows();
        self.problems.replace_rows(AREA, rows);
        self.report_rebuild();
    }

    /// The Console's line for a rebuild that has just ended.
    pub(crate) fn report_rebuild(&mut self) {
        let Some(outcome) = self.rebuild.last().filter(|_| !self.rebuild.busy()) else { return };
        let line = outcome.line();
        match outcome.end {
            End::BuildFailed | End::StartFailed => self.error(line),
            End::Done | End::Cancelled => self.info(line),
        }
    }

    /// [`Rebuild::start`], with the errors of the last build off the list.
    pub fn start_rebuild(&mut self, profile: Option<&str>, check: bool, from_window: bool) -> Result<(), String> {
        self.rebuild.start(profile, check, from_window)?;
        self.problems.replace_rows(AREA, Vec::new());
        if let Some(plan) = self.rebuild.plan.as_ref().filter(|p| p.first) {
            let line = format!("The first build in the {} profile compiles every crate. Later ones are much shorter.", plan.profile);
            self.info(line);
        }
        Ok(())
    }

    /// Open a source file at a compile error, in the editor a script opens
    /// in (`rules_edit::editor_launches_here_at`).
    pub(super) fn open_source_file(&mut self, file: &Path, line: u32, col: u32) {
        self.rebuild.opened = Some((file.to_owned(), line, col));
        if cfg!(test) {
            return;
        }
        self.rebuild.opening = Some(rules_edit::launch(rules_edit::editor_launches_here_at(file, Some((line, col)), None)));
    }
}

#[cfg(test)]
mod tests;
