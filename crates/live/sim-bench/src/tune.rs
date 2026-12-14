//! The bot-parameter sweep (docs/live/sim-bench/sim-parallel.md, "Tuning
//! Clanker parameters"): `h2 sim sweep` with `target = "bot"`.
//!
//! A staged search over an explicit candidate list, every stage against
//! the same original baseline (arm A of an `arm_swap` batch), with seeds
//! from one disjoint pool:
//!
//! | stage | plays | keeps |
//! |---|---|---|
//! | 0 A/A | the baseline against itself | fails the run if its mean leaves 0 |
//! | 1-3 | each surviving candidate on the search maps, fresh seeds | the top by paired mean |
//! | confirm | the finalist on maps the search never played | promoted only over `min_lower` |
//!
//! The unit of evidence is the (map, seed) pair: a candidate's composite
//! score (`win - 0.5 + kd_weight * K/D difference`) is taken per leg, the
//! two legs of a pair (arms swapped) are averaged, and the interval is
//! `mean +- t * sd / sqrt(pairs)` ([`crate::compare::Paired`]). A
//! candidate that lacks a planned pair is excluded; one whose paired
//! `stuck_s` difference could be worse than `max_stuck_regression_s`, or
//! has none, is rejected.
//!
//! Pure: the checked sweep ([`plan_bot`]), the candidates, the seed plan
//! ([`BotSweep::seed_plan`]), each candidate's batch file
//! ([`candidate_batch`]), scoring ([`score`]), ranking ([`rank`]), stage
//! selection ([`kept`]), the checks ([`aa_check`], [`promotion`]) and the
//! result's JSON, CSV, markdown and params TOML. The CLI runs the batches.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::compare::{Comparison, Paired};
use crate::config::{Arm, BatchConfig, BotParams};
use crate::sweep::{Method, SweepConfig, MAX_CANDIDATES};

/// The result's schema tag.
pub const FORMAT: &str = "h2-sim-sweep-bot/2";
/// The baseline arm's name in every candidate batch.
pub const BASE_ARM: &str = "base";
/// The A/A check's candidate id (the baseline under another arm name).
pub const AA_ID: &str = "aa";
/// The K/D weight when the sweep file has none: K/D is a diagnostic.
pub const KD_WEIGHT: f64 = 0.0;
/// Pairs of the A/A stage when the sweep file has none.
pub const AA_SEEDS: usize = 12;
/// Pairs each search stage plays a candidate, and how many it keeps.
pub const STAGE_SEEDS: [usize; 3] = [12, 18, 24];
pub const STAGE_KEEP: [usize; 3] = [4, 2, 1];
/// Pairs the confirmation plays when the sweep file has none.
pub const CONFIRM_SEEDS: usize = 24;
/// The paired stuck difference's upper bound limit, seconds a bot.
pub const MAX_STUCK_REGRESSION_S: f64 = 2.0;
/// Suffix of a batch's second leg: the same (map, seed) with arms swapped.
const SWAPPED: &str = "-swapped";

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
    /// In schema order; only used to draw candidates when none are listed.
    pub axes: Vec<(String, Vec<f64>)>,
    pub base: BotParams,
    /// The candidates, `c001` on: the listed ones, or drawn from the axes.
    pub candidates: Vec<BotCandidate>,
    pub kd_weight: f64,
    pub min_lower: f64,
    pub max_stuck_s: f64,
    pub aa_seeds: usize,
    pub stage_seeds: Vec<usize>,
    pub stage_keep: Vec<usize>,
    pub confirm_maps: Vec<String>,
    pub confirm_seeds: usize,
}

