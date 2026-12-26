//! The Playtest panel in the bottom dock (docs/apps/studio/playtest.md, "What
//! is measured"; slice PT5): the result `playtest.result` answers, as
//! text, and a switch for each of its layers. [`rows`] makes the text
//! from the shown result alone, so tests read it without a window.
//!
//! With no result on show it is the level check ("Level readiness"): a
//! summary line, a card per game type with its fixes, and the findings
//! grouped by kind, each flying the camera to its place.
mod review;
use dear_imgui_rs::{StyleColor, Ui};
use scenario_edit::layers::{LayerId, PlaytestLayer};
use sim_bench::spatial::{
    Measures,
    sight::{BUCKET, UNKNOWN_WEAPON},
};

use crate::app::playtest::{Died, JobId, Run};
use crate::app::playtest_shown::Shown;
use crate::app::{Action, App};
use crate::app::panel_state::Panel;
use crate::app::bot_nav::BotNavState;
use crate::app::playtest_static::{Fix, Kind, Problem, Ready, Report, Superbounce, Target, Verdict, team_name};
use crate::theme::{self, ButtonKind, icon};
use crate::ui::states;
use crate::viewport::playtest::{count_shown, refused_shown};

/// How a row reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Dim,
    Warn,
}

/// One line of the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub tone: Tone,
    pub text: String,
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

/// A **Failure details** disclosure under the rows of a practice run that
/// has failed matches.
fn failure_section(ui: &Ui, shown: &Shown) {
    let Some(run) = shown.current_run() else {
        return;
    };
    let failures = failures(run);
    if failures.is_empty()
        || !theme::fold_count(ui, "Failure details##practice-failures", failures.len(), false)
    {
        return;
    }
    for f in &failures {
        ui.text(&f.title);
        for (label, value) in &f.rows {
            ui.text_disabled(format!("  {label}  ·  {value}"));
        }
    }
}

/// The panel's lines for the result on show.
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

/// Use the same runner as the socket API. The panel only keeps form
/// inputs, the displayed tab and the ID of the run it started.
pub(super) struct PlaytestUi {
    seeds: i64,
    minutes: i64,
    bots: i64,
    request: Option<(&'static str, serde_json::Value)>,
    watching: Option<String>,
    last: Option<std::time::Instant>,
    show_level: bool,
    review_filter: review::Filter,
    shapes: super::modeling::physics::Panel,
    editing_shapes: bool,
}

impl Default for PlaytestUi {
    fn default() -> Self {
        Self {
            seeds: 8,
            minutes: 2,
            bots: 4,
            request: None,
            watching: None,
            last: None,
            show_level: false,
            review_filter: Default::default(),
            shapes: Default::default(),
            editing_shapes: false,
        }
    }
}

impl PlaytestUi {
    pub(super) fn service(&mut self, app: &mut App, api: &mut crate::api::Api) {
        use studio_proto::method as m;
        use serde_json::json;
        let (method, params) = if let Some(request) = self.request.take() {
            request
        } else if let Some(id) = &self.watching {
            if self.last.is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(600)) {
                return;
            }
            // A newer API run supersedes this one. Never select an old
            // result again just because the timer expired.
            if app.playtest.run != *id {
                self.watching = None;
                return;
            }
            (m::PLAYTEST_STATUS, json!({"run":id}))
        } else {
            return;
        };
        self.last = Some(std::time::Instant::now());
        match api.call(app, method, params) {
            Ok(v) if method == m::PLAYTEST_RUN => {
                self.show_level = false;
                self.watching = v["run"].as_str().map(str::to_owned);
            }
            Ok(v) if v["state"] == "running" => {}
            Ok(_) => self.watching = None,
            Err(e) => {
                self.watching = None;
                app.error(e.message);
            }
        }
    }

