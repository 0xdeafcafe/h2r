//! The frame every screen sits in (docs/apps/studio/screens.md). A screen
//! says what it has through [`Screen`]: its document, the panes round it,
//! its tools and its line of the status bar. The frame places them, draws
//! their titles and tabs, and moves the keyboard between them, so a screen
//! never draws a window, a title or a splitter. The last registered
//! document screen handles pages without a specialised editor.
//!
//! ```text
//! +-----------------------------------------------------------+
//! | title                                     Search or run    |  chrome
//! | FILE EDIT VIEW ...                                         |
//! | Back New Open Save  Play ...                     Saves to  |  toolbar
//! +--------+--------------------------------------+----------+
//! | Left   | open documents                       | Right    |  doc_tabs
//! |        +---+----------------------------------+          |
//! |        | s | tools                            |          |  docks
//! |        | t +----------------------------------+----------+
//! |        | r | document                         | Below    |
//! |        | i |                                  |          |
//! |        | p |                                  |          |
//! |        +---+----------------------------------+          |
//! |        | Foot                                 |          |
//! +--------+--------------------------------------+----------+
//! | panes put away, when there are any                       |
//! | hint                                       status cells  |  foot
//! +----------------------------------------------------------+
//! ```

#[cfg(feature = "native")]
mod account;
#[cfg(feature = "native")]
pub(super) mod chrome;
#[cfg(not(feature = "native"))]
#[path = "browser_chrome.rs"]
pub(super) mod chrome;
pub(super) mod doc_tabs;
mod docks;
mod empty;
mod focus;
mod halves;
#[cfg(feature = "native")]
mod foot;
pub(super) mod level_drag;
mod places;
pub(super) mod tab_menu;
mod tab_words;
#[cfg(feature = "native")]
mod toolbar;
#[cfg(not(feature = "native"))]
mod page_facts;
mod played;
#[path = "window_panes/changes.rs"]
pub(in crate::ui) mod changes;
#[cfg(feature = "native")]
#[path = "window_panes/review.rs"]
mod review;
#[cfg(feature = "native")]
mod window_panes;
#[cfg(not(feature = "native"))]
#[path = "browser_panes.rs"]
mod window_panes;

use dear_imgui_rs::{StyleVar, Ui, WindowFlags};

use super::Studio;
use super::frame::pinned;
use crate::ui::kit::layout::Area;
use super::kit::icon::Icon;
use super::kit::tips::Bound;
use super::kit::tokens::size;
use crate::app::shell::Page;
use crate::app::{Action, App};
use crate::theme;
use crate::viewport::Gpu;

/// Where a pane first sits.
pub(crate) use crate::app::panes::Place;
pub(super) use docks::Go;
use focus::Part;


/// Whether nothing is open, and the document area lists the ways in where
/// Home would be.
pub(super) fn is_empty(app: &App) -> bool {
    empty::shows(app, app.front_page())
}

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
        crate::ui::kit::touch::acted_on("show_pane", id);
        self.asked.push(id);
    }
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
    /// Preferred height above a lower pane in the right column, until resized.
    pub(crate) top_height: Option<f32>,
    /// The group follows this size when the pane is in front, until resized.
    pub(crate) use_size_when_front: bool,
    /// The keys that go to it while it is not docked in front: there it has
    /// Option and its place's number.
    pub key: Bound,
    /// Its pin lifts it off the page, and does not put it away: the pane
    /// says how ([`SharedPane::leaves`]).
    pub floats: bool,
}

impl Pane {
    pub(crate) const fn new(id: &'static str, words: &'static str, icon: Icon, place: Place) -> Self {
        Self { id, words, icon, place, size: Self::usual(place), top_height: None, use_size_when_front: false, key: Bound::None, floats: false }
    }

    /// How big a place starts.
    const fn usual(place: Place) -> f32 {
        match place {
            Place::Left => size::LEFT.0,
            Place::Right => size::RIGHT.0,
            Place::Below => 360.0,
            Place::Foot => 200.0,
        }
    }

    pub(crate) const fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub(crate) const fn size_when_front(mut self, size: f32) -> Self {
        self.size = size;
        self.use_size_when_front = true;
        self
    }

