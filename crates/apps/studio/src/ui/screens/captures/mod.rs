//! Captures (docs/apps/studio/design/captures.md): the games that were
//! recorded, the pictures that were taken and the parts of films that were
//! saved. The library ([`gallery`]) shows them all, [`film`] plays one on
//! its timeline and [`shot`] shows a screenshot; at the right are the facts
//! of what is picked ([`side`]).
//!
//! What is listed, picked and played is `app::films`', which the agent
//! API's `films.*`, `screenshots.*` and `theater.*` read and set too.

mod command;
mod film;
mod gallery;
pub(in crate::ui::screens) mod parts;
mod shot;
mod side;

use std::path::{Path, PathBuf};

use dear_imgui_rs::{Key as K, Ui};

use self::command::{Ask, Going};
use self::parts::Thing;
use super::model::free;
use crate::app::App;
use crate::app::films::{self, Key};
use crate::app::graph::Address;
use crate::app::shell::{LinkPage, Page};
use crate::app::shortcuts::Context;
use crate::ui::interact;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::size;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const SHOW: &str = "show";
const LIST: &str = "list";
const TIMELINE: &str = "timeline";
const PROPERTIES: &str = "properties";
const FIND: &str = "Find a capture";
/// How tall the timeline starts.
const LINE_H: f32 = 150.0;

/// Which of its pages is in front, by the address.
#[derive(Clone, Debug, Default, PartialEq)]
enum At {
    #[default]
    Library,
    Film(PathBuf),
    Shot(PathBuf),
}

impl At {
    fn of(app: &App) -> Self {
        match app.frame.chain.current().map(|link| &link.address) {
            Some(Address::Other { kind, rest }) if kind == films::FILM => Self::Film(rest.into()),
            Some(Address::Other { kind, rest }) if kind == films::SHOT => Self::Shot(rest.into()),
            _ => Self::Library,
        }
    }

    fn path(&self) -> Option<&Path> {
        match self {
            Self::Library => None,
            Self::Film(path) | Self::Shot(path) => Some(path),
        }
    }
}

/// Whose keys the keyboard's are while the page is in front.
pub(in crate::ui) fn context(app: &App) -> Option<Context> {
    (app.front_page() == Page::Link(LinkPage::Films)).then(|| match At::of(app) {
        At::Film(_) => Context::Film,
        At::Library | At::Shot(_) => Context::Captures,
    })
}

/// A key as it goes down, once.
fn pressed(ui: &Ui, key: K) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

#[derive(Default)]
pub(in crate::ui) struct Captures {
    /// The frame the rest was read in.
    frame: Option<usize>,
    at: At,
    /// The film or the screenshot that is open. One from outside every
    /// folder is read from its file once.
    open: Option<Thing>,
    gallery: gallery::Gallery,
    film: film::Film,
    shot: shot::Shot,
    side: side::Side,
    /// What is to be deleted, once it is said yes to.
    going: Option<Going>,
    /// The film that was asked about.
    asked: Option<PathBuf>,
}

impl Captures {
    /// What is in front, read once a frame by whichever part draws first.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        let now = cx.ui.frame_count();
        if self.frame == Some(now) {
            return;
        }
        self.frame = Some(now);
        if !cx.app.films.scanned && !cx.app.films.scanning() {
            let root = cx.app.data_root();
            cx.app.films.rescan(&root);
        }
        let at = At::of(cx.app);
        if at != self.at {
            self.gallery.go = true;
            self.at = at;
            self.open = None;
        }
        self.open = self.read(cx.app);
        self.gallery.read(cx.app);
        self.shot.follow(cx, if let At::Shot(path) = &self.at { Some(path.as_path()) } else { None });
        if let Some(Thing::Film(f)) = &self.open {
            self.film.follow(cx.app, f);
        }
    }

    /// The film or the screenshot the page is of.
    fn read(&mut self, app: &App) -> Option<Thing> {
        let path = self.at.path()?;
        if let Some(listed) = Thing::at(app, &Key::File(path.to_owned())) {
            return Some(listed);
        }
        if self.open.is_some() {
            return self.open.take();
        }
        let root = path.parent().and_then(Path::parent).unwrap_or(Path::new(""));
        match &self.at {
            At::Film(path) if path.is_file() => Some(Thing::Film(films::read_film(path, root))),
            At::Shot(path) => films::read_shot(path, root).map(Thing::Shot),
            _ => None,
        }
    }

    /// The keys of the page in front, in the part that has the keyboard.
    /// The timeline has keys of its own.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, line: bool) {
        let ui = cx.ui;
        if !cx.focused || !free(ui) || ui.is_any_item_active() || ui.io().key_alt() {
            return;
        }
        if self.at != At::Library && !ui.io().key_ctrl() && !ui.io().key_super() && pressed(ui, K::B) {
            cx.actions.push(crate::app::Action::OpenFilms);
            return;
        }
        let ask = match &self.open {
            Some(Thing::Film(f)) => self.film.press(cx, f, line),
            Some(Thing::Shot(s)) => self.shot.press(cx, s),
            _ if self.at == At::Library => self.gallery.press(cx),
            _ => None,
        };
        if let Some(ask) = ask {
            self.answer(cx, ask);
        }
    }

    fn missing(&self, cx: &mut Cx<'_, '_>) {
        let name = self.at.path().map(parts::leaf).unwrap_or_default();
        let act = Some(("All captures", "Goes back to every film, screenshot and clip"));
        if feedback::empty(cx.ui, "captures-gone", Icon::Warning, "It is not here any more", &name, act, cx.room) {
            cx.actions.push(crate::app::Action::OpenFilms);
        }
    }
}

