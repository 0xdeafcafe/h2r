//! What a package changes in the game. A package's own page
//! (docs/apps/studio/design/package.md, "What it changes") has all of it,
//! and so does the Changes page (docs/apps/studio/design/changes.md), which
//! goes from package to package.
//!
//! The packages are at the left, in the order they load. The one shown has
//! its changes as cards ([`cards`]) or as rows ([`rows`]), with before and
//! after of the one picked in the document ([`compare`]), and the levels it
//! reaches ([`levels`]). On the Changes page it has its saves too
//! ([`history`]). At the right is what is picked ([`side`]).
//!
//! What is shown and picked is `app::changes_view`'s, which the agent API's
//! `change.page` reads and sets too.

mod cards;
mod command;
mod compare;
mod history;
mod levels;
pub(in crate::ui) mod moving;
mod packages;
pub(in crate::ui::screens) mod parts;
mod rows;
mod side;
mod shelf;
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
use crate::ui::map_list::MapListUi;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const PACKAGES: &str = "packages";
const PROPERTIES: &str = "properties";
/// What the entry of the history that is open did.
const DID: &str = "did";
const DID_H: f32 = 220.0;
/// The row of the shortcuts that shows a package's history.
const PAST: &str = "The package's history";
/// The paired pane. On a package the document holds the comparison
/// and this pane holds the changes.
const COMPARE: &str = "compare";
const COMPARE_H: f32 = 300.0;
const SHELF_H: f32 = 202.0;
const LIST: &str = "Switch between pictures and a list";
const FIND: &str = "Find a change";
const FIND_W: f32 = 180.0;
const BY_W: f32 = 96.0;
const LEVELS: (&str, &str) = ("Levels", "The levels it reaches, what each gets and what it skips");
/// The views of the Changes page.
const PAGE: [(View, (&str, &str)); 3] = [
    (View::Changes, ("Changes", "What the package changes, thing by thing, beside the game's own")),
    (View::History, ("History", "Every save of the package, what it did, and how to undo it")),
    (View::Levels, LEVELS),
];
/// The views of a package's own page. Its history is History's.
const OWN: [(View, (&str, &str)); 4] = [
    (View::Changes, ("What it changes", "Everything in the game that is another with it, beside the game's own")),
    (View::Levels, LEVELS),
    (View::Files, ("Files", "Each item of the package, by its kind")),
    (View::Sharing, ("Sharing", "Review the listing and check what can be shared on Live. Press 5")),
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
    /// It is in a package's own page, and not the Changes page.
    own: bool,
    /// The frame the rest was read in.
    frame: Option<usize>,
    packs: Vec<Pack>,
    /// The package shown.
    shown: String,
    sought: u64,
    packages: packages::Packages,
    cards: cards::Cards,
    compare: compare::Compare,
    pictures: MapListUi,
    rows: rows::Rows,
    history: history::History,
    levels: levels::Levels,
    side: side::Side,
    /// The question of where changes go.
    moving: Option<Move>,
    drop_to: Option<(String, Vec<RowKey>, String)>,
}

/// The view in front, on a package's `own` page or on the Changes page: each
/// has one that the other has not.
fn view_of(app: &App, own: bool) -> View {
    let view = app.changes_page.view;
    let views = if own { &OWN[..] } else { &PAGE[..] };
    if views.iter().any(|(v, _)| *v == view) { view } else { View::Changes }
}

impl Changes {
    fn view(&self, app: &App) -> View {
        view_of(app, self.own)
    }

