//! UI screens (docs/apps/studio/design/ui-screens.md): every menu there is,
//! ours and the game's, as pictures. The list at the left goes through
//! their folders ([`list`]), the document shows what is in one ([`grid`]),
//! and the pane at the right shows the one picked as it moves ([`about`]).
//! Opening one goes to the HUD and menu screen, which changes it.

mod about;
mod grid;
mod list;
mod play;

use map::FourCC;
use tags::repo::TagKey;

#[cfg(feature = "native")]
use crate::app::assets::NewTagScope;
use crate::app::graph::Address;
#[cfg(not(feature = "native"))]
use crate::app::shell::Dest;
use crate::app::shell::{Doc, Page};
use crate::app::ui_screens::browse::{Browse, Root};
use crate::app::ui_screens::gallery::Section;
use crate::app::ui_screens::menu::MAIN_MENU_TAG;
use crate::app::{Action, App, Pick};
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, feedback, field, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const FIND_W: f32 = 200.0;
const NO_DISC: &str = "The game's own screens are read from its disc";

pub(super) struct UiScreens {
    find: String,
    /// The folder in the document. A pick keeps the one it is in.
    at: Browse,
    /// The screen last picked: another one brings its folder with it.
    seen: Option<Pick>,
    /// Bring the picked one's picture into view when it is next drawn.
    reveal: bool,
    grid: grid::Grid,
    list: list::List,
    about: about::About,
}

impl Default for UiScreens {
    fn default() -> Self {
        Self {
            find: String::new(),
            at: Browse::root(Root::Ours),
            seen: None,
            reveal: false,
            grid: grid::Grid::default(),
            list: list::List::default(),
            about: about::About::default(),
        }
    }
}

fn root_words(root: Root) -> &'static str {
    match root {
        Root::Ours => "Ours",
        Root::Retail => "The game's",
    }
}

/// What a screen is called among those of its folder.
fn name(pick: &Pick) -> &str {
    match pick {
        Pick::Native { screen, .. } => screen,
        Pick::Retail { tag, .. } => super::parts::leaf(tag),
    }
}

/// Whether both are the same screen, in whatever state.
fn same(a: &Pick, b: &Pick) -> bool {
    match (a, b) {
        (Pick::Native { screen: a, .. }, Pick::Native { screen: b, .. }) => a == b,
        (Pick::Retail { tag: a, .. }, Pick::Retail { tag: b, .. }) => a == b,
        _ => false,
    }
}

/// Why `pick` does not open, if it does not. The browser has one map open, and
/// changes the game's screens in that one.
#[cfg(not(feature = "native"))]
fn open_off(app: &mut App, pick: &Pick) -> Option<&'static str> {
    let Pick::Retail { tag, .. } = pick else {
        return None;
    };
    let map = app.ui_screens.map_of(tag);
    let here = app.loaded_map().is_some_and(|open| open.eq_ignore_ascii_case(&map));
    (!here).then_some("Its map is not the one that is open. Open it on Home, to change this")
}

#[cfg(feature = "native")]
fn open_off(_app: &mut App, _pick: &Pick) -> Option<&'static str> {
    None
}

/// Starts a screen of the user's own for the main menu.
#[cfg(feature = "native")]
fn new_tag(cx: &mut Cx<'_, '_>, _pick: Option<&Pick>) {
    if Tool::new("ui-new", Icon::New, "New screen tag\u{2026}", "Adds a screen to the main menu, in a package").show(cx.ui) {
        crate::ui::new_tag::open(cx.app, NewTagScope::Screens);
    }
}

/// Copies the screen that is picked to a tag of the visitor's own. It is
/// built into the map that is open.
#[cfg(not(feature = "native"))]
fn new_tag(cx: &mut Cx<'_, '_>, pick: Option<&Pick>) {
    let (tag, off) = match pick {
        Some(pick @ Pick::Retail { tag, .. }) => (Some(tag), open_off(cx.app, pick).map(|_| "Its map is not the one that is open. Open it on Home, to copy this")),
        _ => (None, Some("Pick one of the game's screens first: a new one starts as a copy of it")),
    };
    if Tool::new("ui-new", Icon::New, "New screen tag\u{2026}", "Copies the screen that is picked to a name of your own, in the package saves go to").off(off).show(cx.ui)
        && let Some(tag) = tag
    {
        crate::ui::bring::open(cx.app, &format!("wgit:{tag}"), true);
    }
}

/// Whether one of them is open on the screen that changes it.
fn one_open(app: &App) -> bool {
    app.flat_front().is_some()
}

