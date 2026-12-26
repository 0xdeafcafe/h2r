//! The frame every screen sits in (docs/apps/studio/screens.md). A screen
//! says what it has through [`Screen`]: its document, the panes round it,
//! its tools and its line of the status bar. The frame places them, draws
//! their titles and tabs, and moves the keyboard between them, so a screen
//! never draws a window, a title or a splitter.
//!
//! ```text
//! +-----------------------------------------------------------+
//! | title                                     Search or run    |  chrome
//! | FILE EDIT VIEW ...                                         |
//! | Back New Open Save  Play ...                     Saves to  |  toolbar
//! | open documents                                             |  doc_tabs
//! +--------+---+----------------------------------+----------+
//! | Left   | s | tools                            | Right    |
//! |        | t +----------------------------------+          |
//! |        | r | document                         +----------+
//! |        | i |                                  | Below    |
//! |        | p |                                  |          |
//! |        +---+----------------------------------+          |
//! |        | Foot                                 |          |
//! +--------+--------------------------------------+----------+
//! | panes put away                                           |  foot
//! | hint                                       status cells  |
//! +----------------------------------------------------------+
//! ```

#[cfg(feature = "native")]
mod account;
#[cfg(feature = "native")]
pub(super) mod chrome;
#[cfg(not(feature = "native"))]
#[path = "browser_chrome.rs"]
pub(super) mod chrome;
#[cfg(feature = "native")]
mod doc_tabs;
#[cfg(feature = "native")]
pub(super) mod foot;
mod places;
#[cfg(feature = "native")]
pub(super) mod tab_menu;
#[cfg(feature = "native")]
mod tab_words;
#[cfg(feature = "native")]
mod toolbar;

use std::collections::BTreeMap;

use dear_imgui_rs::{FocusedFlags, StyleVar, Ui, WindowFlags};

use super::Studio;
use super::frame::{Rect, pinned};
use super::kit::icon::Icon;
use super::kit::pane::{self, Title};
use super::kit::tips::Bound;
use super::kit::tokens::size;
use super::kit::{bar, tabs, touch};
use crate::theme;
use crate::app::shell::Page;
use crate::app::{Action, App};
use crate::viewport::Gpu;

/// What a screen draws with. `ui`'s cursor is at the top left of the room
/// it was given.
pub(crate) struct Cx<'a, 'g> {
    pub ui: &'a Ui,
    pub app: &'a mut App,
    pub gpu: &'a mut Gpu<'g>,
    /// Commands to run after the frame: what changes a document goes
    /// through here, so it can be undone.
    pub actions: &'a mut Vec<Action>,
    /// State the old panels still keep on the window. A new screen keeps
    /// its own on itself.
    pub studio: &'a mut Studio,
    /// The page in front, for a screen that draws more than one.
    pub page: Page,
    /// The room given, in points.
    pub room: [f32; 2],
    /// This part of the window has the keyboard.
    pub focused: bool,
    asked: &'a mut Vec<&'static str>,
}

impl Cx<'_, '_> {
    /// Bring the screen's pane `id` in front, opening it if it is closed.
    pub(crate) fn show_pane(&mut self, id: &'static str) {
        self.asked.push(id);
    }
}

/// Where a pane first sits. Panes of one place share it, as tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Place {
    Left,
    /// The right, over [`Place::Below`].
    Right,
    Below,
    /// Under the document.
    Foot,
}

/// A pane of a screen: what the frame needs to place it and name it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pane {
    /// Its key in the screen: what [`Screen::pane`] is asked for.
    pub id: &'static str,
    pub words: &'static str,
    pub icon: Icon,
    pub place: Place,
    /// How wide it starts (how tall, for `Below` and `Foot`).
    pub size: f32,
    /// The keys that go to it.
    pub key: Bound,
}

impl Pane {
    pub(crate) const fn new(id: &'static str, words: &'static str, icon: Icon, place: Place) -> Self {
        let size = match place {
            Place::Left | Place::Right => 284.0,
            Place::Below => 360.0,
            Place::Foot => 200.0,
        };
        Self { id, words, icon, place, size, key: Bound::None }
    }

    pub(crate) const fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub(crate) const fn key(mut self, key: Bound) -> Self {
        self.key = key;
        self
    }
}

/// A cell at the right of the status bar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cell {
    pub id: &'static str,
    pub words: String,
    /// Its tooltip.
    pub does: &'static str,
    /// Pressing it runs [`Screen::pressed`].
    pub acts: bool,
}

