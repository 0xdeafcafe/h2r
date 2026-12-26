//! `chrome` in the browser build (docs/apps/studio-web/viewport-desk.md,
//! "The shell"): what the frame leaves for the status bar, the bar, and
//! what stands in for the parts the browser has none of. The rows over a
//! screen are the page's own menu bar there (`web/shell.rs`), since the
//! native ones are made of documents the browser does not have.

use dear_imgui_rs::{StyleVar, Ui, WindowFlags};

use super::{FLAGS, Status};
use crate::app::shell::Page;
use crate::app::{Action, App};
use crate::ui::Studio;
use crate::ui::frame::{Rect, pinned};
use crate::ui::kit::bar::{self, Mode};
use crate::viewport::Gpu;

/// What the frame keeps between frames.
#[derive(Default)]
pub(crate) struct Chrome {
    /// The status line of the screen in front, and the cell of it pressed.
    pub(super) said: Status,
    pub(super) pressed: Option<&'static str>,
}

impl Studio {
    /// Draw the status bar over `r`.
    pub(super) fn status_row(&mut self, ui: &Ui, _app: &mut App, r: Rect) {
        let said = std::mem::take(&mut self.chrome.said);
        let cells: Vec<bar::Status<'_>> = said
            .cells
            .iter()
            .map(|c| bar::Status { id: c.id, words: &c.words, does: c.does, acts: c.acts, icon: None, work: None })
            .collect();
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let _least = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
        let hit = pinned(ui.window("##status-row"), r, FLAGS | WindowFlags::NO_FOCUS_ON_APPEARING)
            .build(|| bar::status(ui, Mode::Ready, r.size[0], &said.hint, &cells))
            .flatten();
        self.chrome.pressed = hit.map(|n| said.cells[n].id);
    }

    /// Every page the browser opens has a screen: go back to one.
    pub(super) fn old_page(&mut self, _ui: &Ui, app: &mut App, _gpu: &mut Gpu<'_>, _page: Page, _r: Rect, _actions: &mut Vec<Action>) {
        app.show_page(Page::World);
    }
}

/// The window's own panes show the documents, the game and the agent,
/// none of which is here.
pub(super) mod window_panes {
    use super::super::Pane;
    use super::{Action, App, Gpu, Rect, Studio, Ui};

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(in crate::ui::shell) enum WindowPane {}

    impl WindowPane {
        pub(in crate::ui::shell) const ALL: [Self; 0] = [];

        pub(in crate::ui::shell) fn pane(self) -> Pane {
            match self {}
        }
    }

    impl Studio {
        pub(in crate::ui::shell) fn window_pane(&self, _app: &App) -> Option<WindowPane> {
            None
        }

        pub(in crate::ui::shell) fn window_pane_now(&self, pane: WindowPane) -> WindowPane {
            pane
        }

        pub(in crate::ui::shell) fn turn_console(&mut self, pane: WindowPane) {
            match pane {}
        }

        pub(in crate::ui::shell) fn leave_window_pane(&mut self, pane: WindowPane) {
            match pane {}
        }

        pub(in crate::ui::shell) fn show_window_pane(&mut self, _app: &mut App, _pane: Option<WindowPane>) {}

        pub(in crate::ui::shell) fn window_pane_note(&self, _app: &mut App, pane: WindowPane) -> Option<String> {
            match pane {}
        }

        pub(in crate::ui::shell) fn draw_window_pane(&mut self, _ui: &Ui, _app: &mut App, _gpu: &mut Gpu<'_>, pane: WindowPane, _r: Rect, _actions: &mut Vec<Action>) {
            match pane {}
        }
    }
}
