//! Training a clanker (docs/apps/studio/design/training.md): a population
//! search over the numbers a bot plays by, scored by rewards the owner
//! weighs. Studio's Training screen plays the rounds; this is the part that
//! needs no game.
//!
//! One **step**:
//!
//! 1. [`Run::begin`] draws the seeds and the tries. The first try is the
//!    clanker as it stands, the others are it with every number that may
//!    change moved a little.
//! 2. Each try plays the same maps and seeds against the same rival
//!    ([`Run::files`]), so what differs between tries is the numbers, not the
//!    draw. With both sides learning, every seed is played from each side.
//! 3. [`Run::score`] turns a try's reports into its reward: what the clanker
//!    did less what its rival did, each measure over what one unit of it is
//!    ([`REWARDS`]) and times its weight.
//! 4. [`Run::finish`] moves the clanker towards the tries that beat it, each
//!    by how much it did. When none did it stays, and the next tries stand
//!    closer to it.
//!
//! A run is drawn from its `seed` alone, so one that is read back goes on as
//! it would have. The numbers that keep a bot to what a person's hands can do
//! (`perception_ticks`, `motor_ticks`, `button_sigma_ms`, `stick_step`) are
//! not among [`MOVES`]: training never touches them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::compare::{ArmSample, Paired, samples};
use crate::config::{Arm, BatchConfig, BotParams, BotSpec, BotThreads, GameType, MatchConfig, Skill};
use crate::metrics::Report;
use crate::tune::{get, pair_key, set};

/// A run file's schema tag.
pub const FORMAT: &str = "h2-clanker-run/1";
/// The arm of the clanker that learns.
pub const LEARNER: &str = "learner";
/// The arm of who it plays.
pub const RIVAL: &str = "rival";
/// Game ticks a second.
const TICKS: u64 = 30;

/// The most of each a run may ask for.
pub const MAX_MAPS: usize = 12;
pub const MAX_BOTS: u32 = 7;
pub const MAX_MINUTES: u32 = 15;
pub const MAX_TRIES: u32 = 24;
pub const MAX_ROUNDS: u32 = 32;
pub const MAX_STEPS: u32 = 500;
/// How far a weight goes either way.
pub const MAX_WEIGHT: f64 = 10.0;

/// How far a step's tries stand from the clanker, as a share of each
/// number's range: at the start, and the least and the most it gets to.
const WIDTH: f64 = 0.15;
const WIDTHS: (f64, f64) = (0.02, 0.3);

/// What is measured in a round and can be rewarded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reward {
    /// Its name in [`crate::compare::METRICS`].
    pub key: &'static str,
    pub name: &'static str,
    /// What one unit of the weight pays for.
    pub does: &'static str,
    /// How much more than the rival's is one unit.
    pub per: f64,
    /// The weight a new run starts with.
    pub weight: f64,
}

const fn reward(key: &'static str, name: &'static str, does: &'static str, per: f64, weight: f64) -> Reward {
    Reward { key, name, does, per, weight }
}

/// Every reward, in the order they are shown.
pub const REWARDS: [Reward; 9] = [
    reward("win", "Winning", "Paid for a round it wins, taken for one it loses", 1.0, 1.0),
    reward("score", "Score", "Paid for every 5 points a bot scores more than its rival", 5.0, 0.0),
    reward("objective_ticks", "Holding the objective", "Paid for every 10 seconds a bot holds it longer than its rival", 300.0, 0.0),
    reward("kills", "Kills", "Paid for every 5 kills a bot has more than its rival", 5.0, 0.25),
    reward("deaths", "Deaths", "Paid for every 5 deaths more than its rival. Below 0 they cost", 5.0, -0.25),
    reward("damage_dealt", "Damage", "Paid for the damage of 5 full shields more than its rival", 5.0, 0.0),
    reward("accuracy", "Accuracy", "Paid for every 10 shots in 100 that hit more often than its rival's", 0.1, 0.0),
    reward("grenades", "Grenades thrown", "Paid for every 5 grenades a bot throws more than its rival", 5.0, 0.0),
    reward("stuck_s", "Getting stuck", "Paid for every 10 seconds a bot stands stuck. Below 0 they cost", 10.0, -0.5),
];

pub fn reward_of(key: &str) -> Option<&'static Reward> {
    REWARDS.iter().find(|r| r.key == key)
}

