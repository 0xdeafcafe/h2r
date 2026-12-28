//! Inspector rows with a measured label and a number beside the value bar.

use dear_imgui_rs::Ui;

use crate::theme;
use crate::ui::kit::number::{self, ValueBar};
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::tokens::{self as t, size, space};

/// One labelled value of an inspector: the name in its column
/// (`label_w`, measured with [`crate::ui::kit::form::layout::field_column`] for a group), the
/// bar, and the number with its unit at the right, always shown. A name
/// wider than its column, or a row too narrow for the bar, puts the name
/// on its own line above the bar, so neither is cut. Whether the value
/// moved.
pub(crate) fn value_row(ui: &Ui, id: &str, name: &str, v: &mut f32, bar: ValueBar<'_>, label_w: f32) -> bool {
    let width = ui.content_region_avail()[0];
    let number = shown_number(*v, bar.decimals, bar.unit);
    let number_w = size::VALUE_ROW_NUMBER.max(ui.calc_text_size(&number)[0]);
    let gutter = crate::ui::kit::tokens::density::space().frame_padding[0];
    let beside = name_beside(width, label_w, ui.calc_text_size(name)[0] + gutter, number_w);
    if !beside {
        let _wrap = ui.push_text_wrap_pos(0.0);
        crate::ui::kit::words::coloured(ui, t::DIM, name);
    }
    let label_w = if beside { label_w } else { 0.0 };
    let [x, y] = ui.cursor_screen_pos();
    let h = crate::ui::kit::tokens::density::control_h();
    let ty = y + ((h - ui.text_line_height()) * 0.5).round();
    if beside {
        theme::paint().add_text([x, ty], theme::ink(t::DIM), name);
    }
    ui.set_cursor_screen_pos([x + label_w, y]);
    let bar_w = (width - label_w - number_w - space::EDGE).max(size::VALUE_ROW_BAR);
    let changed = number::value_bar(ui, id, v, bar_w, ValueBar { label: "", ..bar });
    tips::called(name);
    let range = format!(
        "{} to {}",
        number::hint_number(bar.lo, bar.decimals, ""),
        number::hint_number(bar.hi, bar.decimals, bar.unit),
    );
    tips::last(ui, &Tip::new(name, "Drag to adjust it. Double-click to type an exact value").note(&range));
    let number = shown_number(*v, bar.decimals, bar.unit);
    let nw = ui.calc_text_size(&number)[0];
    theme::paint().add_text([x + width - nw, ty], theme::ink(t::TEXT), &number);
    // The bar stays the last item, so the caller can ask whether it is held;
    // the next row starts under it.
    changed
}

/// Whether a value row's name fits beside its bar: `name_w`, its gutter
/// included (as [`crate::ui::kit::form::layout::field_column`] measures it), within its column,
/// and at least [`size::VALUE_ROW_INLINE`] of bar between it and the number.
fn name_beside(width: f32, label_w: f32, name_w: f32, number_w: f32) -> bool {
    name_w <= label_w.ceil() && width - label_w - number_w - space::EDGE >= size::VALUE_ROW_INLINE
}

/// `v` with its decimals and unit, as a row shows it: the thousands of a
/// whole part over 9999 grouped by commas (`125,000.0 lx`), as
/// [`crate::ui::kit::words::thousands`] groups a count.
fn shown_number(v: f32, decimals: usize, unit: &str) -> String {
    let n = grouped(&crate::ui::kit::number::fixed(v, decimals));
    match unit {
        "" => n,
        "%" | "°" | "x" => format!("{n}{unit}"),
        u => format!("{n} {u}"),
    }
}

/// A formatted number with the thousands of its whole part grouped once
/// that part is over four digits. Anything not a plain number (`inf`,
/// `NaN`) comes back as it is.
fn grouped(n: &str) -> String {
    let (sign, rest) = n.strip_prefix('-').map_or(("", n), |r| ("-", r));
    let (whole, frac) = rest.split_once('.').map_or((rest, None), |(w, f)| (w, Some(f)));
    if whole.len() <= 4 || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return n.to_owned();
    }
    let mut out = String::from(sign);
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if let Some(frac) = frac {
        out.push('.');
        out.push_str(frac);
    }
    out
}

/// A name in the label column, then the caller's control on the same line.
pub(crate) fn row_label(ui: &Ui, name: &str, label_w: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let h = crate::ui::kit::tokens::density::control_h();
    let ty = y + ((h - ui.text_line_height()) * 0.5).round();
    theme::paint().add_text([x, ty], theme::ink(t::DIM), crate::ui::kit::words::fit(ui, name, label_w - space::EDGE));
    ui.set_cursor_screen_pos([x + label_w, y]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_huge_number_groups_its_thousands_and_keeps_its_unit() {
        assert_eq!(shown_number(125_000.0, 1, "lx"), "125,000.0 lx");
        assert_eq!(shown_number(-1_234_567.0, 0, ""), "-1,234,567");
        assert_eq!(shown_number(9999.0, 2, "%"), "9999.00%");
        assert_eq!(shown_number(0.5, 2, "EV"), "0.50 EV");
        assert_eq!(shown_number(f32::INFINITY, 1, ""), "inf");
    }

    #[test]
    fn a_name_goes_above_its_bar_when_cut_or_squeezed() {
        // 300 wide, a 100 column, a 72 number: 120 of bar.
        assert!(name_beside(300.0, 100.0, 100.0, 72.0));
        // The name with its gutter is wider than the column.
        assert!(!name_beside(300.0, 100.0, 101.0, 72.0));
        // Less than the narrowest bar is left.
        assert!(!name_beside(100.0 + 72.0 + space::EDGE + size::VALUE_ROW_INLINE - 1.0, 100.0, 40.0, 72.0));
        assert!(name_beside(100.0 + 72.0 + space::EDGE + size::VALUE_ROW_INLINE, 100.0, 40.0, 72.0));
    }
}
