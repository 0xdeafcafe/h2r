//! A script's text in an editor: the text widget's callback, the coloured
//! text, line numbers, marks, underlines and notes drawn under it, the list
//! at its caret and a hover's blocks. The game type script
//! (`ui::screens::game_type`) and a level's scripts (`ui::screens::script`) are both
//! made of these.
//!
//! The text widget draws its glyphs and its frame transparent
//! (`theme::HIDDEN_TEXT`), and the caller draws the frame, the highlights,
//! the coloured text and the underlines on its own draw list, which Dear
//! ImGui renders under the widget's child window. The widget keeps its own
//! cursor, selection and undo, drawn over them.
//!
//! The order matters: a multiline text widget is a child window whose
//! background is `FrameBg`, rendered after its parent's draw list. With an
//! opaque `FrameBg` that background covers anything the parent draws under
//! it, so the widget's `FrameBg` is cleared and [`frame`] paints
//! `theme::SCRIPT_FRAME` itself.

use dear_imgui_rs::{InputTextCallback, InputTextCallbackHandler, InputTextMultilineFlags, StyleColor, MouseButton, TextCallbackData, Ui, WindowFlags, sys};

use super::icon::{self, Icon};
use super::tokens::{self as t, space};
use crate::app::rules_edit::{self, Edit, HoverBlock, Mark, Span};
use crate::theme::{self, Fonts};

/// The most rows the list at the caret shows before it scrolls.
const MENU_ROWS: usize = 10;

/// A hover's and a list's documentation wrap at about this many
/// characters.
const POPUP_COLUMNS: f32 = 60.0;

const NUMBER_LANE: f32 = 48.0;
const MARK_LANE: f32 = 24.0;
const MARK_SIZE: f32 = 14.0;

/// Fixed line-number and diagnostic gutters of the script editors.
pub(crate) const SCRIPT_GUTTER: f32 = NUMBER_LANE + MARK_LANE;

/// The text widget's callback: hands it the editor's pending edit or
/// cursor move, takes the list's selected row on Enter or Tab, keeps the
/// cursor still while Up and Down move the list, and reports the cursor
/// and the last character typed.
pub(crate) struct Caret<'a> {
    pub(crate) want: &'a mut Option<usize>,
    pub(crate) edit: &'a mut Option<Edit>,
    pub(crate) cursor: &'a mut usize,
    /// The edit the list's selected row makes, taken on Enter or Tab.
    pub(crate) accept: Option<Edit>,
    pub(crate) accepted: &'a mut bool,
    /// Where to keep the cursor this frame (Up or Down moved the list).
    pub(crate) hold: Option<usize>,
    /// A character a shortcut used this frame, not to be typed.
    pub(crate) swallow: Option<char>,
    pub(crate) typed: &'a mut Option<char>,
}

impl InputTextCallbackHandler for Caret<'_> {
    fn char_filter(&mut self, c: char) -> Option<char> {
        if (c == '\n' || c == '\t') && self.accept.is_some() && !*self.accepted {
            *self.accepted = true;
            return None;
        }
        if self.swallow == Some(c) {
            self.swallow = None;
            return None;
        }
        *self.typed = Some(c);
        Some(c)
    }

    fn on_always(&mut self, mut data: TextCallbackData<'_>) {
        let accepted = if *self.accepted { self.accept.take() } else { None };
        if let Some(edit) = accepted.or_else(|| self.edit.take()) {
            take(&mut data, &edit);
        } else if let Some(at) = self.hold.take() {
            let at = boundary(data.str(), at);
            data.set_cursor_pos(at);
            data.clear_selection();
        }
        if let Some(want) = self.want.take() {
            let at = boundary(data.str(), want);
            data.set_cursor_pos(at);
            data.clear_selection();
        }
        super::field::triple_click(&mut data);
        *self.cursor = data.cursor_pos();
    }
}

