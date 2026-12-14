//! A/B comparison of a batch's reports (docs/live/sim-bench/sim.md §7).
//!
//! Each run gives one sample per arm: the mean over that arm's bots in the
//! run (per bot, so 2 v 2 and 1 v 1 compare). Per arm: the mean and the
//! standard deviation over runs. Between arms: B - A with a Welch 95%
//! interval.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::metrics::{Report, Winner};

/// The metrics compared, in table order. From `ttk_s` on they are there
/// when the reports have them: the time to kill (seconds), the aim motion
/// (the mean error in radians, the flick overshoot ratio, the settle time
/// in seconds, the stick travel a tick and its reversals a second;
/// docs/live/sim-bench/sim.md §6), and the superbounce practice's (a bot's tries,
/// its bounce rate, primes, chain bounces, mean and best launch height in
/// world units, Bounced deaths, and seconds to its first bounce;
/// docs/live/sim-bench/sim.md, "Bounce practice").
pub const METRICS: [&str; 24] = [
    "kills",
    "deaths",
    "kd",
    "accuracy",
    "damage_dealt",
    "score",
    "stuck_s",
    "grenades",
    "objective_ticks",
    "win",
    "ttk_s",
    "aim_error",
    "overshoot",
    "settle_s",
    "jitter",
    "reversals",
    "attempts",
    "bounce_rate",
    "primes",
    "chain_bounces",
    "launch_mean",
    "launch_best",
    "bounced_deaths",
    "first_bounce_s",
];

/// The superbounce practice's metrics of one arm in one run: per bot
/// means of the counts, the pooled rate and launches.
fn bounce_values(r: &Report, arm: &str, v: &mut BTreeMap<String, f64>) {
    let Some(b) = &r.bounce else { return };
    let lines: Vec<&crate::bounce::PlayerBounce> = b
        .players
        .iter()
        .filter(|p| p.arm.as_deref() == Some(arm))
        .collect();
    if lines.is_empty() {
        return;
    }
    let n = lines.len() as f64;
    let pooled = crate::bounce::pool(lines.iter().map(|p| &p.stats));
    v.insert("attempts".into(), pooled.attempts as f64 / n);
    v.insert("bounce_rate".into(), pooled.bounce_rate);
    v.insert("primes".into(), pooled.primes as f64 / n);
    v.insert("chain_bounces".into(), pooled.chain_bounces as f64 / n);
    v.insert("bounced_deaths".into(), pooled.bounced_deaths as f64 / n);
    if let Some(l) = pooled.launch {
        v.insert("launch_mean".into(), l.mean);
        v.insert("launch_best".into(), l.best);
    }
    let firsts: Vec<f64> = lines
        .iter()
        .filter_map(|p| p.first_bounce_ticks)
        .map(|t| t as f64 / 30.0)
        .collect();
    if !firsts.is_empty() {
        v.insert(
            "first_bounce_s".into(),
            firsts.iter().sum::<f64>() / firsts.len() as f64,
        );
    }
}

/// One arm's numbers in one run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArmSample {
    pub run: String,
    pub arm: String,
    pub bots: usize,
    pub values: BTreeMap<String, f64>,
}

