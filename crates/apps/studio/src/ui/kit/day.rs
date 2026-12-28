//! A day as a line: how high the sun is at each hour, over a sky as light as
//! it is then, with the sun where it stands now. A press or a drag anywhere on
//! it answers the hour there. The screen has the day; this draws it.

use dear_imgui_rs::{Key, MouseCursor, Ui};

use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, finish, line, text, tight, touch};
use crate::theme;

/// How tall the day is, and the hours written under it.
const DAY: f32 = 64.0;
const HOURS: f32 = 24.0;
const WRITTEN: [u32; 5] = [0, 6, 12, 18, 24];
const SUN: f32 = 5.0;
/// Degrees at the top of the part, at least: a low winter sun is low on it.
const HIGH: f32 = 60.0;
/// What a drag goes by, and a press of Left or Right.
const FIVE_MINUTES: f32 = 1.0 / 12.0;
const QUARTER: f32 = 0.25;

const NIGHT: [f32; 3] = [0.05, 0.07, 0.13];
const LOW: [f32; 3] = [0.72, 0.42, 0.26];
const NOON: [f32; 3] = [0.33, 0.52, 0.76];

pub(crate) struct DayLine<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub width: f32,
    /// How many degrees up the sun is, from one midnight to the next.
    pub heights: &'a [f32],
    pub hour: f32,
    /// Hours to mark: where something has a key.
    pub marks: &'a [f32],
    pub off: Option<&'a str>,
}

impl DayLine<'_> {
    /// The hour it was dragged to, when that is another.
    pub(crate) fn show(&self, ui: &Ui) -> Option<f32> {
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let [x, y] = ui.cursor_screen_pos();
        let on = tight(ui, || touch(ui, &format!("##{}", self.id), [self.width, DAY], &self.tip));
        let wide = self.width.max(1.0);
        let mut to = None;
        if self.off.is_none() && crate::ui::kit::touch::posed().is_none() {
            if on.hovered || on.held {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
            }
            if on.held && !on.focused || on.pressed {
                to = Some(hour_at((ui.io().mouse_pos()[0] - x) / wide));
            }
            for (key, by) in [(Key::LeftArrow, -QUARTER), (Key::RightArrow, QUARTER)] {
                if on.key(ui, key) {
                    to = Some((self.hour + by).rem_euclid(HOURS));
                }
            }
        }
        self.paint(ui, [x, y], [x + wide, y + DAY]);
        finish(ui, &theme::paint(), [x, y], [x + wide, y + DAY], on.focused, false);
        end_at(ui, [x, y + DAY + size::ROW]);
        to.filter(|to| to != &self.hour)
    }

    fn paint(&self, ui: &Ui, a: [f32; 2], b: [f32; 2]) {
        let dl = theme::paint();
        let (wide, middle) = (b[0] - a[0], (a[1] + b[1]) * 0.5);
        let most = self.heights.iter().fold(HIGH, |most, h| most.max(h.abs()));
        let at = |hour: f32, up: f32| [a[0] + hour / HOURS * wide, middle - up / most * (DAY * 0.5 - SUN - 2.0)];
        let each = HOURS / (self.heights.len().max(2) - 1) as f32;
        let points: Vec<[f32; 2]> = self.heights.iter().enumerate().map(|(n, up)| at(n as f32 * each, *up)).collect();
        for (n, pair) in self.heights.windows(2).enumerate() {
            let [left, right] = [pair[0], pair[1]].map(air);
            dl.add_rect_across([points[n][0], a[1]], [points[n + 1][0], b[1]], theme::value_ink(left), theme::value_ink(right));
        }
        fill(&dl, [a[0], middle], b, t::DAY_GROUND);
        for hour in self.marks {
            let [x, _] = at(*hour, 0.0);
            fill(&dl, [x - 1.0, b[1] - space::EDGE], [x + 1.0, b[1]], t::STAGE_GOLD);
        }
        dl.add_polyline(points, theme::ink(t::MARK)).thickness(1.5).build();
        let now = at(self.hour, up_at(self.heights, self.hour));
        fill(&dl, [now[0], a[1]], [now[0] + 1.0, b[1]], theme::faded(t::MARK, 0.5));
        dl.add_circle(now, SUN + 1.5, theme::ink(t::MARK_EDGE)).filled(true).build();
        dl.add_circle(now, SUN, theme::ink(t::STAGE_GOLD)).filled(true).build();
        line(&dl, a, b, t::LINE);
        for hour in WRITTEN {
            let words = format!("{hour:02}");
            let w = ui.calc_text_size(&words)[0].ceil();
            let x = (at(hour as f32, 0.0)[0] - w * 0.5).clamp(a[0], b[0] - w);
            text(ui, &dl, x, b[1], size::ROW, w + 1.0, t::DIM, &words);
        }
    }
}

