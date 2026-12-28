//! The Profiler's state (docs/apps/studio/design/profiler.md): the frames
//! the running game says it drew, the recordings kept of them, and what the
//! screen and `profiler.*` show. `play::profiler` reads the game and hands
//! each answer to [`Profiler::take`]; nothing here calls it.
//!
//! The game is read only while something looks: the page draws, a recording
//! runs, or a `profiler.watch` lease holds. Holding the strip stops the
//! reads too, so a frame can be looked at without asking for more.

pub mod files;
pub mod told;

use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};

use perf_recording::costs::Kind;
use perf_recording::read::Totals;
use perf_recording::{Hitch, LINE_60, LINE_120, Recording, Source};
use serde_json::Value;

pub use files::{Entry, Files};
pub use told::Told;

/// How much the strip holds while nothing is recorded.
pub const KEPT_MS: f64 = 30_000.0;
/// A recording ends by itself after this long: a frame is a few kilobytes.
pub const LONGEST: Duration = Duration::from_secs(120);
/// Hitches kept, the oldest go first.
pub const HITCHES: usize = 200;
/// The page is gone when it has not drawn for this long.
const HIDDEN_AFTER: Duration = Duration::from_millis(1500);
/// How often what runs beside the game is measured.
const BESIDE_EVERY: Duration = Duration::from_secs(1);

/// What the page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Frames,
    Drawing,
    Memory,
}

impl View {
    pub const ALL: [View; 3] = [View::Frames, View::Drawing, View::Memory];

    pub fn id(self) -> &'static str {
        match self {
            Self::Frames => "frames",
            Self::Drawing => "drawing",
            Self::Memory => "memory",
        }
    }

    pub fn parse(id: &str) -> Option<View> {
        Self::ALL.into_iter().find(|v| v.id() == id)
    }
}

/// How long a frame may be before it is gold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Line {
    /// 33.3 ms, the original's.
    Thirty,
    #[default]
    Sixty,
    OneTwenty,
}

impl Line {
    pub const ALL: [Line; 3] = [Line::Thirty, Line::Sixty, Line::OneTwenty];

    pub fn ms(self) -> f64 {
        match self {
            Self::Thirty => 2.0 * LINE_60,
            Self::Sixty => LINE_60,
            Self::OneTwenty => LINE_120,
        }
    }

    pub fn fps(self) -> u32 {
        match self {
            Self::Thirty => 30,
            Self::Sixty => 60,
            Self::OneTwenty => 120,
        }
    }

    pub fn of_fps(fps: u64) -> Option<Line> {
        Self::ALL.into_iter().find(|l| u64::from(l.fps()) == fps)
    }
}

/// Which recording is looked at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Shown {
    #[default]
    Live,
    /// A kept one, by its id.
    Kept(String),
}

/// What it is held against.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Against {
    /// The last good one of its level.
    #[default]
    Good,
    Nothing,
    Kept(String),
}

/// One answer of the game, or that there was none.
#[derive(Clone, Debug)]
pub enum Said {
    Frames(Value),
    Gpu(Value),
    /// The once a second reads: each method and its answer, those that
    /// answered.
    Moment(Vec<(&'static str, Value)>),
    Drawing(Value),

    /// A read that gave nothing. `what` is the reader, `why` in the game's
    /// words.
    Failed { what: Reader, why: String },
}

/// The threads that read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reader {
    Frames,
    Gpu,
    Moment,
    Drawing,
}

/// Where a costly call leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jump {
    /// The object, as the game's hex word or its id.
    pub object: String,
    /// Its tag, and not its place in the level.
    pub tag: bool,
}

/// A process that runs while the game is measured.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Process {
    pub name: &'static str,
    pub does: &'static str,
    /// Milliseconds a frame of its own takes.
    pub frame_ms: Option<f64>,
    pub fps: Option<f64>,
    /// Percent of one core.
    pub cpu: Option<f64>,
    pub bytes: Option<u64>,
}

