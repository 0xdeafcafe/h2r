//! The Library pane (docs/apps/studio/design/tags.md, "Library"): the tags
//! of every level or of the open one, and the pieces the World places, of
//! Halo 2 or of Halo 1 and Halo 3 (docs/apps/studio/other-games.md). In the
//! browser it lists the open map's tags, or every map's.

use dear_imgui_rs::MouseButton;
#[cfg(feature = "native")]
use h1_store::key::Game;

#[cfg(feature = "native")]
use super::world;
use crate::app::App;
use crate::app::frame::LibraryScope;
use crate::app::shell::Page;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::button::{Tool, ToolHit};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::feedback;
use crate::ui::kit::field;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
#[cfg(feature = "native")]
use crate::ui::reference;
use crate::ui::shell::{Cx, Pane, Place, SharedPane};
use crate::ui::{interact, library, tag_explorer};

const SIDES: [(&str, &str); 3] = [
    ("Pieces", "What the World places: scenery, vehicles, weapons, characters"),
    ("Objects", "Weapons, vehicles, characters and their parts"),
    ("Tags", "Every tag, by folder or class"),
];

/// Other discs that can supply pieces.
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
    pieces: bool,
    /// The words in the pieces' search.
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

    /// Every page has it.
    fn beside(&self, _: &App, _: Page) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        interact::panel(ui, interact::Panel::Library);
        cx.studio.library.leave_tags();
        cx.app.frame.library.inside = cx.focused;
        let find = interact::find_asked(interact::Panel::Library);
        let place = std::mem::take(&mut cx.app.world.pieces_asked);
        #[cfg(feature = "native")]
        if place && (cx.app.world.browse_structures || cx.app.structure_shelf.picked.is_some()) {
            self.game = None;
            self.find.clear();
            cx.app.frame.library.focus = false;
            cx.studio.pieces.this_level = false;
        }
        let asked = cx.app.frame.library.focus;
        if find || asked || place {
            self.larger = false;
        }
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        if self.larger {
            dock.gap(space::WORD).top(size::BUTTON, |back| {
                if crate::ui::kit::button::Button::new("larger-back", "Back to Library", "Return to the list").width(back.width()).show(ui) {
                    self.larger = false;
                }
            });
            dock.rest().scroll(ui, "larger-controls", |body| {
                body.inset(Pad::sides(space::WORD, 0.0), |settings| {
                    settings.put(|width| crate::upscale::panel(ui, cx.app, width));
                });
            });
            return;
        }
        self.pieces = (self.pieces || place) && !asked;
        #[cfg(feature = "native")]
        if cx.studio.library.showing_bible() {
            if !find && (asked || place || !reference::ready(cx.app)) {
                cx.studio.library.show_bible(false);
            } else {
                dock.gap(space::WORD).top(size::BUTTON, |back| {
                    if crate::ui::kit::button::Button::new("library-back", "Back to Library", "Return to the list").width(back.width()).show(ui) {
                        cx.studio.library.show_bible(false);
                    }
                });
                dock.fill(|body| cx.studio.library.art_bible(ui, cx.app, body.height()));
                return;
            }
        }

        dock.top(size::PANE_TOOLS, |head| {
            crate::ui::kit::bar::pane_header(ui, head.width(), || self.header(cx, head));
        });
        dock.fill(|body| {
            if self.pieces {
                #[cfg(feature = "native")]
                pieces(cx, &mut self.find, &mut self.game, place || find, body);
                #[cfg(not(feature = "native"))]
                browser_pieces(cx, &mut self.find, place || find, body);
            } else {
                cx.app.frame.library.focus |= find;
                library::pane(ui, cx.app, &mut cx.studio.library, cx.actions, cx.gpu, &mut cx.studio.map_list);
            }
        });
    }
}