/// What a report's arms did. Players with no arm (no batch, or not our
/// bots) are left out.
pub fn samples(run: &str, r: &Report) -> Vec<ArmSample> {
    let mut by_arm: BTreeMap<String, Vec<&crate::metrics::PlayerReport>> = BTreeMap::new();
    for p in &r.players {
        if let Some(a) = &p.arm {
            by_arm.entry(a.clone()).or_default().push(p);
        }
    }
    let versus = by_arm.len() >= 2;
    let winner_arm: Option<String> = match &r.result.winner {
        Some(Winner::Player(i)) => r.player(*i).and_then(|p| p.arm.clone()),
        Some(Winner::Team(t)) => {
            let arms: Vec<&String> = r
                .players
                .iter()
                .filter(|p| p.team == Some(*t))
                .filter_map(|p| p.arm.as_ref())
                .collect();
            match arms.first() {
                Some(a) if arms.iter().all(|b| b == a) => Some((*a).clone()),
                _ => None,
            }
        }
        None => None,
    };
    by_arm
        .into_iter()
        .map(|(arm, ps)| {
            let n = ps.len() as f64;
            let mean = |f: &dyn Fn(&crate::metrics::PlayerReport) -> f64| {
                ps.iter().map(|p| f(p)).sum::<f64>() / n
            };
            let shots: u64 = ps.iter().map(|p| p.shots).sum();
            let hits: u64 = ps.iter().map(|p| p.hits).sum();
            let kills: f64 = ps.iter().map(|p| f64::from(p.kills)).sum();
            let deaths: f64 = ps.iter().map(|p| f64::from(p.deaths)).sum();
            let mut v = BTreeMap::new();
            v.insert("kills".into(), mean(&|p| f64::from(p.kills)));
            v.insert("deaths".into(), mean(&|p| f64::from(p.deaths)));
            v.insert("kd".into(), kills / deaths.max(1.0));
            v.insert(
                "accuracy".into(),
                if shots > 0 {
                    hits as f64 / shots as f64
                } else {
                    0.0
                },
            );
            v.insert("damage_dealt".into(), mean(&|p| p.damage_dealt));
            v.insert("score".into(), mean(&|p| f64::from(p.score)));
            v.insert("stuck_s".into(), mean(&|p| p.stuck_ticks as f64 / 30.0));
            v.insert("grenades".into(), mean(&|p| p.grenades as f64));
            // Diagnostics, not in METRICS: shots and alive seconds a bot.
            v.insert("shots".into(), mean(&|p| p.shots as f64));
            v.insert("alive_s".into(), mean(&|p| p.alive_ticks as f64 / 30.0));
            v.insert(
                "objective_ticks".into(),
                mean(&|p| p.objective_ticks as f64),
            );
            // Each of these is a mean over what it counts (kills with a
            // time, tracked views, flicks), pooled over the arm's bots.
            let mut pooled =
                |name: &str, f: &dyn Fn(&crate::metrics::PlayerReport) -> (f64, f64)| {
                    let (sum, n) = ps
                        .iter()
                        .map(|p| f(p))
                        .fold((0.0, 0.0), |a, b| (a.0 + b.0 * b.1, a.1 + b.1));
                    if n > 0.0 {
                        v.insert(name.into(), sum / n);
                    }
                };
            pooled("ttk_s", &|p| (p.ttk_ticks / 30.0, p.ttk_kills as f64));
            let aim = |p: &crate::metrics::PlayerReport,
                       f: &dyn Fn(&crate::metrics::AimReport) -> (f64, u64)| {
                p.aim.as_ref().map_or((0.0, 0.0), |a| {
                    let (value, n) = f(a);
                    (value, n as f64)
                })
            };
            pooled("aim_error", &|p| {
                aim(p, &|a| (a.mean_error, a.tracked_ticks))
            });
            pooled("overshoot", &|p| aim(p, &|a| (a.overshoot_ratio, a.flicks)));
            pooled("settle_s", &|p| {
                aim(p, &|a| (a.settle_ticks / 30.0, a.settled))
            });
            pooled("jitter", &|p| {
                aim(p, &|a| (a.stick_jitter, a.tracked_ticks))
            });
            pooled("reversals", &|p| {
                aim(p, &|a| (a.reversals_per_s, a.tracked_ticks))
            });
            // A win means something only when both arms played the match.
            if versus {
                let w = match &winner_arm {
                    Some(a) if *a == arm => 1.0,
                    Some(_) => 0.0,
                    None => 0.5,
                };
                v.insert("win".into(), w);
            }
            bounce_values(r, &arm, &mut v);
            ArmSample {
                run: run.into(),
                arm,
                bots: ps.len(),
                values: v,
            }
        })
        .collect()
}

/// Mean, standard deviation and count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stat {
    pub n: usize,
    pub mean: f64,
    pub sd: f64,
}

impl Stat {
    pub fn of(xs: &[f64]) -> Stat {
        let n = xs.len();
        if n == 0 {
            return Stat::default();
        }
        let mean = xs.iter().sum::<f64>() / n as f64;
        let sd = if n > 1 {
            (xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt()
        } else {
            0.0
        };
        Stat { n, mean, sd }
    }
}

/// B - A for one metric.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Diff {
    pub diff: f64,
    /// The 95% interval's half width (Welch); `None` with fewer than two
    /// runs an arm.
    pub ci95: Option<f64>,
    /// The interval leaves out 0.
    pub significant: bool,
}

