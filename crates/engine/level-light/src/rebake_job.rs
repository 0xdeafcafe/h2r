//! The rebake's pure parts: [`Job`], the state machine of one rebake
//! beside the game, and [`parse_line`], the reader of the bake's phase
//! lines. `game-render`'s `rebake_job` drives them with the child process,
//! the statics and the thread (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "Rebake from the game").
use std::collections::{BTreeSet, VecDeque};

use level_packs::lightmap_recipe as recipe;
use serde_json::{Value, json};

/// What a held BSP's lightmaps say while its rebake runs.
pub const BAKING_WHY: &str = "baking: retail lightmaps until done";
/// Lines of the bake's output `lighting.state` keeps.
pub const TAIL: usize = 12;
/// A kept line's longest, in chars.
const LINE_MAX: usize = 240;
/// Where a rebake stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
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
    pub fn name(self) -> &'static str {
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
pub enum Line {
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
pub fn parse_line(line: &str) -> Line {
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
            let Some(percent) = pct.parse::<u8>().ok().filter(|p| *p <= 100) else { return Line::Other };
            let left_s = tail
                .strip_prefix(", about ")
                .and_then(|t| t.strip_suffix(" s left"))
                .and_then(|t| t.parse().ok());
            return Line::Progress { percent, left_s };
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
pub enum Exit {
    Ok,
    /// Its exit status, as said (`exit status: 1`, `signal: 9`).
    Status(String),
    /// It could not be started.
    Spawn(String),
}

/// What a rebake bakes: the map and its BSPs (`agent_proto::rebake::Handoff`,
/// less what only the process that bakes reads).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub map: String,
    pub bsps: Vec<u16>,
}

/// One rebake: its BSPs, where it is, the output's last lines and the
/// outcome. Pure: [`start`] and the thread feed it.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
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
    pub const fn idle() -> Self {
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
    pub fn start(&mut self, plan: &Plan) -> Result<(), String> {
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
    pub fn bsp(&self) -> Option<u16> {
        (self.state == State::Running).then(|| self.bsps.get(self.at).copied()).flatten()
    }

    /// One line of the bake's output.
    pub fn line(&mut self, text: &str) {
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
    pub fn exited(&mut self, exit: Exit) {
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
    pub fn finish(&mut self, cancelled: bool, active: Option<(&str, u16)>) -> bool {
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
    pub fn loaded(&mut self, map: &str, bsp: u16) {
        if self.state == State::Reloading && self.awaiting == Some(bsp) && recipe::bare_map(map) == self.map {
            self.state = State::Done;
            self.awaiting = None;
            self.phase = "swapped in".into();
        }
    }

    /// Whether `map`'s BSP `bsp` draws retail lightmaps for this bake.
    /// Never under Dynamic, which draws no baked page: it keeps drawing the
    /// live sun and sky while the bake runs (`holds_in`).
    pub fn holds(&self, map: &str, bsp: u16) -> bool {
        self.holds_in(map, bsp, crate::dynamic_prep::chosen())
    }

    pub fn holds_in(&self, map: &str, bsp: u16, dynamic: bool) -> bool {
        !dynamic && self.state == State::Running && self.held.contains(&bsp) && recipe::bare_map(map) == self.map
    }

    /// The whole bake's progress, 0 to 100.
    pub fn percent(&self) -> u8 {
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
    pub fn json(&self) -> Value {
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

#[cfg(test)]
mod tests;