/// One tuning to try.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BotCandidate {
    /// `c001`: its directory and arm name (`aa` for the A/A stage).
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
            Method::Grid
        }),
        None => Method::Grid,
    };
    if method == Method::Coordinate {
        problems.push(
            "method = \"coordinate\": replaced by the staged search; list `[[candidates]]`".into(),
        );
    }
    if config.rounds.is_some() {
        problems.push("rounds: a bot sweep runs stage_seeds / stage_keep stages".into());
    }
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
    if axes.is_empty() && config.candidates.is_empty() {
        problems.push(
            "candidates: list at least one ([[candidates]]), or name at least one bot field in axes"
                .into(),
        );
    }
    let bot_base = config.bot_base.clone().unwrap_or_default();
    problems.extend(bot_base.problems("bot_base"));
    for (i, c) in config.candidates.iter().enumerate() {
        problems.extend(c.problems(&format!("candidates[{i}]")));
        if key(c).is_empty() {
            problems.push(format!("candidates[{i}]: sets no swept bot field"));
        }
    }
    if config.candidates.len() > MAX_CANDIDATES {
        problems.push(format!(
            "{} candidates: at most {MAX_CANDIDATES}",
            config.candidates.len()
        ));
    }
    if config.candidates.is_empty() {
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
                Some(0) | None => {
                    problems.push("method = \"random\" needs samples (1 or more)".into())
                }
                Some(n) if n > MAX_CANDIDATES => {
                    problems.push(format!("samples = {n}: at most {MAX_CANDIDATES}"))
                }
                Some(_) => {}
            },
            Method::Coordinate => {}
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
    let max_stuck_s = config.max_stuck_regression_s.unwrap_or(MAX_STUCK_REGRESSION_S);
    if !(max_stuck_s.is_finite() && max_stuck_s >= 0.0) {
        problems.push(format!("max_stuck_regression_s = {max_stuck_s}: 0 or more"));
    }
    let aa_seeds = config.aa_seeds.unwrap_or(AA_SEEDS);
    let confirm_seeds = config.confirm_seeds.unwrap_or(CONFIRM_SEEDS);
    let stage_seeds = if config.stage_seeds.is_empty() {
        STAGE_SEEDS.to_vec()
    } else {
        config.stage_seeds.clone()
    };
    let stage_keep = if config.stage_keep.is_empty() && config.stage_seeds.is_empty() {
        STAGE_KEEP.to_vec()
    } else {
        config.stage_keep.clone()
    };
    if stage_keep.len() != stage_seeds.len() {
        problems.push(format!(
            "stage_keep has {} entries, stage_seeds {}: one keep a stage",
            stage_keep.len(),
            stage_seeds.len()
        ));
    }
    for (name, n) in [("aa_seeds", aa_seeds), ("confirm_seeds", confirm_seeds)] {
        if n < 2 {
            problems.push(format!("{name} = {n}: at least 2 pairs for an interval"));
        }
    }
    for n in &stage_seeds {
        if *n < 2 {
            problems.push(format!("stage_seeds: {n} is under 2 pairs"));
        }
    }
    if stage_keep.contains(&0) {
        problems.push("stage_keep: each stage keeps at least 1".into());
    }
    if config.confirm_maps.is_empty() {
        problems.push("confirm_maps: name maps the search does not play".into());
    }
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    let mut s = BotSweep {
        out: base.join(&config.out),
        batch: base.join(&config.batch),
        method,
        axes,
        base: bot_base,
        candidates: Vec::new(),
        kd_weight,
        min_lower,
        max_stuck_s,
        aa_seeds,
        stage_seeds,
        stage_keep,
        confirm_maps: config.confirm_maps.clone(),
        confirm_seeds,
        config,
    };
    if s.config.candidates.is_empty() {
        s.candidates = match method {
            Method::Random => s.random(),
            _ => s.grid(),
        };
    } else {
        let mut out: Vec<BotCandidate> = Vec::new();
        let mut dupes = Vec::new();
        for (i, listed) in s.config.candidates.iter().enumerate() {
            // Each listed candidate lays its fields over `bot_base`.
            let p = &s.base.overlay(listed);
            if same_play(p, &s.base) {
                dupes.push(format!("candidates[{i}]: the baseline itself"));
            } else if out.iter().any(|c| same_play(&c.params, p)) {
                dupes.push(format!("candidates[{i}]: the same as an earlier one"));
            } else {
                out.push(s.candidate(out.len() + 1, p.clone()));
            }
        }
        if !dupes.is_empty() {
            return Err(dupes.join("\n"));
        }
        s.candidates = out;
    }
    if s.candidates.is_empty() {
        return Err("candidates: none differ from the baseline".into());
    }
    Ok(s)
}

