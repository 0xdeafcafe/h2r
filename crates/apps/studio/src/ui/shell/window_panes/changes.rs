//! The Changes pane at the foot: every edit that is not saved, and while a
//! game runs, where each change stands in it
//! (docs/apps/studio/game-view.md, "Changes while the game runs").
//!
//! The tab's count, the rows and the words over them are all of one
//! [`Book`], so they can't disagree. What the game has said comes from
//! `window_panes::facts`: the native build's, or nothing in the browser.
//! What was changed during play is a group of its own at the top, a row a
//! change, each to be kept or put back (docs/apps/studio/studio-flow.md, "What
//! was changed during play"). With none there is no group.

use serde_json::Value;

use crate::app::frame::plural;
use crate::app::pending_edits::PendingEdit;
use crate::app::{Action, App};
use crate::ui::Studio;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Act, Column, Rows};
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

    /// The state's name for a program.
    pub(in crate::ui) fn id(&self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::NextLoad(_) => "next_load",
            Self::NotSent(_) => "not_sent",
            Self::Refused(_) => "refused",
        }
    }

    /// What the row says of it while the pointer is there.
    pub(in crate::ui) fn why(&self) -> &str {
        match self {
            Self::Live => "The game has it now",
            Self::NextLoad(why) | Self::NotSent(why) | Self::Refused(why) => why,
        }
    }

    /// How far it is from being in the game.
    fn rank(&self) -> u8 {
        match self {
            Self::Live => 0,
            Self::NextLoad(_) => 1,
            Self::NotSent(_) => 2,
            Self::Refused(_) => 3,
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
    /// The changes made during play it is of ([`Played::id`]).
    pub of: Vec<u64>,
    /// It is of an unsaved edit made before or after as well.
    pub beside: bool,
}

impl Facts {
    /// Where the change `id` made during play stands: the worst of what the
    /// game says of its parts.
    pub(in crate::ui) fn of_played(&self, id: u64) -> InGame {
        let of = self.rows.iter().filter(|fact| fact.of.contains(&id)).map(|fact| &fact.state);
        of.max_by_key(|state| state.rank()).cloned().unwrap_or_else(|| InGame::NotSent(self.silent.clone()))
    }
}

/// One change made during play, not kept or put back yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::ui) struct Played {
    pub id: u64,
    pub name: String,
    /// Why it can't be put back now.
    pub off: Option<String>,
    /// Redo brings it back once it is put back, not Undo.
    pub redo: bool,
    /// What opens what it changed.
    pub go: Option<Value>,
}

/// What was changed during play, the newest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::ui) struct DuringPlay {
    pub changes: Vec<Played>,
    /// The level has other unsaved edits.
    pub others: bool,
    /// Every change of the sky that is not saved is one of these.
    pub sky: bool,
}

/// The pane's groups that are open.
#[derive(Debug)]
pub(in crate::ui::shell) struct Folds {
    played: bool,
    rest: bool,
}

