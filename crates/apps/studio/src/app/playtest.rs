//! Playtest's runner (docs/apps/studio/playtest.md, "What a run is"): the
//! steps of `playtest.run` behind a [`Source`], the gather of a batch's
//! traces into a run, its partial results, its cache and its stale mark.
//!
//! Pure over the [`Source`]: it builds the open project, makes the bots'
//! mesh, starts a batch of `h2 sim` children and hands back each child's
//! [`Trace`] as it ends. The real source (the build, the nav mesh and the
//! `h2 sim batch` process) is wired where the workspace's build is; the
//! tests drive a fake. The measures are `sim_bench::spatial::measure`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use serde_json::{Value, json};
use sim_bench::bounce::{self, BounceReport, Stats};
use sim_bench::config::{
    Arm, BatchConfig, BotSpec, BotThreads, GameType, MatchConfig, RulesConfig,
};
use sim_bench::spatial::compare::{self, Comparison};
use sim_bench::spatial::{self, Measures, TICK_RATE, Trace};

pub use outcome::Outcome;

/// Seats in a match when the call names no number.
pub const DEFAULT_BOTS: u32 = 4;
/// Most seeds a call may ask for.
pub const MAX_SEEDS: u32 = 256;
/// Most game minutes a call may ask for.
pub const MAX_MINUTES: u32 = 120;
/// The least and most seats.
pub const BOTS: std::ops::RangeInclusive<u32> = 2..=16;
/// The bounce practice, played as a game type of its own: the Superbounce
/// script (`[rules] script = "superbounce"`), every bot practising the
/// map's spots. Never in a preset's default choice; a call names it, and
/// it is played alone (its matches have a `bounce` block, a built-in game
/// type's do not).
pub const SUPERBOUNCE: &str = "superbounce";
/// A run whose matches play a rules script ([`Script`]), as a game type of
/// its own. Like the bounce practice it is played alone, and what it needs
/// of the level only the script knows.
pub const SCRIPT: &str = "script";
/// The bots' skill in a superbounce match: they practise, so the best.
const PRACTICE_SKILL: &str = "legendary";
/// Game minutes of a superbounce match, or of a script's, whose call names
/// none and whose preset plays to the game's end.
const BOUNCE_MINUTES: u32 = 10;
/// Fewer seeds than this give a spread not worth trusting; the result is
/// marked coarse.
pub const COARSE_BELOW: u32 = 8;

/// What a run plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// 4 seeds of the map's first ready game type, 2 game minutes.
    Probe,
    /// 8 seeds per ready game type, 5 game minutes.
    Standard,
    /// 32 seeds per ready game type, sides swapped, to the score limit.
    Soak,
}

impl Preset {
    pub fn parse(s: &str) -> Result<Preset, String> {
        match s {
            "probe" => Ok(Preset::Probe),
            "standard" => Ok(Preset::Standard),
            "soak" => Ok(Preset::Soak),
            _ => Err(format!("unknown preset {s:?} (probe, standard, soak)")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Preset::Probe => "probe",
            Preset::Standard => "standard",
            Preset::Soak => "soak",
        }
    }

    pub fn seeds(self) -> u32 {
        match self {
            Preset::Probe => 4,
            Preset::Standard => 8,
            Preset::Soak => 32,
        }
    }

    /// Game minutes; `None` plays to the game's own end.
    pub fn minutes(self) -> Option<u32> {
        match self {
            Preset::Probe => Some(2),
            Preset::Standard => Some(5),
            Preset::Soak => None,
        }
    }

    /// Every seed is played a second time with the bots' sides swapped.
    pub fn swapped(self) -> bool {
        self == Preset::Soak
    }

    /// Every ready game type is played, not the first.
    pub fn every_game_type(self) -> bool {
        self != Preset::Probe
    }
}

/// The rules script a run's matches play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    /// What it is called: a built-in's key or name, or a file's.
    pub name: String,
    /// The text of one that is no built-in: it is written beside the match
    /// file, as it is now.
    pub text: Option<String>,
}

impl Script {
    /// The file a script of our own is written to, beside the match file.
    const FILE: &'static str = "script.rules";

    /// What the match file calls it.
    fn file(&self) -> String {
        if self.text.is_some() { Self::FILE.to_owned() } else { self.name.clone() }
    }

    /// Two scripts with one key are the same script.
    fn key(&self) -> String {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        self.text.hash(&mut h);
        format!("{} {:016x}", self.name, h.finish())
    }
}

/// What a `playtest.run` asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    pub preset: Preset,
    /// The script the matches play in place of a game type.
    pub script: Option<Script>,
    /// Game types by name; none: the preset's choice among the ready ones.
    pub game_types: Vec<String>,
    /// Seeds 1 to this; none: the preset's count.
    pub seeds: Option<u32>,
    pub minutes: Option<u32>,
    pub bots: Option<u32>,
    /// Which matches leave a film to be watched from.
    pub films: Films,
    /// The run the result is compared with: a run's id or `baseline`.
    /// Not part of what a run plays, so not of its cache key.
    pub compare_to: Option<String>,
}

impl Default for Spec {
    fn default() -> Self {
        Spec {
            preset: Preset::Probe,
            script: None,
            game_types: Vec::new(),
            seeds: None,
            minutes: None,
            bots: None,
            films: Films::First,
            compare_to: None,
        }
    }
}

/// Which matches of a run leave a film: everything in the level at every
/// tick, for the World to draw. What one takes on the disc and of a match's
/// speed has not been measured.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Films {
    None,
    /// The first of each game type, each way round.
    #[default]
    First,
    All,
}