/// The input beneath the painted source. The caller offers a word-specific
/// tooltip over symbols, and keeps the editor's undo and completion policy.
pub(crate) fn editor(ui: &Ui, id: &str, value: &mut String, size: [f32; 2], caret: Caret<'_>) {
    let _style = theme::Around::default()
        .colour(StyleColor::Text, theme::HIDDEN_TEXT)
        .colour(StyleColor::FrameBg, theme::HIDDEN_TEXT)
        .colour(StyleColor::FrameBgHovered, theme::HIDDEN_TEXT)
        .colour(StyleColor::FrameBgActive, theme::HIDDEN_TEXT)
        .colour(StyleColor::InputTextCursor, theme::TEXT);
    ui.indent_by(SCRIPT_GUTTER);
    ui.input_text_multiline(id, value, size)
        .flags(InputTextMultilineFlags::ALLOW_TAB_INPUT | InputTextMultilineFlags::NO_HORIZONTAL_SCROLL)
        .callback(InputTextCallback::ALWAYS | InputTextCallback::CHAR_FILTER, caret)
        .build();
    ui.unindent_by(SCRIPT_GUTTER);
    super::tips::last(ui, &super::tips::Tip::new("Source", "Edit the script. Move over a symbol to see what it does"));
}

/// `at`, clamped to the text and moved back to a character's start.
fn boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Puts an edit into the widget's buffer: the whole text when it
/// differs, then the cursor or the selection.
fn take(data: &mut TextCallbackData<'_>, edit: &Edit) {
    if data.str() != edit.text {
        let len = data.str().len();
        data.remove_chars(0, len);
        data.insert_chars(0, &edit.text);
    }
    match edit.select {
        Some((a, b)) if a < b && b <= edit.text.len() => {
            data.set_selection_start(a);
            data.set_selection_end(b);
            data.set_cursor_pos(b);
        }
        _ => {
            let at = boundary(data.str(), edit.cursor);
            data.set_cursor_pos(at);
            data.clear_selection();
        }
    }
}

/// The line number and diagnostic lanes of a read-only listing. Large
/// line numbers can grow their lane without taking room from the mark.
pub(crate) fn gutter_width(ui: &Ui, lines: usize, _pad: f32) -> f32 {
    let digits = lines.to_string().len();
    number_lane(digits as f32 * ui.calc_text_size("0")[0]) + MARK_LANE
}

fn number_lane(digits_width: f32) -> f32 {
    NUMBER_LANE.max(digits_width + space::EDGE)
}

/// How wide the text widget is in a body that scrolls sideways: the body,
/// or the widest line when that is wider.
pub(crate) fn code_width(ui: &Ui, gutter: f32, widest: f32, pad: f32) -> f32 {
    let style = ui.clone_style();
    let body = ui.window_size()[0] - 2.0 * style.window_padding()[0] - style.scrollbar_size();
    (body - gutter).max(widest + 2.0 * pad + ui.calc_text_size("MMMM")[0])
}

/// Scrolls the body so the cursor shows, both ways. A jump (`reveal`)
/// lands a third of the way down.
pub(crate) fn follow_caret(ui: &Ui, text: &str, cursor: usize, origin: [f32; 2], lh: f32, reveal: bool) {
    let [x, below] = caret_point(ui, text, cursor, origin, lh);
    let y = below - lh - 2.0;
    let [left, top] = ui.window_pos();
    let [w, h] = ui.window_size();
    let (bottom, right) = (top + h, left + w);
    if reveal && (y < top || y + lh > bottom) {
        ui.set_scroll_y((ui.scroll_y() + (y - top) - (bottom - top) / 3.0).max(0.0));
    } else if y < top {
        ui.set_scroll_y(ui.scroll_y() - (top - y) - lh);
    } else if y + lh > bottom {
        ui.set_scroll_y(ui.scroll_y() + (y + lh - bottom) + lh);
    }
    let margin = ui.calc_text_size("MMMM")[0];
    if x > right - margin {
        ui.set_scroll_x(ui.scroll_x() + x - (right - margin));
    } else if x < left + margin && ui.scroll_x() > 0.0 {
        ui.set_scroll_x((ui.scroll_x() - (left + margin - x)).max(0.0));
    }
}

