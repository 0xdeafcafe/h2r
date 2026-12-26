//! The window's own panes, at the foot of every page
//! (docs/apps/studio/frame-content.md, "The panes at the foot"): what is
//! wrong, what ran, what waits for the game, what waits for a verdict, the
//! Console and the Chat. `Frame::drawer` says which is open. Each still
//! draws in windows of its own, over the rectangle the frame gives it.

use dear_imgui_rs::{Ui, WindowFlags};

use super::{Pane, Place, Rect};
use crate::app::frame::Drawer;
use crate::app::{Action, App};
use crate::ui::controls::drawer;
use crate::ui::frame::{next, pinned, side_panel};
use crate::ui::kit::icon::Icon;
use crate::ui::{Studio, console, image_gen};
use crate::viewport::Gpu;

/// One of them. The Chat is a view of the Console's.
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

    /// Give the Console the view `pane` is of.
    pub(super) fn turn_console(&mut self, pane: WindowPane) {
        match pane {
            WindowPane::Chat => self.console.open_chat(),
            WindowPane::Of(Drawer::Console) if self.console.chat_open() => self.console.close_chat(),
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

    pub(super) fn draw_window_pane(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pane: WindowPane, r: Rect, actions: &mut Vec<Action>) {
        let _t = crate::perf::span("ui.drawer");
        match pane {
            WindowPane::Of(Drawer::Problems) => {
                next(r);
                self.problems_window(ui, app, actions);
            }
            WindowPane::Of(Drawer::Jobs) => {
                next(r);
                self.console.jobs_window(ui, app, &self.fonts);
            }
            WindowPane::Of(Drawer::Patches) => {
                // The pictures' pane is there only while one is picked; what
                // waits for the game has the whole of it else.
                let picked = app.image_panel.slot.is_some();
                let (waiting, generate) = if picked { r.split_x(r.size[0] * 0.5) } else { (r, r) };
                next(waiting);
                self.play.patches_window(ui, app, &self.keys.panels(self.scope).patches.clone());
                if picked {
                    let dialogs = self.dialogs;
                    let window = pinned(ui.window("Generate###drawer-generate"), generate, WindowFlags::empty());
                    side_panel(ui, window, || image_gen::body(ui, app, dialogs, actions, &mut self.image_editor, gpu));
                }
            }
            WindowPane::Of(Drawer::Review) => {
                next(r);
                self.review_window(ui, app, actions, gpu);
            }
            WindowPane::Of(Drawer::Console) => {
                // The Console shows the newest error: it is seen.
                app.error_seen();
                let (log, rest) = r.split_x((r.size[0] * 0.30).min(420.0));
                next(log);
                self.log_window(ui, app);
                self.console_window(ui, app, rest);
            }
            WindowPane::Chat => self.console_window(ui, app, r),
        }
    }

    fn console_window(&mut self, ui: &Ui, app: &mut App, r: Rect) {
        next(r);
        let key = console::key(self.scope).clone();
        self.console.window(ui, app, self.scope, &key, &self.fonts);
    }
}
