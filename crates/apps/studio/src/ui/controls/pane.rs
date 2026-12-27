//! A workspace's controls: worded inspector tabs, and a labelled value row
//! whose number sits beside the bar.
use dear_imgui_rs::Ui;

use super::{Kind, record};
use crate::theme::{self, ValueBar};

/// `colour` at the style's alpha (a disabled block greys it).
fn ink(ui: &Ui, colour: [f32; 4]) -> [f32; 4] {
    theme::faded(colour, ui.clone_style().alpha())
}

/// An inspector's sections as worded tabs sharing the width: the current one
/// bright with the accent underline, the others dim, a hairline under all.
/// They are the page's sections, so they record as tools, as
/// [`super::icon_tabs`] do. The index clicked.
pub fn section_tabs(ui: &Ui, id: &str, names: &[&str], selected: usize) -> Option<usize> {
    let h = theme::control_h() + 4.0;
    let [x0, y0] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0].max(1.0);
    let words: f32 = names.iter().map(|n| ui.calc_text_size(n)[0]).sum();
    let spare = (width - words).max(0.0) / names.len().max(1) as f32;
    // The hairline first, so the 2 pt accent of the current tab sits on
    // it whole, 1 pt clear of it, as the document tabs' does.
    theme::paint().add_line([x0, y0 + h - 0.5], [x0 + width, y0 + h - 0.5], theme::RULE).build();
    let mut picked = None;
    let mut x = x0;
    for (i, name) in names.iter().enumerate() {
        let w = ui.calc_text_size(name)[0] + spare;
        ui.set_cursor_screen_pos([x, y0]);
        let label = format!("{name}###{id}-{i}");
        let (clicked, hovered, held) = theme::press_box(ui, &label, [w, h]);
        let on = i == selected;
        let dl = theme::paint();
        if (hovered || held) && !on {
            dl.add_rect([x + 1.0, y0 + 2.0], [x + w - 1.0, y0 + h - 3.0], ink(ui, theme::HOVER))
                .rounding(theme::CONTROL_R)
                .filled(true)
                .build();
        }
        // The current tab's label in Medium, centred in its tab as the
        // others are, so its centre stays put when it is picked.
        let medium = on.then(|| theme::push_medium(ui)).flatten();
        let tw = ui.calc_text_size(name)[0];
        let ty = y0 + ((h - ui.text_line_height()) * 0.5).round() - 1.0;
        dl.add_text([(x + (w - tw) * 0.5).round(), ty], ink(ui, if on || hovered { theme::TEXT } else { theme::DIM }), name);
        drop(medium);
        if on {
            dl.add_rect([x + 6.0, y0 + h - 3.0], [x + w - 6.0, y0 + h - 1.0], ink(ui, theme::ACCENT)).filled(true).build();
        }
        theme::nav_ring(ui);
        record(Kind::Tool, &label);
        if clicked && !on {
            picked = Some(i);
        }
        x += w;
    }
    ui.set_cursor_screen_pos([x0, y0 + h + theme::space().item_spacing[1]]);
    ui.dummy([0.0, 0.0]);
    picked
}

/// Between a value row's name and its bar, and its bar and its number.
const ROW_GAP: f32 = 8.0;
/// The room a value row keeps for its number, however short.
const NUMBER_MIN_W: f32 = 72.0;
/// The narrowest bar beside a name: a row with less puts its name on a
/// line of its own above the bar.
const MIN_BAR_W: f32 = 60.0;

/// One labelled value of an inspector: the name in its column
/// (`label_w`, measured with [`super::field_column`] for a group), the
/// bar, and the number with its unit at the right, always shown. A name
/// wider than its column, or a row too narrow for the bar, puts the name
/// on its own line above the bar, so neither is cut. Whether the value
/// moved.
pub fn value_row(ui: &Ui, id: &str, name: &str, v: &mut f32, bar: ValueBar<'_>, label_w: f32) -> bool {
    let width = ui.content_region_avail()[0];
    let number = shown_number(*v, bar.decimals, bar.unit);
    let number_w = NUMBER_MIN_W.max(ui.calc_text_size(&number)[0]);
    let gutter = theme::space().frame_padding[0];
    let beside = name_beside(width, label_w, ui.calc_text_size(name)[0] + gutter, number_w);
    if !beside {
        let _wrap = ui.push_text_wrap_pos(0.0);
        ui.text_colored(theme::DIM, name);
    }
    let label_w = if beside { label_w } else { 0.0 };
    let [x, y] = ui.cursor_screen_pos();
    let h = theme::control_h();
    let ty = y + ((h - ui.text_line_height()) * 0.5).round();
    if beside {
        theme::paint().add_text([x, ty], ink(ui, theme::DIM), name);
    }
    ui.set_cursor_screen_pos([x + label_w, y]);
    let bar_w = (width - label_w - number_w - ROW_GAP).max(40.0);
    let changed = super::value_bar(ui, id, v, bar_w, ValueBar { label: "", ..bar });
    crate::ui::kit::tips::called(name);
    let number = shown_number(*v, bar.decimals, bar.unit);
    let nw = ui.calc_text_size(&number)[0];
    theme::paint().add_text([x + width - nw, ty], ink(ui, theme::TEXT), &number);
    // The bar stays the last item, so the caller can ask whether it is held;
    // the next row starts under it.
    changed
}

/// Whether a value row's name fits beside its bar: `name_w`, its gutter
/// included (as [`super::field_column`] measures it), within its column,
/// and at least [`MIN_BAR_W`] of bar between it and the number.
fn name_beside(width: f32, label_w: f32, name_w: f32, number_w: f32) -> bool {
    name_w <= label_w.ceil() && width - label_w - number_w - ROW_GAP >= MIN_BAR_W
}

/// `v` with its decimals and unit, as a row shows it: the thousands of a
/// whole part over 9999 grouped by commas (`125,000.0 lx`), as
/// [`theme::thousands`] groups a count.
pub fn shown_number(v: f32, decimals: usize, unit: &str) -> String {
    let n = grouped(&format!("{v:.decimals$}"));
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
pub fn row_label(ui: &Ui, name: &str, label_w: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let h = theme::control_h();
    let ty = y + ((h - ui.text_line_height()) * 0.5).round();
    theme::paint().add_text([x, ty], ink(ui, theme::DIM), theme::fit(ui, name, label_w - 8.0));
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
        assert!(!name_beside(100.0 + 72.0 + ROW_GAP + MIN_BAR_W - 1.0, 100.0, 40.0, 72.0));
        assert!(name_beside(100.0 + 72.0 + ROW_GAP + MIN_BAR_W, 100.0, 40.0, 72.0));
    }
}
