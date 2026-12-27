//! The Library pane (docs/apps/studio/design/tags.md, "Library"): the tags
//! of every level or of the open one, and the pieces the World places, of
//! Halo 2 or of Halo 1 and Halo 3 (docs/apps/studio/other-games.md).

use h1_store::key::Game;

use super::world;
use crate::app::App;
use crate::app::frame::LibraryScope;
use crate::app::shell::Page;
use crate::ui::kit::feedback;
use crate::ui::kit::field::{self, Combo};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid, scroll};
use crate::ui::shell::{Cx, Pane, Place, SharedPane};
use crate::ui::{interact, library};

const SIDES: [(&str, &str); 2] = [("Pieces", "What the World places: scenery, vehicles, weapons, characters"), ("Tags", "Every tag, by folder")];

/// The games whose pieces are listed. The first is Halo 2.
const GAMES: [&str; 3] = ["Halo 2", Game::Halo1.label(), Game::Halo3.label()];
const OTHERS: [Game; 2] = [Game::Halo1, Game::Halo3];

/// What the list is narrowed to. The open level comes last: with none
/// open it is not offered.
const SCOPES: [(LibraryScope, &str); 4] = [
    (LibraryScope::Everything, "All levels"),
    (LibraryScope::Changed, "Changed"),
    (LibraryScope::Favourites, "Favourites"),
    (LibraryScope::Scenario, "This level"),
];

#[derive(Default)]
pub(super) struct Library {
    /// Pieces are in front, not the tags.
    pieces: bool,
    /// The words in the pieces' search.
    find: String,
    /// The game whose pieces are listed. None for Halo 2.
    game: Option<Game>,
}

/// The scopes there are now.
fn scopes(level: bool) -> &'static [(LibraryScope, &'static str)] {
    &SCOPES[..SCOPES.len() - usize::from(!level)]
}

impl SharedPane for Library {
    fn pane(&self) -> Pane {
        Pane::new("library", "Library", Icon::Folder, Place::Left).size(size::LEFT.0).key(Bound::Own("Cmd+L"))
    }

    fn beside(&self, _app: &App, page: Page) -> bool {
        !matches!(page, Page::Link(_))
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        interact::panel(ui, interact::Panel::Library);
        cx.app.frame.library.inside = cx.focused;
        if interact::find_asked(interact::Panel::Library) {
            cx.app.frame.library.focus = true;
        }
        // Place asks for the pieces; Cmd+L is the search of the tags.
        let place = std::mem::take(&mut cx.app.world.pieces_asked);
        self.pieces = (self.pieces || place) && !cx.app.frame.library.focus;

        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = cx.room;
        ui.set_cursor_screen_pos([x + space::ICON, mid(y, size::PANE_TOOLS, size::TOOL)]);
        if let Some(n) = tabs::switch(ui, "library-side", &SIDES, usize::from(!self.pieces)) {
            self.pieces = n == 0;
        }
        let left = x + space::ICON + tabs::switch_width(ui, &SIDES) + space::WORD;
        ui.set_cursor_screen_pos([left, mid(y, size::PANE_TOOLS, size::FIELD)]);
        let width = x + w - space::ICON - left;
        if self.pieces {
            game(cx, &mut self.game, width);
        } else {
            scope(cx, width);
        }
        end_at(ui, [x, y + size::PANE_TOOLS]);
        if self.pieces {
            pieces(cx, &mut self.find, &mut self.game, place, [w, (h - size::PANE_TOOLS).max(1.0)]);
        } else {
            library::pane(ui, cx.app, &mut cx.studio.library, cx.actions);
        }
    }
}

/// Which tags are listed.
fn scope(cx: &mut Cx<'_, '_>, width: f32) {
    let scopes = scopes(cx.app.session.is_open());
    let words: Vec<&str> = scopes.iter().map(|(_, words)| *words).collect();
    let now = cx.app.library_scope();
    let on = scopes.iter().position(|(scope, _)| *scope == now).unwrap_or(0);
    let tip = Tip::new("Tags of", "Lists the tags of every level, of the open one, those you changed or those you marked");
    if let Some(n) = Combo::new("library-scope", tip, words[on], width).choose(cx.ui, &words, on) {
        cx.app.set_library_scope(scopes[n].0);
    }
}

/// Which game's pieces are listed.
fn game(cx: &mut Cx<'_, '_>, game: &mut Option<Game>, width: f32) {
    let on = game.and_then(|g| OTHERS.iter().position(|o| *o == g)).map_or(0, |n| n + 1);
    let tip = Tip::new("Pieces of", "Lists what Halo 2 has, or what Halo 1 and Halo 3 have on your own discs");
    if let Some(n) = Combo::new("library-game", tip, GAMES[on], width).choose(cx.ui, &GAMES, on) {
        *game = n.checked_sub(1).and_then(|n| OTHERS.get(n)).copied();
    }
}

/// What Place can put down, under a search of its own. `ask` puts the
/// keyboard in it.
fn pieces(cx: &mut Cx<'_, '_>, find: &mut String, game: &mut Option<Game>, ask: bool, room: [f32; 2]) {
    let ui = cx.ui;
    if !cx.app.session.is_open() {
        feedback::empty(ui, "library-pieces", Icon::Scenery, "Open a level to see its pieces", "", None, room);
        return;
    }
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::ICON, y]);
    if ask {
        ui.set_keyboard_focus_here();
    }
    let tip = Tip::new("Find a piece", "Lists only the pieces with these words in their name, their tag or what they are");
    field::search(ui, "library-pieces-find", tip, "Find a piece", find, room[0] - 2.0 * space::ICON);
    let top = y + size::SEARCH + space::ICON;
    end_at(ui, [x, top]);
    scroll(ui, "##library-pieces-list", [room[0], (y + room[1] - top).max(1.0)], || {
        match *game {
            None => world::pieces::draw(cx, find),
            Some(other) => world::other_games::draw(cx, find, other),
        }
        if let Some(other) = world::other_games::elsewhere(cx, find, *game) {
            *game = Some(other);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_level_is_offered_with_a_level_open() {
        let has = |level| scopes(level).iter().any(|(scope, _)| *scope == LibraryScope::Scenario);
        assert!(has(true) && !has(false));
    }
}