/// Whether what a call was given under `key` is an object of the level.
pub fn an_object(key: &str) -> bool {
    matches!(key, "object_a" | "object_b")
}

/// A live lookup accepts a game handle, a named datum or a player index.
/// Omit missing handles and arguments that merely happen to look numeric.
pub fn object_argument(key: &str, word: &str) -> bool {
    if !an_object(key) {
        return false;
    }
    let hex = if let Some(handle) = word.strip_prefix("0x") {
        handle
    } else if let Some((kind, value)) = word.split_once('.') {
        if kind == "player" {
            return value.parse::<u32>().is_ok();
        }
        if kind.is_empty() || !kind.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return false;
        }
        value
    } else {
        return false;
    };
    hex.len() == 8 && u32::from_str_radix(hex, 16).is_ok_and(|id| id != u32::MAX && id != 0)
}

/// A recording being made.
#[derive(Debug)]
struct Making {
    recording: Recording,
    since: Instant,
    /// Functions are sampled too.
    sample: bool,
}

#[derive(Debug)]
enum Undo {
    Name(String, String),
    Good(String, Option<String>),
    Removed { path: std::path::PathBuf, saved: Option<Box<Recording>>, good: Option<String>, shown: bool, against: bool, picked: Option<u64> },
    Cleared(VecDeque<Hitch>),
}

#[derive(Debug, Default)]
pub struct Profiler {
    undo: Option<Undo>,
    pub view: View,
    /// The list of costs in front.
    pub kind: Option<Kind>,
    pub line: Line,
    /// The next recording samples functions.
    pub sample: bool,
    live: Recording,
    /// Goes up with every change to what could be shown.
    revision: u64,
    /// The game read, by its session.
    session: Option<u64>,
    held: bool,
    seen: Option<Instant>,
    lease: Option<Instant>,
    making: Option<Making>,
    pub shown: Shown,
    pub against: Against,
    pub picked: Option<u64>,
    pub files: Files,
    hitches: VecDeque<Hitch>,
    /// Hitches not on disk yet.
    unsaved: bool,
    trouble: BTreeMap<Reader, String>,
    systems: Option<Totals>,
    steps: Option<Totals>,
    /// A look at one frame's drawing is asked for.
    draw: bool,
    /// The game was asked for one and has not answered.
    drawing: bool,
    /// An object to go to, asked for and not looked up yet.
    pub jump: Option<Jump>,
    pub beside: Vec<Process>,
    beside_at: Option<Instant>,
    told: Option<Rc<Told>>,
}

