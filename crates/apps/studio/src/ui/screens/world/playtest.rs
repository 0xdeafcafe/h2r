//! The Playtest pane of the World (docs/apps/studio/playtest.md, "Level
//! readiness"): whether the level can be played, game type by game type, and
//! what stands in the way, each finding where it is; Map Review; and the
//! marks that the last matches left in the picture. The matches themselves
//! are asked for in Bots and training.

use dear_imgui_rs::Ui;
use scenario_edit::layers::{LayerId, PlaytestLayer, Preset};

use crate::app::bot_nav::BotNavState;
use crate::app::frame::plural;
use crate::app::playtest_static::{Fix, Kind, Problem, Ready, Report, Superbounce, Target, Verdict, team_name};
use crate::app::playtest_words::{checked_ago, summary};
use crate::app::shell::LinkPage;
use crate::app::training::View;
use crate::app::{Action, App, map_review};
use crate::play::mode::Mode;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool, check};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Pad};
use crate::ui::kit::row::{Row, group};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::parts::{opens, words_in};
use crate::ui::shell::Cx;
use crate::viewport::playtest::{count_shown, refused_shown};

/// The most findings of a kind that are listed.
const MOST: usize = 40;

pub(super) struct Playtest {
    types: bool,
    found: bool,
    marks: bool,
}

impl Default for Playtest {
    fn default() -> Self {
        Self { types: true, found: true, marks: true }
    }
}

/// What a press asked for, done once the pane is drawn.
enum Ask {
    Go(usize),
    Fix(Fix),
    Check,
    Play(&'static str),
    /// Open Map Review, or put it away.
    Review(bool),
    ReviewAgain,
    ReviewGo(usize),
    Page(View),
    Physics(bool),
    LevelChecks,
}

fn act(app: &mut App, ask: Ask) -> Result<(), String> {
    match ask {
        Ask::Go(i) => app.readiness_go(i),
        Ask::Fix(fix) => app.readiness_fix(fix),
        Ask::Check => app.recheck_readiness(),
        Ask::Play(name) => return app.launch_game_type(name).map(drop),
        Ask::Review(open) => {
            app.map_review.open = open;
            if open && !app.map_review.running() && (app.review_stale() || app.map_review.report.is_none()) {
                return app.review_map();
            }
        }
        Ask::ReviewAgain => return app.review_map(),
        Ask::ReviewGo(i) => return app.review_go(i),
        Ask::Page(view) => {
            app.training.view = view;
            app.dispatch(Action::Go(crate::app::shell::Dest::Key(LinkPage::Training.key().into())));
        }
        Ask::Physics(open) => app.physics_lab.open = open,
        Ask::LevelChecks => app.open_link_page(LinkPage::LevelChecks),
    }
    Ok(())
}

/// The pane's tools.
pub(super) fn tools(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let mut ask = None;
    let mut lab = cx.app.physics_lab.open;
    bar::pane_tools(ui, cx.room[0], size::TOOL, |end| match end {
        bar::End::Left => {
            let none = (!cx.app.session.is_open()).then_some("Open a level first");
            let busy = none.or(cx.app.readiness.pending().then_some("It is being checked"));
            if Tool::new("playtest-check", Icon::Repeat, "Check again", "Checks the level now. It is checked after each change too").off(busy).show(ui) {
                ask = Some(Ask::Check);
            }
            bar::gap(ui);
            if Tool::new("playtest-matches", Icon::Bot, "Play matches", "Opens Bots and training, where the bots play the level").show(ui) {
                ask = Some(Ask::Page(View::Playtest));
            }
            bar::next(ui);
            if Tool::new("playtest-spots", Icon::Target, "Try the superbounces", "Opens Bots and training, where Spartans try each spot").show(ui) {
                ask = Some(Ask::Page(View::Superbounce));
            }
        }
        bar::End::Right => {
            if Tool::new("playtest-physics", Icon::Measure, "Physics", "Opens the Physics pane: what moves in the running game, and the shapes a model falls by").on(lab).switch(lab).show(ui) {
                lab = !lab;
                ask = Some(Ask::Physics(lab));
            }
        }
    });
    if let Some(Err(why)) = ask.map(|a| act(cx.app, a)) {
        cx.app.error(why);
    }
}

fn level(verdict: Verdict) -> Level {
    match verdict {
        Verdict::Ready => Level::Done,
        Verdict::NeedsWork => Level::Warning,
        Verdict::CantRun => Level::Error,
    }
}

/// What a fix does.
fn fix_does(fix: Fix) -> String {
    let (what, team) = match fix {
        Fix::AddFlag { team, .. } => ("it", team),
        Fix::AddStart { team } => ("a spawn", team),
    };
    match team {
        Some(t) => format!("Adds {what} near the {} spawns and selects it, to be moved", team_name(t)),
        None => format!("Adds {what} in the middle of the spawns and selects it, to be moved"),
    }
}

/// Words as long as they need to be, with their level's icon.
fn explain(ui: &Ui, level: Level, words: &str) {
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::EDGE, space::ICON), |body| {
            body.put(|width| feedback::explain(ui, level, words, width));
        });
    });
}

