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
    pub icon: Option<Icon>,
    /// Work under way: how much is done, or `Some(None)` for work that
    /// cannot say.
    pub work: Option<Option<f32>>,
}

/// The room a [`Status`]'s work takes for its bar.
const WORK_W: f32 = 48.0;

/// The status bar, `width` wide: what the pointer would do at the left,
/// then `right` from the window's edge in. The one pressed.
pub(crate) fn status(ui: &Ui, width: f32, hint: &str, right: &[Status<'_>]) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    wash(&dl, [x, y], [x + width, y + size::STATUS], t::ACCENT);
    let mut end = x + width;
    let mut hit = None;
    for (n, part) in right.iter().enumerate().rev() {
        let icon_w = if part.icon.is_some() { size::ICON + space::ICON } else { 0.0 };
        let work_w = if part.work.is_some() { WORK_W + space::WORD } else { 0.0 };
        let w = (ui.calc_text_size(part.words)[0] + icon_w + work_w + 2.0 * space::WORD).ceil();
        if end - w < x + 120.0 {
            continue;
        }
        end -= w;
        ui.set_cursor_screen_pos([end, y]);
        if part.acts {
            let on = tight(ui, || touch(ui, &label(part.words, part.id), [w, size::STATUS], &Tip::new(part.words, part.does)));
            fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::ON_ACCENT_HOVER, t::ACCENT_PRESS));
            on.ring(ui, &dl, true);
            if on.clicked {
                hit = Some(n);
            }
        }
        let mut at = end + space::WORD;
        if let Some(icon) = part.icon {
            icon::draw(ui, icon, [at, y + ((size::STATUS - size::ICON) * 0.5).floor()]);
            at += icon_w;
        }
        if let Some(done) = part.work {
            let mid = (y + size::STATUS * 0.5).round();
            let (a, b) = ([at, mid - 2.0], [at + WORK_W, mid + 2.0]);
            fill(&dl, a, b, t::ACCENT_PRESS);
            let (from, to) = match done {
                Some(done) => (0.0, done.clamp(0.0, 1.0)),
                None => {
                    crate::perf::keep_drawing("status work");
                    let on = (ui.time() % 1.4 / 1.4) as f32 * 1.3;
                    ((on - 0.3).max(0.0), on.min(1.0))
                }
            };
            fill(&dl, [a[0] + WORK_W * from, a[1]], [a[0] + WORK_W * to, b[1]], t::ON_SELECTED);
            at += work_w;
        }
        text(ui, &dl, at, y, size::STATUS, w, t::ON_SELECTED, part.words);
    }
    text(ui, &dl, x + space::EDGE, y, size::STATUS, end - x - space::WORD, t::ON_SELECTED, hint);
    end_at(ui, [x, y + size::STATUS]);
    hit
}

/// The box that opens the command pane: `hint`, its key and the glass.
/// Whether it was pressed. It is a button: the typing happens in the pane.
pub(crate) fn find(ui: &Ui, id: &str, hint: &str, tip: &Tip<'_>, width: f32) -> bool {
    let on = touch(ui, &label(hint, id), [width, size::SEARCH], tip);
    let dl = theme::paint();
    fill(&dl, on.min, on.max, on.ease(t::FIELD, t::FIELD_HOVER, t::FIELD_HOVER));
    line(&dl, on.min, on.max, on.ease(t::FIELD_LINE, t::ACCENT, t::ACCENT));
    let glass = on.max[0] - size::SEARCH + 4.0;
    icon::draw_at(ui, Icon::Search, [glass, on.min[1] + 4.0], 14.0, 1.0);
    let chord = tip.key.chord();
    let cap = ui.calc_text_size(&chord)[0] + 2.0 * space::ICON;
    let mut end = glass - space::ICON;
    if !chord.is_empty() && width > 140.0 {
        let a = [end - cap, on.min[1] + 3.0];
        let b = [end, on.max[1] - 3.0];
        fill(&dl, a, b, t::BUTTON);
        text(ui, &dl, a[0] + space::ICON, a[1], b[1] - a[1], cap, t::LABEL, &chord);
        end = a[0] - space::ICON;
    }
    text(ui, &dl, on.min[0] + space::FIELD + 1.0, on.min[1], size::SEARCH, end - on.min[0], t::DIM, hint);
    on.ring(ui, &dl, false);
    on.clicked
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