/// Which part of its play a number is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// What it decides.
    Play,
    /// How it aims and fires.
    Aim,
}

/// A number training may change, and how far.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    /// Its name in [`BotParams`].
    pub key: &'static str,
    pub name: &'static str,
    pub does: &'static str,
    pub part: Part,
    pub min: f64,
    pub max: f64,
    /// A whole number.
    pub whole: bool,
}

const fn play(key: &'static str, name: &'static str, does: &'static str, max: f64) -> Move {
    Move { key, name, does, part: Part::Play, min: 0.0, max, whole: false }
}

const fn aim(key: &'static str, name: &'static str, does: &'static str, min: f64, max: f64, whole: bool) -> Move {
    Move { key, name, does, part: Part::Aim, min, max, whole }
}

/// Every number training may change. The ends are those a bot still plays
/// like a person at, so they are closer than what a tuning file may say.
pub const MOVES: [Move; 13] = [
    play("awareness", "Awareness", "How much of the fight around it a bot keeps in mind", 1.0),
    play("aggression", "Aggression", "How readily it pushes a fight", 1.0),
    play("caution", "Caution", "How soon it backs off when it is hurt", 1.0),
    play("teamwork", "Teamwork", "How much it keeps to its team", 1.0),
    play("objective_focus", "Objective", "How much it plays for the flag, the ball or the hill", 1.0),
    play("grenades_per_minute", "Grenades a minute", "How many it means to throw", 6.0),
    aim("reaction", "Reaction, ticks", "Thirtieths of a second before it answers what it sees", 6.0, 20.0, true),
    aim("error", "Aim error", "How far its aim wanders, in radians", 0.015, 0.12, false),
    aim("lead", "Lead", "How much of the lead a moving target needs it gives", 0.0, 1.0, false),
    aim("gain", "Turning", "How hard it turns onto a target", 1.0, 5.0, false),
    aim("fire_cone_deg", "Fires within, degrees", "How close to the target its aim is when it fires", 2.0, 14.0, false),
    aim("burst_on", "Burst, ticks", "How long it holds the trigger far from its target", 4.0, 60.0, true),
    aim("burst_off", "Between bursts, ticks", "How long it lets the trigger go", 2.0, 30.0, true),
];

pub fn move_of(key: &str) -> Option<&'static Move> {
    MOVES.iter().find(|m| m.key == key)
}

impl Move {
    fn share(&self, v: f64) -> f64 {
        ((v - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
    }

    /// The number `share` of the way along.
    fn at(&self, share: f64) -> f64 {
        let v = self.min + reflected(share) * (self.max - self.min);
        if self.whole { v.round() } else { v }
    }
}

/// `x` folded back into 0 to 1, so a number at its end is moved off it
/// rather than left there.
fn reflected(x: f64) -> f64 {
    let x = x.rem_euclid(2.0);
    if x > 1.0 { 2.0 - x } else { x }
}

/// Which side learns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Every seed is played twice, once from each side.
    #[default]
    Both,
    Red,
    Blue,
}

impl Side {
    pub const ALL: [Side; 3] = [Side::Both, Side::Red, Side::Blue];

    pub fn name(self) -> &'static str {
        match self {
            Side::Both => "both",
            Side::Red => "red",
            Side::Blue => "blue",
        }
    }

    pub fn parse(s: &str) -> Result<Side, String> {
        Side::ALL.into_iter().find(|side| side.name() == s).ok_or_else(|| format!("side {s:?}: both, red or blue"))
    }

    /// Rounds each seed of a map is played.
    pub fn legs(self) -> u32 {
        if self == Side::Both { 2 } else { 1 }
    }
}

/// A clanker: a skill, and the numbers over it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Player {
    pub name: String,
    /// The saved clanker it is, by its folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// easy, normal, heroic or legendary.
    pub skill: String,
    #[serde(default)]
    pub params: BotParams,
}

impl Player {
    /// The game's own bot at `skill`.
    pub fn of(skill: Skill) -> Player {
        let name = skill.name();
        let mut shown = name.to_owned();
        shown[..1].make_ascii_uppercase();
        Player { name: shown, model: None, skill: name.into(), params: BotParams::default() }
    }

    /// Its numbers with its skill named, as a tuning file has them.
    pub fn tuning(&self) -> BotParams {
        BotParams { skill: Some(self.skill.clone()), ..self.params.clone() }
    }
}

