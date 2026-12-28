//! Numeric inputs shared by the kit's fields and the panels that edit their own values.

use std::cell::{Cell, RefCell};
use std::ffi::CString;

use dear_imgui_rs::{Drag, MouseCursor, NumericFormat, StyleColor, Ui};

use super::tips;
use super::tokens::{ACCENT, DIM, LINE, TEXT, space};
use crate::{theme::{AXES, AXIS_EDGE, CONTROL_R, FAINT, HIDDEN_TEXT, VALUE_FILL, VALUE_FILL_DRAG, VALUE_FILL_HOVER, hidden, ink, paint, pop_colours, pop_vars, push_colour, push_padding}, ui::kit::tokens::density::control_h, ui::kit::field::state::field_input, ui::kit::words::fit, ui::kit::focus::focus_ring, ui::kit::focus::keyboard_focus, ui::kit::field::state::read_only_now, ui::kit::words::text_top, ui::kit::field::state::unset_ink};

/// How far a press on a number box moves before it is a scrub, not a
/// click that types.
pub const SCRUB_SLOP: f32 = 3.0;

thread_local! {
    /// The number box being typed in: its item id and its text so far.
    static NUMBER_EDIT: std::cell::RefCell<Option<(u32, String)>> = const { std::cell::RefCell::new(None) };
    /// Rejected text stays with its box even when another box is edited.
    static NUMBER_INVALID: RefCell<std::collections::BTreeMap<u32, String>> = const { RefCell::new(std::collections::BTreeMap::new()) };
    /// The press in progress on a box at rest: its id, the value it
    /// started from, the pointer's travel since, and whether it is a scrub
    /// (it moved past [`SCRUB_SLOP`]) or was cancelled with Escape.
    static NUMBER_SCRUB: Cell<Option<(u32, f64, f32, Scrub)>> = const { Cell::new(None) };
    /// A scrub that changed its value ended this frame: the caller closes
    /// the undo step ([`number_settled`]).
    static NUMBER_SETTLED: Cell<bool> = const { Cell::new(false) };
    /// The box an arrow key stepped: it takes the keys back next frame.
    static NUMBER_REFOCUS: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Enter a number by keyboard through the same path as a click.
pub(crate) fn focus_number(ui: &Ui, id: &str) {
    NUMBER_REFOCUS.with(|r| r.set(Some(ui.get_id(id).raw())));
}

/// Whether a number box holds the keys, what is typed in it (tests).
#[cfg(test)]
pub(crate) fn number_typing() -> Option<String> {
    NUMBER_EDIT.with(|e| e.borrow().as_ref().map(|(_, t)| t.clone()))
}

/// What a press on a number box at rest has become.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scrub {
    /// Not yet past [`SCRUB_SLOP`]: a release types.
    Press,
    /// Moving the value.
    Moving,
    /// Escape put the value back; the press ends with the release.
    Cancelled,
}

/// Whether a number box's scrub that changed its value ended this frame,
/// taken once: the caller closes its undo step, as it does when a typed
/// value is committed (`is_item_deactivated_after_edit`).
pub fn number_settled() -> bool {
    NUMBER_SETTLED.with(|s| s.replace(false))
}

/// The step an Up or Down press makes: 1, or 10 with Shift.
pub fn number_step(up: bool, shift: bool) -> f64 {
    let n = if shift { 10.0 } else { 1.0 };
    if up { n } else { -n }
}

/// What a scrub of `travel` points from `start` sets at `speed` a point:
/// whole numbers in whole steps.
pub fn scrub_value(start: f64, travel: f32, speed: f32, whole: bool) -> f64 {
    let v = start + f64::from(travel) * f64::from(speed);
    if whole { v.round() } else { v }
}

#[derive(Clone, Copy)]
struct SheetNumbers {
    unit: Option<&'static str>,
    default: Option<f64>,
}

thread_local! {
    static SHEET_NUMBERS: Cell<Option<SheetNumbers>> = const { Cell::new(None) };
}

/// Numbers in a tag's form: the value cut to the places that say
/// something, and the unit in words at the box's right. The input keeps
/// the full value, so display rounding never changes an edit.
pub(crate) fn sheet_numbers(unit: Option<&'static str>, default: Option<f64>) -> impl Drop {
    struct Restore(Option<SheetNumbers>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SHEET_NUMBERS.set(self.0);
        }
    }
    Restore(SHEET_NUMBERS.replace(Some(SheetNumbers { unit, default })))
}

fn sheet_float(v: f32) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if !v.is_finite() || v.abs() >= 10000.0 || v.abs() < 0.0001 {
        return v.to_string();
    }
    let mut text = format!("{v:.4}");
    while text.ends_with('0') && text.len() > text.find('.').unwrap() + 2 {
        text.pop();
    }
    text
}

