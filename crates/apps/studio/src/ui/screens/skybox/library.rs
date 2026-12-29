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
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::card::{Card, SMALL, SMALL_PICTURE};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Pad, tiles};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, field, tabs, words};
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

#[derive(Default)]
pub(super) struct Library {
    kind: usize,
    typed: String,
    /// The card that was pressed last.
    picked: Option<String>,
    /// The piece whose place a press takes.
    swaps: Option<String>,
    hover: Option<Hover>,
}

struct Hover {
    cut: sky_edit::GameCut,
    since: f64,
    asked: bool,
    frame: Option<(u64, std::sync::Arc<crate::app::map_pack::Picture>)>,
}

impl Hover {
    fn draw(&mut self, app: &App, now: f64) -> Option<&std::sync::Arc<crate::app::map_pack::Picture>> {
        let age = now - self.since - 0.35;
        if age < 0.0 {
            crate::perf::keep_drawing("sky piece preview");
            return None;
        }
        let looked = app.sky_looked(&self.cut.map)?.as_ref().ok()?;
        let frame = (age * 15.0) as u64;
        if self.frame.as_ref().is_none_or(|(n, _)| *n != frame) {
            let angle = 35.0 * (frame as f32 * 0.1).sin();
            self.frame = Some((frame, std::sync::Arc::new(looked.turned(&self.cut, angle)?)));
        }
        crate::perf::keep_drawing("sky piece preview");
        self.frame.as_ref().map(|(_, picture)| picture)
    }
}

/// What was asked of a card.
enum Ask {
    Pick(String),
    Add(New),
    Swap(usize),
    Look(String),
}