/// Whole seeds a map for `pairs` (map, seed) pairs over `maps` maps.
pub fn per_map(pairs: usize, maps: usize) -> usize {
    pairs.div_ceil(maps.max(1)).max(1)
}

/// The seeds each stage plays, slices of one pool: no seed is in two.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeedPlan {
    pub aa: Vec<u64>,
    /// Stages 1..: `stages[0]` is stage 1.
    pub stages: Vec<Vec<u64>>,
    pub confirm: Vec<u64>,
}

/// Maps the confirmation may not share with the search.
pub fn check_confirm_maps(search: &[String], confirm: &[String]) -> Result<(), String> {
    let shared: Vec<&str> = confirm
        .iter()
        .filter(|m| search.contains(m))
        .map(String::as_str)
        .collect();
    if shared.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "confirm_maps: {} also in the batch's maps; the confirmation needs maps the search never plays",
            shared.join(", ")
        ))
    }
}

impl BotSweep {
    fn candidate(&self, n: usize, p: BotParams) -> BotCandidate {
        BotCandidate {
            id: format!("c{n:03}"),
            key: key(&p),
            params: p,
        }
    }

    /// Every combination of the axes' values over the base (the first axis
    /// slowest), without repeats and without the base itself.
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
        self.dedupe(combos)
    }

    /// `samples` draws over the base, each axis uniform between its least
    /// and most value, seeded by `seed`.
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
        self.dedupe(draws)
    }

    fn dedupe(&self, all: Vec<BotParams>) -> Vec<BotCandidate> {
        let mut out: Vec<BotCandidate> = Vec::new();
        for p in all {
            if !same_play(&p, &self.base) && out.iter().all(|c| !same_play(&c.params, &p)) {
                let n = out.len() + 1;
                out.push(self.candidate(n, p));
            }
        }
        out
    }

    /// Search stages (not counting the A/A and the confirmation).
    pub fn stages(&self) -> usize {
        self.stage_seeds.len()
    }

    /// The A/A stage's candidate: the baseline under another arm name.
    pub fn aa_candidate(&self) -> BotCandidate {
        BotCandidate {
            id: AA_ID.into(),
            key: String::new(),
            params: self.base.clone(),
        }
    }

    /// One pool drawn up front from `seed`, cut into the A/A's, each
    /// stage's and the confirmation's slices in that order. `search_maps`
    /// is how many maps the batch plays.
    pub fn seed_plan(&self, search_maps: usize) -> SeedPlan {
        let aa_k = per_map(self.aa_seeds, search_maps);
        let ks: Vec<usize> = self
            .stage_seeds
            .iter()
            .map(|n| per_map(*n, search_maps))
            .collect();
        let c_k = per_map(self.confirm_seeds, self.confirm_maps.len());
        let total = aa_k + ks.iter().sum::<usize>() + c_k;
        let pool = crate::sweep::seed_pool(self.config.seed, total);
        let mut at = 0;
        let mut take = |k: usize| {
            let v = pool[at..at + k].to_vec();
            at += k;
            v
        };
        SeedPlan {
            aa: take(aa_k),
            stages: ks.into_iter().map(&mut take).collect(),
            confirm: take(c_k),
        }
    }

    /// Matches the whole sweep plays at most (both legs, no retries) with
    /// `search_maps` maps and `runs_per_pair` match pairs per (map, seed)
    /// (more than 1 when the batch lists several skills).
    pub fn planned_matches(&self, search_maps: usize, runs_per_pair: usize) -> usize {
        let plan = self.seed_plan(search_maps);
        let legs = 2 * runs_per_pair;
        let mut n = plan.aa.len() * search_maps * legs;
        let mut alive = self.candidates.len();
        for (i, seeds) in plan.stages.iter().enumerate() {
            n += alive * seeds.len() * search_maps * legs;
            alive = alive.min(self.stage_keep[i]);
        }
        n + plan.confirm.len() * self.confirm_maps.len() * legs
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

/// Grenades and shots a minute a bot plays alive, for one arm.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArmDiag {
    pub grenades_per_min: f64,
    pub shots_per_min: f64,
}

