//! History (docs/apps/studio/design/history.md): everything that was done,
//! whoever did it. The list is at the left ([`list`]). The entry picked fills
//! the document ([`shown`]): what it changed before and after, its values,
//! and along the foot the strip of time. Where going back would change what
//! changed again since, both ways stand side by side ([`settle`]).
//!
//! What is shown and picked is `app::past`'s, which the agent API reads and
//! sets too. Everything a press asks for is an `app::past::Ask`.

mod list;
mod rows;
#[cfg(test)]
pub(crate) mod sample;
pub(in crate::ui::screens) mod seen;
mod settle;
mod shown;

use std::sync::Arc;

use dear_imgui_rs::{Key, Ui};

use super::model::free;
use crate::app::changes_view::View;
use crate::app::dates;
use crate::app::frame::plural;
use crate::app::past::{Art, Ask, Book, Entry, Filter, Kind, Stands, Way, Who};
use crate::app::shell::{Dest, Doc, LinkPage, Page};
use crate::app::{Action, App};
use crate::ui::interact;
use crate::ui::kit::card::{Shot, Shown};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Stick};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::map_list::MapListUi;
use crate::ui::shell::{Cell, Cx, Pane, Place, Screen, Status};
use crate::viewport::Gpu;

const LIST: &str = "list";
const LIST_W: f32 = size::RIGHT.0;

/// The keys, as `app::shortcuts` names them.
const KEEP_KEY: &str = "Keep what waits, or save what is not saved";
const UNDO_KEY: &str = "Undo the entry, or discard what waits or a save point";
const LOOK_KEY: &str = "Look at everything as it was then, or as it is";
const POINT_KEY: &str = "Make a save point";
const RENAME_KEY: &str = "Give the entry other words";
const FIND_KEY: &str = "Find in History";
const OPEN_KEY: &str = "Open what the entry changed";

/// Whether the keyboard is the page's.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    app.front_page() == Page::Link(LinkPage::History)
}

/// The icon of a sort of thing.
pub(in crate::ui::screens) fn icon(kind: Kind) -> Icon {
    match kind {
        Kind::Values => Icon::Settings,
        Kind::Level => Icon::Level,
        Kind::Object => Icon::Crate,
        Kind::Model => Icon::Mesh,
        Kind::Texture => Icon::Picture,
        Kind::Sound => Icon::Sound,
        Kind::Script => Icon::Script,
        Kind::Menu => Icon::Tiles,
        Kind::Sky => Icon::Sky,
        Kind::Words => Icon::Text,
        Kind::Package => Icon::Package,
    }
}

/// "14:32", on this machine's clock.
fn hour(ms: u64) -> String {
    let (_, _, _, h, m) = dates::local_time(ms);
    format!("{h:02}:{m:02}")
}

/// A picture on the GPU, kept under `key` until it is another one.
pub(in crate::ui::screens) fn upload(pictures: &mut MapListUi, gpu: &mut Gpu<'_>, key: &str, art: &Art) -> Option<Shown> {
    Some((pictures.picture(gpu, key, art)?, [art.width, art.height]))
}

/// A key as it goes down, once.
fn pressed(ui: &Ui, key: Key) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

#[derive(Default)]
pub(in crate::ui) struct History {
    saves: super::changes::saves::Saves,
    #[cfg(feature = "native")]
    review: crate::ui::review::ReviewUi,
    /// The frame the rest was read in.
    frame: Option<usize>,
    book: Arc<Book>,
    rows: rows::Rows,
    /// What the rows were made of: the book, the filter and the hour.
    made_of: Option<(Arc<Book>, Filter, u64)>,
    /// The book's entries from the oldest, as the strip of time has them.
    line: Vec<usize>,
    /// Where on that line each day begins, and its name.
    days: Vec<(usize, String)>,
    /// The places on it that the strip always draws: the first of each day,
    /// and the save points.
    always: Vec<usize>,
    list: list::List,
    front: shown::Front,
    pictures: MapListUi,
    /// What to do after the frame.
    asks: Vec<Ask>,
}

