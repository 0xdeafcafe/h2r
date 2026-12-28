//! The window's own panes, at the foot of every page
//! (docs/apps/studio/frame-content.md, "The panes at the foot"): what is
//! wrong, what ran, what waits for the game, what waits for a verdict, and
//! the Console. `Frame::drawer` says which is open. The dock
//! (`super::docks`) draws the title and the tabs, and gives each its room.

use super::{Cx, Pane, Place};
use crate::app::App;
use crate::app::frame::Drawer;
use crate::ui::kit::icon::Icon;
use crate::ui::{Studio, problems, review};

/// One of them, by the drawer it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WindowPane(Drawer);

impl WindowPane {
    /// In the order of their tabs.
    pub(super) const ALL: [Self; 5] =
        [Self(Drawer::Problems), Self(Drawer::Jobs), Self(Drawer::Patches), Self(Drawer::Review), Self(Drawer::Console)];

    pub(super) fn pane(self) -> Pane {
        let Self(d) = self;
        let icon = match d {
            Drawer::Problems => Icon::Warning,
            Drawer::Jobs => Icon::Clock,
            Drawer::Patches => Icon::Undo,
            Drawer::Review => Icon::Done,
            Drawer::Console => Icon::Script,
        };
        Pane::new(d.id(), d.label(), icon, Place::Foot)
    }
}

impl Studio {
    /// The one docked open, if any.
    pub(super) fn window_pane(&self, app: &App) -> Option<WindowPane> {
        app.frame.drawer.map(WindowPane)
    }

    /// Dock `pane` open, or with `None` put them away.
    pub(super) fn show_window_pane(&mut self, app: &mut App, pane: Option<WindowPane>) {
        app.frame.drawer = pane.map(|WindowPane(d)| d);
    }

    /// The count after its name.
    pub(super) fn window_pane_note(&self, app: &mut App, WindowPane(d): WindowPane) -> Option<String> {
        let count = match d {
            Drawer::Console => 0,
            Drawer::Problems => app.problems.badge().0,
            Drawer::Jobs => app.activity().len(),
            Drawer::Patches => {
                let _t = crate::perf::span("footer.patches");
                app.patch_view().rows.len()
            }
            Drawer::Review => app.reviews.count(crate::app::review::State::Pending),
        };
        (count > 0).then(|| count.to_string())
    }
}

/// `pane`'s body at the cursor, in `cx.room`: its dock draws the title.
pub(super) fn draw_window_pane(cx: &mut Cx<'_, '_>, WindowPane(pane): WindowPane) {
    let _t = crate::perf::span("ui.drawer");
    let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
    match pane {
        Drawer::Problems => {
            let mut st = std::mem::take(&mut cx.studio.problems);
            problems::draw(cx, &mut st);
            cx.studio.problems = st;
        }
        Drawer::Jobs => cx.studio.console.output(ui, cx.app, room, focused, cx.gpu, &mut cx.studio.map_list),
        Drawer::Patches => cx.studio.play.waiting(ui, cx.app, room, focused),
        Drawer::Review => {
            let mut st = std::mem::take(&mut cx.studio.review);
            review::draw(cx, &mut st);
            cx.studio.review = st;
        }
        Drawer::Console => {
            let studio = &mut *cx.studio;
            studio.console.console(ui, cx.app, &studio.fonts, room, focused);
        }
    }
}
