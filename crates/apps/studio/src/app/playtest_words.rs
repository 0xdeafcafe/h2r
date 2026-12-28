//! What a playtest and the level check say, as lines of text: the result
//! `playtest.result` answers (docs/apps/studio/playtest.md, "What is
//! measured"), the matches of it that failed, and how ready the level is.
//! The Playtest view of Bots and training and the World's Playtest pane
//! show them.

use sim_bench::spatial::{
    Measures,
    sight::{BUCKET, UNKNOWN_WEAPON},
};

use super::playtest::{Died, JobId, Run};
use super::playtest_shown::Shown;
use super::playtest_static::{Report, Verdict};

/// How a row reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Dim,
    Warn,
}

/// One line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub tone: Tone,
    pub text: String,
}

/// How fast matches are played, against the game's own clock.
pub fn speed(times: f64) -> String {
    if times < 9.95 { format!("{times:.1} times real time") } else { format!("{times:.0} times real time") }
}

fn row(tone: Tone, text: impl Into<String>) -> Row {
    Row {
        tone,
        text: text.into(),
    }
}

fn s1(v: Option<f32>) -> String {
    v.map_or("-".into(), |v| format!("{v:.1}"))
}

fn bar(n: u32, max: u32) -> String {
    let w = if max == 0 {
        0
    } else {
        (n * 20).div_ceil(max) as usize
    };
    "#".repeat(w)
}

/// Count completed tries with an award. The route's judgement and the medal
/// chain can disagree, and a single try can earn several awards.
fn practice_rows(
    run: &crate::app::playtest::Run,
    batch: &crate::app::playtest::PracticeBatch,
    o: &mut Vec<Row>,
) {
    let p = &batch.totals;
    let s = &p.stats;
    let h = &s.habits;
    o.push(row(
        Tone::Plain,
        format!(
            "Headless practice · reports {}/{} · sites proven {}/{} tried",
            batch.matches,
            run.total(),
            batch.sites_proven(),
            batch.sites_tried()
        ),
    ));
    for (job, reason) in run.failed() {
        o.push(row(
            Tone::Warn,
            format!(
                "Seed {} failed · {}{} · {reason}",
                job.seed,
                job.game_type,
                if job.swapped { " · swapped leg" } else { "" },
            ),
        ));
    }
    if batch.matches == 0 {
        return;
    }
    if let Some(rate) = p.bounce_rate() {
        o.push(row(
            Tone::Plain,
            format!(
                "{} of {} attempts bounced ({:.1}%) · {} without an award · seeds with a bounce {}/{}",
                s.bounced_tries, s.attempts, rate * 100.0, s.attempts.saturating_sub(s.bounced_tries),
                p.seeds_bounced, p.seeds_tried,
            ),
        ));
    } else {
        o.push(row(
            Tone::Warn,
            "No completed attempts. Bounce rate unavailable.",
        ));
    }
    let mut lengths: Vec<_> = s.chains.iter().collect();
    lengths.sort_by_key(|(length, _)| length.parse::<u32>().unwrap_or_default());
    let distribution = lengths
        .iter()
        .map(|(len, n)| format!("{len}× ({n})"))
        .collect::<Vec<_>>()
        .join(", ");
    o.push(row(
        Tone::Plain,
        format!(
            "Bounce awards {} · longest chain {} · Bounced deaths {}",
            s.chain_bounces, s.best_chain, s.bounced_deaths
        ),
    ));
    if !distribution.is_empty() {
        o.push(row(
            Tone::Dim,
            format!("Chain length (count) · {distribution}"),
        ));
    }
    let links = p.link_rate().map_or_else(
        || "none tried".to_owned(),
        |rate| {
            format!(
                "{} of {} made ({:.1}%)",
                h.chain_links_made,
                h.chain_links_tried,
                rate * 100.0
            )
        },
    );
    o.push(row(
        Tone::Plain,
        format!(
            "Follow-up links · {} planned · {links}",
            h.chain_links_planned
        ),
    ));
    o.push(row(
        Tone::Plain,
        format!(
            "Monster awards {} · attempts aimed at Monster sites {}",
            h.monster_bounces, h.monster_tries
        ),
    ));
    if let Some(l) = s.launch {
        o.push(row(
            Tone::Plain,
            format!(
                "Launches {} · best {:.2} units · mean {:.2} units",
                l.n, l.best, l.mean
            ),
        ));
    }
    o.push(row(
        Tone::Dim,
        format!(
            "Tries where bots reported a launch · {}",
            s.practice_bounces
        ),
    ));
    let mut failures: Vec<_> = s.why.iter().collect();
    failures.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
    for (reason, n) in failures {
        o.push(row(
            Tone::Warn,
            format!("Route failure · {} ({n})", reason.replace('_', " ")),
        ));
    }
    for ([x, y, z], site) in &batch.sites {
        let stats = &site.stats;
        let tally = site.bounce_rate().map_or_else(
            || "no completed attempts".to_owned(),
            |rate| {
                format!(
                    "{}/{} bounced ({:.1}%) · seeds with a bounce {}/{}",
                    stats.bounced_tries,
                    stats.attempts,
                    rate * 100.0,
                    site.seeds_bounced,
                    site.seeds_tried
                )
            },
        );
        let why = stats
            .why
            .iter()
            .max_by_key(|(_, n)| **n)
            .map(|(reason, n)| format!(" · {} ({n})", reason.replace('_', " ")))
            .unwrap_or_default();
        o.push(row(
            if stats.attempts > 0 && stats.bounced_tries == 0 {
                Tone::Warn
            } else {
                Tone::Plain
            },
            format!(
                "({x:.2}, {y:.2}, {z:.2}) · {tally} · best chain {} · Monster awards {}{why}",
                stats.best_chain, stats.habits.monster_bounces
            ),
        ));
    }
}