fn play_checks(ui: &Ui, ask: &mut Option<Ask>) {
    group(ui, "Level checks");
    let open = Button::new("play-check-page", "Level checks", "Opens the checks for Halo, Halo 2 and Halo 3");
    if inset_button(ui, space::EDGE, space::ICON, open) {
        *ask = Some(Ask::LevelChecks);
    }
}

fn head(ui: &Ui, app: &App) {
    let r = &app.readiness;
    match &r.report {
        Some(Ok(report)) => {
            let (good, words) = summary(report);
            explain(ui, if good { Level::Done } else { Level::Warning }, &words);
            let when = if r.pending() { "Checking now".to_owned() } else { r.checked.map_or_else(String::new, |t| checked_ago(t.elapsed().as_secs())) };
            if !when.is_empty() {
                words_in(ui, &when);
            }
        }
        Some(Err(why)) => explain(ui, Level::Error, &format!("The level could not be checked: {why}")),
        None if app.bot_nav_state() == BotNavState::Loading => explain(ui, Level::Info, "The bots' floor is being read"),
        None => explain(ui, Level::Info, "The level is being checked"),
    }
}

/// The game types, those that need work first.
fn in_order(report: &Report) -> Vec<&Ready> {
    let mut all: Vec<&Ready> = report.ready.iter().chain(report.superbounce.as_ref().map(|s| &s.ready)).collect();
    all.sort_by_key(|r| match r.verdict() {
        Verdict::CantRun => 0,
        Verdict::NeedsWork => 1,
        Verdict::Ready => 2,
    });
    all
}

fn types(ui: &Ui, report: &Report, ask: &mut Option<Ask>) {
    for r in in_order(report) {
        let verdict = r.verdict();
        let known = report.superbounce.as_ref().filter(|_| r.game_type == Superbounce::NAME).map(Superbounce::note);
        let plays = verdict == Verdict::Ready && Mode::for_game_type(r.game_type).is_some();
        let id = format!("playtest-type-{}", r.game_type);
        let play = format!("Starts the game in {} on this level", r.game_type);
        let mut row = Row::new(&id, r.game_type).list().icon(level(verdict).icon()).note(known.as_deref().unwrap_or(verdict.label()));
        if plays {
            row = row.trail(Icon::Play, "Play", &play);
        }
        if row.show(ui).trail {
            *ask = Some(Ask::Play(r.game_type));
        }
        for (n, need) in r.needs.iter().enumerate() {
            explain(ui, if need.blocks { Level::Error } else { Level::Warning }, &need.text);
            if let Some(detail) = &need.detail {
                words_in(ui, detail);
            }
            let Some(fix) = need.fix else { continue };
            let id = format!("{id}-fix-{n}");
            let does = fix_does(fix);
            let button = Button::new(&id, fix.label(), &does).tone(Tone::Link);
            if inset_button(ui, space::EDGE + size::ICON + space::ICON, 0.0, button) {
                *ask = Some(Ask::Fix(fix));
            }
        }
    }
}