impl History {
    /// What is in front, read once a frame by whichever part draws first.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        let frame = cx.ui.frame_count();
        if self.frame == Some(frame) {
            return;
        }
        self.frame = Some(frame);
        cx.app.past_follow();
        let past = &mut cx.app.past;
        self.book = past.book.clone().unwrap_or_default();
        let now = past.now_ms();
        let hours = now / 3_600_000;
        let fresh = self.made_of.as_ref().is_some_and(|(book, filter, at)| Arc::ptr_eq(book, &self.book) && *filter == past.page.filter && *at == hours);
        if !fresh {
            self.rows.read(&self.book, &past.page.filter, now);
            self.list.stand(&self.rows);
            let entries = self.book.entries();
            let stands = |n: &usize| !matches!(entries[*n].stands, Stands::Waiting | Stands::Unsaved);
            self.line = (0..entries.len()).rev().filter(stands).collect();
            self.days = days(&self.book, &self.line, now);
            let points = (0..self.line.len()).filter(|n| entries[self.line[*n]].is_point());
            self.always = self.days.iter().map(|(at, _)| *at).chain(points).collect();
            self.always.sort_unstable();
            self.always.dedup();
            self.made_of = Some((self.book.clone(), past.page.filter.clone(), hours));
        }
        // Keep a pick that fits the filter, even if its day is folded.
        let picked_is_listed = past.page.picked.as_deref().and_then(|key| self.book.entry(key))
            .is_some_and(|entry| past.page.filter.takes(entry));
        if !picked_is_listed && past.book.is_some() && past.page.then.is_none() {
            let first = self.rows.entries().next().map(|n| self.book.entries()[n].key.clone());
            if past.page.picked != first {
                past.pick(first);
            }
        }
        if let Some(key) = cx.app.past.page.picked.clone() {
            cx.app.past_detail(&key);
        }
    }

    /// The page's own keys, in whichever part has the keyboard.
    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if cx.app.past.page.saves_open || !cx.focused || !free(ui) || ui.is_any_item_active() {
            return;
        }
        let io = ui.io();
        if io.key_super() || io.key_ctrl() || io.key_alt() || io.key_shift() {
            return;
        }
        if cx.app.past.page.choosing {
            if pressed(ui, Key::Escape) {
                interact::consume_escape();
                cx.app.past.page.choosing = false;
            }
            return;
        }
        if pressed(ui, Key::S) && (cx.app.session.is_open() || !self.book.entries().is_empty()) {
            self.asks.push(Ask::Point(String::new()));
        }
        if self.book.entries().is_empty() {
            return;
        }
        self.step(cx);
        let along = i8::from(ui.is_key_pressed(Key::RightArrow)) - i8::from(ui.is_key_pressed(Key::LeftArrow));
        if along != 0 {
            self.front.nudge(f32::from(along));
        }
        for (key, way) in [(Key::Key1, Way::Line), (Key::Key2, Way::Beside), (Key::Key3, Way::Blink)] {
            if pressed(ui, key) {
                cx.app.past.page.way = way;
            }
        }
        if pressed(ui, Key::Slash) {
            self.list.find = true;
        }
        let Some(entry) = cx.app.past.front().map(|(entry, _)| entry.clone()) else { return };
        if pressed(ui, Key::F2) {
            self.front.rename(&entry);
        }
        if pressed(ui, Key::K) {
            self.asks.extend(keep(&entry));
        }
        if pressed(ui, Key::O) && opens(&entry) {
            self.asks.push(Ask::Open(entry.key.clone()));
        }
        if pressed(ui, Key::Delete) || pressed(ui, Key::Backspace) {
            self.asks.extend(undo(&entry));
        }
        let then = cx.app.past.page.then.is_some();
        if pressed(ui, Key::T) && (then || entry.looks_back()) {
            self.asks.push(Ask::Look((!then).then_some(entry.key)));
        }
        if pressed(ui, Key::Escape) && then {
            self.asks.push(Ask::Look(None));
        }
    }

    /// Step over entries in the open groups, skipping headings.
    fn step(&mut self, cx: &mut Cx<'_, '_>) {
        if ![Key::UpArrow, Key::DownArrow, Key::Home, Key::End, Key::PageUp, Key::PageDown]
            .into_iter().any(|key| cx.ui.is_key_pressed(key))
        {
            return;
        }
        let listed: Vec<usize> = self.rows.entries().collect();
        let picked = cx.app.past.page.picked.as_deref().and_then(|key| self.book.place(key));
        let on = listed.iter().position(|n| Some(*n) == picked);
        let page = (cx.room[1] / crate::ui::kit::moment::MOMENT) as usize;
        let Some(i) = interact::list_step(cx.ui, on, listed.len(), page) else { return };
        let to = listed[i];
        cx.app.past.pick(Some(self.book.entries()[to].key.clone()));
    }

    fn send(&mut self, cx: &mut Cx<'_, '_>) {
        cx.actions.extend(self.asks.drain(..).map(Action::Past));
    }

    /// Before the first edit the level card leads back to the editor. It
    /// isn't a historical snapshot, so don't put it in the comparison.
    fn first(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !cx.app.session.is_open() {
            let act = ("Open a level", "Choose a level in Games", Bound::None);
            if feedback::empty_keyed(ui, "history-first", Icon::Clock, "Start with a level",
                "Your first edit appears here. Pick an edit to compare what changed or undo it.", Some(act), cx.room)
            {
                cx.actions.push(Action::Go(Dest::Key("games".into())));
            }
            return;
        }
        let outer = Area::here(ui, cx.room);
        let width = outer.width().min(size::EMPTY_WIDTH);
        let card = Shot::height(width);
        let help = size::BAND * 6.0;
        let area = if outer.height() >= card + space::edge() + help {
            let centre = outer.stick(Stick::Centre, [outer.width(), card + space::edge() + help]);
            let title = cx.app.doc_title(Doc::Map);
            let picture = cx.app.loaded_map().and_then(|map| cx.app.test_level_picture(map)).and_then(|p| {
                Some((self.pictures.picture(cx.gpu, "history-level", &p)?, [p.width, p.height]))
            });
            let mut dock = Dock::new(ui, centre);
            dock.gap(space::edge()).top(card, |top| {
                top.stick(Stick::Centre, [width, card]).draw(ui, |area| {
                    let level = Shot {
                        id: "history-level", tip: Tip::new(&title, "Return to the level editor"),
                        picture, icon: Icon::Level, note: "Open in World", off: None,
                    };
                    if level.show(ui, area.width()).clicked {
                        cx.actions.push(Action::Go(Dest::Level));
                    }
                });
            });
            dock.rest()
        } else {
            outer
        };
        area.draw(ui, |area| {
            let act = ("Make a save point…", "Name this moment so you can return to it", Bound::Panel(POINT_KEY));
            if feedback::empty_keyed(ui, "history-first", Icon::Clock, "Before your first edit",
                "Make a save point to return to this version. Edits appear here automatically.", Some(act), area.size())
            {
                self.asks.push(Ask::Point(String::new()));
            }
        });
    }
}

