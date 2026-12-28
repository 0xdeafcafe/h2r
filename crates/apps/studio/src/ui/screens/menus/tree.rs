//! The list at the left: every screen and HUD, by where a player meets them
//! (`app::menus::places`). A press shows one large, or opens it where one is
//! open.

use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::StyleVar;

use super::{Rows, fits, full_name, no_disc};
use crate::app::menus::places::Place;
use crate::app::pieces::Front;
use crate::ui::kit::bar;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::hud::huds::{Huds, press};
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

const FIND: &str = "Find a screen or a HUD";
const FIRST_ROWS: usize = 18;

pub(super) struct Tree {
    /// The places folded or opened by hand, by their word.
    open: BTreeMap<&'static str, bool>,
    all: BTreeSet<&'static str>,
    huds: Huds,
    /// The one its place was last opened for.
    seen: Option<Front>,
    /// Bring the one picked into sight.
    reveal: bool,
}

impl Default for Tree {
    fn default() -> Self {
        Self { open: [(Place::MainMenu.key(), true)].into(), all: BTreeSet::new(), huds: Huds::default(), seen: None, reveal: false }
    }
}

fn icon_of(place: Place) -> Icon {
    match place {
        Place::MainMenu => Icon::Flag,
        Place::Lobby => Icon::Players,
        Place::Campaign => Icon::Level,
        Place::Forge => Icon::Tiles,
        Place::InGame => Icon::Controller,
        Place::Hud => Icon::Marquee,
        Place::Parts => Icon::Package,
    }
}

impl Tree {
    /// Another one is picked: its place opens.
    fn follow(&mut self, cx: &Cx<'_, '_>) {
        let on = cx.app.menus_picked();
        if on == self.seen {
            return;
        }
        if let Some(front) = &on {
            self.open.insert(Place::of(front).key(), true);
            self.reveal = true;
        }
        self.seen = on;
    }

    /// `alone` when the page is the HUDs', which opens their place.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, rows: &Rows, alone: bool) {
        self.follow(cx);
        let (ui, room) = (cx.ui, cx.room);
        let mut pane = Dock::new(ui, Area::here(ui, room));
        pane.top(size::PANE_TOOLS, |bar| bar::pane_tools(ui, bar.width(), 0.0, |end| {
            if end == bar::End::Left {
                let wide = (bar.width() - space::FIELD).max(1.0);
                bar::centred(ui, size::SEARCH, || {
                    let tip = Tip::new(FIND, "Shows only those with these words in their name");
                    field::search(ui, "menus-find", tip, FIND, &mut self.huds.typed, wide);
                });
            }
        }));
        pane.rest().scroll(ui, "##menus-tree", |column| column.put(|_| {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            if !cx.app.ui_screens.has_disc() || cx.app.ui_screens.reading() {
                words_in(ui, &no_disc(cx.app));
            }
            let mut shown = 0;
            for place in Place::ALL {
                shown += if place == Place::Hud { self.huds(cx, alone) } else { self.place(cx, rows, place) };
            }
            if shown == 0 {
                self.nothing(cx);
            }
            if let Some(why) = cx.app.ui_screens.ingame_error() {
                let words = format!("The screens a level shows did not read. {why}");
                feedback::message(ui, Level::Warning, &words, ui.content_region_avail()[0]);
            }
        }));
    }

    fn nothing(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let words = format!("Nothing matches \u{201c}{}\u{201d}", self.huds.typed.trim());
        let room = [ui.content_region_avail()[0], 6.0 * size::ROW];
        if feedback::empty(ui, "menus-no-match", Icon::Search, &words, "", Some(("Clear the search", "Lists every screen again")), room) {
            self.huds.typed.clear();
        }
    }

    /// A place's row, and whether what is in it shows: while something is
    /// searched for, always.
    fn head(&mut self, cx: &Cx<'_, '_>, place: Place, count: &str, open: bool) -> bool {
        let seeks = !self.huds.typed.trim().is_empty();
        let kept = self.open.entry(place.key()).or_insert(open);
        let shows = seeks || *kept;
        let (words, does) = place.words();
        let id = format!("menus-place-{}", place.key());
        let hit = Row::new(&id, words).icon(icon_of(place)).note(count).tree(0, Some(shows)).does(does).show(cx.ui);
        if !seeks && (hit.clicked || hit.fold.is_some_and(|to| to != shows)) {
            *kept = !shows;
        }
        shows
    }

    /// The menus of `place`. How many are listed.
    fn place(&mut self, cx: &mut Cx<'_, '_>, rows: &Rows, place: Place) -> usize {
        let ui = cx.ui;
        let Some((_, all)) = rows.iter().find(|(at, _)| *at == place) else { return 0 };
        let shown: Vec<_> = all.iter().filter(|row| fits(&row.name, &self.huds.typed) || fits(&full_name(&row.front), &self.huds.typed)).collect();
        if shown.is_empty() || !self.head(cx, place, &shown.len().to_string(), false) {
            return shown.len();
        }
        let on = cx.app.menus_picked();
        if shown.iter().skip(FIRST_ROWS).any(|row| on.as_ref() == Some(&row.front)) {
            self.all.insert(place.key());
        }
        let more = shown.len() > FIRST_ROWS && self.huds.typed.trim().is_empty();
        let full = self.all.contains(place.key());
        let limit = if more && !full { FIRST_ROWS } else { shown.len() };
        for row in &shown[..limit] {
            let picked = on.as_ref() == Some(&row.front);
            let full = full_name(&row.front);
            let does = if row.changed { "It has changes that are not saved".to_owned() } else { format!("{full}. A double press opens it") };
            let id = format!("menus-pick-{full}");
            let hit = Row::new(&id, &row.name).tree(1, None).icon(Icon::Picture).note(&row.note).changed(row.changed).does(&does).selected(picked, cx.focused).show(ui);
            if picked && std::mem::take(&mut self.reveal) && !ui.is_item_visible() {
                ui.set_scroll_here_y(0.5);
            }
            press(cx, &row.front, hit.clicked, hit.opened);
        }
        if more {
            let id = format!("menus-all-{}", place.key());
            let label = if full { "Show fewer".to_owned() } else { format!("Show all {}", shown.len()) };
            let past = shown.iter().skip(FIRST_ROWS).any(|r| on.as_ref() == Some(&r.front));
            if !past {
                let hit = Row::new(&id, &label).tree(1, None).does("Expand or shorten this group. Search always includes every screen").show(ui);
                if hit.clicked || hit.opened {
                    if full {
                        self.all.remove(place.key());
                    } else {
                        self.all.insert(place.key());
                    }
                }
            }
        }
        shown.len()
    }

    /// The HUDs, which are read once their place is open.
    fn huds(&mut self, cx: &mut Cx<'_, '_>, alone: bool) -> usize {
        if !self.head(cx, Place::Hud, "", alone) {
            // Nothing is read to be counted.
            return 1;
        }
        self.huds.rows(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_menu_is_open_to_begin_with() {
        let tree = Tree::default();
        assert_eq!(tree.open.get(Place::MainMenu.key()), Some(&true));
        assert_eq!(tree.open.len(), 1);
    }
}