impl Films {
    pub const ALL: [Films; 3] = [Films::First, Films::All, Films::None];

    pub const fn name(self) -> &'static str {
        match self {
            Films::None => "none",
            Films::First => "first",
            Films::All => "all",
        }
    }

    pub const fn words(self) -> &'static str {
        match self {
            Films::None => "None",
            Films::First => "The first of each type",
            Films::All => "Every match",
        }
    }

    pub fn from_name(name: &str) -> Option<Films> {
        Films::ALL.into_iter().find(|f| f.name() == name)
    }

    /// Practice is not gone over in the World.
    fn takes(self, job: &JobId) -> bool {
        job.game_type != SUPERBOUNCE
            && match self {
                Films::None => false,
                Films::First => job.seed == 1,
                Films::All => true,
            }
    }
}

impl Spec {
    /// The call's numbers in range.
    pub fn check(&self) -> Result<(), String> {
        if let Some(n) = self.seeds
            && !(1..=MAX_SEEDS).contains(&n)
        {
            return Err(format!("seeds {n}: from 1 to {MAX_SEEDS}"));
        }
        if let Some(n) = self.minutes
            && !(1..=MAX_MINUTES).contains(&n)
        {
            return Err(format!("minutes {n}: from 1 to {MAX_MINUTES}"));
        }
        if let Some(n) = self.bots
            && !BOTS.contains(&n)
        {
            return Err(format!("bots {n}: from {} to {}", BOTS.start(), BOTS.end()));
        }
        Ok(())
    }

    pub fn seed_count(&self) -> u32 {
        self.seeds.unwrap_or_else(|| self.preset.seeds())
    }

    pub fn game_minutes(&self) -> Option<u32> {
        self.minutes.or_else(|| self.preset.minutes())
    }

    pub fn seats(&self) -> u32 {
        self.bots.unwrap_or(DEFAULT_BOTS)
    }
}

/// One match of a batch.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct JobId {
    /// The sim's name for it (`slayer`, `ctf`).
    pub game_type: String,
    pub seed: u64,
    /// The second leg of a swapped pair.
    pub swapped: bool,
}

impl JobId {
    /// The match's name within its run: `slayer-s3`, `slayer-s3-swapped`.
    pub fn id(&self) -> String {
        format!("{}-s{}{}", self.game_type, self.seed, if self.swapped { "-swapped" } else { "" })
    }
}

/// The build of the open project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Built {
    /// Names the map: the same key is the same map.
    pub key: String,
    /// The map's name in the match file.
    pub map: String,
}

/// What else a result depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Versions {
    pub bots: String,
    pub image: String,
}

/// The files of a batch and its matches, written for the source to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    pub dir: PathBuf,
    pub batch_file: PathBuf,
    pub match_file: PathBuf,
    pub jobs: Vec<JobId>,
    /// Those of them that leave a film.
    pub films: Vec<JobId>,
    pub parallel: usize,
}

/// Where a match that gave no result died (docs/apps/studio/playtest.md,
/// "Where a run died").
#[derive(Clone, Debug, PartialEq)]
pub struct Died {
    /// The sim's run directory name of the match.
    pub run: String,
    /// The trial: the game type, seed and leg, as `slayer s3` or
    /// `slayer s3 swapped`.
    pub trial: String,
    /// The last tick of the match's trace, when one was written.
    pub tick: Option<u32>,
    /// How far it got: `not started`, `playing`, `writing`, `report` or
    /// `bounce block`.
    pub phase: String,
    /// How it ended: the child's exit status, or what the files said.
    pub outcome: String,
    /// Wall seconds from the batch's start.
    pub wall_s: f32,
}

impl Died {
    /// The `phase` of a match whose source said only why: where it got is
    /// unknown.
    pub const ENDED: &'static str = "ended";

    /// `trial` as the match is named in a report.
    pub fn trial_name(job: &JobId) -> String {
        let leg = if job.swapped { " swapped" } else { "" };
        format!("{} s{}{leg}", job.game_type, job.seed)
    }

    /// A match whose source said only why.
    pub fn said(job: &JobId, wall_s: f32, why: &str) -> Died {
        Died {
            run: String::new(),
            trial: Died::trial_name(job),
            tick: None,
            phase: Died::ENDED.into(),
            outcome: why.to_owned(),
            wall_s,
        }
    }
}

/// A match that ended.
#[derive(Clone, Debug)]
pub struct Finished {
    pub job: JobId,
    /// Wall seconds the match took.
    pub wall_s: f32,
    pub trace: Result<Trace, String>,
    /// A superbounce match's `bounce` block of its report.
    pub bounce: Option<BounceReport>,
    /// Its scores, players and digest, when its report has them.
    pub outcome: Option<Outcome>,
    /// Where it died, when it gave no result and the source can say.
    pub died: Option<Died>,
}

/// What a run needs of the world: the build, the mesh and the sim.
pub trait Source: Send {
    /// Reads what the open project gives the next run (its map, its
    /// build), before [`Source::build`]. A source with nothing to read
    /// keeps this.
    fn prepare(&mut self, _app: &mut crate::App) -> Result<(), String> {
        Ok(())
    }
    /// Where runs write their files (`<cache>/playtest`).
    fn dir(&self) -> PathBuf;
    fn versions(&self) -> Versions;
    /// Matches at once.
    fn parallel(&self) -> usize;
    /// Builds the open project.
    fn build(&mut self) -> Result<Built, String>;
    /// Makes the bots' mesh for the build when none is current.
    fn nav(&mut self, build: &str) -> Result<(), String>;
    /// Starts the batch; its matches end through [`Source::poll`].
    fn start(&mut self, batch: &Batch) -> Result<(), String>;
    /// The matches that ended since the last call.
    fn poll(&mut self) -> Vec<Finished>;
    /// Stops the batch.
    fn cancel(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    Done,
    /// Every match failed.
    Failed,
    Cancelled,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Running => "running",
            State::Done => "done",
            State::Failed => "failed",
            State::Cancelled => "cancelled",
        }
    }
}

