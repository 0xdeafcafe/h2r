//! Training clankers (docs/apps/studio/design/training.md): what a run is
//! asked to be, the run in hand and its steps, the rounds it plays, the
//! clankers that were saved and two of them against each other. The search
//! itself is [`sim_bench::clanker`]; this gives it rounds and keeps what
//! came back.
//!
//! The rounds are a job of their own ([`Rounds`]): `h2 sim batch` children
//! at the lowest priority, one batch a try, started by
//! [`App::training_start`] alone, never by the screen that shows them. They
//! stop at once when a game is being played on this machine ([`Gate`]) and
//! go on some time after it has gone.
//!
//! Everything is on disk as it comes: `run.json` after every try, and each
//! round's report in its folder, so a pause, a hold and a Studio that was
//! closed all lose no more than the rounds that were under way.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sim_bench::clanker::{self, Player, Run, Scored, Setup, Side, Try};
use sim_bench::config::{BotParams, Skill};
use sim_bench::metrics::Report;

use super::{Action, App};

pub mod models;
pub mod play;
pub(crate) mod reel;
mod sim;
#[cfg(test)]
pub(crate) mod tests;
pub mod watch;

pub use models::Model;
pub use reel::Reel;
pub use watch::Watching;

/// How often the folders of the rounds under way are looked at.
const LOOK: Duration = Duration::from_millis(500);
/// How long no game has been seen before a held run goes on.
const SETTLE: Duration = Duration::from_secs(20);
/// How many times the rounds a try lacks are played again.
const ATTEMPTS: u32 = 2;
/// Rounds of a finished step's best try that are kept to be watched.
pub const KEPT: usize = 4;
/// Seeds two clankers play each other a map.
pub const VERSUS_ROUNDS: u32 = 12;
/// Rounds at once: each is a whole game.
pub const MAX_PARALLEL: u32 = 4;

/// What plays the rounds of a batch file.
pub trait Rounds: Send {
    /// Starts `dir/batch.json`. Its rounds end as `<out>/runs/<id>/report.json`.
    fn start(&mut self, dir: &Path, parallel: u32) -> Result<(), String>;
    fn poll(&mut self) -> Batch;
    fn stop(&mut self);
}

/// How the batch under way is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Batch {
    Playing,
    /// It has ended; why, in its own last words.
    Ended(String),
}

/// Whether rounds may be played now. The window's game link says
/// ([`crate::play::Play::update`]), as it is what looks for games.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Gate {
    /// Nobody has looked yet.
    #[default]
    Unknown,
    Free,
    /// A game is being played: which.
    Game(&'static str),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// No run is open.
    #[default]
    Idle,
    Playing,
    /// It waits for this, and goes on by itself.
    Held(String),
    Paused,
    /// It was ended at its last finished step.
    Stopped,
    /// It played every step it was asked for.
    Done,
    Failed(String),
}

impl State {
    pub fn name(&self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Playing => "playing",
            State::Held(_) => "held",
            State::Paused => "paused",
            State::Stopped => "stopped",
            State::Done => "done",
            State::Failed(_) => "failed",
        }
    }

    /// It plays, or will by itself.
    pub fn active(&self) -> bool {
        matches!(self, State::Playing | State::Held(_))
    }

    pub fn why(&self) -> Option<&str> {
        match self {
            State::Held(why) | State::Failed(why) => Some(why),
            _ => None,
        }
    }
}

/// Where runs and clankers are kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dirs {
    pub runs: PathBuf,
    pub models: PathBuf,
}

impl Dirs {
    /// The machine's own cache. Never a package, and never another machine.
    fn here() -> Dirs {
        let cache = agent_proto::cache_dir();
        Dirs { runs: cache.join("studio").join("training"), models: cache.join("models") }
    }
}

/// The run in hand.
#[derive(Clone, Debug)]
pub struct Open {
    /// Its folder's name.
    pub id: String,
    pub dir: PathBuf,
    pub run: Run,
}

/// A run on disk, for the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub id: String,
    pub name: String,
    pub made: u64,
    pub steps: usize,
    pub of: u32,
    /// What it came to at its last step.
    pub reward: Option<f64>,
}

/// Two clankers against each other.
#[derive(Clone, Debug)]
pub struct Versus {
    pub a: Player,
    pub b: Player,
    pub state: State,
    /// What `a` came to against `b`, over the rounds that ended.
    pub scored: Option<Scored>,
    pub done: usize,
    pub total: usize,
    pub setup: Setup,
    pub seeds: Vec<u64>,
    pub players: [String; 2],
    /// Present only when a player came directly from an open run.
    pub run: Option<String>,
    dir: PathBuf,
    /// Tries of the same rounds.
    attempt: u32,
}

