//! The browser's own panes at the foot of every page
//! (docs/apps/studio-web/viewport-desk.md, "The shell"): what was said and
//! done, the commands of the game that plays, and what the browser build
//! leaves out. They stand where the native
//! window has its Problems, Output and Console (`window_panes`), under the
//! same names, so the dock (`super::docks`) is the same.

use dear_imgui_rs::Ui;
use editor_core::Status;

use super::{Cx, Pane, Place, changes, page_facts};
pub(super) use super::played::{during_play, keep_played, level_steps, put_back_played};
use crate::app::frame::Drawer;
use crate::app::log::LogLine;
use crate::app::panes::WINDOW;
use crate::app::pending_edits::SAVE_ALL;
use crate::app::shortcuts::Command as Shortcut;
use crate::app::{Action, App};
use crate::ui::console::Game;
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad, column_wide};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::paragraph;
use crate::ui::kit::{bar, lines, row};
use crate::ui::{Studio, interact};
use crate::web::gated::GATED;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WindowPane {
    Log,
    Changes,
    /// The commands of the game that plays.
    Console,
    Missing,
}

pub(super) fn status_hint(cx: &mut Cx<'_, '_>, pane: Option<WindowPane>, focused: bool) -> Option<String> {
    if !focused || pane != Some(WindowPane::Console) {
        return None;
    }
    cx.studio.chrome.panes.game.hint().map(str::to_owned)
}

pub(super) fn shows_work(_: &Cx<'_, '_>, _: &str) -> bool {
    false
}

/// What the panes keep between frames.
#[derive(Default)]
pub(super) struct Panes {
    /// The one docked open.
    open: Option<WindowPane>,
    /// The lines picked in the log, and how many had been logged.
    pick: lines::Pick,
    logged: u64,
    game: Game,
}

impl WindowPane {
    /// What the native window calls it, when it has the same.
    fn drawer(self) -> Option<Drawer> {
        match self {
            Self::Changes => Some(Drawer::Changes),
            Self::Console => Some(Drawer::Console),
            Self::Log | Self::Missing => None,
        }
    }

    /// In the order of their tabs.
    pub(super) const ALL: [Self; 4] = [Self::Log, Self::Changes, Self::Console, Self::Missing];

    pub(super) fn pane(self) -> Pane {
        let (id, words, icon) = match self {
            Self::Log => ("log", "Log", Icon::Console),
            Self::Changes => (Drawer::Changes.id(), Drawer::Changes.label(), Icon::List),
            Self::Console => (Drawer::Console.id(), Drawer::Console.label(), Icon::Script),
            Self::Missing => ("missing", "Not in the browser", Icon::Info),
        };
        let pane = Pane::new(id, words, icon, Place::Foot);
        if self.drawer().is_some() { pane.size(280.0) } else { pane }
    }
}

impl Studio {
    /// The one docked open, if any.
    pub(super) fn window_pane(&self, app: &App) -> Option<WindowPane> {
        let named = WindowPane::ALL.into_iter().find(|pane| pane.drawer().is_some() && pane.drawer() == app.frame.drawer);
        named.or(self.chrome.panes.open)
    }

    /// Dock `pane` open, or with `None` put them away.
    pub(super) fn show_window_pane(&mut self, app: &mut App, pane: Option<WindowPane>) {
        let drawer = pane.and_then(WindowPane::drawer);
        if drawer.is_some() || self.window_pane(app).is_some_and(|open| open.drawer().is_some()) {
            app.frame.drawer = drawer;
        }
        self.chrome.panes.open = pane.filter(|_| drawer.is_none());
    }

    /// Dock the list of what is left out open.
    pub(in crate::ui) fn open_missing(&mut self, app: &mut App) {
        app.frame.panes.edit(WINDOW).shut.remove(WindowPane::Missing.pane().id);
        self.show_window_pane(app, Some(WindowPane::Missing));
    }

    /// The count after its name.
    pub(super) fn window_pane_note(&mut self, app: &mut App, pane: WindowPane) -> Option<String> {
        let count = match pane {
            WindowPane::Log | WindowPane::Console => 0,
            WindowPane::Changes => changes::count(self, app),
            WindowPane::Missing => GATED.len(),
        };
        (count > 0).then(|| count.to_string())
    }
}

/// `pane`'s body at the cursor, in `cx.room`: its dock draws the title.
pub(super) fn draw_window_pane(cx: &mut Cx<'_, '_>, pane: WindowPane) {
    let area = Area::here(cx.ui, cx.room);
    match pane {
        WindowPane::Log => log(cx, area),
        WindowPane::Changes => changes::draw(cx),
        WindowPane::Console => console(cx, area),
        WindowPane::Missing => missing(cx.ui, area.width()),
    }
}

