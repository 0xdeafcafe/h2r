//! The Game pane (docs/apps/studio/design/game-types.md, "In the game"):
//! how the script goes into the running match, the match with its score and
//! options, what the script did last, how the last reload went, and what the
//! game says of the script it plays (`rules.state`, `rules.watch`).

use agent_proto::rules::{Labelled, ReloadMode, State};
use dear_imgui_rs::Ui;

use super::super::parts::words_in;
use super::super::tag::try_it;
use super::options;
use super::text::NO_STOPS;
use crate::app::props::{team_name, team_swatch};
use crate::app::rules_edit::watch::Side;
use crate::app::rules_edit::{self, ReloadState, RulesEditor};
use crate::app::{App, Doc};
use crate::ui::kit::bar;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::held;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::{Cx, Pane, Place};

const MODES: [ReloadMode; 3] = [ReloadMode::Auto, ReloadMode::InPlace, ReloadMode::Restart];
/// How many of the calls the game refused are listed, the newest first.
const REFUSALS: usize = 20;

fn mode_words(mode: ReloadMode) -> &'static str {
    match mode {
        ReloadMode::Auto => "Auto",
        ReloadMode::InPlace => "In place",
        ReloadMode::Restart => "Restart",
    }
}

/// When the script goes into the running match by itself.
const WHEN: [&str; 2] = ["On save", "As I type"];
const WHEN_DOES: [&str; 2] = [
    "A save puts the script in the running match",
    "What you type goes in when you pause and the script builds. Nothing is saved",
];
/// The parts of the pane the picture and the options take at most.
const PICTURE_SHARE: f32 = 0.45;
const OPTIONS_SHARE: f32 = 0.5;
/// The most rows of the score over the options. More scroll below.
const SIDES: usize = 4;
/// What is under the bar of the pane.
const SHOWS: [&str; 2] = ["Match", "Map labels"];
const SHOWS_DOES: [&str; 2] = ["The match with its score and options", "The labelled things of the level, as the match sees them"];

/// What the button that puts it in the game is called and does.
pub(super) fn go(app: &App) -> (&'static str, &'static str) {
    if app.game_paired() {
        ("Update the game", "Puts the script in the running match")
    } else {
        ("Run it in a match", "Starts ick's own game on the open level with the script in it. Seven bots play when you picked none in Play")
    }
}

/// Compiles the script and puts it in the running game: the paired one, or
/// ick's own, started when none runs.
pub(super) fn reload(app: &mut App) {
    if let Some(why) = off(app) {
        app.error(why);
    } else if !app.game_paired() {
        app.preview.beside = true;
        app.dispatch(crate::app::Action::PreviewInGame(Some(Doc::Rules)));
    } else if let Err(why) = app.rules.queue_reload() {
        app.error(format!("Script not reloaded: {why}"));
    }
}

fn restart_button(why: Option<&str>) -> Button<'_> {
    Button::new("rules-restart", "Restart match", "Starts the match again on the same level with the same options and players, with the script as it is here")
        .icon(Icon::Refresh).off(why)
}

/// How wide [`restart`] is with the gap after it.
pub(super) fn restart_width(ui: &Ui, app: &App) -> f32 {
    restart_button(restart_off(app).as_deref()).natural(ui) + bar::gap_width()
}

/// **Restart match**, on the page's bar before a gap.
pub(super) fn restart(ui: &Ui, app: &mut App) {
    let why = restart_off(app);
    if bar::centred(ui, size::button(), || restart_button(why.as_deref()).show(ui))
        && let Err(why) = app.rules.queue_text(None, ReloadMode::Restart)
    {
        app.error(format!("The match was not started again: {why}"));
    }
    bar::gap(ui);
}

/// Why the match can not be started again.
fn restart_off(app: &App) -> Option<String> {
    if !app.game_paired() {
        return Some("No match is running".to_owned());
    }
    off(app)
}

/// The page's pane of the running game.
pub(super) fn pane() -> Option<Pane> {
    Some(Pane::new("game", "Running", Icon::Play, Place::Right))
}

/// Why it cannot be reloaded, when it cannot.
pub(super) fn off(app: &App) -> Option<String> {
    if app.rules.analysis.check.as_ref().is_some_and(|c| !c.ok) {
        return Some("The script does not build: Script problems says why".to_owned());
    }
    if app.game_paired() { None } else { app.in_game_off(Doc::Rules) }
}