impl Versus {
    pub fn includes(&self, run: &str, step: u32) -> bool {
        self.run.as_deref() == Some(run)
            && self.players.iter().any(|id| id.strip_prefix("step:").and_then(|n| n.parse::<u32>().ok()) == Some(step))
    }
}

enum Edit {
    Setup(Box<Setup>, String, u32),
    Kept(Box<Model>),
}

/// Whose rounds a batch plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum For {
    Run,
    Versus,
}

/// The batch under way.
struct Playing {
    whose: For,
    /// The folder of the try.
    dir: PathBuf,
    done: usize,
    total: usize,
    attempt: u32,
    /// When it began, or its last round ended.
    since: Instant,
}

/// How fast the rounds of this session went.
#[derive(Clone, Copy, Debug, Default)]
struct Pace {
    rounds: f64,
    seconds: f64,
}

/// What Bots and training shows: a clanker's training, matches of bots on
/// the open level, or its superbounces tried one by one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Train,
    Playtest,
    Superbounce,
}

impl View {
    pub const ALL: [View; 3] = [View::Train, View::Playtest, View::Superbounce];
}

/// The screen's and the calls' state (`App::training`).
#[derive(Default)]
pub struct Training {
    pub view: View,
    /// What the next run is asked to be.
    pub form: Setup,
    /// The next run's name; empty, it is named after its map.
    pub name: String,
    /// Rounds at once; 0 is what this machine can spare.
    pub parallel: u32,
    pub open: Option<Open>,
    pub state: State,
    pub versus: Option<Versus>,
    pub gate: Gate,
    /// The step that is looked at; the last when none is.
    pub step: Option<u32>,
    pub watching: Option<Watching>,
    /// Its film, when it left one or is leaving one.
    pub(crate) reel: Option<Reel>,
    /// What answers for a match that is still played.
    pub(crate) line: Option<crate::play::apart::Line>,
    /// Bumped when what is drawn of the watched round changes.
    pub watch_rev: u64,
    runs: Vec<Kept>,
    models: Vec<Model>,
    edits: Vec<Edit>,
    read: bool,
    dirs: Option<Dirs>,
    source: Option<Box<dyn Rounds>>,
    playing: Option<Playing>,
    /// Since when no game has been seen, while it is held.
    free_since: Option<Instant>,
    looked: Option<Instant>,
    pace: Pace,
}

/// What the screen and the calls ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum TrainingAction {
    /// What the next run is asked to be.
    Form(Box<Setup>),
    Name(String),
    Parallel(u32),
    Start,
    Pause,
    Stop,
    Resume,
    /// Open a run of the list, paused where it was left.
    Open(String),
    Step(Option<u32>),
    /// Keep the clanker of a step under a name.
    Save { step: Option<u32>, name: String },
    /// Two against each other.
    Test { players: [String; 2] },
    Undo,
    StopVersus,
    /// Watch a round of a step in the World.
    Watch { step: u32, round: String },
    Watched(watch::Op),
    /// Seat a saved clanker in the game that is running.
    Play { model: String, count: u8, team: Option<u8> },
}

fn unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// A folder's name made of `name`: letters, digits and dashes.
fn slug(name: &str) -> String {
    let words: Vec<String> = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_ascii_lowercase).collect();
    let mut out = words.join("-");
    out.truncate(40);
    if out.is_empty() { "clanker".into() } else { out }
}

/// `name` in `dir`, or with the first number that no folder has.
fn fresh(dir: &Path, name: &str) -> PathBuf {
    let free = std::iter::once(name.to_owned()).chain((2..).map(|n| format!("{name}-{n}")));
    free.map(|n| dir.join(n)).find(|p| !p.exists()).unwrap_or_else(|| dir.join(name))
}

/// Write `text` whole, or leave what was there.
fn write(path: &Path, text: &str) -> Result<(), String> {
    let part = path.with_extension("part");
    std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, path)).map_err(|e| format!("{}: {e}", path.display()))
}

/// The game's own numbers at `skill`, for what a tuning leaves out.
pub fn built_in(skill: &str) -> BotParams {
    let skill = bots::mind::Skill::parse(skill).unwrap_or_default();
    let aim = skill.base_aim();
    BotParams {
        reaction: Some(aim.reaction),
        error: Some(aim.error),
        lead: Some(aim.lead),
        gain: Some(aim.gain),
        fire_cone_deg: Some(aim.fire_cone.to_degrees()),
        burst_on: aim.burst.map(|b| b.0),
        burst_off: aim.burst.map(|b| b.1),
        grenades_per_minute: Some(aim.grenades_per_minute),
        awareness: Some(bots::decisions::base_awareness(skill)),
        ..BotParams::default()
    }
}

