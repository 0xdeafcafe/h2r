//! The background scheduler of a level's lighting bake
//! (docs/apps/studio/light-bake-background.md): it keeps a
//! [`Dirty`] set, waits for edits to settle, runs the pieces
//! [`Dirty::plan`] names one at a time through a [`Runner`], cancels a
//! piece an edit made stale, and says where it stands ([`Status`]).
//!
//! ```text
//! edit ──> Scheduler::edited ──> Dirty ──(debounce)──> plan ──> Runner::start(piece)
//!             ^                                                   │ poll: percent / done
//!             └── stale piece: Runner::cancel, plan again <───────┘
//! done ──> Dirty::clean(piece) ──> applied (the caller reloads the lighting) ──> next piece
//! ```
//!
//! A level whose whole bake would take longer than [`Config::large_seconds`]
//! bakes on save ([`Mode::OnSave`]): edits only mark, and [`Scheduler::save`]
//! lets the work start. The scheduler knows no process and no clock of its
//! own: the caller passes `now_ms` and a runner, so tests drive it with a
//! fake.
use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::bake_dirty::{Areas, Caps, Cause, Dirty, Edit, Piece};

/// How a piece's bake stands.
#[derive(Clone, Debug, PartialEq)]
pub enum RunState {
    Running { percent: u8 },
    Done { seconds: f64 },
    Failed(String),
    /// Stopped by [`Runner::cancel`].
    Stopped,
}

/// What runs the bake: Studio's console job, or a fake.
pub trait Runner {
    /// Starts `piece` (low priority, a share of the GPU); the run's id.
    fn start(&mut self, piece: &Piece) -> Result<u64, String>;
    fn poll(&mut self, run: u64) -> RunState;
    /// Whether another bake (the owner's own) holds the GPU: nothing starts.
    fn busy(&self) -> bool {
        false
    }
    fn cancel(&mut self, run: u64);
}

/// When a level's lighting is baked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// As edits settle, in the background.
    Background,
    /// On save: a level too big to chase every edit.
    OnSave,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Background => "background",
            Mode::OnSave => "on_save",
        }
    }
}

/// The scheduler's tuning.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Edits this long apart are one: the bake waits this long after the last.
    pub debounce_ms: u64,
    /// A level whose whole bake is estimated to take longer than this many
    /// seconds bakes on save.
    pub large_seconds: f64,
    /// A BSP's bake before one has been timed: Standard's "about 6 s".
    pub guess_bsp_seconds: f64,
    pub caps: Caps,
}

impl Default for Config {
    fn default() -> Self {
        Self { debounce_ms: 2_000, large_seconds: 240.0, guess_bsp_seconds: 6.0, caps: Caps { pages: true } }
    }
}

/// The piece running now.
#[derive(Clone, Debug)]
struct Active {
    piece: Piece,
    run: u64,
    /// The dirty mark it started at.
    started: u64,
    percent: u8,
    /// An edit touched its BSP since: its result is partly stale.
    stale: bool,
    began_ms: u64,
}

/// Where the scheduler stands, for the foot line and the agent API.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    UpToDate,
    /// Edits settling: the bake starts at `at_ms`.
    Settling { at_ms: u64 },
    /// A level that bakes on save has edits waiting for one.
    WaitingForSave,
    Baking,
    /// The last bake failed; edits retry it.
    Failed(String),
}

pub struct Scheduler {
    pub config: Config,
    mode_override: Option<Mode>,
    dirty: Dirty,
    last_edit_ms: u64,
    saved: bool,
    active: Option<Active>,
    /// Pieces that finished and whose lighting the caller has not taken.
    applied: Vec<Piece>,
    failed: Option<String>,
    /// The user stopped a bake: nothing starts, whatever is dirty and
    /// whatever is edited, until [`Self::resume`].
    held: bool,
    /// Seconds one BSP took last (a whole BSP's, for the large-map estimate).
    bsp_seconds: Option<f64>,
    baked_pieces: u64,
}

impl Scheduler {
    pub fn new(config: Config, bsps: impl IntoIterator<Item = u16>) -> Self {
        Self {
            config,
            mode_override: None,
            dirty: Dirty::new(bsps),
            last_edit_ms: 0,
            saved: false,
            active: None,
            applied: Vec::new(),
            failed: None,
            held: false,
            bsp_seconds: None,
            baked_pieces: 0,
        }
    }

