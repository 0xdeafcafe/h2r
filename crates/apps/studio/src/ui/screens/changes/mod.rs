//! The package's changes, before and after, and levels.

mod cards;
pub(in crate::ui::screens) mod command;
mod compare;
pub(in crate::ui::screens) mod saves;
mod levels;
pub(in crate::ui) mod moving;
mod packages;
pub(in crate::ui::screens) mod parts;
mod rows;
mod side;
mod shelf;
mod table;

use dear_imgui_rs::{Key as K, Ui};

pub(in crate::ui) use self::rows::unsaved_row;
use self::command::{Ask, MOVE, OUT, Picked, TAKE_OUT, TURN};
use self::moving::Move;
use self::parts::{Pack, beside, counted};
use super::model::free;
use crate::app::changes_rows::RowKey;
use crate::app::changes_view::View;
use crate::app::panes::PACKAGES;
use crate::app::patch_store::UNSORTED_OFF;
use crate::app::{Action, App};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad};
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{size, space};
use crate::ui::map_list::MapListUi;
use crate::ui::shell::{Cell, Cx, Pane, Place, Status};

/// The row of the shortcuts that shows a package's history.
const PAST: &str = "The package's history";
/// The paired pane. On a package the document holds the comparison
/// and this pane holds the changes.
pub(super) const COMPARE: &str = "compare";
const LIST: &str = "Switch between pictures and a list";
const LEVELS: (&str, &str) = ("Levels", "The levels it reaches, what each gets and what it skips");
/// The views of a package's own page. Its history is History's.
const OWN: [(View, (&str, &str)); 4] = [
    (View::Changes, ("What it changes", "Everything in the game that is another with it, beside the game's own")),
    (View::Levels, LEVELS),
    (View::Files, ("Files", "Each item of the package, by its kind")),
    (View::Sharing, ("Sharing", "Review the listing and check what can be shared on Live. Press 5")),
];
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
    cards: cards::Cards,
    compare: compare::Compare,
    pictures: MapListUi,
    rows: rows::Rows,
    levels: levels::Levels,
    side: side::Side,
    /// The question of where changes go.
    moving: Option<Move>,
    drop_to: Option<(String, Vec<RowKey>, String)>,
}

fn view_of(app: &App) -> View {
    match app.changes_page.view {
        View::History => View::Changes,
        view => view,
    }
}