/// What a number box edits: its value as a number (for a scrub and a
/// step), the text it shows at rest, the drag speed a point, and whether
/// it steps in whole numbers.
struct NumberBox<'a> {
    value: f64,
    rest: String,
    speed: f32,
    whole: bool,
    /// A double click restores this value.
    usual: Option<f64>,
    /// Keep a rejected draft so the caller can explain it.
    keep_invalid: bool,
    /// The number typed text reads as, for a step from it.
    parse: &'a dyn Fn(&str) -> Option<f64>,
    /// Store typed text; whether the value changed.
    typed: &'a dyn Fn(&str) -> bool,
    /// Store a value a scrub or a step reached (clamped by the caller);
    /// whether it changed.
    set: &'a dyn Fn(f64) -> bool,
}

/// A number field (docs/apps/studio/frame.md, "Surfaces and controls"): a click puts the caret in it with the
/// value selected, ready to type; a press dragged sideways past
/// [`SCRUB_SLOP`] scrubs the value instead (Shift a tenth as fast, Alt ten
/// times), Escape during the drag putting back the value it started
/// from. Enter, Tab or a click away commits what was typed; Escape puts
/// the value back. Up and Down step it by one (Shift: ten). The wheel
/// does nothing to it. `letter` names a run's component faint inside the
/// box's left (`X`, `min`). Whether the value changed.
fn number_box(ui: &Ui, id: &str, width: f32, letter: Option<&str>, n: NumberBox<'_>) -> bool {
    use dear_imgui_rs::Key;
    let label = hidden(id).into_owned();
    let w = width.max(1.0);
    let h = control_h();
    let [x, y] = ui.cursor_screen_pos();
    let mut changed = false;
    let mut press_hot = false;
    let cid = CString::new(label.as_str()).unwrap_or_default();
    // SAFETY: hashes the label on the current window's ID stack, as the
    // input below does.
    let item = unsafe { dear_imgui_rs::sys::igGetID_Str(cid.as_ptr()) };
    // While the box is typed in, the text box takes the pointer (the caret,
    // a selection). At rest a press over the whole box is ours first: a
    // release where it was pressed types, a drag scrubs.
    let rejected = n.keep_invalid.then(|| NUMBER_INVALID.with_borrow(|drafts| drafts.get(&item).cloned())).flatten();
    let was_rejected = rejected.is_some();
    let typing = was_rejected || NUMBER_REFOCUS.with(Cell::get) == Some(item)
        || NUMBER_EDIT.with(|e| e.borrow().as_ref().is_some_and(|(at, _)| *at == item));
    if !typing && !read_only_now() {
        ui.invisible_button(format!("{label}-press"), [w, h]);
        let press = ui.item_id().raw();
        let (hot, held) = (ui.is_item_hovered(), ui.is_item_active());
        press_hot = hot;
        let mut state = NUMBER_SCRUB.with(Cell::get).filter(|s| s.0 == press);
        if ui.is_item_activated() {
            state = Some((press, n.value, 0.0, Scrub::Press));
        }
        if held && let Some((at, start, travel, mode)) = state {
            let io = ui.io();
            let rate = if io.key_shift() { 0.1 } else if io.key_alt() { 10.0 } else { 1.0 };
            let travel = travel + io.mouse_delta()[0] * rate;
            let mode = match mode {
                Scrub::Press if ui.mouse_drag_delta_with_threshold(dear_imgui_rs::MouseButton::Left, 0.0)[0].abs() > SCRUB_SLOP => Scrub::Moving,
                m => m,
            };
            let mode = if mode == Scrub::Moving && ui.is_key_pressed(Key::Escape) {
                changed |= (n.set)(start);
                Scrub::Cancelled
            } else {
                mode
            };
            if mode == Scrub::Moving {
                let v = scrub_value(start, travel, n.speed, n.whole);
                if v != n.value {
                    changed |= (n.set)(v);
                }
            }
            state = Some((at, start, travel, mode));
        }
        if ui.is_item_deactivated() {
            match state.map(|s| s.3) {
                // A click: the text box takes the keys, the value selected.
                Some(Scrub::Press) => NUMBER_REFOCUS.with(|r| r.set(Some(item))),
                Some(Scrub::Moving) => NUMBER_SETTLED.with(|s| s.set(true)),
                _ => {}
            }
            state = None;
        }
        if held && state.is_some_and(|s| s.3 == Scrub::Moving) {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        } else if hot || held {
            ui.set_mouse_cursor(Some(MouseCursor::TextInput));
        }
        match state {
            Some(s) => NUMBER_SCRUB.with(|c| c.set(Some(s))),
            None => NUMBER_SCRUB.with(|c| {
                if c.get().is_some_and(|s| s.0 == press) {
                    c.set(None);
                }
            }),
        }
        ui.set_cursor_screen_pos([x, y]);
    }
    let refocus = NUMBER_REFOCUS.with(Cell::get) == Some(item);
    if refocus {
        NUMBER_REFOCUS.with(|r| r.set(None));
    }
    let mut text = NUMBER_EDIT
        .with(|e| e.borrow().as_ref().filter(|(at, _)| *at == item).map(|(_, t)| t.clone()))
        .or(rejected)
        .unwrap_or_else(|| n.rest.clone());
    let sheet = SHEET_NUMBERS.get();
    let inset = match letter {
        Some(l) if !l.is_empty() => ui.calc_text_size(l)[0] + 4.0,
        _ => 0.0,
    };
    let pad_y = if sheet.is_some() { (h - ui.text_line_height()) * 0.5 } else { ui.clone_style().frame_padding()[1] };
    let pad_x = if sheet.is_some() { space::FIELD + 1.0 } else { space::edge() };
    push_padding(dear_imgui_rs::sys::ImGuiStyleVar_FramePadding, [pad_x + inset, pad_y]);
    let editing = typing || refocus;
    let hidden_text = (sheet.is_some() && !editing).then(|| ui.push_style_color(StyleColor::Text, HIDDEN_TEXT));
    ui.set_next_item_width(w);
    let mut draw = || field_input(ui, &label, || ui.input_text(&label, &mut text).auto_select_all(true).build());
    if refocus {
        super::focus::activate_text(item, draw);
    } else {
        draw();
    }
    drop(hidden_text);
    pop_vars(1);
    if let Some(style) = sheet && !editing {
        let dl = paint();
        let top = text_top(ui, y, h);
        let mut right = x + w - pad_x;
        let left = x + pad_x + inset;
        if let Some(unit) = style.unit {
            let width = ui.calc_text_size(unit)[0];
            if right - left >= width + 48.0 {
                right -= width;
                dl.add_text([right, top], ink(DIM), unit);
                right -= 4.0;
            }
        }
        let value = if n.whole { n.rest.clone() } else { sheet_float(n.value as f32) };
        let shown = fit(ui, &value, (right - left).max(0.0));
        let colour = if n.value == 0.0 || style.default == Some(n.value) { unset_ink() } else { TEXT };
        dl.add_text([left, top], ink(colour), &shown);
        if shown != value && ui.is_item_hovered() {
            tips::says(ui, &n.rest);
        }
    }
    if let Some(l) = letter.filter(|l| !l.is_empty()) {
        let [x0, y0] = ui.item_rect_min();
        paint().add_text([x0 + pad_x, text_top(ui, y0, h)], ink(FAINT), l);
    }
    let active = ui.is_item_active();
    if let Some(usual) = n.usual
        && !read_only_now()
        && (press_hot || ui.is_item_hovered())
        && ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left)
    {
        NUMBER_SCRUB.set(None);
        NUMBER_EDIT.with_borrow_mut(|text| *text = None);
        NUMBER_REFOCUS.set(None);
        NUMBER_INVALID.with_borrow_mut(|drafts| drafts.remove(&item));
        // SAFETY: this field owns the current press or its edit input.
        unsafe { dear_imgui_rs::sys::igClearActiveID() };
        NUMBER_SETTLED.set(true);
        return (n.set)(usual) || changed;
    }
    let escaped = ui.is_key_pressed(Key::Escape);
    let deactivated = ui.is_item_deactivated();
    let tab = active && ui.is_key_pressed(Key::Tab);
    let step = active.then(|| {
        [(Key::UpArrow, true), (Key::DownArrow, false)].into_iter().find(|(key, _)| ui.is_key_pressed(*key))
            .map(|(_, up)| number_step(up, ui.io().key_shift()))
    }).flatten();
    let cancel = escaped && (active || deactivated || (was_rejected && keyboard_focus(ui)));
    let edited = text.trim() != n.rest.trim();
    let invalid = n.keep_invalid && !cancel && edited && (was_rejected || tab || step.is_some() || deactivated) && (n.parse)(&text).is_none();
    if invalid {
        NUMBER_INVALID.with_borrow_mut(|drafts| drafts.insert(item, text.clone()));
        if deactivated && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter)) {
            NUMBER_REFOCUS.set(Some(item));
        }
    } else if was_rejected {
        NUMBER_INVALID.with_borrow_mut(|drafts| drafts.remove(&item));
    }
    if active && !(n.keep_invalid && cancel) {
        if tab {
            // Tab commits what is typed as it moves on, whether or not the
            // focus has left the box by the time it is read.
            if edited && !invalid {
                changed |= (n.typed)(&text);
            }
            NUMBER_EDIT.with(|e| *e.borrow_mut() = None);
        } else if let Some(step) = step.filter(|_| !invalid) {
            // Step from what is typed, then take the keys back next frame
            // with the stepped value selected.
            let from = if n.keep_invalid && !edited { n.value } else { (n.parse)(&text).unwrap_or(n.value) };
            changed |= (n.set)(from + step);
            NUMBER_EDIT.with(|e| *e.borrow_mut() = None);
            NUMBER_REFOCUS.with(|r| r.set(Some(item)));
            // SAFETY: on the UI thread; lets go of the box this frame.
            unsafe { dear_imgui_rs::sys::igClearActiveID() };
        } else {
            NUMBER_EDIT.with(|e| *e.borrow_mut() = Some((item, text.clone())));
        }
        focus_ring(ui);
    } else {
        // Escape puts the value back (Dear ImGui reverts the text); any
        // other way out commits what was typed.
        if escaped || deactivated {
            NUMBER_EDIT.with(|e| {
                let mut e = e.borrow_mut();
                if e.as_ref().is_some_and(|(at, _)| *at == item) {
                    *e = None;
                }
            });
        }
        if deactivated && !escaped && edited && !invalid {
            changed |= (n.typed)(&text);
        }
    }
    changed
}

