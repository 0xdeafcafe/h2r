//! The aligned field row: a label, its unit and a value, in one label column
//! shared by the rows of a group. A row too narrow for that puts the value
//! under its label, so a label is never cut.
use dear_imgui_rs::{StyleColor, Ui};

use crate::theme;

/// Between the label column and the value.
fn gutter() -> f32 {
    theme::space().frame_padding[0]
}
/// Between a label and its unit, at least.
fn unit_gap() -> f32 {
    theme::space().item_inner_spacing[0]
}
/// The narrowest a value is beside its label.
const MIN_VALUE_W: f32 = 120.0;

/// The label column that holds every `(label, unit)` of a group of rows
/// ("" for no unit). Measure it once and hand it to each [`field_row`].
pub fn field_column(ui: &Ui, fields: &[(&str, &str)]) -> f32 {
    fields
        .iter()
        .map(|(label, unit)| need(text_w(ui, label), text_w(ui, unit)))
        .fold(0.0, f32::max)
        .ceil()
}

/// One field: `label` with its faint `unit` at the end of the label column,
/// and `value` beside it, or both stacked where that does not fit. `value`
/// is given the width it has, and must submit an item; its last item stays
/// the row's last, for a tooltip or a held check.
pub fn field_row<R>(
    ui: &Ui,
    label: &str,
    unit: &str,
    column: f32,
    value: impl FnOnce(f32) -> R,
) -> R {
    let [x, y] = ui.cursor_screen_pos();
    let avail = ui.content_region_avail()[0];
    let (label_w, unit_w) = (text_w(ui, label), text_w(ui, unit));
    let Some(width) = inline_width(avail, column, need(label_w, unit_w)) else {
        {
            let _ink = ui.push_style_color(StyleColor::Text, theme::DIM);
            ui.text_wrapped(label);
        }
        if !unit.is_empty() {
            if label_w + unit_gap() + unit_w <= avail {
                ui.same_line_with_spacing(0.0, unit_gap());
            }
            ui.text_colored(theme::FAINT, unit);
        }
        return value(avail.max(1.0));
    };
    ui.align_text_to_frame_padding();
    ui.text_colored(theme::DIM, label);
    if !unit.is_empty() {
        ui.set_cursor_screen_pos([x + column - gutter() - unit_w, y]);
        ui.align_text_to_frame_padding();
        ui.text_colored(theme::FAINT, unit);
    }
    ui.set_cursor_screen_pos([x + column, y]);
    value(width)
}

fn text_w(ui: &Ui, text: &str) -> f32 {
    if text.is_empty() {
        0.0
    } else {
        ui.calc_text_size(text)[0]
    }
}

/// The column one label and unit take, the gutter included.
fn need(label_w: f32, unit_w: f32) -> f32 {
    let unit = if unit_w > 0.0 {
        unit_gap() + unit_w
    } else {
        0.0
    };
    label_w + unit + gutter()
}

/// The value's width beside its label, or `None` when the row stacks.
fn inline_width(avail: f32, column: f32, need: f32) -> Option<f32> {
    let width = avail - column;
    (need.ceil() <= column && width >= MIN_VALUE_W).then_some(width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_widens_the_column_only_when_there_is_one() {
        assert_eq!(need(40.0, 0.0), 40.0 + gutter());
        assert_eq!(need(40.0, 20.0), 40.0 + unit_gap() + 20.0 + gutter());
    }

    #[test]
    fn a_row_stacks_when_narrow_or_its_label_would_be_cut() {
        assert_eq!(inline_width(300.0, 100.0, 100.0), Some(200.0));
        assert_eq!(
            inline_width(100.0 + MIN_VALUE_W, 100.0, 80.0),
            Some(MIN_VALUE_W)
        );
        assert_eq!(inline_width(99.0 + MIN_VALUE_W, 100.0, 80.0), None);
        assert_eq!(inline_width(400.0, 100.0, 140.0), None);
    }
}
