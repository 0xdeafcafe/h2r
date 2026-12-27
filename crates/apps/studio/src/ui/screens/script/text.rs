//! The text of the definition shown (docs/apps/studio/design/scripts.md,
//! "The text"): typed in where it stands, coloured and checked as it is,
//! over `ui::kit::code`. A name is a link with Cmd held.

use dear_imgui_rs::{InputTextCallback, InputTextMultilineFlags, Key, ListClipper, MouseButton, MouseCursor, StyleColor, Ui};
use scenario_edit::layout;

use super::{Wrong, found};
use crate::app::scripts::nav::code::{self, Analysis, Language};
use crate::app::scripts::nav::{self, Draft, Goes, Key as DraftKey};
use crate::app::scripts::{Entry, Loaded, Target};
use crate::app::{App, external, rules_edit};
use crate::theme::{self, Fonts};
use crate::ui::kit::button::Button;
use crate::ui::kit::code::{
    Caret, byte_under, caret_menu, caret_point, code_width, current_line, doc_blocks, follow_caret, frame, gutter_width, line_numbers, paint, popup_width, underline,
};
use crate::ui::kit::field::{note, search};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid, scroll};
use crate::ui::kit::{bar, menu};

const INSERT: &str = "##script-insert-list";
const INSERT_W: f32 = 460.0;
const INSERT_ROWS: usize = 16;

/// The language service for the level as it is, and the last text it read.
#[derive(Default)]
pub(super) struct Code {
    /// The map, compiles, undo steps and scenario revision `language` is of.
    stamp: (String, u64, (usize, usize), u64),
    language: Option<Language>,
    /// The definition, the other definitions' headers, the text and its
    /// colours and problems.
    read: Option<(DraftKey, String, String, Analysis)>,
}

impl Code {
    /// The language, the headers ahead of `key`'s text and what `text`
    /// reads as; worked out again only when one of them changed.
    fn read(&mut self, app: &App, l: &Loaded, key: &DraftKey, text: &str) -> (&Language, &str, &Analysis) {
        let depth = app.scripts.edit.as_ref().map_or((0, 0), |d| d.depth());
        let stamp = (l.map.clone(), app.scripts.compiles, depth, app.session.world_rev());
        if self.stamp != stamp || self.language.is_none() {
            self.stamp = stamp;
            self.language = Some(Language::new(external::context(l, app.session.scenario())));
            self.read = None;
        }
        let language = self.language.as_ref().expect("built above");
        if self.read.as_ref().is_none_or(|(k, _, t, _)| k != key || t != text) {
            let ahead = match self.read.take() {
                Some((k, ahead, ..)) if k == *key => ahead,
                _ => language.declarations(l, key),
            };
            let analysis = language.source(&ahead, text).analyse();
            self.read = Some((key.clone(), ahead, text.to_owned(), analysis));
        }
        let (_, ahead, _, analysis) = self.read.as_ref().expect("read above");
        (language, ahead, analysis)
    }
}

/// What **Insert** finds and the row picked.
#[derive(Default)]
struct Insert {
    find: String,
    at: usize,
}

#[derive(Default)]
pub(super) struct Text {
    code: Code,
    insert: Insert,
    /// The call being typed, for the status bar.
    pub signature: Option<String>,
}

/// What was asked in the text.
#[derive(Default)]
pub(super) struct Said {
    /// Cmd+Return: check it.
    pub check: bool,
    /// The name clicked with Cmd held.
    pub goes: Option<Goes>,
    /// What is wrong with it as it is now.
    pub wrong: Vec<Wrong>,
}

/// Where a name goes, in words, or why nowhere.
fn describe(app: &App, l: &Loaded, e: &Entry, to: Goes) -> Result<String, String> {
    let shows = |item| l.entry(item).map_or_else(String::new, |e| format!("shows {}", e.source.name));
    let target = match to {
        Goes::Item(item) => return Ok(shows(item)),
        Goes::Link(n) => l.resolve(e.links.get(n).ok_or("the text has changed")?, app.session.scenario())?,
    };
    Ok(match target {
        Target::Item(item) => shows(item),
        Target::Placement(kind, index) => format!("selects {} {index} in the level", layout::block(kind).label),
        Target::Volume(index) => format!("selects trigger volume {index} in the level"),
        Target::Tag(_) => "opens the tag".to_owned(),
    })
}