/// A faint band across the cursor's line.
pub(crate) fn current_line(ui: &Ui, text: &str, cursor: usize, left: [f32; 2], right: f32, lh: f32) {
    let line = rules_edit::position_at(text, cursor).line as f32;
    let y = left[1] + line * lh;
    ui.get_window_draw_list()
        .add_rect([left[0], y], [right, y + lh], theme::ink(theme::SCRIPT_LINE))
        .filled(true)
        .build();
}

/// The line numbers, right-aligned in the column left of the text, the
/// cursor's line brighter and an icon in the next lane beside a
/// line with a problem (`marked`: the 0-based line and the severity).
/// Only the lines in view are drawn.
#[allow(clippy::too_many_arguments)]
pub(crate) fn line_numbers(
    ui: &Ui,
    source: &str,
    cursor: usize,
    marked: &[(usize, &str)],
    left: [f32; 2],
    gutter: f32,
    pad: f32,
    lh: f32,
) {
    numbered(ui, source, cursor, marked, left, gutter, pad, lh, &[]);
}

/// Folded source has gaps in its line numbers. `original` gives the
/// zero-based source line for each visible row. An empty slice means
/// that every line is present.
#[allow(clippy::too_many_arguments)]
pub(crate) fn numbered(
    ui: &Ui,
    source: &str,
    cursor: usize,
    marked: &[(usize, &str)],
    left: [f32; 2],
    gutter: f32,
    _pad: f32,
    lh: f32,
    original: &[usize],
) {
    let lines = source.split('\n').count().max(1);
    let list = theme::paint();
    let mark_x = left[0] + gutter - MARK_LANE;
    let mark_size = MARK_SIZE.min(lh);
    let number_edge = mark_x - space::EDGE;
    let top = ui.window_pos()[1];
    let bottom = top + ui.window_size()[1];
    let first = ((top - left[1]) / lh).floor().max(0.0) as usize;
    let last = (((bottom - left[1]) / lh).ceil().max(0.0) as usize).min(lines);
    let current = rules_edit::position_at(source, cursor).line as usize;
    let mut worst: Vec<Option<&str>> = vec![None; lines];
    for &(l, s) in marked {
        if let Some(w) = worst.get_mut(l)
            && (w.is_none() || s == "error")
        {
            *w = Some(s);
        }
    }
    for n in first..last {
        let text = (original.get(n).copied().unwrap_or(n) + 1).to_string();
        let y = left[1] + n as f32 * lh;
        let x = number_edge - ui.calc_text_size(&text)[0];
        let colour = if n == current {
            theme::TEXT
        } else {
            t::LINE_NUMBER
        };
        list.add_text([x, y], theme::ink(colour), &text);
        if let Some(severity) = worst[n] {
            let icon = match severity {
                "error" => Icon::Error,
                "warning" => Icon::Warning,
                _ => Icon::Info,
            };
            icon::draw_on(ui, &list, icon, [mark_x, y + (lh - mark_size) * 0.5], mark_size, 1.0);
        }
    }
}

/// The text area's frame, under the widget.
pub(crate) fn frame(ui: &Ui, min: [f32; 2], max: [f32; 2]) {
    let rounding = ui.clone_style().frame_rounding();
    ui.get_window_draw_list()
        .add_rect(min, max, theme::ink(theme::SCRIPT_FRAME))
        .rounding(rounding)
        .filled(true)
        .build();
}

/// A soft box behind each use of the name at the cursor.
pub(crate) fn highlight(ui: &Ui, text: &str, marks: &[Mark], origin: [f32; 2], lh: f32) {
    if marks.len() < 2 {
        return;
    }
    let list = ui.get_window_draw_list();
    let lines: Vec<&str> = text.split('\n').collect();
    for m in marks {
        let Some(line) = lines.get(m.line) else {
            continue;
        };
        if m.end > line.len() || !line.is_char_boundary(m.start) || !line.is_char_boundary(m.end) {
            continue;
        }
        let x0 = origin[0] + ui.calc_text_size(&line[..m.start])[0];
        let x1 = origin[0] + ui.calc_text_size(&line[..m.end])[0];
        let y = origin[1] + m.line as f32 * lh;
        list.add_rect([x0, y], [x1, y + lh], theme::ink(theme::SCRIPT_MARK))
            .filled(true)
            .build();
    }
}