    fn practice(&mut self, ui: &Ui, shown: &Shown) {
        use crate::app::playtest::{BOTS, MAX_MINUTES, MAX_SEEDS, SUPERBOUNCE};
        use studio_proto::method as m;
        use serde_json::json;
        theme::group_header(ui, "Headless practice");
        ui.text_disabled("Play full bot matches on the saved level.");
        let running = shown.state == "running";
        {
            let _off = theme::off_if(ui, running, "Wait for the run to finish");
            for (label, id, value, min, max) in [
                ("Seeds", "##practice-seeds", &mut self.seeds, 1, MAX_SEEDS),
                ("Minutes", "##practice-minutes", &mut self.minutes, 1, MAX_MINUTES),
                ("Bots", "##practice-bots", &mut self.bots, *BOTS.start(), *BOTS.end()),
            ] {
                ui.align_text_to_frame_padding();
                ui.text_disabled(label);
                ui.same_line();
                theme::number_i64(ui, id, value, 70.0, 0.1, i64::from(min), i64::from(max));
                *value = (*value).clamp(i64::from(min), i64::from(max));
            }
            if theme::button(ui, "Run practice##practice-start", ButtonKind::Secondary) {
                self.request = Some((m::PLAYTEST_RUN, json!({
                    "game_types":[SUPERBOUNCE], "seeds":self.seeds,
                    "minutes":self.minutes, "bots":self.bots,
                })));
            }
        }
    }
}