/// What is wrong in the level, by kind. A row goes there.
fn found(ui: &Ui, app: &App, report: &Report, focused: bool, ask: &mut Option<Ask>) {
    if report.problems.is_empty() {
        explain(ui, Level::Done, "Every spawn reaches the others, and nothing is stranded or in sight");
        return;
    }
    for kind in Kind::ALL {
        let of: Vec<(usize, &Problem)> = report.problems.iter().enumerate().filter(|(_, p)| p.kind == kind).collect();
        if of.is_empty() {
            continue;
        }
        group(ui, &format!("{}: {}", kind.heading(), of.len()));
        for &(i, p) in of.iter().take(MOST) {
            let name = match p.target {
                Some(Target::Placement(block, index)) => app.session.scenario().map(|s| s.label(block, index)),
                _ => None,
            };
            let off = p.at.is_none().then_some("It is in no one place");
            let on = app.readiness.focus == Some(i);
            let id = format!("playtest-found-{i}");
            let row = Row::new(&id, &p.plain).list().icon(Icon::Warning).note(name.as_deref().unwrap_or("")).does("Shows where it is in the picture").off(off);
            if row.selected(on, focused).show(ui).clicked {
                *ask = Some(Ask::Go(i));
            }
        }
        if of.len() > MOST {
            words_in(ui, &format!("And {} more.", of.len() - MOST));
        }
    }
}

/// What Map Review's findings are about, in the order they are listed.
const ABOUT: [&str; 4] = ["Starts", "Surfaces", "Light", "Ways through"];

fn about(kind: &str) -> usize {
    match kind {
        "lighting" | "dark" => 2,
        "off_mesh" | "unreachable" | "island" | "one_way" | "in_sight" => 3,
        k if k.contains("collision") || k.contains("geometry") => 1,
        _ => 0,
    }
}

/// Map Review: the level as it plays, start by start.
fn review(ui: &Ui, app: &App, focused: bool, ask: &mut Option<Ask>) {
    let review = &app.map_review;
    let again = |ui: &Ui, ask: &mut Option<Ask>| {
        let button = Button::new("review-again", "Review again", "Goes over every start and surface once more").icon(Icon::Repeat);
        if inset_button(ui, space::EDGE, 0.0, button) {
            *ask = Some(Ask::ReviewAgain);
        }
    };
    if review.running() {
        explain(ui, Level::Info, "Going over the starts, the ways through, the surfaces and the lightmaps");
        return;
    }
    if app.review_stale() {
        explain(ui, Level::Warning, "The level changed since. Review it again to see where things are");
        return again(ui, ask);
    }
    let Some(report) = &review.report else {
        explain(ui, Level::Info, "The level has not been reviewed");
        return again(ui, ask);
    };
    let (errors, warnings) = report.counts();
    let level = if errors > 0 { Level::Error } else if warnings > 0 { Level::Warning } else { Level::Done };
    explain(ui, level, &format!("{}, {} at {}", plural(errors, "error", "errors"), plural(warnings, "warning", "warnings"), plural(report.starts, "start", "starts")));
    words_in(ui, "Light is read from the lightmaps alone, without moving lights or exposure.");
    for why in &report.skipped {
        explain(ui, Level::Info, &format!("Not checked: {why}"));
    }
    for (n, title) in ABOUT.iter().enumerate() {
        let mut of: Vec<(usize, &map_review::Finding)> = report.findings.iter().enumerate().filter(|(_, f)| about(f.kind) == n).collect();
        if of.is_empty() {
            continue;
        }
        of.sort_by_key(|(_, f)| f.severity != "error");
        group(ui, &format!("{title}: {}", of.len()));
        for (i, f) in of {
            let icon = if f.severity == "error" { Icon::Error } else { Icon::Warning };
            let off = f.at.is_none().then_some("It is in no one place");
            let id = format!("review-found-{i}");
            let row = Row::new(&id, &f.message).list().icon(icon).does("Goes there in the picture").off(off);
            if row.selected(review.selected == Some(i), focused).show(ui).clicked {
                *ask = Some(Ask::ReviewGo(i));
            }
        }
    }
    again(ui, ask);
}