/// What a run plays for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Setup {
    pub maps: Vec<String>,
    pub game_type: String,
    /// Game minutes of a round.
    pub minutes: u32,
    /// Bots on each side.
    pub bots: u32,
    pub side: Side,
    pub learner: Player,
    pub rival: Player,
    /// The rival is the clanker itself as the last step left it.
    #[serde(default)]
    pub itself: bool,
    /// The weight of each reward, by its key. One left out is 0.
    pub rewards: BTreeMap<String, f64>,
    /// The numbers that may change, by their key.
    pub moves: Vec<String>,
    /// Tries a step, besides the clanker as it stands.
    pub tries: u32,
    /// Seeds each try plays a map.
    pub rounds: u32,
    /// It stops after this many steps.
    pub steps: u32,
    pub seed: u64,
}

impl Default for Setup {
    fn default() -> Self {
        Setup {
            maps: Vec::new(),
            game_type: GameType::Slayer.name().into(),
            minutes: 3,
            bots: 2,
            side: Side::Both,
            learner: Player::of(Skill::Heroic),
            rival: Player::of(Skill::Heroic),
            itself: false,
            rewards: REWARDS.iter().filter(|r| r.weight != 0.0).map(|r| (r.key.to_owned(), r.weight)).collect(),
            moves: MOVES.iter().filter(|m| m.part == Part::Play).map(|m| m.key.to_owned()).collect(),
            tries: 6,
            rounds: 4,
            steps: 40,
            seed: 1,
        }
    }
}

/// Game types two teams of bots can play. Juggernaut has no teams, and a
/// round of the sim with none ends at once.
pub fn game_types() -> impl Iterator<Item = GameType> {
    GameType::ALL.into_iter().filter(|g| *g != GameType::Juggernaut)
}

impl Setup {
    pub fn weight(&self, key: &str) -> f64 {
        self.rewards.get(key).copied().unwrap_or(0.0)
    }

    /// What stops it from being played, each in a line.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.maps.is_empty() {
            out.push("Pick a map to train on".to_owned());
        }
        if self.maps.len() > MAX_MAPS {
            out.push(format!("{} maps: {MAX_MAPS} at most", self.maps.len()));
        }
        match GameType::parse(&self.game_type) {
            Ok(g) if game_types().any(|t| t == g) => {}
            Ok(g) => out.push(format!("{} has no teams, and a clanker trains in a team", g.name())),
            Err(e) => out.push(e),
        }
        for (what, n, most) in [
            ("minutes", self.minutes, MAX_MINUTES),
            ("bots a side", self.bots, MAX_BOTS),
            ("tries", self.tries, MAX_TRIES),
            ("rounds", self.rounds, MAX_ROUNDS),
            ("steps", self.steps, MAX_STEPS),
        ] {
            if !(1..=most).contains(&n) {
                out.push(format!("{n} {what}: 1 to {most}"));
            }
        }
        for (key, w) in &self.rewards {
            if reward_of(key).is_none() {
                out.push(format!("reward {key:?}: {}", REWARDS.map(|r| r.key).join(", ")));
            }
            if !(w.is_finite() && w.abs() <= MAX_WEIGHT) {
                out.push(format!("reward {key}: a weight of -{MAX_WEIGHT} to {MAX_WEIGHT}"));
            }
        }
        if REWARDS.iter().all(|r| self.weight(r.key) == 0.0) {
            out.push("Reward something: every weight is 0".to_owned());
        }
        if self.moves.is_empty() {
            out.push("Pick at least one number that may change".to_owned());
        }
        for key in self.moves.iter().filter(|k| move_of(k).is_none()) {
            out.push(format!("{key:?} is not trained: {}", MOVES.map(|m| m.key).join(", ")));
        }
        for (who, player) in [("learner", &self.learner), ("rival", &self.rival)] {
            if let Err(e) = Skill::parse(&player.skill) {
                out.push(format!("{who}: {e}"));
            }
            out.extend(player.params.problems(who));
        }
        out
    }

    /// Rounds one try plays.
    pub fn rounds_a_try(&self) -> usize {
        self.maps.len() * self.rounds as usize * self.side.legs() as usize
    }

    /// Rounds a step plays.
    pub fn rounds_a_step(&self) -> usize {
        self.rounds_a_try() * (self.tries as usize + 1)
    }
}

/// One set of numbers a step plays.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Try {
    /// `s3-t0`: the step's, 0 the clanker as it stands. Its folder.
    pub id: String,
    pub params: BotParams,
}