/// The folder of try `one` of step `n`.
fn try_dir(run: &Path, n: u32, one: &str) -> PathBuf {
    run.join(format!("step-{n}")).join(one)
}

/// The folders of the rounds under `dir` that have a report, over every
/// attempt.
fn ended(dir: &Path) -> Vec<PathBuf> {
    let read = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let results = read(dir).into_iter().filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("results")));
    let mut out: Vec<PathBuf> = results.flat_map(|r| read(&r.join("runs"))).filter(|p| p.join("report.json").is_file()).collect();
    out.sort();
    out
}

fn round_id(dir: &Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The reports under `dir`, one a round. One that is still being written does
/// not read and is left for later.
fn reports(dir: &Path) -> Vec<(String, Report)> {
    let mut seen = BTreeSet::new();
    let read = |p: &PathBuf| serde_json::from_slice(&std::fs::read(p.join("report.json")).ok()?).ok();
    ended(dir).iter().filter_map(|p| Some((round_id(p), read(p)?))).filter(|(id, _)| seen.insert(id.clone())).collect()
}

/// The seeds of `asked` that lack a round.
fn missing(setup: &Setup, asked: &[u64], have: &[(String, Report)]) -> Vec<u64> {
    let rounds = |seed: u64| {
        let name = format!("-s{seed}");
        have.iter().filter(|(id, _)| sim_bench::tune::pair_key(id).ends_with(&name)).count()
    };
    let all = setup.maps.len() * setup.side.legs() as usize;
    asked.iter().copied().filter(|s| rounds(*s) < all).collect()
}

/// Remove a folder this run made.
fn clear(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

impl Training {
    /// A completed result supplied by an isolated tour, ready before any
    /// worker reads runs or models from disk.
    pub(crate) fn tour_result(form: Setup, open: Open, row: Kept, model: Model, step: u32, dirs: Dirs) -> Self {
        Self {
            form,
            open: Some(open),
            state: State::Done,
            step: Some(step),
            runs: vec![row],
            models: vec![model],
            dirs: Some(dirs),
            read: true,
            ..Self::default()
        }
    }

    pub fn runs(&self) -> &[Kept] {
        &self.runs
    }

    pub fn models(&self) -> &[Model] {
        &self.models
    }

    pub fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }

    /// Where they are kept. A run of the tests has folders of its own.
    pub fn dirs(&self) -> Dirs {
        self.dirs.clone().unwrap_or_else(|| {
            if cfg!(test) || crate::play::pair::isolated().is_some() {
                let own = std::env::temp_dir().join(format!("h2-studio-training-{}", std::process::id()));
                return Dirs { runs: own.join("runs"), models: own.join("models") };
            }
            Dirs::here()
        })
    }

    #[cfg(test)]
    pub(crate) fn with(dirs: Dirs, source: Box<dyn Rounds>) -> Training {
        Training { dirs: Some(dirs), source: Some(source), gate: Gate::Free, ..Training::default() }
    }

    /// Read what is on disk, the first time it is asked for.
    pub fn read(&mut self) {
        if !std::mem::replace(&mut self.read, true) {
            self.read_again();
        }
    }

    fn read_again(&mut self) {
        let dirs = self.dirs();
        self.models = models::list(&dirs.models);
        let folders = std::fs::read_dir(&dirs.runs).into_iter().flatten().flatten();
        self.runs = folders.filter_map(|e| kept(&e.path())).collect();
        self.runs.sort_by(|a, b| b.made.cmp(&a.made).then(a.id.cmp(&b.id)));
    }

    /// The rounds of this session, an hour.
    pub fn rounds_an_hour(&self) -> Option<f64> {
        (self.pace.rounds >= 2.0 && self.pace.seconds > 0.0).then(|| self.pace.rounds / self.pace.seconds * 3600.0)
    }

    /// Rounds of the step under way that ended, and of how many.
    pub fn progress(&self) -> Option<(usize, usize)> {
        let run = &self.open.as_ref()?.run;
        let doing = run.doing.as_ref()?;
        let all = run.setup.rounds_a_step();
        let under_way = self.playing.as_ref().filter(|p| p.whose == For::Run).map_or(0, |p| p.done);
        Some(((doing.done.len() * run.setup.rounds_a_try() + under_way).min(all), all))
    }

    /// Rounds of the run being played now, and the seconds since the last one
    /// ended or they began.
    pub fn under_way(&self) -> Option<(usize, u64)> {
        let playing = self.playing.as_ref().filter(|p| p.whose == For::Run)?;
        let now = (playing.total.saturating_sub(playing.done)).min(self.at_once() as usize);
        (now > 0).then(|| (now, playing.since.elapsed().as_secs()))
    }

    /// Rounds at once: what is asked for, or what this machine can spare.
    pub fn at_once(&self) -> u32 {
        let spare = std::thread::available_parallelism().map_or(1, |n| n.get() as u32 / 4);
        if self.parallel == 0 { spare.clamp(1, 2) } else { self.parallel.min(MAX_PARALLEL) }
    }

    fn remember(&mut self, edit: Edit) {
        if self.edits.len() >= 100 {
            self.edits.remove(0);
        }
        self.edits.push(edit);
    }

    pub(crate) fn edit_setup(&mut self, form: Setup, name: String, parallel: u32) {
        if (form != self.form) || name != self.name || parallel != self.parallel {
            let last = Edit::Setup(
                Box::new(std::mem::replace(&mut self.form, form)),
                std::mem::replace(&mut self.name, name),
                std::mem::replace(&mut self.parallel, parallel),
            );
            self.remember(last);
        }
    }

    pub fn undo_name(&self) -> Option<&'static str> {
        Some(match self.edits.last()? {
            Edit::Setup(..) => "Undo the last change to Setup",
            Edit::Kept(_) => "Remove the last bot kept here and keep its files aside",
        })
    }

    pub(crate) fn undo(&mut self) -> Result<(), String> {
        match self.edits.last().ok_or("Nothing to undo in Training")? {
            Edit::Kept(model) => {
                model.unkeep(&self.dirs().models)?;
                self.read_again();
            }
            Edit::Setup(form, name, parallel) => {
                (self.form, self.name, self.parallel) = ((**form).clone(), name.clone(), *parallel);
            }
        }
        self.edits.pop();
        Ok(())
    }

    /// The step that is looked at.
    pub fn shown(&self) -> Option<&clanker::Step> {
        let steps = &self.open.as_ref()?.run.steps;
        self.step.and_then(|n| steps.iter().find(|s| s.n == n)).or(steps.last())
    }

    /// The rounds of step `n` that can be watched: its best try's.
    pub fn rounds(&self, n: u32) -> Vec<(String, PathBuf)> {
        let Some(open) = &self.open else { return Vec::new() };
        let Some(step) = open.run.steps.iter().find(|s| s.n == n) else { return Vec::new() };
        let dir = try_dir(&open.dir, n, &step.best().id);
        let trace = |p: &PathBuf| p.join(sim_bench::spatial::FILE_NAME).is_file();
        ended(&dir).into_iter().filter(trace).map(|p| (round_id(&p), p)).collect()
    }

    fn halt(&mut self) {
        if self.playing.take().is_some()
            && let Some(source) = self.source.as_deref_mut()
        {
            source.stop();
        }
    }

    fn save_run(&self) -> Result<(), String> {
        let Some(open) = &self.open else { return Ok(()) };
        let text = serde_json::to_string(&open.run).map_err(|e| e.to_string())?;
        write(&open.dir.join("run.json"), &text)
    }

    fn active(&self) -> bool {
        self.state.active() || self.versus.as_ref().is_some_and(|v| v.state.active())
    }

    /// Hold whatever plays, and say why.
    fn hold(&mut self, why: &str) {
        self.halt();
        self.free_since = None;
        for state in std::iter::once(&mut self.state).chain(self.versus.as_mut().map(|v| &mut v.state)) {
            if state.active() {
                *state = State::Held(why.to_owned());
            }
        }
    }

    /// Whether rounds may be played now. Holds them, or lets them go on.
    fn may_play(&mut self, now: Instant) -> bool {
        let settle = match &self.gate {
            Gate::Game(which) => {
                let why = format!("{which}. It goes on by itself once the game has closed");
                self.hold(&why);
                return false;
            }
            Gate::Unknown => {
                self.hold("Looking whether a game is running");
                return false;
            }
            Gate::Free => {
                let looked = |s: &State| s.why().is_some_and(|w| w.starts_with("Looking"));
                if looked(&self.state) || self.versus.as_ref().is_some_and(|v| looked(&v.state)) { Duration::ZERO } else { SETTLE }
            }
        };
        let versus_held = self.versus.as_ref().is_some_and(|v| matches!(v.state, State::Held(_)));
        if !matches!(self.state, State::Held(_)) && !versus_held {
            return true;
        }
        let since = *self.free_since.get_or_insert(now);
        if now.duration_since(since) < settle {
            return false;
        }
        for state in std::iter::once(&mut self.state).chain(self.versus.as_mut().map(|v| &mut v.state)) {
            if matches!(state, State::Held(_)) {
                *state = State::Playing;
            }
        }
        true
    }

    /// Start the rounds of `files` that `dir` lacks. `None` when it lacks
    /// none, or has been tried enough.
    fn play(&mut self, whose: For, dir: &Path, setup: &Setup, seeds: &[u64], attempt: u32, files: impl Fn(&[u64], u32) -> Files) -> Result<Option<()>, String> {
        let have = reports(dir);
        let lacks = missing(setup, seeds, &have);
        if lacks.is_empty() || attempt > ATTEMPTS {
            return Ok(None);
        }
        let parallel = self.at_once();
        let (match_, mut batch) = files(&lacks, parallel);
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        batch.out = fresh(dir, "results").file_name().map(PathBuf::from).unwrap_or_else(|| "results".into());
        let json = |v: serde_json::Result<String>| v.map_err(|e| e.to_string());
        write(&dir.join("match.json"), &json(serde_json::to_string_pretty(&match_))?)?;
        write(&dir.join("batch.json"), &json(serde_json::to_string_pretty(&batch))?)?;
        let source = self.source.as_deref_mut().ok_or("nothing plays the rounds")?;
        source.start(dir, parallel)?;
        let total = setup.maps.len() * seeds.len() * setup.side.legs() as usize;
        self.playing = Some(Playing { whose, dir: dir.to_owned(), done: have.len(), total, attempt, since: Instant::now() });
        Ok(Some(()))
    }

    /// The next rounds of the run, or its next step.
    fn next(&mut self, attempt: u32) -> Result<(), String> {
        let Some(open) = &mut self.open else { return Ok(()) };
        if open.run.over() && open.run.doing.is_none() {
            self.state = State::Done;
            return Ok(());
        }
        let doing = open.run.begin().clone();
        let Some(one) = doing.tries.iter().find(|t| !doing.done.iter().any(|d| d.id == t.id)).cloned() else {
            return Err("the step has no try left and is not finished".into());
        };
        let (run, dir) = (open.run.clone(), try_dir(&open.dir, doing.n, &one.id));
        let files = |seeds: &[u64], parallel: u32| run.files(&one, seeds, parallel as usize);
        if self.play(For::Run, &dir, &run.setup, &doing.seeds, attempt, files)?.is_some() {
            return Ok(());
        }
        let have = reports(&dir);
        check(&run.setup, &dir, &have)?;
        let scored = run.score(&one, &have).filter(|s| s.seeds * 2 >= s.planned).ok_or("fewer than half of the rounds of a try ended")?;
        self.took(scored)
    }

    fn took(&mut self, scored: Scored) -> Result<(), String> {
        let Some(open) = &mut self.open else { return Ok(()) };
        if let Some(step) = open.run.take(scored) {
            let (n, best) = (step.n, step.best().id.clone());
            let folder = open.dir.join(format!("step-{n}"));
            for one in std::iter::once(&step.start).chain(&step.tries).filter(|t| t.id != best) {
                clear(&folder.join(&one.id));
            }
            for round in ended(&folder.join(&best)).iter().skip(KEPT) {
                clear(round);
            }
        }
        self.save_run()
    }

    /// The rounds of the two against each other.
    fn next_versus(&mut self) -> Result<(), String> {
        let Some(v) = &self.versus else { return Ok(()) };
        let (a, b, setup, dir) = (v.a.clone(), v.b.clone(), v.setup.clone(), v.dir.clone());
        let (seeds, attempt) = (v.seeds.clone(), v.attempt);
        let files = |seeds: &[u64], parallel: u32| clanker::files(&setup, &a, &b, seeds, parallel as usize);
        if self.play(For::Versus, &dir, &setup, &seeds, attempt, files)?.is_some() {
            return Ok(());
        }
        let have = reports(&dir);
        check(&setup, &dir, &have)?;
        let one = Try { id: "versus".into(), params: a.params.clone() };
        let scored = clanker::score(&setup, &one, &have);
        if let Some(v) = &mut self.versus {
            v.state = if scored.is_some() { State::Done } else { State::Failed("no round of theirs ended".into()) };
            v.scored = scored;
        }
        Ok(())
    }

    /// Look at the rounds under way: whether they all ended.
    fn look(&mut self, now: Instant) -> bool {
        if self.looked.is_some_and(|at| now.duration_since(at) < LOOK) {
            return false;
        }
        let by = self.looked.map_or(0.0, |at| now.duration_since(at).as_secs_f64());
        self.looked = Some(now);
        let (Some(playing), Some(source)) = (&mut self.playing, self.source.as_deref_mut()) else { return true };
        let batch = source.poll();
        let done = ended(&playing.dir).len();
        self.pace.rounds += done.saturating_sub(playing.done) as f64;
        // A Studio that slept is not a slow round.
        self.pace.seconds += by.min(5.0);
        if done != playing.done {
            playing.since = now;
        }
        playing.done = done;
        if playing.whose == For::Versus
            && let Some(v) = &mut self.versus
        {
            (v.done, v.total) = (done.min(playing.total), playing.total);
        }
        batch != Batch::Playing
    }

    /// Once a frame.
    fn tick(&mut self, now: Instant) {
        if !self.active() || !self.may_play(now) {
            return;
        }
        let versus = self.versus.as_ref().is_some_and(|v| v.state.active());
        let mut attempt = 1;
        if self.playing.is_some() {
            if !self.look(now) {
                return;
            }
            if let Some(ended) = self.playing.take() {
                attempt = ended.attempt + 1;
                if ended.whose == For::Versus
                    && let Some(v) = &mut self.versus
                {
                    v.attempt = attempt;
                }
            }
        }
        self.looked = Some(now);
        let went = if versus { self.next_versus() } else { self.next(attempt) };
        if let Err(why) = went {
            self.halt();
            match &mut self.versus {
                Some(v) if versus => v.state = State::Failed(why),
                _ => self.state = State::Failed(why),
            }
        }
    }
}

