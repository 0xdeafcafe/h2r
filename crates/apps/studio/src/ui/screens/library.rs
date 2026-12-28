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
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::button::Tool;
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
    fn header(&mut self, cx: &mut Cx<'_, '_>, head: Area) {
        let ui = cx.ui;
        let on = if self.pieces { 0 } else if cx.app.frame.tags_home.objects { 1 } else { 2 };
        cx.studio.library.objects_shown = on == 1;
        let strip = head.pad(Pad::sides(crate::ui::kit::bar::PANE_INSET, 0.0));
        #[cfg(feature = "native")]
        if self.pieces && strip.width() >= tabs::switch_width(ui, &[SIDES[0], SIDES[2]]) + space::ICON + size::COMBO_MIN {
            self.piece_header(cx, strip);
            return;
        }
        let mut dock = Dock::new(ui, strip.stick(Stick::Centre, [strip.width(), size::TOOL]));
        let tools = dock.cut(Edge::Right, Len::Is(size::PANE_MENU));
        let levels = (on == 2).then(|| dock.cut(Edge::Right, Len::Is(size::COMBO_MIN)));
        let sides = dock.rest();
        let pair = [SIDES[0], SIDES[2]];
        let full = tabs::switch_width(ui, &SIDES) <= sides.width();
        let compact = on == 2 && !full && tabs::switch_width(ui, &pair) <= sides.width();
        let sides = if compact || full { sides.stick(Stick::Centre, [sides.width(), size::field()]) } else { sides };
        let picked = sides.draw(ui, |area| {
            if compact {
                let ids = ["library-side-0", "library-side-2"];
                return tabs::named(ui, "library-side", &ids, &pair, 1).map(|i| [0, 2][i]);
            }
            if full {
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
        if let Some(levels) = levels {
            levels.draw(ui, |area| scope(cx, area.width()));
        }
        tools.draw(ui, |_| self.options(cx, on, compact));
    }

    #[cfg(feature = "native")]
    fn piece_header(&mut self, cx: &mut Cx<'_, '_>, strip: Area) {
        let ui = cx.ui;
        let mut row = Dock::new(ui, strip.stick(Stick::Centre, [strip.width(), size::field()]));
        let available = strip.width() - tabs::switch_width(ui, &[SIDES[0], SIDES[2]]) - space::icon();
        let levels = row.cut(Edge::Right, Len::Is(available.min(size::EXTRACT_KIND)));
        row.fill(|_| {
            let ids = ["library-side-0", "library-side-2"];
            if tabs::named(ui, "library-side", &ids, &[SIDES[0], SIDES[2]], 0) == Some(1) {
                self.pieces = false;
                cx.studio.library.choose_objects(cx.app, false);
            }
        });
        levels.draw(ui, |area| self.piece_scope(cx, area.width(), true));
    }

    #[cfg(feature = "native")]
    fn piece_scope(&mut self, cx: &mut Cx<'_, '_>, width: f32, more: bool) {
        let ui = cx.ui;
        if !cx.app.session.is_open() {
            cx.studio.pieces.this_level = false;
        }
        let here = cx.studio.pieces.this_level;
        let title = self.game.map_or(if here { "This level" } else { "All levels" }, |game| game.label());
        let tip = Tip::new("Pieces of", "Choose which levels or game to take pieces from");
        Combo::new("library-game", tip, title, width).list(ui, || {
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
            if !more { return }
            menu::rule(ui);
            if MenuRow::from_label("Objects###library-side-1").does(SIDES[1].1).show(ui) {
                self.pieces = false;
                cx.studio.library.choose_objects(cx.app, true);
            }
            menu::sub(ui, "library-more", "Library options", "Art and larger pictures", None, || self.extras(cx));
        });
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>, on: usize, compact: bool) {
        let ui = cx.ui;
        let _menu = if on == 2 {
            library::options(ui, cx.app, &mut cx.studio.library, cx.actions, compact)
        } else {
            const MORE: &str = "##library-more";
            let tip = if on == 1 { "Choose objects from this level or all levels" } else { "More Library tools" };
            if Tool::new("library-more", Icon::Filter, "Library options", tip).more().show(ui) {
                menu::open_below(ui, MORE, false);
            }
            menu::popup(ui, MORE)
        };
        let Some(_menu) = _menu else { return };
        if on == 1 {
            for (id, name, scope) in [
                ("level", "In this level", LibraryScope::Scenario),
                ("all", "All levels", LibraryScope::Everything),
            ] {
                let off = (scope == LibraryScope::Scenario && !cx.app.session.is_open()).then_some("Open a level first");
                if MenuRow::new(&format!("library-objects-{id}"), name).radio(cx.app.library_scope() == scope)
                    .does("Choose where to look for objects and their parts").off(off).show(ui) {
                    cx.app.set_library_scope(scope);
                }
            }
            menu::rule(ui);
        }
        #[cfg(feature = "native")]
        {
            if on == 0 {
                menu::group(ui, "Pieces of");
                self.piece_scope(cx, size::COMBO_MIN, false);
                menu::rule(ui);
            }
        }
        self.extras(cx);
    }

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
    if !cx.app.session.is_open() {
        feedback::empty(ui, "library-pieces", Icon::Scenery, "Open a level to see its pieces", "", None, body.size());
        return;
    }
    let mut dock = Dock::new(ui, body);
    dock.search(|bar| {
        if focus { ui.set_keyboard_focus_here(); }
        field::search(ui, "library-pieces-find", Tip::new("Find a piece", "Searches what Place can add"), &tag_explorer::hint("Search the Library"), find, bar.width());
    });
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

/// Which tags are listed.
fn scope(cx: &mut Cx<'_, '_>, width: f32) {
    let scopes = scopes(cx.app.session.is_open());
    let words: Vec<&str> = scopes.iter().map(|(_, words)| *words).collect();
    let now = cx.app.library_scope();
    let on = scopes.iter().position(|(scope, _)| *scope == now).unwrap_or(0);
    let tip = Tip::new("Tags of", "Lists the tags of every level, of the open one, those you changed or those you marked");
    if let Some(n) = Combo::new("library-scope", tip.note(words[on]), words[on], width).bar().choose(cx.ui, &words, on) {
        cx.app.set_library_scope(scopes[n].0);
    }
}

/// What Place can put down, under a search of its own. `ask` puts the
/// keyboard in it.
#[cfg(feature = "native")]
fn pieces(cx: &mut Cx<'_, '_>, find: &mut String, game: &mut Option<Game>, ask: bool, body: Area) {
    let ui = cx.ui;
    if !cx.app.session.is_open() {
        feedback::empty(ui, "library-pieces", Icon::Scenery, "Open a level to see its pieces", "", None, body.size());
        return;
    }
    let tip = Tip::new("Find a piece", "Lists only the pieces with these words in their name, their tag or what they are");
    let mut dock = Dock::new(ui, body);
    dock.search(|bar| {
        if ask {
            ui.set_keyboard_focus_here();
        }
        let structures = game.is_none() && (cx.app.world.browse_structures || cx.app.structure_shelf.picked.is_some());
        let search = if structures { "Search structures" } else { "Search pieces" };
        field::search(ui, "library-pieces-find", tip, &tag_explorer::hint(search), find, bar.width());
    });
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