/// Two-sided 97.5% Student t quantiles for 1..=30 degrees of freedom.
const T975: [f64; 30] = [
    12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262, 2.228, 2.201, 2.179, 2.160,
    2.145, 2.131, 2.120, 2.110, 2.101, 2.093, 2.086, 2.080, 2.074, 2.069, 2.064, 2.060, 2.056,
    2.052, 2.048, 2.045, 2.042,
];

/// The two-sided 97.5% Student t quantile for `df` degrees of freedom.
pub fn t975(df: f64) -> f64 {
    if !df.is_finite() || df > 30.0 {
        return 1.96;
    }
    let i = (df.floor().max(1.0) as usize).min(30);
    T975[i - 1]
}

/// A mean over independent units (matched pairs) with its Student-t 95%
/// interval: `mean +- t * sd / sqrt(n)`. For arms that were played on the
/// same units, so the units, not the runs, are the sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Paired {
    pub n: usize,
    pub mean: f64,
    pub sd: f64,
    /// The interval's half width; `None` with fewer than two units.
    pub half: Option<f64>,
}

impl Paired {
    pub fn of(xs: &[f64]) -> Paired {
        let s = Stat::of(xs);
        let half = (s.n >= 2).then(|| t975((s.n - 1) as f64) * s.sd / (s.n as f64).sqrt());
        Paired {
            n: s.n,
            mean: s.mean,
            sd: s.sd,
            half,
        }
    }

    pub fn lower(&self) -> Option<f64> {
        self.half.map(|h| self.mean - h)
    }

    pub fn upper(&self) -> Option<f64> {
        self.half.map(|h| self.mean + h)
    }
}

/// Welch's difference of means, `b - a`.
pub fn welch(a: Stat, b: Stat) -> Diff {
    let diff = b.mean - a.mean;
    if a.n < 2 || b.n < 2 {
        return Diff {
            diff,
            ci95: None,
            significant: false,
        };
    }
    let va = a.sd * a.sd / a.n as f64;
    let vb = b.sd * b.sd / b.n as f64;
    let se2 = va + vb;
    if se2 == 0.0 {
        return Diff {
            diff,
            ci95: Some(0.0),
            significant: diff != 0.0,
        };
    }
    let df = se2 * se2 / (va * va / (a.n - 1) as f64 + vb * vb / (b.n - 1) as f64);
    let ci95 = t975(df) * se2.sqrt();
    Diff {
        diff,
        ci95: Some(ci95),
        significant: diff.abs() > ci95,
    }
}

/// A batch's comparison: `compare.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    pub runs: usize,
    /// Arm names, A first.
    pub arms: Vec<String>,
    /// Per arm, per metric.
    pub stats: BTreeMap<String, BTreeMap<String, Stat>>,
    /// Per metric, the second arm less the first (with two arms).
    pub diff: BTreeMap<String, Diff>,
    pub samples: Vec<ArmSample>,
    /// Runs with no report, or none that parsed.
    #[serde(default)]
    pub missing: Vec<String>,
    /// Runs whose report says the bots' nav mesh was not loaded.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nav_missing: Vec<String>,
    /// The same statistics over each skill's runs alone, when the runs
    /// are of more than one skill (a batch's `skills`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub by_skill: BTreeMap<String, SkillComparison>,
    /// The superbounce practice pooled over the runs, per arm, when the
    /// reports have it (docs/live/sim-bench/sim.md, "Bounce practice").
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bounce: BTreeMap<String, BounceArm>,
}

/// One arm's superbounce practice over a batch: every bot's counts added
/// up, over all its runs and per map.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BounceArm {
    /// Runs with a bounce block for the arm.
    pub runs: usize,
    pub totals: crate::bounce::Stats,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub by_map: BTreeMap<String, crate::bounce::Stats>,
}