/// A number as typed: decimal, hexadecimal after `0x`, or a sum
/// (`12*3`, `(1+2)/4`).
fn parse_number(text: &str) -> Option<f64> {
    let t = text.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok().map(|v| v as f64),
        None => t.parse::<f64>().ok().or_else(|| sum(t)).filter(|v| v.is_finite()),
    }
}

/// The float in the field's own units. A suffix names the displayed scale.
fn parse_number_with_unit(text: &str, unit: &str) -> Option<f64> {
    let (text, unit) = (text.trim(), unit.trim());
    parse_number(text)
        .or_else(|| if unit.is_empty() { None } else { parse_number(text.strip_suffix(unit)?) })
        .filter(|&value| (value as f32).is_finite())
}

/// `+ - * /` and brackets over decimal numbers, with the usual order.
fn sum(text: &str) -> Option<f64> {
    fn terms(s: &mut &str, depth: u32) -> Option<f64> {
        let mut v = factors(s, depth)?;
        loop {
            *s = s.trim_start();
            if let Some(rest) = s.strip_prefix('+') {
                *s = rest;
                v += factors(s, depth)?;
            } else if let Some(rest) = s.strip_prefix('-') {
                *s = rest;
                v -= factors(s, depth)?;
            } else {
                return Some(v);
            }
        }
    }
    fn factors(s: &mut &str, depth: u32) -> Option<f64> {
        let mut v = one(s, depth)?;
        loop {
            *s = s.trim_start();
            if let Some(rest) = s.strip_prefix('*') {
                *s = rest;
                v *= one(s, depth)?;
            } else if let Some(rest) = s.strip_prefix('/') {
                *s = rest;
                v /= one(s, depth)?;
            } else {
                return Some(v);
            }
        }
    }
    fn one(s: &mut &str, depth: u32) -> Option<f64> {
        if depth > 16 {
            return None;
        }
        *s = s.trim_start();
        if let Some(rest) = s.strip_prefix('-') {
            *s = rest;
            return one(s, depth + 1).map(|v| -v);
        }
        if let Some(rest) = s.strip_prefix('(') {
            *s = rest;
            let v = terms(s, depth + 1)?;
            *s = s.trim_start().strip_prefix(')')?;
            return Some(v);
        }
        let end = s.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(s.len());
        let (digits, rest) = s.split_at(end);
        *s = rest;
        digits.parse().ok()
    }
    let mut left = text;
    let v = terms(&mut left, 0)?;
    left.trim().is_empty().then_some(v)
}

