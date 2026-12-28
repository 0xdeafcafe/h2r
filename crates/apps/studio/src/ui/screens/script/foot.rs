//! Along the foot: what is wrong with the text, what the running game
//! answers, and the working copy an outside editor has.

#[cfg(feature = "native")]
use std::time::{Duration, Instant};

#[cfg(feature = "native")]
use dear_imgui_rs::Key;
use dear_imgui_rs::Ui;

use super::{Wrong, said_of, shown};
#[cfg(feature = "native")]
use crate::app::external::WorkingCopy;
use crate::app::script_edit::{Outcome, Refusal, Report};
#[cfg(feature = "native")]
use crate::app::{Action, App, ScriptAction};
#[cfg(feature = "native")]
use crate::play::need::{self, Need};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
#[cfg(feature = "native")]
use crate::ui::kit::field::TextField;
use crate::ui::kit::findings::{self, Finding};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Pad};
#[cfg(feature = "native")]
use crate::ui::kit::layout::{Dock, Len};
#[cfg(feature = "native")]
use crate::ui::kit::tips::Tip;
#[cfg(feature = "native")]
use crate::ui::kit::tokens::size;
use crate::ui::kit::tokens::space;
#[cfg(feature = "native")]
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

/// `word` for one, `words` for more.
fn many(n: usize, word: &str, words: &str) -> String {
    format!("{n} {}", if n == 1 { word } else { words })
}

/// What a compile did, or a check would do, in a line.
pub(super) fn report(r: &Report) -> String {
    let names: Vec<&str> = r.definitions.iter().map(|(n, _)| n.as_str()).collect();
    let mut out =
        format!("{} {}: {}, {} free after", if r.applied { "Saved" } else { "Nothing is wrong with" }, names.join(", "), many(r.nodes, "node", "nodes"), r.free_nodes);
    if r.grown > 0 {
        out.push_str(&format!(", {} added to the level", many(r.grown, "node", "nodes")));
    }
    if r.new_strings > 0 {
        out.push_str(&format!(", {} of new words", many(r.new_strings, "byte", "bytes")));
    }
    if r.grows && !r.applied {
        out.push_str(". A table grows: Edit > Allow growing full blocks has to be on");
    }
    out
}

/// Explains across the pane, off its edges.
pub(super) fn say(ui: &Ui, level: Level, words: &str) {
    layout::column(ui, |col| {
        col.inset(Pad::sides(space::EDGE, space::ICON), |col| {
            col.put(|w| feedback::explain(ui, level, words, w));
        });
    });
}

/// What is wrong with the text shown. A press goes to it.
pub(super) fn problems(cx: &mut Cx<'_, '_>, wrong: &[Wrong]) {
    let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
    let app = &*cx.app;
    // With no script shown there is nothing to be wrong.
    let Some(answer) = shown(app, |_, _, d| said_of(app, d)) else { return };
    if answer.is_none() && wrong.is_empty() {
        feedback::empty(ui, "script-no-problems", Icon::Done, "Nothing is wrong that shows as you type", "Check asks the compiler, which looks further", None, room);
        return;
    }
    let mut go = None;
    Area::here(ui, room).scroll(ui, "##script-problems", |col| col.put(|_| {
        match answer {
            Some(Outcome::Done(r)) => say(ui, Level::Done, &report(r)),
            Some(Outcome::Failed(why @ (Refusal::Params(_) | Refusal::Refused(_)))) => say(ui, Level::Error, &why.line()),
            _ => {}
        }
        if wrong.is_empty() {
            return;
        }
        findings::head(ui, "script-problems-head", None);
        for (n, w) in wrong.iter().enumerate() {
            let (hit, _) = Finding::new(&format!("script-problem-{n}"), w.level(), &w.words, &w.place()).does("Goes to it in the text").selected(false, focused).show(ui);
            if hit.is_some() {
                go = Some((w.from, w.to));
            }
        }
    }));
    if let Some((from, to)) = go {
        shown(app, |_, _, d| d.select(from, to));
    }
}