/// The question when the level's text of it changed under changes made
/// here. How tall it is.
pub(super) fn conflict_band(ui: &Ui, w: f32, e: &Entry, d: &mut Draft) -> f32 {
    if !d.conflict {
        return 0.0;
    }
    let [x, y] = ui.cursor_screen_pos();
    bar::ground(ui, w, size::PANE_TOOLS);
    let buttons = [
        ("script-keep", "Keep mine", "Keeps the text here: Save puts it over the level's"),
        ("script-take", "Take the level's", "Puts the level's text here and lets the changes go"),
    ];
    let mut hit = [false; 2];
    for (n, (id, words, does)) in buttons.into_iter().enumerate() {
        ui.set_cursor_screen_pos([ui.cursor_screen_pos()[0], mid(y, size::PANE_TOOLS, size::FIELD)]);
        hit[n] = Button::new(id, words, does).beside_field().show(ui);
        ui.same_line_with_spacing(0.0, space::WORD);
    }
    bar::word(ui, "The level's version of it has changed too");
    end_at(ui, [x, y + size::PANE_TOOLS]);
    if hit[0] {
        d.keep(&e.source.source);
    } else if hit[1] {
        d.take_map(&e.source.source);
    }
    size::PANE_TOOLS
}

impl Text {
    pub(super) fn draw(&mut self, ui: &Ui, app: &App, fonts: &Fonts, (l, e): (&Loaded, &Entry), d: &mut Draft, height: f32) -> Said {
        let key = DraftKey::of(&l.map, e);
        let mut said = Said::default();
        theme::code_pane(ui, "##script-body", height, || said = self.editor(ui, app, fonts, (l, e, &key), d));
        said
    }

