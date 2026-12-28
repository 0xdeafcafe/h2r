//! Read-only code listings and the shared source editor.

use dear_imgui_rs::{ListClipper, Ui, WindowFlags, sys};

use super::icon::{self, Icon};
use super::tokens::{self as t, space};
use crate::app::rules_edit::{self, HoverBlock, Span};
use crate::theme::{self, Fonts};

/// The most rows the list at the caret shows before it scrolls.
const MENU_ROWS: usize = 10;

/// A hover's and a list's documentation wrap at about this many
/// characters.
const POPUP_COLUMNS: f32 = 60.0;

const NUMBER_LANE: f32 = 48.0;
const MARK_LANE: f32 = 24.0;
const MARK_SIZE: f32 = 14.0;

/// The line number and diagnostic lanes of a read-only listing. Large
/// line numbers can grow their lane without taking room from the mark.
pub(crate) fn gutter_width(ui: &Ui, lines: usize, _pad: f32) -> f32 {
    let digits = lines.to_string().len();
    number_lane(digits as f32 * ui.calc_text_size("0")[0]) + MARK_LANE
}

fn number_lane(digits_width: f32) -> f32 {
    NUMBER_LANE.max(digits_width + space::EDGE)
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
    _pad: f32,
    lh: f32,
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
        let text = (n + 1).to_string();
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

/// The list at the caret: a window of its own that never takes the
/// keyboard from the text, kept in front. `rows` are labels and details,
/// `doc` the selected row's markdown. Returns the row clicked.
#[allow(clippy::too_many_arguments)]
pub(crate) fn caret_menu(
    ui: &Ui,
    fonts: &Fonts,
    id: &str,
    at: [f32; 2],
    title: Option<&str>,
    rows: &[(&str, &str)],
    selected: usize,
    follow: bool,
    doc: &str,
) -> Option<usize> {
    let row = ui.text_line_height_with_spacing();
    let gap = ui.calc_text_size("MM")[0];
    let width = rows
        .iter()
        .map(|(label, detail)| ui.calc_text_size(label)[0] + gap + ui.calc_text_size(detail)[0])
        .fold(ui.calc_text_size("Nothing to complete")[0], f32::max)
        .min(ui.calc_text_size("M")[0] * 60.0)
        + gap;
    let doc = rules_edit::hover_blocks(doc);
    let help_width = if doc.is_empty() { 0.0 } else { popup_width(ui) };
    let work = ui.main_viewport();
    let [screen_x, screen_y] = work.work_pos();
    let [screen_w, screen_h] = work.work_size();
    let width = width.min((screen_w - help_width - gap * 3.0).max(64.0));
    let panel_rows = if doc.is_empty() { rows.len() } else { rows.len().max(4) };
    let height = row * panel_rows.clamp(1, MENU_ROWS) as f32;
    let left = at[0].min(screen_x + screen_w - width - help_width - gap * 3.0).max(screen_x);
    let top = if at[1] + height + gap > screen_y + screen_h {
        (at[1] - height - gap - row).max(screen_y)
    } else {
        at[1]
    };
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::NO_DOCKING
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING
        | WindowFlags::NO_NAV
        | WindowFlags::ALWAYS_AUTO_RESIZE;
    let mut chosen = None;
    crate::ui::kit::anchored::anchored_window(ui, id, crate::ui::kit::anchored::Host::point([left, top]), crate::ui::kit::anchored::Anchor::TopLeft, [0.0, 0.0], flags)
        .build(|| {
            // In front of the script's window, which a click on the text
            // brings forward.
            unsafe { sys::igBringWindowToDisplayFront(sys::igGetCurrentWindow()) };
            if let Some(title) = title {
                ui.text_disabled(title);
            }
            crate::ui::kit::pane::window::bounded(ui, &format!("{id}-rows"), width, row, rows.len(), MENU_ROWS, || {
                let mut clip = ListClipper::new(rows.len()).items_height(row).begin(ui);
                if follow && selected < rows.len() {
                    clip.include_item_by_index(selected);
                }
                for i in clip.iter() {
                    let Some((label, detail)) = rows.get(i) else { continue };
                    let pressed = ui
                        .selectable_config(format!("{label}##choice{i}"))
                        .selected(i == selected)
                        .build();
                    if pressed || ui.is_item_clicked() {
                        chosen = Some(i);
                    }
                    if follow && i == selected {
                        ui.set_scroll_here_y(0.5);
                    }
                    if !detail.is_empty() {
                        ui.same_line();
                        ui.text_disabled(detail);
                    }
                }
            });
            if !doc.is_empty() {
                ui.same_line();
                crate::ui::kit::pane::window::bounded(ui, &format!("{id}-help"), help_width, row, panel_rows, MENU_ROWS, || {
                    doc_blocks(ui, fonts, &doc, (help_width - gap).max(32.0));
                });
            }
        });
    chosen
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

#[path = "code/mod.rs"]
mod editor;
pub(crate) use editor::{Command, Editor, Fault, FaultAction, View, end_frame, menu_edit, text_owner};