impl Changes {
    /// What is in front, read once a frame by whichever part draws first.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        let now = cx.ui.frame_count();
        if self.frame == Some(now) {
            return;
        }
        self.frame = Some(now);
        if let Some(id) = cx.app.package_document.id().map(str::to_owned) {
            cx.app.changes_host(&id);
        }
        self.packs = Pack::all(cx.app);
        self.shown = cx.app.changes_package();
        if self.drop_to.as_ref().is_some_and(|(from, _, _)| *from != self.shown) || view_of(cx.app) != View::Changes {
            self.drop_to = None;
        }
        match view_of(cx.app) {
            View::Changes => {
                self.cards.read(cx);
                self.rows.read(cx, &self.cards);
            }
            View::History => {}
            View::Levels => self.levels.read(cx),
            View::Files | View::Sharing => {}
        }
        let sought = cx.app.changes_page.sought;
        if std::mem::replace(&mut self.sought, sought) != sought {
            self.go(view_of(cx.app));
        }
    }

    fn go(&mut self, view: View) {
        match view {
            View::Changes => {
                self.cards.go();
                self.rows.go();
            }
            View::History => {}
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
        match view_of(app) {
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
        let view = view_of(cx.app);
        if io.key_super() || io.key_ctrl() {
            if pressed(ui, K::A) {
                let all = self.listed(cx.app);
                cx.app.changes_page.pick_all(&all);
            }
            return None;
        }
        for (key, to) in [(K::Key1, View::Changes), (K::Key2, View::History), (K::Key3, View::Levels), (K::Key4, View::Files), (K::Key5, View::Sharing)] {
            if !pressed(ui, key) {
                continue;
            }
            if to == View::History {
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
            if pressed(ui, K::G) {
                self.cards.next();
                self.rows.go();
            }
        }
        let cards = view == View::Changes && !cx.app.changes_page.list;
        if view == View::Changes && pane != COMPARE && by == 0 {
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
        match view_of(cx.app) {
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
        let views = OWN;
        let now = view_of(cx.app);
        let on = views.iter().position(|(v, _)| *v == now).unwrap_or(0);
        let labels: Vec<_> = views.iter().map(|(_, words)| *words).collect();
        if let Some(n) = tabs::switch(ui, "changes-view", &labels, on) {
            cx.app.changes_page.view = views[n].0;
        }
    }

    fn list(cx: &mut Cx<'_, '_>) {
        let list = cx.app.changes_page.list;
        let views = [
            ("changes-cards-view", Icon::Grid, "As pictures", "Shows each subject as a picture", false),
            ("changes-list", Icon::List, "As a list", "Shows each value in a sortable row", true),
        ];
        for (n, (id, icon, name, does, rows)) in views.into_iter().enumerate() {
            if n > 0 {
                bar::next(cx.ui);
            }
            if Tool::new(id, icon, name, does).key(Bound::Panel(LIST)).on(list == rows).show(cx.ui) && list != rows {
                cx.app.changes_page.list = rows;
                cx.app.changes_page.sought += 1;
            }
        }
    }

    fn shelf(&mut self, cx: &mut Cx<'_, '_>, pack: &Pack) -> Option<Ask> {
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.top(size::PANE_TOOLS, |area| {
            bar::pane_bar(ui, "changes-filters", area.width(), 2.0 * size::TOOL, |end, width| match end {
                bar::End::Left => self.cards.filters(ui, width),
                bar::End::Right => Self::list(cx),
            });
        });
        pane.fill(|area| {
            if cx.app.changes_page.list {
                self.rows.draw(cx, pack, area.size())
            } else {
                self.cards.draw(cx, &mut self.pictures, pack, area.size())
            }
        }).flatten()
    }

    pub(in crate::ui::screens) fn own_views(&mut self, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        self.views(cx);
    }

    fn past_control() -> crate::ui::kit::button::Button<'static> {
        crate::ui::kit::button::Button::new("changes-past", "Its history", "Everything that was done to it, in History")
            .icon(Icon::Clock).key(Bound::Panel(PAST))
    }

    /// The room [`Self::past_button`] takes.
    pub(in crate::ui::screens) fn past_width(ui: &Ui) -> f32 {
        Self::past_control().natural(ui)
    }

    pub(in crate::ui::screens) fn past_button(&self, cx: &mut Cx<'_, '_>) {
        if Self::past_control().show(cx.ui) {
            cx.app.changes_past(&self.shown);
        }
    }

    /// The package draws Files itself. Changes and Levels share the selection.
    pub(in crate::ui::screens) fn own(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], wrong: Option<String>) -> Option<[f32; 2]> {
        self.ready(cx);
        self.keys(cx, "");
        if matches!(view_of(cx.app), View::Files | View::Sharing) {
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
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, room));
        messages(ui, &said, &mut dock);
        self.destination(cx, &mut dock);
        let ask = match view_of(cx.app) {
            View::Changes if !self.cards.is_empty() => {
                let controls = cx.app.changes_front().is_some() && room[1] > 2.0 * size::toolbar();
                let foot = controls.then(|| dock.cut(Edge::Bottom, Len::Is(size::toolbar())));
                dock.fill(|area| self.compare.draw(cx, &mut self.pictures, &pack, area));
                foot.and_then(|area| area.draw(ui, |area| self.subject(cx, area.width()))).flatten()
            }
            View::Changes if cx.app.changes_page.list => dock.fill(|area| self.rows.draw(cx, &pack, area.size())).flatten(),
            View::Changes => dock.fill(|area| self.cards.draw(cx, &mut self.pictures, &pack, area.size())).flatten(),
            View::History => None,
            View::Levels => dock.fill(|area| self.levels.draw(cx, &pack, area.size())).flatten(),
            View::Files | View::Sharing => None,
        };
        if let Some(ask) = ask {
            self.answer(cx, ask);
        }
        #[cfg(feature = "native")]
        if let Some((change, name)) = cx.app.dialogs.tour_move.take() {
            match Move::save(cx.app, &change) {
                Ok(mut moving) => {
                    moving.new_name(name);
                    self.moving = Some(moving);
                }
                Err(why) => cx.app.error(why),
            }
        }
        Move::ask(&mut self.moving, cx.ui, cx.app);
    }

    /// The panes of what a package changes: the packages, and before and
    /// after of what is picked.
    pub(in crate::ui::screens) fn own_panes(&self, app: &App) -> Vec<Pane> {
        let editable = app.package_document.read.as_ref().is_some_and(|r| r["editable"] == true);
        self.panes_of(if editable { view_of(app) } else { View::Files })
    }

    fn panes_of(&self, view: View) -> Vec<Pane> {
        let mut panes = vec![Pane::new(PACKAGES, "Package", Icon::Package, Place::Left).size(size::LEFT.0)];
        if view == View::Changes && !self.cards.is_empty() {
            panes.push(Pane::new(COMPARE, "What it changes", Icon::Picture, Place::Foot).size(size::PACKAGE_SHELF));
        }
        panes
    }

    /// Draw pane `id` of a package's own page. False where it is not one of
    /// these. The one at the right has what is picked, while something is.
    pub(in crate::ui::screens) fn own_pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) -> bool {
        if matches!(id, "sharing" | "share-items" | "ai-notes") {
            self.keys(cx, id);
            return false;
        }
        if !matches!(id, PACKAGES | COMPARE | "about") {
            return false;
        }
        self.ready(cx);
        let picked = id == "about" && !matches!(view_of(cx.app), View::Files | View::Sharing);
        if id == "about" && !picked {
            self.keys(cx, id);
        }
        if id == "about" && (!picked || cx.app.changes_page.lead().is_none()) {
            return false;
        }
        self.keys(cx, id);
        let ask = if picked {
            let pack = self.pack();
            self.side.draw(cx, &pack)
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
            COMPARE => {
                let pack = self.pack();
                return self.shelf(cx, &pack);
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

}

/// Rows of messages at the top of `room`. The room left under them.
fn messages(ui: &Ui, said: &[(Level, String)], dock: &mut Dock<'_>) {
    if said.is_empty() {
        return;
    }
    let rows = vec![Len::Is(size::MESSAGE_ROW); said.len()];
    dock.top(size::MESSAGE_ROW * said.len() as f32 + 2.0 * space::icon(), |area| {
        let rows = area.pad(Pad::sides(space::edge(), space::icon())).rows(&rows, 0.0);
        for (area, (level, words)) in rows.into_iter().zip(said) {
            area.draw(ui, |area| feedback::message(ui, *level, words, area.width()));
        }
    });
}

impl Changes {
    pub(in crate::ui::screens) fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some(PACKAGES),
            Place::Foot => Some(COMPARE),
            _ => None,
        }
    }

    pub(in crate::ui::screens) fn status(&self, app: &App) -> Status {
        let page = &app.changes_page;
        let shown = view_of(app);
        let (hint, count) = match shown {
            View::Changes if !page.list => ("Return opens it where it is edited. Drag it to another package to move it", counted(self.cards.count(), "thing")),
            View::Files | View::Sharing => {
                let items = app.package_document.read.as_ref().and_then(|r| r["items"].as_array()).map_or(0, Vec::len);
                ("Return opens a file. Delete takes it out of the package", counted(items, "item"))
            }
            View::Changes | View::History => ("Return opens it where it is edited. Shift and Command pick more", counted(self.rows.keys().len(), "change")),
            View::Levels => ("Return opens it where it is edited", counted(self.levels.count(), "level")),
        };
        let cards = shown == View::Changes && !page.list;
        let picked = if cards { self.cards.picked(app) } else { page.picked().len() };
        let mut cells = Vec::new();
        if cards && picked > 0 {
            let words = format!("{picked} of {} picked", self.cards.count());
            cells.push(Cell { id: "picked", words, does: "What is picked. Shift and Command pick more", acts: false });
        } else {
            cells.push(Cell { id: "shown", words: count, does: "How many the page lists", acts: false });
            if matches!(shown, View::Changes | View::Levels) && picked > 1 {
                let words = format!("{} picked", counted(picked, "change"));
                cells.insert(0, Cell { id: "picked", words, does: "What is picked. Shift and Command pick more", acts: false });
            }
        }
        if shown == View::Changes && let Some(levels) = page.lead().and_then(|key| self.side.reach(key)) {
            cells.push(Cell { id: "reach", words: counted(levels, "level"), does: "How many levels the change picked is looked for on", acts: false });
        }
        cells.push(match app.unsaved_count() {
            0 => Cell { id: "saved", words: "All saved".to_owned(), does: "No edit is left to save", acts: false },
            left => Cell { id: "unsaved", words: format!("{left} not saved"), does: "Edits that are not saved. Press to save them all", acts: true },
        });
        Status { hint: hint.to_owned(), cells }
    }

    pub(in crate::ui::screens) fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "unsaved" {
            cx.actions.push(Action::SaveAll);
        }
    }
}