/// Diagnostics of the candidate and the baseline: not in the score. (The
/// reports carry no distance travelled, so there is no movement figure.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Diag {
    pub cand: ArmDiag,
    pub base: ArmDiag,
}

/// A candidate's result against the baseline.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BotScore {
    pub id: String,
    pub key: String,
    pub params: BotParams,
    /// Runs in the comparison (both legs).
    pub runs: usize,
    /// Complete (map, seed) pairs, and how many were planned.
    pub pairs: usize,
    pub planned: usize,
    /// The candidate's mean win rate over the pairs (a draw is a half).
    pub win: f64,
    /// Its K/D less the baseline's, mean over the legs.
    pub kd_diff: f64,
    /// The pairs' mean composite score `win - 0.5 + kd_weight * kd_diff`.
    pub score: f64,
    /// The pairs' sample standard deviation.
    pub sd: f64,
    /// The score's 95% interval (`t * sd / sqrt(pairs)`); `None` under two pairs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lower: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upper: Option<f64>,
    /// Stuck seconds a bot: the candidate's and the baseline's mean.
    pub stuck_s: f64,
    pub stuck_base: f64,
    /// The paired difference (candidate less baseline) and its upper bound;
    /// `None` when a pair has no `stuck_s`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck_diff: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck_diff_upper: Option<f64>,
    /// Runs whose report had no nav mesh.
    #[serde(default)]
    pub nav_missing: usize,
    #[serde(default)]
    pub diag: Diag,
    /// Why it cannot go on: a planned pair is missing, a nav mesh is
    /// missing, or stuck may have regressed past the limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejected: Option<String>,
    /// 1 the best of the stage; `None` for the rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<usize>,
}

/// One match leg of a candidate against the baseline.
struct Leg {
    score: f64,
    win: f64,
    kd_diff: f64,
    stuck: Option<f64>,
    stuck_c: f64,
    stuck_b: f64,
    /// Per bot: grenades, shots, seconds alive; candidate then baseline.
    c: [f64; 3],
    b: [f64; 3],
}

/// The pair key of a run: its id without the second leg's suffix.
pub fn pair_key(run: &str) -> &str {
    run.strip_suffix(SWAPPED).unwrap_or(run)
}

