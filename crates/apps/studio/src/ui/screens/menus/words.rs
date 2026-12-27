//! What a text of a menu or a HUD says: its words in every language, one
//! under another, where else they are drawn, and the table of every text of
//! the screen (docs/apps/studio/design/strings.md). The words are the string's,
//! so a change here shows wherever it is drawn.

use std::collections::BTreeMap;
use std::rc::Rc;

use dear_imgui_rs::StyleVar;
#[cfg(feature = "native")]
use dear_imgui_rs::Ui;
use tags::localization::Language;

use crate::app::menus::MenusAction;
use crate::app::menus::places::name_of;
use crate::app::menus::texts::{Text, language_name};
use crate::app::pieces::{Front, Piece};
use crate::app::{Action, glyph_set};
use crate::theme;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Column, Row};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll, still, text};
use crate::ui::screens::parts::{fact, opens, words_in};
#[cfg(feature = "native")]
use crate::ui::screens::strings::drawn::{self, Icons};
use crate::ui::shell::Cx;

/// Why the browser build changes none.
const WEB: &str = "A string is written to a package on the computer, which h2studio does";
/// How many of the places a string is drawn in are listed before the rest is
/// a count.
const USES: usize = 12;

/// The icons of the game's font, to draw a button as itself.
#[cfg(feature = "native")]
pub(super) type Glyphs<'a> = &'a Icons;
/// The browser build has no font open beside the one it draws with.
#[cfg(not(feature = "native"))]
pub(super) type Glyphs<'a> = &'a ();

/// `words` on one line, a button in them as its picture where there is one.
fn line(cx: &mut Cx<'_, '_>, glyphs: Glyphs<'_>, at: [f32; 2], room: f32, ink: [f32; 4], words: &str) {
    #[cfg(feature = "native")]
    {
        let sheet = glyphs.sheet(cx);
        drawn::words(cx.ui, sheet, at, size::ROW, room, ink, words);
    }
    #[cfg(not(feature = "native"))]
    {
        let _ = glyphs;
        let shown = theme::fit(cx.ui, &glyph_set::to_tokens(words), room);
        text(cx.ui, &theme::paint(), at[0], at[1], size::ROW, room, ink, &shown);
    }
}

struct Bands {
    words: bool,
    uses: bool,
}

pub(super) struct Words {
    bands: Bands,
    /// What is typed in each language's field, by the string and what it
    /// was of.
    typed: BTreeMap<u8, String>,
    of: Option<(String, u32)>,
    /// The table's order.
    sorted: Option<(usize, bool)>,
    /// The texts of what is drawn, by the number of its drawing and that of
    /// the words saved.
    read: Option<(Front, (Option<u64>, u64), Rc<Vec<Text>>)>,
    /// Where the string picked last is drawn, by its map.
    uses: Option<(String, u32, Vec<(Front, String)>)>,
}

impl Default for Words {
    fn default() -> Self {
        Self { bands: Bands { words: true, uses: true }, typed: BTreeMap::new(), of: None, sorted: None, read: None, uses: None }
    }
}

impl Words {
    /// The texts of `front`, read once for each drawing of it.
    fn texts(&mut self, cx: &mut Cx<'_, '_>, front: &Front) -> Rc<Vec<Text>> {
        let rev = (cx.app.flat_rev(front), cx.app.menus_words_rev());
        if let Some((of, at, texts)) = &self.read
            && (of, *at) == (front, rev)
        {
            return texts.clone();
        }
        let texts = Rc::new(cx.app.menus_texts(front));
        self.read = Some((front.clone(), rev, texts.clone()));
        texts
    }