impl Library {
    /// The three sides at the left and the filter at the right, the same in
    /// each: going from one to another moves nothing.
    fn header(&mut self, cx: &mut Cx<'_, '_>, head: Area) {
        let ui = cx.ui;
        let on = if self.pieces { 0 } else if cx.app.frame.tags_home.objects { 1 } else { 2 };
        cx.studio.library.objects_shown = on == 1;
        let strip = head.pad(Pad::sides(crate::ui::kit::bar::PANE_INSET, 0.0));
        let mut dock = Dock::new(ui, strip.stick(Stick::Centre, [strip.width(), size::TOOL]));
        let filter = dock.cut(Edge::Right, Len::Is(size::PANE_MENU));
        let sides = dock.rest();
        let sides = sides.stick(Stick::Centre, [sides.width(), size::field()]);
        let picked = sides.draw(ui, |area| {
            if tabs::switch_width(ui, &SIDES) <= area.width() {
                return tabs::switch(ui, "library-side", &SIDES, on);
            }
            let mut picked = None;
            let tip = Tip::new("Library", "Choose pieces, objects or tags");
            Combo::new("library-side", tip, SIDES[on].0, area.width()).bar().list(ui, || {
                for (n, (name, does)) in SIDES.iter().enumerate() {
                    if MenuRow::from_label(&format!("{name}###library-side-{n}")).does(does).radio(n == on).show(ui) {
                        picked = Some(n);
                    }
                }
            });
            picked
        }).flatten();
        if let Some(n) = picked {
            self.pieces = n == 0;
            if !self.pieces {
                cx.studio.library.choose_objects(cx.app, n == 1);
            }
        }
        filter.draw(ui, |_| self.filter(cx, on));
    }

    /// The filter and its menu: whose things are listed, then what is left
    /// out of them, then what else the Library has.
    fn filter(&mut self, cx: &mut Cx<'_, '_>, on: usize) {
        const FILTERS: &str = "##library-filters";
        let ui = cx.ui;
        let does = ["Which level or game the pieces are from", "Which level the objects are from", "Which level, which classes and how they are arranged"][on];
        let narrowed = match on {
            0 => self.from_elsewhere(cx),
            1 => false,
            _ => library::narrowed(cx.app, &cx.studio.library),
        };
        if let Some(hit) = Tool::new("library-filter", Icon::Filter, "What the list shows", does).switch(narrowed).more().answer(ui) {
            menu::open_below(ui, FILTERS, hit == ToolHit::More && ui.is_mouse_down(MouseButton::Left));
        }
        if on == 2 && library::levels_open(ui, cx.app, &mut cx.studio.library) {
            return;
        }
        let Some(_menu) = menu::popup(ui, FILTERS) else { return };
        match on {
            0 => self.piece_rows(cx),
            1 => object_rows(cx),
            _ => {
                scope_rows(cx);
                menu::rule(ui);
                library::filter_rows(ui, cx.app, &mut cx.studio.library, cx.actions);
                menu::rule(ui);
            }
        }
        self.extras(cx);
    }

    /// The pieces are not those of every Halo 2 level.
    #[cfg(feature = "native")]
    fn from_elsewhere(&self, cx: &Cx<'_, '_>) -> bool {
        self.game.is_some() || cx.studio.pieces.this_level
    }

    #[cfg(not(feature = "native"))]
    fn from_elsewhere(&self, _: &Cx<'_, '_>) -> bool {
        false
    }

    /// The filter's rows for whose pieces are listed.
    #[cfg(feature = "native")]
    fn piece_rows(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !cx.app.session.is_open() {
            cx.studio.pieces.this_level = false;
        }
        let here = cx.studio.pieces.this_level;
        menu::group(ui, "Pieces of");
        for (id, name, local) in [("library-game-0", "All levels", false), ("library-game-here", "This level", true)] {
            let off = (local && !cx.app.session.is_open()).then_some("Open a level first");
            if MenuRow::new(id, name).radio(self.game.is_none() && here == local).off(off)
                .does(if local { "Pieces used in the open level" } else { "Pieces from all Halo 2 levels" }).show(ui)
            {
                self.game = None;
                cx.studio.pieces.this_level = local;
            }
        }
        for (n, game) in OTHERS.into_iter().enumerate() {
            if MenuRow::new(&format!("library-game-{}", n + 1), game.label())
                .radio(self.game == Some(game)).does("Pieces from this game's disc").show(ui)
            {
                self.game = Some(game);
            }
        }
        menu::rule(ui);
    }

    /// The browser has the open map's pieces only.
    #[cfg(not(feature = "native"))]
    fn piece_rows(&mut self, _: &mut Cx<'_, '_>) {}

    fn extras(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        #[cfg(feature = "native")]
        if reference::ready(cx.app) && MenuRow::new("library-art", "Art").icon(Icon::Reference)
            .does("Browse reference cards and articles").show(ui) {
            cx.studio.library.show_bible(true);
        }
        if MenuRow::new("larger-pictures", "Larger pictures").icon(Icon::Picture)
            .does("Make larger textures on this computer").show(ui) {
            self.larger = true;
        }
    }
}

