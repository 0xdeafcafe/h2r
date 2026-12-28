//! The browser's own panes at the foot of every page
//! (docs/apps/studio-web/viewport-desk.md, "The shell"): what was said and
//! done, and what the browser build leaves out. They stand where the native
//! window has its Problems, Output and Console (`window_panes`), under the
//! same names, so the dock (`super::docks`) is the same.

use editor_core::Status;

use super::{Cx, Pane, Place, changes};
use crate::app::App;
use crate::app::frame::Drawer;
use crate::app::log::LogLine;
use crate::app::panes::WINDOW;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::words::paragraph;
use crate::ui::kit::{lines, row};
use crate::ui::{Studio, interact};
use crate::web::gated::GATED;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WindowPane {
    Log,
    Changes,
    Missing,
}

pub(super) fn status_hint(_: &Cx<'_, '_>, _: Option<WindowPane>, _: bool) -> Option<&'static str> {
    None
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
    pub(super) fn window_pane_note(&self, app: &mut App, pane: WindowPane) -> Option<String> {
        let count = match pane {
            WindowPane::Log => 0,
            WindowPane::Changes => changes::count(app),
            WindowPane::Missing => GATED.len(),
        };
        (count > 0).then(|| count.to_string())
    }
}

/// `pane`'s body at the cursor, in `cx.room`: its dock draws the title.
pub(super) fn draw_window_pane(cx: &mut Cx<'_, '_>, pane: WindowPane) {
    match pane {
        WindowPane::Log => log(cx),
        WindowPane::Changes => changes::draw(cx),
        WindowPane::Missing => missing(cx),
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

fn log(cx: &mut Cx<'_, '_>) {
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
    lines::list(ui, "##browser-log", cx.room, shown.len(), grown, reveal, |n| {
        let line = shown[n];
        let ink = if matches!(line.status, Status::Error(_)) { t::ERROR } else { t::TEXT };
        lines::line(ui, "browser-log", n, pick, &clock(line.at), &words(line), ink, false);
    });
}

/// Every part the browser build leaves out, why, and what stands in for it.
fn missing(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let width = (cx.room[0] - 3.0 * space::edge()).max(1.0);
    for part in GATED {
        row::group(ui, part.name);
        let line = |words: &str, ink| {
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::edge(), y]);
            paragraph(ui, words, ink, width);
        };
        line(&format!("Not in the browser: {}.", part.why), t::TEXT);
        if part.instead != "none" {
            line(&format!("Instead: {}.", part.instead), t::DIM);
        }
        ui.dummy([1.0, space::icon()]);
    }
}
