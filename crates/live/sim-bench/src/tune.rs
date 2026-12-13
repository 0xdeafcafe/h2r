//! The bot-parameter sweep (docs/live/sim-bench/sim-parallel.md, "Tuning
//! Clanker parameters"): `h2 sim sweep` with `target = "bot"`.
//!
//! Each candidate is a [`BotParams`] and plays arm B against the baseline,
//! arm A, of an `arm_swap` batch over the sweep's maps, seeds and skills,
//! so both arms play every seat, team and brain seed. The score is the
//! win rate over a half plus a K/D term, with a Welch 95% lower bound
//! ([`crate::compare::welch`]); a candidate that is stuck more than the
//! baseline's upper bound is rejected. A coordinate sweep moves the
//! baseline to the round's winner and draws fresh seeds each round.
//!
//! Pure: the checked sweep ([`plan_bot`]), the candidates ([`BotSweep::grid`],
//! [`BotSweep::random`], [`BotSweep::round`]), each candidate's batch file
//! ([`candidate_batch`]), scoring ([`score`]), ranking ([`rank`]) and the
//! result's JSON, CSV, markdown and params TOML. The CLI runs the batches.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::compare::{Comparison, Stat};
use crate::config::{Arm, BatchConfig, BotParams};
use crate::sweep::{Method, SweepConfig, MAX_CANDIDATES};

/// The result's schema tag.
pub const FORMAT: &str = "h2-sim-sweep-bot/1";
/// The baseline arm's name in every candidate batch.
pub const BASE_ARM: &str = "base";
/// The K/D weight when the sweep file has none.
pub const KD_WEIGHT: f64 = 0.1;
/// Seeds a round plays when neither the sweep file nor the batch say.
pub const SEEDS: usize = 4;
/// Coordinate rounds when the sweep file has none.
pub const ROUNDS: usize = 4;

/// One numeric [`BotParams`] field a sweep can vary.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BotField {
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    /// Ticks: a whole number.
    pub whole: bool,
}

const fn f(name: &'static str, min: f64, max: f64, whole: bool) -> BotField {
    BotField {
        name,
        min,
        max,
        whole,
    }
}

/// The fields, in schema order. The ranges are `BotParams::problems`'.
pub const BOT_FIELDS: &[BotField] = &[
    f("reaction", 0.0, 300.0, true),
    f("error", 0.0, 1.0, false),
    f("lead", 0.0, 1.0, false),
    f("gain", 0.0, 5.0, false),
    f("fire_cone_deg", 0.0, 180.0, false),
    f("burst_on", 1.0, 600.0, true),
    f("burst_off", 0.0, 600.0, true),
    f("grenades_per_minute", 0.0, 60.0, false),
    f("awareness", 0.0, 1.0, false),
    f("aggression", 0.0, 1.0, false),
    f("caution", 0.0, 1.0, false),
    f("teamwork", 0.0, 1.0, false),
    f("objective_focus", 0.0, 1.0, false),
    f("perception_ticks", 0.0, 30.0, true),
    f("motor_ticks", 0.0, 30.0, true),
    f("button_sigma_ms", 0.0, 12.0, false),
    f("stick_step", 0.1, 0.6, false),
];

pub fn bot_field(name: &str) -> Option<&'static BotField> {
    BOT_FIELDS.iter().find(|f| f.name == name)
}