/// The browser can place a new entry of any kind offered by the Place tool.
/// Its palette of disc tags lives in Objects.
#[cfg(not(feature = "native"))]
fn browser_pieces(cx: &mut Cx<'_, '_>, find: &mut String, focus: bool, body: Area) {
    use crate::app::world_tool::{WorldTool, block_piece};
    use crate::ui::kit::row::Row;
    let ui = cx.ui;
    let mut dock = Dock::new(ui, body);
    dock.search(|bar| {
        if focus { ui.set_keyboard_focus_here(); }
        field::search(ui, "library-pieces-find", Tip::new("Find a piece", "Searches what Place can add"), &tag_explorer::hint("Search pieces"), find, bar.width());
    });
    if !cx.app.session.is_open() {
        dock.fill(|body| feedback::empty(ui, "library-pieces", Icon::Scenery, "Open a level to see its pieces", "", None, body.size()));
        return;
    }
    let text = find.trim().to_lowercase();
    dock.rest().scroll(ui, "##library-pieces-list", |list| list.put(|_| {
        for (kind, words) in crate::viewport::tools::PLACEABLE {
            if !words.to_lowercase().contains(&text) { continue }
            let piece = block_piece(kind);
            let take = Row::new(&format!("library-piece-{}", kind.name()), words).list().icon(Icon::Crate)
                .selected(cx.app.world.piece.as_ref() == Some(&piece), cx.focused)
                .does("Place one where you click in the level").off(cx.app.session.add_refusal(kind)).show(ui);
            if take.clicked || take.opened {
                match cx.app.open_page("world").and_then(|_| cx.app.take_world_tool(WorldTool::Place)) {
                    Ok(()) => cx.app.world.piece = Some(piece),
                    Err(why) => cx.app.error(why),
                }
            }
        }
    }));
}

/// The filter's rows for whose tags are listed.
fn scope_rows(cx: &mut Cx<'_, '_>) {
    let now = cx.app.library_scope();
    menu::group(cx.ui, "Tags of");
    for (n, &(scope, words)) in scopes(cx.app.session.is_open()).iter().enumerate() {
        if MenuRow::new(&format!("library-scope-{n}"), words).radio(scope == now).does(scope_does(scope)).show(cx.ui) {
            cx.app.set_library_scope(scope);
        }
    }
}

/// The filter's rows for whose objects are listed.
fn object_rows(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    menu::group(ui, "Objects of");
    for (id, name, does, scope) in [
        ("all", "All levels", "The objects of every level and their parts", LibraryScope::Everything),
        ("level", "This level", "The objects of the open level and their parts", LibraryScope::Scenario),
    ] {
        let off = (scope == LibraryScope::Scenario && !cx.app.session.is_open()).then_some("Open a level first");
        if MenuRow::new(&format!("library-objects-{id}"), name).radio(cx.app.library_scope() == scope).does(does).off(off).show(ui) {
            cx.app.set_library_scope(scope);
        }
    }
    menu::rule(ui);
}

fn scope_does(scope: LibraryScope) -> &'static str {
    match scope {
        LibraryScope::Everything => "The tags of every level",
        LibraryScope::Scenario => "The tags of the open level",
        LibraryScope::Changed => "The tags you changed",
        LibraryScope::Favourites => "The tags you marked",
    }
}

/// What Place can put down, under a search of its own. `ask` puts the
/// keyboard in it.
#[cfg(feature = "native")]
fn pieces(cx: &mut Cx<'_, '_>, find: &mut String, game: &mut Option<Game>, ask: bool, body: Area) {
    let ui = cx.ui;
    let tip = Tip::new("Find a piece", "Lists only the pieces with these words in their name, their tag or what they are");
    let mut dock = Dock::new(ui, body);
    dock.search(|bar| {
        if ask {
            ui.set_keyboard_focus_here();
        }
        let structures = game.is_none() && (cx.app.world.browse_structures || cx.app.structure_shelf.picked.is_some());
        let search = match *game {
            Some(game) => format!("Search {}", game.label()),
            None if structures => "Search structures".to_owned(),
            None if cx.studio.pieces.this_level => "Search this level".to_owned(),
            None => "Search all levels".to_owned(),
        };
        field::search(ui, "library-pieces-find", tip, &tag_explorer::hint(&search), find, bar.width());
    });
    if !cx.app.session.is_open() {
        dock.fill(|body| feedback::empty(ui, "library-pieces", Icon::Scenery, "Open a level to see its pieces", "", None, body.size()));
        return;
    }
    dock.rest().scroll(ui, "##library-pieces-list", |list| list.put(|_| {
        match *game {
            None => world::pieces::draw(cx, find),
            Some(other) => world::other_games::draw(cx, find, other),
        }
        if let Some(other) = world::other_games::elsewhere(cx, find, *game) {
            *game = Some(other);
        }
    }));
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