/// What a try's rounds came to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scored {
    pub id: String,
    pub params: BotParams,
    /// The mean over the seeds.
    pub reward: f64,
    /// How far either way it may be off, 19 times in 20.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<f64>,
    /// Seeds with every round played, and how many were asked for.
    pub seeds: usize,
    pub planned: usize,
    /// Its share of the rounds won, a draw a half.
    pub win: f64,
    /// Each measure, a bot: the clanker's and its rival's.
    #[serde(default)]
    pub mine: BTreeMap<String, f64>,
    #[serde(default)]
    pub theirs: BTreeMap<String, f64>,
    /// The rounds played, by the folder of each.
    #[serde(default)]
    pub played: Vec<String>,
}

/// A finished step.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// From 1.
    pub n: u32,
    /// The clanker as the step began.
    pub start: Scored,
    /// The others, the best first.
    pub tries: Vec<Scored>,
    /// How many of them beat it.
    pub better: usize,
    /// The clanker as the step left it.
    pub params: BotParams,
    pub width: f64,
}

impl Step {
    pub fn best(&self) -> &Scored {
        self.tries.first().filter(|t| t.reward > self.start.reward).unwrap_or(&self.start)
    }
}

/// The step that is being played.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Doing {
    pub n: u32,
    pub seeds: Vec<u64>,
    pub tries: Vec<Try>,
    pub done: Vec<Scored>,
}

/// A training run, as its file has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub format: String,
    pub name: String,
    /// When it was started, seconds since 1970.
    pub made: u64,
    pub setup: Setup,
    /// The clanker as it stands.
    pub now: BotParams,
    pub width: f64,
    pub steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<Doing>,
}

/// Numbers from one stream.
struct Draw(u64);

impl Draw {
    fn of(seed: u64, step: u32) -> Draw {
        Draw(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (u64::from(step) << 32) ^ 0xc1a7_4e12)
    }

    /// 0 to 1, never 0.
    fn unit(&mut self) -> f64 {
        ((crate::sweep::next(&mut self.0) >> 11) + 1) as f64 / (1u64 << 53) as f64
    }

    /// Around 0, one wide.
    fn normal(&mut self) -> f64 {
        (-2.0 * self.unit().ln()).sqrt() * (std::f64::consts::TAU * self.unit()).cos()
    }

    fn seeds(&mut self, n: usize) -> Vec<u64> {
        crate::sweep::seed_pool(crate::sweep::next(&mut self.0), n)
    }
}

impl Run {
    /// A run of `setup`, which has no [`Setup::problems`]. `built_in` is what
    /// the game's bot of the learner's skill plays by, for the numbers its
    /// own tuning leaves out.
    pub fn new(name: &str, setup: Setup, built_in: &BotParams, made: u64) -> Run {
        let mut now = setup.learner.params.clone();
        for m in setup.moves.iter().filter_map(|k| move_of(k)) {
            let v = get(&now, m.key).or_else(|| get(built_in, m.key)).unwrap_or((m.min + m.max) / 2.0);
            set(&mut now, m.key, v.clamp(m.min, m.max));
        }
        Run { format: FORMAT.into(), name: name.into(), made, setup, now, width: WIDTH, steps: Vec::new(), doing: None }
    }

    pub fn read(text: &str) -> Result<Run, String> {
        let run: Run = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if run.format != FORMAT {
            return Err(format!("it is {:?}, not {FORMAT}", run.format));
        }
        match run.setup.problems() {
            why if why.is_empty() => Ok(run),
            why => Err(why.join("; ")),
        }
    }

    /// Every step it was to play is played.
    pub fn over(&self) -> bool {
        self.steps.len() >= self.setup.steps as usize
    }

    /// The step in hand, drawn when there is none.
    pub fn begin(&mut self) -> &mut Doing {
        let n = self.steps.len() as u32 + 1;
        let (setup, now, width) = (&self.setup, &self.now, self.width);
        self.doing.get_or_insert_with(|| {
            let mut draw = Draw::of(setup.seed, n);
            let seeds = draw.seeds(setup.rounds as usize);
            let moves: Vec<&Move> = MOVES.iter().filter(|m| setup.moves.iter().any(|k| k == m.key)).collect();
            let mut tries = vec![Try { id: format!("s{n}-t0"), params: now.clone() }];
            for t in 1..=setup.tries {
                let mut params = now.clone();
                for m in &moves {
                    let from = m.share(get(now, m.key).unwrap_or(m.min));
                    set(&mut params, m.key, m.at(from + width * draw.normal()));
                }
                tries.push(Try { id: format!("s{n}-t{t}"), params });
            }
            Doing { n, seeds, tries, done: Vec::new() }
        })
    }

