//! The Properties panel's field controls (docs/apps/studio/editor-scenario.md,
//! "Properties"), one set for every placement kind: the label column
//! with its unit, help and reset mark; axis-striped X, Y, Z bars; the
//! facing dial; and the searchable value menu with swatches or glyphs.
//! The words come from [`crate::app::props`]; the inspector
//! (`ui/inspector.rs`) lays the rows out and dispatches their edits. The
//! label column narrows with a narrow panel, as the data-view kit's does,
//! and a label that does not fit it puts its value on the line under it
//! rather than being cut.
use dear_imgui_rs::{Key, MouseButton, Ui};
use scenario_edit::layout::FieldDef;

use crate::app::props;
use crate::theme::{self, ValueBar, icon};

/// The label column's widest: label, unit and reset mark.
const LABEL: f32 = 104.0;
/// The share of a narrow row the label column takes at most, as the
/// data-view kit's `controls::section_column` holds it.
const LABEL_SHARE: f32 = 0.45;
/// The narrowest a value is beside its label; a row with less stacks.
const VALUE_MIN: f32 = 120.0;
/// The widest a value menu asks to keep beside its label before the row
/// stacks it underneath; a longer name still elides inside the well.
const MENU_STACK_MAX: f32 = 200.0;
/// The reset mark's slot at the label's left, kept when there is no mark
/// so the labels never move: as wide as the narrowest control
/// (`layout_check::MIN_WIDTH`), since the mark is a button.
const MARK: f32 = 12.0;
/// Between a label and its unit.
const UNIT_GAP: f32 = theme::TIGHT;

/// Where a row's value goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// Beside the label, this far from the row's left.
    Beside(f32),
    /// On the line under the label, from the mark's slot.
    Under,
}

/// The label column of a row `avail` wide: [`LABEL`], or 45 % of a narrow
/// row.
fn column(avail: f32) -> f32 {
    LABEL.min((avail * LABEL_SHARE).round().max(1.0))
}

/// Where the value of a row `avail` wide goes when its label (mark, text
/// and unit) needs `need`: beside it while the label fits the column and
/// the value keeps [`VALUE_MIN`], else under it. A label is never cut.
fn place(avail: f32, need: f32) -> Place {
    place_for(avail, need, VALUE_MIN)
}

/// As [`place`], with a control that needs `minimum` beside the label to
/// show its value whole (a reference menu's mark, text, chevron and tools).
fn place_for(avail: f32, need: f32, minimum: f32) -> Place {
    let col = column(avail);
    if avail - col < minimum || need > col { Place::Under } else { Place::Beside(col) }
}

/// One row's label.
pub(super) struct Label<'a> {
    pub text: &'a str,
    /// Shown once, faint, at the column's right end ("" for none).
    pub unit: &'a str,
    /// The label's tooltip: what the field does, how to edit it, and the
    /// schema's evidence.
    pub help: &'a str,
    /// The selected placements hold different values.
    pub mixed: bool,
    /// The value differs from what the map shipped; a click on the mark
    /// puts the shipped value back. `Some` names that value.
    pub shipped: Option<&'a str>,
}

/// What a click on a label asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct LabelHit {
    /// The reset mark was clicked.
    pub reset: bool,
    /// The label was right-clicked: open the row's menu.
    pub menu: bool,
}

/// Whether the item just drawn was right-clicked.
pub(super) fn right_clicked(ui: &Ui) -> bool {
    ui.is_item_hovered() && ui.is_mouse_clicked(MouseButton::Right)
}

/// The label column of a row; the cursor is left at the value column, or
/// at the start of the line under the label where the row is too narrow
/// for both or the label too long for the column ([`place`]).
pub(super) fn label(ui: &Ui, id: &str, l: &Label) -> LabelHit {
    label_with_room(ui, id, l, VALUE_MIN)
}

pub(super) fn transform_label(ui: &Ui, id: &str, l: &Label) -> LabelHit {
    label_with_room(ui, id, l, 3.0 * (AXIS_GUTTER + AXIS_NUMBER) + 2.0 * AXIS_GAP)
}

