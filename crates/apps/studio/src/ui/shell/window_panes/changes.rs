//! The Changes pane at the foot: every edit that is not saved, and while a
//! game runs, where each change stands in it
//! (docs/apps/studio/game-view.md, "Changes while the game runs").
//!
//! The tab's count, the rows and the words over them are all of one
//! [`Book`], so they can't disagree. What the game has said comes from
//! `window_panes::facts`: the native build's, or nothing in the browser.

use serde_json::Value;

use crate::app::frame::plural;
use crate::app::pending_edits::PendingEdit;
use crate::app::{Action, App};
use crate::ui::Studio;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Button;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Column, Rows};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::feedback;
use crate::ui::shell::Cx;
use crate::ui::shell::window_panes;

/// Where a change stands in the running game, and why where that is not
/// plain.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::ui) enum InGame {
    /// The game said it has it.
    Live,
    /// The game takes it as the level loads.
    NextLoad(String),
    /// The game has not said it has it.
    NotSent(String),
    /// The game turned it down.
    Refused(String),
}

impl InGame {
    pub(in crate::ui) fn word(&self) -> &'static str {
        match self {
            Self::Live => "Live",
            Self::NextLoad(_) => "Next load",
            Self::NotSent(_) => "Not sent",
            Self::Refused(_) => "Refused",
        }
    }

    /// What the row says of it while the pointer is there.
    fn why(&self) -> &str {
        match self {
            Self::Live => "The game has it now",
            Self::NextLoad(why) | Self::NotSent(why) | Self::Refused(why) => why,
        }
    }

    fn ink(&self) -> [f32; 4] {
        match self {
            Self::Live => t::OK,
            Self::NextLoad(_) => t::GOLD,
            Self::NotSent(_) => t::DIM,
            Self::Refused(_) => t::ERROR,
        }
    }
}

/// One change as the running game has it.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::ui) struct Fact {
    pub id: String,
    pub name: String,
    pub state: InGame,
    /// It is one of the open level's unsaved edits.
    pub unsaved: bool,
    /// What opens the field or the placement it is of.
    pub go: Option<Value>,
    /// What becomes of it as the game stops, where it is not in the level.
    pub stops: &'static str,
}

/// What the running game says of the changes.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::ui) struct Facts {
    pub rows: Vec<Fact>,
    /// The open level has edits that none of the rows is of.
    pub untold: bool,
    /// What an edit no row is of says.
    pub silent: String,
    /// A change waits for the level to load again: the button for that, off
    /// with why where the game can't now.
    pub reload: Option<Option<String>>,
}

/// What pressing a row opens.
#[derive(Clone, Debug, PartialEq)]
enum Opens {
    Edit,
    Place(Value),
    Package(String),
    Nothing,
}

/// A row of the table.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    id: String,
    name: String,
    icon: Icon,
    /// The unsaved edit it is, or is part of.
    edit: Option<PendingEdit>,
    state: Option<InGame>,
    stops: &'static str,
    keep: String,
    opens: Opens,
}

/// Everything the pane shows.
#[derive(Clone, Debug, Default, PartialEq)]
struct Book {
    lines: Vec<Line>,
    /// A game runs: the table says where each change stands in it.
    game: bool,
    reload: Option<Option<String>>,
}

/// The level's own steps that have a row each. What is under them has one
/// row between them.
const STEPS: usize = 50;

const SAVED_WAITS: &str = "It is saved. The game reads it as the level loads";

impl Book {
    fn of(studio: &mut Studio, app: &mut App) -> Self {
        let facts = window_panes::facts(studio, app);
        let edits = app.unsaved_rows();
        let steps = window_panes::level_steps(app).collect();
        let saved = app.changes_waiting().map(|(package, change)| (package.to_owned(), change.to_owned())).collect();
        Self::with(app, edits, steps, saved, facts)
    }

