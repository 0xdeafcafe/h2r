//! The window's own panes, at the foot of every page
//! (docs/apps/studio/frame-content.md, "The panes at the foot"): what is
//! wrong, what ran, what waits for the game, what waits for a verdict, the
//! Console and the Chat. `Frame::drawer` says which is open. The dock
//! (`super::docks`) draws the title and the tabs, and gives each its room.

use super::{Cx, Pane, Place};
use crate::app::App;
use crate::app::frame::Drawer;
use crate::ui::controls::drawer;
use crate::ui::kit::icon::Icon;
use crate::ui::{Studio, problems, review};

/// One of them. The Chat shares the Console's drawer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WindowPane {
    Of(Drawer),
    Chat,
}

impl WindowPane {
    /// In the order of their tabs.
    pub(super) const ALL: [Self; 6] = [
        Self::Of(Drawer::Problems),
        Self::Of(Drawer::Jobs),
        Self::Of(Drawer::Patches),
        Self::Of(Drawer::Review),
        Self::Of(Drawer::Console),
        Self::Chat,
    ];

    pub(super) fn pane(self) -> Pane {
        let (id, words, icon) = match self {
            Self::Chat => ("chat", "Chat", Icon::Text),
            Self::Of(d) => {
                let icon = match d {
                    Drawer::Problems => Icon::Warning,
                    Drawer::Jobs => Icon::Clock,
                    Drawer::Patches => Icon::Undo,
                    Drawer::Review => Icon::Done,
                    Drawer::Console => Icon::Script,
                };
                (d.id(), d.label(), icon)
            }
        };
        Pane::new(id, words, icon, Place::Foot)
    }

    /// What `Frame::drawer` says while it is open.
    fn drawer(self) -> Drawer {
        match self {
            Self::Of(d) => d,
            Self::Chat => Drawer::Console,
        }
    }
}

impl Studio {
    /// The one docked open, if any.
    pub(super) fn window_pane(&self, app: &App) -> Option<WindowPane> {
        app.frame.drawer.map(|d| self.window_pane_of(d))
    }

    /// The pane `d` shows as: the Chat while it is the Console's view.
    fn window_pane_of(&self, d: Drawer) -> WindowPane {
        if d == Drawer::Console && self.console.chat_open() { WindowPane::Chat } else { WindowPane::Of(d) }
    }

    /// What `pane` shows now: the Console and the Chat turn into one
    /// another by the tabs inside them.
    pub(super) fn window_pane_now(&self, pane: WindowPane) -> WindowPane {
        self.window_pane_of(pane.drawer())
    }

    /// `pane` is closed: the Chat gives the Console its own view back.
    pub(super) fn leave_window_pane(&mut self, pane: WindowPane) {
        if pane == WindowPane::Chat {
            self.console.close_chat();
        }
    }

    /// The Console and the Chat are one drawer: show the one `pane` is.
    pub(super) fn turn_console(&mut self, pane: WindowPane) {
        match pane {
            WindowPane::Chat => self.console.open_chat(),
            WindowPane::Of(Drawer::Console) => self.console.leave_chat(),
            WindowPane::Of(_) => {}
        }
    }

    /// Dock `pane` open, or with `None` put them away.
    pub(super) fn show_window_pane(&mut self, app: &mut App, pane: Option<WindowPane>) {
        if let Some(pane) = pane {
            self.turn_console(pane);
        }
        app.frame.drawer = pane.map(WindowPane::drawer);
    }

    /// The count after its name.
    pub(super) fn window_pane_note(&self, app: &mut App, pane: WindowPane) -> Option<String> {
        match pane {
            WindowPane::Of(d) => Some(drawer::mark(app, d).count).filter(|count| !count.is_empty()),
            WindowPane::Chat => None,
        }
    }
}

/// `pane`'s body at the cursor, in `cx.room`: its dock draws the title.
pub(super) fn draw_window_pane(cx: &mut Cx<'_, '_>, pane: WindowPane) {
    let _t = crate::perf::span("ui.drawer");
    let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
    match pane {
        WindowPane::Of(Drawer::Problems) => {
            let mut st = std::mem::take(&mut cx.studio.problems);
            problems::draw(cx, &mut st);
            cx.studio.problems = st;
        }
        WindowPane::Of(Drawer::Jobs) => cx.studio.console.output(ui, cx.app, room, focused),
        WindowPane::Of(Drawer::Patches) => cx.studio.play.waiting(ui, cx.app, room, focused),
        WindowPane::Of(Drawer::Review) => {
            let mut st = std::mem::take(&mut cx.studio.review);
            review::draw(cx, &mut st);
            cx.studio.review = st;
        }
        WindowPane::Of(Drawer::Console) => {
            let studio = &mut *cx.studio;
            studio.console.console(ui, cx.app, &studio.fonts, room, focused);
        }
        WindowPane::Chat => {
            let studio = &mut *cx.studio;
            studio.console.chat(ui, cx.app, &studio.fonts, room);
        }
    }
}