/// How the last reload went: how it is meant, a few words, and why, when
/// there is a why.
pub(super) fn went(r: &RulesEditor) -> Option<(Level, String, String)> {
    match &r.reload {
        ReloadState::Idle => None,
        ReloadState::Sending(_) => Some((Level::Info, "Going into the match".to_owned(), String::new())),
        ReloadState::Done(_) => r.went_words().map(|(did, why)| (Level::Done, did, why)),
        ReloadState::Refused(why) => Some((Level::Error, "Not updated".to_owned(), why.clone())),
    }
}

/// A thing the game says of its script.
#[derive(Debug, PartialEq)]
struct Fact {
    icon: Icon,
    words: String,
    note: String,
    does: &'static str,
}

fn fact(icon: Icon, words: impl Into<String>, note: impl Into<String>, does: &'static str) -> Fact {
    Fact { icon, words: words.into(), note: note.into(), does }
}

/// What the game says of the script as a whole. `here` is the hash of the
/// text open here, when it builds.
fn facts(s: &State, here: Option<&str>) -> Vec<Fact> {
    let mut list = Vec::new();
    let name = s.script.as_deref().unwrap_or("The script");
    let version = s.version.map(|v| format!("version {v}")).unwrap_or_default();
    match (&s.stopped, &s.refused) {
        (Some(why), _) => list.push(fact(Icon::Error, format!("{name} stopped: {why}"), version, "An error in the script stopped it")),
        (None, Some(why)) if !s.running => list.push(fact(Icon::Warning, format!("No script runs: {why}"), "", "Why the game runs none")),
        _ if s.running => list.push(fact(Icon::Play, format!("{name} runs"), version, "The game plays by this script")),
        _ => list.push(fact(Icon::Info, "No script runs", "", "The game in front is not played by a script")),
    }
    if s.running
        && let (Some(there), Some(here)) = (&s.hash, here)
    {
        list.push(if there == here {
            fact(Icon::Done, "It is the text open here", "", "The game has the script as it is here")
        } else {
            fact(Icon::Info, "It is not the text open here", "reload to put it in", "The script here has changed since, or is another")
        });
    }
    if let Some(b) = &s.budget {
        let icon = if b.ops > b.limit { Icon::Error } else { Icon::Clock };
        list.push(fact(icon, format!("Tick {}", b.tick), format!("{} of {} ops", b.ops, b.limit), "What the last tick of the script used, of what it may"));
    }
    if s.pending > 0 {
        list.push(fact(Icon::Event, "Calls waiting for the next tick", s.pending.to_string(), "The game makes them where a tick ends"));
    }
    list
}

/// How it goes in, in the page's menu.
pub(super) fn rows(ui: &Ui, app: &mut App) {
    const DOES: [&str; 3] = [
        "Keeps the scores and the players when it can, and starts the match again when it cannot",
        "Never starts the match again. What cannot go in says why",
        "Starts the match again each time",
    ];
    menu::group(ui, "Updating the game");
    let now = app.rules.mode;
    for ((mode, id), does) in MODES.into_iter().zip(["rules-mode-auto", "rules-mode-in-place", "rules-mode-restart"]).zip(DOES) {
        if MenuRow::new(id, mode_words(mode)).does(does).check(mode == now).show(ui) {
            app.rules.mode = mode;
        }
    }
}

/// The steps past a stop, while a match has the script. A handler runs whole,
/// so there is nothing to step.
pub(super) fn steps(ui: &Ui, app: &App) {
    if app.rules.live.runs() {
        bar::gap(ui);
        held::steps(ui, "rules", Some(NO_STOPS));
    }
}

/// How the script stands with the match, in a few words, how bad that is,
/// and what it waits for.
fn stands(r: &RulesEditor, paired: bool) -> (Level, String) {
    let (level, mut words) = match went(r) {
        Some((level, did, why)) if why.is_empty() => (level, format!("{did}.")),
        Some((level, did, why)) => (level, format!("{did}. {why}.")),
        None if paired => (Level::Info, "The match does not have the script yet".to_owned()),
        None => (Level::Info, "No match is running".to_owned()),
    };
    if let Some(waits) = r.waits() {
        let line = r.analysis.diagnostics.iter().filter(|d| rules_edit::severity_name(d.severity) == "error").map(|d| d.range.start.line + 1).min();
        let waits = match line.filter(|_| r.live.as_typed) {
            Some(line) => format!("Line {line} waits until it is finished"),
            None => waits.to_owned(),
        };
        words = format!("{words} {waits}.");
    }
    (level, words)
}