/// What a click in the level check asks for, run once the body is drawn.
enum Click {
    Go(usize),
    Fix(Fix),
    Recheck,
    /// Play: launch the level in the game type of this name.
    Launch(&'static str),
    Sim(super::simulation::SimClick),
}

/// The line at the top of the panel: how to play the level.
pub const HOW_TO_PLAY: &str = "F5 to play. Setup applies to every Play button below.";

/// A card's least width, and the room inside its edge, in points.
const CARD_MIN: f32 = 230.0;
const CARD_PAD: f32 = 10.0;
const CARD_GAP: f32 = 8.0;
/// The most findings a group lists before "and N more".
const GROUP_ROWS: usize = 40;

/// A verdict's colour and glyph.
fn verdict_look(v: Verdict) -> ([f32; 4], [f32; 4], &'static str) {
    match v {
        Verdict::Ready => (theme::OK, theme::OK_SOFT, icon::CHECK_CIRCLE),
        Verdict::NeedsWork => (theme::WARN, theme::WARN_SOFT, icon::ALERT_TRIANGLE),
        Verdict::CantRun => (theme::ERROR, theme::ERROR_SOFT, icon::CLOSE),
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

/// The level check: a summary line, a card per game type and the
/// findings grouped by kind. It runs on its own after each edit
/// ([`App::poll_readiness`]).
fn static_checks(ui: &Ui, app: &mut App, st: &mut PlaytestUi) {
    if app.session.map_name().is_none() {
        states::empty(ui, "Open a level to check it is ready to play.");
        return;
    }
    app.poll_readiness();
    let mut clicks = Vec::new();
    super::controls::same_line_if_fits(ui, HOW_TO_PLAY);
    ui.text_disabled(HOW_TO_PLAY);
    summary_line(ui, app, &mut clicks);
    ui.separator();
    let loading = app.bot_nav_state() == BotNavState::Loading;
    let readiness = &app.readiness;
    let session = &app.session;
    let sim = &mut app.sim;
    theme::panel_body(ui, "##playtest-readiness", || match &readiness.report {
        Some(Ok(report)) => {
            theme::group_header(ui, "Game types");
            cards(ui, report, &mut clicks);
            theme::group_header(ui, "In the level");
            findings(ui, report, readiness.focus, session, &mut clicks);
            let mut sims = Vec::new();
            super::simulation::section(ui, sim, session, &mut sims);
            clicks.extend(sims.into_iter().map(Click::Sim));
            st.practice(ui, &app.playtest);
        }
        Some(Err(error)) => states::failed(ui, "The level check failed", error),
        None if loading => states::loading_step(ui, "Loading the bots' walkable floor"),
        None => states::loading_step(ui, "Checking the level"),
    });
    for click in clicks {
        match click {
            Click::Go(i) => app.readiness_go(i),
            Click::Fix(fix) => app.readiness_fix(fix),
            Click::Recheck => app.recheck_readiness(),
            Click::Sim(click) => {
                use super::simulation::SimClick;
                match click {
                    SimClick::Run => {
                        if let Err(why) = app.sim_run() {
                            app.error(why);
                        }
                    }
                    SimClick::Stop => app.sim_cancel(),
                    SimClick::Save => app.sim_save(),
                    SimClick::Frame(spot) => app.sim_frame(spot),
                }
            }
            Click::Launch(name) => {
                if let Err(why) = app.launch_game_type(name) {
                    app.error(why);
                }
            }
        }
    }
}

/// The summary, with when it was checked and **Check again** at the right.
/// Before the first answer the line is the spinner the panel's other
/// pending work shows, with no time: the triangle is kept for a returned
/// warning.
fn summary_line(ui: &Ui, app: &App, clicks: &mut Vec<Click>) {
    let r = &app.readiness;
    let (good, text) = match &r.report {
        Some(Ok(report)) => summary(report),
        Some(Err(_)) => (false, "The level could not be checked".to_owned()),
        None => (false, "Checking the level…".to_owned()),
    };
    let waiting = r.report.is_none();
    let when = if waiting {
        String::new()
    } else if r.pending() {
        "Checking…".to_owned()
    } else {
        r.checked
            .map_or_else(String::new, |t| checked_ago(t.elapsed().as_secs()))
    };
    let left = ui.cursor_pos()[0];
    let right = left + ui.content_region_avail()[0];
    ui.align_text_to_frame_padding();
    let mark_w = if waiting {
        // On the text's line, as the glyph would be.
        let size = ui.text_line_height();
        let pad = ui.clone_style().frame_padding()[1];
        let [x, y] = ui.cursor_screen_pos();
        ui.dummy([size, size + 2.0 * pad]);
        states::spinner_at(ui, [x, y + pad], theme::ACCENT);
        size
    } else {
        let (colour, glyph) = if good { (theme::OK, icon::CHECK_CIRCLE) } else { (theme::WARN, icon::ALERT_TRIANGLE) };
        ui.text_colored(colour, glyph);
        ui.calc_text_size(glyph)[0]
    };
    ui.same_line();
    ui.text(&text);
    let end = left + mark_w + ui.calc_text_size(&text)[0] + 24.0;
    let gap = if when.is_empty() { 0.0 } else { ui.calc_text_size(&when)[0] + 8.0 };
    let room = gap + theme::control_h();
    if end + room <= right {
        ui.same_line_with_pos(right - room);
    }
    if !when.is_empty() {
        ui.align_text_to_frame_padding();
        ui.text_disabled(&when);
        ui.same_line();
    }
    if theme::icon_button(ui, icon::ROTATE, "readiness-recheck", "Check again", false) {
        clicks.push(Click::Recheck);
    }
}

/// A card per game type, as many to a row as fit, each row's cards the
/// height of its tallest.
fn cards(ui: &Ui, report: &Report, clicks: &mut Vec<Click>) {
    let avail = ui.content_region_avail()[0].max(CARD_MIN);
    let cols = (((avail + CARD_GAP) / (CARD_MIN + CARD_GAP)).floor() as usize).max(1);
    let width = ((avail - CARD_GAP * (cols - 1) as f32) / cols as f32).floor();
    // Can't run first, then Needs work, then Ready: the work at the top.
    // Superbounce's card rides with the game types, under its spot counts.
    let note = report.superbounce.as_ref().map(Superbounce::note);
    let mut order: Vec<&Ready> = report
        .ready
        .iter()
        .chain(report.superbounce.as_ref().map(|s| &s.ready))
        .collect();
    order.sort_by_key(|r| match r.verdict() {
        Verdict::CantRun => 0,
        Verdict::NeedsWork => 1,
        Verdict::Ready => 2,
    });
    for row in order.chunks(cols) {
        let mut drawn = Vec::with_capacity(row.len());
        for (i, ready) in row.iter().enumerate() {
            if i > 0 {
                ui.same_line_with_spacing(0.0, CARD_GAP);
            }
            let top = ui.cursor_screen_pos();
            let note = note.as_deref().filter(|_| ready.game_type == Superbounce::NAME);
            card(ui, ready, note, width, clicks);
            drawn.push((top, ui.item_rect_max()[1], ready.verdict()));
        }
        let bottom = drawn.iter().map(|d| d.1).fold(f32::MIN, f32::max);
        let dl = theme::paint();
        for (top, _, verdict) in drawn {
            let (colour, _, _) = verdict_look(verdict);
            let max = [top[0] + width, bottom];
            dl.add_rect(top, max, theme::RULE).rounding(theme::CONTAINER_R).build();
            dl.add_rect(top, [top[0] + 3.0, bottom], colour)
                .rounding(theme::pill_r(3.0))
                .filled(true)
                .build();
        }
        ui.dummy([0.0, CARD_GAP * 0.5]);
    }
}

/// One game type's card: its name and verdict, then what it lacks with
/// a button for each that one click can add.
fn card(ui: &Ui, ready: &Ready, note: Option<&str>, width: f32, clicks: &mut Vec<Click>) {
    let verdict = ready.verdict();
    let (colour, soft, glyph) = verdict_look(verdict);
    let left = ui.cursor_pos()[0];
    ui.group(|| {
        ui.dummy([width, CARD_PAD * 0.5]);
        ui.indent_by(CARD_PAD);
        ui.align_text_to_frame_padding();
        ui.text_colored(colour, glyph);
        ui.same_line();
        ui.text(ready.game_type);
        // The verdict as a pill at the card's right.
        let label = verdict.label();
        let pill = [ui.calc_text_size(label)[0] + 12.0, theme::control_h() - 6.0];
        // Inside a group the offset counts from the group's start.
        ui.same_line_with_pos(width - CARD_PAD - pill[0]);
        let [x, y] = ui.cursor_screen_pos();
        let y = y + 3.0;
        ui.dummy(pill);
        let dl = theme::paint();
        dl.add_rect([x, y], [x + pill[0], y + pill[1]], soft)
            .rounding(pill[1] * 0.5)
            .filled(true)
            .build();
        dl.add_text([x + 6.0, y + (pill[1] - ui.text_line_height()) * 0.5], colour, label);
        {
            let _wrap = ui.push_text_wrap_pos(left + width - CARD_PAD);
            if let Some(note) = note {
                ui.text_disabled(note);
            }
            if ready.needs.is_empty() && note.is_none() {
                ui.text_disabled("Nothing missing. Bots can play it.");
            }
            for (j, need) in ready.needs.iter().enumerate() {
                let ink = if need.blocks { theme::TEXT } else { theme::DIM };
                {
                    let _c = ui.push_style_color(StyleColor::Text, ink);
                    ui.text_wrapped(&need.text);
                }
                if let Some(detail) = &need.detail {
                    ui.set_item_tooltip(detail.as_str());
                }
                if let Some(fix) = need.fix {
                    let id = format!("{}##fix-{}-{j}", fix.label(), ready.game_type);
                    if theme::button(ui, &id, ButtonKind::Secondary) {
                        clicks.push(Click::Fix(fix));
                    }
                    ui.set_item_tooltip(fix_tip(fix).as_str());
                }
            }
        }
        if verdict == Verdict::Ready && crate::play::mode::Mode::for_game_type(ready.game_type).is_some() {
            let id = format!("Play##play-{}", ready.game_type);
            if theme::button(ui, &id, ButtonKind::Primary) {
                clicks.push(Click::Launch(ready.game_type));
            }
            ui.set_item_tooltip(play_tip(ready.game_type).as_str());
        }
        ui.unindent_by(CARD_PAD);
        ui.dummy([width, CARD_PAD * 0.5]);
    });
}

/// What a Play button does, for its tooltip: one line, no full stop.
pub fn play_tip(game_type: &str) -> String {
    format!("Play {game_type} with this map’s sandbox and loadout")
}

/// What a fix button does, for its tooltip.
fn fix_tip(fix: Fix) -> String {
    let team = match fix {
        Fix::AddFlag { team, .. } | Fix::AddStart { team } => team,
    };
    let near = team.map_or("near the middle of the spawns".to_owned(), |t| {
        format!("near the {} spawns", team_name(t))
    });
    let instead = match fix {
        Fix::AddFlag { .. } => " One the map has but the game leaves out is put in play instead.",
        Fix::AddStart { .. } => "",
    };
    format!("Adds it on the ground {near} and selects it, so you can move it into place. Undo takes it out.{instead}")
}

/// The findings, a fold per kind with its count; a row flies the camera
/// there and marks it in the viewport.
fn findings(
    ui: &Ui,
    report: &Report,
    focus: Option<usize>,
    session: &scenario_edit::Session,
    clicks: &mut Vec<Click>,
) {
    if report.problems.is_empty() {
        ui.text_colored(theme::OK, icon::CHECK_CIRCLE);
        ui.same_line();
        ui.text_disabled("Every spawn reaches the others, and nothing is stranded or in sight.");
        return;
    }
    for kind in Kind::ALL {
        let of: Vec<(usize, &Problem)> = report
            .problems
            .iter()
            .enumerate()
            .filter(|(_, p)| p.kind == kind)
            .collect();
        if of.is_empty() {
            continue;
        }
        let label = format!("{}##readiness-{}", kind.heading(), kind.name());
        if !theme::fold_count(ui, &label, of.len(), of.len() <= 8) {
            continue;
        }
        let dot = crate::viewport::readiness::colour(kind);
        for &(i, p) in of.iter().take(GROUP_ROWS) {
            let name = match p.target {
                Some(Target::Placement(block, index)) => {
                    session.scenario().map(|s| s.label(block, index))
                }
                _ => None,
            };
            let row = theme::TreeRow {
                depth: 0,
                open: None,
                selected: focus == Some(i),
                icon: Some((icon::CROSSHAIR, dot)),
                label: &p.plain,
                note: name.as_deref(),
                trailing: None,
            };
            if theme::tree_row(ui, &format!("readiness-finding-{i}"), row) && p.at.is_some() {
                clicks.push(Click::Go(i));
            }
            if p.at.is_some() {
                ui.set_item_tooltip("Show it in the viewport");
            }
        }
        if of.len() > GROUP_ROWS {
            ui.text_disabled(format!("and {} more", of.len() - GROUP_ROWS));
        }
    }
}

/// Draw the panel.
pub(super) fn draw(ui: &Ui, app: &mut App, st: &mut PlaytestUi, actions: &mut Vec<Action>) {
    {
        let _scope = ui.push_id("playtest-setup");
        super::play_setup::button(ui, app);
    }
    use super::controls;
    let lab = app.physics_lab.open;
    let label = if lab { "Back to Playtest" } else { "Physics" };
    controls::same_line_if_fits(ui, label);
    if controls::action_off(ui, label, "physics-toggle", (!app.session.is_open()).then_some("Open a level first")) {
        app.physics_lab.open = !lab;
        app.map_review.open = false;
    }
    if app.physics_lab.open {
        ui.separator();
        if let Some(page) = controls::segmented(ui, &["Simulation", "Shapes"], "physics-page", usize::from(st.editing_shapes)) {
            st.editing_shapes = page == 1;
        }
        if st.editing_shapes {
            theme::panel_body(ui,"##physics-editor", || st.shapes.editor(ui, app, actions));
        } else {
            super::physics_lab::draw(ui, app, actions);
        }
        return;
    }
    if review::draw(ui, app, &mut st.review_filter) {
        return;
    }
    if app.playtest.is_shown() {
        let mut tab = usize::from(!st.show_level);
        if theme::segmented(ui, "playtest-view", &["Level and simulations", "Match results"], &mut tab) {
            st.show_level = tab == 0;
        }
        if st.watching.as_deref() == Some(app.playtest.run.as_str()) && app.playtest.state == "running" {
            if let Some(run) = app.playtest.current_run() {
                ui.text_disabled(format!("{} / {} matches", run.done(), run.total()));
                ui.same_line();
            }
            if theme::button(ui, "Stop practice", ButtonKind::Danger) {
                st.request = Some((studio_proto::method::PLAYTEST_CANCEL, serde_json::json!({"run":app.playtest.run})));
            }
        }
    }
    if !app.playtest.is_shown() || st.show_level {
        static_checks(ui, app, st);
        return;
    }
    let mut layers = app.layers.clone();
    let mut changed = false;
    if crate::theme::ButtonKind::Secondary.draw(ui, "Show playtest##playtest-show") {
        layers.apply(scenario_edit::layers::Preset::Playtest);
        changed = true;
    }
    for layer in PlaytestLayer::ALL {
        ui.same_line();
        let id = LayerId::Playtest(layer);
        let mut on = layers.visible(id);
        let label = format!(
            "{} ({})##{}",
            layer.label(),
            count_shown(layer, &app.playtest),
            id.id()
        );
        if theme::checkbox(ui, &label, &mut on) {
            layers.set(id, on);
            changed = true;
        }
        if let Some(why) = refused_shown(layer, &app.playtest) {
            ui.set_item_tooltip(why);
        }
    }
    if changed {
        actions.push(Action::SetLayers(layers));
    }
    ui.separator();
    if !states::panel(ui, app, Panel::Playtest) {
        return;
    }
    theme::panel_body(ui, "##playtest-rows", || {
        let _wrap = (app.playtest.game_type == crate::app::playtest::SUPERBOUNCE)
            .then(|| ui.push_text_wrap_pos(0.0));
        for r in rows(&app.playtest) {
            match r.tone {
                Tone::Plain => ui.text(&r.text),
                Tone::Dim => ui.text_disabled(&r.text),
                Tone::Warn => {
                    let _c = ui.push_style_color(StyleColor::Text, theme::WARN);
                    ui.text(&r.text);
                }
            }
        }
        if app.playtest.game_type == crate::app::playtest::SUPERBOUNCE {
            failure_section(ui, &app.playtest);
        }
    });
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
        use crate::app::playtest_static::Need;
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

    /// The panel is Playtests and Simulations in its tab, its menu entry
    /// and its dock title.
    #[test]
    fn the_panel_is_named_playtests_and_simulations() {
        assert_eq!(crate::app::level_tab::LevelTab::Playtest.label(), "Playtests and Simulations");
        assert_eq!(Panel::Playtest.title(), "Playtests and Simulations");
        let menu = crate::app::commands::panels::PANELS
            .iter()
            .any(|p| p.label == "Playtests and Simulations");
        assert!(menu, "the panel list");
    }

    /// Every built-in game type the check lists can be launched, and the
    /// top line and a button tip keep to the rules for words.
    #[test]
    fn every_game_type_plays_and_the_words_are_short() {
        for b in ::rules::builtin::ALL {
            assert!(crate::play::mode::Mode::for_game_type(b.name).is_some(), "{}", b.name);
        }
        assert!(crate::play::mode::Mode::for_game_type("Superbounce").is_some());
        assert_eq!(
            HOW_TO_PLAY,
            "F5 to play. Setup applies to every Play button below."
        );
        let tip = play_tip("Capture the Flag");
        assert!(tip.len() <= 90 && !tip.ends_with('.'), "{tip}");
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
