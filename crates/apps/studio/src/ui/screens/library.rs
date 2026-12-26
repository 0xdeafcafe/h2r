//! The Library pane (docs/apps/studio/design/tags.md, "Library"): the tags
//! of every level or of the open one, and the pieces the World places.

use crate::app::App;
use crate::app::frame::LibraryScope;
use crate::app::shell::Page;
use crate::ui::kit::feedback;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid};
use crate::ui::shell::{Cx, Pane, Place, SharedPane};
use crate::ui::{interact, library};

const SIDES: [(&str, &str); 2] = [("Pieces", "What the World places: scenery, vehicles, weapons, characters"), ("Tags", "Every tag, by folder")];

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
        // Cmd+L is the search of the tags.
        self.pieces &= !cx.app.frame.library.focus;

        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = cx.room;
        ui.set_cursor_screen_pos([x + space::ICON, mid(y, size::PANE_TOOLS, size::TOOL)]);
        if let Some(n) = tabs::switch(ui, "library-side", &SIDES, usize::from(!self.pieces)) {
            self.pieces = n == 0;
        }
        if !self.pieces {
            let left = x + space::ICON + tabs::switch_width(ui, &SIDES) + space::WORD;
            ui.set_cursor_screen_pos([left, mid(y, size::PANE_TOOLS, size::FIELD)]);
            scope(cx, x + w - space::ICON - left);
        }
        end_at(ui, [x, y + size::PANE_TOOLS]);
        if self.pieces {
            pieces(cx, [w, (h - size::PANE_TOOLS).max(1.0)]);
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

/// The pieces are the World's to place: from here, the way there.
fn pieces(cx: &mut Cx<'_, '_>, room: [f32; 2]) {
    if !cx.app.session.is_open() {
        feedback::empty(cx.ui, "library-pieces", Icon::Scenery, "Open a level to see its pieces", "", None, room);
        return;
    }
    let act = Some(("Open the World", "Shows the level, where pieces are placed"));
    if feedback::empty(cx.ui, "library-pieces", Icon::Scenery, "Pieces are placed in the World", "", act, room)
        && let Err(why) = cx.app.open_world()
    {
        cx.app.error(why);
    }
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
