//! The Skybox: a level's whole sky as a scene, each part of it a thing to
//! take hold of (docs/apps/studio/design/skybox.md). The picture shows it
//! from the level or from outside ([`picture`]), what is in it is at the left
//! ([`left`]), what is picked at the right ([`side`]), and under it are the
//! day (`world::day`) and the pieces of the game's own skies ([`library`]). A
//! whole sky of the game's is opened in a window ([`open`]).
//!
//! The document is `app::environment::level_sky`'s, the list and the picks
//! `app::sky_list`'s, and a drag `app::sky_screen`'s: the World's Sky tool
//! shows the same.

mod left;
mod library;
mod open;
mod picture;
mod side;
mod tools;

use dear_imgui_rs::{Key, MouseButton, PopupQueryFlags, Ui};

use sky_edit::Op;

use crate::app::environment as env;
use crate::app::environment::level_sky::Built;
use crate::app::shell::Page;
use crate::app::sky_list::{Arrange, Item, SkyAction, Turns};
use crate::app::sky_screen::{From, Hand};
use crate::app::App;
#[cfg(feature = "native")]
use crate::app::dock;
use crate::ui::interact;
use crate::ui::kit::drag;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len};
use crate::ui::kit::pane::{Pin, Title};
use crate::ui::kit::tokens::size;
use crate::ui::screens::world::day::{Day, Whose};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

pub(in crate::ui) use picture::rest;
pub(in crate::ui) use picture::borrowed_world_camera;

const LAYERS: &str = "layers";
const PICKED: &str = "picked";
const SKY: &str = "sky";
const HISTORY: &str = "history";
const DAY: &str = "day";
const PIECES: &str = "pieces";
/// What an arrow turns, and with Shift, in degrees.
const NUDGE: [f32; 2] = [0.5, 5.0];
/// What a comma or a full stop goes, in hours.
const QUARTER: f32 = 0.25;

/// What a name of this screen's calls the piece a card of the shelf carries,
/// and one of a sky that is open to be looked at.
const SHELF: &str = "sky-shelf";
const LOOKED: &str = "sky-looked";
const OWN: &str = "sky-own";

#[cfg(feature = "native")]
pub(in crate::ui) fn shows(app: &App) -> bool {
    app.front_page() == Page::Sky && app.loaded_halo1().is_none() && app.campaign_evolved_view().is_none()
}

/// The page opens Halo 2's levels alone.
#[cfg(not(feature = "native"))]
fn shows(app: &App) -> bool {
    app.front_page() == Page::Sky
}

/// Whether the keys go to a running game.
#[cfg(feature = "native")]
fn game_has_keys(app: &App) -> bool {
    app.pairing.input.captured()
}

#[cfg(not(feature = "native"))]
fn game_has_keys(_: &App) -> bool {
    false
}

/// Whether the keyboard is the Skybox's: it is in front, and none of the
/// panes beside it with keys of their own has the focus.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    use interact::Panel;
    shows(app) && !matches!(interact::focused(), Some(Panel::Outliner | Panel::TagData | Panel::Library))
}

/// Says why something could not be done.
fn told(app: &mut App, done: Result<(), String>) {
    if let Err(why) = done {
        app.info(why);
    }
}

/// Does what a row or a field asked for, as one step of Undo.
fn edit(app: &mut App, ops: &[Op]) {
    if !ops.is_empty() {
        let done = app.level_sky_edit_all(ops);
        told(app, done);
    }
}

fn act(app: &mut App, what: &SkyAction) {
    let done = app.sky_act(what);
    told(app, done);
}

fn arrange(app: &mut App, what: &Arrange) {
    let done = app.sky_arrange(what);
    told(app, done);
}

fn pressed(ui: &Ui, key: Key) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

pub(super) struct Skybox {
    left: left::Left,
    side: side::Side,
    library: library::Library,
    day: Day,
    open: open::Open,
    picture: picture::Picture,
}

impl Default for Skybox {
    fn default() -> Self {
        Self {
            left: Default::default(),
            side: Default::default(),
            library: Default::default(),
            day: Day::sky(),
            open: Default::default(),
            picture: Default::default(),
        }
    }
}