/// Every arm's [`BounceArm`] over `reports`.
pub fn bounce_arms(reports: &[(String, Report)]) -> BTreeMap<String, BounceArm> {
    let mut per: BTreeMap<
        String,
        (
            usize,
            Vec<crate::bounce::Stats>,
            BTreeMap<String, Vec<crate::bounce::Stats>>,
        ),
    > = BTreeMap::new();
    for (_, r) in reports {
        let Some(b) = &r.bounce else { continue };
        let map = r.match_["map"].as_str().unwrap_or("?").to_string();
        let mut arms: BTreeMap<String, Vec<&crate::bounce::Stats>> = BTreeMap::new();
        for p in &b.players {
            arms.entry(p.arm.clone().unwrap_or_else(|| "-".into()))
                .or_default()
                .push(&p.stats);
        }
        for (arm, lines) in arms {
            let pooled = crate::bounce::pool(lines);
            let e = per.entry(arm).or_default();
            e.0 += 1;
            e.1.push(pooled.clone());
            e.2.entry(map.clone()).or_default().push(pooled);
        }
    }
    per.into_iter()
        .map(|(arm, (runs, all, by_map))| {
            (
                arm,
                BounceArm {
                    runs,
                    totals: crate::bounce::pool(&all),
                    by_map: by_map
                        .into_iter()
                        .map(|(m, v)| (m, crate::bounce::pool(&v)))
                        .collect(),
                },
            )
        })
        .collect()
}

/// The practice's table: an arm and a map a row, then the arm over every
/// map.
fn bounce_rows(out: &mut String, bounce: &BTreeMap<String, BounceArm>) {
    if bounce.is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "\nbounce practice (every bot, every run)\n{:<12}{:<14}{:>7}{:>9}{:>7}{:>8}{:>8}{:>13}{:>9}  why not (top 3)",
        "arm",
        "map",
        "tries",
        "bounced",
        "rate",
        "primes",
        "chains",
        "launch",
        "bounced",
    );
    let line = |out: &mut String, arm: &str, map: &str, s: &crate::bounce::Stats| {
        let launch = s.launch.map_or_else(
            || "-".to_string(),
            |l| format!("{:.2}/{:.2}", l.mean, l.best),
        );
        let mut why: Vec<(&String, &u64)> = s.why.iter().collect();
        why.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let why = why
            .iter()
            .take(3)
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            out,
            "{:<12}{:<14}{:>7}{:>9}{:>7.3}{:>8}{:>8}{:>13}{:>9}  {}",
            arm,
            map,
            s.attempts,
            s.bounced_tries,
            s.bounce_rate,
            s.primes,
            s.chain_bounces,
            launch,
            s.bounced_deaths,
            why
        );
    };
    for (arm, b) in bounce {
        for (map, s) in &b.by_map {
            line(out, arm, map, s);
        }
        line(out, arm, "(all)", &b.totals);
    }
    out.push_str("rate: tries with a chain bounce over tries; launch: mean/best height, touchdown to top (world units)\n");
}

/// One skill's runs of a comparison.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SkillComparison {
    pub runs: usize,
    pub stats: BTreeMap<String, BTreeMap<String, Stat>>,
    pub diff: BTreeMap<String, Diff>,
}

/// The skills in the order a table lists them.
const SKILLS: [&str; 4] = ["easy", "normal", "heroic", "legendary"];

/// The skill every bot of a report played at, if they all played at one.
fn skill_of(r: &Report) -> Option<&str> {
    let bots = r.match_["bot"].as_array()?;
    let first = bots.first()?["skill"].as_str()?;
    bots.iter()
        .all(|b| b["skill"].as_str() == Some(first))
        .then_some(first)
}

type ArmStats = BTreeMap<String, BTreeMap<String, Stat>>;

/// Per arm and metric over `samples`, and the second arm less the first.
fn summarise(names: &[String], samples: &[&ArmSample]) -> (ArmStats, BTreeMap<String, Diff>) {
    let mut stats = BTreeMap::new();
    for arm in names {
        let mut per = BTreeMap::new();
        for m in METRICS {
            let xs: Vec<f64> = samples
                .iter()
                .filter(|s| &s.arm == arm)
                .filter_map(|s| s.values.get(m).copied())
                .collect();
            if !xs.is_empty() {
                per.insert(m.to_string(), Stat::of(&xs));
            }
        }
        stats.insert(arm.clone(), per);
    }
    let mut diff = BTreeMap::new();
    if names.len() >= 2 {
        for m in METRICS {
            if let (Some(a), Some(b)) = (stats[&names[0]].get(m), stats[&names[1]].get(m)) {
                diff.insert(m.to_string(), welch(*a, *b));
            }
        }
    }
    (stats, diff)
}

