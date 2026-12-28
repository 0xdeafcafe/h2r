//! Relative numeric controls with a dial, direction ball, or two-ended range.
//! Each keeps the values it is given in the caller's hands.

use std::cell::Cell;

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::field;
use super::menu;
use super::number::{self, ValueBar, bar_fraction, hint_number};
use super::tips::{self, Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, label, touch};
use crate::theme;

/// The numbers a dial can turn to. Enter opens the same field as a double click.
fn exact(ui: &Ui, on: &Touch, id: &str, value: &mut f32, ends: [f32; 2]) -> bool {
    let [lo, hi] = ends;
    let popup = format!("##{id}-exact");
    let double = on.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
    let enter = on.key(ui, Key::Enter) || on.key(ui, Key::KeypadEnter);
    if crate::ui::kit::touch::disabled::off_now().is_none() && (double || enter) {
        menu::open_below(ui, &popup, false);
    }
    let Some(_open) = menu::popup(ui, &popup) else { return false };
    if ui.is_window_appearing() {
        ui.set_keyboard_focus_here();
    }
    let mut typed = *value;
    let range = format!("Type it, from {lo} to {hi}");
    let tip = Tip::new("Exact value", &range).key(Bound::Focused("Return"));
    let edited = field::input_f32(ui, "##exact", tip, &mut typed, size::DIAL_ENTRY);
    let was = *value;
    if edited && typed.is_finite() {
        *value = typed.clamp(lo, hi);
    }
    if (!enter && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter))) || ui.is_key_pressed(Key::Escape) {
        ui.close_current_popup();
    }
    *value != was
}

/// [`number::value_bar`] for a whole number between `lo` and `hi`.
pub(crate) fn count_bar(ui: &Ui, id: &str, label: &str, v: &mut u32, lo: u32, hi: u32, width: f32) -> bool {
    let mut x = *v as f32;
    let bar = ValueBar { label, lo: lo as f32, hi: hi as f32, decimals: 0, unit: "" };
    if !number::value_bar(ui, id, &mut x, width, bar) {
        return false;
    }
    let n = whole(x, lo, hi);
    let changed = n != *v;
    *v = n;
    changed
}

/// `x` as a whole number between `lo` and `hi`.
fn whole(x: f32, lo: u32, hi: u32) -> u32 {
    if !x.is_finite() {
        return lo;
    }
    (x.round().max(0.0) as u32).clamp(lo, hi.max(lo))
}

/// What a [`dial`] turns.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Dial<'a> {
    /// The short name under the dial ("" for none).
    pub label: &'a str,
    pub lo: f32,
    pub hi: f32,
    pub unit: &'a str,
    pub decimals: usize,
    /// A compass: the needle points at the pointer and the value wraps
    /// (a heading). Otherwise a knob over a 270 degree sweep, turned by
    /// dragging up or right.
    pub compass: bool,
}

impl Dial<'_> {
    pub(crate) fn width(self, ui: &Ui) -> f32 {
        size::DIAL.max(crate::ui::kit::words::caption_width(ui, self.label))
    }
}

/// The value a compass dial reads for a pointer at (`dx`, `dy`) from its
/// centre (screen points, y down): degrees counter-clockwise from +x,
/// wrapped into `lo`..`lo + 360` and held within `hi`.
fn compass_value(dx: f32, dy: f32, lo: f32, hi: f32) -> f32 {
    let deg = (-dy).atan2(dx).to_degrees();
    (lo + (deg - lo).rem_euclid(360.0)).min(hi)
}

/// Where a knob's needle stands for `frac` of its sweep, in radians (0 is
/// +x, clockwise on screen): from lower left round the top to lower right.
fn knob_angle(frac: f32) -> f32 {
    std::f32::consts::PI * (0.75 + 1.5 * frac.clamp(0.0, 1.0))
}