    /// The widget and what is drawn under it, its hover and the list at the
    /// caret (as you type, or Ctrl+Space).
    fn editor(&mut self, ui: &Ui, app: &App, fonts: &Fonts, (l, e, key): (&Loaded, &Entry, &DraftKey), d: &mut Draft) -> Said {
        let code_font = ui.push_font_with_size(Some(fonts.code), theme::EDITOR_CODE_SIZE);
        let lh = ui.text_line_height();
        let pad = ui.clone_style().frame_padding();
        let lines = d.text.split('\n').count().max(1);
        let widest = d.text.split('\n').map(|x| ui.calc_text_size(x)[0]).fold(0.0f32, f32::max);
        let gutter = gutter_width(ui, lines, pad[0]);
        let width = code_width(ui, gutter, widest, pad[0]);
        // One line more than the text, so the widget never scrolls itself:
        // the pane scrolls, and the colours stay where the glyphs are.
        let height = ((lines + 1) as f32 * lh + 2.0 * pad[1]).max(ui.content_region_avail()[1] - 1.0);

        let io = ui.io();
        let cmd = io.key_ctrl() || io.key_super();
        let was_typing = d.caret.typing;
        let escape = was_typing && ui.is_key_pressed(Key::Escape);
        let keep = escape.then(|| d.text.clone());
        let menu_was_open = d.caret.menu.is_some();
        let (mut swallow, mut hold) = (None, None);
        if was_typing && io.key_ctrl() && ui.is_key_pressed(Key::Space) {
            swallow = Some(' ');
            d.caret.menu = if menu_was_open {
                None
            } else {
                let (language, ahead, _) = self.code.read(app, l, key, &d.text);
                language.source(ahead, &d.text).open(d.caret.at, true)
            };
        }
        if was_typing && let Some(menu) = &mut d.caret.menu {
            for (key, by) in [(Key::UpArrow, -1), (Key::DownArrow, 1)] {
                if ui.is_key_pressed(key) {
                    menu.step(by);
                    hold = Some(d.caret.at);
                }
            }
        }
        let picked = d.caret.menu.as_ref().and_then(|m| m.choices.get(m.selected)).map(|c| c.edit.clone());
        let accept = picked.filter(|_| was_typing);

        // A change from outside the widget (an insertion, a problem) gives
        // it the keyboard and is brought into view.
        let pending = d.caret.edit.is_some();
        let reveal = std::mem::take(&mut d.caret.reveal) || pending;
        if pending && !was_typing {
            ui.set_keyboard_focus_here();
        }
        let before = (d.text.clone(), d.caret.at);
        let mut accepted = false;
        let (mut typed, mut want) = (None, None);
        let [x, y] = ui.cursor_pos();
        {
            let _text = ui.push_style_color(StyleColor::Text, theme::HIDDEN_TEXT);
            let _frame = ui.push_style_color(StyleColor::FrameBg, theme::HIDDEN_TEXT);
            let _frame_hovered = ui.push_style_color(StyleColor::FrameBgHovered, theme::HIDDEN_TEXT);
            let _frame_active = ui.push_style_color(StyleColor::FrameBgActive, theme::HIDDEN_TEXT);
            let _caret = ui.push_style_color(StyleColor::InputTextCursor, theme::TEXT);
            let caret = Caret { want: &mut want, edit: &mut d.caret.edit, cursor: &mut d.caret.at, accept, accepted: &mut accepted, hold, swallow, typed: &mut typed };
            ui.set_cursor_pos([x + gutter, y]);
            let id = format!("##script-text-{}-{}-{}", key.global, key.name, d.widget);
            ui.input_text_multiline(id, &mut d.text, [width, height]) // tip: the word under the pointer has its own
                .flags(InputTextMultilineFlags::ALLOW_TAB_INPUT | InputTextMultilineFlags::NO_HORIZONTAL_SCROLL)
                .callback(InputTextCallback::ALWAYS | InputTextCallback::CHAR_FILTER, caret)
                .build();
        }
        d.caret.typing = ui.is_item_active();
        // Cmd+Return leaves the widget in the frame it is pressed.
        let check = (d.caret.typing || ui.is_item_deactivated()) && cmd && ui.is_key_pressed(Key::Enter);
        let hovered = ui.is_item_hovered();
        let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
        let origin = [min[0] + pad[0], min[1] + pad[1]];

        // Escape closes the list, or leaves the text; it never throws the
        // typing away (Dear ImGui's Escape reverts a text widget).
        if let Some(kept) = keep {
            d.text = kept;
            d.caret.at = d.caret.at.min(d.text.len());
            if menu_was_open {
                d.caret.menu = None;
                d.caret.edit = Some(rules_edit::Edit::to(d.text.clone(), d.caret.at));
            }
        }
        d.caret.at = d.caret.at.min(d.text.len());
        while !d.text.is_char_boundary(d.caret.at) {
            d.caret.at -= 1;
        }
        let changed = d.text != before.0;
        if changed {
            d.revision += 1;
        }

        let (language, ahead, analysis) = self.code.read(app, l, key, &d.text);
        let source = language.source(ahead, &d.text);
        if accepted {
            d.caret.menu = None;
        } else if !escape && (changed || d.caret.at != before.1 || typed.is_some()) {
            d.caret.menu = source.menu(d.caret.at, typed, d.caret.menu.as_ref());
        }
        self.signature = d.caret.typing.then(|| source.signature(d.caret.at)).flatten();

        let wrong = found(app, l, e, d, analysis);
        frame(ui, [min[0] - gutter, min[1]], max);
        current_line(ui, &d.text, d.caret.at, [min[0] - gutter, origin[1]], max[0], lh);
        let marked: Vec<(usize, &str)> = wrong.iter().map(|w| (w.line, w.severity)).collect();
        line_numbers(ui, &d.text, d.caret.at, &marked, [min[0] - gutter, origin[1]], gutter, pad[0], lh);
        paint(ui, &d.text, &analysis.spans, origin, lh);
        let under: Vec<(usize, usize, &str)> = wrong.iter().map(|w| (w.from, w.to, w.severity)).collect();
        underline(ui, &d.text, &under, origin, lh);
        if reveal || (d.caret.typing && d.caret.at != before.1) {
            follow_caret(ui, &d.text, d.caret.at, origin, lh, reveal);
        }
        let at = caret_point(ui, &d.text, d.caret.at, origin, lh);
        let over = (hovered && !ui.is_mouse_down(MouseButton::Left)).then(|| byte_under(ui, &d.text, origin, lh, ui.io().mouse_pos()));
        let mut goes = None;
        if hovered && cmd {
            let to = nav::goes(l, e, &d.text, byte_under(ui, &d.text, origin, lh, ui.io().mouse_pos()));
            if to.is_some() {
                ui.set_mouse_cursor(Some(MouseCursor::Hand));
            }
            goes = to.filter(|_| ui.is_mouse_clicked(MouseButton::Left));
        }
        drop(code_font);

        let mut chosen = None;
        if let Some(menu) = &d.caret.menu {
            let rows: Vec<(&str, &str)> = menu.choices.iter().map(|c| (c.label.as_str(), c.detail.as_str())).collect();
            let doc = menu.choices.get(menu.selected).map_or("", |c| c.doc.as_str());
            let follow = hold.is_some() || !menu_was_open;
            chosen = caret_menu(ui, fonts, "##script-menu", at, None, &rows, menu.selected, follow, doc).and_then(|i| menu.choices.get(i)).map(|c| c.edit.clone());
        } else if let Some(byte) = over {
            let blocks = source.hover(byte).map(|h| rules_edit::hover_blocks(&h)).unwrap_or_default();
            let says: Vec<&Wrong> = wrong.iter().filter(|w| (w.from..=w.to).contains(&byte)).collect();
            let link = nav::goes(l, e, &d.text, byte).and_then(|to| describe(app, l, e, to).ok());
            if !says.is_empty() || !blocks.is_empty() || link.is_some() {
                ui.tooltip(|| {
                    let width = popup_width(ui);
                    let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
                    for w in &says {
                        ui.text_colored(theme::severity_colour(w.severity), &w.words);
                    }
                    doc_blocks(ui, fonts, &blocks, width);
                    if let Some(link) = &link {
                        ui.text_disabled(format!("{} {link}", theme::key_glyphs("Cmd+click")));
                    }
                });
            }
        }
        if let Some(edit) = chosen {
            d.apply(edit);
        }
        Said { check, goes, wrong }
    }