    /// What is in front, read once a frame by whichever part draws first.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        let now = cx.ui.frame_count();
        if self.frame == Some(now) {
            return;
        }
        self.frame = Some(now);
        if self.own {
            if let Some(id) = cx.app.package_document.id().map(str::to_owned) {
                cx.app.changes_host(&id);
            }
        } else {
            cx.app.changes_follow();
        }
        self.packs = Pack::all(cx.app);
        self.shown = cx.app.changes_package();
        if self.drop_to.as_ref().is_some_and(|(from, _, _)| *from != self.shown) || self.view(cx.app) != View::Changes {
            self.drop_to = None;
        }
        match self.view(cx.app) {
            View::Changes => {
                self.cards.read(cx, self.own);
                self.rows.read(cx, &self.cards);
            }
            View::History => self.history.read(cx),
            View::Levels => self.levels.read(cx),
            View::Files | View::Sharing => {}
        }
        let sought = cx.app.changes_page.sought;
        if std::mem::replace(&mut self.sought, sought) != sought {
            self.go(self.view(cx.app));
        }
    }

    fn go(&mut self, view: View) {
        match view {
            View::Changes => {
                self.cards.go();
                self.rows.go();
            }
            View::History => self.history.go(),
            View::Levels => self.levels.go(),
            View::Files | View::Sharing => {}
        }
    }

    /// The package shown. With no data folder there is only Unsorted.
    fn pack(&self) -> Pack {
        self.packs.iter().find(|p| p.id == self.shown).cloned().unwrap_or_default()
    }

    /// The changes that the view in front lists.
    fn listed(&self, app: &App) -> Vec<RowKey> {
        match self.view(app) {
            View::Changes if app.changes_page.list => self.rows.keys(),
            View::Changes => self.cards.keys(app),
            View::Levels => self.levels.keys(),
            View::History | View::Files | View::Sharing => Vec::new(),
        }
    }

    /// The keys of the page, in the part that has the keyboard. While the
    /// keyboard goes from part to part, a row's own are its own.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, pane: &str) {
        let ui = cx.ui;
        if !cx.focused || !free(ui) || ui.is_any_item_active() {
            return;
        }
        if self.drop_to.is_some() {
            if pressed(ui, K::Escape) {
                self.drop_to = None;
            } else if pressed(ui, K::Enter) {
                self.land(cx.app);
            } else if pressed(ui, K::M) {
                self.redirect(cx);
            }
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
        let view = self.view(cx.app);
        if io.key_super() || io.key_ctrl() {
            if pressed(ui, K::A) {
                let all = self.listed(cx.app);
                cx.app.changes_page.pick_all(&all);
            }
            return None;
        }
        let own = self.own;
        for (key, to) in [(K::Key1, View::Changes), (K::Key2, View::History), (K::Key3, View::Levels), (K::Key4, View::Files), (K::Key5, View::Sharing)] {
            if !pressed(ui, key) || (matches!(to, View::Files | View::Sharing) && !own) {
                continue;
            }
            if to == View::History && own {
                cx.app.changes_past(&self.shown);
            } else {
                cx.app.changes_page.view = to;
            }
        }
        if pane == PACKAGES {
            return if by == 0 { None } else { self.packages.step(&self.packs, &self.shown, by) };
        }
        if matches!(view, View::Files | View::Sharing) {
            return None;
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
        if view == View::Changes {
            if pressed(ui, K::T) {
                self.compare.toggle_texture();
            }
            if pressed(ui, K::B) && cx.app.changes_front().is_some() {
                use crate::app::past::Way;
                cx.app.past.page.way = match cx.app.past.page.way {
                    Way::Line => Way::Beside,
                    Way::Beside => Way::Blink,
                    Way::Blink => Way::Line,
                };
            }
            if pressed(ui, K::L) {
                cx.app.changes_page.list = !cx.app.changes_page.list;
                self.go(view);
            }
            if self.own && pressed(ui, K::G) {
                self.cards.next();
                self.rows.go();
            }
        }
        let cards = view == View::Changes && !cx.app.changes_page.list;
        if view == View::Changes && (pane == COMPARE) != self.own && by == 0 {
            // Its line has the arrows that go across.
            let along = i8::from(ui.is_key_pressed(K::RightArrow)) - i8::from(ui.is_key_pressed(K::LeftArrow));
            self.compare.nudge(f32::from(along));
        } else if cards {
            self.cards.step(ui, cx.app);
        }
        if by != 0 && !cards {
            let all = self.listed(cx.app);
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
        match self.view(cx.app) {
            View::Changes => {
                out.extend(cx.app.changes_held().error.clone().map(|why| (Level::Error, why)));
                if pack.unsorted() && pack.changes > 0 {
                    out.push((Level::Info, UNSORTED_OFF.into()));
                }
            }
            View::Levels => out.extend(self.levels.says()),
            View::History | View::Files | View::Sharing => {}
        }
        out
    }

    /// The views of the page in front, and how its changes stand.
    fn views(&self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let views = if self.own { &OWN[..] } else { &PAGE[..] };
        let now = self.view(cx.app);
        let on = views.iter().position(|(v, _)| *v == now).unwrap_or(0);
        let labels: Vec<_> = views.iter().map(|(_, words)| *words).collect();
        if let Some(n) = tabs::switch(ui, "changes-view", &labels, on) {
            cx.app.changes_page.view = views[n].0;
        }
        if !self.own && now == View::Changes {
            bar::gap(ui);
            Self::list(cx);
        }
    }

    fn list(cx: &mut Cx<'_, '_>) {
        let list = cx.app.changes_page.list;
        let does = "Show each value in a sortable row or each subject as a picture";
        if Tool::new("changes-list", Icon::List, "As a list", does).key(Bound::Panel(LIST)).on(list).show(cx.ui) {
            cx.app.changes_page.list = !list;
            cx.app.changes_page.sought += 1;
        }
    }

    fn shelf(&mut self, cx: &mut Cx<'_, '_>, pack: &Pack) -> Option<Ask> {
        let [w, h] = cx.room;
        let ui = cx.ui;
        bar::pane_bar(ui, "changes-filters", w, size::TOOL, |end, width| match end {
            bar::End::Left => self.cards.filters(ui, width),
            bar::End::Right => Self::list(cx),
        });
        let room = [w, (h - size::PANE_TOOLS).max(1.0)];
        if cx.app.changes_page.list {
            self.rows.draw(cx, pack, room)
        } else {
            self.cards.draw(cx, &mut self.pictures, pack, room)
        }
    }

    pub(in crate::ui::screens) fn own_views(&mut self, cx: &mut Cx<'_, '_>) {
        self.own = true;
        self.ready(cx);
        self.views(cx);
    }

    pub(in crate::ui::screens) fn past_button(&self, cx: &mut Cx<'_, '_>) {
        if Tool::new("changes-past", Icon::Clock, "Its history", "Everything that was done to it, in History").key(Bound::Panel(PAST)).show(cx.ui) {
            cx.app.changes_past(&self.shown);
        }
    }

    /// The package draws Files itself. Changes and Levels share the selection.
    pub(in crate::ui::screens) fn own(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], wrong: Option<String>) -> Option<[f32; 2]> {
        self.own = true;
        self.ready(cx);
        self.keys(cx, "");
        if matches!(self.view(cx.app), View::Files | View::Sharing) {
            return Some(room);
        }
        self.body(cx, room, wrong);
        None
    }

    /// The view in front, over `room`.
    fn body(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], wrong: Option<String>) {
        let pack = self.pack();
        let mut said = self.says(cx, &pack);
        said.extend(wrong.map(|why| (Level::Warning, why)));
        let room = messages(cx.ui, &said, room);
        let room = self.destination(cx, room);
        let ask = match self.view(cx.app) {
            View::Changes if self.own && !self.cards.is_empty() => {
                let [x, y] = cx.ui.cursor_screen_pos();
                let [w, h] = room;
                let controls = cx.app.changes_front().is_some() && h > 2.0 * size::TOOLBAR;
                let high = if controls { h - size::TOOLBAR } else { h };
                let whole = std::mem::replace(&mut cx.room, [w, high]);
                self.compare.draw(cx, &mut self.pictures, &pack);
                cx.room = whole;
                if controls {
                    cx.ui.set_cursor_screen_pos([x, y + high]);
                    self.subject(cx, w)
                } else {
                    None
                }
            }
            View::Changes if cx.app.changes_page.list => self.rows.draw(cx, &pack, room),
            View::Changes => self.cards.draw(cx, &mut self.pictures, &pack, room),
            View::History => self.history.draw(cx, &pack, room),
            View::Levels => self.levels.draw(cx, &pack, room),
            View::Files | View::Sharing => None,
        };
        if let Some(ask) = ask {
            self.answer(cx, ask);
        }
        Move::ask(&mut self.moving, cx.ui, cx.app);
    }

    /// The panes of what a package changes: the packages, and before and
    /// after of what is picked.
    pub(in crate::ui::screens) fn own_panes(&self, app: &App) -> Vec<Pane> {
        let editable = app.package_document.read.as_ref().is_some_and(|r| r["editable"] == true);
        self.panes_of(if editable { view_of(app, true) } else { View::Files }, true)
    }

    fn panes_of(&self, view: View, own: bool) -> Vec<Pane> {
        let mut panes = vec![Pane::new(PACKAGES, "Packages", Icon::Package, Place::Left).size(size::LEFT.0)];
        if view == View::Changes && !self.cards.is_empty() {
            let (name, height) = if own { ("Changes", SHELF_H) } else { ("Before and after", COMPARE_H) };
            panes.push(Pane::new(COMPARE, name, Icon::Picture, Place::Foot).size(height));
        }
        panes
    }

    /// Draw pane `id` of a package's own page. False where it is not one of
    /// these. The one at the right has what is picked, while something is.
    pub(in crate::ui::screens) fn own_pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) -> bool {
        self.own = true;
        if matches!(id, "sharing" | "share-items" | "ai-notes") {
            self.keys(cx, id);
            return false;
        }
        if !matches!(id, PACKAGES | COMPARE | "about") {
            return false;
        }
        self.ready(cx);
        let picked = id == "about" && !matches!(self.view(cx.app), View::Files | View::Sharing);
        if id == "about" && !picked {
            self.keys(cx, id);
        }
        if id == "about" && (!picked || cx.app.changes_page.lead().is_none()) {
            return false;
        }
        self.keys(cx, id);
        let ask = if picked {
            let pack = self.pack();
            self.side.draw(cx, &pack, false)
        } else {
            self.shared(id, cx)
        };
        if let Some(ask) = ask {
            self.answer(cx, ask);
        }
        true
    }

    /// The panes that both pages have.
    fn shared(&mut self, id: &str, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        match id {
            PACKAGES => return self.packages.draw(cx, &self.packs, &self.shown),
            COMPARE if self.own => {
                let pack = self.pack();
                return self.shelf(cx, &pack);
            }
            COMPARE => {
                let pack = self.pack();
                self.compare.draw(cx, &mut self.pictures, &pack);
            }
            _ => {}
        }
        None
    }

    /// The tools of the changes that are picked.
    fn verbs(&self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let ui = cx.ui;
        let mut ask = None;
        let picked = Picked::of(cx);
        // A package's own page has Save over it.
        if !self.own {
            let saved = (cx.app.unsaved_count() == 0).then_some("Everything is saved");
            if Tool::new("changes-save-all", Icon::SaveAll, "Save all", SAVE_ALL).off(saved).show(ui) {
                cx.actions.push(Action::SaveAll);
            }
            bar::gap(ui);
        }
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
        let room = cx.room;
        if pack.local {
            return self.body(cx, room, None);
        }
        let act = Some(("Open its page", "Shows what is in it"));
        let hint = "Its files are not here, so what it changes can't be listed";
        if feedback::empty(cx.ui, "changes-built-in", Icon::Package, "It comes with the game", hint, act, room) {
            self.answer(cx, Ask::Page(pack.id));
        }
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = self.panes_of(self.view(app), false);
        // With nothing listed there is nothing it did.
        if self.view(app) == View::History && self.history.count() > 0 {
            panes.push(Pane::new(DID, "What it did", Icon::List, Place::Foot).size(DID_H));
        }
        panes.push(Pane::new(PROPERTIES, "Properties", Icon::Settings, Place::Right).size(size::RIGHT.0));
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some(PACKAGES),
            Place::Right => Some(PROPERTIES),
            Place::Foot => Some(COMPARE),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        self.keys(cx, id);
        let ask = match id {
            PROPERTIES => {
                let pack = self.pack();
                let entries = self.view(cx.app) == View::History;
                self.side.draw(cx, &pack, entries)
            }
            DID => {
                self.history.did(cx);
                None
            }
            _ => self.shared(id, cx),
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
                self.views(cx);
                bar::gap(ui);
                let hit = if self.view(cx.app) == View::History { self.past(cx) } else { self.verbs(cx) };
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
        let shown = self.view(app);
        let (hint, count) = match shown {
            View::Changes if !page.list => ("Return opens it where it is edited. Shift and Command pick more", counted(self.cards.count(), "thing")),
            View::Files | View::Sharing => {
                let items = app.package_document.read.as_ref().and_then(|r| r["items"].as_array()).map_or(0, Vec::len);
                ("Return opens a file. Delete takes it out of the package", counted(items, "item"))
            }
            View::Changes => ("Return opens it where it is edited. Shift and Command pick more", counted(self.rows.keys().len(), "change")),
            View::History => ("The arrows go from save to save", counted(self.history.count(), "save")),
            View::Levels => ("Return opens it where it is edited", counted(self.levels.count(), "level")),
        };
        let mut cells = vec![Cell { id: "shown", words: count, does: "How many the page lists", acts: false }];
        if matches!(shown, View::Changes | View::Levels) && page.picked().len() > 1 {
            let words = format!("{} picked", counted(page.picked().len(), "change"));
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