type Files = (sim_bench::config::MatchConfig, sim_bench::config::BatchConfig);

/// Why the rounds that ended are worth nothing.
fn check(setup: &Setup, dir: &Path, have: &[(String, Report)]) -> Result<(), String> {
    if have.is_empty() {
        let on = setup.maps.join(", ");
        return Err(match last_words(dir) {
            Some(why) => format!("No round on {on} ended: {why}"),
            None => format!("No round on {on} ended, and none said why. Their folder is {}", dir.display()),
        });
    }
    match have.iter().find(|(_, r)| r.nav != "loaded") {
        Some((id, _)) => Err(format!("The bots had no way round the map in round {id}, so it says nothing of how they play")),
        None => Ok(()),
    }
}

/// Why the last round under `dir` that failed did: the cause its log ends on.
fn last_words(dir: &Path) -> Option<String> {
    let read = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let mut rounds: Vec<PathBuf> = read(dir).iter().flat_map(|r| read(&r.join("runs"))).collect();
    rounds.sort();
    let logs = rounds.iter().rev().map(|r| r.join("log.txt")).chain([dir.join(sim::LOG)]);
    logs.into_iter().find_map(|log| cause(&std::fs::read_to_string(log).ok()?))
}

/// The last cause of the error a program ended with: "Error: a", then
/// "Caused by:" and a line for each cause, the deepest last.
fn cause(log: &str) -> Option<String> {
    let (_, error) = log.rsplit_once("Error: ")?;
    let lines = |text: &str| text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let (first, causes) = error.split_once("Caused by:").unwrap_or((error, ""));
    let said = lines(causes).pop().or_else(|| lines(first).into_iter().next())?;
    let number = said.split_once(": ").filter(|(n, _)| n.parse::<u32>().is_ok());
    Some(number.map_or(said.clone(), |(_, rest)| rest.to_owned()))
}

