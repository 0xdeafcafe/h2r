//! The browser's own panes at the foot of every page
//! (docs/apps/studio-web/viewport-desk.md, "The shell"): what was said and
//! done, and what the browser build leaves out. They stand where the native
//! window has its Problems, Output and Console (`window_panes`), under the
//! same names, so the dock (`super::docks`) is the same.

use dear_imgui_rs::Ui;
use editor_core::Status;

use super::{Cx, Pane, Place, changes};
use crate::app::frame::Drawer;
use crate::app::log::LogLine;
use crate::app::panes::WINDOW;
use crate::app::pending_edits::SAVE_ALL;
use crate::app::shortcuts::Command as Shortcut;
use crate::app::{Action, App};
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad, column_wide};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::words::paragraph;
use crate::ui::kit::{bar, lines, row};
use crate::ui::{Studio, interact};
use crate::web::gated::GATED;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WindowPane {
    Log,
    Changes,
    Missing,
}

pub(super) fn status_hint(_: &mut Cx<'_, '_>, _: Option<WindowPane>, _: bool) -> Option<String> {
    None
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
}

impl WindowPane {
    /// In the order of their tabs.
    pub(super) const ALL: [Self; 3] = [Self::Log, Self::Changes, Self::Missing];

    pub(super) fn pane(self) -> Pane {
        let (id, words, icon) = match self {
            Self::Log => ("log", "Log", Icon::Console),
            Self::Changes => (Drawer::Changes.id(), Drawer::Changes.label(), Icon::List),
            Self::Missing => ("missing", "Not in the browser", Icon::Info),
        };
        let pane = Pane::new(id, words, icon, Place::Foot);
        if self == Self::Changes { pane.size(280.0) } else { pane }
    }
}

impl Studio {
    /// The one docked open, if any.
    pub(super) fn window_pane(&self, app: &App) -> Option<WindowPane> {
        if app.frame.drawer == Some(Drawer::Changes) { Some(WindowPane::Changes) } else { self.chrome.panes.open }
    }

    /// Dock `pane` open, or with `None` put them away.
    pub(super) fn show_window_pane(&mut self, app: &mut App, pane: Option<WindowPane>) {
        let is_changes = pane == Some(WindowPane::Changes);
        if is_changes || app.frame.drawer == Some(Drawer::Changes) {
            app.frame.drawer = is_changes.then_some(Drawer::Changes);
        }
        self.chrome.panes.open = pane.filter(|_| !is_changes);
    }

    /// Dock the list of what is left out open.
    pub(in crate::ui) fn open_missing(&mut self, app: &mut App) {
        app.frame.panes.edit(WINDOW).shut.remove(WindowPane::Missing.pane().id);
        self.show_window_pane(app, Some(WindowPane::Missing));
    }

    /// The count after its name.
    pub(super) fn window_pane_note(&mut self, app: &mut App, pane: WindowPane) -> Option<String> {
        let count = match pane {
            WindowPane::Log => 0,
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
        WindowPane::Missing => missing(cx.ui, area.width()),
    }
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

/// The browser edits no level.
pub(super) fn level_steps(_app: &mut App) -> impl Iterator<Item = (u64, String)> + use<> {
    std::iter::empty()
}

/// No round is played in the browser.
pub(super) fn during_play(_: &mut App) -> changes::DuringPlay {
    changes::DuringPlay::default()
}

pub(super) fn keep_played(_: &mut App, _: Option<u64>) {}

pub(super) fn put_back_played(_: &mut App, _: Option<u64>) {}

/// No game runs in the browser, so nothing is said of one.
pub(super) fn facts(_: &mut Studio, _: &mut App) -> Option<changes::Facts> {
    None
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

pub(super) fn reload_level(_: &mut Studio) {}

pub(super) fn go_to_change(_: &mut App, _: &serde_json::Value) {}