    pub fn dirty(&self) -> &Dirty {
        &self.dirty
    }

    pub fn set_bsps(&mut self, bsps: impl IntoIterator<Item = u16>) {
        self.dirty.set_bsps(bsps);
    }

    /// Estimated seconds of a whole-map bake.
    pub fn whole_estimate(&self) -> f64 {
        self.bsp_seconds.unwrap_or(self.config.guess_bsp_seconds) * self.dirty.bsps().len().max(1) as f64
    }

    /// The mode in force: the pinned one, else by the level's size.
    pub fn mode(&self) -> Mode {
        self.mode_override
            .unwrap_or(if self.whole_estimate() > self.config.large_seconds { Mode::OnSave } else { Mode::Background })
    }

    /// Pins the mode (`None`: by the level's size).
    pub fn pin_mode(&mut self, mode: Option<Mode>) {
        self.mode_override = mode;
    }

    /// Holds the scheduler: the user cancelled a bake, so nothing starts
    /// until [`Self::resume`].
    pub fn hold(&mut self) {
        self.held = true;
    }

    /// Lets the held bake start again (the user asked for a bake).
    pub fn resume(&mut self) {
        self.held = false;
    }

    /// Whether a cancelled bake holds the scheduler.
    pub fn held(&self) -> bool {
        self.held
    }

    /// Takes edits in at `now_ms`.
    pub fn edited(&mut self, edits: &[Edit], now_ms: u64) {
        if edits.is_empty() {
            return;
        }
        self.dirty.mark_all(edits);
        self.last_edit_ms = now_ms;
        self.saved = false;
        self.failed = None;
        if let Some(a) = &mut self.active {
            let touched = self.dirty.touched_since(a.piece.bsp(), a.started);
            a.stale |= touched;
        }
    }

    /// The level was saved: a level that bakes on save starts.
    pub fn save(&mut self) {
        self.saved = true;
    }

    /// Pieces whose lighting is ready to take, oldest first.
    pub fn take_applied(&mut self) -> Vec<Piece> {
        std::mem::take(&mut self.applied)
    }

    /// Advances: polls the running bake, cancels it if stale, and starts the
    /// next piece once edits have settled. Call every frame.
    pub fn tick(&mut self, now_ms: u64, runner: &mut dyn Runner, areas: &dyn Areas, active_bsp: Option<u16>) {
        if let Some(a) = &mut self.active {
            match runner.poll(a.run) {
                RunState::Running { percent } => {
                    a.percent = percent;
                    if a.stale {
                        runner.cancel(a.run);
                        // Its bundle is not taken: the next bake covers the edit.
                        self.active = None;
                    }
                }
                RunState::Done { seconds } => {
                    let a = self.active.take().expect("active");
                    self.dirty.clean(&a.piece, a.started);
                    if matches!(a.piece, Piece::Bsp(_)) {
                        self.bsp_seconds = Some(seconds);
                    }
                    self.baked_pieces += 1;
                    self.applied.push(a.piece);
                }
                RunState::Failed(why) => {
                    self.active = None;
                    self.failed = Some(why);
                }
                // Stopped from outside (the user's Cancel): a retry would be
                // a bake nobody asked for.
                RunState::Stopped => {
                    self.active = None;
                    self.held = true;
                }
            }
        }
        if self.held || self.active.is_some() || self.dirty.is_clean() || self.failed.is_some() {
            return;
        }
        if now_ms.saturating_sub(self.last_edit_ms) < self.config.debounce_ms {
            return;
        }
        if self.mode() == Mode::OnSave && !self.saved {
            return;
        }
        if runner.busy() {
            return;
        }
        let Some(piece) = self.dirty.plan(self.config.caps, areas, active_bsp).into_iter().next() else { return };
        let started = self.dirty.mark_now();
        match runner.start(&piece) {
            Ok(run) => self.active = Some(Active { piece, run, started, percent: 0, stale: false, began_ms: now_ms }),
            Err(why) => self.failed = Some(why),
        }
    }

    pub fn phase(&self, now_ms: u64) -> Phase {
        if self.held {
            return Phase::Failed("cancelled; bake lightmaps to start again".into());
        }
        if let Some(why) = &self.failed {
            return Phase::Failed(why.clone());
        }
        if self.active.is_some() {
            return Phase::Baking;
        }
        if self.dirty.is_clean() {
            return Phase::UpToDate;
        }
        if self.mode() == Mode::OnSave && !self.saved {
            return Phase::WaitingForSave;
        }
        let at_ms = self.last_edit_ms + self.config.debounce_ms;
        let _ = now_ms;
        Phase::Settling { at_ms }
    }