/// A ground-light sample. The strip stays on one exposure and reports the
/// unclipped linear value even when the colour chip saturates.
pub(crate) fn ground(ui: &Ui, id: &str, width: f32, tip: Tip<'_>, light: Option<[f32; 3]>, selected: bool) -> super::touch::Touch {
    let hit = touch(ui, &format!("##{id}"), [width, DAY], &tip);
    let dl = theme::paint();
    let [x, y] = hit.min;
    fill(&dl, hit.min, hit.max, if selected { t::SELECTED_IDLE } else { hit.ease(t::WINDOW, t::ROW_HOVER, t::SELECTED_CARD) });
    let mut value = String::from("No light data");
    if let Some([r, g, b]) = light {
        let [red, green, blue] = [r, g, b].map(|c| c.clamp(0.0, 1.0).powf(1.0 / 2.2));
        super::touch::fill_value(&dl, [x + 4.0, y + 22.0], [hit.max[0] - 4.0, y + 41.0], [red, green, blue, 1.0]);
        value = format!("{:.2} linear", 0.2126 * r + 0.7152 * g + 0.0722 * b);
    }
    text(ui, &dl, x + 5.0, y, 22.0, width - 10.0, t::TEXT, tip.name);
    text(ui, &dl, x + 5.0, y + 42.0, 21.0, width - 10.0, t::DIM, &value);
    hit.ring(ui, &dl, false);
    hit
}

/// Drag the sun (across and up) or the wind vector (direction and length).
/// Only commit on release. The picture follows the drag before then.
pub(crate) fn direction(ui: &Ui, wind: bool, width: f32, mut value: [f32; 2], off: Option<&str>) -> Option<[f32; 2]> {
    let (id, name, help) = if wind {
        ("##day-wind", "Wind", "Drag the arrow to turn and change speed. Arrows adjust direction and speed")
    } else {
        ("##day-sun", "Sun", "Drag to place the sun. Near its arc it changes the hour. Arrows turn and raise it")
    };
    let _off = super::touch::disabled::off(ui, off);
    let hit = touch(ui, id, [width, DAY], &Tip::new(name, help));
    let [x, y] = hit.min;
    let centre = [x + width * 0.5, y + 35.0];
    let mut commit = false;
    let limit = if wind { [0.0, 1000.0] } else { [-90.0, 90.0] };
    if off.is_none() && super::touch::posed().is_none() {
        let released = ui.is_item_deactivated() && ui.is_mouse_released(dear_imgui_rs::MouseButton::Left);
        if (hit.held && !hit.focused) || released {
            let [mx, my] = ui.io().mouse_pos();
            let (dx, dy) = (centre[0] - mx, centre[1] - my);
            value = if wind {
                [dx.atan2(dy).to_degrees(), dx.hypot(dy) / 2.0]
            } else {
                [360.0 * ((mx - x) / width).clamp(0.0, 1.0), dy * 4.0]
            };
            commit = released;
        }
        for (key, axis, step) in [(Key::LeftArrow, 0, -1.0), (Key::RightArrow, 0, 1.0), (Key::UpArrow, 1, 1.0), (Key::DownArrow, 1, -1.0)] {
            if hit.key(ui, key) {
                value[axis] += if axis == 1 && wind { step * 0.1 } else { step };
                commit = true;
            }
        }
    }
    value[0] = value[0].rem_euclid(360.0);
    value[1] = value[1].clamp(limit[0], limit[1]);
    let dl = theme::paint();
    fill(&dl, hit.min, hit.max, hit.ease(t::WINDOW, t::LINE, t::SELECTED_IDLE));
    let label = if wind { format!("Wind {:.0}° · {:.1} u/s", value[0], value[1]) } else { format!("Sun {:.0}° · {:.0}°", value[0], value[1]) };
    text(ui, &dl, x + 4.0, y, 16.0, width - 8.0, t::TEXT, &label);
    if wind {
        let (s, c) = value[0].to_radians().sin_cos();
        let length = (2.0 * value[1]).clamp(3.0, 20.0);
        let point = |d: f32, side: f32| [centre[0] - s*d + c*side, centre[1] - c*d - s*side];
        let end = point(length, 0.0);
        for at in [centre, point(length - 5.0, 3.0), point(length - 5.0, -3.0)] {
            dl.add_line(at, end, theme::ink(t::TEXT)).thickness(2.0).build();
        }
    } else {
        let p = [x + value[0] * width / 360.0, centre[1] - value[1] / 4.0];
        dl.add_line([x, centre[1]], [x + width, centre[1]], theme::ink(t::DIM)).build();
        dl.add_circle(p, SUN, theme::ink(t::GOLD)).filled(true).build();
    }
    hit.ring(ui, &dl, false);
    commit.then_some(value)
}

/// The hour `along` the part, 0 to 1. The next midnight is this one.
fn hour_at(along: f32) -> f32 {
    let along = if along.is_finite() { along.clamp(0.0, 1.0) } else { 0.0 };
    ((along * HOURS / FIVE_MINUTES).round() * FIVE_MINUTES).rem_euclid(HOURS)
}