fn read_run(dir: &Path) -> Result<Run, String> {
    let file = dir.join("run.json");
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    Run::read(&text)
}

fn kept(dir: &Path) -> Option<Kept> {
    let run = read_run(dir).ok()?;
    let reward = run.steps.last().map(|s| s.start.reward);
    Some(Kept { id: round_id(dir), name: run.name, made: run.made, steps: run.steps.len(), of: run.setup.steps, reward })
}

impl App {
    /// The multiplayer maps of the open source: their files' names, and what
    /// they are called.
    pub fn training_maps(&self) -> Vec<(String, String)> {
        use editor_core::map_groups::MapGroup;
        let mine = self.halo2_map_entries();
        mine.iter().filter(|e| matches!(e.group, MapGroup::Multiplayer | MapGroup::MapPack)).map(|e| (e.stem.to_owned(), e.label.to_string())).collect()
    }

    /// What `map` is called.
    pub fn training_map_name(&self, map: &str) -> String {
        self.training_maps().into_iter().find(|(stem, _)| stem.eq_ignore_ascii_case(map)).map_or_else(|| map.to_owned(), |(_, name)| name)
    }

    /// Why no run can be started, or none.
    pub fn training_off(&self) -> Option<String> {
        if self.training.active() {
            return Some("It is training already: pause it first".into());
        }
        self.training_problems(&self.training.form).into_iter().next()
    }

