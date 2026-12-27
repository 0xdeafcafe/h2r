//! Changes (docs/apps/studio/design/changes.md): what each package changes
//! in the game. The packages are at the left, in the order they load. The
//! one shown has three views: its changes, tag by tag ([`rows`]), its
//! history ([`history`]) and the levels it reaches ([`levels`]). At the
//! right is what is picked ([`side`]).
//!
//! What is shown and picked is `app::changes_view`'s, which the agent API's
//! `change.page` reads and sets too.

mod command;
mod history;
mod levels;
pub(in crate::ui) mod moving;
mod packages;
pub(in crate::ui::screens) mod parts;
mod rows;
mod side;
mod table;

use dear_imgui_rs::{Key as K, Ui};

use self::command::{Ask, MOVE, OUT, Picked, TAKE_OUT, TURN, UNDO, UNDOES};
use self::moving::Move;
use self::parts::{Pack, beside, counted};
use super::model::free;
use crate::app::changes_rows::RowKey;
use crate::app::changes_view::{By, View};
use crate::app::patch_store::UNSORTED_OFF;
use crate::app::pending_edits::SAVE_ALL;
use crate::app::shell::{LinkPage, Page};
use crate::app::shortcuts::Context;
use crate::app::{Action, App};
use crate::ui::interact;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const PACKAGES: &str = "packages";
const PROPERTIES: &str = "properties";
/// What the entry of the history that is open did.
const DID: &str = "did";
const DID_H: f32 = 220.0;
const FIND: &str = "Find a change";
const FIND_W: f32 = 180.0;
const BY_W: f32 = 96.0;
const VIEWS: [(&str, &str); 3] = [
    ("Changes", "What the package sets, tag by tag, beside the game's own values"),
    ("History", "Every save of the package, what it did, and how to undo it"),
    ("Levels", "The levels it reaches, what each gets and what it skips"),
];
const BYS: [&str; 3] = ["Anyone", "You", "Agents"];

/// Whose keys the keyboard's are while the page is in front.
pub(in crate::ui) fn context(app: &App) -> Option<Context> {
    (app.front_page() == Page::Link(LinkPage::Packages)).then_some(Context::Changes)
}

/// A key as it goes down, once.
fn pressed(ui: &Ui, key: K) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

#[derive(Default)]
pub(in crate::ui) struct Changes {
    /// The frame the rest was read in.
    frame: Option<usize>,
    packs: Vec<Pack>,
    /// The package shown.
    shown: String,
    sought: u64,
    packages: packages::Packages,
    rows: rows::Rows,
    history: history::History,
    levels: levels::Levels,
    side: side::Side,
    /// The question of where changes go.
    moving: Option<Move>,
}