/// Where on `line` each day begins, and its name.
fn days(book: &Book, line: &[usize], now: u64) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < line.len() {
        let (day, much) = crate::app::past::rows::day_of(book, &line[at..], now);
        out.push((at, day));
        at += much;
    }
    out
}

/// What keeps an entry that is in no package yet, or takes it in again.
fn keep(entry: &Entry) -> Option<Ask> {
    let key = entry.key.clone();
    #[cfg(feature = "native")]
    if entry.review.is_some_and(|(kind, _)| kind != crate::app::review::Kind::ChangeSet) && entry.stands == Stands::Waiting {
        return None;
    }
    match entry.stands {
        Stands::Waiting => Some(Ask::Keep(key)),
        Stands::Unsaved => Some(Ask::Save(key)),
        Stands::Undone => Some(Ask::Again(key)),
        Stands::Kept | Stands::Point { .. } => None,
    }
}

/// Whether what an entry is of can be brought to the front.
fn opens(entry: &Entry) -> bool {
    !entry.is_point()
}

/// What takes an entry back, or a save point off the list.
fn undo(entry: &Entry) -> Option<Ask> {
    let key = entry.key.clone();
    match entry.stands {
        Stands::Waiting => Some(Ask::Discard(key)),
        // External versions and review verdicts have their own controls.
        Stands::Kept if entry.who == Who::Commit || key.starts_with("review:") => None,
        Stands::Unsaved | Stands::Kept => Some(Ask::Undo { key, thing: None }),
        Stands::Point { .. } => Some(Ask::Discard(key)),
        Stands::Undone => None,
    }
}