/// What is known of one failed match, for the **Failure details** section
/// (docs/apps/studio/playtest.md, "Where a run died"): the match named by
/// game type, seed and leg, and a labelled row for each field the record
/// has. A field the record does not know is left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// `slayer s3` or `slayer s3 swapped`.
    pub title: String,
    pub rows: Vec<(&'static str, String)>,
}

/// The details of a failed match from its `Died` record, when it has one.
/// The match's name always shows; the phase, tick, outcome and run
/// directory only when the record says them; `reason` (already on the
/// visible row) is left to that row, except where the outcome differs.
pub fn failure_details(job: &JobId, reason: &str, died: Option<&Died>) -> Failure {
    let mut rows = Vec::new();
    if let Some(d) = died {
        if !d.phase.is_empty() && d.phase != Died::ENDED {
            rows.push(("Phase", d.phase.clone()));
        }
        if let Some(tick) = d.tick {
            rows.push(("Tick", tick.to_string()));
        }
        if !d.outcome.is_empty() && d.outcome != reason {
            rows.push(("Outcome", d.outcome.clone()));
        }
        if !d.run.is_empty() {
            rows.push(("Run", d.run.clone()));
        }
        rows.push(("After", format!("{:.1} s", d.wall_s)));
    }
    Failure {
        title: Died::trial_name(job),
        rows,
    }
}

/// The failed matches of `run`, each with its record.
pub fn failures(run: &Run) -> Vec<Failure> {
    run.failed()
        .iter()
        .map(|(job, reason)| {
            let died = run.died().iter().find(|(j, _)| j == job).map(|(_, d)| d);
            failure_details(job, reason, died)
        })
        .collect()
}