    /// What stops `setup` from being played, each in a line: its own numbers,
    /// and a map that is neither on the open disc nor made here.
    pub fn training_problems(&self, setup: &Setup) -> Vec<String> {
        let mut out = setup.problems();
        let lacks = |map: &&String| {
            let stem = map.strip_prefix("halo2/").unwrap_or(map);
            // Another Halo's levels are not on this disc's list.
            !stem.contains('/')
                && !self.maps.is_empty()
                && !self.maps.iter().any(|m| m.eq_ignore_ascii_case(stem))
                && !hostfs::exists(content::store::maps_dir(&self.data_root()).join(stem)).unwrap_or(false)
        };
        out.extend(setup.maps.iter().filter(lacks).map(|map| format!("There is no level called {map}: pick one under Maps")));
        out
    }

    /// Something to play the rounds with. Tests give their own: this never
    /// starts a game where games are not looked for.
    fn training_source(&mut self) -> Result<(), String> {
        if self.training.source.is_none() {
            if cfg!(test) || crate::play::pair::isolated().is_some() {
                return Err("this Studio plays no rounds".into());
            }
            self.training.source = Some(Box::new(sim::SimRounds::open(self)?));
        }
        Ok(())
    }

    /// Start a run of what the form asks for.
    pub fn training_start(&mut self) -> Result<(), String> {
        if let Some(why) = self.training_off() {
            return Err(why);
        }
        self.training_source()?;
        let setup = self.training.form.clone();
        let name = match self.training.name.trim() {
            "" => format!("{} on {}", setup.learner.name, setup.maps.first().map(|m| self.training_map_name(m)).unwrap_or_default()),
            name => name.to_owned(),
        };
        let runs = self.training.dirs().runs;
        let dir = fresh(&runs, &format!("{}-{}", unix(), slug(&name)));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let run = Run::new(&name, setup.clone(), &built_in(&setup.learner.skill), unix());
        let t = &mut self.training;
        t.open = Some(Open { id: round_id(&dir), dir, run });
        t.state = State::Playing;
        t.step = None;
        t.save_run()?;
        t.read_again();
        Ok(())
    }