    /// Who it plays now.
    pub fn rival(&self) -> Player {
        if self.setup.itself {
            Player { params: self.now.clone(), ..self.setup.learner.clone() }
        } else {
            self.setup.rival.clone()
        }
    }

    /// The match and the batch `h2 sim batch` plays for `one`, over `seeds`:
    /// `match.json` and `batch.json` in one folder.
    pub fn files(&self, one: &Try, seeds: &[u64], parallel: usize) -> (MatchConfig, BatchConfig) {
        let learner = Player { params: one.params.clone(), ..self.setup.learner.clone() };
        files(&self.setup, &learner, &self.rival(), seeds, parallel)
    }

    /// What `one`'s rounds came to, `(folder, report)`. `None` when no seed
    /// has all its rounds.
    pub fn score(&self, one: &Try, reports: &[(String, Report)]) -> Option<Scored> {
        score(&self.setup, one, reports)
    }

    /// Take a try's score. The step is finished with the last.
    pub fn take(&mut self, scored: Scored) -> Option<&Step> {
        let doing = self.doing.as_mut()?;
        if doing.tries.iter().any(|t| t.id == scored.id) && !doing.done.iter().any(|d| d.id == scored.id) {
            doing.done.push(scored);
        }
        if doing.done.len() < doing.tries.len() {
            return None;
        }
        let doing = self.doing.take()?;
        self.finish(doing)
    }

    fn finish(&mut self, doing: Doing) -> Option<&Step> {
        let first = doing.tries.first()?.id.clone();
        let (mut start, mut tries): (Vec<Scored>, Vec<Scored>) = doing.done.into_iter().partition(|s| s.id == first);
        let start = start.pop()?;
        tries.sort_by(|a, b| b.reward.total_cmp(&a.reward));
        let gains: Vec<f64> = tries.iter().map(|t| (t.reward - start.reward).max(0.0)).collect();
        let better = gains.iter().filter(|g| **g > 0.0).count();
        let total: f64 = gains.iter().sum();
        let width = self.width;
        if total > 0.0 {
            for m in self.setup.moves.iter().filter_map(|k| move_of(k)) {
                let from = m.share(get(&self.now, m.key).unwrap_or(m.min));
                let by: f64 = tries.iter().zip(&gains).map(|(t, g)| g / total * (m.share(get(&t.params, m.key).unwrap_or(m.min)) - from)).sum();
                let to = m.min + (from + by).clamp(0.0, 1.0) * (m.max - m.min);
                set(&mut self.now, m.key, if m.whole { to.round() } else { to });
            }
        }
        // About one try in five beats a clanker that is on its way.
        let share = better as f64 / tries.len().max(1) as f64;
        self.width = (width * if share > 0.2 { 1.1 } else { 0.85 }).clamp(WIDTHS.0, WIDTHS.1);
        self.steps.push(Step { n: doing.n, start, tries, better, params: self.now.clone(), width });
        self.steps.last()
    }

    /// The clanker step `n` left, or the one it stands at.
    pub fn at(&self, n: Option<u32>) -> Option<&BotParams> {
        match n {
            Some(n) => self.steps.iter().find(|s| s.n == n).map(|s| &s.params),
            None => Some(&self.now),
        }
    }

    /// The numbers that may change, as they began and as they are in `params`.
    pub fn moved<'a>(&'a self, params: &'a BotParams) -> impl Iterator<Item = (&'static Move, f64, f64)> + 'a {
        let first = self.steps.first().map_or(&self.now, |s| &s.start.params);
        self.setup.moves.iter().filter_map(|k| move_of(k)).filter_map(move |m| Some((m, get(first, m.key)?, get(params, m.key)?)))
    }
}