/// What a run does before its matches begin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The bots' mesh is loaded, or made.
    Mesh,
    /// The static checks say which game types are ready.
    Checks,
}

impl Step {
    pub const fn words(self) -> &'static str {
        match self {
            Step::Mesh => "Loading where the bots can walk",
            Step::Checks => "Checking which game types the level is ready for",
        }
    }
}

/// One run: what it played and what came back.
#[derive(Clone, Debug)]
pub struct Run {
    pub id: String,
    pub build: String,
    pub map: String,
    /// What the result depends on, whole: two runs with one key give one
    /// result.
    pub key: String,
    pub preset: Preset,
    pub dir: PathBuf,
    pub game_types: Vec<String>,
    pub seeds: Vec<u64>,
    pub swapped: bool,
    pub minutes: Option<u32>,
    pub bots: u32,
    pub parallel: usize,
    pub jobs: Vec<JobId>,
    /// Those of them that leave a film.
    pub films: Vec<JobId>,
    pub state: State,
    /// A newer build exists than the one this run played.
    pub stale: bool,
    /// What it is compared with by default: a run's id or `baseline`.
    pub compare_to: Option<String>,
    /// The rules script it plays, by name.
    pub script: Option<String>,
    /// The static checks' problems when it started, as `kind: text`.
    pub statics: Vec<String>,
    /// What is done before its matches begin; none once they have.
    pub preparing: Option<Step>,
    /// Why its matches never began.
    pub why: Option<String>,
    /// The finished run with the same key whose result this is.
    pub answered_by: Option<String>,
    traces: Arc<Vec<(JobId, Trace)>>,
    bounce: Arc<Vec<(JobId, BounceReport)>>,
    outcomes: Arc<Vec<(JobId, Outcome)>>,
    practice: Arc<OnceLock<PracticeBatch>>,
    failed: Vec<(JobId, String)>,
    died: Vec<(JobId, Died)>,
    started_s: f64,
    last_s: f64,
}

impl Run {
    /// A run of `spec` with no match chosen yet.
    fn of(id: String, spec: &Spec, built: Built, dir: PathBuf, now_s: f64) -> Run {
        Run {
            id,
            build: built.key,
            map: built.map,
            key: String::new(),
            preset: spec.preset,
            dir,
            game_types: Vec::new(),
            seeds: (1..=u64::from(spec.seed_count())).collect(),
            swapped: false,
            minutes: spec.game_minutes(),
            bots: spec.seats(),
            parallel: 0,
            jobs: Vec::new(),
            films: Vec::new(),
            state: State::Running,
            stale: false,
            compare_to: spec.compare_to.clone(),
            script: spec.script.as_ref().map(|s| s.name.clone()),
            statics: Vec::new(),
            preparing: None,
            why: None,
            answered_by: None,
            traces: Arc::default(),
            bounce: Arc::default(),
            outcomes: Arc::default(),
            practice: Arc::default(),
            failed: Vec::new(),
            died: Vec::new(),
            started_s: now_s,
            last_s: now_s,
        }
    }

    /// Matches that ended, well or not.
    pub fn done(&self) -> usize {
        self.traces.len() + self.failed.len()
    }

    pub fn total(&self) -> usize {
        self.jobs.len()
    }

    pub fn failed(&self) -> &[(JobId, String)] {
        &self.failed
    }

    /// Where each failed match died.
    pub fn died(&self) -> &[(JobId, Died)] {
        &self.died
    }

    /// Practice needs seeds with finished attempts to assess repeatability.
    pub fn coarse(&self) -> bool {
        let seeds = self
            .practice()
            .map_or(self.seeds.len(), |p| p.totals.seeds_tried);
        seeds < COARSE_BELOW as usize
    }

    /// Game seconds played by the matches that ended.
    pub fn game_seconds(&self) -> f32 {
        self.traces.iter().map(|(_, t)| t.header.seconds()).sum()
    }

    /// Game seconds per wall second since the run started.
    pub fn speedup(&self) -> Option<f64> {
        let wall = self.last_s - self.started_s;
        (wall > 0.0 && !self.traces.is_empty()).then(|| f64::from(self.game_seconds()) / wall)
    }

    /// The matches that left a trace, in the run's order, each with what it
    /// came to.
    pub fn matches(&self) -> impl Iterator<Item = (&JobId, &Trace, Option<&Outcome>)> {
        self.jobs.iter().filter_map(|job| {
            let (_, trace) = self.traces.iter().find(|(j, _)| j == job)?;
            Some((job, trace, self.outcomes.iter().find(|(j, _)| j == job).map(|(_, o)| o)))
        })
    }

    /// The match called `id` ([`JobId::id`]), or the first that ended.
    pub fn match_of(&self, id: Option<&str>) -> Result<(&JobId, &Trace, Option<&Outcome>), String> {
        match id {
            None => self.matches().next().ok_or_else(|| "no match has ended yet".to_owned()),
            Some(id) => self.matches().find(|(j, ..)| j.id() == id).ok_or_else(|| {
                match self.jobs.iter().find(|j| j.id() == id) {
                    None => format!("run {} has no match {id:?}", self.id),
                    Some(j) if self.failed.iter().any(|(f, _)| f == j) => format!("{id} failed and left nothing"),
                    Some(_) => format!("{id} has not ended yet"),
                }
            }),
        }
    }