/// An angle or a strength as a dial. Drag to turn it; the number shows
/// in its middle on hover or drag; a double-click types one. Whether the
/// value changed.
pub(crate) fn dial(ui: &Ui, id: &str, v: &mut f32, d: Dial<'_>) -> bool {
    let caption_h = if d.label.is_empty() { 0.0 } else { theme::CAPTION_SIZE + 4.0 };
    let w = d.width(ui);
    let name = if d.label.is_empty() { "Dial" } else { d.label };
    let shown = hint_number(*v, d.decimals, d.unit);
    let tip = Tip::new(name, "Drag or use the arrow keys to turn it").note(&shown).key(Bound::Focused("Return"));
    let on = touch(ui, &label(d.label, id), [w, size::DIAL + caption_h], &tip);
    let hovered = on.hovered;
    tips::range(&hint_number(d.lo, d.decimals, ""), &hint_number(d.hi, d.decimals, d.unit));
    let active = on.held;
    let [x, y] = on.min;
    let c = [x + w * 0.5, y + size::DIAL * 0.5];
    let r = size::DIAL * 0.5 - 3.0;
    let span = (d.hi - d.lo).max(f32::EPSILON);
    let mut changed = false;
    if active && ui.is_mouse_down(MouseButton::Left) && crate::ui::kit::touch::posed().is_none() && crate::ui::kit::touch::disabled::off_now().is_none() {
        let next = if d.compass {
            let m = ui.io().mouse_pos();
            let (dx, dy) = (m[0] - c[0], m[1] - c[1]);
            if dx * dx + dy * dy > 16.0 { compass_value(dx, dy, d.lo, d.hi) } else { *v }
        } else {
            let [dx, dy] = ui.io().mouse_delta();
            (*v + (dx - dy) * span / 160.0).clamp(d.lo, d.hi)
        };
        if next.is_finite() && next != *v {
            *v = next;
            changed = true;
        }
    }
    if crate::ui::kit::touch::disabled::off_now().is_none() {
        let step = if ui.io().key_shift() { span / 10.0 } else { span / 100.0 };
        let direction = arrow(ui, &on);
        let next = if on.key(ui, Key::Home) {
            Some(d.lo)
        } else if on.key(ui, Key::End) {
            Some(d.hi)
        } else {
            (direction != 0.0).then(|| (*v + step * direction).clamp(d.lo, d.hi))
        };
        if let Some(next) = next {
            changed |= next != *v;
            *v = next;
        }
    }
    let dl = theme::paint();
    let lit = if active { t::ACCENT } else if hovered { t::TEXT } else { t::DIM };
    let tau = std::f32::consts::TAU;
    dl.add_circle(c, r, theme::ink(if hovered || active { t::FIELD_HOVER } else { t::FIELD })).build();
    if d.compass {
        dl.add_arc(c, r, 0.0, tau, theme::ink(t::FIELD_LINE), 1.5);
        for q in 0..4 {
            let a = tau * q as f32 / 4.0;
            dl.add_line([c[0] + a.cos() * (r - 3.0), c[1] + a.sin() * (r - 3.0)], [c[0] + a.cos() * r, c[1] + a.sin() * r], theme::ink(t::DIM))
                .build();
        }
        let a = -v.to_radians();
        let tip = [c[0] + a.cos() * r, c[1] + a.sin() * r];
        dl.add_line([c[0] + a.cos() * r * 0.5, c[1] + a.sin() * r * 0.5], tip, theme::ink(lit)).thickness(2.0).build();
        dl.add_circle(tip, 3.0, theme::ink(lit)).build();
    } else {
        let frac = bar_fraction(*v, d.lo, d.hi);
        dl.add_arc(c, r, knob_angle(0.0), knob_angle(1.0), theme::ink(t::FIELD_LINE), 2.0);
        if frac > 0.0 {
            dl.add_arc(c, r, knob_angle(0.0), knob_angle(frac), theme::ink(lit), 2.5);
        }
        let a = knob_angle(frac);
        dl.add_circle([c[0] + a.cos() * r, c[1] + a.sin() * r], 3.0, theme::ink(lit)).build();
    }
    if hovered || active {
        let number = hint_number(*v, d.decimals, "");
        let nw = crate::ui::kit::words::caption_width(ui, &number);
        let at = [(c[0] - nw * 0.5).round(), (c[1] - theme::CAPTION_SIZE * 0.5).round()];
        crate::ui::kit::words::caption_text(ui, &dl, at, theme::ink(if active { t::TEXT } else { t::DIM }), &number);
    }
    if !d.label.is_empty() {
        let label_w = crate::ui::kit::words::caption_width(ui, d.label);
        let at = [(x + (w - label_w) * 0.5).round(), y + size::DIAL + 2.0];
        crate::ui::kit::words::caption_text(ui, &dl, at, theme::ink(if hovered || active { t::TEXT } else { t::DIM }), d.label);
    }
    on.ring(ui, &dl, false);
    if active && crate::ui::kit::touch::posed().is_none() {
        crate::ui::kit::tips::now(ui, hint_number(*v, d.decimals, d.unit));
    }
    exact(ui, &on, id, v, [d.lo, d.hi]) || changed
}