/// Compares the reports of a batch, `(run id, report)`, with `arms` in
/// order (A first). Arms not named in `arms` follow in name order.
pub fn compare(arms: &[String], reports: &[(String, Report)], missing: Vec<String>) -> Comparison {
    let samples: Vec<ArmSample> = reports.iter().flat_map(|(id, r)| samples(id, r)).collect();
    let mut names: Vec<String> = arms.to_vec();
    for s in &samples {
        if !names.contains(&s.arm) {
            names.push(s.arm.clone());
        }
    }
    let all: Vec<&ArmSample> = samples.iter().collect();
    let (stats, diff) = summarise(&names, &all);
    let mut skills: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (id, r) in reports {
        if let Some(skill) = skill_of(r) {
            skills.entry(skill).or_default().push(id.as_str());
        }
    }
    let mut by_skill = BTreeMap::new();
    if skills.len() >= 2 {
        for (skill, ids) in skills {
            let of: Vec<&ArmSample> = samples
                .iter()
                .filter(|s| ids.contains(&s.run.as_str()))
                .collect();
            let (stats, diff) = summarise(&names, &of);
            by_skill.insert(
                skill.to_string(),
                SkillComparison {
                    runs: ids.len(),
                    stats,
                    diff,
                },
            );
        }
    }
    Comparison {
        runs: reports.len(),
        arms: names,
        stats,
        diff,
        samples,
        missing,
        nav_missing: reports
            .iter()
            .filter(|(_, r)| r.nav != "loaded")
            .map(|(id, _)| id.clone())
            .collect(),
        by_skill,
        bounce: bounce_arms(reports),
    }
}

/// A table's rows: one a metric, a column an arm, then B - A.
fn rows(out: &mut String, arms: &[String], stats: &ArmStats, diff: &BTreeMap<String, Diff>) {
    for m in METRICS {
        if !arms
            .iter()
            .any(|a| stats.get(a).is_some_and(|s| s.contains_key(m)))
        {
            continue;
        }
        let _ = write!(out, "{m:<14}");
        for a in arms {
            match stats.get(a).and_then(|s| s.get(m)) {
                Some(s) => {
                    let _ = write!(
                        out,
                        "{:>22}",
                        format!("{:.3} ± {:.3} (n={})", s.mean, s.sd, s.n)
                    );
                }
                None => {
                    let _ = write!(out, "{:>22}", "-");
                }
            }
        }
        if let Some(d) = diff.get(m) {
            let ci = d
                .ci95
                .map_or_else(|| "?".to_string(), |c| format!("{c:.3}"));
            let mark = if d.significant { " *" } else { "" };
            let _ = write!(out, "{:>26}", format!("{:+.3} ± {ci}{mark}", d.diff));
        }
        out.push('\n');
    }
}

impl Comparison {
    /// The text table: one row per metric, a column per arm, then B - A.
    pub fn table(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "{} runs", self.runs);
        if !self.missing.is_empty() {
            let _ = writeln!(out, "no report: {}", self.missing.join(", "));
        }
        let _ = write!(out, "{:<14}", "metric");
        for a in &self.arms {
            let _ = write!(out, "{:>22}", a);
        }
        if self.arms.len() >= 2 {
            let _ = write!(
                out,
                "{:>26}",
                format!("{} - {}", self.arms[1], self.arms[0])
            );
        }
        out.push('\n');
        rows(&mut out, &self.arms, &self.stats, &self.diff);
        let others = self
            .by_skill
            .keys()
            .map(String::as_str)
            .filter(|k| !SKILLS.contains(k));
        let listed = SKILLS.iter().copied().chain(others);
        for skill in listed {
            if let Some(part) = self.by_skill.get(skill) {
                let _ = writeln!(out, "\n{skill} ({} runs)", part.runs);
                rows(&mut out, &self.arms, &part.stats, &part.diff);
            }
        }
        if self.arms.len() >= 2 {
            out.push_str("± is the sd per arm, and the 95% interval (Welch) for the difference; * leaves out 0\n");
        }
        bounce_rows(&mut out, &self.bounce);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::{End, MatchResult, PlayerReport, Wall};

    fn bot(
        index: u8,
        arm: &str,
        team: i32,
        kills: i32,
        deaths: i32,
        shots: u64,
        hits: u64,
    ) -> PlayerReport {
        PlayerReport {
            index,
            name: format!("b{index}"),
            bot: true,
            arm: Some(arm.into()),
            team: Some(team),
            kills,
            deaths,
            score: kills,
            shots,
            hits,
            stuck_ticks: 60,
            ..PlayerReport::default()
        }
    }