pub fn bot_names() -> String {
    BOT_FIELDS
        .iter()
        .map(|f| f.name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Field `name` of `p`, if set.
pub fn get(p: &BotParams, name: &str) -> Option<f64> {
    match name {
        "reaction" => p.reaction.map(f64::from),
        "error" => p.error.map(f64::from),
        "lead" => p.lead.map(f64::from),
        "gain" => p.gain.map(f64::from),
        "fire_cone_deg" => p.fire_cone_deg.map(f64::from),
        "burst_on" => p.burst_on.map(f64::from),
        "burst_off" => p.burst_off.map(f64::from),
        "grenades_per_minute" => p.grenades_per_minute.map(f64::from),
        "awareness" => p.awareness.map(f64::from),
        "aggression" => p.aggression.map(f64::from),
        "caution" => p.caution.map(f64::from),
        "teamwork" => p.teamwork.map(f64::from),
        "objective_focus" => p.objective_focus.map(f64::from),
        "perception_ticks" => p.perception_ticks.map(f64::from),
        "motor_ticks" => p.motor_ticks.map(f64::from),
        "button_sigma_ms" => p.button_sigma_ms.map(f64::from),
        "stick_step" => p.stick_step.map(f64::from),
        _ => None,
    }
}

/// Sets field `name` of `p` (whole fields rounded); false for an unknown name.
pub fn set(p: &mut BotParams, name: &str, v: f64) -> bool {
    let w = v.round().max(0.0) as u32;
    let x = v as f32;
    match name {
        "reaction" => p.reaction = Some(w),
        "error" => p.error = Some(x),
        "lead" => p.lead = Some(x),
        "gain" => p.gain = Some(x),
        "fire_cone_deg" => p.fire_cone_deg = Some(x),
        "burst_on" => p.burst_on = Some(w),
        "burst_off" => p.burst_off = Some(w),
        "grenades_per_minute" => p.grenades_per_minute = Some(x),
        "awareness" => p.awareness = Some(x),
        "aggression" => p.aggression = Some(x),
        "caution" => p.caution = Some(x),
        "teamwork" => p.teamwork = Some(x),
        "objective_focus" => p.objective_focus = Some(x),
        "perception_ticks" => p.perception_ticks = Some(w),
        "motor_ticks" => p.motor_ticks = Some(w),
        "button_sigma_ms" => p.button_sigma_ms = Some(x),
        "stick_step" => p.stick_step = Some(x),
        _ => return false,
    }
    true
}

/// `name=value` for each swept-field `p` sets, in schema order.
pub fn key(p: &BotParams) -> String {
    BOT_FIELDS
        .iter()
        .filter_map(|f| get(p, f.name).map(|v| format!("{}={}", f.name, trim(v))))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `a` and `b` set the same fields to the same values.
pub fn same_play(a: &BotParams, b: &BotParams) -> bool {
    BOT_FIELDS
        .iter()
        .all(|f| get(a, f.name).map(|v| v as f32) == get(b, f.name).map(|v| v as f32))
}

fn trim(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" {
        "0".into()
    } else {
        s.into()
    }
}

/// A bot sweep, read and checked.
#[derive(Clone, Debug, PartialEq)]
pub struct BotSweep {
    pub config: SweepConfig,
    pub out: PathBuf,
    pub batch: PathBuf,
    pub method: Method,
    /// In schema order.
    pub axes: Vec<(String, Vec<f64>)>,
    pub base: BotParams,
    pub kd_weight: f64,
    pub min_lower: f64,
}

/// One tuning to try.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BotCandidate {
    /// `r1c001`: round 1, candidate 1. Its directory and arm name.
    pub id: String,
    pub key: String,
    pub params: BotParams,
}

/// Checks a sweep file whose target is `bot`; paths are relative to `base`.
/// Every problem is listed.
pub fn plan_bot(config: SweepConfig, base: &Path) -> Result<BotSweep, String> {
    let mut problems = Vec::new();
    if !config.is_bot() {
        problems.push("target: not \"bot\"".to_string());
    }
    match config.objective.as_deref().map(str::trim) {
        None | Some("win_kd") => {}
        Some(o) => problems.push(format!("unknown objective {o:?} (win_kd)")),
    }
    let method = match config.method.as_deref() {
        Some(m) => Method::parse(m).unwrap_or_else(|e| {
            problems.push(e);
            Method::Coordinate
        }),
        None => Method::Coordinate,
    };
    if config.base.is_some() {
        problems.push("base: a bounce tuning; a bot sweep starts from bot_base".into());
    }
    let mut axes = Vec::new();
    for fld in BOT_FIELDS {
        if let Some(values) = config.axes.get(fld.name) {
            axes.push((fld.name.to_string(), values.clone()));
        }
    }
    for (name, values) in &config.axes {
        let Some(fld) = bot_field(name) else {
            problems.push(format!(
                "axes.{name}: not a bot field ({})",
                bot_names()
            ));
            continue;
        };
        if values.is_empty() {
            problems.push(format!("axes.{name}: no values"));
        }
        for v in values {
            if !(v.is_finite() && (fld.min..=fld.max).contains(v)) {
                problems.push(format!("axes.{name}: {v} is not {} to {}", fld.min, fld.max));
            }
        }
    }
    if axes.is_empty() {
        problems.push("axes: name at least one bot field to sweep".into());
    }
    let bot_base = config.bot_base.clone().unwrap_or_default();
    problems.extend(bot_base.problems("bot_base"));
    match method {
        Method::Grid => {
            let n = axes.iter().map(|(_, v)| v.len().max(1)).product::<usize>();
            if n > MAX_CANDIDATES {
                problems.push(format!(
                    "a grid of {n} candidates: at most {MAX_CANDIDATES}"
                ));
            }
        }
        Method::Random => match config.samples {
            Some(0) | None => problems.push("method = \"random\" needs samples (1 or more)".into()),
            Some(n) if n > MAX_CANDIDATES => {
                problems.push(format!("samples = {n}: at most {MAX_CANDIDATES}"))
            }
            Some(_) => {}
        },
        Method::Coordinate => {
            if config.rounds == Some(0) {
                problems.push("rounds = 0: at least 1".into());
            }
        }
    }
    let kd_weight = config.kd_weight.unwrap_or(KD_WEIGHT);
    if !(kd_weight.is_finite() && kd_weight >= 0.0) {
        problems.push(format!("kd_weight = {kd_weight}: 0 or more"));
    }
    let min_lower = config.min_lower.unwrap_or(0.0);
    if !min_lower.is_finite() {
        problems.push("min_lower: a number".into());
    }
    if config.seeds_per_round == Some(0) {
        problems.push("seeds_per_round = 0: at least 1".into());
    }
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    Ok(BotSweep {
        out: base.join(&config.out),
        batch: base.join(&config.batch),
        method,
        axes,
        base: bot_base,
        kd_weight,
        min_lower,
        config,
    })
}

impl BotSweep {
    fn candidate(&self, round: usize, n: usize, p: BotParams) -> BotCandidate {
        BotCandidate {
            id: format!("r{round}c{n:03}"),
            key: key(&p),
            params: p,
        }
    }

    /// Every combination of the axes' values over the base (the first axis
    /// slowest), without repeats and without the base itself: round 1.
    pub fn grid(&self) -> Vec<BotCandidate> {
        let mut combos: Vec<BotParams> = vec![self.base.clone()];
        for (name, values) in &self.axes {
            let mut more = Vec::new();
            for c in &combos {
                for v in values {
                    let mut p = c.clone();
                    set(&mut p, name, *v);
                    more.push(p);
                }
            }
            combos = more;
        }
        self.dedupe(1, &self.base, combos)
    }

    /// `samples` draws over the base, each axis uniform between its least
    /// and most value, seeded by `seed`: round 1.
    pub fn random(&self) -> Vec<BotCandidate> {
        let mut state = self.config.seed ^ 0xb075_5eed;
        let mut draws = Vec::new();
        for _ in 0..self.config.samples.unwrap_or(0) {
            let mut p = self.base.clone();
            for (name, values) in &self.axes {
                let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
                let hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let u = (crate::sweep::next(&mut state) >> 11) as f64 / (1u64 << 53) as f64;
                set(&mut p, name, lo + (hi - lo) * u);
            }
            draws.push(p);
        }
        self.dedupe(1, &self.base, draws)
    }

    /// One coordinate round (1-based): every axis's values, each alone over
    /// `centre`; the ones `centre` already plays are left out.
    pub fn round(&self, centre: &BotParams, round: usize) -> Vec<BotCandidate> {
        let mut all = Vec::new();
        for (name, values) in &self.axes {
            for v in values {
                let mut p = centre.clone();
                set(&mut p, name, *v);
                all.push(p);
            }
        }
        self.dedupe(round, centre, all)
    }

    fn dedupe(&self, round: usize, centre: &BotParams, all: Vec<BotParams>) -> Vec<BotCandidate> {
        let mut out: Vec<BotCandidate> = Vec::new();
        for p in all {
            if !same_play(&p, centre) && out.iter().all(|c| !same_play(&c.params, &p)) {
                let n = out.len() + 1;
                out.push(self.candidate(round, n, p));
            }
        }
        out
    }

    /// Coordinate: the passes.
    pub fn rounds(&self) -> usize {
        match self.method {
            Method::Coordinate => self.config.rounds.unwrap_or(ROUNDS),
            _ => 1,
        }
    }

    /// The seeds round `round` (1-based) plays: drawn from `seed` and the
    /// round, the same for every candidate of the round, new each round.
    /// `listed` is how many seeds the batch file lists.
    pub fn seeds(&self, round: usize, listed: usize) -> Vec<u64> {
        let n = self
            .config
            .seeds_per_round
            .unwrap_or(if listed > 0 { listed } else { SEEDS });
        let mut state = self.config.seed ^ (round as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut out: Vec<u64> = Vec::new();
        while out.len() < n {
            let s = (crate::sweep::next(&mut state) >> 32).max(1);
            if !out.contains(&s) {
                out.push(s);
            }
        }
        out
    }
}

/// The batch file candidate `c` plays: `orig` (read from `orig_dir`) with
/// its paths made absolute, its results here (`out = "."`), `arm_swap`, the
/// `seeds`, `maps` over its own when given, arm A the baseline `base` and
/// arm B the candidate: each over the batch's arm A tuning.
pub fn candidate_batch(
    orig: &BatchConfig,
    orig_dir: &Path,
    base: &BotParams,
    c: &BotCandidate,
    seeds: &[u64],
    maps: Option<&[String]>,
) -> BatchConfig {
    let abs = |p: &Path| {
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            orig_dir.join(p)
        }
    };
    let under = |p: &BotParams| match &orig.a.tuning {
        Some(t) => t.overlay(p),
        None => p.clone(),
    };
    let params = orig.a.params.as_deref().map(abs);
    BatchConfig {
        out: PathBuf::from("."),
        match_file: abs(&orig.match_file),
        mode: Some("arm_swap".into()),
        seeds: seeds.to_vec(),
        maps: maps.map_or_else(|| orig.maps.clone(), <[String]>::to_vec),
        a: Arm {
            name: Some(BASE_ARM.into()),
            params: params.clone(),
            tuning: Some(under(base)),
        },
        b: Some(Arm {
            name: Some(c.id.clone()),
            params,
            tuning: Some(under(&c.params)),
        }),
        ..orig.clone()
    }
}

/// A candidate's result against the baseline.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BotScore {
    pub id: String,
    pub key: String,
    pub params: BotParams,
    /// Runs in the comparison (both legs).
    pub runs: usize,
    /// The candidate's mean win rate (a draw is a half).
    pub win: f64,
    /// Its K/D less the baseline's.
    pub kd_diff: f64,
    /// `win - 0.5 + kd_weight * kd_diff`.
    pub score: f64,
    /// The score less the 95% Welch half widths; `None` with too few runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lower: Option<f64>,
    /// Stuck seconds a bot: the candidate's and the baseline's mean and the
    /// baseline's upper bound.
    pub stuck_s: f64,
    pub stuck_base: f64,
    pub stuck_upper: f64,
    /// Why it cannot take over: stuck more than the baseline's upper bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejected: Option<String>,
    /// 1 the best of the round; `None` for the rejected and the unbounded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<usize>,
}