/// The complete pairs of candidate `cand` against `base` in `cmp`:
/// `(pair, its two legs)`, in key order. A pair lacks a leg when a run of
/// it has no report, or no win, or no K/D for either arm.
fn pair_legs<'a>(
    cmp: &'a Comparison,
    cand: &str,
    kd_weight: f64,
) -> Vec<(&'a str, Vec<Leg>)> {
    let mut runs: BTreeMap<&str, [Option<&crate::compare::ArmSample>; 2]> = BTreeMap::new();
    for s in &cmp.samples {
        let e = runs.entry(s.run.as_str()).or_default();
        if s.arm == BASE_ARM {
            e[0] = Some(s);
        } else if s.arm == cand {
            e[1] = Some(s);
        }
    }
    let mut pairs: BTreeMap<&str, Vec<Leg>> = BTreeMap::new();
    for (run, [b, c]) in runs {
        let (Some(b), Some(c)) = (b, c) else { continue };
        let (Some(&win), Some(&kd_c), Some(&kd_b)) =
            (c.values.get("win"), c.values.get("kd"), b.values.get("kd"))
        else {
            continue;
        };
        let get = |s: &crate::compare::ArmSample, k: &str| s.values.get(k).copied();
        let stuck_c = get(c, "stuck_s");
        let stuck_b = get(b, "stuck_s");
        let kd_diff = kd_c - kd_b;
        let tri = |s: &crate::compare::ArmSample| {
            [
                get(s, "grenades").unwrap_or(0.0),
                get(s, "shots").unwrap_or(0.0),
                get(s, "alive_s").unwrap_or(0.0),
            ]
        };
        pairs.entry(pair_key(run)).or_default().push(Leg {
            score: win - 0.5 + kd_weight * kd_diff,
            win,
            kd_diff,
            stuck: stuck_c.zip(stuck_b).map(|(c, b)| c - b),
            stuck_c: stuck_c.unwrap_or(0.0),
            stuck_b: stuck_b.unwrap_or(0.0),
            c: tri(c),
            b: tri(b),
        });
    }
    pairs.into_iter().filter(|(_, l)| l.len() == 2).collect()
}

fn mean(xs: impl Iterator<Item = f64>) -> f64 {
    let v: Vec<f64> = xs.collect();
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f64>() / v.len() as f64
    }
}

/// The paired composite scores of `cand` (one per complete pair: the mean
/// of its two legs), and the interval over them.
pub fn pair_scores(cmp: &Comparison, cand: &str, kd_weight: f64) -> Vec<f64> {
    pair_legs(cmp, cand, kd_weight)
        .iter()
        .map(|(_, l)| mean(l.iter().map(|g| g.score)))
        .collect()
}

/// Candidate `c`'s score from its batch's comparison (arm A `base`, arm B
/// `c`): `planned` pairs were asked for. `None` when the comparison lacks
/// the arms or has no complete pair.
pub fn score(
    c: &BotCandidate,
    kd_weight: f64,
    max_stuck_s: f64,
    planned: usize,
    cmp: &Comparison,
) -> Option<BotScore> {
    if cmp.arms.len() < 2 || cmp.arms[0] != BASE_ARM || cmp.arms[1] != c.id {
        return None;
    }
    let pairs = pair_legs(cmp, &c.id, kd_weight);
    if pairs.is_empty() {
        return None;
    }
    let legs: Vec<&Leg> = pairs.iter().flat_map(|(_, l)| l.iter()).collect();
    let xs: Vec<f64> = pairs
        .iter()
        .map(|(_, l)| mean(l.iter().map(|g| g.score)))
        .collect();
    let p = Paired::of(&xs);
    // The stuck check wants every pair to have the metric.
    let stuck_pairs: Vec<f64> = pairs
        .iter()
        .filter_map(|(_, l)| {
            l.iter()
                .map(|g| g.stuck)
                .collect::<Option<Vec<f64>>>()
                .map(|v| v.iter().sum::<f64>() / v.len() as f64)
        })
        .collect();
    let stuck_complete = stuck_pairs.len() == pairs.len();
    let sp = Paired::of(&stuck_pairs);
    let stuck_upper = if stuck_complete { sp.upper() } else { None };
    let pooled = |f: &dyn Fn(&Leg) -> [f64; 3]| {
        let (g, sh, alive) = legs
            .iter()
            .map(|l| f(l))
            .fold((0.0, 0.0, 0.0), |a, v| (a.0 + v[0], a.1 + v[1], a.2 + v[2]));
        let per_min = |x: f64| if alive > 0.0 { x / alive * 60.0 } else { 0.0 };
        ArmDiag {
            grenades_per_min: per_min(g),
            shots_per_min: per_min(sh),
        }
    };
    let nav_missing = cmp.nav_missing.len();
    let rejected = if planned > 0 && pairs.len() < planned {
        Some(format!("incomplete: {} of {planned} planned pairs", pairs.len()))
    } else if nav_missing > 0 {
        Some(format!("nav mesh missing in {nav_missing} runs"))
    } else if !stuck_complete {
        Some("stuck_s missing from a pair".to_string())
    } else {
        match stuck_upper {
            None => Some("too few pairs to bound the stuck regression".to_string()),
            Some(u) if u > max_stuck_s => Some(format!(
                "stuck regression upper bound {u:.2}s over the limit {max_stuck_s:.2}s"
            )),
            Some(_) => None,
        }
    };
    Some(BotScore {
        id: c.id.clone(),
        key: c.key.clone(),
        params: c.params.clone(),
        runs: cmp.runs,
        pairs: pairs.len(),
        planned,
        win: mean(legs.iter().map(|l| l.win)),
        kd_diff: mean(legs.iter().map(|l| l.kd_diff)),
        score: p.mean,
        sd: p.sd,
        lower: p.lower(),
        upper: p.upper(),
        stuck_s: mean(legs.iter().map(|l| l.stuck_c)),
        stuck_base: mean(legs.iter().map(|l| l.stuck_b)),
        stuck_diff: stuck_complete.then_some(sp.mean),
        stuck_diff_upper: stuck_upper,
        nav_missing,
        diag: Diag {
            cand: pooled(&|l| l.c),
            base: pooled(&|l| l.b),
        },
        rejected,
        rank: None,
    })
}