/// The strip under the text: how the script stands with the match, what puts
/// it in, and when it goes in by itself.
pub(super) fn strip(cx: &mut Cx<'_, '_>, dock: &mut Dock<'_>) {
    dock.bottom(size::PANE_TOOLS, |area| strip_in(cx, area.width()));
}

fn strip_in(cx: &mut Cx<'_, '_>, width: f32) {
    let ui = cx.ui;
    let paired = cx.app.game_paired();
    let (level, words) = stands(&cx.app.rules, paired);
    let why = off(cx.app);
    let (put, does) = go(cx.app);
    let put = Button::new("rules-reload", put, does).key(Bound::Panel("Reload the script into the game")).beside_field().off(why.as_deref());
    let when_w = tabs::segmented_width(ui, &WHEN.map(str::to_owned));
    bar::pane_bar(ui, "rules-strip", width, put.natural(ui) + bar::gap_width() + when_w, |end, _| match end {
        bar::End::Left => feedback::state(ui, "rules-stands", Some(level), &Tip::new(&words, "How the script stands with the running match")),
        bar::End::Right => {
            if bar::centred(ui, size::FIELD, || put.show(ui)) {
                reload(cx.app);
            }
            bar::gap(ui);
            let r = &mut cx.app.rules;
            let when = match (r.live.as_typed, r.reload_on_save) {
                (true, _) => 1,
                (false, true) => 0,
                // Neither: turned off over the agent API.
                (false, false) => WHEN.len(),
            };
            if let Some(n) = bar::centred(ui, size::FIELD, || tabs::segmented_tips(ui, &WHEN, &WHEN_DOES, "rules-game-when", when)) {
                (r.live.as_typed, r.reload_on_save) = (n == 1, true);
            }
        }
    });
}

/// **Last restart 14:02, a new option**, once a text started the match again.
pub(super) fn restarted(r: &RulesEditor) -> Option<String> {
    let (at, why) = r.live.restarted.as_ref()?;
    let ms = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
    let (.., hour, minute) = host_shell::clock::local(ms)?;
    Some(format!("Last restart {hour:02}:{minute:02}, {why}"))
}

/// The match, beside the script. A press goes to it to play.
fn picture(cx: &mut Cx<'_, '_>, area: Area) {
    let ui = cx.ui;
    crate::perf::keep_drawing("the script's match");
    let (texture, shape, words) = match try_it::picture(cx, area.size(), true) {
        Ok(Some((texture, shape))) => (Some(texture), shape, String::new()),
        Ok(None) => (None, area.size(), "Waiting for the game's picture".to_owned()),
        Err(why) => (None, area.size(), why),
    };
    let tip = Tip::new("The match", "Your script plays in it. Click to go there and play");
    let pressed = area.stick(Stick::Centre, shape).draw(ui, |image| {
        let hit = Stage { id: "rules-game-picture", tip, picture: texture, icon: Icon::Play, words: &words, busy: false }.show_as(ui, image.size(), &[], None);
        hit.at.is_some() || hit.touch.key(ui, dear_imgui_rs::Key::Enter)
    });
    if pressed == Some(true) {
        cx.app.preview.focus_game = true;
    }
}