/// The commands of the game that plays, as the Game tab of the native Console.
fn console(cx: &mut Cx<'_, '_>, area: Area) {
    let ui = cx.ui;
    let [width, height] = area.size();
    let mut game = std::mem::take(&mut cx.studio.chrome.panes.game);
    game.sync(cx.app);
    bar::pane_tools(ui, width, 2.0 * size::TOOL + bar::NEXT, |end| {
        if matches!(end, bar::End::Right) {
            game.tools(ui);
        }
    });
    game.draw(ui, cx.app, [width, (height - size::PANE_TOOLS).max(1.0)], cx.focused);
    cx.studio.chrome.panes.game = game;
}

/// A line's words, on one line.
fn words(line: &LogLine) -> String {
    line.status.text().replace(['\n', '\r', '\t'], " ")
}

/// Minutes and seconds since the page opened.
fn clock(at: f64) -> String {
    let secs = at.max(0.0) as u64;
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn log(cx: &mut Cx<'_, '_>, area: Area) {
    let ui = cx.ui;
    let state = &mut cx.studio.chrome.panes;
    // Its Log in front is seeing the error the status bar holds.
    cx.app.error_seen();
    let (logged, all) = cx.app.log_since(0);
    let shown: Vec<&LogLine> = all.iter().filter(|l| !l.debug).collect();
    let grown = std::mem::replace(&mut state.logged, logged) != logged;
    if state.pick.keys(ui, cx.focused) {
        let picked = state.pick.of(&shown).unwrap_or(&shown[..]);
        let text: Vec<String> = picked.iter().map(|l| l.status.text().to_owned()).collect();
        interact::set_system_text(ui, &text.join("\n"));
    }
    let pick = &mut state.pick;
    let reveal = pick.navigate(ui, cx.focused, shown.len());
    lines::list(ui, "##browser-log", area.size(), shown.len(), grown, reveal, |n| {
        let line = shown[n];
        let ink = if matches!(line.status, Status::Error(_)) { t::ERROR } else { t::TEXT };
        lines::line(ui, "browser-log", n, pick, &clock(line.at), &words(line), ink, false);
    });
}

/// Every part the browser build leaves out, why, and what stands in for it.
fn missing(ui: &Ui, width: f32) {
    let edge = space::edge();
    let inset = Pad {
        left: edge,
        right: 2.0 * edge,
        bottom: space::icon() + 2.0 * space::GROUP,
        ..Pad::default()
    };
    column_wide(ui, width, |groups| {
        for part in GATED {
            groups.put(|_| row::group(ui, part.name));
            groups.inset(inset, |body| {
                body.gap(space::GROUP);
                body.put(|width| paragraph(ui, &format!("Not in the browser: {}.", part.why), t::TEXT, width));
                if part.instead != "none" {
                    body.put(|width| paragraph(ui, &format!("Instead: {}.", part.instead), t::DIM, width));
                }
            });
        }
    });
}

/// What the page's game says of the changes; nothing while none plays.
pub(super) fn facts(_: &mut Studio, app: &mut App) -> Option<changes::Facts> {
    page_facts::facts(app)
}

/// Undo, Redo and Save all, over the changes they are for.
pub(super) fn change_tools(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let (undo, redo) = cx.app.can_step();
    let undo = (!undo).then_some("Nothing to undo");
    if Tool::new("changes-undo", Icon::Undo, "Undo", "Undoes the last edit").key(Bound::Shell(Shortcut::Undo)).off(undo).show(ui) {
        cx.actions.push(Action::Undo);
    }
    bar::next(ui);
    let redo = (!redo).then_some("Nothing to redo");
    if Tool::new("changes-redo", Icon::Redo, "Redo", "Repeats the last undone edit").key(Bound::Shell(Shortcut::Redo)).off(redo).show(ui) {
        cx.actions.push(Action::Redo);
    }
    bar::next(ui);
    if Tool::new("changes-save-all", Icon::SaveAll, "Save all", SAVE_ALL).key(Bound::Shell(Shortcut::Row("save-all"))).show(ui) {
        cx.actions.push(Action::SaveAll);
    }
}

/// The game starts again, with the level as it is edited.
pub(super) fn reload_level(_: &mut Studio, app: &mut App) {
    app.pairing.restart_due = true;
}

pub(super) fn go_to_change(app: &mut App, target: &serde_json::Value) {
    page_facts::go_to(app, target);
}
