//! Menus and HUD (docs/apps/studio/design/hud-ui.md): one page for every
//! screen a player sees, in three views. The flow says which screen goes
//! where ([`super::ui_flow`]), the screens stand as pictures with the one
//! picked large ([`shelf`]), and the design has the pieces of the one that is
//! open ([`super::hud`]). The list at the left is the same for all three
//! ([`tree`]), and so is the bar that says how large a window everything is
//! drawn in and in which words ([`preview`]). What a screen can be made of is
//! a pane beside the list ([`kit`]). The strings are the table at the foot ([`words`], and [`super::strings`] for every one there is).

mod about;
pub(in crate::ui::screens) use about::state_labels;
pub(in crate::ui::screens) mod kit;
pub(in crate::ui::screens) mod pictures;
mod hud_parts;
mod parts;
mod preview;
mod shelf;
mod timeline;
mod tree;
mod walk;
mod words;

use super::hud::{self, Hud};
use super::model;
use super::strings::Strings;
use super::ui_flow::FlowView;
#[cfg(feature = "native")]
use crate::app::assets::NewTagScope;
use crate::app::menus::kit::{Ask, Tab};
use crate::app::menus::places::{Place as Met, Row};
use crate::app::menus::{MenusAction, View, front_for, mode_for};
use crate::app::pieces::Front;
use crate::app::shell::LinkPage;
use crate::app::shell::{Doc, Page};
use crate::app::ui_screens::edit::ours::{PARTS, SENT, SHARED};
use crate::app::ui_screens::menu::MAIN_MENU_TAG;
use crate::app::ui_screens::scene::Step;
use crate::app::{Action, App, Pick};
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};
use hud_edit::Mode;

const TREE: &str = "screens";
const PROPERTIES: &str = "properties";
const STRINGS: &str = "strings";
const KIT: &str = "kit";
const MOVING: &str = "timeline";
/// The panes of the table of every string.
const STRING: [&str; 2] = ["string", "unsaved"];
const STRINGS_H: f32 = size::STRINGS_FOOT;
const NO_DISC: &str = "The game's own screens are read from its disc";

const VIEWS: [(&str, &str); 3] = [
    ("Flow", "Which screen a press goes to, as a map of them all"),
    ("Screens", "The one picked, large and as it moves, beside the others of its place"),
    ("Design", "The pieces of the one picked, to move and change them"),
];

/// The menus by the place a player meets them in.
type Rows = Vec<(Met, Vec<Row>)>;

/// What the rows were read of: the tags, the screens that are changed, and
/// how many there are of the game's and of ours made here.
type Of = (u64, Vec<String>, usize, usize);

#[derive(Default)]
pub(super) struct Menus {
    /// The frame it was last made ready in.
    frame: Option<usize>,
    page: Option<Page>,
    hud: Hud,
    flow: FlowView,
    tree: tree::Tree,
    shelf: shelf::Shelf,
    about: about::About,
    words: words::Words,
    kit: kit::Kit,
    moving: timeline::Moving,
    pictures: pictures::Pictures,
    rows: Rows,
    of: Option<Of>,
    /// The table at the foot has every string, not those of the one picked.
    every: bool,
    /// Only the open Strings pane takes over the preview and status.
    table_frame: Option<usize>,
    /// Design was up in the last frame.
    designs: bool,
    design_hud: bool,
    strings: Strings,
}

/// What a screen is called among those of its place.
fn name(pick: &Pick) -> String {
    crate::app::menus::places::name_of(&front_for(pick))
}

/// What `front` is called among all there are: its tag, or its file's name.
fn full_name(front: &Front) -> String {
    match front {
        Front::Menu(name) | Front::Ours(name) | Front::Hud(name) | Front::Package(name) => name.clone(),
        Front::Parts => String::new(),
    }
}