    pub(crate) const fn key(mut self, key: Bound) -> Self {
        self.key = key;
        self
    }

    pub(crate) const fn floats(mut self) -> Self {
        self.floats = true;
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

    /// Whether it may be the one in front beside `page` before another is
    /// picked.
    fn leads(&self, app: &App, page: Page) -> bool {
        let _ = (app, page);
        true
    }

    /// What its tab says after its name: "9", "2 to save".
    fn note(&self, app: &App) -> Option<String> {
        let _ = app;
        None
    }

    /// What its title says, where that is more than its name.
    fn title(&self) -> Option<String> {
        None
    }

    /// Once a frame on a page with a screen, whether it stands there or not.
    /// True when it is to come in front.
    fn follow(&mut self, ui: &Ui) -> bool {
        let _ = ui;
        false
    }

    /// Its cross was pressed, or the pin of one that floats. True when it
    /// goes by itself: the page does not keep it closed.
    fn leaves(&mut self, closes: bool) -> bool {
        let _ = closes;
        false
    }

    /// Its content, under its title.
    fn draw(&mut self, cx: &mut Cx<'_, '_>);
}

/// Why a page has no half of its own ([`Screen::beside`]).
pub(crate) const NOT_BESIDE: &str = "This page cannot stand beside another yet";

/// One screen of the window. Only the first three are asked of every one.
/// Everything is drawn with `ui::kit`.
pub(crate) trait Screen {
    /// Its key: its panes' sizes and places are kept under it.
    fn id(&self) -> &'static str;

    /// The key they are kept under now, for a screen whose panes stand
    /// another way for some of its work.
    fn kept_as(&self, app: &App) -> &'static str {
        let _ = app;
        self.id()
    }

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

    /// The pane in front at `place` until another is picked: when `None`,
    /// the first of [`Screen::panes`] there, and a [`SharedPane`] only where
    /// the screen has none of its own. It may name a [`SharedPane`].
    fn starts_on(&self, place: Place) -> Option<&'static str> {
        let _ = place;
        None
    }

    /// What the tab of its pane `id` says after its name: a count.
    fn note(&self, app: &App, id: &str) -> Option<String> {
        let _ = (app, id);
        None
    }

    /// A live heading for this pane. Its tab and saved identity stay fixed.
    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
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

    /// Whether `page` can stand beside another document (`app::split`), or
    /// why not. The link it is on is [`App::drawn_link`].
    fn beside(&self, app: &App, page: Page) -> Result<(), String> {
        let _ = (app, page);
        Err(NOT_BESIDE.to_owned())
    }

    /// Its document in the half that is not in front, over `cx.room`. It is
    /// only seen: no key and no button reach it, and what it asks for is
    /// dropped. It draws `cx.page` on [`App::drawn_link`], and changes
    /// nothing the page in front has.
    fn rest(&mut self, cx: &mut Cx<'_, '_>) {
        let _ = cx;
    }

    /// Cell `id` of its status was pressed.
    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let _ = (id, cx);
    }
}

