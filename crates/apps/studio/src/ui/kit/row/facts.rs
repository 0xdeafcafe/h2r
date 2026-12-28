//! A label and a wrapped fact, optionally opening the source of the fact.

use dear_imgui_rs::Ui;

use crate::theme;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, touch};

/// A key-value row whose whole value is visible.
pub fn kv(ui: &Ui, label: &str, value: &str) {
    draw(ui, None, label, value);
}

/// A key-value row that opens the source of the value.
pub fn kv_link(ui: &Ui, id: &str, label: &str, value: &str) -> bool {
    draw(ui, Some(id), label, value)
}

fn draw(ui: &Ui, id: Option<&str>, label: &str, value: &str) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let [min, max] = size::FACT_LABEL;
    let col = (w * 0.34).clamp(min, max).min(w * 0.5);
    let lines = crate::ui::kit::words::wrap_lines(ui, value, (w - col).max(size::field()));
    let line = ui.text_line_height();
    let h = (lines.len().max(1) as f32 * line + 2.0 * space::FACT_ROW).max(crate::ui::kit::tokens::size::BADGE);
    let on = id.map(|id| {
        let name = if value.is_empty() { "Source" } else { value };
        let tip = Tip::new(name, "Opens it").note(label);
        touch(ui, &theme::hidden(id), [w, h], &tip)
    });
    if on.is_none() {
        ui.dummy([w, h]);
    } else if on.as_ref().is_some_and(|on| on.id == 0) {
        return false;
    }
    let dl = theme::paint();
    if let Some(on) = &on {
        if on.hovered || on.held {
            fill(&dl, [x - space::FIELD, y], on.max, on.ease(t::WINDOW, theme::HOVER, t::BUTTON_PRESS));
        }
        on.ring(ui, &dl, false);
    }
    let top = y + space::FACT_ROW;
    dl.add_text([x, top], theme::ink(t::DIM), crate::ui::kit::words::fit(ui, label, col - space::word()));
    for (i, words) in lines.iter().enumerate() {
        dl.add_text([x + col, top + i as f32 * line], theme::ink(t::TEXT), words);
    }
    on.is_some_and(|on| on.clicked)
}

/// A group's eye: shown while the row is under the pointer or the group
/// is hidden, struck through while hidden. Whether it was clicked.
pub(crate) fn eye_button(ui: &Ui, key: &str, width: f32, on: bool, row_hovered: bool) -> bool {
    let h = crate::ui::kit::tokens::density::control_h();
    let [x, y] = ui.cursor_screen_pos();
    let tip = Tip::new("Visibility", if on { "Hide in the World" } else { "Show in the World" });
    let hit = super::super::touch::touch(ui, &format!("##eye-{key}"), [width, h], &tip);
    let hovered = hit.hovered;
    if !on || row_hovered || hovered {
        let ink = theme::ink(if hovered { theme::TEXT } else if on { theme::DIM } else { theme::FAINT });
        let dl = theme::paint();
        let gw = ui.calc_text_size(theme::icon::EYE)[0];
        let ty = (y + (h - ui.text_line_height()) * 0.5).round();
        dl.add_text([(x + (width - gw) * 0.5).round(), ty], ink, theme::icon::EYE);
        if !on {
            dl.add_line([x + 3.0, y + h - 5.0], [x + width - 3.0, y + 5.0], ink).thickness(1.5).build();
        }
    }
    hit.ring(ui, &theme::paint(), false);
    hit.clicked
}

/// `cells` as a grid: labels dim, values in the text colour cut to their
/// cell, row by row across as many columns as fit. A hover on a cell
/// shows its tooltip, or a cut value whole.
pub(crate) fn grid(ui: &Ui, cells: &[(&str, String, Option<String>)]) {
    const FACT_W: f32 = 240.0;
    let gap = space::edge();
    let row_gap = 6.0;
    let avail = ui.content_region_avail()[0].max(FACT_W);
    let columns = ((avail / FACT_W).floor() as usize).clamp(1, cells.len().max(1));
    let label_w = cells.iter().map(|(l, ..)| ui.calc_text_size(l)[0]).fold(0.0, f32::max).ceil() + 2.0 * gap;
    let line = ui.text_line_height();
    let [x0, y0] = ui.cursor_screen_pos();
    for (i, (label, value, tip)) in cells.iter().enumerate() {
        let (column, row) = (i % columns, i / columns);
        let at = [x0 + column as f32 * FACT_W, y0 + row as f32 * (line + row_gap)];
        let room = FACT_W - label_w - gap;
        let shown = crate::ui::kit::overlay::fit_text(ui, value, room);
        let dl = theme::paint();
        dl.add_text(at, crate::theme::ink(theme::DIM), label);
        dl.add_text([at[0] + label_w, at[1]], crate::theme::ink(theme::TEXT), &shown);
        drop(dl);
        if ui.is_mouse_hovering_rect(at, [at[0] + FACT_W, at[1] + line]) {
            match (tip, shown != *value) {
                (Some(t), true) => crate::ui::kit::tips::tooltip_data_now(ui, &[value.as_str(), t.as_str()]),
                (Some(t), false) => ui.tooltip_text(t),
                (None, true) => ui.tooltip_text(value),
                (None, false) => {}
            }
        }
    }
    let rows = cells.len().div_ceil(columns);
    ui.dummy([(columns as f32 * FACT_W).min(avail), rows as f32 * (line + row_gap) - row_gap]);
}