/// A reference value's menu: its glyph, name, chevron and the row's
/// commands need room beside the label, or the row stacks the menu under it.
pub(super) fn menu_label(ui: &Ui, id: &str, l: &Label, shown: &str, mark: Mark, reserve: f32) -> LabelHit {
    let text = format!("{}{shown}", mark_room(ui, mark));
    let minimum = (ui.calc_text_size(&text)[0] + theme::FIELD_TRAIL_SPACE + reserve).min(MENU_STACK_MAX);
    label_with_room(ui, id, l, minimum.max(VALUE_MIN))
}

fn label_with_room(ui: &Ui, id: &str, l: &Label, minimum: f32) -> LabelHit {
    let x0 = ui.cursor_pos()[0];
    let avail = ui.content_region_avail()[0].max(1.0);
    let unit_w = if l.unit.is_empty() { 0.0 } else { ui.calc_text_size(l.unit)[0] + UNIT_GAP };
    let need = MARK + ui.calc_text_size(l.text)[0] + unit_w + UNIT_GAP;
    let place = place_for(avail, need, minimum);
    let mut hit = LabelHit::default();
    let h = ui.frame_height();
    let [mx, my] = ui.cursor_screen_pos();
    // The slot is a button only while there is a mark to click; an empty
    // slot is space, not a control.
    if let Some(shipped) = l.shipped {
        let clicked = ui.invisible_button(format!("##{id}-reset"), [MARK, h]);
        let c = [mx + MARK * 0.5 - 1.0, my + h * 0.5];
        let hot = ui.is_item_hovered();
        theme::paint()
            .add_rect([c[0] - 2.5, c[1] - 2.5], [c[0] + 2.5, c[1] + 2.5], if hot { theme::TEXT } else { theme::ACCENT })
            .filled(true)
            .build();
        ui.set_item_tooltip(format!("Changed. Click to put back the map's value: {shipped}"));
        hit.reset = clicked;
    } else {
        ui.dummy([MARK, h]);
    }
    ui.same_line_with_spacing(0.0, 0.0);
    ui.align_text_to_frame_padding();
    // Cut only when even a line of its own is too narrow for it.
    let text = super::controls::fit_text(ui, l.text, (avail - MARK - unit_w).max(1.0));
    if l.shipped.is_some() {
        ui.text(&text);
    } else {
        ui.text_colored(theme::DIM, &text);
    }
    let mixed = if l.mixed { "\nThe selected placements differ here: an edit sets them all." } else { "" };
    ui.set_item_tooltip(format!("{}{mixed}", l.help));
    hit.menu = right_clicked(ui);
    if !l.unit.is_empty() {
        match place {
            Place::Beside(col) => ui.same_line_with_pos(x0 + col - unit_w),
            Place::Under => ui.same_line_with_spacing(0.0, UNIT_GAP),
        }
        ui.text_colored(theme::FAINT, l.unit);
        ui.set_item_tooltip(unit_words(l.unit));
        hit.menu |= right_clicked(ui);
    }
    match place {
        Place::Beside(col) => ui.same_line_with_pos(x0 + col),
        Place::Under => ui.set_cursor_pos([x0 + MARK, ui.cursor_pos()[1]]),
    }
    hit
}

fn unit_words(unit: &str) -> &'static str {
    match unit {
        "wu" => "World units",
        "°" => "Degrees",
        "s" => "Seconds",
        _ => "",
    }
}

/// The empty label column: the cursor at the value column of a new row,
/// or at the mark's slot where the row is too narrow for a value beside a
/// label (as [`label`] stacks it).
pub(super) fn indent(ui: &Ui) {
    let x0 = ui.cursor_pos()[0];
    let at = value_x(ui.content_region_avail()[0].max(1.0));
    ui.dummy([0.0, 0.0]);
    ui.same_line_with_pos(x0 + at);
}

