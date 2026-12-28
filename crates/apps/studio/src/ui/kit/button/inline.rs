//! Compact buttons that keep the complete item label used by their row.

use dear_imgui_rs::Ui;

use super::{Mark, Tool, ToolHit, box_face};
use crate::theme::{self, Chevron, Face, Press};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{finish, mid, touch};

/// Measure a document chip for a row of destinations.
pub(crate) fn chip_width(ui: &Ui, shape: &str, text: &str) -> f32 {
    chip_measure(ui, shape, text).0
}

fn chip_measure(ui: &Ui, shape: &str, text: &str) -> (f32, f32) {
    let glyph_width = ui.calc_text_size(shape)[0] + space::icon();
    let width = crate::ui::kit::words::caption_width(ui, text) + 2.0 * space::word() + glyph_width;
    (width, glyph_width)
}

/// A document link with a type glyph and caption.
pub fn chip(ui: &Ui, (shape, colour): (&str, [f32; 4]), text: &str, id: &str) -> bool {
    let h = size::BADGE;
    let (width, glyph_width) = chip_measure(ui, shape, text);
    let label = format!("   {text}###{id}");
    let name = if text.is_empty() { "Document" } else { text };
    let on = touch(ui, &label, [width, h], &Tip::new(name, "Opens this document"));
    if on.id == 0 {
        return false;
    }
    let [x, y] = on.min;
    let dl = theme::paint();
    let press = Press { selected: false, hovered: on.hovered, held: on.held };
    crate::ui::kit::touch::paint_face(&dl, on.min, on.max, Face::Well, press);
    dl.add_text([x + space::word(), crate::ui::kit::words::text_top(ui, y, h)], theme::ink(colour), shape);
    crate::ui::kit::words::caption_text(ui, &dl, [x + space::word() + glyph_width, y + (h - theme::CAPTION_SIZE) * 0.5], theme::ink(t::TEXT), text);
    if on.focused {
        crate::ui::kit::focus::focus_ring_ink(ui, t::ACCENT);
    }
    finish(ui, &dl, on.min, on.max, false, false);
    on.clicked
}

/// A checkbox in a tight row. The provided label carries the complete ID,
/// so a suffix of either kind (two or three hashes) works as before.
pub fn checkbox(ui: &Ui, label: &str, value: &mut bool) -> bool {
    let words = label.split("##").next().unwrap_or(label);
    let name = if words.is_empty() { "Setting" } else { words };
    let h = crate::ui::kit::tokens::density::control_h();
    let lead = size::CHECK + space::tab();
    let width = if words.is_empty() { h } else { lead + ui.calc_text_size(words)[0] };
    let on = touch(ui, label, [width, h], &Tip::new(name, "Turns this setting on or off"));
    if on.id == 0 {
        return false;
    }
    *value ^= on.clicked;
    let dl = theme::paint();
    let [x, y] = on.min;
    let left = if words.is_empty() { mid(x, width, size::CHECK) } else { x };
    let edge = if on.hovered || on.held { t::TEXT } else { t::DIM };
    box_face(&dl, [left, mid(y, h, size::CHECK)], Mark::Tick, *value, false, edge);
    if !words.is_empty() {
        dl.add_text([x + lead, crate::ui::kit::words::text_top(ui, y, h)], theme::ink(t::TEXT), words);
    }
    on.ring(ui, &dl, false);
    on.clicked
}

/// A step to the item beside this one, using a stroked chevron.
pub fn chevron_button(ui: &Ui, id: &str, tip: &str, dir: Chevron) -> bool {
    let name = match dir {
        Chevron::Left => "Back",
        Chevron::Right => "Forward",
        Chevron::Up => "Up",
        Chevron::Down => "Down",
    };
    let label = theme::hidden(id);
    Tool::new(id, Icon::Down, name, tip).side(crate::ui::kit::tokens::density::control_h()).answer_with(
        ui,
        &label,
        |dl, at, side, off| {
            let colour = if off {
                t::DISABLED
            } else {
                let (hovered, held) = match crate::ui::kit::touch::posed() {
                    Some(pose) => (matches!(pose, crate::ui::kit::touch::Pose::Hovered | crate::ui::kit::touch::Pose::Pressed), pose == crate::ui::kit::touch::Pose::Pressed),
                    None => (ui.is_item_hovered(), ui.is_item_active()),
                };
                theme::eased_ink(t::DIM, t::TEXT, hovered, held)
            };
            let centre = at.map(|p| p + side * 0.5);
            crate::ui::kit::icon::chevron_on(dl, centre, dir, space::CHEVRON_MARK, colour);
        },
    ) == Some(ToolHit::Run)
}