/// Draws the text again in the token colours: each line's runs between
/// tokens in plain text, each token in its kind's colour.
pub(crate) fn paint(ui: &Ui, text: &str, spans: &[Span], origin: [f32; 2], lh: f32) {
    let list = ui.get_window_draw_list();
    if spans.is_empty() {
        for (row, line) in text.split('\n').enumerate() {
            list.add_text([origin[0], origin[1] + row as f32 * lh], theme::ink(theme::TEXT), line);
        }
        return;
    }
    let mut by_line: Vec<Vec<&Span>> = vec![Vec::new(); text.split('\n').count()];
    for s in spans {
        if let Some(l) = by_line.get_mut(s.line) {
            l.push(s);
        }
    }
    for (n, line) in text.split('\n').enumerate() {
        let y = origin[1] + n as f32 * lh;
        let mut runs = by_line[n].clone();
        runs.sort_by_key(|s| s.start);
        let mut at = 0;
        let draw = |from: usize, to: usize, colour: [f32; 4]| {
            if from >= to || to > line.len() || !line.is_char_boundary(from) || !line.is_char_boundary(to) {
                return;
            }
            let x = origin[0] + ui.calc_text_size(&line[..from])[0];
            list.add_text([x, y], theme::ink(colour), &line[from..to]);
        };
        for s in runs {
            if s.start < at {
                continue;
            }
            draw(at, s.start, theme::TEXT);
            draw(s.start, s.end, theme::token_colour(s.kind));
            at = s.end;
        }
        draw(at, line.len(), theme::TEXT);
    }
}

/// A line under each problem's bytes (start, end, severity), to the end
/// of the line it starts on.
pub(crate) fn underline(ui: &Ui, text: &str, problems: &[(usize, usize, &str)], origin: [f32; 2], lh: f32) {
    let list = ui.get_window_draw_list();
    for &(at, end, severity) in problems {
        let at = boundary(text, at);
        let line = rules_edit::position_at(text, at).line as f32;
        let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let line_end = text[at..].find('\n').map_or(text.len(), |i| at + i);
        let end = boundary(text, end.min(line_end)).max(at);
        let x0 = origin[0] + ui.calc_text_size(&text[start..at])[0];
        // An empty range still marks a character's width.
        let x1 = if end > at {
            origin[0] + ui.calc_text_size(&text[start..end])[0]
        } else {
            x0 + ui.calc_text_size("M")[0]
        };
        let y = origin[1] + (line + 1.0) * lh - 1.0;
        list.add_line([x0, y], [x1, y], theme::ink(theme::severity_colour(severity))).thickness(1.5).build();
    }
}

/// The room between a line's text and its note, and between a note's parts.
const NOTE_GAP: &str = "  ";
const LINK_GAP: &str = "  \u{b7}  ";

/// How wide a line's note is, its gap before it included.
pub(crate) fn note_width(ui: &Ui, note: &rules_edit::LineNote) -> f32 {
    let w = |s: &str| ui.calc_text_size(s)[0];
    let mut width = w(NOTE_GAP) + w(&note.text);
    for (i, (title, _)) in note.links.iter().enumerate() {
        if i > 0 || !note.text.is_empty() {
            width += w(LINK_GAP);
        }
        width += w(title);
    }
    width
}