impl Default for Folds {
    fn default() -> Self {
        Self { played: true, rest: true }
    }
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
    /// It was changed during play, and is to be kept or put back.
    played: Option<Played>,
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
        let during = window_panes::during_play(app);
        let steps = window_panes::level_steps(app).collect();
        let saved = app.changes_waiting().map(|(package, change)| (package.to_owned(), change.to_owned())).collect();
        Self::with(app, edits, steps, saved, facts, during)
    }

    /// `steps` is what was done to the open level since it was saved, but
    /// for what is `during` play.
    fn with(
        app: &App, edits: Vec<(PendingEdit, String)>, steps: Vec<(u64, String)>, saved: Vec<(String, String)>, facts: Option<Facts>, during: DuringPlay,
    ) -> Self {
        let mut book = Self { game: facts.is_some(), reload: facts.as_ref().and_then(|f| f.reload.clone()), ..Self::default() };
        let mut facts = facts;
        let level = edits.iter().map(|(edit, _)| edit).find(|edit| edit.is_level()).cloned();
        let all_played = !during.changes.is_empty() && !during.others;
        for played in during.changes {
            let state = facts.as_ref().map(|facts| facts.of_played(played.id));
            book.lines.push(Line {
                id: format!("footer-played-{}", played.id),
                name: played.name.clone(),
                icon: Icon::Save,
                edit: level.clone(),
                state,
                stops: "Stays in the level",
                keep: format!("Save to {}", app.working_summary().name),
                opens: played.go.clone().map_or(Opens::Nothing, Opens::Place),
                played: Some(played),
            });
        }
        if let Some(facts) = &mut facts {
            facts.rows.retain(|fact| fact.of.is_empty() || fact.beside);
        }
        for (n, (edit, name)) in edits.into_iter().enumerate() {
            if during.sky && edit.is_sky() {
                continue;
            }
            let keep = edit.kept_in(app);
            let stops = if edit.is_level() { "Stays in the level" } else { "Stays here, not saved" };
            let whole = match &mut facts {
                // With no game to say what each came to, a step is a row.
                None if edit.is_level() && !steps.is_empty() => {
                    let mut add = |id: String, name: String| {
                        book.lines.push(Line { id, name, icon: Icon::Save, edit: Some(edit.clone()), state: None, stops, keep: keep.clone(), opens: Opens::Edit, played: None });
                    };
                    for (serial, step) in steps.iter().take(STEPS) {
                        add(format!("footer-step-{serial}"), step.clone());
                    }
                    if steps.len() > STEPS {
                        add("footer-steps-older".into(), format!("{} before those", plural(steps.len() - STEPS, "edit", "edits")));
                    }
                    false
                }
                // All of it is in the group.
                None if edit.is_level() && all_played => false,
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
                            played: None,
                        });
                    }
                    facts.untold
                }
                _ => true,
            };
            if whole {
                let state = facts.as_ref().map(|facts| InGame::NotSent(facts.silent.clone()));
                book.lines.push(Line { id: format!("footer-unsaved-{n}"), name, icon: Icon::Save, edit: Some(edit), state, stops, keep, opens: Opens::Edit, played: None });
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
                played: None,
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
                played: None,
            });
        }
        book
    }

    fn unsaved(&self) -> usize {
        self.lines.iter().filter(|line| line.edit.is_some()).count()
    }

    /// How many were changed during play. They come first.
    fn played(&self) -> usize {
        self.lines.iter().take_while(|line| line.played.is_some()).count()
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
    let mut columns = book.columns();
    if book.played() > 0 {
        columns.push(row::acts_column(ui, &[KEEP, PUT_BACK]));
    }
    let mut pane = Dock::new(ui, Area::here(ui, cx.room));
    pane.top(size::PANE_TOOLS, |head| tools(cx, &book, head.width()));
    pane.top(size::BAND, |_| Rows::default().within(ui, || row::table_labels(ui, &columns)));
    pane.fill(|room| {
        Rows::default().scroll(ui, "##changes", room.size(), || {
            let (played, rest) = book.lines.split_at(book.played());
            if played.is_empty() {
                rest.iter().for_each(|line| show(cx, line, &book, &columns));
                return;
            }
            if played_band(cx, played) {
                played.iter().for_each(|line| show(cx, line, &book, &columns));
            }
            if rest.is_empty() {
                return;
            }
            let mut open = cx.studio.chrome.changes.rest;
            if form::band(ui, "changes-rest", "Other changes", &rest.len().to_string(), &mut open) {
                rest.iter().for_each(|line| show(cx, line, &book, &columns));
            }
            cx.studio.chrome.changes.rest = open;
        });
    });
}

const KEEP: &str = "Keep";
const PUT_BACK: &str = "Put back";