    /// Where the sim leaves `job`'s files.
    fn files(&self, job: &JobId) -> PathBuf {
        super::playtest_sim::run_dir(&self.dir, &self.map, job)
    }

    /// The film of `job`, there or not.
    pub fn film(&self, job: &JobId) -> PathBuf {
        self.files(job).join(super::playtest_sim::FILM)
    }

    /// What `job` answers on while it is played, when its `h2` opened that.
    pub fn socket(&self, job: &JobId) -> Option<PathBuf> {
        let named = std::fs::read_to_string(self.files(job).join(super::playtest_sim::SOCKET)).ok()?;
        (!named.is_empty()).then(|| PathBuf::from(named))
    }

    /// The matches that are played now and can be watched: their films are
    /// being written.
    pub fn going(&self) -> impl Iterator<Item = &JobId> {
        let over = |j: &JobId| self.traces.iter().any(|(t, _)| t == j) || self.failed.iter().any(|(f, _)| f == j);
        let runs = self.state == State::Running;
        self.films.iter().filter(move |j| runs && !over(*j) && self.film(j).is_file())
    }

    /// The match called `id` that is played now, or the first of them.
    pub fn played_now(&self, id: Option<&str>) -> Option<&JobId> {
        self.going().find(|j| id.is_none_or(|id| j.id() == id))
    }

    /// The game types with a trace, in the run's order.
    pub fn played(&self) -> Vec<&str> {
        self.game_types
            .iter()
            .map(String::as_str)
            .filter(|g| self.traces.iter().any(|(j, _)| j.game_type == *g))
            .collect()
    }

    /// The `bounce` blocks of the superbounce matches that ended.
    pub fn bounce(&self) -> impl Iterator<Item = &(JobId, BounceReport)> {
        self.bounce.iter()
    }

    /// One pool shared by the panel and the API until another report arrives.
    pub fn practice(&self) -> Option<&PracticeBatch> {
        self.game_types
            .first()
            .is_some_and(|g| g == SUPERBOUNCE)
            .then(|| {
                self.practice
                    .get_or_init(|| PracticeBatch::pool(self.bounce()))
            })
    }

    /// The measures of one game type's traces so far.
    pub fn measures(&self, game_type: &str) -> Option<Measures> {
        let traces = self.traces_of(game_type);
        (!traces.is_empty()).then(|| spatial::measure(&traces))
    }

    /// One game type's traces so far, every leg of every seed.
    pub fn traces_of(&self, game_type: &str) -> Vec<Trace> {
        self.traces
            .iter()
            .filter(|(j, _)| j.game_type == game_type)
            .map(|(_, t)| t.clone())
            .collect()
    }
}

/// A seed counts once, even when several bots or nearby stands contributed.
#[derive(Debug)]
pub struct PracticeStats {
    pub stats: Stats,
    pub seeds_tried: usize,
    pub seeds_bounced: usize,
}

impl PracticeStats {
    fn pool<'a>(lines: impl IntoIterator<Item = (u64, &'a Stats)>) -> Self {
        let mut seeds = BTreeMap::<u64, bool>::new();
        let stats = bounce::pool(lines.into_iter().map(|(seed, s)| {
            if s.attempts > 0 {
                *seeds.entry(seed).or_default() |= s.bounced_tries > 0;
            }
            s
        }));
        Self {
            stats,
            seeds_tried: seeds.len(),
            seeds_bounced: seeds.values().filter(|&&b| b).count(),
        }
    }

    pub fn bounce_rate(&self) -> Option<f64> {
        (self.stats.attempts > 0).then_some(self.stats.bounce_rate)
    }

    pub fn link_rate(&self) -> Option<f64> {
        let h = &self.stats.habits;
        (h.chain_links_tried > 0).then(|| h.chain_links_made as f64 / h.chain_links_tried as f64)
    }
}

#[derive(Debug)]
pub struct PracticeBatch {
    pub matches: usize,
    pub totals: PracticeStats,
    pub sites: Vec<([f32; 3], PracticeStats)>,
}

impl PracticeBatch {
    fn pool<'a>(reports: impl Iterator<Item = &'a (JobId, BounceReport)>) -> Self {
        // Parallel children finish in any order. Pick the same representative
        // stand every time and use the tally's horizontal and height tolerances.
        let mut reports: Vec<_> = reports.collect();
        reports.sort_by_key(|(job, _)| job.seed);
        let totals = PracticeStats::pool(reports.iter().map(|(job, b)| (job.seed, &b.totals)));
        let mut groups: Vec<([f32; 3], Vec<(u64, &Stats)>)> = Vec::new();
        for (job, report) in &reports {
            for s in &report.sites {
                let [x, y, z] = s.site;
                let line = (job.seed, &s.stats);
                if let Some((_, lines)) = groups.iter_mut().find(|(p, _)| {
                    (x - p[0]).hypot(y - p[1]) < bounce::SAME_XY
                        && (z - p[2]).abs() < bounce::SAME_Z
                }) {
                    lines.push(line);
                } else {
                    groups.push((s.site, vec![line]));
                }
            }
        }
        let sites = groups
            .into_iter()
            .map(|(at, lines)| (at, PracticeStats::pool(lines)))
            .collect();
        Self {
            matches: reports.len(),
            totals,
            sites,
        }
    }

    pub fn sites_tried(&self) -> usize {
        self.sites
            .iter()
            .filter(|(_, s)| s.stats.attempts > 0)
            .count()
    }

    pub fn sites_proven(&self) -> usize {
        self.sites
            .iter()
            .filter(|(_, s)| s.stats.bounced_tries > 0)
            .count()
    }
}

