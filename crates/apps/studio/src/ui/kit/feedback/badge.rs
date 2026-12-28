//! Square badges, their frames and small status marks.

use dear_imgui_rs::Ui;

use crate::theme::{self, Paint};

use super::super::tokens::{size, space};

/// Paint a square face using colours already resolved by the caller.
pub(crate) fn face(dl: &Paint, min: [f32; 2], max: [f32; 2], fill: Option<[f32; 4]>, edge: Option<[f32; 4]>) {
    if let Some(colour) = fill {
        dl.add_rect(min, max, colour).filled(true).build();
    }
    if let Some(colour) = edge {
        dl.add_rect(min.map(|at| at + 0.5), max.map(|at| at - 0.5), colour).build();
    }
}

/// A status dot at the given centre and radius.
pub(crate) fn dot(dl: &Paint, centre: [f32; 2], radius: f32, ink: [f32; 4], filled: bool) {
    dl.add_circle(centre, radius, ink).filled(filled).build();
}

/// The width of a passive badge, including both side insets.
pub(crate) fn width(ui: &Ui, text: &str) -> f32 {
    crate::ui::kit::words::caption_width(ui, text) + 2.0 * space::BADGE
}

/// A passive badge aligned with the text of the current row.
pub(crate) fn badge(ui: &Ui, colour: [f32; 4], text: &str) {
    let [x, line_top] = ui.cursor_screen_pos();
    let base = line_text_offset();
    let y = if base > 0.0 {
        line_top + (base + ui.text_line_height() * 0.5 - size::BADGE * 0.5).round().max(0.0)
    } else {
        line_top
    };
    let width = at(ui, [x, y], colour, text);
    ui.dummy([width, size::BADGE]);
}

/// The same badge at a screen point, without advancing layout.
pub(crate) fn at(ui: &Ui, min: [f32; 2], colour: [f32; 4], text: &str) -> f32 {
    let w = width(ui, text);
    let [x, y] = min;
    let dl = theme::paint();
    face(&dl, min, [x + w, y + size::BADGE], None, Some(theme::ink(theme::RULE_STRONG)));
    let ty = y + (size::BADGE - theme::CAPTION_SIZE) * 0.5;
    crate::ui::kit::words::caption_text(ui, &dl, [x + space::BADGE, ty], theme::ink(colour), text);
    w
}

/// A badge at a picture's top right, over a filled square face.
pub(crate) fn over(ui: &Ui, dl: &Paint, corner: [f32; 2], colour: [f32; 4], background: [f32; 4], text: &str) {
    let _caption = crate::ui::kit::words::push_caption(ui);
    let w = ui.calc_text_size(text)[0] + 2.0 * space::BADGE;
    let min = [(corner[0] - w).round(), corner[1]];
    face(dl, min, [corner[0], corner[1] + size::BADGE], Some(theme::ink(background)), None);
    let ty = min[1] + ((size::BADGE - ui.text_line_height()) * 0.5).round();
    dl.add_text([min[0] + space::BADGE, ty], theme::ink(colour), text);
}

fn line_text_offset() -> f32 {
    // SAFETY: reads the current window on the UI thread; null outside one.
    unsafe {
        let window = dear_imgui_rs::sys::igGetCurrentWindow();
        if window.is_null() { 0.0 } else { (*window).DC.CurrLineTextBaseOffset }
    }
}

/// Width of a key cap and its action's words, without any following gap.
pub(crate) fn key_hint_width(ui: &Ui, key: &str, what: &str) -> f32 {
    crate::ui::kit::words::caption_width(ui, key) + 2.0 * space::FIELD + space::icon() + ui.calc_text_size(what)[0]
}

/// A passive key cap followed by the name of its action.
pub(crate) fn key_hint(ui: &Ui, key: &str, what: &str) {
    let kw = crate::ui::kit::words::caption_width(ui, key) + 2.0 * space::FIELD;
    let [x, y] = ui.cursor_screen_pos();
    let h = crate::ui::kit::tokens::density::control_h();
    ui.dummy([key_hint_width(ui, key, what), h]);
    let top = y + (h - size::BADGE) * 0.5;
    let dl = theme::paint();
    face(&dl, [x, top], [x + kw, top + size::BADGE], Some(theme::ink(theme::RAISED)), Some(theme::ink(theme::CONTROL_BORDER)));
    let ty = top + (size::BADGE - theme::CAPTION_SIZE) * 0.5;
    crate::ui::kit::words::caption_text(ui, &dl, [x + space::FIELD, ty], theme::ink(theme::TEXT), key);
    dl.add_text([x + kw + space::icon(), crate::ui::kit::words::text_top(ui, y, h)], theme::ink(theme::FAINT), what);
}
