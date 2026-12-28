//! The panes at the right: the string that is picked, to change and as the
//! game draws it, and every one that is not saved yet.

use dear_imgui_rs::Ui;
use map::FourCC;
use tags::localization::Language;

use super::lines::{MOST, many, too_long, units};
use super::pick::pick;
use super::{Does, Strings};
use crate::app::glyph_set;
use crate::app::patch_store::package_label;
use crate::app::string_drafts::DraftKey;
use crate::theme;
use crate::ui::kit::layout::{self, Area, Column, Len, Pad, Stick};
use crate::ui::kit::words;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::area_at;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu;
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, line, touch};
use crate::ui::screens::glyphs;
use crate::ui::screens::parts::{fact, open_tag, opens, says, words_in};
use crate::ui::shell::Cx;

const ICONS: &str = "##string-icons-list";
/// Lines of them shown as the game draws them.
const DRAWN: usize = 6;

pub(super) struct Bands {
    pub words: bool,
    game: bool,
    languages: bool,
    pub uses: bool,
}

impl Default for Bands {
    fn default() -> Self {
        Self { words: true, game: true, languages: true, uses: true }
    }
}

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

/// Whether the window's font has the letters of `words`: it has none for
/// Japanese, Korean or Chinese, and would show a "?" for each.
pub(super) fn letters_show(words: &str) -> bool {
    !words.chars().any(|c| matches!(c, '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}'))
}

/// The corresponding glyph in the font, or its key plate without a disc.
pub(super) fn line_width(ui: &Ui, sheet: Option<glyphs::Sheet<'_>>, words: &str) -> f32 {
    let side = theme::FONT_SIZE.ceil() + 2.0;
    glyph_set::runs(words).into_iter().map(|run| match run {
        glyph_set::Run::Text(text) => ui.calc_text_size(text)[0].ceil(),
        glyph_set::Run::Icon(unit) => {
            let shown = match glyph_set::token(unit) {
                Some(glyph_set::Token::Button(button, _)) => button,
                _ => unit,
            };
            if let Some(sheet) = sheet.filter(|s| s.glyphs.uv(shown).is_some()) {
                (side * sheet.glyphs.shape(shown)).round() + 1.0
            } else {
                let name = glyph_set::name_of(shown).unwrap_or("0000");
                ui.calc_text_size(name.trim_end_matches(" button"))[0].ceil() + space::WORD + 2.0
            }
        }
    }).sum::<f32>() + 1.0
}

fn quick(ui: &Ui, area: Area, sheet: Option<glyphs::Sheet<'_>>, unit: u16) -> bool {
    let name = glyph_set::name_of(unit).unwrap_or("Button");
    let tip = Tip::new(name, "Inserts this button at the cursor. It takes one character");
    let on = touch(ui, &format!("##string-quick-{unit:04x}"), area.size(), &tip);
    let dl = theme::paint();
    fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::BUTTON_PRESS));
    let words = char::from_u32(u32::from(unit)).unwrap_or_default().to_string();
    let ink = area.stick(Stick::Centre, [line_width(ui, sheet, &words), size::BUTTON]);
    glyphs::words(ui, sheet, ink.corners().0, ink.height(), ink.width(), t::TEXT, &words);
    on.ring(ui, &dl, false);
    on.clicked
}

fn preview(ui: &Ui, column: &mut Column<'_>, sheet: Option<glyphs::Sheet<'_>>, words: &str, centred: bool) {
    let len = words.split('\n').take(DRAWN).count();
    let height = len as f32 * size::ROW + 2.0 * space::GROUP;
    column.band(height, |area| {
        if centred {
            let (a, b) = area.paint(t::WELL).corners();
            line(&theme::paint(), a, b, t::LINE);
        }
        let rows = area.pad(Pad::sides(0.0, space::GROUP)).rows(&vec![Len::Is(size::ROW); len], 0.0);
        for (row, words) in rows.into_iter().zip(words.split('\n')) {
            let row = if centred { row.stick(Stick::Centre, [line_width(ui, sheet, words), row.height()]) } else { row };
            glyphs::words(ui, sheet, row.corners().0, row.height(), row.width(), t::TEXT, words);
        }
    });
}

