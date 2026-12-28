//! The Playtest view: matches of the game's own bots on the open level, how
//! they are asked for and what they came to. The marks they leave are drawn
//! in the World, whose Playtest pane says what the level lacks.

use dear_imgui_rs::Ui;

use super::setup::{choice, whole};
use crate::app::App;
use crate::app::frame::plural;
use crate::app::level_tab::LevelTab;
use crate::app::playtest::{BOTS, Films, MAX_MINUTES, MAX_SEEDS, JobId, Run, SCRIPT, SUPERBOUNCE};
use crate::app::playtest_ask::Ask;
use crate::app::playtest_words::{Tone, failures, rows, speed};
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Pad};
use crate::ui::kit::row::{Row, group};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::paragraph;
use crate::ui::kit::bar;
use crate::ui::screens::parts::{opens, words_in};
use crate::ui::shell::Cx;

pub(super) struct Matches {
    /// The matches that were played, folded away or not.
    played: bool,
    /// Those that failed.
    failed: bool,
}

impl Default for Matches {
    fn default() -> Self {
        Self { played: true, failed: true }
    }
}

fn running(app: &App) -> bool {
    app.playtest.is_shown() && app.playtest.state == "running"
}

/// Why no match can be asked for.
pub(super) fn run_off(app: &App) -> Option<&'static str> {
    if !app.session.is_open() {
        Some("Open a level first")
    } else if running(app) {
        Some("Matches are being played: stop them first")
    } else {
        None
    }
}

pub(super) fn stop_off(app: &App) -> Option<&'static str> {
    (!running(app)).then_some("No match is being played")
}

pub(super) fn run(app: &mut App) -> Option<&'static str> {
    let off = run_off(app);
    if off.is_none() {
        app.playtest_ask.run();
    }
    off
}

pub(super) fn stop(app: &mut App) -> Option<&'static str> {
    let off = stop_off(app);
    if off.is_none() {
        let id = app.playtest.run.clone();
        app.playtest_ask.stop(&id);
    }
    off
}

/// The World with its Playtest pane.
pub(super) fn to_world(app: &mut App) -> Option<&'static str> {
    (!app.choose_level_tab(LevelTab::Playtest)).then_some("Open a level first")
}

/// The view's tools: whether to run, to stop, and to go to the World.
pub(super) fn tools(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let (mut go, mut end) = (false, false);
    let does = "Plays the matches Setup asks for, out of sight and with no game of yours";
    if Tool::new("playtest-run", Icon::Play, "Run", does).key(Bound::Own("P")).off(run_off(cx.app)).show(ui) {
        go = true;
    }
    bar::next(ui);
    if Tool::new("playtest-stop", Icon::Stop, "Stop", "Ends the matches. Those that finished keep their result").key(Bound::Own("X")).off(stop_off(cx.app)).show(ui) {
        end = true;
    }
    bar::gap(ui);
    let off = (!cx.app.session.is_open()).then_some("Open a level first");
    let world = Tool::new("playtest-world", Icon::Level, "Show in the World", "Opens the level with the marks the matches left").key(Bound::Own("W")).off(off).show(ui);
    if go {
        run(cx.app);
    } else if end {
        stop(cx.app);
    } else if world {
        to_world(cx.app);
    }
}