#[cfg(test)]
mod sum_tests {
    use super::*;

    #[test]
    fn typed_units_use_the_displayed_scale_and_keep_arithmetic() {
        for (text, unit, value) in [
            ("12*3", "m", 36.0),
            ("(1 + 2)/4 world units", "world units", 0.75),
            (" -2*-3° a second ", "° a second", 6.0),
            ("25%", "%", 25.0),
            ("0x10px", "px", 16.0),
            ("7.5 frames", " frames", 7.5),
        ] {
            assert_eq!(parse_number_with_unit(text, unit), Some(value), "{text}");
        }
    }

    #[test]
    fn typed_units_reject_mismatches_and_non_finite_float_values() {
        for text in ["", "4 cm", "4 m + 2 m", "1/0 m", "NaN m", "1e99 m"] {
            assert_eq!(parse_number_with_unit(text, "m"), None, "{text}");
        }
    }

    #[test]
    fn a_number_box_takes_a_sum() {
        for (typed, v) in [("12*3", 36.0), ("1 + 2*3", 7.0), ("(1+2)/4", 0.75), ("-2*-3", 6.0), ("7.5", 7.5), ("0x10", 16.0)] {
            assert_eq!(parse_number(typed), Some(v), "{typed}");
        }
        for typed in ["", "1+", "2 3", "(1", "1/0", "warthog"] {
            assert_eq!(parse_number(typed), None, "{typed}");
        }
    }
}

/// A float field: type, step or scrub by `speed` a point; the value with
/// `decimals` places ([`number_box`]).
pub fn number_f32(ui: &Ui, id: &str, v: &mut f32, width: f32, speed: f32, decimals: usize) -> bool {
    number_f32_shown(ui, id, v, width, speed, decimals, None)
}