    fn report(players: Vec<PlayerReport>, winner: Option<Winner>) -> Report {
        Report {
            format: crate::metrics::FORMAT.into(),
            match_: serde_json::Value::Null,
            result: MatchResult {
                end: End::GameOver,
                winner,
                teams: vec![],
            },
            ticks: 0,
            state_hashes_v1: Vec::new(),
            state_components_v1: None,
            state_digest_v1: None,
            game_seconds: 0.0,
            wall: Wall::default(),
            players,
            kills: vec![],
            nav: "loaded".into(),
            dispatch_per_tick: None,
            bounce: None,
            drops: None,
            bounces: None,
            firefight: None,
            rounds: Vec::new(),
            flat: None,
            guest_census: None,
            tick_phases: None,
            notes: vec![],
        }
    }

    #[test]
    fn stats() {
        let s = Stat::of(&[1.0, 2.0, 3.0, 4.0]);
        assert_eq!(s.n, 4);
        assert_eq!(s.mean, 2.5);
        assert!((s.sd - 1.290_994).abs() < 1e-5);
        assert_eq!(Stat::of(&[]), Stat::default());
        assert_eq!(Stat::of(&[5.0]).sd, 0.0);
    }

    #[test]
    fn welch_intervals() {
        let a = Stat::of(&[10.0, 11.0, 9.0, 10.0, 10.0]);
        let b = Stat::of(&[14.0, 15.0, 13.0, 14.0, 14.0]);
        let d = welch(a, b);
        assert_eq!(d.diff, 4.0);
        assert!(d.significant);
        let ci = d.ci95.unwrap();
        assert!(ci > 1.0 && ci < 1.1, "{ci}");
        let same = welch(a, a);
        assert!(!same.significant);
        let one = welch(Stat::of(&[1.0]), b);
        assert!(one.ci95.is_none() && !one.significant);
        assert_eq!(t975(1.0), 12.706);
        assert_eq!(t975(100.0), 1.96);
    }

    #[test]
    fn samples_per_arm() {
        let r = report(
            vec![
                bot(0, "base", 0, 4, 2, 100, 30),
                bot(1, "aggr", 1, 6, 4, 100, 20),
                bot(2, "base", 0, 2, 2, 100, 10),
                bot(3, "aggr", 1, 2, 4, 0, 0),
            ],
            Some(Winner::Team(1)),
        );
        let s = samples("r1", &r);
        assert_eq!(s.len(), 2);
        let base = s.iter().find(|s| s.arm == "base").unwrap();
        assert_eq!(base.bots, 2);
        assert_eq!(base.values["kills"], 3.0);
        assert_eq!(base.values["kd"], 1.5);
        assert_eq!(base.values["accuracy"], 0.2);
        assert_eq!(base.values["stuck_s"], 2.0);
        assert_eq!(base.values["win"], 0.0);
        let aggr = s.iter().find(|s| s.arm == "aggr").unwrap();
        assert_eq!(aggr.values["win"], 1.0);
        assert_eq!(aggr.values["kd"], 1.0);
    }

    #[test]
    fn ties_and_single_arms() {
        let tie = report(
            vec![bot(0, "a", 0, 1, 1, 0, 0), bot(1, "b", 1, 1, 1, 0, 0)],
            None,
        );
        assert!(samples("t", &tie).iter().all(|s| s.values["win"] == 0.5));
        // Separate mode: one arm a match, no win.
        let solo = report(
            vec![bot(0, "a", 0, 1, 0, 0, 0), bot(1, "a", 1, 0, 1, 0, 0)],
            Some(Winner::Player(0)),
        );
        let s = samples("s", &solo);
        assert_eq!(s.len(), 1);
        assert!(!s[0].values.contains_key("win"));
        // Not ours: no arm, no sample.
        let mut human = bot(0, "a", 0, 1, 0, 0, 0);
        human.arm = None;
        assert!(samples("h", &report(vec![human], None)).is_empty());
    }