/// Where a direction (`yaw`, `pitch` in degrees; yaw counter-clockwise
/// from +x seen from above, pitch up from the horizon) sits on a ball
/// looked down on: the zenith at the centre, the horizon on the rim, in
/// units of the radius (x right, y down). Below the horizon it stays on
/// the rim.
pub(crate) fn ball_point(yaw: f32, pitch: f32) -> [f32; 2] {
    let r = 1.0 - pitch.clamp(0.0, 90.0) / 90.0;
    let a = yaw.to_radians();
    [a.cos() * r, -a.sin() * r]
}

/// The direction a pointer at `p` (units of the radius from the centre)
/// sets: inside the rim the sky above, past it below the horizon, down
/// to `pitch_min` at twice the radius.
pub(crate) fn ball_direction(p: [f32; 2], pitch_min: f32) -> (f32, f32) {
    let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
    let yaw = (-p[1]).atan2(p[0]).to_degrees().rem_euclid(360.0);
    let pitch = if r <= 1.0 { (1.0 - r) * 90.0 } else { ((1.0 - r) * 90.0).max(pitch_min.min(0.0)) };
    (yaw, pitch)
}

/// A direction as a ball seen from above: drag the light round it. The
/// centre is straight up, the rim the horizon; drag past the rim to put
/// it below. Whether the direction changed.
pub(crate) fn direction_ball(ui: &Ui, id: &str, yaw: &mut f32, pitch: &mut f32, size: f32, pitch_min: f32) -> bool {
    let shown = format!("{:.0}° round · {:.0}° up", *yaw, *pitch);
    let tip = Tip::new("Direction", "Drag to point it. The arrows turn or tilt it").note(&shown);
    let on = touch(ui, &format!("##{id}"), [size, size], &tip);
    let (hovered, active) = (on.hovered, on.held);
    let [x, y] = on.min;
    let c = [x + size * 0.5, y + size * 0.5];
    let r = (size * 0.5 - space::icon() - 1.0).max(1.0);
    let mut changed = false;
    if active && ui.is_mouse_down(MouseButton::Left) && crate::ui::kit::touch::posed().is_none() && crate::ui::kit::touch::disabled::off_now().is_none() {
        let m = ui.io().mouse_pos();
        let (ny, np) = ball_direction([(m[0] - c[0]) / r, (m[1] - c[1]) / r], pitch_min);
        if (ny - *yaw).abs() > 1e-3 || (np - *pitch).abs() > 1e-3 {
            *yaw = ny;
            *pitch = np;
            changed = true;
        }
    }
    if crate::ui::kit::touch::disabled::off_now().is_none() {
        let step = if ui.io().key_shift() { 10.0 } else { 1.0 };
        let yaw_step = key_step(ui, &on, Key::RightArrow, Key::LeftArrow);
        let pitch_step = key_step(ui, &on, Key::DownArrow, Key::UpArrow);
        if yaw_step != 0.0 || pitch_step != 0.0 {
            let next_yaw = (*yaw + yaw_step * step).rem_euclid(360.0);
            let next_pitch = (*pitch + pitch_step * step).clamp(pitch_min.min(0.0), 90.0);
            changed |= next_yaw != *yaw || next_pitch != *pitch;
            (*yaw, *pitch) = (next_yaw, next_pitch);
        }
    }
    let p = ball_point(*yaw, *pitch);
    let at = [c[0] + p[0] * r, c[1] + p[1] * r];
    let below = *pitch < 0.0;
    let dl = theme::paint();
    dl.add_circle(c, r, theme::ink(t::DIRECTION_SHADE)).build();
    if !below {
        // The lit side, toward the light.
        dl.add_circle([c[0] + p[0] * r * 0.4, c[1] + p[1] * r * 0.4], r * 0.55, theme::ink(t::DIRECTION_LIT)).build();
    }
    let tau = std::f32::consts::TAU;
    dl.add_arc(c, r, 0.0, tau, theme::ink(if hovered || active { t::FIELD_HOVER } else { t::FIELD_LINE }), 1.5);
    dl.add_arc(c, r * 0.5, 0.0, tau, theme::ink(theme::faded(t::FIELD_LINE, 0.6)), 1.0);
    for q in 0..4 {
        let a = tau * q as f32 / 4.0;
        dl.add_line([c[0] + a.cos() * (r - 4.0), c[1] + a.sin() * (r - 4.0)], [c[0] + a.cos() * r, c[1] + a.sin() * r], theme::ink(t::DIM))
            .build();
    }
    dl.add_line(c, at, theme::ink(theme::faded(t::DIRECTION_MARK, 0.5))).build();
    let light = if active { t::ACCENT } else { t::DIRECTION_MARK };
    if below {
        dl.add_arc(at, 4.5, 0.0, tau, theme::ink(light), 1.5);
    } else {
        dl.add_circle(at, if hovered || active { 5.5 } else { 4.5 }, theme::ink(light)).build();
    }
    on.ring(ui, &dl, false);
    if active && crate::ui::kit::touch::posed().is_none() {
        crate::ui::kit::tips::now(ui, format!("{:.0}° round · {:.0}° up", *yaw, *pitch));
    }
    changed
}