    /// Stop the rounds. The run stays open and goes on from here.
    pub fn training_pause(&mut self) -> Result<(), String> {
        if !self.training.state.active() {
            return Err("nothing is training".into());
        }
        self.training.halt();
        self.training.state = State::Paused;
        self.training.save_run()
    }

    /// End the run at its last finished step: what the next one had played is
    /// put away. It can still be gone on with.
    pub fn training_stop(&mut self) -> Result<(), String> {
        let t = &mut self.training;
        if !t.state.active() && t.state != State::Paused {
            return Err("nothing is training".into());
        }
        t.halt();
        t.state = State::Stopped;
        if let Some(open) = &mut t.open
            && let Some(doing) = open.run.doing.take()
        {
            clear(&open.dir.join(format!("step-{}", doing.n)));
        }
        t.save_run()?;
        t.read_again();
        Ok(())
    }

    pub fn training_resume(&mut self) -> Result<(), String> {
        if self.training.active() {
            return Err("it is training already".into());
        }
        let open = self.training.open.as_mut().ok_or("no run is open")?;
        if open.run.over() && open.run.doing.is_none() {
            return Err(format!("it played its {} steps: start another from it", open.run.steps.len()));
        }
        self.training_source()?;
        self.training.state = State::Playing;
        Ok(())
    }

    /// Open run `id` as it was left; `last` is the newest.
    pub fn training_open(&mut self, id: &str) -> Result<(), String> {
        if self.training.active() {
            return Err("pause what is training first".into());
        }
        self.training.read_again();
        let known = match id {
            "last" => self.training.runs.first(),
            id => self.training.runs.iter().find(|r| r.id == id),
        };
        let id = known.map(|r| r.id.clone()).ok_or_else(|| format!("no run {id:?}"))?;
        let dir = self.training.dirs().runs.join(&id);
        let run = read_run(&dir)?;
        let t = &mut self.training;
        t.state = match &run.doing {
            Some(_) => State::Paused,
            None if run.over() => State::Done,
            None => State::Stopped,
        };
        // Opening an old run leaves the next run’s draft alone.
        t.open = Some(Open { id, dir, run });
        t.step = None;
        Ok(())
    }

    /// Keep the clanker step `n` left, or the one the run stands at.
    pub fn training_save(&mut self, n: Option<u32>, name: &str) -> Result<String, String> {
        let open = self.training.open.as_ref().ok_or("no run is open")?;
        let step = match n {
            Some(n) => Some(open.run.steps.iter().find(|s| s.n == n).ok_or_else(|| format!("no step {n} is finished"))?),
            None => open.run.steps.last(),
        };
        let step = step.ok_or("no step is finished yet")?;
        let mut model = Model::of(open, step, name, unix())?;
        let id = model.save(&self.training.dirs().models)?;
        model.id = id.clone();
        self.training.remember(Edit::Kept(Box::new(model)));
        self.training.read_again();
        Ok(id)
    }