    /// The list of what can go in at the cursor, under the button just
    /// drawn; `pressed` opens it. A call goes in with its first argument
    /// selected.
    pub(super) fn insert(&mut self, ui: &Ui, app: &App, pressed: bool) {
        if pressed {
            self.insert = Insert::default();
            menu::open_below(ui, INSERT, false);
        }
        let Some(_list) = menu::popup(ui, INSERT) else { return };
        let opening = ui.is_window_appearing();
        if opening {
            ui.set_keyboard_focus_here();
        }
        let tip = Tip::new("Find what goes in", "Scripts, globals, the game's functions and the level's names").key(Bound::Own("Up, Down, Return"));
        let Self { code, insert, .. } = self;
        let mut moved = search(ui, "script-insert-find", tip, "Scripts, globals, functions and names", &mut insert.find, INSERT_W);
        if moved {
            insert.at = 0;
        }
        super::shown(app, |l, e, d| {
            let (language, ..) = code.read(app, l, &DraftKey::of(&l.map, e), &d.text);
            let all = language.insertions(l, &insert.find);
            for (key, to) in [(Key::DownArrow, insert.at + 1), (Key::UpArrow, insert.at.saturating_sub(1))] {
                if ui.is_key_pressed(key) {
                    insert.at = to.min(all.len().saturating_sub(1));
                    moved = true;
                }
            }
            let enter = !opening && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
            let mut take = enter.then_some(insert.at);
            let rows = all.len().clamp(1, INSERT_ROWS) as f32;
            scroll(ui, "##script-insert-rows", [INSERT_W, rows * size::ROW], || {
                if all.is_empty() {
                    note(ui, "Nothing has that in its name");
                }
                if moved {
                    let (row, top, h) = (insert.at as f32 * size::ROW, ui.scroll_y(), rows * size::ROW);
                    if row < top || row + size::ROW > top + h {
                        ui.set_scroll_y((row - h * 0.5).max(0.0));
                    }
                }
                let seen = ListClipper::new(all.len()).items_height(size::ROW).begin(ui);
                for n in seen.iter() {
                    let Some(item) = all.get(n) else { continue };
                    let hit = Row::new(&format!("script-insert-{n}"), &item.label).list().note(&item.detail).selected(n == insert.at, true).show(ui);
                    if hit.clicked || hit.opened {
                        take = Some(n);
                    }
                }
            });
            if let Some(item) = take.and_then(|n| all.get(n)) {
                d.apply(code::insert(&d.text, d.caret.at, &item.snippet));
                ui.close_current_popup();
            }
        });
    }
}