    pub fn status(&self, now_ms: u64, areas: &dyn Areas, active_bsp: Option<u16>) -> Status {
        let units = self.dirty.units();
        Status {
            phase: self.phase(now_ms),
            mode: self.mode(),
            areas_left: units.count(),
            whole_bsps: units.whole.clone(),
            area_list: units.areas.clone(),
            causes: self.dirty.causes(),
            queue: self.dirty.plan(self.config.caps, areas, active_bsp),
            running: self.active.as_ref().map(|a| (a.piece.clone(), a.percent, now_ms.saturating_sub(a.began_ms))),
            estimate_seconds: self.whole_estimate(),
            baked_pieces: self.baked_pieces,
        }
    }
}

/// [`Scheduler::status`]'s answer.
#[derive(Clone, Debug)]
pub struct Status {
    pub phase: Phase,
    pub mode: Mode,
    /// Areas left to bake: each dirty area, a whole dirty BSP as one.
    pub areas_left: usize,
    pub whole_bsps: Vec<u16>,
    pub area_list: Vec<(u16, Vec<u32>)>,
    pub causes: BTreeSet<Cause>,
    /// The pieces to bake, the running one first.
    pub queue: Vec<Piece>,
    /// The piece running, its percent and how long it has run, in ms.
    pub running: Option<(Piece, u8, u64)>,
    pub estimate_seconds: f64,
    pub baked_pieces: u64,
}

fn piece_json(p: &Piece) -> Value {
    match p {
        Piece::Bsp(b) => json!({"kind": "bsp", "bsp": b}),
        Piece::Pages { bsp, areas, pages } => json!({"kind": "pages", "bsp": bsp, "areas": areas, "pages": pages}),
    }
}

impl Status {
    /// The foot line, in the editor's words.
    pub fn words(&self) -> String {
        let n = self.areas_left;
        let what = |n: usize| match n {
            0 | 1 => "1 area".to_owned(),
            n => format!("{n} areas"),
        };
        let first = self.causes.contains(&Cause::FirstBake);
        match &self.phase {
            Phase::UpToDate => "Lighting up to date".into(),
            Phase::Failed(why) => format!("Lighting could not update: {why}"),
            Phase::WaitingForSave => "Lighting out of date \u{b7} updates when you save".into(),
            Phase::Settling { .. } if first => "Lighting the level \u{b7} starts in a moment".into(),
            Phase::Settling { .. } => "Lighting out of date \u{b7} updates when you stop editing".into(),
            Phase::Baking if first => match &self.running {
                Some((_, p, _)) if *p > 0 => format!("Lighting the level for the first time\u{2026} {p}%"),
                _ => "Lighting the level for the first time\u{2026}".into(),
            },
            Phase::Baking => match &self.running {
                Some((_, p, _)) if *p > 0 => format!("Updating lighting for {}\u{2026} {p}%", what(n)),
                _ => format!("Updating lighting for {}\u{2026}", what(n)),
            },
        }
    }

    pub fn json(&self) -> Value {
        let (phase, why) = match &self.phase {
            Phase::UpToDate => ("up_to_date", None),
            Phase::Settling { .. } => ("settling", None),
            Phase::WaitingForSave => ("waiting_for_save", None),
            Phase::Baking => ("baking", None),
            Phase::Failed(w) => ("failed", Some(w.clone())),
        };
        json!({
            "phase": phase,
            "words": self.words(),
            "mode": self.mode.name(),
            "areas_left": self.areas_left,
            "dirty": {
                "bsps": self.whole_bsps,
                "areas": self.area_list.iter().map(|(b, a)| json!({"bsp": b, "areas": a})).collect::<Vec<_>>(),
                "causes": self.causes.iter().map(Cause::words).collect::<Vec<_>>(),
            },
            "queue": self.queue.iter().map(piece_json).collect::<Vec<_>>(),
            "running": self.running.as_ref().map(|(p, pct, ms)| json!({"piece": piece_json(p), "percent": pct, "ms": ms})),
            "estimate_seconds": self.estimate_seconds,
            "baked_pieces": self.baked_pieces,
            "error": why,
        })
    }
}

#[cfg(test)]
mod tests;
