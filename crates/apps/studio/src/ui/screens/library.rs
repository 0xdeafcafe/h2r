//! The Library pane (docs/apps/studio/design/tags.md, "Library"): the tags
//! of every level or of the open one, and the pieces the World places, of
//! Halo 2 or of Halo 1 and Halo 3 (docs/apps/studio/other-games.md). In the
//! browser it lists the open map's tags, or every map's.

#[cfg(feature = "native")]
use h1_store::key::Game;

#[cfg(feature = "native")]
use super::world;
use crate::app::App;
use crate::app::frame::LibraryScope;
use crate::app::shell::Page;
use crate::ui::kit::bar;
#[cfg(feature = "native")]
use crate::ui::kit::feedback;
#[cfg(feature = "native")]
use crate::ui::kit::field;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
#[cfg(feature = "native")]
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
#[cfg(feature = "native")]
use crate::ui::kit::touch::{scroll, tight};
#[cfg(feature = "native")]
use crate::ui::reference;
use crate::ui::shell::{Cx, Pane, Place, SharedPane};
use crate::ui::{interact, library};

#[cfg(feature = "native")]
const SIDES: [(&str, &str); 3] = [
    ("Pieces", "What the World places: scenery, vehicles, weapons, characters"),
    ("Tags", "Every tag, by folder"),
    ("Art", "The art bible: reference cards and articles"),
];

/// The games whose pieces are listed. The first is Halo 2.
#[cfg(feature = "native")]
const GAMES: [&str; 3] = ["Halo 2", Game::Halo1.label(), Game::Halo3.label()];
#[cfg(feature = "native")]
const OTHERS: [Game; 2] = [Game::Halo1, Game::Halo3];

/// What the list is narrowed to. The open level comes last: with none
/// open it is not offered.
#[cfg(feature = "native")]
const SCOPES: [(LibraryScope, &str); 4] = [
    (LibraryScope::Everything, "All levels"),
    (LibraryScope::Changed, "Changed"),
    (LibraryScope::Favourites, "Favourites"),
    (LibraryScope::Scenario, "This level"),
];

/// The browser reads a map's tags before its level, and marks none.
#[cfg(not(feature = "native"))]
const SCOPES: [(LibraryScope, &str); 3] = [(LibraryScope::Scenario, "This map"), (LibraryScope::Everything, "All levels"), (LibraryScope::Changed, "Changed")];

#[derive(Default)]
pub(super) struct Library {
    larger: bool,
    /// Pieces are in front, not the tags.
    #[cfg(feature = "native")]
    pieces: bool,
    /// The words in the pieces' search.
    #[cfg(feature = "native")]
    find: String,
    /// The game whose pieces are listed. None for Halo 2.
    #[cfg(feature = "native")]
    game: Option<Game>,
}

/// The scopes there are now.
fn scopes(level: bool) -> &'static [(LibraryScope, &'static str)] {
    &SCOPES[..SCOPES.len() - usize::from(cfg!(feature = "native") && !level)]
}

impl SharedPane for Library {
    fn pane(&self) -> Pane {
        Pane::new("library", "Library", Icon::Folder, Place::Left).size(size::LEFT.0).key(Bound::Own("Cmd+L"))
    }

    /// Home and the pages that open no tags have it while it is
    /// asked for there: Command and L, a tag that wants its place shown.
    fn beside(&self, app: &App, page: Page) -> bool {
        match page {
            Page::Link(link) => link.library_beside() || app.frame.library.asked,
            _ => true,
        }
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        interact::panel(ui, interact::Panel::Library);
        cx.studio.library.leave_tags();
        cx.app.frame.library.inside = cx.focused;
        let find = interact::find_asked(interact::Panel::Library);
        if find || cx.app.frame.library.focus || cx.app.world.pieces_asked { self.larger = false; }
        let (words, help) = if self.larger { ("Back to Library", "Show the list of tags and pieces") }
            else { ("Larger pictures", "Make larger textures on this computer") };
        if crate::ui::kit::button::Button::new("larger-pictures", words, help).width(cx.room[0]).show(ui) {
            self.larger = !self.larger;
        }
        let height = (cx.room[1] - size::BUTTON - space::WORD).max(1.0);
        if self.larger {
            crate::ui::kit::touch::scroll(ui, "larger-controls", [cx.room[0], height], || {
                crate::upscale::panel(ui, cx.app, (cx.room[0] - 2.0 * space::WORD - size::ICON).max(1.0));
            });
            return;
        }
        let old_height = std::mem::replace(&mut cx.room[1], height);
        #[cfg(feature = "native")]
        self.sides(cx, find);
        // The browser lists no pieces: Place has its new entries, and a tag
        // here is dragged into the picture.
        #[cfg(not(feature = "native"))]
        {
            cx.app.world.pieces_asked = false;
            cx.app.frame.library.focus |= find;
            let w = cx.room[0];
            let choice = w - 2.0 * space::ICON;
            bar::pane_tools(ui, w, choice, |end| {
                if end == bar::End::Right {
                    scope(cx, choice);
                }
            });
            library::pane(ui, cx.app, &mut cx.studio.library, cx.actions);
        }
        cx.room[1] = old_height;
    }
}