    /// `steps` is what was done to the open level since it was saved.
    fn with(app: &App, edits: Vec<(PendingEdit, String)>, steps: Vec<(u64, String)>, saved: Vec<(String, String)>, facts: Option<Facts>) -> Self {
        let mut book = Self { game: facts.is_some(), reload: facts.as_ref().and_then(|f| f.reload.clone()), ..Self::default() };
        let mut facts = facts;
        for (n, (edit, name)) in edits.into_iter().enumerate() {
            let keep = edit.kept_in(app);
            let stops = if edit.is_level() { "Stays in the level" } else { "Stays here, not saved" };
            let whole = match &mut facts {
                // With no game to say what each came to, a step is a row.
                None if edit.is_level() && !steps.is_empty() => {
                    let mut add = |id: String, name: String| {
                        book.lines.push(Line { id, name, icon: Icon::Save, edit: Some(edit.clone()), state: None, stops, keep: keep.clone(), opens: Opens::Edit });
                    };
                    for (serial, step) in steps.iter().take(STEPS) {
                        add(format!("footer-step-{serial}"), step.clone());
                    }
                    if steps.len() > STEPS {
                        add("footer-steps-older".into(), format!("{} before those", plural(steps.len() - STEPS, "edit", "edits")));
                    }
                    false
                }
                Some(facts) if edit.is_level() => {
                    for fact in std::mem::take(&mut facts.rows) {
                        if !fact.unsaved {
                            facts.rows.push(fact);
                            continue;
                        }
                        book.lines.push(Line {
                            id: fact.id,
                            name: fact.name,
                            icon: Icon::Save,
                            edit: Some(edit.clone()),
                            state: Some(fact.state),
                            stops,
                            keep: keep.clone(),
                            opens: fact.go.map_or(Opens::Edit, Opens::Place),
                        });
                    }
                    facts.untold
                }
                _ => true,
            };
            if whole {
                let state = facts.as_ref().map(|facts| InGame::NotSent(facts.silent.clone()));
                book.lines.push(Line { id: format!("footer-unsaved-{n}"), name, icon: Icon::Save, edit: Some(edit), state, stops, keep, opens: Opens::Edit });
            }
        }
        for fact in facts.into_iter().flat_map(|facts| facts.rows) {
            book.lines.push(Line {
                id: fact.id,
                name: fact.name,
                icon: Icon::Play,
                edit: None,
                state: Some(fact.state),
                stops: fact.stops,
                keep: "Nothing to save".into(),
                opens: fact.go.map_or(Opens::Nothing, Opens::Place),
            });
        }
        for (package, change) in saved {
            book.lines.push(Line {
                id: format!("footer-waiting-{package}-{change}"),
                icon: Icon::Refresh,
                edit: None,
                state: Some(InGame::NextLoad(SAVED_WAITS.into())),
                stops: "Stays in the package",
                keep: format!("Saved in {}", app.changes_name(&package)),
                opens: Opens::Package(package),
                name: change,
            });
        }
        book
    }

    fn unsaved(&self) -> usize {
        self.lines.iter().filter(|line| line.edit.is_some()).count()
    }

    fn columns(&self) -> Vec<Column<'static>> {
        let column = |title, width| Column { title, width, right: false };
        if self.game {
            vec![column("Change", 0.0), column("In the game", 112.0), column("When you stop", 168.0), column("Where to keep it", 208.0)]
        } else {
            vec![column("Change", 0.0), column("Where to keep it", 208.0)]
        }
    }
}

/// How many rows the pane has, which is what its tab says.
pub(in crate::ui::shell) fn count(studio: &mut Studio, app: &mut App) -> usize {
    Book::of(studio, app).lines.len()
}

pub(in crate::ui::shell) fn draw(cx: &mut Cx<'_, '_>) {
    let book = Book::of(cx.studio, cx.app);
    if book.lines.is_empty() {
        return feedback::quiet(cx.ui, "Nothing changed yet", cx.room);
    }
    let ui = cx.ui;
    let columns = book.columns();
    let mut pane = Dock::new(ui, Area::here(ui, cx.room));
    pane.top(size::PANE_TOOLS, |head| tools(cx, &book, head.width()));
    pane.top(size::BAND, |_| Rows::default().within(ui, || row::table_labels(ui, &columns)));
    pane.fill(|room| {
        Rows::default().scroll(ui, "##changes", room.size(), || {
            for line in &book.lines {
                show(cx, line, &book, &columns);
            }
        });
    });
}

fn tools(cx: &mut Cx<'_, '_>, book: &Book, width: f32) {
    let ui = cx.ui;
    let reload = book.reload.as_ref().map(|off| {
        Button::new("changes-reload", "Reload level", "Loads the level again with every change. It ends the round").icon(Icon::Refresh).off(off.as_deref())
    });
    bar::pane_tools(ui, width, reload.map_or(0.0, |b| b.natural(ui)), |end| match end {
        End::Left => {
            window_panes::change_tools(cx);
            let unsaved = book.unsaved();
            if unsaved > 0 {
                bar::gap(ui);
                bar::said(ui, &plural(unsaved, "unsaved edit", "unsaved edits"));
            }
        }
        End::Right => {
            if reload.is_some_and(|b| bar::centred(ui, size::button(), || b.show(ui))) {
                window_panes::reload_level(cx.studio);
            }
        }
    });
}

