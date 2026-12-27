//! The script's text (docs/apps/studio/design/game-types.md, "The script"):
//! the widget and what is drawn under it, the list at its caret, its hover
//! and its keys, over `ui::kit::code`. The World's Events pane shows the
//! same text ([`text_alone`]).

use dear_imgui_rs::{InputTextCallback, InputTextMultilineFlags, Key, MouseButton, StyleColor, Ui};

use crate::app::rules_edit::{self, LensAction, MenuKind, RulesEditor};
use crate::app::{Action, App, Doc};
use crate::theme::{self, Fonts};
use crate::ui::interact;
use crate::ui::kit::code::{
    Caret, byte_under, caret_menu, caret_point, code_width, current_line, doc_blocks, draw_notes, follow_caret, frame, gutter_width,
    highlight, line_numbers, note_width, paint, popup_width, underline,
};

/// The script's text alone, `height` tall, for the World's Events pane: the
/// same text, cursor and undo as this screen's.
pub(in crate::ui) fn text_alone(ui: &Ui, app: &mut App, fonts: &Fonts, height: f32) {
    if text(ui, app, fonts, height) == Some(LensAction::Check) {
        app.rules.ask_pane = Some("check");
        app.dispatch(Action::FocusDoc(Doc::Rules));
    }
}

/// The text, `height` tall. **Run in game** on the header reloads it; the
/// check asked for there is the caller's to show.
pub(super) fn text(ui: &Ui, app: &mut App, fonts: &Fonts, height: f32) -> Option<LensAction> {
    sync_tags(app);
    let mut said = (Vec::new(), None);
    theme::code_pane(ui, "##rules-body", height, || said = editor(ui, &mut app.rules, fonts));
    for note in said.0 {
        app.info(note);
    }
    if said.1 == Some(LensAction::Run) {
        super::game::reload(app);
    }
    said.1
}

/// The tag paths a string completes with: the open map's weapons, objects,
/// sounds and music with the stock list, else the stock list alone. Rebuilt when
/// the map's tag list changes.
fn sync_tags(app: &mut App) {
    let entries = if app.session.is_open() { app.tags.tags() } else { &[] };
    let key = entries.len() as u64 ^ entries.first().map_or(0, |e| e.name.len() as u64) << 32;
    if app.rules.tags.as_ref().is_some_and(|(k, _)| *k == key) {
        return;
    }
    let mut catalog = ::rules::ide::TagCatalog::stock();
    for e in entries {
        let group = tags::defs::fourcc_text(e.group);
        let path = e.name.replace('\\', "/");
        match group.as_str() {
            "weap" => catalog.weapons.push(path.clone()),
            "snd!" => {
                catalog.sounds.push(path);
                continue;
            }
            "lsnd" => {
                catalog.music.push(path);
                continue;
            }
            _ => {}
        }
        if OBJECT_GROUPS.contains(&group.as_str()) {
            catalog.objects.push((path, group));
        }
    }
    catalog.weapons.sort();
    catalog.weapons.dedup();
    catalog.objects.sort();
    catalog.objects.dedup_by(|a, b| a.0 == b.0);
    catalog.sounds.sort();
    catalog.sounds.dedup();
    catalog.music.sort();
    catalog.music.dedup();
    app.rules.tags = Some((key, std::sync::Arc::new(catalog)));
}

/// The tag groups of object definitions a `tag` place takes.
const OBJECT_GROUPS: &[&str] = &["weap", "vehi", "eqip", "scen", "bloc", "mach", "ctrl", "bipd", "crea", "proj", "ssce", "garb"];