/// The stage 0 verdict: the baseline against itself must be level.
/// `Err` says why the run cannot trust any later score.
pub fn aa_check(aa: &BotScore) -> Result<(), String> {
    if aa.nav_missing > 0 {
        return Err(format!("A/A: nav mesh missing in {} runs", aa.nav_missing));
    }
    if aa.planned > 0 && aa.pairs < aa.planned {
        return Err(format!("A/A: {} of {} planned pairs played", aa.pairs, aa.planned));
    }
    let (Some(lo), Some(hi)) = (aa.lower, aa.upper) else {
        return Err(format!("A/A: {} pairs: too few for an interval", aa.pairs));
    };
    if lo > 0.0 || hi < 0.0 {
        return Err(format!(
            "A/A: the baseline against itself scored {:+.3} ({lo:+.3} to {hi:+.3}), an interval that excludes 0: the harness is biased",
            aa.score
        ));
    }
    Ok(())
}

/// Whether the finalist's confirmation promotes it: not rejected (pairs,
/// nav, stuck guard) and a lower bound over `min_lower`.
pub fn promotion(confirm: &BotScore, min_lower: f64) -> Result<(), String> {
    if let Some(why) = &confirm.rejected {
        return Err(format!("confirmation rejected: {why}"));
    }
    match confirm.lower {
        None => Err("confirmation has no interval".into()),
        Some(l) if l > min_lower => Ok(()),
        Some(l) => Err(format!(
            "confirmation lower bound {l:+.3} is not over {min_lower:+.3}"
        )),
    }
}

fn order(a: &BotScore, b: &BotScore) -> std::cmp::Ordering {
    b.score
        .total_cmp(&a.score)
        .then(
            b.lower
                .unwrap_or(f64::NEG_INFINITY)
                .total_cmp(&a.lower.unwrap_or(f64::NEG_INFINITY)),
        )
        .then(a.id.cmp(&b.id))
}

/// Orders `scored` best first by paired mean and numbers the ranks: the
/// accepted, then the rejected (unranked, by id).
pub fn rank(scored: &mut [BotScore]) {
    scored.sort_by(|a, b| {
        a.rejected
            .is_some()
            .cmp(&b.rejected.is_some())
            .then_with(|| order(a, b))
    });
    let mut n = 0;
    for s in scored.iter_mut() {
        s.rank = s.rejected.is_none().then(|| {
            n += 1;
            n
        });
    }
}

