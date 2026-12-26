//! `chrome` in the browser build (docs/apps/studio-web/viewport-desk.md,
//! "The shell"): what the frame leaves for the status bar, and the bar. The
//! rows over a screen are the page's own menu bar there (`web/shell.rs`),
//! since the native ones are made of documents the browser does not have.

use dear_imgui_rs::{StyleVar, Ui, WindowFlags};

use super::{FLAGS, Status};
use crate::ui::Studio;
use crate::ui::frame::{Rect, pinned};
use crate::ui::kit::bar::{self, Mode};
use crate::ui::kit::tokens::size;

/// How tall the status bar is.
pub(in crate::ui) const FOOT: f32 = size::STATUS;

/// What the frame keeps between frames.
#[derive(Default)]
pub(crate) struct Chrome {
    /// The status line of the screen in front, and the cell of it pressed.
    pub(super) said: Status,
    pub(super) pressed: Option<&'static str>,
}

impl Studio {
    /// Draw the status bar over `r`, [`FOOT`] tall.
    pub(in crate::ui) fn status_bar(&mut self, ui: &Ui, r: Rect) {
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
}
