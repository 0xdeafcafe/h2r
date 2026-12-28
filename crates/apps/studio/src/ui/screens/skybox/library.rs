//! The Library: every piece of the game's own skies, and the maker's own
//! meshes, each as a card. A card is dragged into the picture, a double click
//! puts it where it stood in its own sky, and while a piece is being swapped a
//! press takes its place.

use dear_imgui_rs::MouseButton;

use sky_edit::Kind;
use skybox::Sort;

use super::{OWN, SHELF, told};
use crate::app::App;
use crate::app::sky_list::Item;
use crate::app::sky_scene::{Deed, Goes, New};
use crate::app::sky_shelf::{Shelved, piece_name, sort_name};
use crate::app::pools;
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::Button;
use crate::ui::kit::card::{Card, SMALL};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid, scroll};
use crate::ui::kit::{bar, field, tabs};
use crate::ui::shell::Cx;

const SORTS: [Sort; 7] = [Sort::Hills, Sort::Clouds, Sort::Bodies, Sort::Ring, Sort::Built, Sort::Glows, Sort::Domes];
/// What the cards are narrowed to: all, a sort each, and the maker's own.
const KINDS: [(&str, &str); 9] = [
    ("All", "Every piece of every sky on the disc"),
    ("Hills", "Hills, mountains and towns far off"),
    ("Clouds", "Clouds on sheets and by themselves"),
    ("Moons", "Moons and planets"),
    ("Ring", "The ring, whole and broken"),
    ("Built", "Ships, bridges, towers and other things somebody made"),
    ("Glows", "Suns, beams, lightning and stars"),
    ("Backdrops", "What is all round"),
    ("Mine", "Meshes of your own, in this package"),
];
const MINE: usize = 8;
/// Why no mesh is brought in, in the page.
const NO_IMPORT: Option<&str> =
    if cfg!(feature = "native") { None } else { Some("Not in the browser: h2studio checks a mesh as it brings it in. One that is in the package is here") };
/// How wide the search is, and a card.
const FIND_W: f32 = 200.0;
const CARD_W: f32 = 112.0;

#[derive(Default)]
pub(super) struct Library {
    kind: usize,
    typed: String,
    /// The card that was pressed last.
    picked: Option<String>,
    /// The piece whose place a press takes.
    swaps: Option<String>,
}

/// What was asked of a card.
enum Ask {
    Pick(String),
    Add(New),
    Swap(usize),
    Look(String),
}

/// Whether a piece is of `kind` and has `typed` in its name or its level's.
fn fits(piece: &Shelved, map: &str, kind: usize, typed: &str) -> bool {
    let sort = kind == 0 || kind.checked_sub(1).and_then(|n| SORTS.get(n)) == Some(&piece.entry.sort);
    let typed = typed.trim().to_lowercase();
    sort && (piece_name(&piece.entry).to_lowercase().contains(&typed) || map.to_lowercase().contains(&typed))
}

impl Library {
    /// The next piece that is pressed goes in the place of `id`.
    pub(super) fn swap(&mut self, id: &str) {
        self.swaps = Some(id.to_owned());
    }

    pub(super) fn swaps(&self) -> Option<&str> {
        self.swaps.as_deref()
    }

    /// Ends a swap. Whether there was one.
    pub(super) fn stop(&mut self) -> bool {
        self.swaps.take().is_some()
    }

    pub(super) fn hint(&self) -> Option<String> {
        let id = self.swaps.as_ref()?;
        Some(format!("Press the piece that takes the place of the {}. Escape keeps the one there is.", pools::words(id).to_lowercase()))
    }