/// A screen's line of the status bar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Status {
    /// What the next press would do, or what is under the pointer.
    pub hint: String,
    pub cells: Vec<Cell>,
}

/// The bars a screen has round its document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Bars {
    /// [`Screen::tools`], over it.
    pub tools: bool,
    /// [`Screen::strip`], at its left.
    pub strip: bool,
}

/// A pane more than one screen has beside its document: Level, Library,
/// Package. It is written once, in `ui::screens::shared`, and keeps its own
/// state, so a scroll or a search stays from one document to the next.
pub(crate) trait SharedPane {
    /// Its id is its own: no screen has a pane of that name.
    fn pane(&self) -> Pane;

    /// Whether it stands beside `page`, which a [`Screen`] draws.
    fn beside(&self, app: &App, page: Page) -> bool;

    /// What its tab says after its name: "9", "2 to save".
    fn note(&self, app: &App) -> Option<String> {
        let _ = app;
        None
    }

    /// Its content, under its title.
    fn draw(&mut self, cx: &mut Cx<'_, '_>);
}

/// One screen of the window. Only the first three are asked of every one.
/// Everything is drawn with `ui::kit`.
pub(crate) trait Screen {
    /// Its key: its panes' sizes and places are kept under it.
    fn id(&self) -> &'static str;

    /// Whether it draws `page`, with what is open in `app`.
    fn shows(&self, app: &App, page: Page) -> bool;

    /// Its document, over the whole of `cx.room`.
    fn document(&mut self, cx: &mut Cx<'_, '_>);

    /// Its panes now, in the order of their tabs. One that has nothing to
    /// do with what is open is left out. Those of a place come after the
    /// [`SharedPane`]s there.
    fn panes(&self, app: &App) -> Vec<Pane> {
        let _ = app;
        Vec::new()
    }

    /// The pane in front at `place` until another is picked: the first one
    /// there when `None`. It may name a [`SharedPane`].
    fn starts_on(&self, place: Place) -> Option<&'static str> {
        let _ = place;
        None
    }

    /// What the tab of its pane `id` says after its name: a count.
    fn note(&self, app: &App, id: &str) -> Option<String> {
        let _ = (app, id);
        None
    }

    /// Pane `id`'s content, under its title.
    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let _ = (id, cx);
    }

    /// Which bars it has now. One it does not name here is not drawn.
    fn bars(&self, app: &App) -> Bars {
        let _ = app;
        Bars::default()
    }

    /// What can be done to its document, in the bar over it: draw them left
    /// to right with `kit::bar::next` and `kit::bar::gap`. The window's own
    /// toolbar (Save, Undo, Play) is the shell's.
    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let _ = cx;
    }

    /// The tools the pointer can take in hand, one under another in the
    /// strip at its left, with `kit::bar::strip_gap` between groups.
    fn strip(&mut self, cx: &mut Cx<'_, '_>) {
        let _ = cx;
    }

    fn status(&self, app: &App) -> Status {
        let _ = app;
        Status::default()
    }

    /// Cell `id` of its status was pressed.
    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let _ = (id, cx);
    }
}

/// The frame's own state.
#[derive(Default)]
pub(crate) struct Shell {
    screens: Vec<Box<dyn Screen>>,
    shared: Vec<Box<dyn SharedPane>>,
    /// The pane in front at each place of each screen.
    front: BTreeMap<(&'static str, Place), &'static str>,
}

/// A window of the frame: no inset of its own, and it never scrolls. What
/// is in it does.
const FLAGS: WindowFlags = WindowFlags::NO_SCROLLBAR.union(WindowFlags::NO_SCROLL_WITH_MOUSE);

impl Shell {
    pub(crate) fn new() -> Self {
        Self { screens: super::screens::all(), shared: super::screens::shared(), front: BTreeMap::new() }
    }

    /// A screen in front of the others, for a test of a part of one.
    #[cfg(test)]
    pub(super) fn add(&mut self, screen: Box<dyn Screen>) {
        self.screens.insert(0, screen);
    }

    fn screen_of(&self, app: &App, page: Page) -> Option<usize> {
        self.screens.iter().position(|s| s.shows(app, page))
    }

    /// Whether a [`Screen`] draws `page`, with its own panes round it.
    pub(super) fn has(&self, app: &App, page: Page) -> bool {
        self.screen_of(app, page).is_some()
    }

    fn draw(&mut self, n: usize, r: Rect, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Self { screens, shared, front } = self;
        let screen = screens[n].as_mut();
        let id = screen.id();
        if let Some(cell) = cx.studio.chrome.pressed.take() {
            screen.pressed(cell, cx);
        }
        let beside = shared.iter().filter(|p| p.beside(cx.app, cx.page)).map(|p| p.pane());
        let panes: Vec<Pane> = beside.chain(screen.panes(cx.app)).collect();
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let _least = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));