/// How high the sun is at `hour`, between the two heights beside it.
fn up_at(heights: &[f32], hour: f32) -> f32 {
    let Some(last) = heights.len().checked_sub(1) else { return 0.0 };
    let place = (hour / HOURS).clamp(0.0, 1.0) * last as f32;
    let n = (place as usize).min(last);
    let next = heights[(n + 1).min(last)];
    heights[n] + (next - heights[n]) * (place - n as f32)
}

/// How light the sky is with the sun `up` degrees over the horizon.
fn air(up: f32) -> [f32; 4] {
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0)) };
    let [r, g, b] = if up < 0.0 { mix(LOW, NIGHT, -up / 12.0) } else { mix(LOW, NOON, up / 18.0) };
    [r, g, b, 1.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_along_it_is_an_hour_and_both_ends_are_midnight() {
        assert_eq!((hour_at(0.0), hour_at(0.5), hour_at(1.0)), (0.0, 12.0, 0.0));
        assert_eq!((hour_at(-3.0), hour_at(f32::NAN)), (0.0, 0.0), "the pointer may be anywhere");
        assert!((hour_at(0.501) - 12.0).abs() < 1e-4, "it goes by five minutes");
    }

    #[test]
    fn the_sun_is_on_the_line_between_two_hours() {
        let heights = [-40.0, 0.0, 50.0, 0.0, -40.0];
        assert_eq!((up_at(&heights, 12.0), up_at(&heights, 9.0), up_at(&heights, 24.0)), (50.0, 25.0, -40.0));
        assert_eq!(up_at(&[], 9.0), 0.0);
    }

    #[test]
    fn it_is_dark_at_night_and_blue_by_day() {
        let light = |up| air(up)[..3].iter().sum::<f32>();
        assert!(light(-40.0) < light(0.0) && light(0.0) < light(50.0));
        assert!(air(50.0)[2] > air(50.0)[0] && air(0.0)[0] > air(0.0)[2]);
    }
}

/// Whole hours for a match. Without an override the map chooses the hour,
/// so there is no thumb until the first press.
pub(crate) fn match_hour(ui: &Ui, wide: f32, hour: Option<i32>, off: Option<&str>) -> Option<i32> {
    let _off = crate::ui::kit::touch::disabled::off(ui, off);
    let [x, y] = ui.cursor_screen_pos();
    let w = wide.max(1.0);
    let tip = Tip::new("Start hour", "Drag or press Left or Right to set the starting light for this game type");
    let on = tight(ui, || touch(ui, "##match-hour", [w, DAY], &tip));
    let mut next = None;
    if off.is_none() && crate::ui::kit::touch::posed().is_none() {
        if on.hovered || on.held {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
        if on.held && !on.focused || on.pressed {
            next = Some(hour_at((ui.io().mouse_pos()[0] - x) / w).round() as i32);
        }
        for (key, step) in [(Key::LeftArrow, -1), (Key::RightArrow, 1)] {
            if on.key(ui, key) {
                next = Some(hour.map_or(12, |h| h + step));
            }
        }
    }
    let dl = theme::paint();
    let at = |h: i32| x + w * h as f32 / HOURS;
    let sky = |h: i32| air(-((h as f32 / HOURS) * std::f32::consts::TAU).cos() * HIGH);
    for h in 0..24 {
        dl.add_rect_across([at(h), y], [at(h + 1), y + DAY], theme::value_ink(sky(h)), theme::value_ink(sky(h + 1)));
        fill(&dl, [at(h), y + DAY - if h % 6 == 0 { 14.0 } else { 6.0 }], [at(h) + 1.0, y + DAY], t::MARK_PART);
    }
    for h in WRITTEN {
        let label = format!("{h:02}");
        let width = ui.calc_text_size(&label)[0].ceil().min(w);
        let left = (at(h as i32) - width * 0.5).clamp(x, (x + w - width).max(x));
        text(ui, &dl, left, y + DAY, size::ROW, width + 1.0, t::DIM, &label);
    }
    if let Some(h) = hour {
        let left = at(h);
        fill(&dl, [left - 1.0, y], [left + 1.0, y + DAY], t::MARK);
        let centre = [left.clamp(x + SUN, (x + w - SUN).max(x + SUN)), y + DAY * 0.5];
        dl.add_circle(centre, SUN + 1.5, theme::ink(t::MARK_EDGE)).filled(true).build();
        dl.add_circle(centre, SUN, theme::ink(t::STAGE_GOLD)).filled(true).build();
    }
    finish(ui, &dl, [x, y], [x + w, y + DAY], on.focused, false);
    end_at(ui, [x, y + DAY + size::ROW]);
    next.map(|h| (h - 1).rem_euclid(24) + 1).filter(|h| Some(*h) != hour)
}

pub(crate) const MATCH_HEIGHT: f32 = DAY + size::ROW;
