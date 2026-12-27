//! The panes at the right: the string that is picked, to change and as the
//! game draws it, and every one that is not saved yet.

use dear_imgui_rs::Ui;
use map::FourCC;

use super::lines::{MOST, many, too_long, units};
use super::pick::pick;
use super::{Does, Strings};
use crate::app::glyph_set;
use crate::app::patch_store::package_label;
use crate::app::string_drafts::DraftKey;
use crate::theme;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::area_at;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu;
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, line, scroll, text};
use crate::ui::kit::words::paragraph;
use crate::ui::screens::glyphs;
use crate::ui::screens::parts::{button, fact, open_tag, says, words_in};
use crate::ui::shell::Cx;

const ICONS: &str = "##string-icons-list";
/// The box the words are typed in.
const WORDS_H: f32 = 84.0;
/// Lines of them shown as the game draws them.
const DRAWN: usize = 6;

/// The words of the string that is picked, as they are typed: the game's
/// icons stand in them by their code, `‹E100›`, which the window's own font
/// can show.
#[derive(Debug, Default)]
pub(super) struct Field {
    key: Option<DraftKey>,
    typed: String,
    /// The same, with the icons as the game holds them.
    said: String,
    caret: usize,
    /// It takes the keyboard when it is drawn next.
    next: bool,
}

impl Field {
    /// Show `now` of `key`, unless it is what is typed here: a change made
    /// elsewhere, by Undo or by a call, shows at once.
    pub(super) fn follow(&mut self, key: &DraftKey, now: &str) {
        if self.key.as_ref() != Some(key) || self.said != now {
            self.key = Some(key.clone());
            self.said = now.to_owned();
            self.typed = glyph_set::to_tokens(now);
            self.caret = self.typed.len();
        }
    }

    pub(super) fn type_next(&mut self) {
        self.next = true;
    }

    /// Put the icon `unit` in at the caret.
    fn insert(&mut self, unit: u16) {
        let token = format!("\u{2039}{unit:X}\u{203a}");
        let mut at = self.caret.min(self.typed.len());
        while !self.typed.is_char_boundary(at) {
            at -= 1;
        }
        self.typed.insert_str(at, &token);
        self.caret = at + token.len();
    }
}

/// Words over what they are of, in a pane.
fn name(ui: &Ui, words: &str, note: &str, ink: [f32; 4]) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    let dl = theme::paint();
    let said = ui.calc_text_size(note)[0];
    text(ui, &dl, x + space::EDGE, y, size::ROW, w - said - space::WORD, t::LABEL, words);
    text(ui, &dl, x + space::EDGE + w - said, y, size::ROW, said + 1.0, ink, note);
    end_at(ui, [x, y + size::ROW]);
}