fn show(cx: &mut Cx<'_, '_>, line: &Line, book: &Book, columns: &[Column<'_>]) {
    let ui = cx.ui;
    let state = line.state.as_ref();
    let goes = match line.opens {
        Opens::Edit | Opens::Place(_) => "A click goes to it",
        Opens::Package(_) => "A click opens its package",
        Opens::Nothing => "",
    };
    let does = [state.map_or("", InGame::why), goes].into_iter().filter(|said| !said.is_empty()).collect::<Vec<_>>().join(". ");
    let name = (line.name.as_str(), None);
    let keep = (line.keep.as_str(), None);
    let all = [name, state.map_or(("", None), |s| (s.word(), Some(s.ink()))), (line.stops, None), keep];
    let small = [name, keep];
    let cells = if book.game { &all[..] } else { &small[..] };
    let hit = row::inked_row(ui, &line.id, line.icon, &Tip::new(&line.name, &does), columns, cells, false, cx.focused);
    let mut go = hit.clicked;
    if let Some(_menu) = menu::context(ui, &line.id, &hit) {
        if line.opens != Opens::Nothing && MenuRow::new("changes-go", "Go to it").does(goes).show(ui) {
            go = true;
        }
        if let Some(edit) = &line.edit
            && MenuRow::new("changes-save", "Save it").icon(Icon::Save).does(edit.saves()).show(ui)
        {
            for (_, why) in cx.app.save_pending(std::slice::from_ref(edit)) {
                cx.app.error(why);
            }
        }
    }
    if !go {
        return;
    }
    match (&line.opens, &line.edit) {
        (Opens::Place(target), _) => window_panes::go_to_change(cx.app, target),
        (Opens::Edit, Some(edit)) => cx.app.review_pending(edit),
        (Opens::Package(package), _) => cx.actions.push(Action::OpenAsset { asset: format!("package:{package}"), map: None }),
        _ => {}
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::app::ToolKind;

    fn fact(id: &str, state: InGame, unsaved: bool) -> Fact {
        Fact { id: id.into(), name: id.into(), state, unsaved, go: None, stops: "Goes with the game" }
    }

    fn facts(rows: Vec<Fact>) -> Facts {
        Facts { rows, untold: false, silent: "The game hasn't said it has this".into(), reload: None }
    }

    fn level() -> (PendingEdit, String) {
        (PendingEdit::Tool(ToolKind::Scenario), "Sidewinder".into())
    }

    #[test]
    fn nothing_changed_has_no_rows_and_no_count() {
        let app = App::new();
        assert_eq!(Book::with(&app, app.unsaved_rows(), Vec::new(), Vec::new(), None), Book::default());
    }

    #[test]
    fn one_unsaved_edit_and_no_game_says_only_where_to_keep_it() {
        let app = App::new();
        let book = Book::with(&app, vec![level()], Vec::new(), Vec::new(), None);
        assert_eq!((book.lines.len(), book.unsaved()), (1, 1));
        let titles: Vec<_> = book.columns().iter().map(|c| c.title).collect();
        assert_eq!(titles, ["Change", "Where to keep it"], "nothing about a game that isn't there");
        assert_eq!(book.lines[0].state, None);
        assert!(book.lines[0].keep.starts_with("Save to "), "{}", book.lines[0].keep);
        assert_eq!(book.reload, None, "no Reload with nothing to load it in");
    }

    #[test]
    fn with_no_game_each_step_of_the_level_has_a_row() {
        let app = App::new();
        let steps = |n: u64| (1..=n).rev().map(|n| (n, format!("Place {n}"))).collect::<Vec<_>>();
        let book = Book::with(&app, vec![level()], steps(2), Vec::new(), None);
        assert_eq!(book.lines.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Place 2", "Place 1"]);
        assert_eq!(book.unsaved(), 2);
        let book = Book::with(&app, vec![level()], steps(STEPS as u64 + 3), Vec::new(), None);
        assert_eq!(book.lines.len(), STEPS + 1);
        assert_eq!(book.lines[STEPS].name, "3 edits before those");
    }

    #[test]
    fn a_running_game_says_where_each_change_stands() {
        let app = App::new();
        let told = Facts {
            reload: Some(None),
            ..facts(vec![
                fact("warthog", InGame::Live, true),
                fact("starts", InGame::NextLoad("The game reads these as the level loads".into()), true),
                fact("rifle", InGame::Refused("The engine has no room for it".into()), true),
            ])
        };
        let book = Book::with(&app, vec![level()], Vec::new(), Vec::new(), Some(told));
        let words: Vec<_> = book.lines.iter().map(|l| l.state.as_ref().unwrap().word()).collect();
        assert_eq!(words, ["Live", "Next load", "Refused"], "the level itself has no row beside its own edits");
        assert_eq!(book.unsaved(), 3);
        assert_eq!(book.columns().len(), 4);
        assert_eq!(book.reload, Some(None));
        assert_eq!(book.lines[2].state.as_ref().unwrap().why(), "The engine has no room for it");
        assert!(book.lines.iter().all(|l| l.stops == "Stays in the level"));
    }

    #[test]
    fn what_the_game_has_and_no_edit_holds_still_has_a_row() {
        let app = App::new();
        let book = Book::with(&app, Vec::new(), Vec::new(), vec![("mine".into(), "faster-warthog".into())], Some(facts(vec![fact("journal", InGame::Live, false)])));
        assert_eq!(book.lines.len(), 2);
        assert_eq!(book.unsaved(), 0, "neither is an unsaved edit");
        assert_eq!(book.lines[0].stops, "Goes with the game");
        assert_eq!(book.lines[1].state.as_ref().unwrap().word(), "Next load");
    }

    #[test]
    fn an_edit_the_game_says_nothing_of_is_not_sent() {
        let app = App::new();
        let told = Facts { untold: true, ..facts(vec![fact("warthog", InGame::Live, true)]) };
        let book = Book::with(&app, vec![level()], Vec::new(), Vec::new(), Some(told));
        let words: Vec<_> = book.lines.iter().map(|l| l.state.as_ref().unwrap().word()).collect();
        assert_eq!(words, ["Live", "Not sent"], "the level's other edits keep a row");
    }
}