#[cfg(feature = "native")]
impl Library {
    /// The pieces, the tags, or the art bible where there is one. `find`
    /// puts the keyboard in the search of the one in front.
    fn sides(&mut self, cx: &mut Cx<'_, '_>, find: bool) {
        let ui = cx.ui;
        // Place asks for the pieces; Cmd+L is the search of the tags.
        let place = std::mem::take(&mut cx.app.world.pieces_asked);
        let tags = cx.app.frame.library.focus;
        let art = reference::ready(cx.app);
        self.pieces = (self.pieces || place) && !tags;
        if self.pieces || tags || !art {
            cx.studio.library.show_bible(false);
        }

        let [w, h] = cx.room;
        let sides = &SIDES[..if art { 3 } else { 2 }];
        let mut on = match (self.pieces, cx.studio.library.showing_bible()) {
            (true, _) => 0,
            (_, false) => 1,
            (_, true) => 2,
        };
        const CHOICE_WIDTH: f32 = 96.0;
        let choice = CHOICE_WIDTH.min((w - 2.0 * space::ICON - space::WORD - tabs::switch_width(ui, sides)).max(size::TOOL));
        bar::pane_tools(ui, w, choice, |end| match end {
            bar::End::Left => {
                if let Some(n) = tabs::switch(ui, "library-side", sides, on) {
                    self.pieces = n == 0;
                    cx.studio.library.show_bible(n == 2);
                    on = n;
                }
            }
            bar::End::Right => match on {
                0 => game(cx, &mut self.game, choice),
                1 => scope(cx, choice),
                _ => {}
            },
        });
        let room = [w, (h - size::PANE_TOOLS).max(1.0)];
        if on == 0 {
            pieces(cx, &mut self.find, &mut self.game, place || find, room);
            return;
        }
        cx.app.frame.library.focus |= find;
        if on == 2 {
            cx.studio.library.art_bible(ui, cx.app, room[1]);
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
    if let Some(n) = Combo::new("library-scope", tip, words[on], width).bar().choose(cx.ui, &words, on) {
        cx.app.set_library_scope(scopes[n].0);
    }
}

/// Which game's pieces are listed.
#[cfg(feature = "native")]
fn game(cx: &mut Cx<'_, '_>, game: &mut Option<Game>, width: f32) {
    let on = game.and_then(|g| OTHERS.iter().position(|o| *o == g)).map_or(0, |n| n + 1);
    let tip = Tip::new("Pieces of", "Lists what Halo 2 has, or what Halo 1 and Halo 3 have on your own discs");
    if let Some(n) = Combo::new("library-game", tip, GAMES[on], width).bar().choose(cx.ui, &GAMES, on) {
        *game = n.checked_sub(1).and_then(|n| OTHERS.get(n)).copied();
    }
}

/// What Place can put down, under a search of its own. `ask` puts the
/// keyboard in it.
#[cfg(feature = "native")]
fn pieces(cx: &mut Cx<'_, '_>, find: &mut String, game: &mut Option<Game>, ask: bool, room: [f32; 2]) {
    let ui = cx.ui;
    if !cx.app.session.is_open() {
        feedback::empty(ui, "library-pieces", Icon::Scenery, "Open a level to see its pieces", "", None, room);
        return;
    }
    let tip = Tip::new("Find a piece", "Lists only the pieces with these words in their name, their tag or what they are");
    tight(ui, || {
        if ask {
            ui.set_keyboard_focus_here();
        }
        field::search(ui, "library-pieces-find", tip, "Find a piece", find, room[0]);
    });
    scroll(ui, "##library-pieces-list", [room[0], (room[1] - size::SEARCH).max(1.0)], || {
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