/// Each line's note after its text (`rules_edit::line_notes`): the hints
/// and facts faint, then the lens links in the accent, brighter under the
/// pointer while the text widget (`hovered`) is. Only the lines in view are
/// drawn. The link clicked.
pub(crate) fn draw_notes(ui: &Ui, text: &str, notes: &[rules_edit::LineNote], origin: [f32; 2], lh: f32, hovered: bool) -> Option<rules_edit::LensAction> {
    let list = ui.get_window_draw_list();
    let rows: Vec<&str> = text.split('\n').collect();
    let top = ui.window_pos()[1];
    let bottom = top + ui.window_size()[1];
    let mouse = ui.io().mouse_pos();
    let over_window = hovered;
    let mut clicked = None;
    for note in notes {
        let Some(row) = rows.get(note.line) else { continue };
        let y = origin[1] + note.line as f32 * lh;
        if y + lh < top || y > bottom {
            continue;
        }
        let mut x = origin[0] + ui.calc_text_size(row)[0] + ui.calc_text_size(NOTE_GAP)[0];
        if !note.text.is_empty() {
            list.add_text([x, y], theme::ink(theme::FAINT), &note.text);
            x += ui.calc_text_size(&note.text)[0];
        }
        for (i, (title, action)) in note.links.iter().enumerate() {
            if i > 0 || !note.text.is_empty() {
                list.add_text([x, y], theme::ink(theme::FAINT), LINK_GAP);
                x += ui.calc_text_size(LINK_GAP)[0];
            }
            let w = ui.calc_text_size(title)[0];
            let over = over_window && mouse[0] >= x && mouse[0] < x + w && mouse[1] >= y && mouse[1] < y + lh;
            list.add_text([x, y], theme::ink(if over { theme::TEXT } else { theme::ACCENT_BRIGHT }), title);
            if over {
                ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::Hand));
                if ui.is_mouse_clicked(MouseButton::Left) {
                    clicked = Some(*action);
                }
            }
            x += w;
        }
    }
    clicked
}

/// The byte of the text under a screen point.
pub(crate) fn byte_under(ui: &Ui, text: &str, origin: [f32; 2], lh: f32, at: [f32; 2]) -> usize {
    let line = ((at[1] - origin[1]) / lh).floor().max(0.0) as usize;
    let mut start = 0;
    for _ in 0..line {
        match text[start..].find('\n') {
            Some(i) => start += i + 1,
            None => return text.len(),
        }
    }
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    let row = &text[start..end];
    let x = at[0] - origin[0];
    for (i, c) in row.char_indices() {
        if ui.calc_text_size(&row[..i + c.len_utf8()])[0] > x {
            return start + i;
        }
    }
    end
}

/// The screen point under the cursor's line, where the list opens.
pub(crate) fn caret_point(ui: &Ui, text: &str, cursor: usize, origin: [f32; 2], lh: f32) -> [f32; 2] {
    let at = boundary(text, cursor);
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = text[..at].matches('\n').count();
    let x = origin[0] + ui.calc_text_size(&text[line_start..at])[0];
    [x, origin[1] + (line as f32 + 1.0) * lh + 2.0]
}

/// The list at the caret: a window of its own that never takes the
/// keyboard from the text, kept in front. `rows` carry labels, details and
/// the definition metadata for a level name.
/// `doc` the selected row's markdown. Returns the row clicked.
#[allow(clippy::too_many_arguments)]
pub(crate) fn caret_menu(
    ui: &Ui,
    fonts: &Fonts,
    id: &str,
    at: [f32; 2],
    title: Option<&str>,
    rows: &[(&str, &str, Option<&script_names::Name>)],
    selected: usize,
    follow: bool,
    doc: &str,
) -> Option<usize> {
    let row = ui.text_line_height_with_spacing();
    let gap = ui.calc_text_size("MM")[0];
    let width = rows
        .iter()
        .map(|(label, detail, name)| {
            let icon = if name.is_some() { t::size::ICON + space::ICON } else { 0.0 };
            ui.calc_text_size(label)[0] + gap + ui.calc_text_size(detail)[0] + icon
        })
        .fold(ui.calc_text_size("Nothing to complete")[0], f32::max)
        .min(ui.calc_text_size("M")[0] * 60.0)
        + gap;
    let doc = rules_edit::hover_blocks(doc);
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::NO_DOCKING
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING
        | WindowFlags::NO_NAV
        | WindowFlags::ALWAYS_AUTO_RESIZE;
    let mut chosen = None;
    crate::ui::kit::anchored::anchored_window(ui, id, crate::ui::kit::anchored::Host::point(at), crate::ui::kit::anchored::Anchor::TopLeft, [0.0, 0.0], flags)
        .build(|| {
            // In front of the script's window, which a click on the text
            // brings forward.
            unsafe { sys::igBringWindowToDisplayFront(sys::igGetCurrentWindow()) };
            if let Some(title) = title {
                ui.text_disabled(title);
            }
            crate::ui::kit::pane::window::bounded(ui, &format!("{id}-rows"), width, row, rows.len(), MENU_ROWS, || {
                for (i, (label, detail, name)) in rows.iter().enumerate() {
                    let id = format!("choice{i}");
                    let entry = super::row::Row::new(&id, label)
                        .note(detail).selected(i == selected, true).pitch(row);
                    let entry = if let Some(name) = name { entry.icon(script_name_icon(name)) } else { entry };
                    if entry.show(ui).clicked {
                        chosen = Some(i);
                    }
                    if follow && i == selected {
                        ui.set_scroll_here_y(0.5);
                    }
                }
            });
            if let Some(first) = doc.iter().find(|b| !b.code).or(doc.first()) {
                ui.separator();
                doc_blocks(ui, fonts, std::slice::from_ref(first), width.max(popup_width(ui)));
            }
        });
    chosen
}