/// The mean's upper 95% bound.
pub fn upper95(s: Stat) -> f64 {
    if s.n < 2 {
        return s.mean;
    }
    s.mean + 1.96 * s.sd / (s.n as f64).sqrt()
}

/// Candidate `c`'s score from its batch's comparison (arm A `base`, arm B
/// `c`), or `None` when the comparison lacks the arms or their win rates.
pub fn score(c: &BotCandidate, kd_weight: f64, cmp: &Comparison) -> Option<BotScore> {
    if cmp.arms.len() < 2 || cmp.arms[0] != BASE_ARM || cmp.arms[1] != c.id {
        return None;
    }
    let win_stat = cmp.stats.get(&c.id)?.get("win")?;
    let win_diff = cmp.diff.get("win")?;
    let kd = cmp.diff.get("kd").copied().unwrap_or_default();
    let win = win_stat.mean;
    let score = win - 0.5 + kd_weight * kd.diff;
    // A swap makes the arms' win rates complementary: B's is half the
    // difference, and so is its half width.
    let lower = match (win_diff.ci95, kd.ci95) {
        (Some(w), Some(k)) => Some(win - 0.5 - w / 2.0 + kd_weight * (kd.diff - k)),
        (Some(w), None) if cmp.diff.get("kd").is_none() => Some(win - 0.5 - w / 2.0),
        _ => None,
    };
    let stuck = |arm: &str| cmp.stats.get(arm).and_then(|s| s.get("stuck_s")).copied();
    let (stuck_s, stuck_base, stuck_upper, rejected) = match (stuck(&c.id), stuck(BASE_ARM)) {
        (Some(s), Some(b)) => {
            let upper = upper95(b);
            let bad = b.n >= 2 && s.mean > upper;
            (
                s.mean,
                b.mean,
                upper,
                bad.then(|| {
                    format!(
                        "stuck {:.2}s a bot, over the baseline's upper bound {upper:.2}s",
                        s.mean
                    )
                }),
            )
        }
        _ => (0.0, 0.0, 0.0, None),
    };
    Some(BotScore {
        id: c.id.clone(),
        key: c.key.clone(),
        params: c.params.clone(),
        runs: cmp.runs,
        win,
        kd_diff: kd.diff,
        score,
        lower,
        stuck_s,
        stuck_base,
        stuck_upper,
        rejected,
        rank: None,
    })
}