/// Where a row's commands and notes start in a row `avail` wide: the
/// value column, or the mark's slot where values stack.
fn value_x(avail: f32) -> f32 {
    match place(avail, 0.0) {
        Place::Beside(col) => col,
        Place::Under => MARK,
    }
}

/// One axis of [`axes`]: its shown value, whether the selection differs
/// on it, its letter and its tooltip.
pub(super) struct Axis<'a> {
    pub id: String,
    pub value: f32,
    pub mixed: bool,
    pub letter: &'a str,
    pub tip: &'a str,
}

/// What a row of number fields did this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Edited {
    /// The field (in the row's order) and its new value.
    pub changed: Option<(usize, f32)>,
    /// An edit ended (the drag was let go, or typing was confirmed).
    pub done: bool,
    /// One of the fields was right-clicked.
    pub menu: bool,
}

/// The half width of the span a bar over an unbounded value runs (so
/// the bar reads -half to +half): `base`, widened fourfold until it holds
/// `v` with room to spare. A typed value past the span is held to it.
pub(super) fn window(v: f32, base: f32) -> f32 {
    let mut half = if base.is_finite() { base.max(1e-3) } else { 1.0 };
    let need = if v.is_finite() { v.abs() * 1.25 } else { 0.0 };
    while half < need && half < 1e9 {
        half *= 4.0;
    }
    half
}

/// The span of a bar over a whole number held to `lo..=hi`: from the low
/// end (or minus the half width, for a range with negatives) to the high
/// end (or the half width, for a range that runs far).
fn whole_window(value: i64, lo: i64, hi: i64) -> (f32, f32) {
    let half = window(value as f32, 16.0);
    let low = (lo as f32).max(-half);
    let high = (hi as f32).min(half);
    if high > low { (low, high) } else { (low, low + 1.0) }
}

/// Bars this wide: three side by side, or one across the value column.
const AXIS_BAR_MAX: f32 = 72.0;
const NUMBER_BAR_MAX: f32 = 220.0;
const AXIS_GUTTER: f32 = theme::GROUP_GAP;
const AXIS_NUMBER: f32 = 42.0;
const AXIS_GAP: f32 = 4.0;

/// Three equal wells unless the longest number needs a line of its own.
fn axis_layout(room: f32, widest: f32) -> (bool, f32) {
    let each = ((room - 2.0 * AXIS_GAP) / 3.0).floor() - AXIS_GUTTER;
    let inline = each >= widest + 8.0;
    let width = if inline { each } else { room - AXIS_GUTTER };
    (inline, width.clamp(1.0, AXIS_BAR_MAX.max(widest + 8.0)))
}

/// Three bars across the value column, 4 pt apart, each with its axis
/// colour as a 2 pt stripe at the left and its letter inside (a mixed axis
/// reads "Mixed" there). Their span is the one that holds the largest of
/// the three, the finest being 60 steps of `speed` each side of zero; a
/// double-click types an exact value.
pub(super) fn axes(ui: &Ui, axes: &[Axis; 3], speed: f32, decimals: usize) -> Edited {
    axis_row(ui, axes, speed, decimals, false)
}

pub(super) fn transform_axes(ui: &Ui, axes: &[Axis; 3], speed: f32, decimals: usize) -> Edited {
    axis_row(ui, axes, speed, decimals, true)
}