    #[test]
    fn time_to_kill_and_aim_motion_pool_over_what_they_count() {
        use crate::metrics::AimReport;
        let mut a = bot(0, "code", 0, 4, 2, 100, 30);
        a.ttk_kills = 3;
        a.ttk_ticks = 60.0;
        a.aim = Some(AimReport {
            tracked_ticks: 300,
            mean_error: 0.10,
            flicks: 4,
            overshoot_ratio: 0.2,
            settled: 2,
            settle_ticks: 30.0,
            stick_jitter: 0.1,
            reversals_per_s: 2.0,
        });
        let mut b = bot(2, "code", 0, 1, 2, 100, 30);
        b.ttk_kills = 1;
        b.ttk_ticks = 20.0;
        b.aim = Some(AimReport {
            tracked_ticks: 100,
            mean_error: 0.02,
            flicks: 0,
            settled: 0,
            stick_jitter: 0.3,
            reversals_per_s: 6.0,
            ..AimReport::default()
        });
        // An arm with neither (an earlier report) has none of the rows.
        let old = bot(1, "net", 1, 2, 3, 50, 10);
        let s = samples("r", &report(vec![a, old, b], Some(Winner::Team(0))));
        let code = &s.iter().find(|s| s.arm == "code").unwrap().values;
        let near = |name: &str, want: f64| {
            assert!((code[name] - want).abs() < 1e-9, "{name}: {}", code[name]);
        };
        near("ttk_s", (3.0 * 2.0 + 1.0 * 20.0 / 30.0) / 4.0);
        near("aim_error", (300.0 * 0.10 + 100.0 * 0.02) / 400.0);
        near("overshoot", 0.2);
        near("settle_s", 1.0);
        near("jitter", (300.0 * 0.1 + 100.0 * 0.3) / 400.0);
        near("reversals", (300.0 * 2.0 + 100.0 * 6.0) / 400.0);
        let net = &s.iter().find(|s| s.arm == "net").unwrap().values;
        for name in [
            "ttk_s",
            "aim_error",
            "overshoot",
            "settle_s",
            "jitter",
            "reversals",
        ] {
            assert!(METRICS.contains(&name));
            assert!(!net.contains_key(name), "{name}");
        }
        assert_eq!(net["kills"], 2.0);
    }

    #[test]
    fn objective_ticks_are_a_per_bot_mean() {
        let mut a = bot(0, "code", 0, 1, 1, 1, 1);
        a.objective_ticks = 300;
        let r = report(vec![a, bot(2, "net", 1, 1, 1, 1, 1)], None);
        let s = samples("r", &r);
        assert_eq!(s[0].values["objective_ticks"], 300.0);
        assert_eq!(s[1].values["objective_ticks"], 0.0);
        assert!(METRICS.contains(&"objective_ticks"));
    }