fn script_name_icon(name: &script_names::Name) -> Icon {
    if let Some(script_names::Target::Tag { class, .. }) = &name.target
        && let Some(group) = tags::defs::parse_fourcc(class)
    {
        return crate::ui::tags::class::icon(group);
    }
    match name.kind.as_str() {
        "squad" | "squad_group" | "squad_start" | "starting_location" | "ai_order" | "ai_line" => Icon::Encounter,
        "trigger_volume" | "zone" | "area" | "ai_zone" | "ai_area" => Icon::Volume,
        "flag" | "cutscene_flag" | "objective" | "goal" => Icon::Flag,
        "cutscene_camera_point" => Icon::Camera,
        "cutscene_recording" | "animation" => Icon::Film,
        "vehicle" => Icon::Vehicle,
        "weapon" => Icon::Weapon,
        "object" => Icon::Crate,
        "scenery" => Icon::Scenery,
        "string ID" | "text key" | "cutscene_title" | "hud_message" => Icon::Text,
        "script" => Icon::Script,
        "point" | "point_set" => Icon::Path,
        _ => Icon::Label,
    }
}

/// The width a popup's text wraps at: [`POPUP_COLUMNS`] characters of
/// the current font, an average letter's width each.
pub(crate) fn popup_width(ui: &Ui) -> f32 {
    const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";
    ui.calc_text_size(LETTERS)[0] / LETTERS.len() as f32 * POPUP_COLUMNS
}

/// A hover's blocks, each wrapped at `width` from where it starts: code
/// in the monospace font and a function's colour, prose in the UI font.
/// The wrap is pushed here rather than through `Ui::text_wrapped`, which
/// wraps at the window's edge: in a tooltip that sizes itself to its
/// contents that edge is the text's own width, a word per line.
pub(crate) fn doc_blocks(ui: &Ui, fonts: &Fonts, blocks: &[HoverBlock], width: f32) {
    for b in blocks {
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
        if b.code {
            let _font = ui.push_font(fonts.code);
            crate::ui::kit::words::coloured(ui, theme::token_colour(::rules::ide::TokenKind::Function), &b.text);
        } else {
            ui.text(&b.text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "native")]
    #[test]
    fn script_font_changes_line_pitch_without_widening_glyphs() {
        use crate::headless::{Headless, ONE_CONTEXT};

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([400.0, 240.0], 1.0) else { return };
        let fonts = h.studio.fonts();
        h.draw(|ui| {
            ui.window("Script type").build(|| {
                let sample = "let score = 20";
                let body_width = {
                    let _font = ui.push_font(fonts.code);
                    ui.calc_text_size(sample)[0]
                };
                let _font = ui.push_font(fonts.editor_code);
                assert_eq!(ui.text_line_height(), 18.0);
                assert_eq!(ui.calc_text_size(sample)[0], body_width);
                assert_eq!([NUMBER_LANE, MARK_LANE], [48.0, 24.0]);
            });
        }).unwrap();
    }

    #[test]
    fn line_numbers_only_widen_their_own_lane() {
        assert_eq!(number_lane(7.0) + MARK_LANE, 72.0);
        assert_eq!(number_lane(35.0) + MARK_LANE, 72.0);
        assert_eq!(number_lane(42.0) + MARK_LANE, 74.0);
    }
}