/// The text widget, what is drawn under it, its shortcuts, its hover and
/// the list at the caret. Returns notes for the status line (no quick
/// fix here, no declaration found) and the lens link clicked.
fn editor(ui: &Ui, r: &mut RulesEditor, fonts: &Fonts) -> (Vec<String>, Option<rules_edit::LensAction>) {
    let mut notes = Vec::new();
    // The text, its measures and the hit tests are in the code font; the
    // popups (the list, the hover) are drawn after it is popped.
    let code_font = ui.push_font_with_size(Some(fonts.code), theme::EDITOR_CODE_SIZE);
    let lh = ui.text_line_height();
    let pad = ui.clone_style().frame_padding();
    let lines = r.text.split('\n').count().max(1);
    // The widest line, with its note after it (last frame's analysis: the
    // width is wanted before the text is read again).
    let widest = {
        let rows: Vec<&str> = r.text.split('\n').collect();
        let noted = rules_edit::line_notes(&r.analysis.hints, &r.analysis.lenses)
            .iter()
            .filter_map(|n| Some(ui.calc_text_size(rows.get(n.line)?)[0] + note_width(ui, n)))
            .fold(0.0f32, f32::max);
        rows.iter().map(|l| ui.calc_text_size(l)[0]).fold(noted, f32::max)
    };
    let gutter = gutter_width(ui, lines, pad[0]);
    let width = code_width(ui, gutter, widest, pad[0]);
    // At least the panel's height, and one line more than the text, so the
    // widget never scrolls itself: the panel scrolls, and the colouring
    // stays where the glyphs are.
    let height = ((lines + 1) as f32 * lh + 2.0 * pad[1]).max(ui.content_region_avail()[1] - 1.0);

    // Shortcuts that act before the widget sees the keys.
    let io = ui.io();
    let cmd = io.key_ctrl() || io.key_super();
    let mut swallow = None;
    let mut hold = None;
    let escape = r.typing && ui.is_key_pressed(Key::Escape);
    let keep = escape.then(|| r.text.clone());
    let menu_was_open = r.menu.is_some();
    if r.typing {
        if io.key_ctrl() && ui.is_key_pressed(Key::Space) {
            swallow = Some(' ');
            if r.menu.as_ref().is_some_and(|m| m.kind == MenuKind::Completions) {
                r.menu = None;
            } else {
                r.open_completions(true);
                if r.menu.is_none() {
                    notes.push("Nothing to complete here.".to_string());
                }
            }
        }
        if cmd && ui.is_key_pressed(Key::Period) {
            swallow = Some('.');
            if let Err(why) = r.open_fixes() {
                notes.push(why);
            }
        }
        if r.menu.is_some() {
            if ui.is_key_pressed(Key::UpArrow) {
                r.menu_move(-1);
                hold = Some(r.cursor);
            }
            if ui.is_key_pressed(Key::DownArrow) {
                r.menu_move(1);
                hold = Some(r.cursor);
            }
        }
        if crate::ui::kit::rename::pressed(ui)
            && let Err(why) = r.start_rename()
        {
            notes.push(why);
        }
        if ui.is_key_pressed(Key::F12)
            && let Err(why) = r.go_to_definition(r.cursor)
        {
            notes.push(why);
        }
        if io.key_shift()
            && io.key_alt()
            && ui.is_key_pressed(Key::F)
            && let Err(why) = r.format()
        {
            notes.push(why);
        }
    }

    // A cursor put somewhere from outside the text (a problem, a symbol, a
    // definition) is brought into view.
    let reveal = std::mem::take(&mut r.reveal) || r.want_cursor.is_some();
    let pending = r.want_cursor.is_some() || r.edit.is_some();
    if pending && !r.typing && r.renaming.is_none() {
        ui.set_keyboard_focus_here();
    }
    let before_text = r.text.clone();
    let before_cursor = r.cursor;
    let accept = if r.typing { r.menu_edit() } else { None };
    let mut accepted = false;
    let mut typed = None;
    {
        let _text = ui.push_style_color(StyleColor::Text, theme::HIDDEN_TEXT);
        let _frame = ui.push_style_color(StyleColor::FrameBg, theme::HIDDEN_TEXT);
        let _frame_hovered = ui.push_style_color(StyleColor::FrameBgHovered, theme::HIDDEN_TEXT);
        let _frame_active = ui.push_style_color(StyleColor::FrameBgActive, theme::HIDDEN_TEXT);
        let _caret = ui.push_style_color(StyleColor::InputTextCursor, theme::TEXT);
        let caret = Caret {
            want: &mut r.want_cursor,
            edit: &mut r.edit,
            cursor: &mut r.cursor,
            accept,
            accepted: &mut accepted,
            hold,
            swallow,
            typed: &mut typed,
        };
        let [x, y] = ui.cursor_pos();
        ui.set_cursor_pos([x + gutter, y]);
        ui.input_text_multiline("##rules-text", &mut r.text, [width, height]) // tip: the word under the pointer has its own
            .flags(InputTextMultilineFlags::ALLOW_TAB_INPUT | InputTextMultilineFlags::NO_HORIZONTAL_SCROLL)
            .callback(InputTextCallback::ALWAYS | InputTextCallback::CHAR_FILTER, caret)
            .build();
    }
    r.typing = ui.is_item_active();
    interact::document_text(r.typing);
    let hovered = ui.is_item_hovered();
    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
    r.drawn = Some([min[0], min[1], max[0] - min[0], max[1] - min[1]]);
    let origin = [min[0] + pad[0], min[1] + pad[1]];
    r.cursor = r.cursor.min(r.text.len());

    // Escape closes the list, or leaves the text; it never throws the
    // typing away (Dear ImGui's Escape reverts a text widget).
    if let Some(kept) = keep {
        if r.text != kept {
            r.text = kept;
        }
        r.cursor = r.cursor.min(r.text.len());
        if menu_was_open {
            r.menu = None;
            r.want_cursor = Some(r.cursor);
        }
    } else if accepted {
        r.menu = None;
    } else if r.text != before_text || r.cursor != before_cursor || typed.is_some() {
        r.after_typing(typed);
    }

    r.refresh();
    frame(ui, [min[0] - gutter, min[1]], max);
    current_line(ui, &r.text, r.cursor, [min[0] - gutter, origin[1]], max[0], lh);
    let marked: Vec<(usize, &str)> = r
        .analysis
        .diagnostics
        .iter()
        .map(|d| (d.range.start.line as usize, rules_edit::severity_name(d.severity)))
        .collect();
    line_numbers(ui, &r.text, r.cursor, &marked, [min[0] - gutter, origin[1]], gutter, pad[0], lh);
    let marks = if r.typing { r.marks().to_vec() } else { Vec::new() };
    highlight(ui, &r.text, &marks, origin, lh);
    let spans = rules_edit::spans(&r.text, &r.analysis.tokens);
    paint(ui, &r.text, &spans, origin, lh);
    let under_lines: Vec<(usize, usize, &str)> = r
        .analysis
        .diagnostics
        .iter()
        .map(|d| {
            let at = rules_edit::byte_at(&r.text, d.range.start);
            let end = rules_edit::byte_at(&r.text, d.range.end);
            (at, end, rules_edit::severity_name(d.severity))
        })
        .collect();
    underline(ui, &r.text, &under_lines, origin, lh);
    let notes_now = rules_edit::line_notes(&r.analysis.hints, &r.analysis.lenses);
    let lens = draw_notes(ui, &r.text, &notes_now, origin, lh, hovered);

    // Keep the cursor in view when it moves (the panel scrolls, not the
    // widget).
    if reveal || (r.typing && r.cursor != before_cursor) {
        follow_caret(ui, &r.text, r.cursor, origin, lh, reveal);
    }

    // Cmd+click goes to the declaration.
    if hovered && cmd && ui.is_mouse_clicked(MouseButton::Left) {
        let byte = byte_under(ui, &r.text, origin, lh, ui.io().mouse_pos());
        if let Err(why) = r.go_to_definition(byte) {
            notes.push(why);
        }
    }

    let caret = caret_point(ui, &r.text, r.cursor, origin, lh);
    let under = (hovered && !ui.is_mouse_down(MouseButton::Left))
        .then(|| byte_under(ui, &r.text, origin, lh, ui.io().mouse_pos()));
    drop(code_font);
    if r.menu.is_some() {
        // The list scrolls to its selection when it opens or the selection
        // moves; the wheel scrolls it otherwise.
        let follow = hold.is_some() || !menu_was_open;
        menu(ui, r, fonts, caret, follow);
    } else if let Some(byte) = under {
        hover(ui, r, fonts, byte);
    }
    (notes, lens)
}