impl Changes {
    /// What is in front, read once a frame by whichever part draws first.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        let now = cx.ui.frame_count();
        if self.frame == Some(now) {
            return;
        }
        self.frame = Some(now);
        cx.app.changes_follow();
        self.packs = Pack::all(cx.app);
        self.shown = cx.app.changes_package();
        match cx.app.changes_page.view {
            View::Changes => self.rows.read(cx),
            View::History => self.history.read(cx),
            View::Levels => self.levels.read(cx),
        }
        let sought = cx.app.changes_page.sought;
        if std::mem::replace(&mut self.sought, sought) != sought {
            self.go(cx.app.changes_page.view);
        }
    }

    fn go(&mut self, view: View) {
        match view {
            View::Changes => self.rows.go(),
            View::History => self.history.go(),
            View::Levels => self.levels.go(),
        }
    }

    /// The package shown. With no data folder there is only Unsorted.
    fn pack(&self) -> Pack {
        self.packs.iter().find(|p| p.id == self.shown).cloned().unwrap_or_default()
    }

    /// The changes that the view in front lists.
    fn listed(&self, view: View) -> Vec<RowKey> {
        match view {
            View::Changes => self.rows.keys(),
            View::Levels => self.levels.keys(),
            View::History => Vec::new(),
        }
    }

    /// The keys of the page, in the part that has the keyboard. While the
    /// keyboard goes from part to part, a row's own are its own.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, pane: &str) {
        let ui = cx.ui;
        if !cx.focused || !free(ui) || ui.is_any_item_active() {
            return;
        }
        if let Some(ask) = self.press(cx, pane) {
            self.answer(cx, ask);
        }
    }

    fn press(&mut self, cx: &mut Cx<'_, '_>, pane: &str) -> Option<Ask> {
        let ui = cx.ui;
        let io = ui.io();
        let by = isize::from(ui.is_key_pressed(K::DownArrow)) - isize::from(ui.is_key_pressed(K::UpArrow));
        if io.key_alt() {
            return (by != 0).then(|| packages::order(cx.app, &self.packs, &self.shown, by).ok()).flatten();
        }
        let view = cx.app.changes_page.view;
        if io.key_super() || io.key_ctrl() {
            if pressed(ui, K::A) {
                let all = self.listed(view);
                cx.app.changes_page.pick_all(&all);
            }
            return None;
        }
        for (key, to) in [(K::Key1, View::Changes), (K::Key2, View::History), (K::Key3, View::Levels)] {
            if pressed(ui, key) {
                cx.app.changes_page.view = to;
            }
        }
        if pane == PACKAGES {
            return if by == 0 { None } else { self.packages.step(&self.packs, &self.shown, by) };
        }
        if view == View::History {
            if by != 0 && pane != DID {
                let all = self.history.keys();
                let to = beside(&all, cx.app.changes_page.entry.as_ref(), by).cloned();
                cx.app.changes_page.entry = to.or(cx.app.changes_page.entry.take());
                self.history.go();
            }
            return None;
        }
        if by != 0 {
            let all = self.listed(view);
            if let Some(to) = beside(&all, cx.app.changes_page.reached(), by).cloned() {
                let page = &mut cx.app.changes_page;
                if io.key_shift() { page.pick_to(to, &all) } else { page.pick(Some(to)) }
                self.go(view);
            }
        }
        if pressed(ui, K::Escape) {
            cx.app.changes_page.pick(None);
        }
        let picked = Picked::of(cx);
        picked.off().is_none().then_some(())?;
        if pressed(ui, K::Enter) {
            return cx.app.changes_page.lead().cloned().map(Ask::Open);
        }
        if pressed(ui, K::Delete) || pressed(ui, K::Backspace) {
            return Some(Ask::TakeOut(picked.keys));
        }
        if pressed(ui, K::M) {
            return Some(Ask::Move(picked.keys));
        }
        (pressed(ui, K::O) && picked.switch_off().is_none()).then(|| Ask::Turn(picked.switched, !picked.on))
    }

    /// What is said over the view in front.
    fn says(&self, cx: &mut Cx<'_, '_>, pack: &Pack) -> Vec<(Level, String)> {
        let mut out = Vec::new();
        if !pack.on {
            out.push((Level::Warning, pack.why.clone().unwrap_or_else(|| "It is off: the game has none of this".into())));
        }
        match cx.app.changes_page.view {
            View::Changes => {
                out.extend(cx.app.changes_held().error.clone().map(|why| (Level::Error, why)));
                if pack.unsorted() && pack.changes > 0 {
                    out.push((Level::Info, UNSORTED_OFF.into()));
                }
            }
            View::Levels => out.extend(self.levels.says()),
            View::History => {}
        }
        out
    }

    /// The tools of the changes that are picked.
    fn verbs(&self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let ui = cx.ui;
        let mut ask = None;
        let picked = Picked::of(cx);
        let saved = (cx.app.unsaved_count() == 0).then_some("Everything is saved");
        if Tool::new("changes-save-all", Icon::SaveAll, "Save all", SAVE_ALL).off(saved).show(ui) {
            cx.actions.push(Action::SaveAll);
        }
        bar::gap(ui);
        let to = Tool::new("changes-move-to", Icon::Package, "Move to\u{2026}", "Puts what is picked in another package");
        if to.key(Bound::Panel(MOVE)).off(picked.off()).show(ui) {
            ask = Some(Ask::Move(picked.keys.clone()));
        }
        bar::next(ui);
        let (words, does) = picked.switch();
        if Tool::new("changes-turn", Icon::Show, words, does).key(Bound::Panel(TURN)).off(picked.switch_off()).show(ui) {
            ask = Some(Ask::Turn(picked.switched.clone(), !picked.on));
        }
        bar::next(ui);
        if Tool::new("changes-take-out", Icon::Delete, "Take out", TAKE_OUT).key(Bound::Panel(OUT)).off(picked.off()).show(ui) {
            ask = Some(Ask::TakeOut(picked.keys));
        }
        ask
    }

    /// The tools of the history.
    fn past(&self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let ui = cx.ui;
        bar::word(ui, "Made by");
        let on = By::ALL.iter().position(|b| *b == cx.app.changes_page.by).unwrap_or(0);
        let tip = Tip::new("Made by", "Whose changes are listed");
        if let Some(n) = Combo::new("changes-by", tip, BYS[on], BY_W).bar().choose(ui, &BYS, on) {
            cx.app.changes_page.by = By::ALL[n];
        }
        bar::gap(ui);
        let entry = cx.app.changes_page.entry.clone();
        let off = self.pack().why_fixed().or(entry.is_none().then_some("Pick a change first"));
        let undo = Tool::new("changes-undo-it", Icon::Undo, UNDO, UNDOES).off(off).show(ui);
        entry.filter(|_| undo).map(Ask::Undo)
    }
}