impl Skybox {
    /// The page's keys (`app::shortcuts`, "Skybox").
    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let io = ui.io();
        let busy = io.want_text_input()
            || ui.is_any_item_active()
            || ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP)
            || game_has_keys(cx.app)
            || drag::carrying()
            || cx.studio.viewport.modal.is_some();
        if busy || self.picture.drags() || !has_keys(cx.app) || io.key_alt() {
            return;
        }
        let app = &mut *cx.app;
        if io.key_super() || io.key_ctrl() {
            for (key, what) in [(Key::C, SkyAction::Copy), (Key::X, SkyAction::Cut)] {
                if pressed(ui, key) {
                    act(app, &what);
                }
            }
            if pressed(ui, Key::V) {
                act(app, &SkyAction::Paste(interact::system_text(ui).unwrap_or_default()));
            }
            for (key, what) in [(Key::D, Arrange::Duplicate), (Key::M, Arrange::OtherSide)] {
                if pressed(ui, key) {
                    arrange(app, &what);
                }
            }
            if pressed(ui, Key::O) {
                self.open.ask();
            }
            return;
        }
        let shift = io.key_shift();
        if pressed(ui, Key::H) {
            let shown = app.sky_rows().iter().any(|r| app.sky_picked().has(&r.item) && !r.hidden);
            let what = if shift { Arrange::Only } else { Arrange::Hide(shown) };
            arrange(app, &what);
        }
        let by = NUDGE[usize::from(shift)];
        // The day's strip and the colours have the arrows, and what else they
        // answer to, while they have the keyboard.
        let (day, colours) = (self.day.focused(ui), self.left.focused(ui));
        if !day && !colours {
            for (key, by) in [(Key::LeftArrow, [by, 0.0]), (Key::RightArrow, [-by, 0.0]), (Key::UpArrow, [0.0, by]), (Key::DownArrow, [0.0, -by])] {
                if ui.is_key_pressed(key) && !crate::ui::kit::keys::steering() {
                    let turns = if app.sky_sun_picked() { Turns::Sun } else { Turns::Picked };
                    let done = app.sky_turn_by(turns, by);
                    told(app, done);
                }
            }
        }
        if shift {
            return;
        }
        for (key, hand) in [(Key::Q, Hand::Pick), (Key::W, Hand::Move), (Key::E, Hand::Turn), (Key::R, Hand::Size)] {
            if pressed(ui, key) {
                app.sky_screen.hand = hand;
            }
        }
        if pressed(ui, Key::Tab) && !crate::ui::kit::keys::steering() {
            picture::other_side(app);
        }
        if pressed(ui, Key::F) && !day {
            let done = app.sky_look_at_picked();
            told(app, done);
        }
        if pressed(ui, Key::K) && !day {
            let done = app.sky_key_here();
            told(app, done);
        }
        for (key, what) in [(Key::LeftBracket, Arrange::Nearer), (Key::RightBracket, Arrange::Further)] {
            if ui.is_key_pressed(key) {
                arrange(app, &what);
            }
        }
        for (key, by) in [(Key::Comma, -QUARTER), (Key::Period, QUARTER)] {
            if ui.is_key_pressed(key) && !day {
                let to = (app.sky_hour() + by).rem_euclid(24.0);
                let done = env::set_hour(app, to).map(drop);
                told(app, done);
            }
        }
        if (pressed(ui, Key::Delete) || pressed(ui, Key::Backspace)) && !day && !colours {
            arrange(app, &Arrange::Remove);
        }
        if pressed(ui, Key::Escape) && !self.library.stop() {
            app.sky_pick(Vec::new());
            app.pairing.environment.picked = Some(env::SkyPick::Sky);
        }
        if pressed(ui, Key::A) {
            cx.show_pane(PIECES);
        }
    }

    /// Closes the step of Undo of a value that was dragged or typed, and
    /// takes in what was read of the disc's skies.
    fn settle(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let down = [MouseButton::Left, MouseButton::Right, MouseButton::Middle].into_iter().any(|b| ui.is_mouse_down(b));
        // The wheel turns in steps with a moment between them.
        if ui.io().mouse_wheel() != 0.0 {
            self.picture.wheeled = ui.time();
        }
        if !down && !ui.is_any_item_active() && !self.day.drags(ui) && ui.time() - self.picture.wheeled > 0.6 {
            cx.app.sky_run_over();
        }
        cx.app.sky_shelf_tick();
        if cx.app.sky_shelf.is_reading() || cx.app.sky_shelf.is_opening() {
            crate::perf::keep_drawing("skies of the disc");
        }
        if std::mem::take(&mut cx.app.sky_list.show) {
            cx.show_pane(LAYERS);
            if cx.app.sky_picked().lead().is_some() || cx.app.sky_sun_picked() {
                cx.show_pane(PICKED);
            }
        }
        // `skybox.view` asked for one.
        if let Some(pane) = cx.app.sky_screen.pane.take() {
            cx.show_pane(pane);
        }
        if interact::find_requested(interact::Panel::Page) {
            cx.show_pane(LAYERS);
            self.left.find = true;
        }
    }

    fn shelf_and_day(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let room = cx.room;
        let mut dock = Dock::new(ui, Area::here(ui, room));
        let shelf = Len::Part { share: 0.56, least: size::PANE_TOOLS, most: size::SKYBOX_SHELF - size::PANE_TITLE };
        dock.gap(size::PANE_GAP).cut(Edge::Top, shelf).draw(ui, |area| {
            cx.room = area.size();
            self.library.draw(cx);
        });
        dock.gap(0.0).top(size::PANE_TITLE, |area| {
            if (Title {
                id: "skybox-compact-day", words: "The day", focused: false, pin: Pin::None, menu: false,
                closes: false, moves: false, fills: false, key: crate::ui::kit::tips::Bound::None,
            }).show(ui, area.width()).is_some() {
                cx.show_pane(DAY);
            }
        });
        dock.fill(|area| {
            cx.room = area.size();
            let done = self.day.draw(cx, Whose::Sky);
            told(cx.app, done);
        });
        cx.room = room;
    }
}