/// The ids a stage keeps: the best `keep` accepted by paired mean.
pub fn kept(scored: &[BotScore], keep: usize) -> Vec<String> {
    let mut ok: Vec<&BotScore> = scored.iter().filter(|s| s.rejected.is_none()).collect();
    ok.sort_by(|a, b| order(a, b));
    ok.into_iter().take(keep).map(|s| s.id.clone()).collect()
}

/// One stage of a sweep: 0 the A/A, 1.. the search.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Round {
    pub round: usize,
    pub seeds: Vec<u64>,
    /// The baseline this stage's candidates played against.
    pub base_key: String,
    pub base: BotParams,
    /// The candidate that led the stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winner: Option<String>,
    /// The ids the stage passed on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<String>,
    /// Ranked, best first.
    pub candidates: Vec<BotScore>,
    /// Candidates whose batch gave no comparison.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

/// The finalist against the original baseline on the confirmation maps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Confirmation {
    pub maps: Vec<String>,
    pub seeds: Vec<u64>,
    pub score: BotScore,
    pub promoted: bool,
    /// Why not, or what passed.
    pub reason: String,
}

/// `sweep.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BotResult {
    pub format: String,
    pub objective: String,
    pub kd_weight: f64,
    pub min_lower: f64,
    pub max_stuck_regression_s: f64,
    /// What the sweep started from.
    pub start: BotParams,
    /// What `best-params.toml` holds: the promoted finalist, else the
    /// original baseline.
    pub best: BotParams,
    pub best_key: String,
    /// Whether the confirmation promoted the finalist.
    pub promoted: bool,
    /// Why nothing was promoted, when nothing was.
    #[serde(default)]
    pub reason: String,
    /// Matches planned, both legs, before any retry.
    #[serde(default)]
    pub planned_matches: usize,
    pub rounds: Vec<Round>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmation: Option<Confirmation>,
}

impl BotResult {
    /// `finalist`: the stage 3 survivor's params, promoted only when the
    /// `confirmation` says so; `reason` is used when there is none.
    pub fn new(
        s: &BotSweep,
        rounds: Vec<Round>,
        confirmation: Option<Confirmation>,
        finalist: Option<BotParams>,
        reason: Option<String>,
        planned_matches: usize,
    ) -> Self {
        let promoted = confirmation.as_ref().is_some_and(|c| c.promoted);
        let best = match (&finalist, promoted) {
            (Some(f), true) => f.clone(),
            _ => s.base.clone(),
        };
        let reason = if promoted {
            String::new()
        } else {
            confirmation
                .as_ref()
                .map(|c| c.reason.clone())
                .or(reason)
                .unwrap_or_else(|| "no finalist".into())
        };
        BotResult {
            format: FORMAT.into(),
            objective: "win_kd".into(),
            kd_weight: s.kd_weight,
            min_lower: s.min_lower,
            max_stuck_regression_s: s.max_stuck_s,
            start: s.base.clone(),
            best_key: key(&best),
            best,
            promoted,
            reason,
            planned_matches,
            rounds,
            confirmation,
        }
    }
}

/// The params to paste or pass as `params = `: a `BotParams` TOML.
pub fn params_toml(p: &BotParams) -> Result<String, String> {
    toml::to_string(p).map_err(|e| e.to_string())
}

fn opt(v: Option<f64>) -> String {
    v.map_or(String::new(), |x| format!("{x:.4}"))
}