/// Orders `scored` best first and numbers the ranks: the accepted by lower
/// bound, then score, then id; then those with no bound; the rejected last.
/// Only the accepted with a bound are ranked.
pub fn rank(scored: &mut [BotScore]) {
    let tier = |s: &BotScore| match (&s.rejected, s.lower) {
        (None, Some(_)) => 0,
        (None, None) => 1,
        _ => 2,
    };
    scored.sort_by(|a, b| {
        tier(a)
            .cmp(&tier(b))
            .then(b.lower.unwrap_or(f64::NEG_INFINITY).total_cmp(&a.lower.unwrap_or(f64::NEG_INFINITY)))
            .then(b.score.total_cmp(&a.score))
            .then(a.id.cmp(&b.id))
    });
    let mut n = 0;
    for s in scored.iter_mut() {
        s.rank = (tier(s) == 0).then(|| {
            n += 1;
            n
        });
    }
}

/// The candidate that takes over as baseline: the best ranked one whose
/// lower bound is over `min_lower` (`scored` as [`rank`] left it).
pub fn leader(scored: &[BotScore], min_lower: f64) -> Option<&BotScore> {
    scored
        .iter()
        .find(|s| s.rank.is_some() && s.lower.is_some_and(|l| l > min_lower))
}

/// One round of a sweep.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Round {
    pub round: usize,
    pub seeds: Vec<u64>,
    /// The baseline this round's candidates played against.
    pub base_key: String,
    pub base: BotParams,
    /// The candidate that took over after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winner: Option<String>,
    /// Ranked, best first.
    pub candidates: Vec<BotScore>,
    /// Candidates whose batch gave no comparison.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

