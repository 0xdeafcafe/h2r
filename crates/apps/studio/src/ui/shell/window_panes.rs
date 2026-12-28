//! The window's own panes, at the foot of every page
//! (docs/apps/studio/frame-content.md, "The panes at the foot"): what is
//! wrong, what ran, and
//! the Console. `Frame::drawer` says which is open. The dock
//! (`super::docks`) draws the title and the tabs, and gives each its room.

use super::{Cx, Pane, Place, changes, review};
use crate::app::App;
use crate::app::frame::Drawer;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::size;
use crate::ui::{Studio, problems};

pub(super) type WindowPane = Drawer;

/// Outside presses leave work in sight. The pane's own close and edge
/// tab still put it away.
pub(super) fn shows_work(cx: &Cx<'_, '_>, id: &str) -> bool {
    match Drawer::parse(id) {
        Some(Drawer::Jobs) => cx.studio.console.output_shows_work(cx.app),
        Some(Drawer::Chat) => cx.app.assistant.shown.as_deref().is_some_and(|id| cx.app.assistant.working(id)),
        _ => false,
    }
}

impl Drawer {
    pub(super) fn pane(self) -> Pane {
        let icon = match self {
            Drawer::Problems => Icon::Warning,
            Drawer::Jobs => Icon::Clock,
            Drawer::Changes => Icon::List,
            Drawer::Review => Icon::Done,
            Drawer::Console => Icon::Script,
            Drawer::Chat => Icon::Chat,
        };
        Pane::new(self.id(), self.label(), icon, Place::Foot).size(size::DRAWER_HEIGHT)
    }
}

pub(super) fn status_hint(cx: &Cx<'_, '_>, pane: Option<WindowPane>, focused: bool) -> Option<&'static str> {
    if cx.app.frame.assistant.keys {
        return Some("Return sends. Shift+Return starts a new line.");
    }
    match (pane, focused) {
        (Some(Drawer::Problems), true) => cx.studio.problems.status_hint(cx.app),
        (Some(Drawer::Jobs), _) => cx.studio.console.output_status_hint(cx.app),
        (Some(Drawer::Console), true) => cx.studio.console.game_status_hint(),
        _ => None,
    }
}

impl Studio {
    /// The one docked open, if any.
    pub(super) fn window_pane(&self, app: &App) -> Option<WindowPane> {
        app.frame.drawer
    }

    /// Dock `pane` open, or with `None` put them away.
    pub(super) fn show_window_pane(&mut self, app: &mut App, pane: Option<WindowPane>) {
        app.frame.drawer = pane;
    }

    /// The count after its name.
    pub(super) fn window_pane_note(&self, app: &mut App, pane: WindowPane) -> Option<String> {
        let count = match pane {
            Drawer::Problems => app.problems.of(None).count(),
            Drawer::Changes => changes::count(app),
            Drawer::Review => review::pending(app),
            Drawer::Jobs | Drawer::Console | Drawer::Chat => 0,
        };
        (count > 0).then(|| count.to_string())
    }
}

/// `pane`'s body at the cursor, in `cx.room`: its dock draws the title.
pub(super) fn draw_window_pane(cx: &mut Cx<'_, '_>, pane: WindowPane) {
    let _t = crate::perf::span("ui.drawer");
    let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
    match pane {
        Drawer::Problems => {
            let mut st = std::mem::take(&mut cx.studio.problems);
            problems::draw(cx, &mut st);
            cx.studio.problems = st;
        }
        Drawer::Jobs => cx.studio.console.output(ui, cx.app, room, focused, cx.gpu, &mut cx.studio.map_list),
        Drawer::Changes => changes::draw(cx),
        Drawer::Review => {
            let mut review = std::mem::take(&mut cx.studio.chrome.review);
            review.draw(cx);
            cx.studio.chrome.review = review;
        }
        Drawer::Console => {
            let studio = &mut *cx.studio;
            studio.console.console(ui, cx.app, &studio.fonts, room, focused);
        }
        // The dock draws the same Assistant instance in either location.
        Drawer::Chat => {}
    }
}