    /// The bands of the text picked, among its values.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, glyphs: Glyphs<'_>, front: &Front, piece: &Piece) {
        let Some(text) = self.texts(cx, front).iter().find(|t| t.piece == piece.id).cloned() else { return };
        let ui = cx.ui;
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let has = text.words.iter().flatten().count();
        if opens(ui, "menus-words", "What it says", &format!("{has} languages"), &mut self.bands.words) {
            fact(ui, "menus-string", "String ID", "The name the game finds its words by, in the map it is drawn from", &text.name);
            if self.of.as_ref() != Some(&(text.map.clone(), text.id)) {
                self.of = Some((text.map.clone(), text.id));
                self.typed.clear();
            }
            for language in Language::ALL {
                self.language(cx, glyphs, &text, language);
            }
            if !cfg!(feature = "native") {
                words_in(ui, WEB);
            }
        }
        if self.uses.as_ref().is_none_or(|(map, id, _)| (map, *id) != (&text.map, text.id)) {
            let uses = cx.app.menus_text_uses(front, &text);
            self.uses = Some((text.map.clone(), text.id, uses));
        }
        let uses = self.uses.as_ref().map(|(_, _, uses)| uses.as_slice()).unwrap_or_default();
        let others: Vec<&(Front, String)> = uses.iter().filter(|(of, at)| of != front || *at != piece.id).collect();
        if !opens(ui, "menus-uses", "Also drawn on", &others.len().to_string(), &mut self.bands.uses) {
            return;
        }
        if others.is_empty() {
            words_in(ui, "Nothing else of its map draws it");
        }
        for (n, (of, at)) in others.iter().take(USES).enumerate() {
            let name = name_of(of);
            let hit = Row::new(&format!("menus-use-{n}"), &name).list().icon(Icon::Picture).note(at).does("Goes to it, with the text picked").show(ui);
            if hit.clicked || hit.opened {
                cx.actions.extend([Action::Menus(MenusAction::Design(of.clone())), Action::Menus(MenusAction::PickPiece(of.clone(), at.clone()))]);
            }
        }
        if others.len() > USES {
            words_in(ui, &format!("And {} more", others.len() - USES));
        }
    }

    /// Its words in one language: the field, and under it how the game writes
    /// them where a button is in them.
    fn language(&mut self, cx: &mut Cx<'_, '_>, glyphs: Glyphs<'_>, text: &Text, language: Language) {
        let ui = cx.ui;
        let n = language as usize;
        let now = text.words[n].clone().unwrap_or_default();
        let shown = glyph_set::to_tokens(&now);
        let shows = cx.app.menus.said().language() == Some(language);
        let typed = self.typed.entry(n as u8).or_insert_with(|| shown.clone());
        // One that was changed elsewhere, or by Undo.
        if glyph_set::from_tokens(typed) != now && !ui.is_any_item_active() {
            typed.clone_from(&shown);
        }
        let changed = text.words[n] != text.saved[n];
        let name = language_name(language);
        let does = if text.saved[n].is_none() && !changed { "The map has no words for it in this language. The game shows none" } else { "What it says in this language" };
        let was = text.saved[n].clone().unwrap_or_default();
        let id = format!("menus-says-{}", language.code());
        let tip = Tip::new(name, does);
        let off = (!cfg!(feature = "native")).then_some(WEB);
        let change = if changed { Change::Everywhere } else { Change::None };
        let mut moved = false;
        let hit = Property { id: &id, tip, change, was: &was, value: &shown, selected: shows, off, ..Property::default() }.show(ui, |w, _| {
            moved = TextField::new(&id, tip, "No words", w).change(change).off(off).show(ui, typed);
        });
        #[cfg(feature = "native")]
        {
            if moved {
                let words = glyph_set::from_tokens(typed);
                cx.app.menus_type(text, language, &words);
            }
            if hit.reset {
                cx.app.menus_type_back(text, language);
                self.typed.remove(&(n as u8));
            }
        }
        #[cfg(not(feature = "native"))]
        let _ = (moved, hit);
        if now.chars().any(glyph_set::is_icon) {
            let [x, y] = ui.cursor_screen_pos();
            let room = ui.content_region_avail()[0];
            line(cx, glyphs, [x + space::EDGE, y], room - 2.0 * space::EDGE, t::LABEL, &now);
            end_at(ui, [x, y + size::ROW]);
        }
        if let Some(coverage) = cx.app.ui_screens.coverage(language).filter(|c| shows && c.no_font()) {
            let words = format!("The disc has {} texts in {name} and no font that draws them", coverage.texts);
            feedback::message(ui, Level::Warning, &words, ui.content_region_avail()[0]);
        }
    }

    /// The table of every text of `front`: its piece, its string ID and what it
    /// says in the language shown.
    pub(super) fn table(&mut self, cx: &mut Cx<'_, '_>, glyphs: Glyphs<'_>, front: Option<&Front>) {
        let (ui, room) = (cx.ui, cx.room);
        let Some(front) = front else {
            feedback::empty(ui, "menus-texts-none", Icon::Text, "No screen is picked", "Its texts are listed here once one is", None, room);
            return;
        };
        if matches!(front, Front::Hud(_)) && cx.app.menus_open().as_ref() != Some(front) {
            let act = Some(("Open it", "Shows its pieces, to move and change them"));
            if feedback::empty(ui, "menus-texts-closed", Icon::Text, "Its texts are listed once it is open", "", act, room) {
                cx.actions.push(Action::Menus(MenusAction::Design(front.clone())));
            }
            return;
        }
        let mut texts = self.texts(cx, front).to_vec();
        if texts.is_empty() {
            let hint = match front {
                Front::Ours(_) => "Its words are in its own file. Open it to change them",
                Front::Package(_) => "Its words are in its package. Open it to change them",
                _ => "It draws pictures alone",
            };
            feedback::empty(ui, "menus-texts-empty", Icon::Text, "It draws no string of the map", hint, None, room);
            return;
        }
        let language = cx.app.menus.language;
        let says = |t: &Text| t.words[language as usize].clone().unwrap_or_default();
        if let Some((by, down)) = self.sorted {
            texts.sort_by_key(|t| match by {
                0 => t.name.to_lowercase(),
                1 => says(t).to_lowercase(),
                _ => t.piece.clone(),
            });
            if !down {
                texts.reverse();
            }
        }
        let name_w = (room[0] * 0.28).clamp(120.0, 320.0).floor();
        let column = |title, width| Column { title, width, right: false };
        let columns = [column("String ID", name_w), column(language_name(language), 0.0), column("Piece", 120.0)];
        let mut sort = None;
        still(ui, "##menus-texts-head", [room[0], size::BAND], || sort = row::table_head(ui, "menus-texts-by", &columns, self.sorted));
        if let Some(by) = sort {
            row::sort_by(&mut self.sorted, by);
        }
        let picked = cx.app.piece_picked(front);
        let focused = cx.focused;
        scroll(ui, "##menus-texts", [room[0], (room[1] - size::BAND).max(size::ROW)], || {
            for of in &texts {
                let id = format!("menus-text-{}", of.piece);
                let selected = picked.as_deref() == Some(of.piece.as_str());
                let words = says(of);
                let tip = Tip::new(&of.name, "Picks the text on the screen. A double press types over it");
                let changed = of.words != of.saved;
                let mut at = [0.0; 3];
                let hit = row::drawn_row(ui, &id, &tip, &columns, selected, focused, |n, [x, y], w, ink| {
                    let (x, w) = (x + space::FIELD, w - 2.0 * space::FIELD);
                    match n {
                        0 => _ = text(ui, &theme::paint(), x, y, size::ROW, w + 1.0, ink, &theme::fit_key(ui, &of.name, w)),
                        1 => at = [x, y, w],
                        _ => _ = text(ui, &theme::paint(), x, y, size::ROW, w, ink, &of.piece),
                    }
                });
                let [x, y, w] = at;
                let ink = match (selected && focused, changed) {
                    (true, _) => t::ON_SELECTED,
                    (_, true) => t::GOLD,
                    _ => t::TEXT,
                };
                let after = ui.cursor_screen_pos();
                line(cx, glyphs, [x, y], w, ink, words.lines().next().unwrap_or_default());
                ui.set_cursor_screen_pos(after);
                if hit.clicked {
                    cx.actions.push(Action::Menus(MenusAction::PickPiece(front.clone(), of.piece.clone())));
                }
                if hit.hovered && ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left) {
                    cx.actions.push(Action::Menus(MenusAction::Design(front.clone())));
                }
            }
        });
    }
}

/// What the table lists.
#[cfg(feature = "native")]
pub(super) const TABLES: [(&str, &str); 2] = [("This screen", "The texts of the screen or the HUD that is picked"), ("Every string", "Every string of the level that is open")];

/// The switch of the table, at the start of its bar. The one pressed.
#[cfg(feature = "native")]
pub(super) fn which(ui: &Ui, all: bool) -> Option<bool> {
    crate::ui::kit::tabs::switch(ui, "menus-table", &TABLES, usize::from(all)).map(|n| n == 1)
}