/// The final best against the starting baseline on the holdout maps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Holdout {
    pub maps: Vec<String>,
    pub seeds: Vec<u64>,
    pub score: BotScore,
}

/// `sweep.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BotResult {
    pub format: String,
    pub method: Method,
    pub objective: String,
    pub kd_weight: f64,
    /// What the sweep started from, and where it ended.
    pub start: BotParams,
    pub best: BotParams,
    pub best_key: String,
    pub rounds: Vec<Round>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holdout: Option<Holdout>,
}

impl BotResult {
    pub fn new(s: &BotSweep, rounds: Vec<Round>, best: BotParams, holdout: Option<Holdout>) -> Self {
        BotResult {
            format: FORMAT.into(),
            method: s.method,
            objective: "win_kd".into(),
            kd_weight: s.kd_weight,
            start: s.base.clone(),
            best_key: key(&best),
            best,
            rounds,
            holdout,
        }
    }
}

/// The params to paste or pass as `params = `: a `BotParams` TOML.
pub fn params_toml(p: &BotParams) -> Result<String, String> {
    toml::to_string(p).map_err(|e| e.to_string())
}

/// `sweep.csv`: a row a candidate of every round, with every swept field.
pub fn csv(r: &BotResult) -> String {
    let mut out = String::from("round,rank,id,runs,win,kd_diff,score,lower,stuck_s,stuck_base,rejected");
    for f in BOT_FIELDS {
        out.push(',');
        out.push_str(f.name);
    }
    out.push('\n');
    for round in &r.rounds {
        for s in &round.candidates {
            let _ = write!(
                out,
                "{},{},{},{},{:.4},{:.4},{:.4},{},{:.3},{:.3},{}",
                round.round,
                s.rank.map_or(String::new(), |r| r.to_string()),
                s.id,
                s.runs,
                s.win,
                s.kd_diff,
                s.score,
                s.lower.map_or(String::new(), |l| format!("{l:.4}")),
                s.stuck_s,
                s.stuck_base,
                s.rejected.is_some()
            );
            for f in BOT_FIELDS {
                out.push(',');
                if let Some(v) = get(&s.params, f.name) {
                    out.push_str(&trim(v));
                }
            }
            out.push('\n');
        }
    }
    out
}