/// The heading of what was changed during play, with what is done to all of
/// it. Whether the group is open.
fn played_band(cx: &mut Cx<'_, '_>, played: &[Line]) -> bool {
    let ui = cx.ui;
    let off = played.iter().all(|line| line.played.as_ref().is_some_and(|p| p.off.is_some())).then_some("None of them can be put back now. Each says why");
    let keep = Button::new("changes-keep-all", "Keep all", "Keeps every change made during play. They are unsaved until you save the level").tone(Tone::Link).beside_field();
    let back = Button::new("changes-put-back-all", "Put all back", "Puts back every change made during play, here and in the game. Undo brings them again")
        .tone(Tone::Link)
        .beside_field()
        .off(off);
    let (mut kept, mut undone) = (false, false);
    let mut open = cx.studio.chrome.changes.played;
    let wide = [keep.natural(ui), back.natural(ui)];
    let width = wide[0] + bar::CHIP_GAP + wide[1];
    form::band_with(ui, "changes-played", "Changed during play", &played.len().to_string(), &mut open, width, || {
        layout::across(ui, [width, size::field()], &wide.map(Len::Is), bar::CHIP_GAP, |n, _| match n {
            0 => kept = keep.show(ui),
            _ => undone = back.show(ui),
        });
    });
    cx.studio.chrome.changes.played = open;
    if kept {
        window_panes::keep_played(cx.app, None);
    }
    if undone {
        window_panes::put_back_played(cx.app, None);
    }
    open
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
                window_panes::reload_level(cx.studio, cx.app);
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
    let tip = Tip::new(&line.name, &does);
    let mut act = None;
    let back = line.played.as_ref().map(put_back_does);
    let hit = match (&line.played, &back) {
        (Some(played), Some(back)) => {
            let acts = [Act { words: KEEP, does: KEEPS, off: None }, Act { words: PUT_BACK, does: back, off: played.off.as_deref() }];
            let (hit, pressed) = row::acting_row(ui, &line.id, line.icon, &tip, columns, cells, &acts, cx.focused);
            act = pressed;
            hit
        }
        _ => row::inked_row(ui, &line.id, line.icon, &tip, columns, cells, false, cx.focused),
    };
    let mut go = hit.clicked;
    if let Some(_menu) = menu::context(ui, &line.id, &hit) {
        if line.opens != Opens::Nothing && MenuRow::new("changes-go", "Go to it").does(goes).show(ui) {
            go = true;
        }
        if let (Some(played), Some(back)) = (&line.played, &back) {
            if MenuRow::new("changes-keep", KEEP).does(KEEPS).show(ui) {
                act = Some(0);
            }
            if MenuRow::new("changes-put-back", PUT_BACK).icon(Icon::Undo).does(back).off(played.off.as_deref()).show(ui) {
                act = Some(1);
            }
        }
        if let Some(edit) = &line.edit
            && MenuRow::new("changes-save", "Save it").icon(Icon::Save).does(edit.saves()).show(ui)
        {
            for (_, why) in cx.app.save_pending(std::slice::from_ref(edit)) {
                cx.app.error(why);
            }
        }
    }
    if let (Some(act), Some(played)) = (act, &line.played) {
        return if act == 0 { window_panes::keep_played(cx.app, Some(played.id)) } else { window_panes::put_back_played(cx.app, Some(played.id)) };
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

const KEEPS: &str = "Leaves it in the level. It is unsaved until you save the level";

fn put_back_does(played: &Played) -> String {
    let again = if played.redo { "Redo" } else { "Undo" };
    format!("Makes it as it was before, here and in the game. {again} brings the change again")
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::app::ToolKind;

    fn fact(id: &str, state: InGame, unsaved: bool) -> Fact {
        Fact { id: id.into(), name: id.into(), state, unsaved, go: None, stops: "Goes with the game", of: Vec::new(), beside: false }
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
        assert_eq!(Book::with(&app, app.unsaved_rows(), Vec::new(), Vec::new(), None, DuringPlay::default()), Book::default());
    }

    #[test]
    fn one_unsaved_edit_and_no_game_says_only_where_to_keep_it() {
        let app = App::new();
        let book = Book::with(&app, vec![level()], Vec::new(), Vec::new(), None, DuringPlay::default());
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
        let book = Book::with(&app, vec![level()], steps(2), Vec::new(), None, DuringPlay::default());
        assert_eq!(book.lines.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Place 2", "Place 1"]);
        assert_eq!(book.unsaved(), 2);
        let book = Book::with(&app, vec![level()], steps(STEPS as u64 + 3), Vec::new(), None, DuringPlay::default());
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
        let book = Book::with(&app, vec![level()], Vec::new(), Vec::new(), Some(told), DuringPlay::default());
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
        let book = Book::with(&app, Vec::new(), Vec::new(), vec![("mine".into(), "faster-warthog".into())], Some(facts(vec![fact("journal", InGame::Live, false)])), DuringPlay::default());
        assert_eq!(book.lines.len(), 2);
        assert_eq!(book.unsaved(), 0, "neither is an unsaved edit");
        assert_eq!(book.lines[0].stops, "Goes with the game");
        assert_eq!(book.lines[1].state.as_ref().unwrap().word(), "Next load");
    }

    #[test]
    fn an_edit_the_game_says_nothing_of_is_not_sent() {
        let app = App::new();
        let told = Facts { untold: true, ..facts(vec![fact("warthog", InGame::Live, true)]) };
        let book = Book::with(&app, vec![level()], Vec::new(), Vec::new(), Some(told), DuringPlay::default());
        let words: Vec<_> = book.lines.iter().map(|l| l.state.as_ref().unwrap().word()).collect();
        assert_eq!(words, ["Live", "Not sent"], "the level's other edits keep a row");
    }

    fn played(id: u64) -> Played {
        Played { id, name: format!("change {id}"), ..Played::default() }
    }

    #[test]
    fn what_was_changed_during_play_comes_first_and_is_in_no_other_row() {
        let app = App::new();
        let during = DuringPlay { changes: vec![played(4), played(3)], others: false, sky: false };
        let book = Book::with(&app, vec![level()], Vec::new(), Vec::new(), None, during.clone());
        assert_eq!((book.lines.len(), book.played(), book.unsaved()), (2, 2, 2), "the level has no row beside its own changes");
        assert!(book.lines[0].keep.starts_with("Save to "));

        let more = DuringPlay { others: true, ..during };
        let book = Book::with(&app, vec![level()], vec![(1, "Place 1".into())], Vec::new(), None, more.clone());
        assert_eq!(book.lines.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["change 4", "change 3", "Place 1"]);
        assert_eq!(book.played(), 2);
        // Others with no steps to name are the level's row.
        assert_eq!(Book::with(&app, vec![level()], Vec::new(), Vec::new(), None, more).lines.len(), 3);
    }

    #[test]
    fn a_change_made_during_play_says_the_worst_the_game_says_of_it() {
        let app = App::new();
        let of = |fact: Fact, id: u64, beside: bool| Fact { of: vec![id], beside, ..fact };
        let told = facts(vec![
            of(fact("a", InGame::Live, true), 3, false),
            of(fact("b", InGame::NextLoad("it waits".into()), true), 3, false),
            of(fact("c", InGame::Live, true), 4, true),
        ]);
        let during = DuringPlay { changes: vec![played(5), played(4), played(3)], others: true, sky: false };
        let book = Book::with(&app, vec![level()], Vec::new(), Vec::new(), Some(told), during);
        let words: Vec<_> = book.lines.iter().map(|l| (l.name.as_str(), l.state.as_ref().unwrap().word())).collect();
        assert_eq!(words, [("change 5", "Not sent"), ("change 4", "Live"), ("change 3", "Next load"), ("c", "Live")]);
    }

    #[test]
    fn putting_back_says_what_brings_it_again() {
        assert!(put_back_does(&played(1)).contains("Undo brings"));
        assert!(put_back_does(&Played { redo: true, ..played(1) }).contains("Redo brings"));
    }
}