/// **Match** or **Map labels**: what the pane shows of the match.
fn shows(ui: &Ui, side: &mut options::Side) {
    let on = usize::from(side.labels);
    if let Some(n) = bar::centred(ui, size::FIELD, || tabs::segmented_tips(ui, &SHOWS, &SHOWS_DOES, "rules-game-show", on)) {
        side.labels = n == 1;
    }
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, side: &mut options::Side) {
    let ui = cx.ui;
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    let last = went(&cx.app.rules);
    let paired = cx.app.game_paired();
    let own = paired && cx.app.pairing.link.as_ref().is_some_and(|l| l.own.is_some());
    if paired {
        cx.app.rules.said.want();
        cx.app.rules.watch.want();
        if side.labels || !own {
            dock.top(size::PANE_TOOLS, |area| bar::pane_header(ui, area.width(), || shows(ui, side)));
        }
        if side.labels {
            return labels(ui, dock.rest(), &cx.app.rules);
        }
    }
    if own {
        let room = dock.rest();
        let tall = (room.width() * 9.0 / 16.0).min(room.height() * PICTURE_SHARE);
        dock.top(tall, |area| {
            picture(cx, area);
            let over = [tabs::segmented_width(ui, &SHOWS.map(str::to_owned)), size::FIELD];
            area.inset(Stick::TopLeft, over, Pad::all(space::EDGE)).overlay_controls(ui, "rules-game-shows", |_| shows(ui, side));
        });
    }
    let sides = if paired { cx.app.rules.watch.sides() } else { Vec::new() };
    if !sides.is_empty() {
        let shown = sides.len().min(SIDES);
        dock.top(shown as f32 * size::ROW, |area| area.scroll(ui, "##rules-score", |col| col.put(|_| score(ui, &sides))));
    }
    if paired && cx.app.rules.live.runs() {
        let low = dock.gap(size::PANE_GAP).cut(Edge::Top, Len::Part { share: OPTIONS_SHARE, least: 0.0, most: f32::MAX });
        low.draw(ui, |area| {
            let room = std::mem::replace(&mut cx.room, area.size());
            options::draw(cx, side);
            cx.room = room;
        });
    }
    let area = dock.rest();
    if !paired && last.is_none() {
        let why = off(cx.app);
        let hint = why.as_deref().unwrap_or("Run it in a match beside the script and watch it as you write. A game paired in the game link takes it too");
        let act = why.is_none().then_some((go(cx.app).0, go(cx.app).1, Bound::Panel("Reload the script into the game")));
        if area.draw(ui, |area| feedback::empty_keyed(ui, "rules-game-none", Icon::Play, "No game plays it yet", hint, act, area.size())).unwrap_or(false) {
            reload(cx.app);
        }
        return;
    }
    let did = if paired { cx.app.rules.did_last() } else { Vec::new() };
    let r = &cx.app.rules;
    let here = r.analysis.check.as_ref().and_then(|c| c.hash.as_deref());
    let mut go = None;
    area.scroll(ui, "##rules-game", |col| col.put(|_| {
        if !did.is_empty() {
            row::group(ui, "What ran last");
            for (n, d) in did.iter().enumerate() {
                let words = format!("{}, {}", d.words, d.when());
                let line = format!("Line {}", d.line + 1);
                let hit = Row::new(&format!("rules-did-{n}"), &d.handler).list().icon(Icon::Event).of(&words).note(&line)
                    .does("Goes to the line that did it").show(ui);
                if hit.clicked {
                    go = Some(d.line);
                }
            }
            row::group(ui, "The script");
        }
        if let Some((level, words, why)) = &last {
            Row::new("rules-last-reload", words).list().icon(level.icon()).does("How the last reload went").show(ui);
            if !why.is_empty() {
                words_in(ui, why);
            }
        }
        if let Some(waits) = r.waits() {
            words_in(ui, waits);
        }
        let Some(said) = r.said.state() else {
            let words = match r.said.why() {
                Some(why) => format!("The game does not say what it plays: {why}"),
                None if paired => "Asking the game what it plays".to_owned(),
                None => "No game is running".to_owned(),
            };
            return words_in(ui, &words);
        };
        for (n, f) in facts(said, here).iter().enumerate() {
            Row::new(&format!("rules-said-{n}"), &f.words).list().icon(f.icon).note(&f.note).does(f.does).show(ui);
        }
        if !said.blocked.is_empty() {
            row::group(ui, "The map lacks what the script needs");
            for (n, why) in said.blocked.iter().enumerate() {
                Row::new(&format!("rules-blocked-{n}"), why).list().icon(Icon::Error).does("The game ends in its first tick without it").show(ui);
            }
        }
        if !said.errors.is_empty() {
            row::group(ui, "Calls the game refused, the last first");
            for (n, e) in said.errors.iter().rev().take(REFUSALS).enumerate() {
                let words = format!("{}: {}", e.call, e.error);
                let note = format!("tick {}", e.tick);
                Row::new(&format!("rules-refused-{n}"), &words).list().icon(Icon::Warning).note(&note).does("The script went on without it").show(ui);
            }
        }
    }));
    if let Some(line) = go {
        let r = &mut cx.app.rules;
        let at = r.text.split_inclusive('\n').take(line).map(str::len).sum();
        r.jump(at);
    }
}

/// The teams with their colours, or the players, the most points first.
fn score(ui: &Ui, sides: &[Side]) {
    for (n, s) in sides.iter().enumerate() {
        let (id, points) = (format!("rules-side-{n}"), s.score.to_string());
        let row = Row::new(&id, &s.name).list().of(&s.who).note(&points).does("Its score in the match");
        match s.team {
            Some(team) => row.swatch(team_swatch(i64::from(team))).show(ui),
            None => row.icon(Icon::Players).show(ui),
        };
    }
}

