//! The Game pane (docs/apps/studio/design/game-types.md, "In the game"):
//! how the script goes into the running game, how the last reload went,
//! and what the game says of the script it plays (`rules.state`).

use agent_proto::rules::{ReloadMode, Reloaded, State};

use super::super::parts::words_in;
use crate::app::rules_edit::ReloadState;
use crate::app::{App, Doc};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, toggle};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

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

/// Compiles the script and puts it in the running game: the paired one, or
/// ick's own, started when none runs.
pub(super) fn reload(app: &mut App) {
    if let Some(why) = off(app) {
        app.error(why);
    } else if !app.game_paired() {
        // `off` refuses it in the browser, which starts no game.
        #[cfg(feature = "native")]
        app.dispatch(crate::app::Action::PreviewInGame(Some(Doc::Rules)));
    } else if let Err(why) = app.rules.queue_reload() {
        app.error(format!("Script not reloaded: {why}"));
    }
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
pub(super) fn went(reload: &ReloadState) -> Option<(Level, String, String)> {
    Some(match reload {
        ReloadState::Idle => return None,
        ReloadState::Sending(_) => (Level::Info, "Reloading".to_owned(), String::new()),
        ReloadState::Done(done) => match done.mode {
            Reloaded::InPlace => (Level::Done, format!("Reloaded in place at tick {}", done.tick), String::new()),
            Reloaded::Restarted => (Level::Done, "The game restarted with it".to_owned(), done.reasons.join(". ")),
        },
        ReloadState::Refused(why) => (Level::Error, "Not reloaded".to_owned(), why.clone()),
    })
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

fn tools(cx: &mut Cx<'_, '_>, area: Area) {
    let ui = cx.ui;
    bar::pane_bar(ui, "rules-game-tools", area.width(), 0.0, |end, w| {
        if end != bar::End::Left {
            return;
        }
        let why = off(cx.app);
        let go = Button::new("rules-game-reload", "Reload into the game", "Puts the script in the running game, or starts ick's own with it");
        if bar::centred(ui, size::FIELD, || go.icon(Icon::Play).key(Bound::Panel("Reload the script into the game")).beside_field().off(why.as_deref()).show(ui)) {
            reload(cx.app);
        }
        bar::gap(ui);
        bar::word(ui, "How");
        let r = &mut cx.app.rules;
        let on = MODES.iter().position(|m| *m == r.mode).unwrap_or(0);
        let tip = Tip::new("How it is reloaded", "Auto keeps the scores and the players when it can, and restarts the game when it cannot. In place never restarts, Restart always does");
        if let Some(n) = Combo::new("rules-game-mode", tip, mode_words(r.mode), size::COMBO_MIN.min(w)).bar().choose(ui, &MODES.map(mode_words), on) {
            r.mode = MODES[n];
        }
        bar::gap(ui);
        let tip = Tip::new("Reload on save", "Each save puts the script in the running game as well");
        bar::centred(ui, size::FIELD, || toggle(ui, "rules-game-on-save", &tip, &mut r.reload_on_save, false, None));
    });
}

pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    dock.top(size::PANE_TOOLS, |area| tools(cx, area));
    let area = dock.rest();
    let last = went(&cx.app.rules.reload);
    let paired = cx.app.game_paired();
    if paired {
        cx.app.rules.said.want();
    } else if last.is_none() {
        let why = off(cx.app);
        let hint = why.as_deref().unwrap_or("Reload starts ick's own game with the script in it. A game paired in the game link takes it too");
        let act = why.is_none().then_some(("Reload into the game", "Starts ick's own game with the script in it", Bound::Panel("Reload the script into the game")));
        if area.draw(ui, |area| feedback::empty_keyed(ui, "rules-game-none", Icon::Play, "No game plays it yet", hint, act, area.size())).unwrap_or(false) {
            reload(cx.app);
        }
        return;
    }
    let r = &cx.app.rules;
    let here = r.analysis.check.as_ref().and_then(|c| c.hash.as_deref());
    area.scroll(ui, "##rules-game", |col| col.put(|_| {
        if let Some((level, words, why)) = &last {
            Row::new("rules-last-reload", words).list().icon(level.icon()).does("How the last reload went").show(ui);
            if !why.is_empty() {
                words_in(ui, why);
            }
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
        assert_eq!(went(&app.rules.reload), None, "it was never sent");
        let refused = went(&ReloadState::Refused("no".into())).unwrap();
        assert_eq!((refused.0, refused.2.as_str()), (Level::Error, "no"));
    }
}