        let placed = places::place(r, |place| panes.iter().find(|p| p.place == place).map(|p| p.size));
        for (place, area) in &placed.panes {
            let here: Vec<&Pane> = panes.iter().filter(|p| p.place == *place).collect();
            let on = |id: &str| here.iter().position(|p| p.id == id);
            let picked = front.get(&(id, *place)).and_then(|f| on(f));
            let on = picked.or_else(|| screen.starts_on(*place).and_then(on)).unwrap_or(0);
            let shown = here[on];
            part(cx, &format!("{}###pane-{id}-{}", shown.words, shown.id), *area, |cx| {
                let [w, h] = cx.room;
                pane::ground(cx.ui, [w, h], false);
                let title = Title { id: shown.id, words: shown.words, focused: cx.focused, pinned: true, closes: false, moves: false, key: shown.key };
                title.show(cx.ui, w);
                let tabs_h = if here.len() > 1 { size::FOOT_TAB } else { 0.0 };
                cx.room = [w, (h - size::PANE_TITLE - tabs_h).max(1.0)];
                touch::scroll(cx.ui, &format!("##pane-{}", shown.id), cx.room, || match shared.iter_mut().find(|p| p.pane().id == shown.id) {
                    Some(pane) => pane.draw(cx),
                    None => screen.pane(shown.id, cx),
                });
                if here.len() > 1 {
                    let tab = |p: &&Pane| {
                        let note = match shared.iter().find(|s| s.pane().id == p.id) {
                            Some(pane) => pane.note(cx.app),
                            None => screen.note(cx.app, p.id),
                        };
                        note.map_or_else(|| p.words.to_owned(), |note| format!("{} {note}", p.words))
                    };
                    let words: Vec<String> = here.iter().map(tab).collect();
                    let words: Vec<&str> = words.iter().map(String::as_str).collect();
                    if let Some(to) = tabs::foot_tabs(cx.ui, &format!("{id}-{place:?}"), &words, on, w) {
                        front.insert((id, *place), here[to].id);
                    }
                }
            });
        }
        let mut document = placed.document;
        let bars = screen.bars(cx.app);
        if bars.strip {
            let (strip, rest) = document.cut_left(size::STRIP);
            document = rest;
            part(cx, &format!("###strip-{id}"), strip, |cx| {
                bar::strip(cx.ui, cx.room[1], || screen.strip(cx));
            });
        }
        if bars.tools {
            let (tools, rest) = document.cut_top(size::TOOLBAR);
            document = rest;
            part(cx, &format!("###tools-{id}"), tools, |cx| {
                bar::ground(cx.ui, cx.room[0], cx.room[1]);
                screen.tools(cx);
            });
        }
        part(cx, &format!("###screen-{id}"), document, |cx| {
            pane::ground(cx.ui, cx.room, true);
            screen.document(cx);
        });

        // The foot draws it, once every page has said its line.
        cx.studio.chrome.said = screen.status(cx.app);
        for asked in std::mem::take(cx.asked) {
            if let Some(p) = panes.iter().find(|p| p.id == asked) {
                front.insert((id, p.place), p.id);
            }
        }
    }
}

/// A window of the frame over `r`, `cx` made to say its room and whether
/// the keyboard is in it.
fn part(cx: &mut Cx<'_, '_>, name: &str, r: Rect, body: impl FnOnce(&mut Cx<'_, '_>)) {
    let ui = cx.ui;
    pinned(ui.window(name), r, FLAGS).build(|| {
        // What opens from the part has its own inset.
        let _popups = theme::popup_padding(ui);
        cx.room = r.size;
        cx.focused = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
        body(cx);
    });
}

impl Studio {
    /// Draw `page` over `r` if a [`Screen`] has it. Whether one had.
    pub(super) fn screen(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, page: Page, r: Rect, actions: &mut Vec<Action>) -> bool {
        let Some(n) = self.shell.screen_of(app, page) else { return false };
        // The frame is off the window while it draws, so a screen can use
        // the rest of it.
        let mut shell = std::mem::take(&mut self.shell);
        let mut asked = Vec::new();
        let mut cx = Cx { ui, app, gpu, actions, studio: self, page, room: r.size, focused: false, asked: &mut asked };
        shell.draw(n, r, &mut cx);
        self.shell = shell;
        true
    }
}