thread_local! {
    /// The handle a [`range_bar`] drag took hold of: the upper one or not.
    static RANGE_HANDLE: Cell<Option<(u32, bool)>> = const { Cell::new(None) };
}

/// Which handle of a range a press at `at` takes: the upper one when it
/// is the nearer (or the press is past both).
fn nearer_upper(at: f32, lo: f32, hi: f32) -> bool {
    (at - hi).abs() < (at - lo).abs() || at > hi
}

/// A range as one bar with two handles: the fill between them is the
/// range. Drag a handle; the numbers show on hover or drag. Whether
/// either end changed.
pub(crate) fn range_bar(ui: &Ui, id: &str, lo: &mut f32, hi: &mut f32, bounds: [f32; 2], width: f32) -> bool {
    let h = size::field();
    let shown = format!("{lo:.2} to {hi:.2}");
    let tip = Tip::new("Range", "Drag either end. Up and Down pick an end, Left and Right move it").note(&shown);
    let on = touch(ui, &format!("##{id}"), [width, h], &tip);
    let (hovered, active) = (on.hovered, on.held);
    let [x, y] = on.min;
    let pad = space::icon() + 1.0;
    let (x0, x1) = (x + pad, x + width - pad);
    let span = (bounds[1] - bounds[0]).max(f32::EPSILON);
    let to_x = |v: f32| x0 + (x1 - x0) * bar_fraction(v, bounds[0], bounds[1]);
    let was = (*lo, *hi);
    let mut upper = RANGE_HANDLE.get().is_some_and(|(id, upper)| id == on.id && upper);
    if crate::ui::kit::touch::disabled::off_now().is_none() && crate::ui::kit::touch::posed().is_none() {
        let mut next = None;
        if active && ui.is_mouse_down(MouseButton::Left) {
            let m = ui.io().mouse_pos()[0];
            let at = bounds[0] + span * ((m - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0);
            if on.pressed {
                upper = nearer_upper(at, *lo, *hi);
                RANGE_HANDLE.set(Some((on.id, upper)));
            }
            next = Some(at);
        } else if on.focused {
            let pick = key_step(ui, &on, Key::DownArrow, Key::UpArrow);
            if pick != 0.0 {
                upper = pick > 0.0;
                RANGE_HANDLE.set(Some((on.id, upper)));
            }
            let direction = key_step(ui, &on, Key::LeftArrow, Key::RightArrow);
            let step = if ui.io().key_shift() { span / 10.0 } else { span / 100.0 };
            if direction != 0.0 {
                next = Some(((if upper { *hi } else { *lo }) + step * direction).clamp(bounds[0], bounds[1]));
            }
        }
        if let Some(at) = next {
            if upper {
                *hi = at.max(*lo);
            } else {
                *lo = at.min(*hi);
            }
        }
    }
    let dl = theme::paint();
    dl.add_rect([x, y + 4.0], [x + width, y + h - 4.0], theme::ink(t::FIELD)).rounding(theme::CONTROL_R).filled(true).build();
    let fill = if active { t::ACCENT_PRESS } else if hovered { t::ACCENT_HOVER } else { t::VALUE };
    dl.add_rect([to_x(*lo), y + 5.0], [to_x(*hi), y + h - 5.0], theme::ink(fill)).rounding(theme::CONTROL_R).filled(true).build();
    for (v, this_is_upper) in [(*lo, false), (*hi, true)] {
        let held = (active || on.focused) && this_is_upper == upper;
        let colour = if held { t::ACCENT } else if hovered { t::TEXT } else { t::DIM };
        dl.add_rect([to_x(v) - 2.0, y + 2.0], [to_x(v) + 2.0, y + h - 2.0], theme::ink(colour)).filled(true).build();
    }
    on.ring(ui, &dl, false);
    if hovered || active {
        ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::ResizeEW));
        if active && crate::ui::kit::touch::posed().is_none() {
            crate::ui::kit::tips::now(ui, format!("{lo:.2} to {hi:.2}"));
        }
    }
    (*lo, *hi) != was
}