/// The match and the batch of `learner` against `rival`, as `setup` says
/// they play.
pub fn files(setup: &Setup, learner: &Player, rival: &Player, seeds: &[u64], parallel: usize) -> (MatchConfig, BatchConfig) {
    let ticks = u64::from(setup.minutes) * 60 * TICKS;
    let match_ = MatchConfig {
        map: setup.maps.first().cloned().unwrap_or_default(),
        game_type: setup.game_type.clone(),
        team_play: Some(true),
        time_limit_s: Some(setup.minutes * 60),
        max_ticks: Some(ticks),
        // A round that never ends is not waited for all night.
        max_wall_s: Some(u64::from(setup.minutes) * 60 * 10),
        pace: "unpaced".into(),
        detail: Some("spatial".into()),
        bot_threads: Some(BotThreads::Word("off".into())),
        bots: (0..setup.bots * 2).map(|i| BotSpec { team: Some((i % 2) as u8), ..BotSpec::default() }).collect(),
        ..MatchConfig::default()
    };
    let arm = |name: &str, player: &Player| Arm { name: Some(name.into()), params: None, tuning: Some(player.tuning()) };
    let (mine, theirs) = (arm(LEARNER, learner), arm(RIVAL, rival));
    // The first arm is red.
    let (a, b) = if setup.side == Side::Red { (mine, theirs) } else { (theirs, mine) };
    let batch = BatchConfig {
        out: "results".into(),
        parallel: Some(parallel.max(1)),
        match_file: "match.json".into(),
        maps: setup.maps.clone(),
        seeds: seeds.to_vec(),
        mode: Some(if setup.side == Side::Both { "arm_swap" } else { "versus" }.into()),
        detail: Some("spatial".into()),
        a,
        b: Some(b),
        ..BatchConfig::default()
    };
    (match_, batch)
}

/// `mine` less `theirs`, for each reward `setup` weighs.
fn paid(setup: &Setup, mine: &BTreeMap<String, f64>, theirs: &BTreeMap<String, f64>) -> f64 {
    let of = |values: &BTreeMap<String, f64>, key: &str| values.get(key).copied().unwrap_or(0.0);
    REWARDS.iter().map(|r| setup.weight(r.key) * (of(mine, r.key) - of(theirs, r.key)) / r.per).sum()
}

/// What the learner's rounds as `one` came to. A seed counts once, whichever
/// sides it was played from, and only with every round of it.
pub fn score(setup: &Setup, one: &Try, reports: &[(String, Report)]) -> Option<Scored> {
    let mut seeds: BTreeMap<&str, Vec<(f64, ArmSample, ArmSample)>> = BTreeMap::new();
    for (id, report) in reports {
        let mut arms = samples(id, report);
        let mut arm = |name: &str| arms.iter().position(|s| s.arm == name).map(|i| arms.swap_remove(i));
        let (Some(mine), Some(theirs)) = (arm(LEARNER), arm(RIVAL)) else { continue };
        let reward = paid(setup, &mine.values, &theirs.values);
        seeds.entry(pair_key(id)).or_default().push((reward, mine, theirs));
    }
    seeds.retain(|_, legs| legs.len() == setup.side.legs() as usize);
    if seeds.is_empty() {
        return None;
    }
    let of_seed: Vec<f64> = seeds.values().map(|legs| legs.iter().map(|l| l.0).sum::<f64>() / legs.len() as f64).collect();
    let paired = Paired::of(&of_seed);
    let rounds: Vec<&(f64, ArmSample, ArmSample)> = seeds.values().flatten().collect();
    let mean = |values: &dyn Fn(&(f64, ArmSample, ArmSample)) -> &BTreeMap<String, f64>| {
        let mut sums: BTreeMap<String, (f64, f64)> = BTreeMap::new();
        for round in &rounds {
            for (key, v) in values(round) {
                let sum = sums.entry(key.clone()).or_default();
                *sum = (sum.0 + v, sum.1 + 1.0);
            }
        }
        sums.into_iter().map(|(key, (sum, n))| (key, sum / n)).collect::<BTreeMap<_, _>>()
    };
    let (mine, theirs) = (mean(&|r| &r.1.values), mean(&|r| &r.2.values));
    Some(Scored {
        id: one.id.clone(),
        params: one.params.clone(),
        reward: paired.mean,
        within: paired.half,
        seeds: seeds.len(),
        planned: setup.maps.len() * setup.rounds as usize,
        win: mine.get("win").copied().unwrap_or(0.5),
        mine,
        theirs,
        played: rounds.iter().map(|r| r.1.run.clone()).collect(),
    })
}

#[cfg(test)]
#[path = "clanker_tests.rs"]
mod tests;