/// [`number_f32`] that shows `shown` at rest in place of the number (a
/// multi-selection's "Mixed"); typing, stepping or scrubbing edits it.
pub fn number_f32_shown(
    ui: &Ui,
    id: &str,
    v: &mut f32,
    width: f32,
    speed: f32,
    decimals: usize,
    shown: Option<&str>,
) -> bool {
    number_f32_box(ui, id, v, width, speed, decimals, None, shown, None, None)
}

/// A float field that accepts its displayed unit and reports a rejected draft.
#[allow(clippy::too_many_arguments)]
pub(crate) fn number_f32_with_unit(
    ui: &Ui, id: &str, v: &mut f32, width: f32, speed: f32, decimals: usize, shown: Option<&str>, unit: &str, usual: Option<f32>,
) -> (bool, bool) {
    let changed = number_f32_box(ui, id, v, width, speed, decimals, None, shown, Some(unit), usual);
    let item = ui.get_id(hidden(id).as_ref()).raw();
    let invalid = NUMBER_INVALID.with_borrow(|drafts| drafts.contains_key(&item));
    (changed, invalid)
}

/// [`number_f32`] with its component `letter` faint inside the box's
/// left (a vector's `X`, a range's `min`).
#[allow(clippy::too_many_arguments)]
pub fn number_f32_lettered(ui: &Ui, id: &str, v: &mut f32, width: f32, speed: f32, decimals: usize, letter: Option<&str>) -> bool {
    number_f32_box(ui, id, v, width, speed, decimals, letter, None, None, None)
}

#[allow(clippy::too_many_arguments)]
fn number_f32_box(
    ui: &Ui,
    id: &str,
    v: &mut f32,
    width: f32,
    speed: f32,
    decimals: usize,
    letter: Option<&str>,
    shown: Option<&str>,
    unit: Option<&str>,
    usual: Option<f32>,
) -> bool {
    let parse = |text: &str| match unit {
        Some(unit) => parse_number_with_unit(text, unit),
        None => parse_number(text),
    };
    let cell = Cell::new(*v);
    let put = |x: f64| {
        let x = x as f32;
        let changed = x.is_finite() && x != cell.get();
        if changed {
            cell.set(x);
        }
        changed
    };
    let changed = number_box(
        ui,
        id,
        width,
        letter,
        NumberBox {
            value: f64::from(*v),
            rest: shown.map_or_else(|| {
                if SHEET_NUMBERS.get().is_some() { v.to_string() } else { fixed(*v, decimals) }
            }, str::to_owned),
            speed,
            whole: false,
            usual: usual.map(f64::from),
            keep_invalid: unit.is_some(),
            parse: &parse,
            typed: &|s| parse(s).is_some_and(put),
            set: &put,
        },
    );
    *v = cell.get();
    changed
}

/// An integer field between `lo` and `hi`: what is typed, stepped or
/// scrubbed is rounded and held in the range.
pub fn number_i64(ui: &Ui, id: &str, v: &mut i64, width: f32, speed: f32, lo: i64, hi: i64) -> bool {
    let cell = Cell::new(*v);
    let put = |x: f64| {
        let n = (x.round() as i64).clamp(lo, hi);
        let changed = n != cell.get();
        cell.set(n);
        changed
    };
    let changed = number_box(
        ui,
        id,
        width,
        None,
        NumberBox {
            value: *v as f64,
            rest: v.to_string(),
            speed,
            whole: true,
            usual: None,
            keep_invalid: false,
            parse: &parse_number,
            typed: &|s| parse_number(s).is_some_and(put),
            set: &put,
        },
    );
    *v = cell.get();
    changed
}

/// A whole-number field that keeps what is typed as typed: `2.75` stays
/// `2.75` (an integer field would cut it to `2`), so the caller refuses a
/// fraction or a value outside `lo` to `hi` with its reason
/// (`crate::ui::kit::form::sheet::integer`). Steps and scrubs move in whole
/// numbers inside the range. `letter` names a run's component inside the
/// box.
#[allow(clippy::too_many_arguments)]
pub fn number_whole(ui: &Ui, id: &str, v: &mut f64, width: f32, speed: f32, lo: f64, hi: f64, letter: Option<&str>) -> bool {
    let cell = Cell::new(*v);
    let typed = |s: &str| match parse_number(s) {
        Some(x) => {
            cell.set(x);
            true
        }
        None => false,
    };
    let set = |x: f64| {
        let x = x.round().clamp(lo, hi);
        let changed = x != cell.get();
        cell.set(x);
        changed
    };
    let changed = number_box(
        ui,
        id,
        width,
        letter,
        NumberBox {
            value: *v,
            rest: format!("{:.0}", *v),
            speed,
            whole: true,
            usual: None,
            keep_invalid: false,
            parse: &parse_number,
            typed: &typed,
            set: &set,
        },
    );
    *v = cell.get();
    changed
}

