//! What the screen asks of the game and of the window it plays in. A page
//! has neither: `no_game.rs`.

use super::{act, in_game};
use crate::app::dock::{Area, Panel};
use crate::app::{App, CinematicAction};
use crate::play::pair::Request;
use crate::ui::shell::{Cell, Cx};

/// What the status bar says of playing it.
pub(super) const PLAYS: &str = "Space plays it here. \u{2318}Return plays it in the game from this moment.";

/// The level open is of another game: it has rows to read and nothing to
/// play.
pub(super) fn of_another(app: &App) -> bool {
    app.loaded_halo1().is_some() || app.campaign_evolved_view().is_some()
}

/// The page in front shows a level.
pub(super) fn on_level(app: &App) -> bool {
    app.surface().is_map()
}

/// The game has the keyboard and the mouse.
pub(super) fn captured(app: &App) -> bool {
    app.pairing.input.captured()
}

/// Starts it on this level.
pub(super) fn start(cx: &mut Cx<'_, '_>) {
    cx.studio.play.play.request(Request::Play);
}

/// How the game stands, for the status bar.
pub(super) fn cell(app: &App) -> Cell {
    let running = app.cinematic_can_look();
    let (words, does) = if running && in_game(app) {
        ("Stop it in the game", "The game plays this cinematic or stands at a moment of it. Press to put the game back (Esc)")
    } else if running {
        ("Game running", "The game is up: it shows a change at once")
    } else {
        ("Game not running", "Press to start the game on this level")
    };
    Cell { id: "cine-game", words: words.into(), does, acts: !running || in_game(app) }
}

/// That cell was pressed.
pub(super) fn pressed(cx: &mut Cx<'_, '_>) {
    if in_game(cx.app) && cx.app.cinematic_can_look() {
        cx.actions.push(act(CinematicAction::Stop));
    } else {
        start(cx);
    }
}

/// The toolbar's search was asked for.
pub(super) fn find_asked(cx: &mut Cx<'_, '_>) -> bool {
    std::mem::take(&mut cx.studio.more_asked.find)
}

/// Where the screen is, for the agent API's picture of the window.
pub(super) fn seen(cx: &mut Cx<'_, '_>, [x, y]: [f32; 2]) {
    let [w, h] = cx.room;
    cx.app.frame.dock_seen.push((Panel::Cinematics, Area::new(x, y, w, h)));
}

/// The level, in all the room there is.
pub(super) fn picture(cx: &mut Cx<'_, '_>, choosing_template: bool) {
    cx.studio.play.prepare_world(cx.app);
    let shown = cx.studio.take_world_picture(cx.app);
    if choosing_template && !shown.engine && !shown.level {
        // The template chooser owns the middle of the stage. Its rows
        // cover the fallback card and the fallback button's target.
        cx.studio.play.size_world(cx.ui, cx.app);
        cx.studio.viewport.hide_surface();
    } else {
        cx.studio.draw_world_picture(cx.ui, cx.app, cx.gpu, shown, cx.actions);
    }
    if !captured(cx.app) && cx.studio.viewport.modal.is_none() {
        cx.studio.hint = None;
    }
}