impl Screen for Skybox {
    fn id(&self) -> &'static str {
        "skybox"
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        page == Page::Sky && shows(app)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        // What is set over the level is read from its file the first time.
        let _ = env::ensure(cx.app);
        #[cfg(feature = "native")]
        {
            let area = Area::here(ui, cx.room);
            let ([x, y], _) = area.corners();
            let [w, h] = area.size();
            cx.app.frame.dock_seen.push((dock::Panel::World, dock::Area::new(x, y, w, h)));
        }
        self.keys(cx);
        self.settle(cx);
        let wears = self.open.wears(cx.app);
        self.picture.draw(cx, wears.as_deref(), &mut self.library);
        self.open.draw(cx);
        crate::ui::kit::touch::settle_cursor(ui);
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let sun = app.sky_picked().lead().is_none() && app.pairing.environment.picked == Some(env::SkyPick::Sun);
        let left = if sun { size::LEFT.0 } else { size::SKYBOX_LEFT };
        vec![
            Pane::new(LAYERS, "In this sky", Icon::Layers, Place::Left).size(left),
            Pane::new(PICKED, "Picked", Icon::Settings, Place::Right).size(size::RIGHT.0),
            Pane::new(SKY, "Sky", Icon::Sky, Place::Right).size(size::RIGHT.0),
            Pane::new(HISTORY, "History", Icon::Clock, Place::Right).size(size::RIGHT.0),
            Pane::new(DAY, "The day", Icon::Clock, Place::Foot).size_when_front(size::SKYBOX_GROUND + size::SKYBOX_DAY + size::PANE_TITLE + size::FOOT_TAB + size::PANE_GAP),
            Pane::new(PIECES, "Pieces of the game's skies", Icon::Mesh, Place::Foot).size_when_front(size::SKYBOX_SHELF + size::SKYBOX_DAY_COMPACT + size::FOOT_TAB + size::PANE_GAP),
        ]
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        if id != PICKED {
            return None;
        }
        match app.sky_picked().lead() {
            Some(Item::Volume) => Some("Clouds".into()),
            Some(Item::Layer(id)) => Some(crate::app::pools::words(id)),
            None if app.pairing.environment.picked == Some(env::SkyPick::Sun) => Some("Sun".into()),
            None => None,
        }
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some(LAYERS),
            Place::Right => Some(PICKED),
            Place::Foot => Some(PIECES),
            Place::Below => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            LAYERS => {
                let sun = cx.app.sky_picked().lead().is_none() && cx.app.pairing.environment.picked == Some(env::SkyPick::Sun);
                self.left.draw(cx, &mut self.open, sun.then_some(&mut self.side.whole));
            }
            PICKED => self.side.picked(cx, &mut self.library),
            SKY => self.side.sky(cx),
            HISTORY => side::history(cx),
            DAY => {
                let done = self.day.draw(cx, Whose::Sky);
                told(cx.app, done);
            }
            _ => self.shelf_and_day(cx),
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        tools::draw(cx);
    }

    fn status(&self, app: &App) -> Status {
        let mut cells = Vec::new();
        if let Some(sky) = app.level_sky() {
            let hidden = sky.layers.iter().filter(|l| l.hidden).count();
            let of = sky.layers.len();
            let words = format!("{} of {of} shown, for this level only", of - hidden);
            cells.push(Cell { id: "sky-shown", words, does: "How much of the sky's list is in the sky. Press to show all of it", acts: hidden > 0 });
        }
        if app.sky_sun_picked() {
            cells.push(Cell { id: "sky-hour", words: env::clock(app.sky_hour()), does: "The hour in the picture", acts: false });
        }
        let (words, does) = built(app.level_sky_built());
        #[cfg(not(feature = "native"))]
        let (words, does) = match (app.level_with_sky(), app.level_sky_builds()) {
            (Some(_), _) => ("Built", "The level is built with this sky. Download gives it to you"),
            (None, true) => ("Not in the level yet", "Build puts this sky in the level, for you to download"),
            (None, false) => (words, does),
        };
        #[cfg(not(feature = "native"))]
        if let Some(running) = &app.package_levels.running {
            cells.push(Cell { id: "sky-built", words: running.step(), does: "The package of this sky is being built", acts: false });
            return Status { hint: self.hint(app), cells };
        }
        if let Some(running) = app.new_map_running() {
            cells.push(Cell { id: "sky-built", words: running.step(), does: "The map is being built", acts: false });
        } else if app.level_sky().is_some() && !words.is_empty() {
            cells.push(Cell { id: "sky-built", words: words.into(), does, acts: false });
        }
        Status { hint: self.hint(app), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "sky-shown" {
            arrange(cx.app, &Arrange::ShowAll);
        }
    }
}