    /// Puts a piece in the sky and picks it.
    pub(super) fn add(&mut self, app: &mut App, new: New, goes: &Goes) {
        let done = app.sky_do(Deed::Add { new, goes: goes.clone() });
        told(app, done);
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, [w, h]) = (cx.ui, cx.room);
        let [x, y] = ui.cursor_screen_pos();
        let there = |id: &String| matches!(cx.app.level_sky().and_then(|s| s.layer(id)).map(|l| &l.kind), Some(Kind::Piece(_)));
        if self.swaps.as_ref().is_some_and(|id| !there(id)) {
            self.swaps = None;
        }
        // It begins to read when it is first looked at.
        let none = cx.app.sky_shelve().err();
        ui.set_cursor_screen_pos([x + space::ICON, y + space::ICON]);
        bar::action_group_spaced(ui, space::word(), |row| {
            if let Some(kind) = row.item(tabs::switch_width(ui, &KINDS), |ui| tabs::switch(ui, "sky-library-kind", &KINDS, self.kind)) {
                self.kind = kind;
            }
            let shelf = &cx.app.sky_shelf;
            let [read, of] = shelf.read;
            if shelf.is_reading() {
                let said = format!("Reading the skies: {read} of {of}");
                row.item(ui.calc_text_size(&said)[0], |ui| bar::said(ui, &said));
            } else if !shelf.trouble.is_empty() {
                let does = shelf.trouble.join("\n");
                let words = if shelf.trouble.len() == 1 { "One sky did not read".to_owned() } else { format!("{} skies did not read", shelf.trouble.len()) };
                let press = row.show(Button::new("sky-library-trouble", &words, &does));
                if press {
                    cx.app.sky_shelf.trouble.clone().into_iter().for_each(|why| cx.app.info(why));
                }
            }
        });
        let count = cx.app.sky_shelf.pieces.len();
        let hint = format!("Search {count} pieces");
        ui.set_cursor_screen_pos([x + (w - FIND_W - space::ICON).max(0.0), y + space::ICON + mid(0.0, size::TOOL, size::SEARCH)]);
        let tip = Tip::new("Search the pieces", "Shows only what has this in its name or its level's");
        field::search(ui, "sky-library-find", tip, &hint, &mut self.typed, FIND_W);
        let top = y + size::TOOL + 2.0 * space::ICON;
        ui.set_cursor_screen_pos([x, top]);
        let room = [w, (y + h - top).max(1.0)];
        if let Some(why) = none.filter(|_| self.kind != MINE) {
            feedback::empty(ui, "sky-library-none", Icon::Mesh, "The pieces of the game's skies", &why, None, room);
            end_at(ui, [x, y + h]);
            return;
        }
        let mut asked = None;
        scroll(ui, "##sky-library", room, || {
            asked = if self.kind == MINE { self.mine(cx) } else { self.cards(cx, room) };
        });
        end_at(ui, [x, y + h]);
        match asked {
            None => {}
            Some(Ask::Pick(key)) => self.picked = Some(key),
            Some(Ask::Add(new)) => self.add(cx.app, new, &Goes::default()),
            Some(Ask::Look(map)) => cx.app.sky_shelf.open = Some(map),
            Some(Ask::Swap(n)) => {
                let cut = cx.app.sky_shelf.pieces.get(n).map(|p| p.entry.cut.clone());
                let picked = cx.app.sky_picked().lead().and_then(Item::layer).map(str::to_owned);
                if let (Some(id), Some(cut)) = (self.swaps.take().or(picked), cut) {
                    let done = cx.app.sky_do(Deed::Swap { id, cut });
                    told(cx.app, done);
                }
            }
        }
    }

    fn cards(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) -> Option<Ask> {
        let ui = cx.ui;
        let found: Vec<(usize, String)> = (cx.app.sky_shelf.pieces.iter().enumerate())
            .map(|(n, piece)| (n, cx.app.name_of_map(&piece.entry.cut.map)))
            .filter(|(n, map)| fits(&cx.app.sky_shelf.pieces[*n], map, self.kind, &self.typed))
            .collect();
        if found.is_empty() {
            let (words, hint) = if cx.app.sky_shelf.is_reading() {
                ("None yet", "The levels of the disc are being read")
            } else {
                ("No piece is like that", "Take a letter out of the search, or look at another kind")
            };
            feedback::empty(ui, "sky-library-empty", Icon::Mesh, words, hint, None, room);
            return None;
        }
        // One that takes another's place has to have one to take.
        let place = cx.app.sky_picked().lead().and_then(Item::layer);
        let place = place.is_some_and(|id| matches!(cx.app.level_sky().and_then(|s| s.layer(id)).map(|l| &l.kind), Some(Kind::Piece(_))));
        let [x, y] = ui.cursor_screen_pos();
        let across = cards_across(room[0]);
        let mut asked = None;
        let view = ui.window_pos()[1];
        for (at, (n, map)) in found.iter().enumerate() {
            let [left, top] = slot([x, y], at, across);
            if top > view + room[1] || top + SMALL[1] < view {
                continue;
            }
            let piece = cx.app.sky_shelf.pieces[*n].clone();
            let picture = piece.tile.as_ref().and_then(|tile| cx.studio.map_list.picture(cx.gpu, &format!("sky-tile-{n}#"), tile));
            let name = piece_name(&piece.entry);
            let faces = piece.entry.triangles;
            let does = format!(
                "{}, from {map}. {faces} {}. {}",
                sort_name(piece.entry.sort),
                if faces == 1 { "triangle" } else { "triangles" },
                if self.swaps.is_some() { "A press puts it in the place of the one that is picked" } else { "Drag it into the picture, or double click to put it where it stands in its own sky" }
            );
            ui.set_cursor_screen_pos([left, top]);
            let id = format!("sky-piece-{n}");
            let key = n.to_string();
            let tip = Tip::new(&name, &does).picture(picture);
            let on = Card { id: &id, tip, note: map, picture, icon: Icon::Mesh, selected: self.picked.as_ref() == Some(&key), off: None }.small(ui, CARD_W, "");
            drag::carry(ui, &on, || Carried { what: Cargo::Entry { of: SHELF.into(), key: key.clone() }, name: name.clone(), icon: Icon::Mesh, picture, count: 1 });
            let new = || New::Game(piece.entry.cut.clone());
            if on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) && self.swaps.is_none() {
                asked = Some(Ask::Add(new()));
            } else if on.clicked {
                asked = asked.or(Some(if self.swaps.is_some() { Ask::Swap(*n) } else { Ask::Pick(key.clone()) }));
            }
            if let Some(_menu) = menu::context(ui, &id, &on) {
                if MenuRow::new("sky-piece-add", "Add").does("Where it stands in its own sky").icon(Icon::Add).show(ui) {
                    asked = Some(Ask::Add(new()));
                }
                let off = (!place).then_some("Pick a piece of the sky first");
                if MenuRow::new("sky-piece-swap", "Use for what is picked").does("Its place, its size and its keys, with this picture").icon(Icon::Repeat).off(off).show(ui) {
                    asked = Some(Ask::Swap(*n));
                }
                menu::rule(ui);
                let words = format!("The sky of {map}");
                if MenuRow::new("sky-piece-from", &words).does("Opens the sky it is from, to see what else is in it").icon(Icon::Open).show(ui) {
                    asked = Some(Ask::Look(piece.entry.cut.map.clone()));
                }
            }
        }
        end_at(ui, [x, slot([x, y], found.len().div_ceil(across) * across, across)[1]]);
        asked
    }

    /// The meshes of the package, and the way to another one.
    fn mine(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let mut asked = None;
        let across = cards_across(ui.content_region_avail()[0]);
        let does = "Brings in a model of your own as a .glb file. It goes in the package, and is a piece like any other";
        let no_sky = cx.app.level_sky().is_none().then_some("Make the level's sky yours first");
        ui.set_cursor_screen_pos(slot([x, y], 0, across));
        let add = Card { id: "sky-add-mesh", tip: Tip::new("Add a mesh", does), note: ".glb", picture: None, icon: Icon::Add, selected: false, off: NO_IMPORT.or(no_sky) };
        let pressed = add.small(ui, CARD_W, "").clicked;
        #[cfg(feature = "native")]
        if pressed && let Some(file) = FileDialog::new().set_title("A mesh for the sky").add_filter("glTF", &["glb"]).pick_file() {
            match cx.app.sky_add_mesh(&file) {
                Ok(name) => asked = Some(Ask::Add(New::Own(name))),
                Err(why) => cx.app.error(why),
            }
        }
        // The page's card is off, so it is never pressed.
        #[cfg(not(feature = "native"))]
        let _ = pressed;
        let typed = self.typed.trim().to_lowercase();
        let names: Vec<String> = cx.app.sky_own_meshes().into_iter().filter(|n| n.to_lowercase().contains(&typed)).collect();
        for (at, name) in names.iter().enumerate() {
            ui.set_cursor_screen_pos(slot([x, y], at + 1, across));
            let (id, words) = (format!("sky-mesh-{name}"), pools::words(name));
            let tip = Tip::new(&words, "A mesh of your own. Drag it into the picture, or double click to put it straight ahead").key(Bound::None);
            let on = Card { id: &id, tip, note: "Yours", picture: None, icon: Icon::Mesh, selected: self.picked.as_ref() == Some(name), off: no_sky }.small(ui, CARD_W, "");
            drag::carry(ui, &on, || Carried { what: Cargo::Entry { of: OWN.into(), key: name.clone() }, name: words.clone(), icon: Icon::Mesh, picture: None, count: 1 });
            if on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
                asked = Some(Ask::Add(New::Own(name.clone())));
            } else if on.clicked {
                asked = asked.or_else(|| Some(Ask::Pick(name.clone())));
            }
        }
        end_at(ui, [x, slot([x, y], (names.len() + 1).div_ceil(across) * across, across)[1]]);
        if names.is_empty() {
            ui.set_cursor_screen_pos([x + 2.0 * space::ICON + CARD_W, y + space::ICON]);
            feedback::message(ui, Level::Info, "The package has no mesh for a sky yet", (ui.content_region_avail()[0] - space::ICON).max(1.0));
        }
        asked
    }
}