fn axis_row(ui: &Ui, axes: &[Axis; 3], speed: f32, decimals: usize, transform: bool) -> Edited {
    let room = ui.content_region_avail()[0];
    let left = ui.cursor_pos()[0];
    let (inline, width) = if transform {
        let widest = axes.iter().map(|a| {
            let text = if a.mixed { "Mixed".into() } else { theme::hint_number(a.value, decimals, "") };
            ui.calc_text_size(text)[0]
        }).fold(0.0, f32::max);
        axis_layout(room, widest)
    } else {
        (true, ((room - 2.0 * AXIS_GAP) / 3.0).clamp(24.0, AXIS_BAR_MAX))
    };
    let half = axes.iter().map(|a| window(a.value, speed * 60.0)).fold(0.0, f32::max);
    let mut out = Edited::default();
    for (i, a) in axes.iter().enumerate() {
        if i > 0 && inline {
            ui.same_line_with_spacing(0.0, AXIS_GAP);
        } else if i > 0 {
            ui.set_cursor_pos([left, ui.cursor_pos()[1]]);
        }
        let [x0, y0] = ui.cursor_screen_pos();
        let mut v = a.value;
        let bar = ValueBar { label: if a.mixed && !transform { "Mixed" } else { a.letter }, lo: -half, hi: half, decimals, unit: "" };
        let changed = if transform {
            let h = ui.frame_height();
            ui.dummy([AXIS_GUTTER, h]);
            let ty = y0 + ((h - ui.text_line_height()) * 0.5).round();
            let tx = x0 + ((AXIS_GUTTER - ui.calc_text_size(a.letter)[0]) * 0.5).round();
            theme::paint().add_text([tx, ty], theme::DIM, a.letter);
            ui.same_line_with_spacing(0.0, 0.0);
            theme::axis_bar(ui, &a.id, &mut v, width, bar, a.mixed)
        } else {
            theme::value_bar(ui, &a.id, &mut v, width, bar)
        };
        if changed {
            out.changed = Some((i, v));
        }
        out.done |= ui.is_item_deactivated_after_edit();
        out.menu |= right_clicked(ui);
        if !a.tip.is_empty() {
            ui.set_item_tooltip(a.tip);
        }
        let [_, y1] = ui.item_rect_max();
        theme::paint().add_rect([x0 + 1.0, y0 + 4.0], [x0 + 3.0, y1 - 4.0], theme::AXES[i]).filled(true).build();
    }
    out
}

/// A single bar across the value column (`width` wide, or 0 or less for
/// the column up to 220 pt), reading "Mixed" when the selection differs.
pub(super) fn number(ui: &Ui, id: &str, value: f32, mixed: bool, width: f32, speed: f32, decimals: usize) -> Edited {
    let mut v = value;
    let mut out = Edited::default();
    let w = if width > 0.0 { width } else { ui.content_region_avail()[0].min(NUMBER_BAR_MAX) };
    let half = window(value, speed * 60.0);
    let bar = ValueBar { label: if mixed { "Mixed" } else { "" }, lo: -half, hi: half, decimals, unit: "" };
    if theme::value_bar(ui, id, &mut v, w, bar) {
        out.changed = Some((0, v));
    }
    out.done |= ui.is_item_deactivated_after_edit();
    out.menu |= right_clicked(ui);
    out
}

/// A whole-number bar `width` wide (0 or less: the column up to 220 pt)
/// between `lo` and `hi`, reading "Mixed" inside when the selection
/// differs.
pub(super) fn integer(ui: &Ui, id: &str, value: i64, mixed: bool, width: f32, (lo, hi): (i64, i64)) -> (Option<i64>, Edited) {
    let mut x = value as f32;
    let mut out = Edited::default();
    let w = if width > 0.0 { width } else { ui.content_region_avail()[0].min(NUMBER_BAR_MAX) };
    let (low, high) = whole_window(value, lo, hi);
    let bar = ValueBar { label: if mixed { "Mixed" } else { "" }, lo: low, hi: high, decimals: 0, unit: "" };
    let changed = theme::value_bar(ui, id, &mut x, w, bar);
    out.done |= ui.is_item_deactivated_after_edit();
    out.menu |= right_clicked(ui);
    if mixed {
        ui.set_item_tooltip("Mixed: the first selected placement's value is shown");
    }
    let n = (x.round() as i64).clamp(lo, hi.max(lo));
    ((changed && n != value).then_some(n), out)
}