/// What `playtest.run` answers at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    pub run: String,
    pub build: String,
    pub matches: usize,
    pub parallel: usize,
    /// An earlier run with the same key answered; nothing was started.
    pub cached: bool,
}

/// What a run plays, settled before anything is started.
struct Plan {
    built: Built,
    key: String,
    game_types: Vec<String>,
    swapped: bool,
}

/// Makes the bots' mesh, writes the match and batch files and starts the
/// batch.
fn launch(source: &mut dyn Source, id: String, spec: &Spec, plan: Plan, now_s: f64) -> Result<Run, String> {
    source
        .nav(&plan.built.key)
        .map_err(|e| format!("the bots' mesh: {e}"))?;
    let dir = source.dir().join(&id);
    let mut run = Run::of(id, spec, plan.built, dir, now_s);
    let legs: &[bool] = if plan.swapped { &[false, true] } else { &[false] };
    for g in &plan.game_types {
        for &seed in &run.seeds {
            run.jobs.extend(legs.iter().map(|&swapped| JobId { game_type: g.clone(), seed, swapped }));
        }
    }
    run.parallel = source.parallel().clamp(1, run.jobs.len());
    let batch = write_files(
        &run.dir,
        &run.map,
        spec,
        &plan.game_types,
        &run.seeds,
        run.parallel,
        run.jobs.clone(),
    )?;
    source.start(&batch).map_err(|e| format!("the sim: {e}"))?;
    run.key = plan.key;
    run.game_types = plan.game_types;
    run.swapped = plan.swapped;
    run.films = batch.films;
    Ok(run)
}

/// The runs of a session.
#[derive(Default)]
pub struct Runner {
    runs: Vec<Run>,
    /// Key to the index of a finished run with no failed match.
    cache: BTreeMap<String, usize>,
}

impl Runner {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every run of the session, oldest first.
    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    /// The run named `id`, or the newest.
    pub fn run(&self, id: Option<&str>) -> Result<Option<&Run>, String> {
        match id {
            None => Ok(self.runs.last()),
            Some(id) => self
                .runs
                .iter()
                .find(|r| r.id == id)
                .map(Some)
                .ok_or_else(|| format!("no run {id}")),
        }
    }

    fn active(&self) -> Option<usize> {
        self.runs.iter().position(|r| r.state == State::Running)
    }

    /// Every run of another build than `build` is stale.
    pub fn mark_stale(&mut self, build: &str) {
        for r in &mut self.runs {
            r.stale = r.build != build;
        }
    }

    /// Plays `spec` over the `ready` game types (by name, as the static
    /// checks give them): builds, makes the mesh, writes the match and
    /// batch files and starts the batch. An earlier run with the same
    /// build, match, seeds and versions answers instead; a run still
    /// going is cancelled by a new one.
    pub fn start(
        &mut self,
        source: &mut dyn Source,
        spec: &Spec,
        ready: &[String],
        now_s: f64,
    ) -> Result<Started, String> {
        self.may_start(spec)?;
        let plan = self.plan(source, spec, ready)?;
        if let Some(&i) = self.cache.get(&plan.key) {
            let r = &self.runs[i];
            return Ok(Started {
                run: r.id.clone(),
                build: r.build.clone(),
                matches: r.total(),
                parallel: r.parallel,
                cached: true,
            });
        }
        if self.active().is_some() {
            self.cancel(source, None)?;
        }
        let run = launch(source, self.next_id(), spec, plan, now_s)?;
        let started = Started {
            run: run.id.clone(),
            build: run.build.clone(),
            matches: run.total(),
            parallel: run.parallel,
            cached: false,
        };
        self.runs.push(run);
        Ok(started)
    }

    /// Enters a run of `spec` whose matches have not begun, so that
    /// `playtest.run` answers while the level is still read and checked.
    /// [`Runner::begin`] starts them, [`Runner::fail`] says why they never
    /// were. A run still going is cancelled.
    pub fn enter(&mut self, source: &mut dyn Source, spec: &Spec, now_s: f64) -> Result<String, String> {
        self.may_start(spec)?;
        let built = source.build().map_err(|e| format!("build: {e}"))?;
        self.mark_stale(&built.key);
        if self.active().is_some() {
            self.cancel(source, None)?;
        }
        let id = self.next_id();
        let mut run = Run::of(id.clone(), spec, built, source.dir().join(&id), now_s);
        run.preparing = Some(Step::Mesh);
        self.runs.push(run);
        Ok(id)
    }

    /// The step the entered run `id` is at, with its matches not begun.
    pub fn at_step(&mut self, id: &str, step: Step) {
        if let Some(i) = self.entered(id) {
            self.runs[i].preparing = Some(step);
        }
    }

    /// Run `id` was entered, and nothing has begun, stopped or failed it.
    pub fn is_entered(&self, id: &str) -> bool {
        self.entered(id).is_some()
    }

    fn entered(&self, id: &str) -> Option<usize> {
        self.runs.iter().position(|r| r.id == id && r.state == State::Running && r.preparing.is_some())
    }