fn saves_package(app: &App) -> Option<&str> {
    let page = &app.past.page;
    let picked = page.picked.as_deref().and_then(|key| key.strip_prefix("change:")?.split_once('/').map(|(id, _)| id));
    picked.or_else(|| page.package_id.as_deref().filter(|id| {
        page.filter.package.as_ref().is_some_and(|name| *name == app.changes_name(id))
    })).filter(|id| app.changes_local(id))
}

impl Screen for History {
    fn id(&self) -> &'static str {
        "history"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::History)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        self.ready(cx);
        self.saves.show(cx);
        self.keys(cx);
        if cx.app.past.book.is_none() {
            feedback::empty(cx.ui, "history-coming", Icon::Clock, "Reading what was done\u{2026}", "The newest shows first", None, cx.room);
            return;
        }
        if self.book.entries().is_empty() {
            self.first(cx);
            self.send(cx);
            return;
        }
        self.draw(cx);
        self.send(cx);
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        if app.past.book.as_ref().is_none_or(|b| b.entries().is_empty()) {
            return Vec::new();
        }
        vec![Pane::new(LIST, "History", Icon::Clock, Place::Left).size(LIST_W)]
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let waits = app.past.book.as_ref()?.waiting;
        (id == LIST && waits > 0).then(|| format!("{waits} waiting"))
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        self.keys(cx);
        if id == LIST {
            self.listed(cx);
        }
        self.send(cx);
    }

    fn status(&self, app: &App) -> Status {
        let Some(book) = &app.past.book else { return Status::default() };
        if book.entries().is_empty() {
            return Status::default();
        }
        let hint = if app.past.page.then.is_some() {
            "Everything shows as it was then. Escape goes back to now"
        } else {
            "Use the arrows to select an edit. Drag the timeline to look back."
        };
        let mut cells = Vec::new();
        let waits = book.waiting;
        if waits > 0 {
            cells.push(Cell { id: "waits", words: format!("{waits} waiting for you"), does: "What an assistant made and you have not kept or discarded. Press to see it", acts: true });
        }
        let unsaved = book.unsaved;
        if unsaved > 0 {
            cells.push(Cell { id: "unsaved", words: format!("{unsaved} not saved"), does: "Edits that are not saved. Press to save them all", acts: true });
        }
        let kept = plural(book.saved, "entry", "entries");
        let (words, does) = match book.more {
            true => (format!("{kept} so far"), "Older entries are still being read"),
            false => (kept, "How many saved entries there are"),
        };
        cells.push(Cell { id: "kept", words, does, acts: false });
        if saves_package(app).is_some() {
            cells.push(Cell { id: "saves", words: "Saved entries".into(), does: "Lists the individual saves for this package", acts: true });
        }
        Status { hint: hint.to_owned(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "unsaved" => cx.actions.push(Action::SaveAll),
            "saves" => {
                if let Some(id) = saves_package(cx.app).map(str::to_owned)
                    && cx.app.changes_show(&id).is_ok()
                {
                    cx.app.changes_page.view = View::History;
                    cx.app.past.page.package_id = Some(id);
                    cx.app.past.page.saves_open = true;
                }
            }
            "waits" => {
                let waits = cx.app.past.book.as_ref().and_then(|b| b.entries().iter().find(|e| e.stands == Stands::Waiting));
                if let Some(entry) = waits {
                    if !cx.app.past.page.filter.takes(entry) {
                        cx.app.past.page.filter = Filter::default();
                    }
                    cx.app.past.pick(Some(entry.key.clone()));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[test]
fn history_only_offers_timeline_navigation_with_entries() {
    let mut app = App::new();
    let history = History::default();
    app.past = sample::first();
    assert!(history.status(&app).hint.is_empty());
    assert!(history.status(&app).cells.is_empty());
    assert!(history.panes(&app).is_empty());
    app.past = sample::day("hill");
    assert!(history.status(&app).hint.contains("timeline"));
    assert_eq!(history.panes(&app).len(), 1);
}