fn cards_across(room: f32) -> usize {
    (((room - space::ICON - size::MARKER) / (CARD_W + space::ICON)).floor() as usize).max(1)
}

/// The top left of the card `at`, `across` of them in a row.
fn slot([x, y]: [f32; 2], at: usize, across: usize) -> [f32; 2] {
    let [column, row] = [at % across, at / across].map(|n| n as f32);
    [x + space::ICON + column * (CARD_W + space::ICON), y + row * (SMALL[1] + space::ICON)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_edit::GameCut;

    fn piece(name: &str, sort: Sort) -> Shelved {
        let cut = GameCut { map: "yard".into(), model: "sky".into(), section: 0, part: 0, bit: None, shader: name.into() };
        let entry = skybox::Entry { cut, name: name.into(), sort, triangles: 2, bits: 1, size: [1.0; 3], at: [0.0; 3], adds: false, moves: false, picture: None };
        Shelved { entry, tile: None }
    }

    #[test]
    fn a_piece_is_found_by_its_name_its_level_and_its_sort() {
        let hills = piece("far_hills", Sort::Hills);
        assert!(fits(&hills, "Old Yard", 0, "") && fits(&hills, "Old Yard", 1, "Far h") && fits(&hills, "Old Yard", 0, "yard"));
        assert!(!fits(&hills, "Old Yard", 2, "") && !fits(&hills, "Old Yard", 0, "moon"));
    }

    #[test]
    fn every_sort_has_its_own_name_on_the_switch() {
        for (sort, (name, _)) in SORTS.iter().zip(&KINDS[1..]) {
            assert_eq!(sort_name(*sort), *name);
        }
        assert_eq!(KINDS[MINE].0, "Mine");
    }

    #[test]
    fn the_cards_stand_in_rows() {
        assert_eq!(cards_across(4.0 * (CARD_W + space::ICON) + space::ICON + size::MARKER), 4);
        assert_eq!(cards_across(10.0), 1);
        assert_eq!(slot([0.0, 0.0], 5, 4), slot([0.0, SMALL[1] + space::ICON], 1, 4));
    }
}