/// Two buttons side by side in a pane: which was pressed.
pub(super) fn pair(ui: &Ui, buttons: [Button<'_>; 2]) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let mut at = x + space::EDGE;
    let mut hit = None;
    for (n, button) in buttons.into_iter().enumerate() {
        ui.set_cursor_screen_pos([at, y + space::ICON]);
        at += button.natural(ui) + space::ICON;
        if button.show(ui) {
            hit = Some(n);
        }
    }
    end_at(ui, [x, y + space::ICON + size::BUTTON + space::ICON]);
    hit
}

impl Strings {
    /// The pane of the string that is picked.
    pub(super) fn string(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let Some(picked) = self.line().cloned() else {
            return words_in(ui, "Pick a string to change its words.");
        };
        let key = self.of.key(&picked.id);
        let sheet = self.icons.sheet(cx);
        let mut does = None;
        scroll(ui, "##string-side", room, || {
            let inner = ui.content_region_avail()[0] - 2.0 * space::EDGE;
            fact(ui, "string-name", "Name", "The name the game finds it by", &picked.name);
            fact(ui, "string-table", "Table", "The tag that holds it", &picked.table);

            let long = units(&self.field.said);
            let over = too_long(long);
            name(ui, "Words", &format!("{long} of {MOST}"), if over.is_some() { t::ERROR } else { t::DIM });
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y]);
            if std::mem::take(&mut self.field.next) {
                ui.set_keyboard_focus_here();
            }
            let tip = Tip::new("Words", "What the game shows. An icon stands here by its code");
            // Each string has a box of its own, so what was typed in one
            // never lands in the next.
            let id = format!("string-words-{}", picked.id);
            let mut changed = area_at(ui, &id, tip, &mut self.field.typed, [inner, WORDS_H], &mut self.field.caret);
            end_at(ui, [x, y + WORDS_H + space::ICON]);
            if button(ui, Button::new("string-icons", "Icons\u{2026}", "Puts one of the game's icons in, at the cursor")) {
                menu::open_below(ui, ICONS, false);
            }
            if let Some(_list) = menu::popup(ui, ICONS)
                && let Some(unit) = pick(ui, sheet, self.icons.why())
            {
                self.field.insert(unit);
                changed = true;
            }
            if changed {
                self.field.said = glyph_set::from_tokens(&self.field.typed);
                let said = Some(self.field.said.clone()).filter(|said| *said != picked.text);
                cx.app.string_drafts.typed(&key, said, &picked.text, &picked.name);
                cx.app.menus.words_last = true;
            }
            if let Some(why) = over {
                says(ui, Level::Error, &why);
            }
            if let Some(why) = &self.wrong {
                says(ui, Level::Error, why);
            }

            name(ui, "In the game", "", t::DIM);
            let [x, y] = ui.cursor_screen_pos();
            let rows: Vec<&str> = self.field.said.split('\n').take(DRAWN).collect();
            let tall = rows.len() as f32 * size::ROW + 2.0 * space::ICON;
            let (a, b) = ([x + space::EDGE, y], [x + space::EDGE + inner, y + tall]);
            fill(&theme::paint(), a, b, t::WELL);
            line(&theme::paint(), a, b, t::LINE);
            for (n, row) in rows.iter().enumerate() {
                let at = [a[0] + space::FIELD, y + space::ICON + n as f32 * size::ROW];
                glyphs::words(ui, sheet, at, size::ROW, inner - 2.0 * space::FIELD, t::TEXT, row);
            }
            end_at(ui, [x, b[1] + space::ICON]);

            if let Some(own) = &picked.own {
                name(ui, "The game's own words", "", t::DIM);
                let [x, y] = ui.cursor_screen_pos();
                ui.set_cursor_screen_pos([x + space::EDGE, y]);
                paragraph(ui, &glyph_set::to_tokens(own), t::TEXT, inner);
                end_at(ui, [x, (ui.item_rect_max()[1]).max(y + size::ROW)]);
                if button(ui, Button::new("string-own", "Use them", "Takes yours out of the package. Undo brings them back")) {
                    does = Some(Does::GamesOwn);
                }
            }

            if !picked.shared.is_empty() {
                row::group(ui, &format!("Also in {}", many(picked.shared.len(), "table")));
                says(ui, Level::Info, "It is one string to the game: a change shows in all of them.");
                for (n, table) in picked.shared.iter().enumerate() {
                    let hit = Row::new(&format!("string-also-{n}"), table).list().icon(Icon::Text).does("Opens the table").show(ui);
                    if hit.clicked || hit.opened {
                        open_tag(cx.app, FourCC(*b"unic"), table, cx.actions);
                    }
                }
            }
        });
        if let Some(does) = does {
            self.run(cx, does);
        }
    }

    /// The pane of every string that is not saved, by what Save would
    /// write.
    pub(super) fn unsaved(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let groups = cx.app.string_drafts.groups();
        let (mut go, mut save) = (None, None);
        scroll(ui, "##strings-unsaved", room, || {
            if let Some(why) = &self.wrong {
                says(ui, Level::Error, why);
            }
            if groups.is_empty() {
                words_in(ui, "Every string is saved. What you type is kept here until it is.");
            }
            for (g, (group, n)) in groups.iter().enumerate() {
                let here = group.map == self.of.group().map && group.package == self.of.package;
                let shown = here && group.language == self.of.language;
                row::group(ui, &format!("{}, {}, in {}", group.map, group.language, package_label(&group.package)));
                for (key, words) in cx.app.string_drafts.matching(&group.filter()) {
                    let all = self.lines.as_ref().and_then(|l| l.as_ref().ok()).filter(|_| shown);
                    let line = all.and_then(|l| l.iter().find(|l| l.id == key.id));
                    let name = line.map_or(key.id.as_str(), |l| l.name.as_str());
                    let id = format!("unsaved-{g}-{}", key.id);
                    let does = if here { "Goes to it" } else { "It is another level's or another package's: open that to see it" };
                    let on = shown && self.on.as_ref().is_some_and(|(id, _)| *id == key.id);
                    let note = glyph_set::to_tokens(words.lines().next().unwrap_or_default());
                    let put_back = "Drops what was typed in it. Undo brings it back";
                    let row = Row::new(&id, name).list().icon(Icon::Text).note(&note).does(does).trail(Icon::Undo, "Put back", put_back);
                    let hit = row.selected(on, cx.focused).show(ui);
                    if hit.trail {
                        cx.app.string_drafts.put_back(&key, line.map(|l| l.text.as_str()), name);
                        cx.app.menus.words_last = true;
                    } else if here && (hit.clicked || hit.opened) {
                        go = Some(key);
                    }
                }
                let ids = [format!("unsaved-save-{g}"), format!("unsaved-drop-{g}")];
                let words = [format!("Save {n}"), format!("Drop {n}")];
                let buttons = [
                    Button::new(&ids[0], &words[0], "Writes them to the package"),
                    Button::new(&ids[1], &words[1], "Drops what was typed in them. Undo brings it back"),
                ];
                match pair(ui, buttons) {
                    Some(0) => save = Some(group.filter()),
                    Some(_) => {
                        cx.app.string_drafts.discard(&group.filter());
                        cx.app.menus.words_last = true;
                    }
                    None => {}
                }
            }
        });
        if let Some(filter) = save {
            self.save(cx.app, &filter);
        }
        if let Some(key) = go {
            self.show(cx, &key);
        }
    }

    /// Pick the string `key` is of, in its language, whatever the search
    /// hides.
    fn show(&mut self, cx: &mut Cx<'_, '_>, key: &DraftKey) {
        let Ok(language) = key.language.parse() else { return };
        self.language = Some(language);
        let of = super::Of::now(cx.app, language);
        if self.of != of {
            self.lines = Some(super::lines::read(cx.app, &of));
            self.of = of;
            self.asked = None;
        }
        let Some(Ok(all)) = &self.lines else { return };
        let Some((id, tag)) = all.iter().find(|l| l.id == key.id).map(|l| (l.id.clone(), l.tag.clone())) else { return };
        self.find.clear();
        self.go = true;
        self.pick(&id, &tag);
        cx.show_pane(super::STRING);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str) -> DraftKey {
        DraftKey { map: "tiny".into(), language: "en".into(), id: id.into(), package: "mine".into() }
    }

    #[test]
    fn the_field_follows_a_change_made_elsewhere_and_leaves_what_is_typed() {
        let mut f = Field::default();
        f.follow(&key("1"), "Press \u{e100}");
        assert_eq!(f.typed, "Press \u{2039}E100\u{203a}");
        // Half a code, as it is typed, is not put right under the cursor.
        f.typed.push_str(" \u{2039}E1");
        f.said = glyph_set::from_tokens(&f.typed);
        let (typed, said) = (f.typed.clone(), f.said.clone());
        f.follow(&key("1"), &said);
        assert_eq!(f.typed, typed);
        f.follow(&key("1"), "Press");
        assert_eq!(f.typed, "Press", "Undo shows");
        f.follow(&key("2"), "Press");
        assert_eq!(f.key, Some(key("2")));
    }

    #[test]
    fn an_icon_goes_in_at_the_caret() {
        let mut f = Field::default();
        f.follow(&key("1"), "ab");
        f.caret = 1;
        f.insert(0xE100);
        assert_eq!(glyph_set::from_tokens(&f.typed), "a\u{e100}b");
        f.insert(0xE101);
        assert_eq!(glyph_set::from_tokens(&f.typed), "a\u{e100}\u{e101}b", "the next one after it");
        // A caret a shorter text left past its end, or inside a letter.
        f.follow(&key("2"), "\u{e9}");
        f.caret = 1;
        f.insert(0xE100);
        assert_eq!(glyph_set::from_tokens(&f.typed), "\u{e100}\u{e9}");
    }
}