/// Go to `pick` on the screen that changes it.
fn open(cx: &mut Cx<'_, '_>, pick: &Pick) {
    if cx.app.ui_screens.pick.as_ref() != Some(pick) {
        cx.actions.push(Action::UiPick(pick.clone()));
    }
    if let Some(why) = open_off(cx.app, pick) {
        return cx.app.info(why);
    }
    let address = match pick {
        Pick::Native { screen, .. } => Address::Other { kind: "screen".into(), rest: format!("ui/{screen}") },
        Pick::Retail { tag, .. } => Address::tag(&TagKey::new(FourCC(*b"wgit"), tag)),
    };
    #[cfg(feature = "native")]
    crate::ui::frame::open(cx.app, address);
    #[cfg(not(feature = "native"))]
    cx.actions.push(Action::Go(Dest::Key(address.to_string())));
}

/// Whether `words` has every word of `typed`.
fn fits(words: &str, typed: &str) -> bool {
    let words = words.to_lowercase();
    typed.split_whitespace().all(|w| words.contains(&w.to_lowercase()))
}

fn count(n: usize) -> String {
    if n == 1 { "1 screen".to_owned() } else { format!("{n} screens") }
}

/// Why the game's own screens are not there.
fn no_disc(app: &App) -> String {
    let screens = &app.ui_screens;
    match screens.disc_error() {
        Some(why) => why.to_owned(),
        None if screens.reading() => "Reading them from the disc".to_owned(),
        None => NO_DISC.to_owned(),
    }
}

impl UiScreens {
    /// The folder asked for last, by the list, a call or a pick elsewhere.
    fn follow(&mut self, app: &mut App) {
        if let Some(at) = &app.ui_screens.gallery.at {
            self.at = at.clone();
        }
        if app.ui_screens.pick == self.seen {
            return;
        }
        let pick = app.ui_screens.pick.clone();
        if let Some(pick) = &pick {
            let known = self.seen.as_ref().is_some_and(|seen| same(seen, pick));
            if !known {
                self.about.another();
            }
            self.reveal |= !known;
            if app.ui_screens.gallery.at.is_none()
                && let Some(home) = app.ui_screens.home_of(pick)
            {
                if !self.at.holds(&home) {
                    self.at = home.clone();
                }
                self.list.unfold(&home);
            }
        }
        self.seen = pick;
    }

    /// What the document shows, by folder.
    fn sections(&self, app: &mut App) -> Vec<Section> {
        let states = app.ui_screens.gallery.states;
        let mut all = app.ui_screens.sections(&self.at, states);
        for section in &mut all {
            section.tiles.retain(|t| fits(&t.name, &self.find));
        }
        all.retain(|s| !s.tiles.is_empty());
        all
    }

    /// Why there is no picture, and the way on.
    fn nothing(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        if self.at.root == Root::Retail && (!cx.app.ui_screens.has_disc() || cx.app.ui_screens.reading()) {
            let screens = &cx.app.ui_screens;
            let words = match screens.disc_error() {
                Some(_) => "The disc did not open",
                None if screens.reading() => "The game's screens are on their way",
                None if cfg!(feature = "native") => "Open your disc to see the game's screens",
                None => "Open a map of your disc to see the game's screens",
            };
            let why = no_disc(cx.app);
            let act = ("Show ours", "Shows the screens that come with ick");
            if feedback::empty(ui, "ui-no-disc", Icon::Disc, words, &why, Some(act), room) {
                cx.actions.push(Action::UiBrowse(Some(Browse::root(Root::Ours))));
            }
            return;
        }
        if self.find.trim().is_empty() {
            let act = ("Show all of ours", "Goes to the folder that holds them all");
            if feedback::empty(ui, "ui-none", Icon::Picture, "There are no screens here", "", Some(act), room) {
                cx.actions.push(Action::UiBrowse(Some(Browse::root(Root::Ours))));
            }
            return;
        }
        let elsewhere = [Root::Ours, Root::Retail].into_iter().map(Browse::root).filter(|at| *at != self.at).find(|at| {
            let all = cx.app.ui_screens.sections(at, false);
            all.iter().flat_map(|s| &s.tiles).any(|t| fits(&t.name, &self.find))
        });
        let words = format!("Nothing here matches \u{201c}{}\u{201d}", self.find.trim());
        let (hint, act) = match &elsewhere {
            Some(at) if at.root == Root::Ours => ("Some of our screens do", ("Show them", "Looks through every screen of ours")),
            Some(_) => ("Some of the game's screens do", ("Show them", "Looks through every screen on the disc")),
            None => ("The search looks at their names and folders", ("Clear the search", "Shows every screen here again")),
        };
        if feedback::empty(ui, "ui-no-match", Icon::Search, &words, hint, Some(act), room) {
            match elsewhere {
                Some(at) => cx.actions.push(Action::UiBrowse(Some(at))),
                None => self.find.clear(),
            }
        }
    }

