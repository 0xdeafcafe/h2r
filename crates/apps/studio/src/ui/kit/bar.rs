//! Bars: a toolbar and its groups, the strip of tools beside the picture,
//! the status bar, and the glass panels that float over the 3D view.

use dear_imgui_rs::{StyleVar, Ui};

use super::icon::{self, Icon};
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, label, line, text, tight, touch, wash};
use crate::theme;

/// The ground of a bar `width` wide and `height` tall. The cursor goes to
/// where its first tool sits.
pub(crate) fn ground(ui: &Ui, width: f32, height: f32) {
    let [x, y] = ui.cursor_screen_pos();
    wash(&theme::paint(), [x, y], [x + width, y + height], t::WINDOW);
    ui.set_cursor_screen_pos([x + space::ICON, y + ((height - size::TOOL) * 0.5).floor()]);
}

/// The ground of an upright strip of tools, [`size::STRIP`] wide, with
/// `tools` drawn one under another in it.
pub(crate) fn strip(ui: &Ui, height: f32, tools: impl FnOnce()) {
    let [x, y] = ui.cursor_screen_pos();
    let w = size::STRIP;
    wash(&theme::paint(), [x, y], [x + w, y + height], t::WINDOW);
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 1.0]));
    let inset = ((w - size::TOOL) * 0.5).floor();
    ui.set_cursor_screen_pos([x + inset, y + 2.0]);
    ui.group(tools);
}

/// A line between two groups of a strip, under the last tool.
pub(crate) fn strip_gap(ui: &Ui) {
    let [x, y] = ui.cursor_screen_pos();
    fill(&theme::paint(), [x + 3.0, y + 3.0], [x + size::TOOL - 3.0, y + 4.0], t::LINE);
    ui.dummy([size::TOOL, 6.0]);
}

/// The dots a group of tools begins with. The next tool goes beside it.
pub(crate) fn grip(ui: &Ui) {
    let [x, y] = ui.cursor_screen_pos();
    super::pane::grip(&theme::paint(), [x + 2.0, y + 4.0], [x + 6.0, y + size::TOOL - 4.0], t::GRIP);
    ui.dummy([8.0, size::TOOL]);
    ui.same_line_with_spacing(0.0, 0.0);
}

/// Beside the last tool.
pub(crate) fn next(ui: &Ui) {
    ui.same_line_with_spacing(0.0, 1.0);
}

/// A line between two groups of a bar, beside the last tool.
pub(crate) fn gap(ui: &Ui) {
    ui.same_line_with_spacing(0.0, space::ICON);
    let [x, y] = ui.cursor_screen_pos();
    fill(&theme::paint(), [x, y + 3.0], [x + 1.0, y + size::TOOL - 3.0], t::LINE);
    ui.dummy([1.0, size::TOOL]);
    ui.same_line_with_spacing(0.0, space::ICON);
}

/// One part of the status bar.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Status<'a> {
    pub id: &'a str,
    pub words: &'a str,
    pub does: &'a str,
    /// Pressing it goes somewhere.
    pub acts: bool,
}

/// The status bar, `width` wide: what the pointer would do at the left,
/// then `right` from the window's edge in. The one pressed.
pub(crate) fn status(ui: &Ui, width: f32, hint: &str, right: &[Status<'_>]) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    wash(&dl, [x, y], [x + width, y + size::STATUS], t::ACCENT);
    let mut end = x + width;
    let mut hit = None;
    for (n, part) in right.iter().enumerate().rev() {
        let w = (ui.calc_text_size(part.words)[0] + 2.0 * space::WORD).ceil();
        end -= w;
        if end < x + 120.0 {
            break;
        }
        ui.set_cursor_screen_pos([end, y]);
        if part.acts {
            let on = tight(ui, || touch(ui, &label(part.words, part.id), [w, size::STATUS], &Tip::new(part.words, part.does)));
            fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::ON_ACCENT_HOVER, t::ACCENT_PRESS));
            on.ring(ui, &dl, true);
            if on.clicked {
                hit = Some(n);
            }
        }
        text(ui, &dl, end + space::WORD, y, size::STATUS, w, t::ON_SELECTED, part.words);
    }
    text(ui, &dl, x + space::EDGE, y, size::STATUS, end - x - space::WORD, t::ON_SELECTED, hint);
    end_at(ui, [x, y + size::STATUS]);
    hit
}

/// A panel that floats over the 3D view, `size` big at the cursor: seen
/// through, with light along its top edge. The cursor stays.
pub(crate) fn glass(ui: &Ui, size: [f32; 2]) {
    let [x, y] = ui.cursor_screen_pos();
    let b = [x + size[0], y + size[1]];
    let dl = theme::paint();
    fill(&dl, [x, y], b, t::GLASS);
    line(&dl, [x, y], b, t::GLASS_EDGE);
    fill(&dl, [x + 1.0, y + 1.0], [b[0] - 1.0, y + 2.0], t::GLASS_EDGE);
}

/// What shows over the 3D view while a field is steered in it.
pub(crate) fn steer_note(ui: &Ui, field: &str) {
    let words = format!("Steering {field}: Return keeps it, Escape goes back");
    let w = ui.calc_text_size(&words)[0] + size::ICON + space::ICON + 2.0 * space::WORD;
    let [x, y] = ui.cursor_screen_pos();
    glass(ui, [w, size::BAND + 4.0]);
    icon::draw(ui, Icon::Steer, [x + space::WORD, y + 4.0]);
    text(ui, &theme::paint(), x + space::WORD + size::ICON + space::ICON, y, size::BAND + 4.0, w, t::TEXT, &words);
    ui.dummy([w, size::BAND + 4.0]);
}