/// Milliseconds since 1970.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl Profiler {
    /// The page is drawn: it is read for.
    pub fn look(&mut self, now: Instant) {
        self.seen = Some(now);
    }

    /// Read for `time` more though no page shows.
    pub fn watch(&mut self, now: Instant, time: Duration) {
        self.lease = (time > Duration::ZERO).then(|| now + time);
    }

    /// How much longer a lease holds.
    pub fn leased(&self, now: Instant) -> Duration {
        self.lease.map_or(Duration::ZERO, |end| end.saturating_duration_since(now))
    }

    /// Whether the game should be read now.
    pub fn wants(&self, now: Instant) -> bool {
        let page = self.seen.is_some_and(|t| now.saturating_duration_since(t) < HIDDEN_AFTER) && !self.held && self.shown == Shown::Live;
        self.making.is_some() || !self.leased(now).is_zero() || page
    }

    pub fn held(&self) -> bool {
        self.held
    }

    /// Stop the strip where it is, or let it go on.
    pub fn hold(&mut self, held: bool) {
        self.held = held;
        if !held {
            self.picked = None;
        }
    }

    pub fn paired(&self) -> bool {
        self.session.is_some()
    }

    /// The game read is now `session`'s. Another one's frames are not
    /// carried over: its numbers begin again.
    pub fn follow(&mut self, session: Option<u64>) {
        if self.session == session {
            return;
        }
        if session.is_some() {
            self.live = Recording::default();
            self.picked = if self.shown == Shown::Live { None } else { self.picked };
            self.revision += 1;
        }
        // What was recorded until the game went is kept.
        if self.making.is_some() {
            let _ = self.stop();
        }
        self.session = session;
        self.drawing = false;
        self.trouble.clear();
        self.pause();
    }

    /// The reads stopped: the totals begin again with the next.
    pub fn pause(&mut self) {
        (self.systems, self.steps) = (None, None);
    }

    /// Why a reader gives nothing, in the game's words.
    pub fn trouble(&self, what: Reader) -> Option<&str> {
        self.trouble.get(&what).map(String::as_str)
    }

    /// One answer.
    pub fn take(&mut self, said: Said) {
        self.revision += 1;
        match said {
            Said::Frames(v) => {
                self.trouble.remove(&Reader::Frames);
                let added = self.live.take_capture(&v);
                let from = self.live.frames.len() - added;
                self.keep_hitches(from);
                self.live.trim(KEPT_MS);
                if let Some(m) = &mut self.making {
                    m.recording.take_capture(&v);
                }
            }
            Said::Gpu(v) => {
                self.trouble.remove(&Reader::Gpu);
                self.each(|r| {
                    r.take_gpu(&v);
                });
            }
            Said::Moment(answers) => {
                self.trouble.remove(&Reader::Moment);
                self.moment(&answers);
            }
            Said::Drawing(v) => {
                self.trouble.remove(&Reader::Drawing);
                self.drawing = false;
                let drawing = perf_recording::read::drawing(&v);
                self.each(|r| r.drawing.clone_from(&drawing));
            }
            Said::Failed { what, why } => {
                self.drawing &= what != Reader::Drawing;
                if what == Reader::Gpu {
                    self.each(|r| {
                        if r.gpu.is_empty() {
                            r.no_gpu = Some(why.clone());
                        }
                    });
                }
                self.trouble.insert(what, why);
            }
        }
    }

    /// Do the same to the strip and to the recording under way.
    fn each(&mut self, mut f: impl FnMut(&mut Recording)) {
        f(&mut self.live);
        if let Some(m) = &mut self.making {
            f(&mut m.recording);
        }
    }

    fn keep_hitches(&mut self, from: usize) {
        let at = now_ms();
        let new = perf_recording::hitches(&self.live.frames, from);
        self.unsaved |= !new.is_empty();
        self.hitches.extend(new.into_iter().map(|h| Hitch { at, ..h }));
        while self.hitches.len() > HITCHES {
            self.hitches.pop_front();
        }
    }

    fn moment(&mut self, answers: &[(&'static str, Value)]) {
        let of = |method: &str| answers.iter().find(|(m, _)| *m == method).map(|(_, v)| v);
        let steps = of("profile.counters").and_then(Totals::steps);
        let systems = of("sim.ledger").and_then(Totals::systems);
        // Both are over the frames between the two readings.
        let frames = steps.as_ref().zip(self.steps.as_ref()).map_or(0.0, |(now, was)| now.count - was.count);
        let (was_steps, was_systems) = (self.steps.take(), self.systems.take());
        self.each(|r| {
            if let (Some(was), Some(now)) = (&was_steps, &steps) {
                r.steps.add(was, now, frames);
            }
            if let (Some(was), Some(now)) = (&was_systems, &systems) {
                r.systems.add(was, now, frames);
            }
            if let Some(v) = of(agent_proto::method::HOST_MEMORY) {
                r.take_memory(v);
            }
            if let Some(v) = of("host.memory.gpu") {
                r.take_census(v);
            }
            if let Some(v) = of("host.threads") {
                r.take_threads(v);
            }
            if let Some(v) = of("render.stats") {
                r.take_targets(v);
            }
            if let Some(build) = of("game.code").and_then(|v| v["stamp"].as_str()).and_then(|s| s.lines().next()) {
                r.build = Some(build.to_owned());
            }
        });
        (self.steps, self.systems) = (steps, systems);
    }

    // ---- recording -------------------------------------------------------

    /// How long the recording under way has run.
    pub fn recording(&self, now: Instant) -> Option<Duration> {
        self.making.as_ref().map(|m| now.saturating_duration_since(m.since))
    }

    /// Whether functions are sampled now.
    pub fn sampling(&self) -> bool {
        self.making.as_ref().is_some_and(|m| m.sample)
    }

    /// Start a recording of the running game.
    pub fn record(&mut self, now: Instant) -> Result<(), String> {
        if self.session.is_none() {
            return Err("no game is running: Play starts one".into());
        }
        if self.making.is_some() {
            return Err("a recording is under way".into());
        }
        let recording = Recording { build: self.live.build.clone(), no_gpu: self.live.no_gpu.clone(), ..Recording::default() };
        self.making = Some(Making { recording, since: now, sample: self.sample });
        self.held = false;
        self.show(Shown::Live);
        Ok(())
    }

    /// End the recording under way, keep it and show it. Its id, or why
    /// there is none.
    pub fn stop(&mut self) -> Result<String, String> {
        let made = self.making.take().ok_or("nothing is being recorded")?;
        self.keep(made.recording)
    }

    /// Keep what the strip holds now, as a recording.
    pub fn keep_last(&mut self) -> Result<String, String> {
        self.keep(self.live.clone())
    }

    fn keep(&mut self, mut r: Recording) -> Result<String, String> {
        if r.frames.is_empty() {
            return Err("no frame came from the game, so there is nothing to keep".into());
        }
        r.ended = now_ms();
        r.source = Source::Game;
        r.name = self.files.free_name(r.map().unwrap_or("Menu"));
        let id = self.files.add(r);
        self.show(Shown::Kept(id.clone()));
        Ok(id)
    }

    // ---- what shows ------------------------------------------------------

    /// Look at the strip or at a kept recording.
    pub fn show(&mut self, what: Shown) {
        if self.shown != what {
            if let Shown::Kept(id) = &what {
                self.files.again(id);
                self.files.load(id);
            }
            self.shown = what;
            self.picked = None;
            self.revision += 1;
        }
    }

    pub fn hold_against(&mut self, what: Against) {
        if let Against::Kept(id) = &what {
            self.files.again(id);
            self.files.load(id);
        }
        self.against = what;
        self.revision += 1;
    }

    /// The recording looked at: `None` while it is read from the disk.
    pub fn showing(&self) -> Option<&Recording> {
        match &self.shown {
            Shown::Live => Some(&self.live),
            Shown::Kept(id) => self.files.get(id),
        }
    }

    /// The strip, whatever is shown.
    pub fn live(&self) -> &Recording {
        &self.live
    }

    /// The id of the one it is held against. Never itself.
    pub fn against_id(&self) -> Option<String> {
        let id = match &self.against {
            Against::Nothing => return None,
            Against::Kept(id) => id.clone(),
            Against::Good => self.files.good(self.showing()?.map()?)?.to_owned(),
        };
        (self.shown != Shown::Kept(id.clone())).then_some(id)
    }

    /// The shown recording is the one to be as good as, for its level.
    pub fn mark_good(&mut self, good: bool) -> Result<(), String> {
        let Shown::Kept(id) = self.shown.clone() else {
            return Err("keep a recording first: the strip moves on".into());
        };
        let map = self.showing().and_then(Recording::map).ok_or("it is not of one level")?.to_owned();
        let was = self.files.good(&map).map(str::to_owned);
        if was.as_deref() != good.then_some(id.as_str()) {
            self.undo = Some(Undo::Good(map.clone(), was));
        }
        self.files.set_good(&map, good.then_some(id));
        self.revision += 1;
        Ok(())
    }

    pub(crate) fn rename_recording(&mut self, id: &str, name: &str) -> Result<(), String> {
        let old = self.files.entry(id).ok_or("This recording is no longer listed")?.head.name.clone();
        self.files.rename(id, name).map_err(|_| "The recording needs a name and a writable file".to_owned())?;
        if old != name.trim() {
            self.undo = Some(Undo::Name(id.into(), old));
        }
        Ok(())
    }

    pub(crate) fn remove_off(&self, id: &str) -> Option<&'static str> {
        (self.files.get(id).is_none() && !self.files.entry(id).is_some_and(Entry::elsewhere))
            .then_some("Open this recording first so you can undo its deletion")
    }

    pub(crate) fn remove_recording(&mut self, id: &str) -> Result<(), String> {
        if let Some(reason) = self.remove_off(id) {
            return Err(reason.to_owned());
        }
        let entry = self.files.entry(id).ok_or("This recording is no longer listed")?;
        let undo = Undo::Removed {
            path: entry.path.clone(),
            saved: if entry.elsewhere() { None } else { self.files.get(id).cloned().map(Box::new) },
            good: entry.head.map.clone().filter(|map| self.files.good(map) == Some(id)),
            shown: self.shown == Shown::Kept(id.into()),
            against: self.against == Against::Kept(id.into()),
            picked: self.picked,
        };
        self.delete(id)?;
        self.undo = Some(undo);
        Ok(())
    }

    pub(crate) fn can_undo_recording(&self) -> bool {
        self.undo.is_some()
    }

    pub(crate) fn undo_recording(&mut self) -> Result<(), String> {
        let Some(undo) = self.undo.take() else { return Ok(()) };
        match undo {
            Undo::Name(id, name) => self.files.rename(&id, &name).map_err(|_| "The previous name could not be restored".to_owned())?,
            Undo::Good(map, was) => self.files.set_good(&map, was),
            Undo::Removed { path, saved, good, shown, against, picked } => {
                let id = match saved {
                    Some(recording) => self.files.add(*recording),
                    None => self.files.open_elsewhere(&path),
                };
                if let Some(map) = good {
                    self.files.set_good(&map, Some(id.clone()));
                }
                if shown {
                    self.show(Shown::Kept(id.clone()));
                    self.pick(picked);
                }
                if against {
                    self.hold_against(Against::Kept(id));
                }
            }
            Undo::Cleared(mut hitches) => {
                hitches.append(&mut self.hitches);
                hitches.drain(..hitches.len().saturating_sub(HITCHES));
                self.hitches = hitches;
                self.unsaved = true;
            }
        }
        self.revision += 1;
        Ok(())
    }

    /// Forget a kept recording and take its file away.
    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        self.files.delete(id)?;
        self.undo = None;
        if self.shown == Shown::Kept(id.to_owned()) {
            self.show(Shown::Live);
        }
        if self.against == Against::Kept(id.to_owned()) {
            self.against = Against::Good;
        }
        self.revision += 1;
        Ok(())
    }

    pub fn pick(&mut self, frame: Option<u64>) {
        // The strip runs on: a frame looked at is lost unless it stops.
        if frame.is_some() && self.shown == Shown::Live && self.making.is_none() {
            self.held = true;
        }
        self.picked = frame;
    }

    /// Hitches of the running game, the newest last, or the shown
    /// recording's own.
    pub fn hitches(&mut self) -> Vec<Hitch> {
        if self.shown == Shown::Live { self.hitches.iter().cloned().collect() } else { self.told().hitches.clone() }
    }

    /// History belongs to the live session even while a file is selected.
    pub(crate) fn live_hitches(&self) -> impl DoubleEndedIterator<Item = &Hitch> {
        self.hitches.iter()
    }

    /// How many hitches of the running game are kept.
    pub fn hitches_seen(&self) -> usize {
        self.hitches.len()
    }

    /// The objects the longest call named `name` of frame `number` was
    /// given.
    pub fn objects(&self, number: u64, name: &str) -> Vec<String> {
        let sim = self.showing().and_then(|r| r.frame(number)).and_then(|f| f.sim.as_ref());
        let call = sim.and_then(|s| s.calls.iter().find(|p| p.name == name));
        let given = call.into_iter().flat_map(|p| &p.given);
        given.filter(|(key, word)| object_argument(key, word)).map(|(_, word)| word.clone()).collect()
    }

    /// The hitch before or after the picked frame, or the last.
    pub fn next_hitch(&mut self, back: bool) -> Option<u64> {
        let of: Vec<u64> = {
            let r = self.showing()?;
            let here = perf_recording::hitches(&r.frames, 0);
            here.iter().map(|h| h.frame.number).collect()
        };
        match self.picked {
            None => of.last().copied(),
            Some(p) if back => of.iter().rev().find(|n| **n < p).copied(),
            Some(p) => of.iter().find(|n| **n > p).copied(),
        }
    }

    pub fn clear_hitches(&mut self) {
        if !self.hitches.is_empty() {
            self.undo = Some(Undo::Cleared(std::mem::take(&mut self.hitches)));
            self.unsaved = true;
        }
    }

    /// The list of costs in front: what was picked, or the threads.
    pub fn list(&self) -> Kind {
        self.kind.unwrap_or(Kind::Part)
    }

    /// What the page says of the shown recording, made once a change.
    pub fn told(&mut self) -> Rc<Told> {
        // The one it is held against is asked for here: a level's last good
        // one is not known before the level is.
        let against = self.against_id();
        if let Shown::Kept(id) = &self.shown {
            self.files.load(id);
        }
        if let Some(id) = &against {
            self.files.load(id);
        }
        let key = told::Key { revision: self.revision + self.files.revision(), kind: self.kind, line: self.line, against };
        if let Some(t) = self.told.as_ref().filter(|t| t.key == key) {
            return t.clone();
        }
        let then = key.against.as_deref().and_then(|id| self.files.get(id));
        let told = Rc::new(match self.showing() {
            Some(r) => Told::of(r, then, key),
            None => Told::empty(key),
        });
        self.told = Some(told.clone());
        told
    }

    // ---- the pump --------------------------------------------------------

    /// Ask for one frame's drawing at the next read.
    pub fn look_at_drawing(&mut self) {
        self.draw = true;
    }

    /// Whether one is asked for and has not come.
    pub fn asks_drawing(&self) -> bool {
        self.draw || self.drawing
    }

    pub fn take_drawing_ask(&mut self) -> bool {
        let asked = std::mem::take(&mut self.draw);
        self.drawing |= asked && self.session.is_some();
        asked
    }

    /// Once a turn: take what the disk gave, end a recording that is long
    /// enough, and write the hitches down.
    pub fn turn(&mut self, now: Instant) {
        self.files.turn();
        if let Shown::Kept(id) = &self.shown
            && self.files.failed(id)
        {
            self.show(Shown::Live);
        }
        if self.recording(now).is_some_and(|t| t >= LONGEST) {
            // It has frames, or there is nothing to say: the reader said why.
            let _ = self.stop();
        }
        if self.unsaved && self.files.save_hitches(self.hitches.make_contiguous()) {
            self.unsaved = false;
        }
    }

    /// The recordings are kept in `dir`. The first time, what is there is
    /// listed.
    pub fn open_files(&mut self, dir: std::path::PathBuf) {
        if self.files.open(dir) {
            self.undo = None;
            self.hitches = self.files.read_hitches().into();
            self.revision += 1;
        }
    }

    pub fn beside_due(&mut self, now: Instant) -> bool {
        let due = self.beside_at.is_none_or(|t| now.saturating_duration_since(t) >= BESIDE_EVERY);
        if due {
            self.beside_at = Some(now);
        }
        due
    }
}

#[cfg(test)]
#[path = "profiler/tests.rs"]
mod tests;