/// A bar in degrees over an angle kept in one signed byte
/// (`app::props::byte_degrees`): the byte it is turned to, when that is
/// another than `raw`.
pub(super) fn byte_angle(ui: &Ui, f: &FieldDef, raw: i64, mixed: bool) -> (Option<i64>, Edited) {
    let mut deg = props::byte_degrees(f, raw);
    let mut out = Edited::default();
    let w = ui.content_region_avail()[0].min(NUMBER_BAR_MAX);
    // All a byte holds, so a point of drag is a step of it or more.
    let (lo, hi) = (props::byte_degrees(f, -128), props::byte_degrees(f, 127));
    let bar = ValueBar { label: if mixed { "Mixed" } else { "" }, lo, hi, decimals: 1, unit: "" };
    let changed = theme::value_bar(ui, &format!("##{}-turn", f.name), &mut deg, w, bar);
    out.done |= ui.is_item_deactivated_after_edit();
    out.menu |= right_clicked(ui);
    let n = props::degrees_byte(f, deg);
    ui.set_item_tooltip(if mixed {
        "Mixed: the first selected placement's value is shown".to_owned()
    } else {
        format!("Kept in the map as the byte {raw}")
    });
    ((changed && n != raw).then_some(n), out)
}

/// The facing dial: a ring `size` across with a needle at `degrees`
/// (counter-clockwise from +X, screen right). A drag on it turns the
/// needle, snapping to `step` degrees unless Shift is held; a
/// double-click sets 0. Returns the new angle while it changes, and
/// whether the drag ended.
pub(super) fn dial(ui: &Ui, id: &str, degrees: f32, step: f32, size: f32) -> (Option<f32>, bool) {
    let [x, y] = ui.cursor_screen_pos();
    let _ = ui.invisible_button(format!("##{id}"), [size, size]);
    let hovered = ui.is_item_hovered();
    let active = ui.is_item_active();
    let centre = [x + size * 0.5, y + size * 0.5];
    let r = size * 0.5 - 2.0;
    let mut out = None;
    if active {
        let [px, py] = ui.io().mouse_pos();
        let (dx, dy) = (px - centre[0], py - centre[1]);
        if dx.hypot(dy) > 2.0 {
            let step = if ui.io().key_shift() { 0.0 } else { step };
            let d = props::dial_degrees(dx, dy, step);
            if (d - degrees).abs() > 1e-3 {
                out = Some(d);
            }
        }
    }
    if hovered && ui.is_mouse_double_clicked(MouseButton::Left) && degrees != 0.0 {
        out = Some(0.0);
    }
    let done = ui.is_item_deactivated() || (out == Some(0.0) && !active);
    let paint = theme::paint();
    let ring = if hovered || active { theme::BOX_HOVER } else { theme::RULE_STRONG };
    paint.add_circle(centre, r, theme::INPUT).build();
    paint.add_circle(centre, r, ring).filled(false).build();
    let (s, c) = degrees.to_radians().sin_cos();
    let tip = [centre[0] + c * (r - 1.0), centre[1] - s * (r - 1.0)];
    paint.add_line(centre, tip, if active { theme::ACCENT } else { theme::TEXT }).thickness(1.5).build();
    paint.add_circle(centre, 1.5, theme::TEXT).build();
    ui.set_item_tooltip(format!(
        "Drag to turn: snaps to {step}°, hold Shift for any angle. Double-click for 0°"
    ));
    (out, done)
}

/// What a value menu's swatch or glyph is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Mark {
    #[default]
    None,
    /// A team colour (display sRGB).
    Swatch([f32; 3]),
    /// A type glyph and its colour.
    Glyph(&'static str, [f32; 4]),
}

/// One entry of a value menu.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Choice {
    pub value: i64,
    pub text: String,
    /// Faint, after the text (the raw value, a count).
    pub note: String,
    /// The caption above a run of choices ("" for none).
    pub group: String,
    pub mark: Mark,
}