/// Two buttons side by side in a pane: which was pressed.
pub(super) fn pair(ui: &Ui, buttons: [Button<'_>; 2]) -> Option<usize> {
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::EDGE, space::GROUP), |inner| {
            inner.put(|width| {
                let mut hit = None;
                let sizes = buttons.map(|button| [button.natural(ui), size::button()]);
                layout::flow(ui, width, [space::ICON; 2], &sizes, |n, cell| {
                    if buttons[n].width(cell.width()).show(ui) {
                        hit = Some(n);
                    }
                });
                hit
            })
        })
    })
}

fn word_tools(ui: &Ui, width: f32, sheet: Option<glyphs::Sheet<'_>>, why: &str, drafted: bool) -> (Option<u16>, bool) {
    let icons = Button::new("string-icons", "Icons…", "Puts one of the game's icons in, at the cursor");
    let back = Button::new("string-revert", "Put back", "Drops this draft and shows the saved words")
        .off((!drafted).then_some("There is no draft to put back"));
    let height = size::button();
    let face = icons.natural(ui);
    let back_w = back.natural(ui);
    let sizes = [[face, height], [size::ICON, height], [size::ICON, height], [size::ICON, height], [size::ICON, height], [back_w, height]];
    let mut inserted = None;
    let mut reset = false;
    let mut draw = |n, cell: Area| match n {
        0 => {
            if icons.width(cell.width()).show(ui) {
                menu::open_below(ui, ICONS, false);
            }
            if let Some(_list) = menu::popup(ui, ICONS) {
                inserted = pick(ui, sheet, why);
            }
        }
        1..=4 => {
            let unit = 0xe100 + n as u16 - 1;
            if quick(ui, cell, sheet, unit) {
                inserted = Some(unit);
            }
        }
        _ => reset = back.width(cell.width()).show(ui),
    };
    let need = sizes.iter().map(|size| size[0]).sum::<f32>() + (sizes.len() - 1) as f32 * space::ICON;
    if width >= need {
        let cells = [Len::Is(face), Len::Is(size::ICON), Len::Is(size::ICON), Len::Is(size::ICON), Len::Is(size::ICON), Len::REST, Len::Is(back_w)];
        layout::across(ui, [width, height], &cells, space::ICON, |n, cell| match n {
            0..=4 => draw(n, cell),
            6 => draw(5, cell),
            _ => {}
        });
    } else {
        layout::flow(ui, width, [space::ICON; 2], &sizes, draw);
    }
    (inserted, reset)
}

