//! The hierarchy cues of the field panel (docs/apps/studio/editor-tags.md,
//! "The form"): the fill and accent bar that mark a row or a list's header
//! line, the rail down an open element, and the words of a section header
//! and of the line that says which element the fields below change.
//!
//! One accent ([`theme::ACCENT`], 2 points at the left edge) marks what is
//! selected: a field row, a list's header, and the rail of the element the
//! selected field is in.
use dear_imgui_rs::Ui;

use crate::theme;

/// Width of the accent bar at the left edge of a selected line.
const BAR: f32 = 2.0;
/// How far right of a list's header its element's rail runs: under the
/// fold arrow.
const RAIL_X: f32 = 8.0;
/// Between the steps of a scope line.
const STEP: &str = " \u{203a} ";

/// The dense form alternates visible field rows, including a stacked
/// control on the line under its label. Selection paints over the stripe.
pub(super) fn stripe(ui: &Ui, stacked: bool) {
    let [x, y] = ui.cursor_screen_pos();
    let height = theme::control_h() * if stacked { 2.0 } else { 1.0 };
    fill(
        ui,
        [x, y],
        [x + ui.content_region_avail()[0], y + height],
        theme::Surface::Canvas.stripe(),
    );
}

/// The line from the cursor to the right edge, one control high: its
/// selected fill and accent bar, else a faint fill under the pointer.
/// Drawn before the line's items, so they sit on it. The hover reaches
/// down over the item spacing to the next line, so the pointer never falls
/// between rows, and eases in and out (`theme::motion`).
pub(super) fn row_backdrop(ui: &Ui, selected: bool) {
    let [x, y] = ui.cursor_screen_pos();
    let max = [x + ui.content_region_avail()[0], y + ui.frame_height()];
    let reach = [max[0], max[1] + theme::space().item_spacing[1]];
    let hovered = ui.is_window_hovered() && ui.is_mouse_hovering_rect([x, y], reach);
    if selected {
        fill(ui, [x, y], max, theme::SELECT_PRESS);
        accent_bar(ui, [x, y], max[1]);
    } else {
        let key = ui.get_id("##row-backdrop").raw();
        if hovered || theme::motion::live(key) {
            let t = theme::motion::hover_key(ui, key, hovered);
            fill(ui, [x, y], max, theme::faded(theme::HOVER, t));
        }
    }
}

/// A list's header line: a band the field rows do not have, from `top` to
/// `right`.
pub(super) fn header_band(ui: &Ui, top: [f32; 2], right: f32, selected: bool) {
    if theme::tag_look::active() != theme::tag_look::Look::Cards {
        row_backdrop(ui, selected);
        return;
    }
    let max = [right, top[1] + ui.frame_height()];
    let colour = if selected {
        theme::SELECT
    } else {
        theme::RAISED_PRESS
    };
    fill(ui, top, max, colour);
    if selected {
        accent_bar(ui, top, max[1]);
    }
}

/// The rail down an open element, from under its list's header to
/// `bottom`: in the accent when the selected field is in this element.
pub(super) fn element_rail(ui: &Ui, top: [f32; 2], bottom: f32, selected: bool) {
    let x = top[0] + RAIL_X;
    let colour = if selected {
        theme::ACCENT
    } else {
        theme::RULE_STRONG
    };
    ui.get_window_draw_list()
        .add_line([x, top[1] + ui.frame_height()], [x, bottom], colour)
        .thickness(if selected { BAR } else { 1.0 })
        .build();
}

fn fill(ui: &Ui, min: [f32; 2], max: [f32; 2], colour: [f32; 4]) {
    ui.get_window_draw_list()
        .add_rect(min, max, colour)
        .filled(true)
        .build();
}

fn accent_bar(ui: &Ui, top: [f32; 2], bottom: f32) {
    fill(ui, top, [top[0] + BAR, bottom], theme::ACCENT);
}

/// The card foot keeps the bytes visible in the count, even folded.
pub(super) fn foot(rows: &[&super::Row]) -> String {
    let (mut unnamed, mut reserved, mut padding) = (0, 0, 0);
    for r in rows {
        if let tags::registry::Kind::Pad { len } = r.field.kind {
            padding += len;
        } else if super::row::storage(r) {
            reserved += 1;
        } else {
            unnamed += 1;
        }
    }
    if padding == 0 && reserved == 0 {
        return super::row::group_label(unnamed);
    }
    let mut parts = Vec::new();
    if unnamed > 0 {
        parts.push(format!("{unnamed} unnamed"));
    }
    if reserved > 0 {
        parts.push(format!("{reserved} reserved"));
    }
    if padding > 0 {
        let unit = if padding == 1 { "byte" } else { "bytes" };
        parts.push(format!("{padding} {unit} of padding"));
    }
    parts.join(" · ")
}

/// One step of a scope line: the list, the element's index as `parts[1]`
/// paths and the chips count it, and its title.
pub(super) fn step(list: &str, index: u32, title: Option<&str>) -> String {
    match title {
        Some(title) => format!("{list} {index}  {title}"),
        None => format!("{list} {index}"),
    }
}

/// The scope line over an open element: the elements it is inside, the
/// outermost first, then how many of the list's elements are picked for
/// Copy, Cut and Delete, when more than one is (the fields below still
/// change the shown one only).
pub(super) fn scope_words(steps: &[String], picked: usize) -> String {
    let mut out = steps.join(STEP);
    if picked > 1 {
        out.push_str(&format!("  \u{b7}  {picked} picked"));
    }
    out
}

/// Whether the field selected in the element with `selected` prefix
/// (`parts[1].`) is one of the element shown of the list at `path` under
/// `prefix`, and not of a list inside it.
pub(super) fn holds_selection(selected: &str, prefix: &str, path: &str, index: u32) -> bool {
    selected
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix(path))
        .is_some_and(|rest| rest == format!("[{index}]."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_line_names_every_element_it_is_inside() {
        let steps = [step("Parts", 1, Some("scope")), step("Bones", 0, None)];
        assert_eq!(scope_words(&steps, 0), "Parts 1  scope \u{203a} Bones 0");
        assert_eq!(
            scope_words(&steps[..1], 1),
            "Parts 1  scope",
            "one picked is the one shown"
        );
        assert_eq!(
            scope_words(&steps[..1], 3),
            "Parts 1  scope  \u{b7}  3 picked"
        );
    }

    #[test]
    fn only_the_innermost_element_of_the_selection_is_marked() {
        assert!(holds_selection("parts[1].", "", "parts", 1));
        assert!(
            !holds_selection("parts[0].", "", "parts", 1),
            "another element"
        );
        assert!(
            !holds_selection("parts[1].bones[0].", "", "parts", 1),
            "the inner list's"
        );
        assert!(holds_selection(
            "parts[1].bones[0].",
            "parts[1].",
            "bones",
            0
        ));
        assert!(!holds_selection("", "", "parts", 0), "a root field");
        assert!(
            !holds_selection("parts2[0].", "", "parts", 0),
            "a longer name"
        );
    }
}