    #[test]
    fn runs_of_several_skills_get_a_table_each() {
        let run = |skill: &str, kills: i32| {
            let mut r = report(
                vec![
                    bot(0, "code", 0, kills, 3, 10, 5),
                    bot(1, "net", 1, kills + 2, 3, 10, 5),
                ],
                Some(Winner::Player(1)),
            );
            r.match_ = serde_json::json!({"bot": [{"skill": skill}, {"skill": skill}]});
            r
        };
        let mut reports = Vec::new();
        for (skill, base) in [("easy", 1), ("legendary", 10)] {
            for i in 0..3 {
                reports.push((format!("{skill}-{i}"), run(skill, base + i)));
            }
        }
        let arms = ["code".to_string(), "net".to_string()];
        let c = compare(&arms, &reports, vec![]);
        assert_eq!(c.runs, 6);
        assert_eq!(c.stats["code"]["kills"].n, 6);
        assert_eq!(c.by_skill.len(), 2);
        let easy = &c.by_skill["easy"];
        assert_eq!(easy.runs, 3);
        assert_eq!(easy.stats["code"]["kills"].mean, 2.0);
        assert_eq!(easy.stats["net"]["kills"].mean, 4.0);
        assert_eq!(easy.diff["kills"].diff, 2.0);
        assert_eq!(c.by_skill["legendary"].stats["code"]["kills"].mean, 11.0);
        let t = c.table();
        let (easy_at, legendary_at) = (t.find("\neasy (3 runs)"), t.find("\nlegendary (3 runs)"));
        assert!(easy_at.is_some() && easy_at < legendary_at, "{t}");
        let back: Comparison = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.by_skill, c.by_skill);
        // One skill, a mixed lineup or no skills at all: the one table.
        let one = compare(&arms, &reports[..3], vec![]);
        assert!(one.by_skill.is_empty());
        assert!(!serde_json::to_string(&one).unwrap().contains("by_skill"));
        assert!(!one.table().contains("runs)"));
        let mut mixed = run("easy", 1);
        mixed.match_ = serde_json::json!({"bot": [{"skill": "easy"}, {"skill": "heroic"}]});
        assert_eq!(skill_of(&mixed), None);
        assert_eq!(skill_of(&run("heroic", 1)), Some("heroic"));
        assert_eq!(skill_of(&report(vec![], None)), None);
    }

    #[test]
    fn compares_runs() {
        let run = |k: i32| {
            report(
                vec![bot(0, "a", 0, k, 3, 10, 5), bot(1, "b", 1, k + 3, 3, 10, 5)],
                Some(Winner::Player(1)),
            )
        };
        let reports: Vec<(String, Report)> = (0..5).map(|i| (format!("r{i}"), run(i))).collect();
        let c = compare(&["a".into(), "b".into()], &reports, vec!["r9".into()]);
        assert_eq!(c.runs, 5);
        assert_eq!(c.arms, ["a", "b"]);
        assert_eq!(c.stats["a"]["kills"].n, 5);
        assert_eq!(c.diff["kills"].diff, 3.0);
        assert_eq!(c.diff["win"].diff, 1.0);
        let t = c.table();
        assert!(t.contains("5 runs"));
        assert!(t.contains("no report: r9"));
        assert!(t.contains("b - a"));
        assert!(t.contains("kills"));
        let back: Comparison = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.diff, c.diff);
    }

    #[test]
    fn the_bounce_practice_is_compared_per_arm_and_pooled_per_map() {
        use crate::bounce::{BounceReport, Launch, PlayerBounce, Stats};
        let line = |index: u8, arm: &str, attempts: u64, bounced: u64, h: f64| PlayerBounce {
            index,
            name: format!("b{index}"),
            arm: Some(arm.into()),
            first_bounce_ticks: (bounced > 0).then_some(300),
            stats: Stats {
                attempts,
                bounced_tries: bounced,
                chain_bounces: bounced,
                bounce_rate: bounced as f64 / attempts as f64,
                launch: (bounced > 0).then_some(Launch {
                    n: bounced,
                    best: h,
                    mean: h,
                }),
                why: [("missed".to_string(), attempts - bounced)].into(),
                ..Stats::default()
            },
            ..PlayerBounce::default()
        };
        let run = |map: &str, k: u64| {
            let mut r = report(
                vec![bot(0, "a", 0, 0, 0, 0, 0), bot(1, "b", 1, 0, 0, 0, 0)],
                None,
            );
            r.match_ = serde_json::json!({ "map": map });
            r.bounce = Some(BounceReport {
                format: crate::bounce::FORMAT.into(),
                players: vec![line(0, "a", 10, 1 + k % 2, 2.0), line(1, "b", 10, 5, 3.0)],
                ..BounceReport::default()
            });
            r
        };
        let reports: Vec<(String, Report)> = [("zanzibar", 0), ("zanzibar", 1), ("ascension", 2)]
            .iter()
            .map(|(m, k)| (format!("{m}-s{k}"), run(m, *k)))
            .collect();
        let c = compare(&["a".into(), "b".into()], &reports, vec![]);
        assert_eq!(c.stats["b"]["bounce_rate"].mean, 0.5);
        assert!(c.diff["bounce_rate"].diff > 0.3);
        assert_eq!(c.stats["a"]["first_bounce_s"].mean, 10.0);
        assert_eq!(c.stats["b"]["launch_best"].mean, 3.0);
        let a = &c.bounce["a"];
        assert_eq!(a.runs, 3);
        assert_eq!((a.totals.attempts, a.totals.bounced_tries), (30, 4));
        assert_eq!(a.by_map["zanzibar"].attempts, 20);
        assert_eq!(a.by_map["ascension"].bounced_tries, 1);
        let t = c.table();
        assert!(t.contains("bounce practice"), "{t}");
        assert!(
            t.contains("zanzibar") && t.contains("(all)") && t.contains("missed"),
            "{t}"
        );
        let back: Comparison = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.bounce, c.bounce);
    }
}