impl Screen for Captures {
    fn id(&self) -> &'static str {
        "captures"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Films)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        self.ready(cx);
        // The game of a film opens at the size of the picture.
        cx.app.films.player.view_size = Some(film::pixels(cx.ui, cx.room));
        self.keys(cx, false);
        let ask = match (&self.at, &self.open) {
            (At::Library, _) => self.gallery.draw(cx),
            (_, Some(Thing::Film(f))) => {
                self.film.draw(cx, f);
                None
            }
            (_, Some(Thing::Shot(s))) => {
                self.shot.draw(cx, s);
                None
            }
            _ => {
                self.missing(cx);
                None
            }
        };
        if let Some(ask) = ask {
            self.answer(cx, ask);
        }
        self.questions(cx);
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let films = &app.films;
        let properties = Pane::new(PROPERTIES, "Properties", Icon::Settings, Place::Right).size(size::RIGHT.0);
        let list = Pane::new(LIST, "Captures", Icon::Film, Place::Left).size(size::LEFT.0 + size::TOOL);
        match At::of(app) {
            At::Library => {
                let mut panes = vec![Pane::new(SHOW, "Show", Icon::Filter, Place::Left).size(size::LEFT.0)];
                // With nothing listed there is nothing to pick.
                if films.selected().is_some() || !films.items().is_empty() {
                    panes.push(properties);
                }
                panes
            }
            At::Film(_) => vec![list, Pane::new(TIMELINE, "Timeline", Icon::Clock, Place::Foot).size(LINE_H), properties],
            At::Shot(_) => vec![list, properties],
        }
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some(if self.at == At::Library { SHOW } else { LIST }),
            Place::Right => Some(PROPERTIES),
            Place::Foot => Some(TIMELINE),
            _ => None,
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        (id == SHOW && app.films.only.any()).then(|| "narrowed".to_owned())
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        // The list owns Return, Delete and navigation while a row has focus.
        // Leave the transport alone when choosing a different recording.
        if !matches!(id, LIST | PROPERTIES) || pressed(cx.ui, K::B) {
            self.keys(cx, id == TIMELINE);
        }
        let ask = match (id, &self.open) {
            (SHOW, _) => self.gallery.narrow(cx),
            (LIST, open) => self.gallery.list(cx, open.as_ref()),
            (TIMELINE, Some(Thing::Film(f))) => self.film.timeline(cx, f),
            (PROPERTIES, open) => self.side.draw(cx, open.as_ref()),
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
        let ask = match (&self.at, &self.open) {
            (At::Library, _) => {
                self.gallery.tools(cx);
                None
            }
            (_, Some(Thing::Film(f))) => {
                self.film.tools(cx, f);
                None
            }
            (_, Some(Thing::Shot(s))) => self.shot.tools(cx, s),
            _ => None,
        };
        if let Some(ask) = ask {
            self.answer(cx, ask);
        }
    }

    fn status(&self, app: &App) -> Status {
        let (hint, cells) = match (&self.at, &self.open) {
            (At::Library, _) => {
                let (shown, picked) = self.gallery.count(app);
                let mut cells = vec![Cell { id: "shown", words: shown, does: "How many the page lists", acts: false }];
                if !picked.is_empty() {
                    cells.insert(0, Cell { id: "picked", words: picked, does: "What is picked. Shift and Command pick more", acts: false });
                }
                ("Return opens it. Shift and Command pick more".to_owned(), cells)
            }
            (_, Some(Thing::Film(f))) => (self.film.hint(app, f), self.film.cells(app, f)),
            (_, Some(Thing::Shot(s))) => (self.shot.hint(), self.shot.cells(s)),
            _ => Default::default(),
        };
        Status { hint: app.films.notice.clone().unwrap_or(hint), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match (id, &self.open) {
            ("time", Some(Thing::Film(f))) => self.film.to_start(cx.app, f),
            ("zoom", _) => self.shot.fit(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