    /// Starts the matches of the entered run `id` over the `ready` game
    /// types. A finished run with the same key gives it its result, and
    /// nothing is played. `statics` are the static checks' problems.
    pub fn begin(
        &mut self,
        source: &mut dyn Source,
        id: &str,
        spec: &Spec,
        ready: &[String],
        statics: Vec<String>,
        now_s: f64,
    ) -> Result<(), String> {
        let i = self.entered(id).ok_or_else(|| format!("run {id} is over"))?;
        let plan = self.plan(source, spec, ready)?;
        let mut run = match self.cache.get(&plan.key) {
            Some(&hit) => {
                let mut run = self.runs[hit].clone();
                run.answered_by = Some(std::mem::replace(&mut run.id, id.to_owned()));
                run.preset = spec.preset;
                run.compare_to.clone_from(&spec.compare_to);
                run
            }
            None => launch(source, id.to_owned(), spec, plan, now_s)?,
        };
        run.statics = statics;
        self.runs[i] = run;
        Ok(())
    }

    /// Ends the entered run `id` with why its matches never began.
    pub fn fail(&mut self, id: &str, why: &str) {
        let Some(i) = self.entered(id) else {
            return;
        };
        let run = &mut self.runs[i];
        run.preparing = None;
        run.state = State::Failed;
        run.why = Some(why.to_owned());
    }

    fn next_id(&self) -> String {
        format!("r{}", self.runs.len() + 1)
    }

    /// What can be told of `spec` with nothing read: its numbers, and that
    /// the run it is compared with exists.
    fn may_start(&self, spec: &Spec) -> Result<(), String> {
        spec.check()?;
        if let Some(r) = spec.compare_to.as_deref().filter(|r| *r != "baseline") {
            self.reference(r)?;
        }
        Ok(())
    }

    /// Builds the level and settles what is played on it.
    fn plan(&mut self, source: &mut dyn Source, spec: &Spec, ready: &[String]) -> Result<Plan, String> {
        let game_types = choose(spec, ready)?;
        let built = source.build().map_err(|e| format!("build: {e}"))?;
        self.mark_stale(&built.key);
        let versions = source.versions();
        let swapped = swaps(spec, &game_types);
        let key = format!(
            "build {}; map {}; image {}; bots {}; {}; script {}; seeds {}; swapped {}; minutes {:?}; seats {}; films {}",
            built.key,
            built.map,
            versions.image,
            versions.bots,
            game_types.join(","),
            spec.script.as_ref().map_or_else(|| "none".to_owned(), Script::key),
            spec.seed_count(),
            swapped,
            spec.game_minutes(),
            spec.seats(),
            spec.films.name(),
        );
        Ok(Plan { built, key, game_types, swapped })
    }

    /// Folds the matches that ended into the running run.
    pub fn pump(&mut self, source: &mut dyn Source, now_s: f64) {
        let finished = source.poll();
        let Some(i) = self.active() else {
            return;
        };
        if self.runs[i].preparing.is_some() {
            return;
        }
        let run = &mut self.runs[i];
        run.last_s = now_s;
        for f in finished {
            let known = run.jobs.contains(&f.job);
            let seen = run.traces.iter().any(|(j, _)| *j == f.job)
                || run.failed.iter().any(|(j, _)| *j == f.job);
            if !known || seen {
                continue;
            }
            match f.trace {
                Ok(_) if f.job.game_type == SUPERBOUNCE && f.bounce.is_none() => {
                    let why = "the match's report has no bounce block";
                    let died = f.died.unwrap_or_else(|| Died::said(&f.job, f.wall_s, why));
                    run.died.push((f.job.clone(), died));
                    run.failed.push((f.job, why.into()));
                }
                Ok(t) => {
                    if let Some(b) = f.bounce {
                        Arc::make_mut(&mut run.bounce).push((f.job.clone(), b));
                        run.practice = Arc::default();
                    }
                    if let Some(o) = f.outcome {
                        Arc::make_mut(&mut run.outcomes).push((f.job.clone(), o));
                    }
                    Arc::make_mut(&mut run.traces).push((f.job, t));
                }
                Err(why) => {
                    let died = f.died.unwrap_or_else(|| Died::said(&f.job, f.wall_s, &why));
                    run.died.push((f.job.clone(), died));
                    run.failed.push((f.job, why));
                }
            }
        }
        if run.done() >= run.total() {
            run.state = if run.traces.is_empty() {
                State::Failed
            } else {
                State::Done
            };
            if run.state == State::Done && run.failed.is_empty() {
                self.cache.insert(run.key.clone(), i);
            }
        }
    }

    /// Stops the run named `id`, or the running one. True when one was
    /// running. What came back stays.
    pub fn cancel(&mut self, source: &mut dyn Source, id: Option<&str>) -> Result<bool, String> {
        let i = match id {
            Some(id) => self
                .runs
                .iter()
                .position(|r| r.id == id)
                .ok_or_else(|| format!("no run {id}"))?,
            None => match self.active() {
                Some(i) => i,
                None => return Ok(false),
            },
        };
        if self.runs[i].state != State::Running {
            return Ok(false);
        }
        source.cancel();
        self.runs[i].state = State::Cancelled;
        self.runs[i].preparing = None;
        Ok(true)
    }
}

impl Runner {
    /// The run kept as the baseline: the first of the session with a match
    /// that ended.
    pub fn baseline(&self) -> Option<&Run> {
        self.runs.iter().find(|r| !r.traces.is_empty())
    }