/// What the next run is asked to be.
pub(super) fn setup(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    if cx.app.session.is_open() {
        cx.app.poll_readiness();
    }
    let ready: Vec<&'static str> = match &cx.app.readiness.report {
        Some(Ok(report)) => report.ready.iter().filter(|r| r.ok).map(|r| r.game_type).collect(),
        _ => Vec::new(),
    };
    let ask = &mut cx.app.playtest_ask;
    Area::here(ui, cx.room).scroll(ui, "##playtest-setup", |column| column.put(|width| {
        let wide = width >= size::RIGHT.1[1];
        // None, each type the level is ready for, the script, then the
        // practice.
        let mut words = vec!["Every type it is ready for"];
        words.extend(&ready);
        words.extend(["The script in the rules editor", "Superbounce practice"]);
        let on = match ask.game_type.as_deref() {
            None => 0,
            Some(SCRIPT) => words.len() - 2,
            Some(SUPERBOUNCE) => words.len() - 1,
            Some(name) => ready.iter().position(|r| *r == name).map_or(words.len(), |n| n + 1),
        };
        let tip = Tip::new("Game type", "What the matches are. A type the level is not ready for is not listed");
        let other = ask.game_type.clone().unwrap_or_default();
        if let Some(n) = choice(ui, wide, "playtest-type", tip, &words, on, 0, &other) {
            ask.game_type = match n {
                0 => None,
                n if n == words.len() - 2 => Some(SCRIPT.into()),
                n if n == words.len() - 1 => Some(SUPERBOUNCE.into()),
                n => Some(ready[n - 1].into()),
            };
        }
        let base = Ask::default();
        let tip = Tip::new("Matches", "How many of each type. Eight or more tell a habit from luck");
        whole(ui, wide, "playtest-seeds", tip, &mut ask.seeds, base.seeds, MAX_SEEDS);
        let tip = Tip::new("Minutes", "How long a match lasts at most, in the game's own time");
        whole(ui, wide, "playtest-minutes", tip, &mut ask.minutes, base.minutes, MAX_MINUTES);
        let tip = Tip::new("Bots", "How many play in each match, from 2");
        whole(ui, wide, "playtest-bots", tip, &mut ask.bots, base.bots, *BOTS.end());
        ask.bots = ask.bots.max(*BOTS.start());
        let words = Films::ALL.map(Films::words);
        let on = Films::ALL.iter().position(|f| *f == ask.films).unwrap_or(0);
        let tip = Tip::new("Films", "Which matches can be watched as they were, with every model. A film takes room on the disc");
        if let Some(n) = choice(ui, wide, "playtest-films", tip, &words, on, 0, "") {
            ask.films = Films::ALL[n];
        }
        words_in(ui, "The level is played as it is saved, so save your changes first.");
    }));
}

/// How the matches stand, in a line, and how far they are.
fn said(app: &App) -> (Level, String, Option<f32>) {
    let shown = &app.playtest;
    let Some(run) = shown.current_run() else {
        return (Level::Info, format!("Run {}", shown.run), None);
    };
    if let Some(step) = run.preparing {
        return (Level::Info, step.words().to_owned(), None);
    }
    if let Some(why) = &run.why {
        return (Level::Warning, format!("The matches did not begin: {why}"), None);
    }
    let (done, all) = (run.done(), run.total());
    let far = done as f32 / all.max(1) as f32;
    let failed = run.failed().len();
    let fast = run.speedup().map_or_else(String::new, |x| format!(", {}", speed(x)));
    match shown.state {
        "running" => (Level::Info, format!("{done} of {} played{fast}", plural(all, "match", "matches")), Some(far)),
        _ if failed > 0 => (Level::Warning, format!("{} played, {failed} failed", plural(done, "match", "matches")), None),
        "done" => (Level::Done, format!("All {} played{fast}", plural(all, "match", "matches")), None),
        state => (Level::Info, format!("{done} of {} played, then {state}", plural(all, "match", "matches")), None),
    }
}