/// A piece's name without the level's before it, which stands under it on its
/// card: `Ascension heavens` of Ascension is `Heavens`.
fn without_level(name: &str, map: &str) -> String {
    let rest = name.split_once(' ').filter(|(first, _)| first.eq_ignore_ascii_case(map)).map(|(_, rest)| rest);
    let mut letters = rest.unwrap_or(name).chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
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
        let ui = cx.ui;
        let there = |id: &String| matches!(cx.app.level_sky().and_then(|s| s.layer(id)).map(|l| &l.kind), Some(Kind::Piece(_)));
        if self.swaps.as_ref().is_some_and(|id| !there(id)) {
            self.swaps = None;
        }
        // It begins to read when it is first looked at.
        let none = cx.app.sky_shelve().err();
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.top(size::PANE_TOOLS, |area| self.head(cx, area.width()));
        let rest = dock.rest();
        let mut asked = None;
        if let Some(why) = none.filter(|_| self.kind != MINE) {
            rest.draw(ui, |area| feedback::empty(ui, "sky-library-none", Icon::Mesh, "The pieces of the game's skies", &why, None, area.size()));
        } else {
            rest.scroll(ui, "##sky-library", |body| {
                body.inset(Pad::all(space::WORD), |cards| {
                    asked = cards.put(|width| if self.kind == MINE { self.mine(cx, width) } else { self.cards(cx, width) });
                });
            });
        }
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

    fn head(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        let search = size::SKYBOX_SEARCH.min(width / 3.0);
        let shelf = &cx.app.sky_shelf;
        let [read, of] = shelf.read;
        let reads = shelf.is_reading().then(|| format!("Reading the skies: {read} of {of}"));
        let unread = match shelf.trouble.len() {
            0 => None,
            1 => Some("One sky did not read".to_owned()),
            n => Some(format!("{n} skies did not read")),
        }
        .filter(|_| reads.is_none());
        let does = shelf.trouble.join("\n");
        let button = unread.as_deref().map(|words| Button::new("sky-library-trouble", words, &does));
        // The kinds are a list where they and what is said beside them have no
        // room in one line.
        let room = (width - search - 3.0 * bar::PANE_INSET).max(0.0);
        let said = reads.as_deref().map(|words| ui.calc_text_size(words)[0].ceil()).or(button.as_ref().map(|b| b.natural(ui)));
        let beside = said.map_or(0.0, |said| said + space::WORD);
        let whole = tabs::switch_width(ui, &KINDS);
        let listed = whole + beside > room;
        let kinds = if listed { (room - beside).clamp(size::COMBO_MIN, size::SKYBOX_SEARCH).min(room) } else { whole };
        let left = room - kinds - space::WORD;
        bar::pane_tools(ui, width, search, |end| match end {
            bar::End::Left => bar::action_group_spaced(ui, space::WORD, |row| {
                let picked = row.item(kinds, |ui| {
                    if listed {
                        let (names, abouts): (Vec<_>, Vec<_>) = KINDS.into_iter().unzip();
                        bar::centred(ui, size::field(), || tabs::choice(ui, "Show", &names, &abouts, "sky-library-kind", self.kind, kinds))
                    } else {
                        tabs::switch(ui, "sky-library-kind", &KINDS, self.kind)
                    }
                });
                if let Some(kind) = picked {
                    self.kind = kind;
                }
                if let Some(words) = &reads {
                    let said = words::fit(ui, words, left.max(1.0));
                    row.item(ui.calc_text_size(&said)[0], |ui| bar::said(ui, &said));
                }
                if let (Some(button), Some(words)) = (button, &unread) {
                    let pressed = if button.natural(ui) <= left {
                        row.show(button)
                    } else {
                        row.item(size::TOOL, |ui| Tool::new("sky-library-trouble", Icon::Warning, words, &does).show(ui))
                    };
                    if pressed {
                        cx.app.sky_shelf.trouble.clone().into_iter().for_each(|why| cx.app.info(why));
                    }
                }
            }),
            bar::End::Right => {
                let count = cx.app.sky_shelf.pieces.len();
                let hint = format!("Search {count} pieces");
                let tip = Tip::new("Search the pieces", "Shows only what has this in its name or its level's");
                field::search(ui, "sky-library-find", tip, &hint, &mut self.typed, search);
            }
        });
    }

    fn cards(&mut self, cx: &mut Cx<'_, '_>, width: f32) -> Option<Ask> {
        let ui = cx.ui;
        let found: Vec<(usize, String)> = (cx.app.sky_shelf.pieces.iter().enumerate())
            .map(|(n, piece)| (n, cx.app.name_of_map(&piece.entry.cut.map)))
            .filter(|(n, map)| fits(&cx.app.sky_shelf.pieces[*n], map, self.kind, &self.typed))
            .collect();
        if found.is_empty() {
            self.hover = None;
            let (words, hint) = if cx.app.sky_shelf.is_reading() {
                ("None yet", "The levels of the disc are being read")
            } else {
                ("No piece is like that", "Take a letter out of the search, or look at another kind")
            };
            feedback::empty(ui, "sky-library-empty", Icon::Mesh, words, hint, None, [width, ui.content_region_avail()[1]]);
            return None;
        }
        // One that takes another's place has to have one to take.
        let place = cx.app.sky_picked().lead().and_then(Item::layer);
        let place = place.is_some_and(|id| matches!(cx.app.level_sky().and_then(|s| s.layer(id)).map(|l| &l.kind), Some(Kind::Piece(_))));
        let mut asked = None;
        let mut hovered = None;
        tiles(ui, width, SMALL, space::WORD, found.len(), |at, tile| {
            let (a, b) = tile.corners();
            if !ui.is_rect_visible_min_max(a, b) {
                return;
            }
            let (n, map) = &found[at];
            let piece = cx.app.sky_shelf.pieces[*n].clone();
            let moving = self.hover.as_mut().filter(|h| h.cut == piece.entry.cut)
                .and_then(|h| h.draw(cx.app, ui.time()));
            let picture = moving.or(piece.tile.as_ref()).and_then(|tile| cx.studio.map_list.picture(cx.gpu, &format!("sky-tile-{n}#"), tile));
            let name = without_level(&piece_name(&piece.entry), map);
            let faces = piece.entry.triangles;
            let sizes = crate::app::sky_shelf::picture_sizes(&piece.pictures);
            let detail = if sizes.is_empty() { String::new() } else { format!(", {sizes}") };
            let does = format!(
                "{}, from {map}. {faces} {}{detail}. {}",
                sort_name(piece.entry.sort),
                if faces == 1 { "face" } else { "faces" },
                if self.swaps.is_some() { "A press puts it in the place of the one that is picked" } else { "Drag it into the picture, or double click to put it where it stands in its own sky" }
            );
            let id = format!("sky-piece-{n}");
            let key = n.to_string();
            let tip = Tip::new(&name, &does).picture(picture);
            let on = Card { id: &id, tip, note: map, picture, icon: Icon::Mesh, selected: self.picked.as_ref() == Some(&key), off: None }.small(ui, tile.width(), "");
            drag::carry(ui, &on, || Carried { what: Cargo::Entry { of: SHELF.into(), key: key.clone() }, name: name.clone(), icon: Icon::Mesh, picture, count: 1 });
            if on.hovered && !drag::carrying() && !cx.app.sky_screen.window {
                hovered = Some(piece.entry.cut.clone());
            }
            let new = || New::Game(piece.entry.cut.clone());
            if on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) && self.swaps.is_none() {
                asked = Some(Ask::Add(new()));
            } else if on.clicked {
                asked = asked.take().or(Some(if self.swaps.is_some() { Ask::Swap(*n) } else { Ask::Pick(key.clone()) }));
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
        });
        match hovered {
            Some(cut) => {
                if self.hover.as_ref().is_none_or(|h| h.cut != cut) {
                    self.hover = Some(Hover { cut, since: ui.time(), asked: false, frame: None });
                    crate::perf::keep_drawing("sky piece preview");
                }
                if let Some(h) = &mut self.hover
                    && !h.asked && ui.time() - h.since >= 0.35
                {
                    h.asked = true;
                    let done = cx.app.sky_look_into(&h.cut.map);
                    told(cx.app, done);
                }
            }
            None => self.hover = None,
        }
        asked
    }

    /// The meshes of the package, and the way to another one.
    fn mine(&mut self, cx: &mut Cx<'_, '_>, width: f32) -> Option<Ask> {
        let ui = cx.ui;
        let mut asked = None;
        let no_sky = cx.app.level_sky().is_none().then_some("Make the level's sky yours first");
        let typed = self.typed.trim().to_lowercase();
        let names: Vec<String> = cx.app.sky_own_meshes().into_iter().filter(|n| n.to_lowercase().contains(&typed)).collect();
        if names.is_empty() {
            let mut row = Dock::new(ui, Area::here(ui, [width, SMALL[1]]));
            row.gap(space::WORD).left(Len::Is(SMALL_PICTURE[0]), |area| asked = Self::import(cx, area.width(), no_sky));
            row.fill(|area| feedback::message(ui, Level::Info, "The package has no mesh for a sky yet", area.width()));
            return asked;
        }
        tiles(ui, width, SMALL, space::WORD, names.len() + 1, |at, tile| {
            let wide = tile.width();
            let Some(name) = at.checked_sub(1).map(|n| &names[n]) else {
                asked = Self::import(cx, wide, no_sky);
                return;
            };
            let (id, words) = (format!("sky-mesh-{name}"), pools::words(name));
            let tip = Tip::new(&words, "A mesh of your own. Drag it into the picture, or double click to put it straight ahead").key(Bound::None);
            let on = Card { id: &id, tip, note: "Yours", picture: None, icon: Icon::Mesh, selected: self.picked.as_ref() == Some(name), off: no_sky }.small(ui, wide, "");
            drag::carry(ui, &on, || Carried { what: Cargo::Entry { of: OWN.into(), key: name.clone() }, name: words.clone(), icon: Icon::Mesh, picture: None, count: 1 });
            if on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
                asked = Some(Ask::Add(New::Own(name.clone())));
            } else if on.clicked {
                asked = asked.take().or_else(|| Some(Ask::Pick(name.clone())));
            }
        });
        asked
    }

    fn import(cx: &mut Cx<'_, '_>, wide: f32, no_sky: Option<&str>) -> Option<Ask> {
        let does = "Brings in a model of your own as a .glb file. It goes in the package, and is a piece like any other";
        let add = Card { id: "sky-add-mesh", tip: Tip::new("Add a mesh", does), note: ".glb", picture: None, icon: Icon::Add, selected: false, off: NO_IMPORT.or(no_sky) };
        let pressed = add.small(cx.ui, wide, "").clicked;
        #[cfg(feature = "native")]
        if pressed && let Some(file) = FileDialog::new().set_title("A mesh for the sky").add_filter("glTF", &["glb"]).pick_file() {
            match cx.app.sky_add_mesh(&file) {
                Ok(name) => return Some(Ask::Add(New::Own(name))),
                Err(why) => cx.app.error(why),
            }
        }
        #[cfg(not(feature = "native"))]
        let _ = pressed;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_edit::GameCut;

    fn piece(name: &str, sort: Sort) -> Shelved {
        let cut = GameCut { map: "yard".into(), model: "sky".into(), section: 0, part: 0, bit: None, shader: name.into() };
        let entry = skybox::Entry { cut, name: name.into(), sort, triangles: 2, bits: 1, size: [1.0; 3], at: [0.0; 3], adds: false, moves: false, picture: None };
        Shelved { entry, tile: None, pictures: Vec::new() }
    }

    #[test]
    fn a_piece_is_found_by_its_name_its_level_and_its_sort() {
        let hills = piece("far_hills", Sort::Hills);
        assert!(fits(&hills, "Old Yard", 0, "") && fits(&hills, "Old Yard", 1, "Far h") && fits(&hills, "Old Yard", 0, "yard"));
        assert!(!fits(&hills, "Old Yard", 2, "") && !fits(&hills, "Old Yard", 0, "moon"));
    }

    #[test]
    fn a_card_says_the_level_once() {
        assert_eq!(without_level("Ascension heavens", "Ascension"), "Heavens");
        assert_eq!(without_level("Coag stars", "Beaver Creek"), "Coag stars");
        assert_eq!(without_level("Ascension", "Ascension"), "Ascension");
    }

    #[test]
    fn every_sort_has_its_own_name_on_the_switch() {
        for (sort, (name, _)) in SORTS.iter().zip(&KINDS[1..]) {
            assert_eq!(sort_name(*sort), *name);
        }
        assert_eq!(KINDS[MINE].0, "Mine");
    }

}