/// The choices whose text, note or group has every word of `query`, in
/// order.
pub(super) fn filter<'a>(choices: &'a [Choice], query: &str) -> Vec<&'a Choice> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    choices
        .iter()
        .filter(|c| {
            let hay = format!("{} {} {}", c.text, c.note, c.group).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect()
}

/// Spaces that make room for a mark before a text.
fn mark_room(ui: &Ui, mark: Mark) -> String {
    if mark == Mark::None {
        return String::new();
    }
    let space = ui.calc_text_size(" ")[0].max(1.0);
    " ".repeat((18.0 / space).ceil() as usize)
}

/// Paint `mark` at x, centred on a row from `y` that is `h` high.
fn paint_mark(ui: &Ui, mark: Mark, x: f32, y: f32, h: f32) {
    let paint = theme::paint();
    match mark {
        Mark::None => {}
        Mark::Swatch([r, g, b]) => {
            let top = y + (h - 12.0) * 0.5;
            paint.add_rect([x, top], [x + 12.0, top + 12.0], [r, g, b, 1.0]).rounding(theme::CONTROL_R).filled(true).build();
            paint.add_rect([x, top], [x + 12.0, top + 12.0], theme::RULE_STRONG).rounding(theme::CONTROL_R).build();
        }
        Mark::Glyph(glyph, colour) => {
            paint.add_text([x, y + (h - ui.text_line_height()) * 0.5], colour, glyph);
        }
    }
}

/// A value menu across the value column, `reserve` points short of its
/// end (room for the row's commands): the shown value with its mark and
/// a chevron; the list opens with a search box (Enter takes the first
/// match) and the choices under their group captions, each with its mark
/// and note. Returns the choice picked, if it is not `current`.
#[allow(clippy::too_many_arguments)]
pub(super) fn menu(
    ui: &Ui,
    id: &str,
    shown: &str,
    shown_mark: Mark,
    tip: &str,
    current: Option<i64>,
    choices: &[Choice],
    search: &mut String,
    reserve: f32,
) -> Option<i64> {
    let [x, y] = ui.cursor_screen_pos();
    let h = theme::control_h();
    let text = format!("{}{shown}", mark_room(ui, shown_mark));
    let width = (ui.content_region_avail()[0] - reserve).max(h);
    // A field's value, not a bar's menu: the field button and its list
    // (the look of `controls::field_menu`, unrecorded, as other values).
    let list = format!("##{id}-list");
    if theme::field_button(ui, id, &text, theme::Trail::Chevron, width) {
        crate::ui::controls::open_popup_below(ui, &list);
    }
    if !tip.is_empty() {
        ui.set_item_tooltip(tip);
    }
    super::controls::next_popup_size([200.0, 0.0], [360.0, 420.0]);
    let style = theme::popup_style(ui);
    let popup = crate::ui::controls::begin_popup_below(ui, &list);
    drop(style);
    let mut picked = None;
    if let Some(_list) = popup {
        if ui.is_window_appearing() {
            search.clear();
            ui.set_keyboard_focus_here();
        }
        ui.set_next_item_width(-1.0);
        ui.input_text(format!("##{id}-search"), search)
            .hint(format!("{} Search", icon::SEARCH))
            .build();
        let shown_choices = filter(choices, search.as_str());
        if ui.is_key_pressed(Key::Enter) && !search.is_empty()
            && let Some(first) = shown_choices.first()
        {
            picked = Some(first.value);
            ui.close_current_popup();
        }
        let mut group = "";
        for (i, c) in shown_choices.iter().enumerate() {
            if c.group != group && !c.group.is_empty() {
                theme::list_caption(ui, &c.group);
                group = c.group.as_str();
            }
            let [rx, ry] = ui.cursor_screen_pos();
            let label = format!("{}{}##{id}-choice-{i}", mark_room(ui, c.mark), c.text);
            if crate::ui::controls::option_row(ui, &label, Some(c.value) == current) {
                picked = Some(c.value);
            }
            let rh = ui.item_rect_max()[1] - ry;
            paint_mark(ui, c.mark, rx + 2.0, ry, rh);
            if !c.note.is_empty() {
                let nw = ui.calc_text_size(&c.note)[0];
                let right = ui.item_rect_max()[0];
                theme::paint().add_text([right - nw - theme::GAP, ry + (rh - ui.text_line_height()) * 0.5], theme::FAINT, &c.note);
            }
        }
        if shown_choices.is_empty() {
            ui.text_disabled("No match");
        }
    }
    paint_mark(ui, shown_mark, x + 8.0, y, h);
    picked.filter(|v| Some(*v) != current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_keeps_its_column_in_a_wide_row_and_stacks_rather_than_cut() {
        // A side panel at its widest: the full column.
        assert_eq!(place(340.0, 80.0), Place::Beside(LABEL));
        // A label longer than the column puts its value under it.
        assert_eq!(place(340.0, LABEL + 1.0), Place::Under);
        // A narrow row: the column is 45 % of it while the value keeps 120.
        assert_eq!(column(220.0), 99.0);
        assert_eq!(place(220.0, 90.0), Place::Beside(99.0));
        assert_eq!(place(210.0, 90.0), Place::Under);
        // A reference menu with a glyph, trail and two command buttons
        // stacks in a narrow Properties row rather than cutting its name.
        assert_eq!(place_for(233.0, 80.0, 178.0), Place::Under);
        assert_eq!(place_for(340.0, 80.0, 178.0), Place::Beside(LABEL));
        // Notes and commands follow the same column, or the mark's slot.
        assert_eq!(value_x(340.0), LABEL);
        assert_eq!(value_x(200.0), MARK);
    }

    fn choice(value: i64, text: &str, group: &str) -> Choice {
        Choice { value, text: text.into(), note: value.to_string(), group: group.into(), mark: Mark::None }
    }

    #[test]
    fn transform_numbers_keep_a_gutter_and_stack_before_the_digits_touch_it() {
        assert_eq!(axis_layout(188.0, 34.0), (true, 44.0));
        for room in [188.0, 246.0, 400.0] {
            let (inline, width) = axis_layout(room, 34.0);
            assert!(inline && width >= 42.0);
            assert!(3.0 * (width + AXIS_GUTTER) + 2.0 * AXIS_GAP <= room);
        }
        assert_eq!(axis_layout(188.0, 45.0), (false, AXIS_BAR_MAX));
    }

    #[test]
    fn a_bar_over_a_free_value_widens_until_it_holds_it() {
        assert_eq!(window(0.0, 15.0), 15.0);
        assert_eq!(window(10.0, 15.0), 15.0);
        assert_eq!(window(14.0, 15.0), 60.0);
        assert_eq!(window(-100.0, 15.0), 240.0);
        assert_eq!(window(f32::NAN, 15.0), 15.0);
        assert!(window(1e30, 15.0) >= 1e9);
    }

    #[test]
    fn a_bar_over_a_whole_number_keeps_the_range_it_has() {
        assert_eq!(whole_window(3, 0, 255), (0.0, 16.0));
        assert_eq!(whole_window(200, 0, 255), (0.0, 255.0));
        assert_eq!(whole_window(-5, -0x8000, 0x7fff), (-16.0, 16.0));
        assert_eq!(whole_window(0, 0, 0xffff_ffff), (0.0, 16.0));
        // A value outside its range still leaves a bar to draw.
        let (lo, hi) = whole_window(500, 0, 100);
        assert!(hi > lo);
    }

    #[test]
    fn the_menu_search_needs_every_word_in_text_note_or_group() {
        let choices = [
            choice(0, "CTF flag spawn", "Capture the Flag"),
            choice(11, "Hill 0 marker", "King of the Hill"),
            choice(12, "Hill 1 marker", "King of the Hill"),
        ];
        let values = |q: &str| filter(&choices, q).iter().map(|c| c.value).collect::<Vec<_>>();
        assert_eq!(values(""), [0, 11, 12]);
        assert_eq!(values("hill"), [11, 12]);
        assert_eq!(values("HILL"), [11, 12], "case does not matter");
        assert_eq!(values("king marker 0"), [11]);
        assert_eq!(values("capture"), [0], "the group's words count");
        assert!(values("bomb").is_empty());
    }
}
