//! The verdict on a batch's runs (docs/live/sim-bench/sim-parallel.md,
//! "Verdict"): the runs whose bots could not have played, from their
//! reports alone. A run is flagged when its nav mesh was `missing`, when a
//! bot was stuck for more than [`STUCK_SHARE`] of the match, or when a bot
//! neither killed, shot nor damaged anyone (the report has no distance; a
//! bot that went nowhere does none of these).
use crate::metrics::Report;

/// The share of the match's ticks a bot may be stuck before the run is
/// flagged.
pub const STUCK_SHARE: f64 = 0.20;

/// The game's tick rate, for a report with no tick count.
const TICK_HZ: f64 = 30.0;

/// One run's findings: its id and a line for each.
#[derive(Clone, Debug, PartialEq)]
pub struct Flag {
    pub run: String,
    pub why: Vec<String>,
}

/// The findings on one report, empty when the run is sound.
pub fn judge_one(report: &Report) -> Vec<String> {
    let mut why = Vec::new();
    if report.nav.trim().eq_ignore_ascii_case("missing") {
        why.push("nav missing".to_string());
    }
    let ticks = if report.ticks > 0 {
        report.ticks as f64
    } else {
        report.game_seconds * TICK_HZ
    };
    for p in report.players.iter().filter(|p| p.bot) {
        if ticks > 0.0 && p.stuck_ticks as f64 > ticks * STUCK_SHARE {
            why.push(format!(
                "{} stuck {:.0}% of the match",
                p.name,
                100.0 * p.stuck_ticks as f64 / ticks
            ));
        }
        if ticks > 0.0 && p.kills == 0 && p.shots == 0 && p.damage_dealt <= 0.0 {
            why.push(format!("{} did nothing (no kills, shots or damage)", p.name));
        }
    }
    why
}

/// The flagged runs among `reports` (id, report), in order.
pub fn judge(reports: &[(String, Report)]) -> Vec<Flag> {
    reports
        .iter()
        .filter_map(|(id, r)| {
            let why = judge_one(r);
            (!why.is_empty()).then(|| Flag { run: id.clone(), why })
        })
        .collect()
}

/// The verdict as text: one line when every run is sound, else a line for
/// each flagged run. `missing` runs (no report) are named too.
pub fn text(total: usize, flags: &[Flag], missing: &[String]) -> String {
    if flags.is_empty() && missing.is_empty() {
        return format!("verdict: ok, {total} runs sound\n");
    }
    let mut out = format!(
        "verdict: {} of {total} runs flagged, {} without a report\n",
        flags.len(),
        missing.len()
    );
    for f in flags {
        out.push_str(&format!("  {}: {}\n", f.run, f.why.join("; ")));
    }
    for m in missing {
        out.push_str(&format!("  {m}: no report\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::{End, MatchResult, PlayerReport, Wall};

    fn report(nav: &str, players: Vec<PlayerReport>) -> Report {
        Report {
            format: crate::metrics::FORMAT.into(),
            match_: serde_json::Value::Null,
            result: MatchResult { end: End::GameOver, winner: None, teams: vec![] },
            ticks: 3600,
            state_hashes_v1: Vec::new(),
            state_components_v1: None,
            state_digest_v1: None,
            game_seconds: 120.0,
            wall: Wall::default(),
            players,
            kills: vec![],
            nav: nav.into(),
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

    fn bot(name: &str, kills: i32, stuck: u64) -> PlayerReport {
        PlayerReport { name: name.into(), bot: true, kills, shots: 10, stuck_ticks: stuck, ..PlayerReport::default() }
    }

    #[test]
    fn a_sound_run_is_not_flagged() {
        assert!(judge_one(&report("loaded", vec![bot("a", 2, 100), bot("b", 0, 0)])).is_empty());
    }

    #[test]
    fn missing_nav_stuck_bots_and_idle_bots_are_flagged() {
        let idle = PlayerReport { name: "idle".into(), bot: true, ..PlayerReport::default() };
        let reports = vec![
            ("ok".to_string(), report("loaded", vec![bot("a", 1, 0)])),
            ("nav".to_string(), report("missing", vec![bot("a", 1, 0)])),
            ("stuck".to_string(), report("loaded", vec![bot("a", 1, 721)])),
            ("edge".to_string(), report("loaded", vec![bot("a", 1, 720)])),
            ("idle".to_string(), report("loaded", vec![idle])),
        ];
        let flags = judge(&reports);
        let ids: Vec<_> = flags.iter().map(|f| f.run.as_str()).collect();
        assert_eq!(ids, ["nav", "stuck", "idle"]);
        assert_eq!(flags[0].why, ["nav missing"]);
        assert!(flags[1].why[0].contains("stuck 20%"), "{:?}", flags[1].why);
        let t = text(5, &flags, &["gone".to_string()]);
        assert!(t.starts_with("verdict: 3 of 5 runs flagged, 1 without a report"), "{t}");
        assert!(t.contains("gone: no report"), "{t}");
        assert_eq!(text(2, &[], &[]), "verdict: ok, 2 runs sound\n");
    }
}