/// An expression for the running game, and what it said.
#[derive(Default)]
pub(super) struct Game {
    #[cfg(feature = "native")]
    expression: String,
    /// Asked before there was a game, and when: it is asked again once the
    /// game that starts for it has the level.
    #[cfg(feature = "native")]
    due: Option<(String, Instant)>,
}

/// How long the ask for a game takes to be seen as one that waits.
#[cfg(feature = "native")]
const TAKEN: Duration = Duration::from_secs(2);

#[cfg(not(feature = "native"))]
impl Game {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        feedback::empty(cx.ui, "script-game-none", Icon::Console, "Not in the browser", "The running game works out an expression here, and a page can't reach one", None, cx.room);
    }
}

#[cfg(feature = "native")]
impl Game {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let now = Instant::now();
        let paired = cx.app.game_paired();
        let waiting = need::waiting(cx.app);
        let starts = !paired && need::can_wait(cx.app, Need::Script);
        match &self.due {
            Some((expression, _)) if paired && waiting.is_none() => {
                cx.actions.push(Action::Script(ScriptAction::Eval { expression: expression.clone(), ty: None }));
                self.due = None;
            }
            // It was dropped, or the game did not start.
            Some((_, at)) if waiting.is_none() && now.saturating_duration_since(*at) > TAKEN => self.due = None,
            _ => {}
        }
        let off = if self.due.is_some() {
            Some(waiting.unwrap_or(Need::Script).reason())
        } else if !paired && !starts {
            Some("Play the level first: the running game answers")
        } else if self.expression.trim().is_empty() {
            Some("Type an expression first")
        } else {
            None
        };
        let does = if starts {
            "Starts the game at rest on this level, and asks it once it is ready"
        } else {
            "The running game works it out, with its globals as they are now, and changes nothing"
        };
        let run = Button::new("script-eval-run", "Ask the game", does).beside_field().off(off);
        let run_w = run.natural(ui);
        let mut dock = Dock::new(ui, Area::here(ui, room));
        let narrow = room[0] < size::COMBO_MIN + run_w + space::WORD + 2.0 * space::EDGE;
        let fields_h = if narrow { 2.0 * size::FIELD + space::WORD } else { size::FIELD };
        let ask = dock.top(fields_h + space::EDGE + space::ICON, |area| {
            let controls = area.pad(Pad { top: space::EDGE, bottom: space::ICON, ..Pad::sides(space::EDGE, 0.0) });
            let parts = if narrow {
                controls.rows(&[Len::Is(size::FIELD); 2], space::WORD)
            } else {
                controls.columns(&[Len::REST, Len::Is(run_w)], space::WORD)
            };
            let entered = parts[0].draw(ui, |field| {
                TextField::new("script-eval", Tip::new("Expression", "What to work out, as a script has it"), "An expression, such as (+ 1 2)", field.width()).show(ui, &mut self.expression);
                // Return leaves the field in the frame it is pressed.
                ui.is_item_deactivated() && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter))
            }).unwrap_or(false);
            parts[1].draw(ui, |button| run.width(run_w.min(button.width())).show(ui)).unwrap_or(false) || entered
        }).unwrap_or(false);
        if ask && off.is_none() {
            let expression = self.expression.trim().to_owned();
            if !starts {
                cx.app.pairing.reads_game(now);
                cx.actions.push(Action::Script(ScriptAction::Eval { expression, ty: None }));
            } else {
                match need::ask(cx.app, Need::Script) {
                    Ok(()) => self.due = Some((expression, now)),
                    Err(why) => cx.app.error(why),
                }
            }
        }
        let starting = self.due.is_some().then(|| waiting.unwrap_or(Need::Script).reason());
        dock.rest().scroll(ui, "##script-eval-said", |col| col.put(|_| match &cx.app.scripts.evaluated {
            _ if starting.is_some() => words_in(ui, starting.unwrap_or_default()),
            Some((expression, Ok(value))) => say(ui, Level::Done, &format!("{expression} is {value}")),
            Some((expression, Err(why))) => say(ui, Level::Error, &format!("The game did not answer {expression}: {why}")),
            None if starts => words_in(ui, "No game is running. One starts at rest on this level when you ask."),
            None if !paired => words_in(ui, "No game is running. Play the level, and its scripts and globals can be asked for here."),
            None => words_in(ui, "A script's name in brackets runs it for its value. A global's name alone gives what it holds."),
        }));
    }
}