    /// Resolve a step only for the test. Its starting score describes
    /// another player, before applying this step's update.
    fn test_player(&mut self, id: &str) -> Result<Player, String> {
        let Some(n) = id.strip_prefix("step:") else { return self.training_player(id) };
        let open = self.training.open.as_ref().ok_or("Open a training run first")?;
        let n = n.parse::<u32>().map_err(|_| "Choose a finished step")?;
        let step = open.run.steps.iter().find(|step| step.n == n).ok_or("Choose a finished step")?;
        Ok(Player {
            name: format!("Step {n}"),
            model: None,
            skill: open.run.setup.learner.skill.clone(),
            params: step.params.clone(),
        })
    }

    /// Snapshot the entire match before queuing any rounds. Repeating
    /// this comparison uses the same seed pool, including after a hold.
    pub fn training_versus(&mut self, players: [String; 2], rounds: u32) -> Result<(), String> {
        if self.training.active() {
            return Err("Pause training or stop the other test first".into());
        }
        if players[0] == players[1] {
            return Err("Choose two different bots".into());
        }
        let a = self.test_player(&players[0])?;
        let b = self.test_player(&players[1])?;
        let (run, original) = if players.iter().any(|id| id.starts_with("step:")) {
            let open = self.training.open.as_ref().ok_or("Open a training run first")?;
            (Some(open.id.clone()), &open.run.setup)
        } else {
            (None, &self.training.form)
        };
        let setup = Setup { side: Side::Both, itself: false, learner: a.clone(), rival: b.clone(), rounds, ..original.clone() };
        if let Some(why) = self.training_problems(&setup).into_iter().next() {
            return Err(why);
        }
        self.training_source()?;
        let dir = fresh(&self.training.dirs().runs.join("versus"), &unix().to_string());
        let seeds = sim_bench::sweep::seed_pool(setup.seed, rounds as usize);
        let total = setup.rounds_a_try();
        self.training.versus = Some(Versus { a, b, players, run, state: State::Playing, scored: None, done: 0, total, setup, seeds, dir, attempt: 1 });
        Ok(())
    }

    pub fn training_stop_versus(&mut self) -> Result<(), String> {
        let Some(v) = self.training.versus.as_mut().filter(|v| v.state.active()) else {
            return Err("no two are playing each other".into());
        };
        v.state = State::Stopped;
        self.training.halt();
        Ok(())
    }

    /// The player a word names: a skill, or a saved clanker's folder.
    pub fn training_player(&mut self, who: &str) -> Result<Player, String> {
        self.training.read();
        if let Ok(skill) = Skill::parse(who) {
            return Ok(Player::of(skill));
        }
        self.training.model(who).map(Model::player).ok_or_else(|| format!("{who:?} is no skill and no saved clanker"))
    }

    pub(crate) fn training_act(&mut self, action: TrainingAction) -> Result<(), String> {
        use TrainingAction as A;
        match action {
            A::Form(form) => self.training.edit_setup(*form, self.training.name.clone(), self.training.parallel),
            A::Name(name) => self.training.edit_setup(self.training.form.clone(), name, self.training.parallel),
            A::Parallel(n) => self.training.edit_setup(self.training.form.clone(), self.training.name.clone(), n.min(MAX_PARALLEL)),
            A::Undo => return self.training.undo(),
            A::Start => return self.training_start(),
            A::Pause => return self.training_pause(),
            A::Stop => return self.training_stop(),
            A::Resume => return self.training_resume(),
            A::Open(id) => return self.training_open(&id),
            A::Step(step) => self.training.step = step,
            A::Save { step, name } => {
                self.training_save(step, &name)?;
                self.info(format!("Kept {}", name.trim()));
            }
            A::Test { players } => return self.training_versus(players, VERSUS_ROUNDS),
            A::StopVersus => return self.training_stop_versus(),
            A::Watch { step, round } => return self.training_watch(step, &round),
            A::Watched(op) => return self.training.watched(op),
            A::Play { model, count, team } => return self.training_play(&model, count, team),
        }
        Ok(())
    }

    /// Once a frame, with the window hidden too.
    pub fn training_tick(&mut self) {
        let now = Instant::now();
        self.training.tick(now);
        self.training.watch_tick(now);
    }
}

/// `action` as the app's.
pub fn act(action: TrainingAction) -> Action {
    Action::Training(Box::new(action))
}