/// A hex field of `bytes` bytes (1 to 8), shown `0x` and two digits a
/// byte. Typed hex (`0x1F`) or decimal is held to the field's bytes.
pub fn number_hex(ui: &Ui, id: &str, v: &mut u64, width: f32, bytes: usize) -> bool {
    let bytes = bytes.clamp(1, 8);
    let max = if bytes == 8 { u64::MAX } else { (1u64 << (8 * bytes)) - 1 };
    let cell = Cell::new(*v);
    let store = |n: u64| {
        let n = n.min(max);
        let changed = n != cell.get();
        cell.set(n);
        changed
    };
    let typed = |s: &str| {
        let t = s.trim();
        let n = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
            Some(hex) => u64::from_str_radix(hex, 16).ok(),
            None => t.parse::<u64>().ok(),
        };
        n.is_some_and(store)
    };
    let set = |x: f64| store(x.round().clamp(0.0, max as f64) as u64);
    let changed = number_box(
        ui,
        id,
        width,
        None,
        NumberBox {
            value: *v as f64,
            rest: format!("0x{:0w$X}", *v, w = 2 * bytes),
            speed: 1.0,
            whole: true,
            usual: None,
            keep_invalid: false,
            parse: &parse_number,
            typed: &typed,
            set: &set,
        },
    );
    *v = cell.get();
    changed
}

/// A row of float fields (a vector, a pair of bounds): equal widths 4 pt
/// apart that sum to `width`, each with its left edge in its axis colour
/// when `axes`.
pub fn number_row_f32(ui: &Ui, id: &str, v: &mut [f32], width: f32, speed: f32, decimals: usize, axes: bool) -> bool {
    let n = v.len();
    if n == 0 {
        return false;
    }
    let gap = space::FIELD;
    let each = ((width - gap * (n - 1) as f32) / n as f32).max(1.0);
    let base = hidden(id).into_owned();
    let mut changed = false;
    for (i, value) in v.iter_mut().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, gap);
        }
        changed |= number_f32(ui, &format!("{base}-{i}"), value, each, speed, decimals);
        if axes {
            let [x0, y0] = ui.item_rect_min();
            let y1 = ui.item_rect_max()[1];
            paint()
                .add_rect([x0, y0], [x0 + AXIS_EDGE, y1], ink(AXES[i.min(3)]))
                .filled(true)
                .build();
        }
    }
    changed
}

/// What a [`value_bar`] shows and how far it runs.
#[derive(Clone, Copy, Debug)]
pub struct ValueBar<'a> {
    /// The short name drawn inside the bar ("" for none).
    pub label: &'a str,
    pub lo: f32,
    pub hi: f32,
    pub decimals: usize,
    /// The unit after the number in the hint ("" for none).
    pub unit: &'a str,
}

