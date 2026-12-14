//! The verdict on a batch's runs (docs/live/sim-bench/sim-parallel.md,
//! "Verdict"): the runs whose bots could not have played, from their
//! reports alone. A run is flagged when its nav mesh was `missing`, when a
//! bot was stuck for more than [`STUCK_SHARE`] of the match, or when a bot
//! neither killed, shot nor damaged anyone.
//!
//! A batch that sets `acceptance = true` is judged by [`judge_acceptance`]
//! as well: the expected phantom roster is present, the match played to
//! its end condition, the nav loaded, every bot moved at least
//! [`MIN_DISTANCE`] world units, and the bots fought (kills and damage
//! over [`MIN_KILLS`] and [`MIN_DAMAGE`]), on the sandbox it asked for.
use crate::metrics::{End, Report};

/// The share of the match's ticks a bot may be stuck before the run is
/// flagged.
pub const STUCK_SHARE: f64 = 0.20;

/// The least every bot travels in an accepted run, in world units (about a
/// hundred metres is 33; a bot that roams two minutes goes far past it).
pub const MIN_DISTANCE: f64 = 100.0;

/// The fewest kills, over all the bots, in an accepted run.
pub const MIN_KILLS: i64 = 1;

/// The least damage dealt, over all the bots, in an accepted run (one
/// Halo 2 body is about 100).
pub const MIN_DAMAGE: f64 = 100.0;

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

/// The findings an accepted run must clear: [`judge_one`]'s, and the
/// roster, the end condition, the nav, each bot's travel, the combat and
/// the sandbox.
pub fn judge_acceptance(report: &Report) -> Vec<String> {
    let mut why = judge_one(report);
    let nav = report.nav.trim();
    if !nav.eq_ignore_ascii_case("loaded") && !nav.eq_ignore_ascii_case("missing") {
        why.push(format!("nav {nav:?}, not loaded"));
    }
    let bots: Vec<_> = report.players.iter().filter(|p| p.bot).collect();
    let expected = report.match_.get("bots").and_then(|b| b.as_array()).map_or(0, Vec::len);
    if bots.len() != expected {
        why.push(format!("roster: {} of {expected} phantom bots in the game", bots.len()));
    }
    match report.result.end {
        End::GameOver => {}
        End::TickLimit => {
            // A few ticks short of the limit is the match's start, not a stop.
            let wanted = report.match_.get("max_ticks").and_then(|t| t.as_u64());
            if let Some(max) = wanted.filter(|max| report.ticks * 100 < *max * 95) {
                why.push(format!("played {} of {max} ticks", report.ticks));
            }
        }
        end => why.push(format!("the match did not reach its end ({})", end.name())),
    }
    for p in &bots {
        if p.distance < MIN_DISTANCE {
            why.push(format!("{} moved {:.0} units (under {MIN_DISTANCE:.0})", p.name, p.distance));
        }
    }
    let kills: i64 = bots.iter().map(|p| i64::from(p.kills)).sum();
    let damage: f64 = bots.iter().map(|p| p.damage_dealt).sum();
    if kills < MIN_KILLS || damage < MIN_DAMAGE {
        why.push(format!(
            "no real combat: {kills} kills (want {MIN_KILLS}), {damage:.0} damage (want {MIN_DAMAGE:.0})"
        ));
    }
    let asked = report.match_.get("sandbox").and_then(|s| s.as_str());
    let got = report.match_.get("effective_sandbox").and_then(|s| s.as_str());
    match (asked, got) {
        (Some(a), Some(g)) if !a.eq_ignore_ascii_case(g) => {
            why.push(format!("sandbox {g} in force, {a} asked for"));
        }
        (Some(a), None) => why.push(format!("sandbox {a} asked for, the report does not say what was in force")),
        _ => {}
    }
    why
}

/// The flagged runs among `reports` (id, report), in order.
pub fn judge(reports: &[(String, Report)]) -> Vec<Flag> {
    judge_with(reports, false)
}

/// [`judge`], or with `acceptance` [`judge_acceptance`] on every run.
pub fn judge_with(reports: &[(String, Report)], acceptance: bool) -> Vec<Flag> {
    reports
        .iter()
        .filter_map(|(id, r)| {
            let why = if acceptance { judge_acceptance(r) } else { judge_one(r) };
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

    fn accepted_bot(name: &str) -> PlayerReport {
        PlayerReport { distance: 900.0, damage_dealt: 250.0, ..bot(name, 2, 0) }
    }

    fn accepted_report() -> Report {
        let mut r = report("loaded", vec![accepted_bot("a"), accepted_bot("b")]);
        r.match_ = serde_json::json!({
            "bots": [{"name": "a"}, {"name": "b"}],
            "max_ticks": 3600,
            "sandbox": "halo3",
            "effective_sandbox": "halo3",
        });
        r
    }

    #[test]
    fn an_accepted_run_passes_every_check() {
        assert!(judge_acceptance(&accepted_report()).is_empty(), "{:?}", judge_acceptance(&accepted_report()));
    }

    #[test]
    fn acceptance_names_each_way_a_run_fails() {
        let find = |r: &Report, what: &str| {
            let why = judge_acceptance(r);
            assert!(why.iter().any(|w| w.contains(what)), "{what} in {why:?}");
        };
        let mut r = accepted_report();
        r.players.pop();
        find(&r, "roster: 1 of 2");
        let mut r = accepted_report();
        r.result.end = End::Aborted;
        find(&r, "did not reach its end (aborted)");
        let mut r = accepted_report();
        r.result.end = End::TickLimit;
        r.ticks = 100;
        find(&r, "played 100 of 3600 ticks");
        let mut r = accepted_report();
        r.players[1].distance = 12.0;
        find(&r, "b moved 12 units");
        let mut r = accepted_report();
        for p in &mut r.players {
            p.kills = 0;
            p.damage_dealt = 3.0;
            p.shots = 0;
        }
        find(&r, "no real combat");
        let mut r = accepted_report();
        r.match_["effective_sandbox"] = "native".into();
        find(&r, "sandbox native in force, halo3 asked for");
        let mut r = accepted_report();
        r.match_["effective_sandbox"] = serde_json::Value::Null;
        find(&r, "does not say what was in force");
        let mut r = accepted_report();
        r.nav = "missing".into();
        find(&r, "nav missing");
        // Judged as a batch: only the acceptance pass flags a still bot.
        let mut still = accepted_report();
        still.players[0].distance = 0.0;
        let reports = vec![("still".to_string(), still)];
        assert!(judge(&reports).is_empty());
        assert_eq!(judge_with(&reports, true).len(), 1);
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