/// How far the game has the sky, in the status bar.
fn built(built: Built) -> (&'static str, &'static str) {
    match built {
        Built::Never => ("Studio only", "The level has no sky of its own to change, so the game keeps what it has"),
        Built::Given => ("In the game at the next load", "The package has this sky, and the game puts it in when it loads the level"),
        Built::Yes => ("In the game", "The map was built with this sky"),
        Built::No => ("Not in the game yet", "Build puts this sky in the map"),
        Built::Drawing => ("Being drawn for the game", "It is drawn finely once nothing has changed for a moment"),
    }
}

impl Skybox {
    fn hint(&self, app: &App) -> String {
        if app.sky_screen.window {
            return "Pick a sky to take apart.".into();
        }
        if let Some(hint) = self.library.hint() {
            return hint;
        }
        if let Some(hint) = self.picture.hint(app) {
            return hint;
        }
        if app.sky_waits() {
            return "Reading your disc. What you asked for is done as soon as it is read.".to_owned();
        }
        if app.level_sky().is_none() {
            return "This is the sky the level was made with.".to_owned();
        }
        match app.level_sky_reading().len() {
            0 => {}
            1 => return "One piece of this sky is being read from your disc.".to_owned(),
            n => return format!("{n} pieces of this sky are being read from your disc."),
        }
        if app.sky_sun_picked() {
            return "K adds a key. Drag a key to move it. Comma and full stop step by 15 minutes.".into();
        }
        match app.sky_screen.from {
            From::Level => "Click what is in the sky to pick it, and again for what is behind it. Drag nothing to look round.".to_owned(),
            From::Outside => "Drag to turn the sky round, and the wheel goes nearer. Click a piece to pick it.".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests;