/// `sweep.csv`: a row a candidate of every stage, with every swept field.
pub fn csv(r: &BotResult) -> String {
    let mut out = String::from(
        "stage,rank,id,pairs,planned,win,kd_diff,score,lower,upper,stuck_s,stuck_base,stuck_diff_upper,grenades_pm,grenades_pm_base,shots_pm,shots_pm_base,rejected",
    );
    for f in BOT_FIELDS {
        out.push(',');
        out.push_str(f.name);
    }
    out.push('\n');
    for round in &r.rounds {
        for s in &round.candidates {
            let _ = write!(
                out,
                "{},{},{},{},{},{:.4},{:.4},{:.4},{},{},{:.3},{:.3},{},{:.3},{:.3},{:.2},{:.2},{}",
                round.round,
                s.rank.map_or(String::new(), |r| r.to_string()),
                s.id,
                s.pairs,
                s.planned,
                s.win,
                s.kd_diff,
                s.score,
                opt(s.lower),
                opt(s.upper),
                s.stuck_s,
                s.stuck_base,
                opt(s.stuck_diff_upper),
                s.diag.cand.grenades_per_min,
                s.diag.base.grenades_per_min,
                s.diag.cand.shots_per_min,
                s.diag.base.shots_per_min,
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

/// `sweep.md`: each stage's `top` best, the confirmation, what was written.
pub fn markdown(r: &BotResult, top: usize) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Bot parameter sweep (staged, win_kd, kd weight {})\n",
        r.kd_weight
    );
    for round in &r.rounds {
        let _ = writeln!(
            out,
            "## {} (seeds {:?})\n",
            if round.round == 0 { "Stage 0, A/A".to_string() } else { format!("Stage {}", round.round) },
            round.seeds,
        );
        out.push_str("| rank | id | pairs | win | score | lower | upper | stuck diff up | gren/min | shots/min | tuning |\n|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---|\n");
        for s in round.candidates.iter().take(top) {
            let _ = writeln!(
                out,
                "| {} | {} | {}/{} | {:.3} | {:+.3} | {} | {} | {} | {:.1} v {:.1} | {:.0} v {:.0} | {}{} |",
                s.rank.map_or("-".to_string(), |r| r.to_string()),
                s.id,
                s.pairs,
                s.planned,
                s.win,
                s.score,
                s.lower.map_or("-".to_string(), |l| format!("{l:+.3}")),
                s.upper.map_or("-".to_string(), |l| format!("{l:+.3}")),
                s.stuck_diff_upper.map_or("-".to_string(), |l| format!("{l:+.2}")),
                s.diag.cand.grenades_per_min,
                s.diag.base.grenades_per_min,
                s.diag.cand.shots_per_min,
                s.diag.base.shots_per_min,
                s.key,
                s.rejected.as_ref().map_or(String::new(), |why| format!(" (rejected: {why})")),
            );
        }
        if !round.missing.is_empty() {
            let _ = writeln!(out, "\nNo result: {}", round.missing.join(", "));
        }
        if !round.kept.is_empty() {
            let _ = writeln!(out, "\nKept: {}.\n", round.kept.join(", "));
        } else {
            out.push('\n');
        }
    }
    if let Some(h) = &r.confirmation {
        let _ = writeln!(
            out,
            "## Confirmation ({}, seeds {:?})\n\n{} against the original baseline: pairs {}/{}, win {:.3}, score {:+.3}, lower {}: {}.\n",
            h.maps.join(", "),
            h.seeds,
            h.score.key,
            h.score.pairs,
            h.score.planned,
            h.score.win,
            h.score.score,
            h.score.lower.map_or("-".to_string(), |l| format!("{l:+.3}")),
            if h.promoted { "promoted".to_string() } else { format!("not promoted ({})", h.reason) },
        );
    }
    if r.promoted {
        let _ = writeln!(out, "Best (promoted): {}\n", r.best_key);
    } else {
        let _ = writeln!(
            out,
            "Not promoted: {}. best-params.toml is the original baseline ({}).\n",
            r.reason,
            if r.best_key.is_empty() { "the batch's arm A" } else { &r.best_key }
        );
    }
    out
}

/// Candidate directories by id, for the CLI's batch files: `stages/s<n>/<id>`.
pub fn dir_of(out: &Path, stage: usize, id: &str) -> PathBuf {
    out.join("stages").join(format!("s{stage}")).join(id)
}

#[cfg(test)]
mod tests;