fn key_step(ui: &Ui, on: &Touch, down: Key, up: Key) -> f32 {
    f32::from(u8::from(on.key(ui, up))) - f32::from(u8::from(on.key(ui, down)))
}

fn arrow(ui: &Ui, on: &Touch) -> f32 {
    key_step(ui, on, Key::LeftArrow, Key::RightArrow) + key_step(ui, on, Key::DownArrow, Key::UpArrow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_is_whole_and_within_its_ends() {
        assert_eq!(whole(2.6, 1, 64), 3);
        assert_eq!(whole(-4.0, 1, 64), 1);
        assert_eq!(whole(900.0, 1, 64), 64);
        assert_eq!(whole(f32::NAN, 1, 64), 1);
    }

    #[test]
    fn a_compass_reads_counter_clockwise_from_the_right() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert!(near(compass_value(10.0, 0.0, 0.0, 360.0), 0.0));
        // Up on screen is a quarter turn counter-clockwise.
        assert!(near(compass_value(0.0, -10.0, 0.0, 360.0), 90.0));
        assert!(near(compass_value(-10.0, 0.0, 0.0, 360.0), 180.0));
        assert!(near(compass_value(0.0, 10.0, 0.0, 360.0), 270.0));
        // A range that starts below zero keeps the negative half.
        assert!(near(compass_value(0.0, 10.0, -180.0, 180.0), -90.0));
    }

    #[test]
    fn a_knob_sweeps_from_lower_left_to_lower_right() {
        let pi = std::f32::consts::PI;
        assert_eq!(knob_angle(0.0), pi * 0.75);
        assert_eq!(knob_angle(1.0), pi * 2.25);
        assert_eq!(knob_angle(7.0), knob_angle(1.0));
    }

    #[test]
    fn the_ball_puts_the_zenith_in_the_middle_and_the_horizon_on_the_rim() {
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4;
        assert!(near(ball_point(0.0, 90.0), [0.0, 0.0]));
        assert!(near(ball_point(0.0, 0.0), [1.0, 0.0]));
        // Yaw runs counter-clockwise seen from above: 90 is up the screen.
        assert!(near(ball_point(90.0, 0.0), [0.0, -1.0]));
        assert!(near(ball_point(180.0, 45.0), [-0.5, 0.0]));
        // Below the horizon stays on the rim.
        assert!(near(ball_point(0.0, -30.0), [1.0, 0.0]));
    }

    #[test]
    fn a_drag_on_the_ball_reads_back_the_direction_it_shows() {
        for (yaw, pitch) in [(30.0f32, 60.0f32), (200.0, 10.0), (359.0, 80.0)] {
            let (y, p) = ball_direction(ball_point(yaw, pitch), -90.0);
            assert!((y - yaw).abs() < 1e-2 && (p - pitch).abs() < 1e-2, "{yaw} {pitch} read {y} {p}");
        }
        // Past the rim is below the horizon, no lower than the floor.
        assert!((ball_direction([1.5, 0.0], -90.0).1 + 45.0).abs() < 1e-3);
        assert_eq!(ball_direction([3.0, 0.0], -90.0).1, -90.0);
        assert_eq!(ball_direction([1.5, 0.0], 0.0).1, 0.0);
    }

    #[test]
    fn a_press_takes_the_nearer_handle() {
        assert!(!nearer_upper(0.1, 0.2, 0.8));
        assert!(nearer_upper(0.7, 0.2, 0.8));
        assert!(nearer_upper(0.95, 0.2, 0.8));
        // Both handles together: a press above takes the upper one.
        assert!(nearer_upper(0.6, 0.5, 0.5));
        assert!(!nearer_upper(0.4, 0.5, 0.5));
    }
}