/// Whether `words` has every word of `typed`.
fn fits(words: &str, typed: &str) -> bool {
    let words = words.to_lowercase();
    typed.split_whitespace().all(|w| words.contains(&w.to_lowercase()))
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
fn new_tag(cx: &mut Cx<'_, '_>, _front: Option<&Front>) {
    if Tool::new("ui-new", Icon::New, "New screen tag\u{2026}", "Adds a screen to the main menu, in a package").show(cx.ui) {
        crate::ui::new_tag::open(cx.app, NewTagScope::Screens);
    }
}

/// Copies the screen that is picked to a tag of the visitor's own. It is
/// built into the map that is open.
#[cfg(not(feature = "native"))]
fn new_tag(cx: &mut Cx<'_, '_>, front: Option<&Front>) {
    let pick = cx.app.ui_screens.pick.clone().filter(|_| front.is_some_and(Front::is_menu));
    let (tag, off) = match &pick {
        Some(pick @ Pick::Retail { tag, .. }) => (Some(tag), open_off(cx.app, pick).map(|_| "Its map is not the one that is open. Open it on Home, to copy this")),
        _ => (None, Some("Pick one of the game's screens first: a new one starts as a copy of it")),
    };
    if Tool::new("ui-new", Icon::New, "New screen tag\u{2026}", "Copies the screen that is picked to a name of your own, in the package saves go to").off(off).show(cx.ui)
        && let Some(tag) = tag
    {
        crate::ui::bring::open(cx.app, &format!("wgit:{tag}"), true);
    }
}

/// Opens `pick`, in the state it names, to change its pieces.
fn open(cx: &mut Cx<'_, '_>, pick: &Pick) {
    if cx.app.ui_screens.pick.as_ref() != Some(pick) {
        cx.actions.push(Action::UiPick(pick.clone()));
    }
    cx.actions.push(Action::Menus(MenusAction::Design(front_for(pick))));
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

/// The strings are the page, and not the labels of the map.
fn strings_page(app: &App, page: Page) -> bool {
    page == Page::Link(LinkPage::Strings) && !app.menus_labels()
}

/// The switch of the three views.
fn views(cx: &mut Cx<'_, '_>) {
    let on = cx.app.menus_view();
    let at = View::ALL.iter().position(|v| *v == on).unwrap_or(1);
    if let Some(n) = tabs::switch(cx.ui, "menus-view", &VIEWS, at) {
        cx.actions.push(Action::Menus(MenusAction::View(View::ALL[n])));
    }
    bar::gap(cx.ui);
}

fn verbs(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let front = cx.app.menus_picked();
    if hud::alone(cx.app, cx.page) || front.as_ref().is_some_and(Front::is_hud) {
        hud::huds::new_tag(cx);
    } else {
        new_tag(cx, front.as_ref());
    }
    bar::next(ui);
    let off = match (&front, cx.app.ui_screens.pick.clone()) {
        (None, _) => Some("Pick a screen or a HUD first"),
        (Some(front), Some(pick)) if front.is_menu() => open_off(cx.app, &pick),
        _ => None,
    };
    if Tool::new("ui-open", Icon::Open, "Open", "Shows its pieces, to move and change them").key(Bound::Own("Return")).off(off).show(ui)
        && let Some(front) = front
    {
        cx.actions.push(Action::Menus(MenusAction::Design(front)));
    }
    bar::gap(ui);
    let why = no_disc(cx.app);
    let off = (!cx.app.ui_screens.has_disc()).then_some(why.as_str());
    let main = Button::new("ui-main-menu", "Main menu", "Picks the first screen the game shows").off(off).beside_field();
    if bar::centred(ui, size::field(), || main.show(ui)) {
        cx.actions.push(Action::Menus(MenusAction::Pick(Front::Menu(MAIN_MENU_TAG.to_owned()))));
    }
}

impl Menus {
    /// The page brought up to what is open, once a frame by whichever part
    /// draws first.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        let frame = cx.ui.frame_count();
        if self.frame.replace(frame) == Some(frame) {
            return;
        }
        cx.app.menus.typed.dock_focus = false;
        cx.app.menus_follow_words();
        // A state that was set some other way says who it is drawn for.
        let mode = cx.app.hud.state.mode;
        if mode_for(cx.app.menus.players) != mode {
            cx.app.menus.players = match mode {
                Mode::Full => 1,
                Mode::Half => 2,
                Mode::Quarter => 4,
            };
        }
        if self.page.replace(cx.page) != Some(cx.page) && strings_page(cx.app, cx.page) {
            cx.app.menus.strings = Some(true);
        }
        if let Some(every) = cx.app.menus.strings.take() {
            self.every = every;
            cx.show_pane(STRINGS);
            if every {
                self.table_frame = Some(frame);
                cx.show_pane(STRING[0]);
            }
        }
        if let Some(ask) = cx.app.menus.kit.take() {
            self.kit.go(ask.tab, ask.name.as_deref());
            if cx.app.menus_view() == View::Design && self.front(cx).as_ref().is_some_and(Front::is_menu) {
                cx.show_pane("views");
            }
            cx.show_pane(KIT);
        }
        if let Some(pane) = cx.app.menus.pane.take() {
            cx.show_pane(pane);
        }
        self.moving.follow(cx);
        self.hud.follow_level(cx);
        let designs = cx.app.menus_view() == View::Design;
        if self.designs && !designs {
            self.pictures.forget_packages();
            cx.app.menus_seen_forget();
        }
        self.designs = designs;
        self.design_hud = designs && cx.app.flat_front().is_some_and(|front| front.is_hud());
        let screens = &mut cx.app.ui_screens;
        let (edited, retail, made) = (screens.edit.dirty_screens(), screens.retail().len(), screens.made.len());
        let of = (cx.app.shown_tags().rev(), edited, retail, made);
        if self.of.as_ref() != Some(&of) {
            self.rows = cx.app.menus_screens();
            self.of = Some(of);
        }
    }

    /// What everything round the document is about.
    fn front(&self, cx: &Cx<'_, '_>) -> Option<Front> {
        match cx.app.menus_view() {
            View::Screens => self.shelf.front(cx),
            _ => cx.app.menus_picked(),
        }
    }

    fn properties(&mut self, cx: &mut Cx<'_, '_>) {
        let view = cx.app.menus_view();
        if view == View::Flow && self.flow.picked() {
            return self.flow.properties(cx, &mut self.pictures);
        }
        if view != View::Design {
            let front = self.front(cx);
            return self.about.draw(cx, front.as_ref(), self.shelf.step.unwrap_or(Step::Done));
        }
        let front = self.front(cx);
        if self.kit.properties(cx, front.as_ref()) {
            return;
        }
        let words = &mut self.words;
        let icons = self.strings.icons(cx.app);
        self.hud.pane_with(PROPERTIES, cx, &mut |cx, front, piece| words.draw(cx, icons, front, piece));
    }

    /// What the screen that is open can be made of.
    fn kit(&mut self, cx: &mut Cx<'_, '_>) {
        let front = self.front(cx);
        let icons = self.strings.icons(cx.app);
        self.kit.draw(cx, icons, front.as_ref());
    }

    /// The table at the foot: the strings of the one picked, or every one.
    fn table(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        self.table_frame = Some(ui.frame_count());
        let mut to = None;
        let every = self.every;
        if every {
            let lead = tabs::switch_width(ui, &words::TABLES) + bar::GAP;
            self.strings.foot(cx, lead, |ui| to = to.or(words::which(ui, every)));
        } else {
            let mut drawer = Dock::new(ui, Area::here(ui, room));
            drawer.top(size::PANE_TOOLS, |bar| bar::pane_tools(ui, bar.width(), 0.0, |end| {
                if end == bar::End::Left {
                    to = words::which(ui, every);
                }
            }));
            drawer.fill(|table| {
                cx.room = table.size();
                self.of_one(cx);
            });
            cx.room = room;
        }
        if let Some(to) = to {
            self.every = to;
            cx.show_pane(if to { STRING[0] } else { PROPERTIES });
        }
    }

    fn shows_table(&self) -> bool {
        self.every && self.table_frame.is_some_and(|last| self.frame.is_some_and(|now| last + 1 >= now))
    }

    fn of_one(&mut self, cx: &mut Cx<'_, '_>) {
        let front = self.front(cx);
        let icons = self.strings.icons(cx.app);
        self.words.table(cx, icons, front.as_ref());
    }
}

impl Screen for Menus {
    fn id(&self) -> &'static str {
        "menus"
    }

    fn kept_as(&self, app: &App) -> &'static str {
        if app.menus_view() == View::Design { "menus-design" } else { "menus" }
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        page == Page::Doc(Doc::Ui) || self.hud.shows(app, page) || strings_page(app, page)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        // The keys of a tag's form are for its own fields, not for these.
        interact::panel(cx.ui, interact::Panel::Page);
        self.ready(cx);
        self.pictures.begin(cx);
        let (ui, room) = (cx.ui, cx.room);
        let front = self.front(cx);
        cx.app.menus.elsewhere.retain_for(front.as_ref());
        if cx.app.menus_view() != View::Design
            && let Some(screen) = front.as_ref().filter(|screen| screen.is_menu())
            && cx.app.menus_look(screen)
        {
            crate::perf::keep_drawing("menus");
        }
        let mut page = Dock::new(ui, Area::here(ui, room));
        page.top(size::PANE_TOOLS, |bar| {
            cx.room = bar.size();
            preview::draw(cx, front.as_ref());
        });
        if let Some((level, words)) = preview::missing(cx, front.as_ref()) {
            page.top(size::MESSAGE_ROW, |notice| crate::ui::kit::feedback::message(ui, level, &words, notice.width()));
        }
        page.fill(|area| {
            cx.room = area.size();
            let free = cx.focused && model::free(ui);
            if cx.app.menus.walk.on {
                walk::presses(cx, free);
            } else if free {
                preview::keys(ui, cx, true);
                timeline::keys(ui, cx, front.as_ref());
            }
            match cx.app.menus_view() {
                View::Flow => self.flow.draw(cx, &mut self.pictures),
                View::Screens if self.shows_table() && front.is_some() => {
                    if let Some(front) = front.as_ref() {
                        self.shelf.moment(cx, front);
                        self.strings.sample(cx, front, area);
                    }
                }
                View::Screens => self.shelf.draw(cx, &self.rows, &mut self.pictures),
                // What moves is a picture: its pieces are where they are at rest.
                View::Design => match front.filter(|_| cx.app.menus.play.shows) {
                    Some(front) => self.shelf.moment(cx, &front),
                    None => self.hud.document(cx),
                },
            }
        });
        cx.room = room;
        self.pictures.end(cx);
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let designs = app.menus_view() == View::Design;
        let layout = designs.then(|| app.frame.panes.layout("menus-design"));
        let kit = layout.as_ref().and_then(|layout| layout.front.get(&Place::Left)).is_some_and(|id| id == KIT);
        let foot = layout.as_ref().and_then(|layout| layout.front.get(&Place::Foot)).map(String::as_str);
        let mut panes = vec![Pane::new(TREE, "Screens", Icon::Layers, Place::Left)];
        if designs {
            panes.extend(self.hud.panes(app).into_iter().map(|mut pane| {
                if kit && pane.id == "state" {
                    pane.place = Place::Right;
                    pane.size = size::RIGHT.0;
                }
                pane
            }));
        } else {
            panes.push(Pane::new(PROPERTIES, "Properties", Icon::Settings, Place::Right));
        }
        panes.push(Pane::new(KIT, "Kit", Icon::Package, Place::Left));
        if designs && app.menus_picked().as_ref().is_some_and(Front::is_menu) {
            panes.push(Pane::new("views", "Views", Icon::Layers, Place::Foot).size(size::VIEWS_PANE));
        }
        if app.menus_view() != View::Flow {
            panes.push(Pane::new(MOVING, "Animation", Icon::Clip, Place::Foot).size(size::ANIMATION_PANE));
            panes.push(Pane::new(STRINGS, "Strings", Icon::Text, Place::Foot).size(STRINGS_H));
        }
        // The first pane in the dock supplies its default height.
        let dock_height = foot.and_then(|id| panes.iter().find(|pane| pane.id == id && pane.place == Place::Foot)).map(|pane| pane.size);
        if let Some(height) = dock_height {
            for pane in &mut panes {
                if pane.place == Place::Foot {
                    *pane = pane.size(height);
                }
            }
        }
        if (self.shows_table() || app.menus.strings == Some(true)) && app.menus_view() != View::Flow {
            for pane in &mut panes {
                if pane.place == Place::Foot {
                    *pane = pane.size(size::STRINGS_FOOT);
                }
            }
            panes.extend(self.strings.panes(app).into_iter().filter(|pane| STRING.contains(&pane.id)));
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left if self.designs => Some("pieces"),
            Place::Left => Some(TREE),
            Place::Right => Some(PROPERTIES),
            Place::Below => self.designs.then_some("state"),
            Place::Foot if self.design_hud => Some("placement"),
            Place::Foot if self.designs => Some("checks"),
            Place::Foot => Some(MOVING),
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        match id {
            TREE | PROPERTIES | MOVING | KIT => None,
            STRINGS => Some(app.menus_unsaved_words()).filter(|n| *n > 0).map(|n| n.to_string()),
            id if STRING.contains(&id) => self.strings.note(app, id),
            id => self.hud.note(app, id),
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        // The tables at the foot have keys of their own.
        let looks = !matches!(id, STRINGS | MOVING | "string" | "unsaved");
        if looks && cx.focused && !cx.app.menus.walk.on && model::free(cx.ui) {
            preview::keys(cx.ui, cx, false);
        }
        match id {
            TREE => {
                let alone = hud::alone(cx.app, cx.page);
                self.tree.draw(cx, &self.rows, alone);
            }
            PROPERTIES => self.properties(cx),
            KIT => self.kit(cx),
            "views" => {
                let front = self.front(cx);
                self.kit.strip(cx, front.as_ref());
            }
            STRINGS => self.table(cx),
            MOVING => {
                let front = self.front(cx);
                self.moving.draw(cx, front.as_ref());
            }
            id if STRING.contains(&id) => self.strings.pane(id, cx),
            id => self.hud.pane(id, cx),
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        match cx.app.menus_view() {
            View::Design => self.hud.tools_after(cx, views),
            View::Screens => {
                let front = self.front(cx);
                shelf::tools(cx, front.as_ref());
            }
            View::Flow => self.flow.tools(cx, views),
        }
    }

    fn status(&self, app: &App) -> Status {
        if self.shows_table() && app.menus_view() == View::Screens {
            return self.strings.status(app);
        }
        let designs = app.menus_view() == View::Design;
        let mut status = if designs { self.hud.status(app) } else { Status::default() };
        if designs {
            self.kit.icon_status(app, &mut status);
        }
        let Status { hint, mut cells } = status;
        let changed = app.ui_screens.edit.dirty_screens().len();
        if changed > 0 {
            let words = if changed == 1 { "1 file changed".to_owned() } else { format!("{changed} files changed") };
            cells.push(Cell { id: "changed", words, does: "Picks the first one that is not saved", acts: true });
        }
        if app.menus_unsaved_words() > 0 {
            let words = format!("{} strings not saved", app.menus_unsaved_words());
            cells.push(Cell { id: "words", words, does: "Lists them. Save writes them with the screen that is open", acts: true });
        }
        if let Some(why) = app.ui_save_off() {
            cells.push(Cell { id: "unsaved", words: "Can't be saved".to_owned(), does: why, acts: false });
        }
        if designs {
            return Status { hint, cells };
        }
        let hint = match app.menus_picked() {
            _ if app.menus_view() == View::Flow => {
                if let Some(words) = self.flow.selection() {
                    cells.push(Cell { id: "menus-flow-picked", words, does: "The selected link or way", acts: false });
                }
                cells.push(Cell { id: "menus-zoom", words: format!("{:.0}%", self.flow.zoom() * 100.0), does: "How large the map is shown", acts: false });
                "Arrows follow links. Shift-click another screen to see the ways there.".to_owned()
            }
            Some(ref front) if app.menus_needs_level(front) => "Return opens the list of levels.".to_owned(),
            Some(front) => {
                if let Some(words) = timeline::ticks(app, &front) {
                    cells.push(Cell { id: "menus-ticks", words, does: "The playhead and the length of this animation in game ticks", acts: false });
                }
                cells.push(Cell { id: "menus-zoom", words: format!("{:.0}%", self.shelf.view.zoom() * 100.0), does: "How large the picture is shown", acts: false });
                if app.menus.play.shows {
                    "Space pauses the animation. Return opens this screen in Design.".to_owned()
                } else {
                    format!("Return or a double press opens {}. Page Up and Page Down go to the next", crate::app::menus::places::name_of(&front))
                }
            }
            None => "Press a picture to see it large".to_owned(),
        };
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "changed" => {
                // Where the buttons of the game's screens go is of no screen
                // of ours: the map shows it.
                let changed = cx.app.ui_screens.edit.dirty_screens();
                if let Some(screen) = changed.iter().find(|s| ![SHARED, SENT, PARTS].contains(&s.as_str())) {
                    cx.actions.push(Action::Menus(MenusAction::Pick(Front::Ours(screen.clone()))));
                    cx.show_pane(PROPERTIES);
                } else if changed.iter().any(|s| s == PARTS) {
                    cx.app.menus.kit = Some(Ask { tab: Tab::Parts, name: None });
                } else if !changed.is_empty() {
                    cx.actions.push(Action::Menus(MenusAction::View(View::Flow)));
                }
            }
            "unsaved" if self.shows_table() => self.strings.pressed(id, cx),
            "words" => {
                self.every = true;
                cx.show_pane(STRINGS);
                cx.show_pane(STRING[1]);
            }
            _ => self.hud.pressed(id, cx),
        }
    }
}

#[cfg(test)]
pub(in crate::ui::screens) mod tests;