/// A labelled thing in words: `flag 2, Blue`.
fn labelled_words(l: &Labelled) -> String {
    let mut words = l.class.clone();
    if let Some(n) = l.number {
        words.push_str(&format!(" {n}"));
    }
    if let Some(team) = l.team {
        words.push_str(&format!(", {}", team_name(i64::from(team))));
    }
    words
}

/// The labelled things of the level, as the match sees them.
fn labels(ui: &Ui, area: Area, r: &RulesEditor) {
    let Some(said) = r.said.state().filter(|s| !s.labelled.is_empty()) else {
        let words = r.said.state().map_or("The match has not said yet", |_| "The script reads no labels, or the level has none");
        area.draw(ui, |area| feedback::empty(ui, "rules-labels-none", Icon::Flag, "No map labels", words, None, area.size()));
        return;
    };
    area.scroll(ui, "##rules-labels", |col| col.put(|_| {
        for (n, l) in said.labelled.iter().enumerate() {
            let does = if l.declared { "The script reads this label" } else { "The script does not declare this label" };
            Row::new(&format!("rules-label-{n}"), &l.label).list().icon(Icon::Flag).note(&labelled_words(l)).dim(!l.declared).does(does).show(ui);
        }
    }));
}

#[cfg(test)]
mod tests {
    use agent_proto::rules::Budget;

    use super::*;

    fn runs() -> State {
        State { running: true, script: Some("Slayer".into()), version: Some(2), hash: Some("ab".into()), ..State::default() }
    }

    #[test]
    fn the_game_says_what_it_plays_and_whether_it_is_the_text_here() {
        let same = facts(&runs(), Some("ab"));
        assert_eq!((same[0].words.as_str(), same[0].note.as_str(), same[1].icon), ("Slayer runs", "version 2", Icon::Done));
        assert_eq!(facts(&runs(), Some("cd"))[1].words, "It is not the text open here");
        assert_eq!(facts(&runs(), None).len(), 1, "a text that does not build is no game's");

        let used = State { budget: Some(Budget { tick: 9, ops: 5, limit: 4, worst_tick: 4 }), pending: 2, ..runs() };
        let used = facts(&used, None);
        assert_eq!((used[1].icon, used[1].note.as_str(), used[2].note.as_str()), (Icon::Error, "5 of 4 ops", "2"));
    }

    #[test]
    fn a_labelled_thing_is_said_with_its_number_and_team() {
        let mut l = Labelled { label: "goal".into(), class: "flag".into(), number: Some(2), team: Some(1), id: 1, declared: true };
        assert_eq!(labelled_words(&l), "flag 2, Blue");
        (l.number, l.team) = (None, None);
        assert_eq!(labelled_words(&l), "flag");
    }

    #[test]
    fn the_strip_says_how_the_script_stands_before_any_match_has_it() {
        let r = RulesEditor::default();
        assert_eq!(stands(&r, false), (Level::Info, "No match is running".to_owned()));
        assert_eq!(stands(&r, true).1, "The match does not have the script yet");
    }

    #[test]
    fn the_match_is_started_again_only_while_one_runs() {
        assert_eq!(restart_off(&App::new()).as_deref(), Some("No match is running"));
    }

    #[test]
    fn a_script_that_stopped_or_never_ran_says_why() {
        let stopped = facts(&State { stopped: Some("line 4: out of ops".into()), ..runs() }, None);
        assert_eq!(stopped[0].words, "Slayer stopped: line 4: out of ops");
        let none = facts(&State { refused: Some("no multiplayer game".into()), ..State::default() }, Some("ab"));
        assert_eq!((none.len(), none[0].words.as_str()), (1, "No script runs: no multiplayer game"));
    }

    #[test]
    fn a_script_that_does_not_build_is_not_reloaded() {
        let mut app = App::new();
        app.rules.set_text("rules \"T\" 1\ntype slayer\n\non kill(victim, killer) {\n    nothing_like_it(victim)\n}\n".to_owned());
        app.rules.refresh();
        assert!(off(&app).is_some_and(|why| why.contains("does not build")));
        reload(&mut app);
        assert_eq!(went(&app.rules), None, "it was never sent");
        app.rules.reload = ReloadState::Refused("no".into());
        let refused = went(&app.rules).unwrap();
        assert_eq!((refused.0, refused.2.as_str()), (Level::Error, "no"));
    }
}