/// The rules editor's list: Up and Down move it, Enter or Tab takes the
/// row (`Caret`), a click takes one, Escape closes it.
fn menu(ui: &Ui, r: &mut RulesEditor, fonts: &Fonts, at: [f32; 2], follow: bool) {
    let Some(m) = &r.menu else {
        return;
    };
    let rows: Vec<(&str, &str)> = m.choices.iter().map(|c| (c.label.as_str(), c.detail.as_str())).collect();
    let title = match m.kind {
        MenuKind::Completions => None,
        MenuKind::Fixes => Some("Quick fixes"),
    };
    let doc = m.choices.get(m.selected).map_or("", |c| c.doc.as_str());
    if let Some(i) = caret_menu(ui, fonts, "##rules-menu", at, title, &rows, m.selected, follow, doc) {
        r.choose(i);
    }
}

/// The hover at a byte: the problems there, then what the language says
/// the token is.
fn hover(ui: &Ui, r: &mut RulesEditor, fonts: &Fonts, byte: usize) {
    let problems: Vec<(String, [f32; 4], bool)> = r
        .diagnostics_at(byte)
        .into_iter()
        .map(|d| {
            let severity = rules_edit::severity_name(d.severity);
            (format!("{severity}: {}", d.message), theme::severity_colour(severity), !d.fixes.is_empty())
        })
        .collect();
    let blocks = r.hover_cached(byte).map(rules_edit::hover_blocks).unwrap_or_default();
    if problems.is_empty() && blocks.is_empty() {
        return;
    }
    ui.tooltip(|| {
        let width = popup_width(ui);
        {
            let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
            for (text, colour, _) in &problems {
                ui.text_colored(*colour, text);
            }
            if problems.iter().any(|p| p.2) {
                ui.text_disabled("Cmd+. for quick fixes");
            }
        }
        if !problems.is_empty() && !blocks.is_empty() {
            ui.separator();
        }
        doc_blocks(ui, fonts, &blocks, width);
    });
}