impl Matches {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !cx.app.playtest.is_shown() {
            let (words, hint) = if cx.app.session.is_open() {
                ("No match has been played", "Pick the game type and how many matches in Setup, then Run")
            } else {
                ("No level is open", "Open one from the Library, then have its bots play it")
            };
            feedback::empty(ui, "playtest-none", Icon::Bot, words, hint, None, cx.room);
            return;
        }
        let mut page = Dock::new(ui, Area::here(ui, cx.room));
        let (level, words, far) = said(cx.app);
        page.top(size::PANE_TOOLS, |area| self.head(cx, area.width()));
        page.top(size::row() + 2.0 * space::GROUP, |area| {
            area.pad(Pad::sides(space::EDGE, space::GROUP)).draw(ui, |line| feedback::message(ui, level, &words, line.width()));
        });
        if let Some(far) = far {
            page.gap(space::GROUP).top(space::GROUP, |area| feedback::progress(ui, area.width(), Some(far)));
        }
        let shown = &cx.app.playtest;
        let mut watch = None;
        page.rest().scroll(ui, "##playtest-result", |column| {
            // Its first line is the head's.
            for line in rows(shown).iter().skip(1) {
                column.inset(Pad::sides(space::EDGE, 0.0), |inset| inset.put(|width| match line.tone {
                    Tone::Plain => paragraph(ui, &line.text, t::TEXT, width),
                    Tone::Dim => paragraph(ui, &line.text, t::DIM, width),
                    Tone::Warn => feedback::explain(ui, Level::Warning, &line.text, width),
                }));
            }
            watch = column.put(|_| {
                let run = shown.current_run()?;
                self.results(ui, run, &shown.game_type).map(|id| (run.id.clone(), id))
            });
        });
        if let Some((run, id)) = watch {
            cx.app.playtest_ask.watch(&run, &id);
        }
    }

    fn results(&mut self, ui: &Ui, run: &Run, game_type: &str) -> Option<String> {
        let now: Vec<&JobId> = run.going().filter(|j| j.game_type == game_type || game_type.is_empty()).collect();
        let mut watch = None;
        if !now.is_empty() {
            group(ui, "Being played");
            watch = going_rows(ui, &now);
        }
        let played = run.matches().filter(|(j, ..)| j.game_type == game_type).count();
        if played > 0 && opens(ui, "playtest-played", "Matches that were played", &played.to_string(), &mut self.played) {
            watch = played_rows(ui, run, game_type).or(watch);
        }
        if !run.failed().is_empty() && opens(ui, "playtest-failed", "Matches that failed", &run.failed().len().to_string(), &mut self.failed) {
            failed_rows(ui, run);
        }
        watch
    }

    /// Which game type's result is on show, and which run and build it is.
    fn head(&self, cx: &mut Cx<'_, '_>, w: f32) {
        let ui = cx.ui;
        let shown = &cx.app.playtest;
        let words = format!("Run {}, build {}", shown.run, shown.build);
        let types: Vec<String> = shown.current_run().map(|r| r.game_types.clone()).unwrap_or_default();
        let (run, on) = (shown.run.clone(), types.iter().position(|g| *g == shown.game_type));
        let mut to = None;
        bar::pane_tools(ui, w, ui.calc_text_size(&words)[0].ceil() + space::EDGE, |end| match end {
            bar::End::Left => match types.as_slice() {
                [] => {}
                [one] => bar::said(ui, one),
                more => {
                    let more: Vec<&str> = more.iter().map(String::as_str).collect();
                    let tip = Tip::new("Game type", "Whose matches are read here and marked in the World");
                    let shown = on.map_or("", |n| more[n]);
                    to = Combo::new("playtest-shown", tip, shown, size::LIST_SIDE_MIN).bar().choose(ui, &more, on.unwrap_or(more.len()));
                }
            },
            bar::End::Right => bar::said(ui, &words),
        });
        if let Some(name) = to.and_then(|n| types.get(n)) {
            cx.app.playtest_ask.show(&run, name);
        }
    }
}

/// What a match is called in a list of its game type's.
fn seeded(job: &JobId) -> String {
    format!("Seed {}{}", job.seed, if job.swapped { ", sides swapped" } else { "" })
}

/// Each match that is played now and leaves a film. Answers the one that was
/// pressed, to be watched as far as it is.
fn going_rows(ui: &Ui, now: &[&JobId]) -> Option<String> {
    let mut pressed = None;
    for job in now {
        let id = job.id();
        let does = "Watches it in the World while it is played, a few seconds behind it";
        let hit = Row::new(&format!("playtest-now-{id}"), &seeded(job)).list().icon(Icon::Film).of(&job.game_type).does(does).show(ui);
        if hit.clicked || hit.opened {
            pressed = Some(id);
        }
    }
    pressed
}

/// Each match of `game_type` that was played, with what it came to. Answers
/// the one that was pressed, to be gone over in the World.
fn played_rows(ui: &Ui, run: &Run, game_type: &str) -> Option<String> {
    let mut pressed = None;
    for (job, trace, outcome) in run.matches().filter(|(j, ..)| j.game_type == game_type) {
        let id = job.id();
        let name = seeded(job);
        let score = outcome.map(|o| o.score()).unwrap_or_default();
        let long = trace.header.seconds() as u32;
        let fast = outcome.and_then(|o| o.speed()).map_or_else(String::new, |x| format!(", {}", speed(x)));
        let note = format!("{}:{:02}{fast}", long / 60, long % 60);
        let does = "Goes over it in the World: where each bot was and who was killed, with no game";
        let hit = Row::new(&format!("playtest-played-{id}"), &name).list().icon(Icon::Film).of(&score).note(&note).does(does).show(ui);
        if hit.clicked || hit.opened {
            pressed = Some(id);
        }
    }
    pressed
}

/// Each match that failed: why, and what is known of where it was.
fn failed_rows(ui: &Ui, run: &Run) {
    for (n, (one, (_, why))) in failures(run).iter().zip(run.failed()).enumerate() {
        group(ui, &one.title);
        let why = std::iter::once(("Why", why));
        for (what, value) in why.chain(one.rows.iter().map(|(what, value)| (*what, value))) {
            Row::new(&format!("playtest-failed-{n}-{what}"), what).list().note(value).does(value).show(ui);
        }
    }
}