/// Rows of messages at the top of `room`. The room left under them.
fn messages(ui: &Ui, said: &[(Level, String)], room: [f32; 2]) -> [f32; 2] {
    if said.is_empty() {
        return room;
    }
    let [x, y] = ui.cursor_screen_pos();
    for (n, (level, words)) in said.iter().enumerate() {
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON + n as f32 * size::ROW]);
        feedback::message(ui, *level, words, (room[0] - 2.0 * space::EDGE).max(1.0));
    }
    let high = 2.0 * space::ICON + said.len() as f32 * size::ROW;
    ui.set_cursor_screen_pos([x, y + high]);
    [room[0], (room[1] - high).max(1.0)]
}

impl Screen for Changes {
    fn id(&self) -> &'static str {
        "changes"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Packages)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        self.ready(cx);
        self.keys(cx, "");
        let pack = self.pack();
        let ask = if pack.local {
            let said = self.says(cx, &pack);
            let room = messages(cx.ui, &said, cx.room);
            match cx.app.changes_page.view {
                View::Changes => self.rows.draw(cx, &pack, room),
                View::History => self.history.draw(cx, &pack, room),
                View::Levels => self.levels.draw(cx, &pack, room),
            }
        } else {
            let act = Some(("Open its page", "Shows what is in it"));
            let hint = "Its files are not here, so what it changes can't be listed";
            feedback::empty(cx.ui, "changes-built-in", Icon::Package, "It comes with the game", hint, act, cx.room).then(|| Ask::Page(pack.id.clone()))
        };
        if let Some(ask) = ask {
            self.answer(cx, ask);
        }
        Move::ask(&mut self.moving, cx.ui, cx.app);
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = vec![Pane::new(PACKAGES, "Packages", Icon::Package, Place::Left).size(size::LEFT.0)];
        // With nothing listed there is nothing it did.
        if app.changes_page.view == View::History && self.history.count() > 0 {
            panes.push(Pane::new(DID, "What it did", Icon::List, Place::Foot).size(DID_H));
        }
        panes.push(Pane::new(PROPERTIES, "Properties", Icon::Settings, Place::Right).size(size::RIGHT.0));
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some(PACKAGES),
            Place::Right => Some(PROPERTIES),
            Place::Foot => Some(DID),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        self.keys(cx, id);
        let ask = match id {
            PACKAGES => self.packages.draw(cx, &self.packs, &self.shown),
            PROPERTIES => {
                let pack = self.pack();
                self.side.draw(cx, &pack)
            }
            DID => {
                self.history.did(cx);
                None
            }
            _ => None,
        };
        if let Some(ask) = ask {
            self.answer(cx, ask);
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        let ui = cx.ui;
        let mut ask = None;
        bar::tools(ui, "changes-more", cx.room[0], FIND_W, |end, _| match end {
            bar::End::Left => {
                let view = cx.app.changes_page.view;
                let on = View::ALL.iter().position(|v| *v == view).unwrap_or(0);
                if let Some(n) = tabs::switch(ui, "changes-view", &VIEWS, on) {
                    cx.app.changes_page.view = View::ALL[n];
                }
                bar::gap(ui);
                let hit = if view == View::History { self.past(cx) } else { self.verbs(cx) };
                ask = hit.or(ask.take());
            }
            bar::End::Right => bar::centred(ui, size::SEARCH, || {
                let tip = Tip::new(FIND, "By tag, field, value, level, name or who made it");
                search(ui, "changes-find", tip, FIND, &mut cx.app.changes_page.find, FIND_W);
            }),
        });
        if let Some(ask) = ask {
            self.answer(cx, ask);
        }
    }

    fn status(&self, app: &App) -> Status {
        let page = &app.changes_page;
        let (hint, count) = match page.view {
            View::Changes => ("Return opens it where it is edited. Shift and Command pick more", counted(self.rows.keys().len(), "change")),
            View::History => ("The arrows go from save to save", counted(self.history.count(), "save")),
            View::Levels => ("Return opens it where it is edited", counted(self.levels.count(), "level")),
        };
        let mut cells = vec![Cell { id: "shown", words: count, does: "How many the page lists", acts: false }];
        if page.view != View::History && page.picked().len() > 1 {
            let words = format!("{} picked", page.picked().len());
            cells.insert(0, Cell { id: "picked", words, does: "What is picked. Shift and Command pick more", acts: false });
        }
        let unsaved = app.unsaved_count();
        if unsaved > 0 {
            cells.insert(0, Cell { id: "unsaved", words: format!("{unsaved} not saved"), does: "Edits that are not saved. Press to save them all", acts: true });
        }
        Status { hint: hint.to_owned(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "unsaved" {
            cx.actions.push(Action::SaveAll);
        }
    }
}

#[cfg(test)]
mod tests;