fn inset_button(ui: &Ui, left: f32, top: f32, button: Button<'_>) -> bool {
    layout::column(ui, |column| {
        column.inset(Pad { left, top, right: space::EDGE, bottom: space::ICON }, |body| {
            body.put(|width| button.width(button.natural(ui).min(width)).show(ui))
        })
    })
}

/// The marks the matches on show left in the picture, a switch each.
fn marks(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let mut layers = app.layers.clone();
    let mut changed = false;
    let button = Button::new("marks-all", "Show them all", "Shows each kind of mark, and puts the other layers away").icon(Icon::Show);
    if inset_button(ui, space::EDGE, space::ICON, button) {
        layers.apply(Preset::Playtest);
        changed = true;
    }
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::EDGE, 0.0), |body| {
            for layer in PlaytestLayer::ALL {
                let id = LayerId::Playtest(layer);
                let mut on = layers.visible(id);
                let why = refused_shown(layer, &app.playtest);
                let marks = plural(count_shown(layer, &app.playtest), "mark", "marks");
                let name = format!("{}: {marks}", layer.label());
                let tip = Tip::new(&name, why.as_deref().unwrap_or("Shows or hides these in the picture"));
                if body.put(|_| check(ui, &format!("marks-{}", id.id()), &tip, &mut on, false, None)) {
                    layers.set(id, on);
                    changed = true;
                }
                body.space((size::ROW - size::button()).max(0.0));
            }
        });
    });
    if changed {
        actions.push(Action::SetLayers(layers));
    }
}

impl Playtest {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, focused) = (cx.ui, cx.focused);
        if !cx.app.session.is_open() {
            feedback::empty(ui, "playtest-no-level", Icon::Level, "No level is open", "Open one to see whether it can be played", None, cx.room);
            return;
        }
        cx.app.poll_readiness();
        if cx.app.map_review.open
            && let Err(why) = cx.app.poll_map_review(false)
        {
            cx.app.error(why);
        }
        let app = &*cx.app;
        let actions = &mut *cx.actions;
        let mut ask = None;
        Area::here(ui, cx.room).scroll(ui, "##world-playtest", |column| column.put(|_| {
            play_checks(ui, &mut ask);
            head(ui, app);
            if let Some(Ok(report)) = &app.readiness.report {
                let ready = report.ready.iter().filter(|r| r.verdict() == Verdict::Ready).count();
                if opens(ui, "playtest-types", "Game types", &format!("{ready} of {} ready", report.ready.len()), &mut self.types) {
                    types(ui, report, &mut ask);
                }
                if opens(ui, "playtest-found", "In the level", &report.problems.len().to_string(), &mut self.found) {
                    found(ui, app, report, focused, &mut ask);
                }
            }
            let (was, mut open) = (app.map_review.open, app.map_review.open);
            if opens(ui, "playtest-review", "Map Review", "", &mut open) && was {
                review(ui, app, focused, &mut ask);
            }
            if open != was {
                ask = Some(Ask::Review(open));
            }
            if app.playtest.is_shown() && opens(ui, "playtest-marks", "Marks of the matches", &format!("run {}", app.playtest.run), &mut self.marks) {
                marks(ui, app, actions);
            }
        }));
        if let Some(Err(why)) = ask.map(|a| act(cx.app, a)) {
            cx.app.error(why);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_finding_of_a_review_is_under_what_it_is_about() {
        let of = |kind: &str| ABOUT[about(kind)];
        assert_eq!(["low_headroom", "broken_collision", "dark", "lighting", "unreachable"].map(of), ["Starts", "Surfaces", "Light", "Light", "Ways through"]);
    }

    #[test]
    fn a_fix_says_where_it_goes_in_one_line() {
        for fix in [Fix::AddFlag { flag_type: 0, team: Some(0) }, Fix::AddStart { team: None }, Fix::AddStart { team: Some(1) }] {
            let said = fix_does(fix);
            assert!(said.len() <= 90 && !said.ends_with('.'), "{said}");
        }
    }
}