    /// A run named `id`, or `baseline`.
    pub fn reference(&self, id: &str) -> Result<&Run, String> {
        if id == "baseline" {
            return self
                .baseline()
                .ok_or_else(|| "no baseline yet: no run has a match that ended".to_owned());
        }
        self.runs
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| format!("no run {id}"))
    }

    /// Records the static checks' problems the run started under, for
    /// [`Runner::compare`].
    pub fn note_static(&mut self, id: &str, problems: Vec<String>) {
        if let Some(r) = self.runs.iter_mut().find(|r| r.id == id) {
            r.statics = problems;
        }
    }

    /// Compares run `a` with run `b` (ids or `baseline`) over `game_type`
    /// (the first both played by default).
    pub fn compare(&self, a: &str, b: &str, game_type: Option<&str>) -> Result<Compared, String> {
        compare_runs(self.reference(a)?, self.reference(b)?, game_type)
    }
}

/// Two runs compared.
#[derive(Clone, Debug)]
pub struct Compared {
    pub a: String,
    pub b: String,
    pub game_type: String,
    pub comparison: Comparison,
    /// Problems the static checks had at `b` and not at `a`, and the
    /// reverse.
    pub gained: Vec<String>,
    pub lost: Vec<String>,
}

/// Compares `a` with `b` over the same seeds and match.
pub fn compare_runs(a: &Run, b: &Run, game_type: Option<&str>) -> Result<Compared, String> {
    if a.seeds != b.seeds || a.minutes != b.minutes || a.bots != b.bots || a.swapped != b.swapped {
        return Err(format!(
            "{} and {} did not play the same seeds and match ({} seeds, {} seeds)",
            a.id,
            b.id,
            a.seeds.len(),
            b.seeds.len()
        ));
    }
    let played = |r: &Run| {
        r.played()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let (pa, pb) = (played(a), played(b));
    let game_type = match game_type {
        Some(g) => g.to_owned(),
        None => pa.iter().find(|g| pb.contains(g)).cloned().ok_or_else(|| {
            format!(
                "{} and {} played no game type with a result in common",
                a.id, b.id
            )
        })?,
    };
    let (ta, tb) = (a.traces_of(&game_type), b.traces_of(&game_type));
    if ta.is_empty() || tb.is_empty() {
        return Err(format!(
            "{game_type}: {} has {} matches that ended, {} has {}",
            a.id,
            ta.len(),
            b.id,
            tb.len()
        ));
    }
    let comparison = compare::compare(&ta, &tb)?;
    let gone = |x: &[String], y: &[String]| -> Vec<String> {
        x.iter().filter(|p| !y.contains(p)).cloned().collect()
    };
    Ok(Compared {
        a: a.id.clone(),
        b: b.id.clone(),
        game_type,
        comparison,
        gained: gone(&b.statics, &a.statics),
        lost: gone(&a.statics, &b.statics),
    })
}

/// Whether a run swaps sides: a soak does, but the bounce practice has no
/// sides, and a script's are its own.
fn swaps(spec: &Spec, game_types: &[String]) -> bool {
    spec.preset.swapped() && !game_types.iter().any(|g| alone(g))
}

/// Played by a script of its own, in one kind of match.
pub fn alone(game_type: &str) -> bool {
    game_type == SUPERBOUNCE || game_type == SCRIPT
}

/// The sim's names of the game types a run plays. `ready` holds the
/// built-in game types the static checks call ready, and [`SUPERBOUNCE`]
/// when the map has spots to practise.
fn choose(spec: &Spec, ready: &[String]) -> Result<Vec<String>, String> {
    if spec.script.is_some() {
        if !spec.game_types.is_empty() {
            return Err("a script is a game type of its own: name no other beside it".into());
        }
        return Ok(vec![SCRIPT.to_owned()]);
    }
    let bounce_ready = ready.iter().any(|n| n == SUPERBOUNCE);
    let ready: Vec<GameType> = ready
        .iter()
        .filter_map(|n| GameType::parse(n).ok())
        .collect();
    if spec.game_types.iter().any(|n| n == SUPERBOUNCE) {
        if spec.game_types.len() > 1 {
            return Err("superbounce is played alone: name it without another game type".into());
        }
        if !bounce_ready {
            return Err("superbounce is not ready: the map has no spot the bots know (playtest.static says what it lacks)".into());
        }
        return Ok(vec![SUPERBOUNCE.to_owned()]);
    }
    if ready.is_empty() {
        return Err("no game type is ready (playtest.static says what each lacks)".into());
    }
    if spec.game_types.is_empty() {
        let first = ready[0].name().to_owned();
        return Ok(if spec.preset.every_game_type() {
            ready.iter().map(|g| g.name().to_owned()).collect()
        } else {
            vec![first]
        });
    }
    let mut out: Vec<String> = Vec::new();
    for n in &spec.game_types {
        let g = GameType::parse(n)?;
        if !ready.contains(&g) {
            return Err(format!("{} is not ready for this scenario", g.name()));
        }
        if !out.iter().any(|o| o == g.name()) {
            out.push(g.name().to_owned());
        }
    }
    Ok(out)
}

/// `match.json` and `batch.json` under `dir`.
fn write_files(
    dir: &std::path::Path,
    map: &str,
    spec: &Spec,
    game_types: &[String],
    seeds: &[u64],
    parallel: usize,
    jobs: Vec<JobId>,
) -> Result<Batch, String> {
    let swapped = swaps(spec, game_types);
    let bounce = game_types.iter().any(|g| g == SUPERBOUNCE);
    // Both play a script, over Slayer.
    let scripted = bounce || spec.script.is_some();
    let script = if bounce { Some(SUPERBOUNCE.to_owned()) } else { spec.script.as_ref().map(Script::file) };
    let m = MatchConfig {
        map: map.to_owned(),
        game_type: if scripted {
            "slayer".to_owned()
        } else {
            game_types[0].clone()
        },
        // The practising bots never fight, but a free-for-all sim match
        // ends at tick 0: the practice's match files play in teams.
        team_play: scripted.then_some(true),
        // The tick limit ends it, not the game's own time or score limit.
        time_limit_s: scripted
            .then(|| (spec.game_minutes().unwrap_or(BOUNCE_MINUTES) + 5) * 60),
        score_limit: bounce.then_some(50),
        rules: script.map(|script| RulesConfig { script, ..RulesConfig::default() }),
        seed: 1,
        // Practising bots never end a game: the bounce practice always
        // has a tick limit, and so has a script that may never end one.
        max_ticks: spec
            .game_minutes()
            .or(scripted.then_some(BOUNCE_MINUTES))
            .map(|m| (f64::from(m) * 60.0 * f64::from(TICK_RATE)) as u64),
        detail: Some("spatial".into()),
        bot_threads: Some(BotThreads::Word("off".into())),
        bots: (0..spec.seats())
            .map(|i| BotSpec {
                team: scripted.then_some((i % 2) as u8),
                skill: bounce.then(|| PRACTICE_SKILL.to_owned()),
                ..BotSpec::default()
            })
            .collect(),
        ..MatchConfig::default()
    };
    let named = |n: &str| Arm {
        name: Some(n.into()),
        ..Arm::default()
    };
    let b = BatchConfig {
        out: "results".into(),
        parallel: Some(parallel),
        match_file: "match.json".into(),
        // A script is the match file's own: no per-type override.
        game_types: if scripted { Vec::new() } else { game_types.to_vec() },
        seeds: seeds.to_vec(),
        mode: swapped.then(|| "arm_swap".to_owned()),
        detail: Some("spatial".into()),
        a: named("a"),
        b: swapped.then(|| named("b")),
        ..BatchConfig::default()
    };
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let match_file = dir.join("match.json");
    let batch_file = dir.join("batch.json");
    if let Some(text) = spec.script.as_ref().and_then(|s| s.text.as_deref()) {
        let file = dir.join(Script::FILE);
        std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    let text = |v: Result<String, serde_json::Error>| v.map_err(|e| e.to_string());
    std::fs::write(&match_file, text(serde_json::to_string_pretty(&m))?)
        .map_err(|e| format!("{}: {e}", match_file.display()))?;
    std::fs::write(&batch_file, text(serde_json::to_string_pretty(&b))?)
        .map_err(|e| format!("{}: {e}", batch_file.display()))?;
    Ok(Batch {
        dir: dir.to_owned(),
        batch_file,
        match_file,
        films: jobs.iter().filter(|j| spec.films.takes(j)).cloned().collect(),
        jobs,
        parallel,
    })
}

/// One measure's answer: its value, or why it was refused.
macro_rules! part {
    ($r:expr) => {
        match &$r {
            Ok(v) => json!({"ok": true, "value": serde_json::to_value(v).unwrap_or(Value::Null)}),
            Err(e) => {
                json!({"ok": false, "refused": serde_json::to_value(e).unwrap_or(Value::Null)})
            }
        }
    };
}

/// The measures' names, as `playtest.result` takes them.
pub const MEASURES: [&str; 6] = ["heat", "spawns", "flow", "sight", "items", "stuck"];

/// One measure in full, or `None` for a name that is none.
pub fn measure_json(m: &Measures, name: &str) -> Option<Value> {
    Some(match name {
        "heat" => part!(m.heat),
        "spawns" => part!(m.spawns),
        "flow" => part!(m.flow),
        "sight" => part!(m.sight),
        "items" => part!(m.items),
        "stuck" => part!(m.stuck),
        _ => return None,
    })
}

/// Every measure as `{ok}` or `{ok: false, refused}`, with no bins.
pub fn summary_json(m: &Measures) -> Value {
    let mut o = serde_json::Map::new();
    for n in MEASURES {
        let Some(mut v) = measure_json(m, n) else {
            continue;
        };
        if let Some(x) = v.as_object_mut() {
            x.remove("value");
        }
        o.insert(n.to_owned(), v);
    }
    Value::Object(o)
}

/// `playtest.compare`'s answer.
pub fn compared_json(c: &Compared) -> Value {
    json!({
        "a": c.a,
        "b": c.b,
        "game_type": c.game_type,
        "measures": c.comparison.scalars,
        "changed": c.comparison.changed(),
        "traces": {"a": c.comparison.diff.a_traces, "b": c.comparison.diff.b_traces},
        "layers": layers_json(&c.comparison.diff),
        "static": {"gained": c.gained, "lost": c.lost},
    })
}

/// Each difference layer: its marks' count and the biggest, or why it has
/// none.
fn layers_json(d: &compare::Diff) -> Value {
    let one = |m: &compare::Marks| match m {
        Ok(v) => json!({"marks": v.len(), "top": v.iter().take(5).collect::<Vec<_>>()}),
        Err(why) => json!({"marks": 0, "refused": why}),
    };
    json!({
        "kills": one(&d.kills),
        "deaths": one(&d.deaths),
        "traffic": one(&d.traffic),
        "flow": one(&d.flow),
        "unvisited": one(&d.unvisited),
        "spawns": one(&d.spawns),
        "weapon_use": one(&d.weapon_use),
        "stuck": one(&d.stuck),
    })
}

pub mod outcome;

#[cfg(test)]
pub mod fake;
#[cfg(test)]
pub(crate) mod tests;