/// The frame's own state.
pub(crate) struct Shell {
    screens: Vec<Box<dyn Screen>>,
    shared: Vec<Box<dyn SharedPane>>,
    /// The screen that is drawn.
    now: Option<usize>,
    /// The parts of the page the last frame drew, those over others last.
    parts: Vec<(Part, Area)>,
    /// The part with the keyboard.
    has: Part,
    /// The part it is on its way to, and for how many frames more it is
    /// looked for.
    want: Option<(Part, u8)>,
    /// Escape sent the keyboard back to the document this frame: it goes
    /// in the next, so the same press is not the page's too.
    stepped: bool,
    /// The places docked, in the order Option and a number go to them.
    docked: Vec<Place>,
    /// The pane that fills the window.
    filled: Option<&'static str>,
    /// The pane that was in front on each page where the assistant was
    /// carried over it.
    covered: std::collections::HashMap<&'static str, Option<String>>,
    /// Every pane is at the window's edge until one is asked for, on every
    /// page.
    folded: bool,
    /// [`Self::folded`] as the App was last told (`Panes::folded`).
    told: bool,
    /// The window's own pane open at the foot in the last frame.
    foot: Option<window_panes::WindowPane>,
    /// The search of the pane at the left is asked for, and for how many
    /// frames more it is looked for.
    seek: Option<u8>,
    /// The pane slid out from the window's edge.
    out: Option<&'static str>,
    /// Its ImGui window last frame, even when it covers another window's middle.
    out_window: Option<u32>,
    /// The pane menu asks for the resize grip's keyboard focus.
    resize_focus: Option<Part>,
    /// The page last drawn, by its arrangement's key.
    page: Option<(&'static str, Page)>,
    /// The pane picked in the Window menu, for the next frame.
    picked: Option<&'static str>,
    /// What was done to a document's tab, until the frame is drawn.
    tab: Option<doc_tabs::Asked>,
    tab_name: Option<doc_tabs::Name>,
    /// Two documents at once.
    halves: halves::Halves,
}

impl Default for Shell {
    /// The frame while its own is lent out: it has no screens.
    fn default() -> Self {
        Self::with(Vec::new(), Vec::new())
    }
}

/// A window of the frame: no inset of its own, and it never scrolls. What
/// is in it does.
const FLAGS: WindowFlags = WindowFlags::NO_SCROLLBAR.union(WindowFlags::NO_SCROLL_WITH_MOUSE);

/// A row of the frame, `r` big, `body` drawn from its top left.
pub(crate) fn row(ui: &Ui, name: &str, r: Area, body: impl FnOnce()) {
    let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
    let _least = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
    pinned(ui.window(name), r, FLAGS | WindowFlags::NO_FOCUS_ON_APPEARING).build(|| {
        // What opens from the row has its own inset.
        let _popups = crate::ui::kit::popup_anchor::padding(ui);
        body();
        crate::ui::kit::touch::settle_cursor(ui);
    });
}

impl Shell {
    pub(crate) fn new() -> Self {
        Self::with(super::screens::all(), super::screens::shared())
    }

    fn with(screens: Vec<Box<dyn Screen>>, shared: Vec<Box<dyn SharedPane>>) -> Self {
        Self {
            screens,
            shared,
            now: None,
            parts: Vec::new(),
            has: Part::Document,
            want: None,
            stepped: false,
            docked: Vec::new(),
            filled: None,
            covered: Default::default(),
            folded: false,
            told: false,
            foot: None,
            seek: None,
            out: None,
            out_window: None,
            resize_focus: None,
            page: None,
            picked: None,
            tab: None,
            tab_name: None,
            halves: Default::default(),
        }
    }

    fn screen_of(&self, app: &App, page: Page) -> Option<usize> {
        self.screens.iter().position(|s| s.shows(app, page))
    }

    /// The key of the screen in front, or nothing where a page has none.
    #[cfg(feature = "native")]
    pub(in crate::ui) fn front_id(&self, app: &App) -> &'static str {
        self.screen_of(app, app.front_page()).map_or("", |n| self.screens[n].id())
    }

    /// Where the document in front lies, as the last frame drew it.
    #[cfg(feature = "native")]
    pub(in crate::ui) fn document_area(&self) -> Option<Area> {
        self.parts.iter().find(|(part, _)| *part == Part::Document).map(|(_, r)| *r)
    }

    /// Whether a [`Screen`] draws `page`, with its own panes round it.
    pub(super) fn has(&self, app: &App, page: Page) -> bool {
        self.screen_of(app, page).is_some()
    }
}

impl Studio {
    /// Draw `page` over `r`, from the toolbar to the window's end: its
    /// document, the panes round it and the foot.
    pub(super) fn page_frame(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, page: Page, r: Area, actions: &mut Vec<Action>) {
        self.follow_split(app);
        // A press on another page must never rebind a button.
        if page != Page::Link(crate::app::shell::LinkPage::Controls) {
            app.controls_cancel();
        }
        let n = self.shell.screen_of(app, page);
        // The frame is off the window while it draws, so a screen can use
        // the rest of it.
        let mut shell = std::mem::take(&mut self.shell);
        let mut asked = Vec::new();
        let mut cx = Cx { ui, app, gpu, actions, studio: self, page, room: r.size(), focused: false, asked: &mut asked };
        shell.draw(n, r, &mut cx);
        cx.actions.extend(crate::ui::interact::take_row_copy());
        self.shell = shell;
    }
}