impl Strings {
    /// The pane of the string that is picked.
    pub(super) fn string(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let Some(picked) = self.line().cloned() else {
            return words_in(ui, "Pick a string to change its words.");
        };
        let key = self.of.key(&picked.id);
        let draft = cx.app.string_drafts.get(&key);
        self.field.follow(&key, draft.unwrap_or(&picked.text));
        let drafted = draft.is_some();
        let mut does = None;
        let mut language = None;
        Area::here(ui, room).scroll(ui, "##string-side", |column| column.put(|_| {
            let sheet = self.icons.sheet(cx);
            fact(ui, "string-name", "Name", "The name the game finds it by", &picked.name);
            fact(ui, "string-table", "Table", &picked.table, &picked.table);
            let selected = self.of.language.parse::<Language>().unwrap_or(Language::English);
            fact(ui, "string-lang", "Language", "The language of the words below", super::language_name(selected));

            let long = units(&self.field.said);
            if opens(ui, "string-words", "Words", &format!("{long} of {MOST}"), &mut self.bands.words) {
                layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |inner| {
                    inner.gap(space::GROUP);
                    let changed = inner.band(size::WORDS_FIELD, |slot| {
                        if std::mem::take(&mut self.field.next) {
                            ui.set_keyboard_focus_here();
                        }
                        let tip = Tip::new("Words", "What the game shows. An icon stands here by its code");
                        let id = format!("string-words-{}", picked.id);
                        area_at(ui, &id, tip, &mut self.field.typed, slot.size(), &mut self.field.caret)
                    }).unwrap_or_default();
                    let (inserted, reset) = inner.put(|width| word_tools(ui, width, sheet, self.icons.why(), drafted));
                    if reset {
                        does = Some(Does::PutBack);
                    }
                    if let Some(unit) = inserted {
                        cx.app.string_drafts.seal();
                        self.field.insert(unit);
                    }
                    if changed || inserted.is_some() {
                        self.field.said = glyph_set::from_tokens(&self.field.typed);
                        let said = Some(self.field.said.clone()).filter(|said| *said != picked.text);
                        cx.app.string_drafts.typed(&key, said, &picked.text, &picked.name);
                        super::draft_changed(cx.app);
                    }
                    if let Some(why) = too_long(units(&self.field.said)) {
                        inner.put(|_| says(ui, Level::Error, &why));
                    }
                    inner.put(|_| words::muted(ui, "In the game"));
                    preview(ui, inner, sheet, &self.field.said, true);
                }));
            }
            if let Some(why) = &self.wrong {
                says(ui, Level::Error, why);
            }

            let own = picked.own.as_ref().unwrap_or(&picked.text);
            if self.field.said != *own && opens(ui, "string-game", "The game’s words", "", &mut self.bands.game) {
                layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |inner| {
                    preview(ui, inner, sheet, own, false);
                    inner.put(|_| {
                        if Button::new("string-own", "Use them", "Restores the game's words. Undo brings yours back").show(ui) {
                            does = Some(if picked.own.is_some() { Does::GamesOwn } else { Does::PutBack });
                        }
                    });
                }));
            }

            let count = picked.languages.iter().flatten().count();
            if opens(ui, "string-languages", "Languages", &count.to_string(), &mut self.bands.languages) {
                for lang in Language::ALL {
                    let Some(saved) = &picked.languages[lang as usize] else { continue };
                    let key = DraftKey { language: lang.code().to_owned(), ..key.clone() };
                    let draft = cx.app.string_drafts.get(&key);
                    let said = draft.unwrap_or(saved).lines().next().unwrap_or_default();
                    let label = super::language_name(lang);
                    let shows = letters_show(said);
                    let note = match (draft.is_some(), shows) {
                        (true, _) => "Not saved".to_owned(),
                        (false, true) => glyph_set::to_tokens(said),
                        (false, false) => "On disc".to_owned(),
                    };
                    let detail = if shows {
                        format!("Edit the {label} words. {}", glyph_set::to_tokens(said))
                    } else {
                        format!("Edit the {label} words. ick's own font has no letters to show them here")
                    };
                    let hit = Row::new(&format!("string-lang-{}", lang.code()), label)
                        .list().note(&note).does(&detail).selected(selected == lang, cx.focused).show(ui);
                    if hit.clicked || hit.opened {
                        language = Some(lang);
                    }
                }
            }
            #[cfg(any(feature = "native", feature = "web-screens"))]
            self.used_by(cx);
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
        }));
        if let Some(does) = does {
            self.run(cx, does);
        }
        if let Some(language) = language {
            self.language = Some(language);
            self.go = true;
            self.bands.words = true;
        }
    }

    /// The pane of every string that is not saved, by what Save would
    /// write.
    pub(super) fn unsaved(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let groups = cx.app.string_drafts.groups();
        let (mut go, mut save) = (None, None);
        Area::here(ui, room).scroll(ui, "##strings-unsaved", |column| column.put(|_| {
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
                        super::draft_changed(cx.app);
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
                        super::draft_changed(cx.app);
                    }
                    None => {}
                }
            }
        }));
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