/// The lines for the result on show.
pub fn rows(shown: &Shown) -> Vec<Row> {
    let practice = shown.game_type == crate::app::playtest::SUPERBOUNCE;
    let mut o = vec![row(
        Tone::Plain,
        format!(
            "Run {} ({}): {}, {} seeds, build {}",
            shown.run,
            shown.state,
            if shown.game_type.is_empty() {
                "no game type"
            } else {
                &shown.game_type
            },
            shown.seeds,
            shown.build,
        ),
    )];
    if shown.stale {
        o.push(row(
            Tone::Warn,
            "Stale: the map was saved since. The layers keep their marks, dimmed.",
        ));
    }
    if shown.coarse {
        o.push(row(
            Tone::Warn,
            if practice {
                "Fewer than eight seeds have completed attempts. Treat the rate as preliminary."
            } else {
                "Coarse: under eight seeds, so the spread is not worth trusting."
            },
        ));
    }
    if practice && let Some(run) = shown.current_run()
        && let Some(batch) = run.practice()
    {
        practice_rows(run, batch, &mut o);
    }
    if shown.partial && !practice {
        o.push(row(
            Tone::Dim,
            "Matches are still playing; the layers fill as they end.",
        ));
    }
    o.push(row(Tone::Dim, "These are the bots, not people."));
    if let Some(c) = shown.diff() {
        o.push(row(
            Tone::Plain,
            format!(
                "Layers show {} against {} (red: more, blue: less)",
                c.b, c.a
            ),
        ));
        for sc in c.comparison.scalars.iter().filter(|s| s.changed) {
            o.push(row(
                Tone::Warn,
                format!(
                    "{}: {} to {} (spread {})",
                    sc.name,
                    s1(sc.a),
                    s1(sc.b),
                    s1(sc.spread)
                ),
            ));
        }
        for p in &c.gained {
            o.push(row(Tone::Warn, format!("New problem: {p}")));
        }
        for p in &c.lost {
            o.push(row(Tone::Plain, format!("Problem gone: {p}")));
        }
    } else if let Some(why) = shown.diff_refusal() {
        o.push(row(Tone::Warn, format!("No difference to show: {why}")));
    }
    let Some(m) = &shown.measures else {
        if !practice {
            o.push(row(Tone::Dim, "No match has ended yet."));
        }
        return o;
    };
    o.push(row(
        Tone::Plain,
        format!("{} matches, {:.0} game seconds", m.traces, m.seconds),
    ));
    measure_rows(m, &mut o);
    o
}

fn measure_rows(m: &Measures, o: &mut Vec<Row>) {
    let refusal = |what: Result<(), String>, o: &mut Vec<Row>| {
        if let Err(e) = what {
            o.push(row(Tone::Warn, e));
        }
    };
    refusal(m.heat.as_ref().map(|_| ()).map_err(ToString::to_string), o);
    refusal(
        m.spawns.as_ref().map(|_| ()).map_err(ToString::to_string),
        o,
    );
    refusal(m.flow.as_ref().map(|_| ()).map_err(ToString::to_string), o);
    refusal(m.sight.as_ref().map(|_| ()).map_err(ToString::to_string), o);
    refusal(m.items.as_ref().map(|_| ()).map_err(ToString::to_string), o);
    refusal(m.stuck.as_ref().map(|_| ()).map_err(ToString::to_string), o);
    if let Ok(h) = &m.heat {
        o.push(row(
            Tone::Plain,
            format!(
                "Kills {} places, deaths {} places",
                h.kills.len(),
                h.deaths.len()
            ),
        ));
    }
    if let Ok(s) = &m.spawns {
        o.push(row(
            Tone::Plain,
            format!(
                "Spawns ({} spawns): start, uses, life s, spawn deaths, seen",
                s.spawns
            ),
        ));
        for r in &s.starts {
            let name = r
                .start
                .map_or("off-start".to_owned(), |i| format!("start {i}"));
            let seen = r
                .seen_share
                .map_or("-".into(), |v| format!("{:.0}%", v * 100.0));
            o.push(row(
                if r.spawn_deaths > 0 {
                    Tone::Warn
                } else {
                    Tone::Plain
                },
                format!(
                    "  {name}: {}, {}, {}, {seen}",
                    r.uses,
                    s1(r.mean_life_s),
                    r.spawn_deaths
                ),
            ));
        }
        for (team, secs) in &s.opening {
            o.push(row(
                Tone::Plain,
                format!("  team {team} opening: first fight at {secs:.1} s"),
            ));
        }
    }
    if let Ok(s) = &m.sight {
        o.push(row(
            Tone::Plain,
            format!(
                "Fights: {} segments, median {:.1} units",
                s.segments, s.median
            ),
        ));
        for (weapon, buckets) in &s.by_weapon {
            let name = if *weapon == UNKNOWN_WEAPON {
                "unknown weapon".to_owned()
            } else {
                format!("weapon {weapon}")
            };
            let max = buckets.iter().copied().max().unwrap_or(0);
            o.push(row(Tone::Dim, format!("  {name}, per {BUCKET:.0} units:")));
            for (i, n) in buckets.iter().enumerate() {
                if *n > 0 {
                    o.push(row(
                        Tone::Dim,
                        format!("    {:>3.0}+ {:<20} {n}", i as f32 * BUCKET, bar(*n, max)),
                    ));
                }
            }
        }
    }
    if let Ok(i) = &m.items {
        let never = i.placements.iter().filter(|p| p.never).count();
        o.push(row(
            if never > 0 { Tone::Warn } else { Tone::Plain },
            format!(
                "Items: {} pickups, {} placements, {never} never picked",
                i.pickups,
                i.placements.len()
            ),
        ));
    }
    if let Ok(f) = &m.flow {
        let never = f.never.as_ref().map_or(0, Vec::len);
        o.push(row(
            if never > 0 { Tone::Warn } else { Tone::Plain },
            format!(
                "Flow: {} places visited, {never} polygons never entered",
                f.cells.len()
            ),
        ));
    }
    if let Ok(s) = &m.stuck {
        let islands = s.islands.as_ref().map_or(0, Vec::len);
        o.push(row(
            if !s.spots.is_empty() || islands > 0 {
                Tone::Warn
            } else {
                Tone::Plain
            },
            format!(
                "Stuck: {} spots, {islands} unreached islands",
                s.spots.len()
            ),
        ));
    }
}

