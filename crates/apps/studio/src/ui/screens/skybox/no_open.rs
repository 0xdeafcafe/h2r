//! The window with the game's skies, which the page does not have: a sky is
//! taken from a level of the disc, and the page is never sent a whole one.
//! What would open it is off, and says so.

use std::sync::Arc;

use crate::app::App;
use crate::app::sky_scene::NO_DISC;
use crate::app::sky_shelf::Looked;
use crate::ui::shell::Cx;

/// Why nothing opens the window.
pub(super) const OFF: Option<&str> = Some(NO_DISC);

#[derive(Default)]
pub(super) struct Open {
    asked: bool,
}

impl Open {
    pub(super) fn ask(&mut self) {
        self.asked = true;
    }

    pub(super) fn wears(&self, _app: &App) -> Option<Arc<Looked>> {
        None
    }

    /// Answers the window's key.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        if std::mem::take(&mut self.asked) {
            cx.app.info(NO_DISC);
        }
    }
}