    fn verbs(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let pick = cx.app.ui_screens.pick.clone();
        new_tag(cx, pick.as_ref());
        bar::gap(ui);
        let off = match &pick {
            Some(pick) => open_off(cx.app, pick),
            None => Some("Pick a screen first"),
        };
        if Tool::new("ui-open", Icon::Open, "Open", "Shows its pieces, to move and change them").key(Bound::Own("Return")).off(off).show(ui)
            && let Some(pick) = &pick
        {
            open(cx, pick);
        }
        bar::next(ui);
        let why = no_disc(cx.app);
        let off = (!cx.app.ui_screens.has_disc()).then_some(why.as_str());
        if Tool::new("ui-main-menu", Icon::Flag, "Main menu", "Picks the first screen the game shows").off(off).show(ui) {
            cx.actions.push(Action::UiPick(Pick::retail(MAIN_MENU_TAG)));
        }
        bar::gap(ui);
        let states = cx.app.ui_screens.gallery.states;
        let off = (self.at.root == Root::Retail).then_some("Only screens of ours have states to show");
        if Tool::new("ui-states", Icon::Tiles, "Every state", "Shows each screen once for every state it can be in").switch(states).off(off).show(ui) {
            cx.app.ui_screens.gallery.states = !states;
        }
    }
}

impl Screen for UiScreens {
    fn id(&self) -> &'static str {
        "ui-screens"
    }

    /// While one of them is open in the same tab, the HUD and menu screen
    /// has the page.
    fn shows(&self, app: &App, page: Page) -> bool {
        page == Page::Doc(Doc::Ui) && !one_open(app)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        self.follow(cx.app);
        let sections = self.sections(cx.app);
        if sections.is_empty() {
            return self.nothing(cx);
        }
        self.grid.draw(cx, &sections, &mut self.reveal);
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("list", "Screens", Icon::Layers, Place::Left), Pane::new("about", "Properties", Icon::Info, Place::Right)]
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("list"),
            Place::Right => Some("about"),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.follow(cx.app);
        match id {
            "list" => self.list.draw(cx, &self.at, &self.find),
            "about" => self.about.draw(cx),
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let right = tabs::switch_width(ui, &grid::SIZES) + bar::GAP + FIND_W;
        bar::ends(ui, cx.room[0], right, |end| match end {
            bar::End::Left => self.verbs(cx),
            bar::End::Right => {
                let zoom = &mut cx.app.ui_screens.gallery.zoom;
                if let Some(n) = tabs::switch(ui, "ui-size", &grid::SIZES, grid::size_of(*zoom)) {
                    *zoom = grid::ZOOMS[n];
                }
                bar::gap(ui);
                bar::centred(ui, size::SEARCH, || {
                    let tip = Tip::new("Find a screen", "Shows only those with these words in their name or folder");
                    field::search(ui, "ui-find", tip, "Find a screen", &mut self.find, FIND_W);
                });
            }
        });
    }

    fn status(&self, app: &App) -> Status {
        let edited = app.ui_screens.edit.dirty_screens().len();
        let mut cells = Vec::new();
        if edited > 0 {
            cells.push(Cell { id: "changed", words: format!("{} changed", count(edited)), does: "Picks the first one that is not saved", acts: true });
        }
        if let Some(why) = app.ui_save_off() {
            cells.push(Cell { id: "unsaved", words: "Can't be saved".to_owned(), does: why, acts: false });
        }
        let hint = match &app.ui_screens.pick {
            // One of the game's opens in the browser as its tag, with its map.
            Some(pick @ Pick::Native { .. }) if !cfg!(feature = "native") => format!("{} is at the right, as it moves", name(pick)),
            Some(pick) => format!("Press Return or double click to open {}", name(pick)),
            None => "Pick a screen to see it move".to_owned(),
        };
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let first = cx.app.ui_screens.edit.dirty_screens().into_iter().next();
        if let Some(screen) = first.filter(|_| id == "changed") {
            self.find.clear();
            let states = cx.app.ui_screens.all().into_iter().find(|(name, _)| *name == screen).map(|(_, states)| states);
            let state = states.and_then(|s| s.into_iter().next()).unwrap_or_default();
            cx.actions.push(Action::UiPick(Pick::Native { screen, state }));
            cx.show_pane("about");
        }
    }
}

#[cfg(test)]
mod tests;