/// `sweep.md`: each round's `top` best, the best params, the holdout.
pub fn markdown(r: &BotResult, top: usize) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Bot parameter sweep ({}, win_kd, kd weight {})\n",
        r.method.name(),
        r.kd_weight
    );
    for round in &r.rounds {
        let _ = writeln!(
            out,
            "## Round {} (seeds {:?}), against {}\n",
            round.round,
            round.seeds,
            if round.base_key.is_empty() { "the batch's arm A" } else { &round.base_key }
        );
        out.push_str("| rank | id | win | K/D diff | score | lower | stuck s | tuning |\n|---:|---|---:|---:|---:|---:|---:|---|\n");
        for s in round.candidates.iter().take(top) {
            let _ = writeln!(
                out,
                "| {} | {} | {:.3} | {:+.3} | {:+.3} | {} | {:.2} | {}{} |",
                s.rank.map_or("-".to_string(), |r| r.to_string()),
                s.id,
                s.win,
                s.kd_diff,
                s.score,
                s.lower.map_or("-".to_string(), |l| format!("{l:+.3}")),
                s.stuck_s,
                s.key,
                s.rejected.as_ref().map_or(String::new(), |why| format!(" (rejected: {why})")),
            );
        }
        if !round.missing.is_empty() {
            let _ = writeln!(out, "\nNo result: {}", round.missing.join(", "));
        }
        match &round.winner {
            Some(w) => {
                let _ = writeln!(out, "\nWinner: {w}.\n");
            }
            None => out.push_str("\nNo candidate beat the baseline with 95% confidence.\n\n"),
        }
    }
    let _ = writeln!(
        out,
        "Best: {}\n",
        if r.best_key.is_empty() { "the starting baseline" } else { &r.best_key }
    );
    if let Some(h) = &r.holdout {
        let _ = writeln!(
            out,
            "Holdout ({}, seeds {:?}): win {:.3}, score {:+.3}, lower {}{}.\n",
            h.maps.join(", "),
            h.seeds,
            h.score.win,
            h.score.score,
            h.score.lower.map_or("-".to_string(), |l| format!("{l:+.3}")),
            h.score.rejected.as_ref().map_or(String::new(), |why| format!(", rejected: {why}")),
        );
    }
    out
}

/// Candidate directories by id, for the CLI's batch files: `rounds/r01/<id>`.
pub fn dir_of(out: &Path, round: usize, id: &str) -> PathBuf {
    out.join("rounds").join(format!("r{round:02}")).join(id)
}

#[cfg(test)]
mod tests;