/// The fraction of a bar `v` fills between `lo` and `hi`.
pub fn bar_fraction(v: f32, lo: f32, hi: f32) -> f32 {
    if hi <= lo || !v.is_finite() {
        return 0.0;
    }
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// Where a bar's fill starts and ends for `v` between `lo` and `hi`: from
/// nothing, so a value of nothing is an empty bar, and one that can go both
/// ways fills to the side it is on.
pub fn bar_span(v: f32, lo: f32, hi: f32) -> [f32; 2] {
    let (at, nothing) = (bar_fraction(v, lo, hi), bar_fraction(0.0, lo, hi));
    if v.is_finite() && lo < 0.0 && hi > 0.0 { [at.min(nothing), at.max(nothing)] } else { [0.0, at] }
}

/// `v` with `decimals` places, as every number on the screens is written:
/// what rounds to nothing is nothing, never minus nothing.
pub fn fixed(v: f32, decimals: usize) -> String {
    let text = format!("{v:.decimals$}");
    match text.strip_prefix('-') {
        Some(rest) if rest.bytes().all(|b| matches!(b, b'0' | b'.')) => rest.to_owned(),
        _ => text,
    }
}

/// The number a visual control hints: `decimals` places and its unit.
pub fn hint_number(v: f32, decimals: usize, unit: &str) -> String {
    let n = fixed(v, decimals);
    if unit.is_empty() { n } else { format!("{n} {unit}") }
}

/// Where a value control's track ends and its number's well begins, in a
/// control spanning `x0`..`x1`: the well is as wide as the widest number
/// `bar` can show (its ends and the `number_w` shown now), so the track
/// does not jitter as the value moves. The track keeps at least half the
/// control.
fn value_well_left(ui: &Ui, x0: f32, x1: f32, number_w: f32, bar: Option<&ValueBar<'_>>) -> f32 {
    let widest = bar.map_or(number_w, |b| {
        [b.lo, b.hi].iter().map(|&e| ui.calc_text_size(hint_number(e, b.decimals, b.unit))[0]).fold(number_w, f32::max)
    });
    value_track_end(x0, x1, widest)
}

/// The end of a value control's track before a well for a number
/// `widest` points wide with the control inset on both sides. The track keeps at least half the width.
fn value_track_end(x0: f32, x1: f32, widest: f32) -> f32 {
    (x1 - widest - 2.0 * space::edge()).max(x0 + (x1 - x0) * 0.5).round()
}

/// A value set by dragging (design-standards.md, "Visual tools", rule 1):
/// a bar `width` wide whose fill is the value between `lo` and `hi`, its
/// short label inside. Drag along it to change the value; the number
/// shows in the text colour in its own well at the right, which the fill
/// never runs under; a double-click types an exact value. Whether the
/// value changed.
pub fn value_bar(ui: &Ui, id: &str, v: &mut f32, width: f32, bar: ValueBar<'_>) -> bool {
    value_bar_shown(ui, id, v, width, bar, None)
}

/// Common drag and exact input for the full bar and the short Transform fields.
/// Returns whether the value changed and whether the text input owns the field.
fn bar_input(ui: &Ui, id: &str, v: &mut f32, width: f32, bar: ValueBar<'_>) -> (bool, bool) {
    let span = (bar.hi - bar.lo).max(f32::EPSILON);
    let format = format!("%.{}f", bar.decimals);
    let label = hidden(id).into_owned();
    let cid = CString::new(label.as_str()).unwrap_or_default();
    // SAFETY: hashes the label on the current window's ID stack, as the
    // drag does, and reads whether that item is a text input.
    let typing = unsafe { dear_imgui_rs::sys::igTempInputIsActive(dear_imgui_rs::sys::igGetID_Str(cid.as_ptr())) };
    ui.set_next_item_width(width.max(1.0));
    if !typing {
        push_colour(StyleColor::Text, HIDDEN_TEXT);
    }
    let changed = {
        let drag = Drag::<f32, _>::new(label.as_str()).speed(span / width.max(40.0)).range(bar.lo, bar.hi);
        match NumericFormat::new(format.as_str()) {
            Ok(f) => drag.display_format(f).build(ui, v),
            Err(_) => drag.build(ui, v),
        }
    };
    if !typing {
        pop_colours(1);
    }
    #[cfg(feature = "native")]
    crate::probe::label_last_item(&format!("{}{label}", bar.label));
    crate::ui::kit::tips::drawn(bar.label);
    tips::range(&hint_number(bar.lo, bar.decimals, ""), &hint_number(bar.hi, bar.decimals, bar.unit));
    if changed && v.is_finite() {
        *v = v.clamp(bar.lo, bar.hi);
    }
    // SAFETY: as above.
    let typing = unsafe { dear_imgui_rs::sys::igTempInputIsActive(dear_imgui_rs::sys::igGetID_Str(cid.as_ptr())) };
    if typing {
        focus_ring(ui);
    }
    (changed, typing)
}

/// [`value_bar`] whose number is `shown`, for a value the bar moves through
/// a scale (a distance dragged as its power of ten, shown in km).
pub fn value_bar_shown(ui: &Ui, id: &str, v: &mut f32, width: f32, bar: ValueBar<'_>, shown: Option<&str>) -> bool {
    let (changed, typing) = bar_input(ui, id, v, width, bar);
    let name = if bar.label.is_empty() { "Value" } else { bar.label };
    tips::last(ui, &tips::Tip::new(name, "Drag to adjust it. Double-click to type an exact value"));
    if typing {
        return changed;
    }
    let active = ui.is_item_active();
    let hovered = ui.is_item_hovered();
    let [x0, y0] = ui.item_rect_min();
    let [x1, y1] = ui.item_rect_max();
    let dl = paint();
    let fill = if active { VALUE_FILL_DRAG } else if hovered { VALUE_FILL_HOVER } else { VALUE_FILL };
    // The value is always there: a slider is its label and its number.
    let number = shown.map_or_else(|| hint_number(*v, bar.decimals, bar.unit), str::to_owned);
    let number_w = ui.calc_text_size(&number)[0];
    let track_x1 = value_well_left(ui, x0, x1, number_w, if shown.is_some() { None } else { Some(&bar) });
    let across = |share: f32| x0 + 1.0 + (track_x1 - x0 - 1.0) * share;
    let right = across(bar_fraction(*v, bar.lo, bar.hi));
    let [from, to] = bar_span(*v, bar.lo, bar.hi).map(across);
    if to > from + 0.5 {
        let _clip = dl.clip([if from > x0 + 1.0 { from } else { x0 }, y0], [to, y1]);
        dl.add_rect([x0 + 1.0, y0 + 1.0], [x1 - 1.0, y1 - 1.0], ink(fill)).rounding((CONTROL_R - 1.0).max(0.0)).filled(true).build();
    }
    if track_x1 < x1 - 1.0 {
        dl.add_line([track_x1 + 0.5, y0 + 3.0], [track_x1 + 0.5, y1 - 3.0], ink(LINE)).build();
    }
    if active || hovered {
        // The handle: where a drag takes hold.
        dl.add_line([right, y0 + 3.0], [right, y1 - 3.0], ink(if active { ACCENT } else { DIM })).thickness(2.0).build();
    }
    let top = text_top(ui, y0, y1 - y0);
    let label_room = track_x1 - x0 - 2.0 * space::edge();
    if !bar.label.is_empty() && label_room > 12.0 {
        let text = fit(ui, bar.label, label_room);
        dl.add_text([x0 + space::edge(), top], ink(if active || hovered { TEXT } else { DIM }), text);
    }
    dl.add_text([x1 - space::edge() - number_w, top], ink(TEXT), number);
    drop(dl);
    if hovered {
        ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
    }
    if active {
        focus_ring(ui);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A number box reads what is typed (decimal, or hex after `0x`),
    /// steps by one or ten with Shift, and scrubs from where the drag
    /// began, in whole steps for a whole number.
    #[test]
    fn a_number_box_types_steps_and_scrubs() {
        assert_eq!(parse_number(" 2.75 "), Some(2.75));
        assert_eq!(parse_number("-3"), Some(-3.0));
        assert_eq!(parse_number("0x1F"), Some(31.0));
        assert_eq!(parse_number("Mixed"), None);
        assert_eq!(parse_number("inf"), None);
        assert_eq!((number_step(true, false), number_step(false, false)), (1.0, -1.0));
        assert_eq!((number_step(true, true), number_step(false, true)), (10.0, -10.0));
        assert_eq!(scrub_value(5.0, 12.0, 0.2, true), 7.0);
        assert_eq!(scrub_value(5.0, -12.0, 0.2, true), 3.0);
        // The speed is an f32 (Dear ImGui's drag speed): 0.01 is f32-near.
        assert!((scrub_value(1.0, 10.0, 0.01, false) - 1.1).abs() < 1e-6);
    }

    /// Display precision keeps significant small fractions and one
    /// decimal on ordinary values without a column of trailing zeros.
    #[test]
    fn tag_data_numbers_trim_only_display_zeros() {
        for (v, text) in [(0.0, "0"), (-0.0, "0"), (1.0, "1.0"), (0.38, "0.38"),
            (1.5, "1.5"), (0.001, "0.001"), (0.00001, "0.00001"), (10000.0, "10000")] {
            assert_eq!(sheet_float(v), text);
        }
    }

    #[test]
    fn a_bar_fills_by_its_value_and_never_past_its_ends() {
        assert_eq!(bar_fraction(0.5, 0.0, 1.0), 0.5);
        assert_eq!(bar_fraction(-3.0, 0.0, 1.0), 0.0);
        assert_eq!(bar_fraction(9.0, 0.0, 1.0), 1.0);
        assert_eq!(bar_fraction(1.0, 1.0, 1.0), 0.0);
        assert_eq!(bar_fraction(f32::NAN, 0.0, 1.0), 0.0);
    }

    #[test]
    fn a_bar_that_goes_both_ways_fills_from_nothing() {
        // 0% of -300% to 99% is an empty bar.
        let [from, to] = bar_span(0.0, -300.0, 99.0);
        assert_eq!(from, to);
        assert_eq!(bar_span(50.0, -100.0, 100.0), [0.5, 0.75]);
        assert_eq!(bar_span(-50.0, -100.0, 100.0), [0.25, 0.5]);
        assert_eq!(bar_span(0.5, 0.0, 1.0), [0.0, 0.5]);
        assert_eq!(bar_span(5.0, 0.0, 0.0), [0.0, 0.0]);
    }

    #[test]
    fn no_number_reads_minus_nothing() {
        for (v, places, text) in [(-0.0, 1, "0.0"), (-0.04, 1, "0.0"), (-0.0, 0, "0"), (-0.06, 1, "-0.1"), (-10.0, 0, "-10"), (0.5, 2, "0.50"), (f32::NEG_INFINITY, 1, "-inf")] {
            assert_eq!(fixed(v, places), text);
        }
        assert_eq!(hint_number(-0.001, 1, "\u{b0}"), "0.0 \u{b0}");
    }

    #[test]
    fn a_hint_has_its_places_and_unit() {
        assert_eq!(hint_number(0.5, 2, ""), "0.50");
        assert_eq!(hint_number(30.0, 0, "deg"), "30 deg");
    }

    #[test]
    fn a_value_keeps_its_own_well_beside_the_track() {
        // A 40-point number in a 200-point bar: the track ends 56 short.
        assert_eq!(value_track_end(0.0, 200.0, 40.0), 144.0);
        // A narrow bar keeps half its width for the track.
        assert_eq!(value_track_end(0.0, 60.0, 40.0), 30.0);
    }
}