/// The working copy of the level's scripts, when an editor has one.
#[cfg(feature = "native")]
pub(super) fn copy(app: &App) -> Option<&WorkingCopy> {
    let l = app.scripts_loaded().ok()?;
    app.scripts.external.as_ref().filter(|w| w.map == l.map)
}

/// Whether a script here asked for the last compile. When none did, it was
/// of the working copy.
#[cfg(feature = "native")]
fn compiled_here(app: &App) -> bool {
    app.scripts.drafts.borrow().values().any(|d| d.asked.is_some_and(|a| a.compile == app.scripts.compiles))
}

#[cfg(feature = "native")]
pub(super) fn working(cx: &mut Cx<'_, '_>) {
    let (ui, room) = (cx.ui, cx.room);
    let app = &*cx.app;
    let Some(w) = copy(app) else { return };
    let none = (w.changes.changed.is_empty() && w.changes.added.is_empty()).then_some("Nothing in it has changed");
    let mut act = None;
    Area::here(ui, room).scroll(ui, "##script-copy", |col| {
        col.put(|_| {
            words_in(ui, &w.path.display().to_string());
            say(ui, if w.changes.is_empty() { Level::Info } else { Level::Warning }, &w.summary());
            if w.stale {
                say(ui, Level::Warning, "The level's scripts have changed since it was written. What you changed in it is still there.");
            }
        });
        col.inset(Pad::sides(space::EDGE, space::ICON), |col| col.put(|w| {
            let buttons = [
                Button::new("script-copy-save", "Save to the level", "Compiles what changed in it into the level, as one step to undo").tone(Tone::Primary).off(none),
                Button::new("script-copy-test", "Put it in the test", "Saves it to the level and loads the level again in the running test").off(none.or(app.can_apply_script_to_test().err())),
            ];
            let sizes = buttons.map(|button| [button.natural(ui), size::button()]);
            layout::flow(ui, w, [space::WORD, space::ICON], &sizes, |n, area| {
                if buttons[n].width(area.width()).show(ui) {
                    act = Some(if n == 0 { ScriptAction::CompileWorking } else { ScriptAction::ApplyWorkingToTest });
                }
            });
        }));
        col.put(|_| {
            for (n, p) in w.problems.iter().enumerate() {
                let at = &p.range.start;
                let level = if p.severity == hs::ide::severity::ERROR { Level::Error } else { Level::Warning };
                Finding::new(&format!("script-copy-problem-{n}"), level, &p.message, &format!("{}:{}", at.line + 1, at.character + 1)).does("In the working copy").show(ui);
            }
            if !compiled_here(app) {
                match &app.scripts.compile {
                    None => {}
                    Some(Outcome::Done(r)) => say(ui, Level::Done, &report(r)),
                    Some(Outcome::Failed(Refusal::Problems(all))) => {
                        for (n, m) in all.iter().enumerate() {
                            Finding::new(&format!("script-copy-refused-{n}"), Level::Error, &m.text, &format!("{}:{}", m.line, m.column))
                                .does("In the working copy")
                                .show(ui);
                        }
                    }
                    Some(Outcome::Failed(why)) => say(ui, Level::Error, &why.line()),
                }
            }
        });
    });
    cx.actions.extend(act.map(Action::Script));
}