/// The one line over the check (docs/apps/studio/playtest.md, "Level
/// readiness"): how many game types are ready and how much the level has
/// to look at, and whether that is all good.
pub fn summary(report: &Report) -> (bool, String) {
    let total = report.ready.len();
    let ready = report
        .ready
        .iter()
        .filter(|r| r.verdict() == Verdict::Ready)
        .count();
    let found = report.problems.len();
    let types = if ready == total {
        format!("Ready for all {total} game types")
    } else if ready == 0 {
        format!("Not ready for any of the {total} game types")
    } else {
        format!("Ready for {ready} of {total} game types")
    };
    let level = match found {
        0 => "no layout issues found".to_owned(),
        1 => "1 layout issue".to_owned(),
        n => format!("{n} layout issues"),
    };
    (ready == total && found == 0, format!("{types} · {level}"))
}

/// "Checked 2 s ago" for a check `secs` old.
pub fn checked_ago(secs: u64) -> String {
    match secs {
        0 => "Checked just now".to_owned(),
        s if s < 60 => format!("Checked {s} s ago"),
        s if s < 3600 => format!("Checked {} min ago", s / 60),
        s => format!("Checked {} h ago", s / 3600),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused_all() -> Measures {
        use sim_bench::spatial::TooFew;
        let few = |measure| TooFew {
            measure,
            what: "events",
            have: 2,
            need: 10,
        };
        Measures {
            traces: 4,
            seconds: 480.0,
            heat: Err(few("heat")),
            spawns: Err(few("spawns")),
            flow: Err(few("flow")),
            sight: Err(few("sight")),
            items: Err(few("items")),
            stuck: Err(few("stuck")),
        }
    }

    /// Each refused measure is a warning row naming it; no measure, no
    /// summary row.
    #[test]
    fn a_refused_measure_is_a_warning_row_and_has_no_summary() {
        let mut o = Vec::new();
        measure_rows(&refused_all(), &mut o);
        assert_eq!(o.len(), 6);
        assert!(
            o.iter()
                .all(|r| r.tone == Tone::Warn && r.text.contains("too few"))
        );
        assert!(o[0].text.starts_with("heat"));
    }

    /// A measure that held shows its summary and flags what to look at:
    /// never-picked items, never-entered polygons and stuck spots.
    #[test]
    fn measures_that_held_are_summarised_and_trouble_is_flagged() {
        use sim_bench::spatial::{
            flow::Flow,
            heat::Heat,
            items::{Items, Placement},
            stuck::Stuck,
        };
        let mut m = refused_all();
        m.heat = Ok(Heat::default());
        m.flow = Ok(Flow {
            never: Some(vec![3, 4]),
            ..Flow::default()
        });
        m.items = Ok(Items {
            pickups: 5,
            loose: 0,
            placements: vec![Placement {
                item: 0,
                at: [0.0; 3],
                respawn_s: None,
                pickups: 0,
                per_minute: 0.0,
                first_pickup_s: None,
                kills: 0,
                never: true,
            }],
        });
        m.stuck = Ok(Stuck::default());
        let mut o = Vec::new();
        measure_rows(&m, &mut o);
        let find = |p: &str| {
            o.iter()
                .find(|r| r.text.starts_with(p))
                .unwrap_or_else(|| panic!("{p}: {o:?}"))
        };
        assert_eq!(find("Kills").tone, Tone::Plain);
        assert_eq!(find("Flow").tone, Tone::Warn);
        assert!(find("Flow").text.contains("2 polygons never entered"));
        assert!(find("Items").text.contains("1 never picked"));
        assert_eq!(find("Stuck").tone, Tone::Plain);
    }

    /// The level check's one line: ready types out of all, the findings,
    /// and all good only with both clear; and how long ago it ran.
    #[test]
    fn the_summary_and_the_age_read_in_plain_words() {
        use crate::app::playtest_static::{Need, Ready};
        let ready = |name, needs: Vec<Need>| Ready {
            game_type: name,
            engine: 0,
            ok: needs.is_empty(),
            missing: needs.iter().map(|n| n.text.clone()).collect(),
            needs,
        };
        let need = Need {
            text: "No flag for the Red team".into(),
            detail: None,
            blocks: true,
            fix: None,
        };
        let mut r = Report {
            problems: Vec::new(),
            info: Vec::new(),
            ready: vec![ready("Slayer", Vec::new()), ready("Capture the Flag", vec![need])],
            superbounce: None,
        };
        assert_eq!(
            summary(&r),
            (false, "Ready for 1 of 2 game types · no layout issues found".to_owned())
        );
        r.ready.pop();
        assert_eq!(
            summary(&r),
            (true, "Ready for all 1 game types · no layout issues found".to_owned())
        );
        assert_eq!(checked_ago(0), "Checked just now");
        assert_eq!(checked_ago(2), "Checked 2 s ago");
        assert_eq!(checked_ago(125), "Checked 2 min ago");
    }

    fn job(seed: u64, swapped: bool) -> JobId {
        JobId {
            game_type: "superbounce".into(),
            seed,
            swapped,
        }
    }

    fn died(phase: &str, tick: Option<u32>, outcome: &str) -> Died {
        Died {
            run: "run-7".into(),
            trial: "superbounce s3".into(),
            tick,
            phase: phase.into(),
            outcome: outcome.into(),
            wall_s: 12.34,
        }
    }

    /// A match that died with a full record shows its phase, tick, outcome,
    /// run directory and time.
    #[test]
    fn a_practice_match_that_died_shows_where_it_got() {
        let d = died("playing", Some(412), "exit status 101");
        let f = failure_details(&job(3, false), "missing trace", Some(&d));
        assert_eq!(f.title, "superbounce s3");
        assert_eq!(
            f.rows,
            [
                ("Phase", "playing".to_owned()),
                ("Tick", "412".to_owned()),
                ("Outcome", "exit status 101".to_owned()),
                ("Run", "run-7".to_owned()),
                ("After", "12.3 s".to_owned()),
            ]
        );
    }

    /// A field the record does not know is left out: no tick, the
    /// placeholder phase of a source that said only why, an outcome that
    /// repeats the reason, no run directory.
    #[test]
    fn unknown_failure_fields_are_omitted() {
        let mut d = died(Died::ENDED, None, "missing trace");
        d.run.clear();
        let f = failure_details(&job(3, false), "missing trace", Some(&d));
        assert_eq!(f.rows, [("After", "12.3 s".to_owned())]);
        let none = failure_details(&job(3, false), "missing trace", None);
        assert!(none.rows.is_empty());
        assert_eq!(none.title, "superbounce s3");
    }

    /// Two failed legs of one seed read apart, in the title.
    #[test]
    fn two_failed_legs_of_one_seed_are_told_apart() {
        let first = failure_details(&job(3, false), "x", Some(&died("playing", Some(1), "x")));
        let second = failure_details(&job(3, true), "x", Some(&died("report", Some(9), "x")));
        assert_eq!(first.title, "superbounce s3");
        assert_eq!(second.title, "superbounce s3 swapped");
        assert_ne!(first, second);
    }
}
