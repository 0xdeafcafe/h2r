//! The World while the game plays in the page
//! (docs/apps/studio-web/web-play.md, "The picture"): the game's own picture
//! where the level's is. Through the Spartan's eyes it is all there is, and a
//! press gives him the keys; from the free camera the tools stay over it.

use dear_imgui_rs::TextureId;

use super::{Cell, Cx};
use crate::app::App;
use crate::play::game::{CAPTURED, View, eye_of};

pub(super) fn by_the_spartan(app: &App) -> bool {
    app.pairing.game.shows() && app.pairing.game.view() == View::Spartan
}

/// The room's size in pixels, which the game draws: nothing is stretched.
fn pixels(cx: &Cx<'_, '_>) -> [f32; 2] {
    let scale = cx.ui.io().display_framebuffer_scale();
    [(cx.room[0] * scale[0]).max(1.0), (cx.room[1] * scale[1]).max(1.0)]
}

/// The game as the Spartan sees it, in all the room there is. False when the
/// level is to be drawn.
pub(super) fn draw(cx: &mut Cx<'_, '_>) -> bool {
    let [w, h] = pixels(cx);
    let pairing = &mut cx.app.pairing;
    pairing.game_in_view = true;
    pairing.game.room([w as u32, h as u32]);
    if !by_the_spartan(cx.app) {
        return false;
    }
    // The first frame comes with the word that the game has started.
    let Some(picture) = cx.app.pairing.game_picture else { return false };
    cx.ui.image(picture.texture, cx.room);
    if cx.ui.is_item_clicked() {
        cx.app.pairing.game.focus(true);
    }
    true
}

/// The game's picture from the editor's own camera, which it follows.
pub(super) fn picture(cx: &mut Cx<'_, '_>) -> Option<TextureId> {
    if !cx.app.pairing.game.shows() {
        return None;
    }
    let [w, h] = pixels(cx);
    if let Some(eye) = eye_of(cx.app, w / h) {
        cx.app.pairing.game.look(eye, cx.ui.time());
    }
    cx.app.pairing.game_picture.map(|picture| picture.texture)
}

pub(super) fn hint(app: &App) -> &'static str {
    if app.pairing.game.focused() {
        CAPTURED
    } else {
        "Click the picture to play. F6 pauses, and Shift+F5 stops"
    }
}

/// What the status bar says of the game.
pub(super) fn cells(app: &App) -> Vec<Cell> {
    let game = &app.pairing.game;
    if !game.shows() {
        return Vec::new();
    }
    let words = if game.paused() { "Paused" } else { "Playing" };
    let mut cells = vec![Cell { id: "world-game", words: words.to_owned(), does: "The game plays in this page, on this computer", acts: false }];
    if let Some(picture) = app.pairing.game_picture {
        let does = "How many pictures of the game come in a second";
        cells.push(Cell { id: "world-game-fps", words: format!("{:.0} fps", picture.fps), does, acts: false });
    }
    cells
}
