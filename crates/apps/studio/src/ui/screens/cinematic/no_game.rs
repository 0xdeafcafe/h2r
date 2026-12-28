//! The browser's `game.rs`: no game runs beside a page, which draws the
//! level itself.

use crate::app::App;
use crate::app::packages::NO_PLAY;
use crate::ui::screens::world::page_level;
use crate::ui::shell::{Cell, Cx};

pub(super) const PLAYS: &str = "Space plays it here. The game itself plays it from h2studio.";

/// A page opens only the levels of Halo 2.
pub(super) fn of_another(_: &App) -> bool {
    false
}

pub(super) fn on_level(app: &App) -> bool {
    app.session.is_open()
}

pub(super) fn captured(_: &App) -> bool {
    false
}

pub(super) fn start(cx: &mut Cx<'_, '_>) {
    cx.app.info(NO_PLAY);
}

pub(super) fn cell(_: &App) -> Cell {
    Cell { id: "cine-game", words: "No game".into(), does: NO_PLAY, acts: false }
}

pub(super) fn pressed(_: &mut Cx<'_, '_>) {}

pub(super) fn find_asked(_: &mut Cx<'_, '_>) -> bool {
    false
}

pub(super) fn seen(_: &mut Cx<'_, '_>, _: [f32; 2]) {}

/// The level, in all the room there is. Through a shot it has the shot's
/// lens, and else the visitor's own.
pub(super) fn picture(cx: &mut Cx<'_, '_>) {
    if !cx.app.cinematics.in_shot {
        cx.app.apply_camera_lens();
    }
    page_level(cx);
}

pub(super) fn chooser(_: &mut Cx<'_, '_>) {}
