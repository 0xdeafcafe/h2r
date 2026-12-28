//! What is drawn over a flat picture to measure it by: rulers along its top
//! and left, named lines, what the part picked really draws within its box,
//! and how far it is from what is beside it. And what is wrong on it, in
//! red, with by how much. The screen says where each is, the picture draws
//! it.

use dear_imgui_rs::Ui;

use super::{Flat, Place};
use crate::theme::Paint;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, aside, fill, label, line, text, touch};

/// The room between two numbers of a ruler, at least.
const APART: f32 = 48.0;
const STEPS: [f32; 9] = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0];
/// How tall a distance's plate is, and the room at its sides.
pub(in crate::ui::kit) const PLATE: f32 = 16.0;
const PLATE_PAD: f32 = 4.0;
/// The bar across each end of a distance, to each side.
const END: f32 = 3.0;
/// How much of a colour is laid over what it is about.
const WASH: f32 = 0.28;

/// A named line of the design, right across the picture.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line<'a> {
    pub name: &'a str,
    /// Down the picture, `at` from its left; or across it, `at` from its top.
    pub down: bool,
    pub at: f32,
}

/// A distance, with its number.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Distance<'a> {
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub words: &'a str,
}

/// What the picture is measured by, over it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Measure<'a> {
    pub lines: &'a [Line<'a>],
    /// What the part picked draws within its box.
    pub ink: Option<[f32; 4]>,
    pub distances: &'a [Distance<'a>],
    /// Where the rulers count from.
    pub from: [f32; 2],
}

/// Something wrong on the picture.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wrong<'a> {
    /// Its own among them.
    pub id: &'a str,
    pub at: [f32; 4],
    /// Shade a clipped strip differently from an overlap.
    pub hatch: bool,
    /// By how much: "12 px".
    pub words: &'a str,
    /// The line of its tooltip.
    pub does: &'a str,
}

fn over(colour: [f32; 4], alpha: f32) -> [f32; 4] {
    [colour[0], colour[1], colour[2], alpha]
}

/// Keep the stroke spacing constant as the picture zooms. A clipped
/// sentence can run a long way beyond the visible part of the picture.
fn hatch(dl: &Paint, place: &Place, a: [f32; 2], b: [f32; 2]) {
    let [x, y] = [0, 1].map(|i| a[i].max(place.corner[i]));
    let [right, bottom] = [0, 1].map(|i| b[i].min(place.corner[i] + place.room[i]));
    if right <= x || bottom <= y {
        return;
    }
    let colour = crate::theme::ink(over(t::ERROR, 0.75));
    let mut along = 6.0;
    while along < right - x + bottom - y {
        let low = (along - (bottom - y)).max(0.0);
        let high = along.min(right - x);
        dl.add_line([x + low, y + along - low], [x + high, y + along - high], colour).build();
        along += 6.0;
    }
}

fn offset_words([x, y]: [f32; 2], [to_x, to_y]: [f32; 2]) -> String {
    let (across, down) = ((to_x - x).round() as i32, (to_y - y).round() as i32);
    let horizontal = if across < 0 { "left" } else { "across" };
    let vertical = if down < 0 { "up" } else { "down" };
    format!("{} {horizontal}, {} {vertical}", across.unsigned_abs(), down.unsigned_abs())
}

/// The room between two numbers of a ruler, in pixels of the picture, and
/// between two of its marks.
fn steps(zoom: f32) -> [f32; 2] {
    let of = |least: f32| STEPS.into_iter().find(|s| s * zoom >= least).unwrap_or(STEPS[STEPS.len() - 1]);
    let named = of(APART);
    // The most marks between two numbers that have room and divide them.
    let mark = [10.0, 5.0, 2.0].into_iter().map(|n| named / n).find(|s| s * zoom >= 4.0 && s.fract() == 0.0);
    [named, mark.unwrap_or(named)]
}

pub(in crate::ui::kit) fn plate_width(ui: &Ui, words: &str) -> f32 {
    (ui.calc_text_size(words)[0] + 2.0 * PLATE_PAD).ceil()
}

/// The plate a distance's `words` stand on, `wide` across from `at`. Over a
/// flat picture and over a level it is the same.
pub(in crate::ui::kit) fn distance_plate(ui: &Ui, dl: &Paint, at: [f32; 2], wide: f32, words: &str) {
    fill(dl, at, [at[0] + wide, at[1] + PLATE], t::STAGE_GOLD);
    text(ui, dl, at[0] + PLATE_PAD, at[1], PLATE, wide, t::ON_LIGHT, words);
}

impl Flat<'_> {
    /// Name the held part and show the offset in picture pixels, even on a
    /// wide or zoomed view. Keep the labels beside the art.
    pub(super) fn paint_held(&self, ui: &Ui, dl: &Paint, place: &Place) {
        let (Some([from, to]), Some((_, part))) = (self.held, self.picked()) else { return };
        let (a, b) = place.rect(&part.at);
        let [right, bottom] = [0, 1].map(|i| place.corner[i] + place.room[i]);
        if a[0] > right || a[1] > bottom || b[0] < place.corner[0] || b[1] < place.corner[1] {
            return;
        }
        let offset = offset_words(from, to);
        let wide = plate_width(ui, part.name).max(plate_width(ui, &offset)).min(200.0);
        let x = if b[0] + space::ICON + wide <= right { b[0] + space::ICON } else { a[0] - space::ICON - wide };
        let x = x.max(place.corner[0]);
        let top = a[1].min(bottom - 2.0 * PLATE).max(place.corner[1]);
        let y = (place.to(from)[1] - PLATE * 0.5).max(top + PLATE).min(bottom - PLATE);
        for (words, at, ink) in [(part.name, top, t::MARK), (offset.as_str(), y, t::STAGE_GOLD)] {
            let w = plate_width(ui, words).min(wide);
            fill(dl, [x, at], [x + w, at + PLATE], t::MARK_EDGE);
            text(ui, dl, x + PLATE_PAD, at, PLATE, w - PLATE_PAD, ink, words);
        }
    }

    /// Where the plate of `wrong` is: over its top left corner, and inside
    /// where there is no room over it.
    fn plate(&self, ui: &Ui, place: &Place, wrong: &Wrong<'_>) -> [[f32; 2]; 2] {
        let (a, _) = place.rect(&wrong.at);
        let wide = plate_width(ui, wrong.words);
        let end = [0, 1].map(|i| place.corner[i] + place.room[i]);
        let x = a[0].min(end[0] - wide).max(place.corner[0]);
        let y = if a[1] - PLATE >= place.corner[1] { a[1] - PLATE } else { a[1] };
        let y = y.min(end[1] - PLATE).max(place.corner[1]);
        [[x, y], [x + wide, y + PLATE]]
    }

    /// The plates that take a press, one for each that is wrong. Of two in
    /// the same place the first has it.
    pub(super) fn touch_wrongs(&self, ui: &Ui, place: &Place) -> Vec<Touch> {
        aside(ui, || {
            let plates = self.wrongs.iter().map(|wrong| {
                let [a, b] = self.plate(ui, place, wrong);
                ui.set_cursor_screen_pos(a);
                touch(ui, &label(wrong.words, &format!("{}-wrong-{}", self.id, wrong.id)), [b[0] - a[0], b[1] - a[1]], &Tip::new(wrong.words, wrong.does))
            });
            plates.collect()
        })
    }

    pub(super) fn paint_wrongs(&self, ui: &Ui, dl: &Paint, place: &Place, plates: &[Touch]) {
        for wrong in self.wrongs {
            let (a, b) = place.rect(&wrong.at);
            let least = if wrong.hatch { 1.0 } else { 2.0 };
            let b = [b[0].max(a[0] + least), b[1].max(a[1] + least)];
            fill(dl, a, b, over(t::ERROR, WASH));
            if wrong.hatch {
                hatch(dl, place, a, b);
            }
            line(dl, a, b, t::ERROR);
        }
        for (wrong, on) in self.wrongs.iter().zip(plates) {
            fill(dl, on.min, on.max, on.ease(t::ERROR, t::TEXT, t::LABEL));
            text(ui, dl, on.min[0] + PLATE_PAD, on.min[1], PLATE, on.max[0] - on.min[0], if crate::theme::is_light() { t::MARK } else { t::ON_LIGHT }, wrong.words);
            on.ring(ui, dl, false);
        }
    }

    /// The lines of the design, under the parts.
    pub(super) fn paint_lines(&self, ui: &Ui, dl: &Paint, place: &Place, measure: &Measure<'_>) {
        let (a, b) = place.rect(&[0.0, 0.0, self.size[0], self.size[1]]);
        let ink = over(t::STAGE_LINK, 0.55);
        for l in measure.lines {
            let p = place.to([measure.from[0] + l.at, measure.from[1] + l.at]);
            if l.down {
                fill(dl, [p[0], a[1]], [p[0] + 1.0, b[1]], ink);
                let top = (a[1] + space::ICON).max(place.corner[1] + size::RULER);
                let x = p[0] + space::ICON;
                let w = plate_width(ui, l.name);
                fill(dl, [x, top], [x + w, top + PLATE], t::MARK_EDGE);
                text(ui, dl, x + PLATE_PAD, top, PLATE, w, t::STAGE_LINK, l.name);
            } else {
                fill(dl, [a[0], p[1]], [b[0], p[1] + 1.0], ink);
                let left = b[0] - APART * 2.0;
                let width = plate_width(ui, l.name).min(APART * 2.0);
                fill(dl, [left, p[1]], [left + width, p[1] + PLATE], t::MARK_EDGE);
                text(ui, dl, left + PLATE_PAD, p[1], PLATE, width - PLATE_PAD, t::STAGE_LINK, l.name);
            }
        }
    }

    /// The room of the part picked round what it draws, and how far it is
    /// from what is beside it.
    pub(super) fn paint_distances(&self, ui: &Ui, dl: &Paint, place: &Place, measure: &Measure<'_>) {
        if let (Some(ink), Some((_, part))) = (measure.ink, self.picked()) {
            let ((a, b), (p, q)) = (place.rect(&part.at), place.rect(&ink));
            let (p, q) = ([0, 1].map(|i| p[i].clamp(a[i], b[i])), [0, 1].map(|i| q[i].clamp(a[i], b[i])));
            let pad = over(t::OK, WASH);
            for (from, to) in [([a[0], a[1]], [b[0], p[1]]), ([a[0], q[1]], [b[0], b[1]]), ([a[0], p[1]], [p[0], q[1]]), ([q[0], p[1]], [b[0], q[1]])] {
                fill(dl, from, to, pad);
            }
            line(dl, p, q, t::OK);
        }
        for d in measure.distances {
            let (a, b) = (place.to(d.from), place.to(d.to));
            let across = (a[0] - b[0]).abs() >= (a[1] - b[1]).abs();
            let (low, high) = ([0, 1].map(|i| a[i].min(b[i])), [0, 1].map(|i| a[i].max(b[i])));
            let wide = plate_width(ui, d.words);
            if across {
                fill(dl, [low[0], a[1]], [high[0], a[1] + 1.0], t::STAGE_GOLD);
            } else {
                fill(dl, [a[0], low[1]], [a[0] + 1.0, high[1]], t::STAGE_GOLD);
            }
            for p in [a, b] {
                let to = if across { [[p[0], p[1] - END], [p[0] + 1.0, p[1] + END + 1.0]] } else { [[p[0] - END, p[1]], [p[0] + END + 1.0, p[1] + 1.0]] };
                fill(dl, to[0], to[1], t::STAGE_GOLD);
            }
            let mid = [0, 1].map(|i| (low[i] + high[i]) * 0.5);
            // One with no room for its plate has it beside it.
            let at = match across {
                true if high[0] - low[0] >= wide + 4.0 => [mid[0] - wide * 0.5, mid[1] - PLATE * 0.5],
                true => [mid[0] - wide * 0.5, mid[1] + END + 2.0],
                false if high[1] - low[1] >= PLATE + 4.0 => [mid[0] - wide * 0.5, mid[1] - PLATE * 0.5],
                false => [mid[0] + END + 2.0, mid[1] - PLATE * 0.5],
            };
            let at = at.map(f32::round);
            distance_plate(ui, dl, at, wide, d.words);
        }
    }

    /// The two rulers, along the room's top and left, with how far the part
    /// picked goes marked on them.
    pub(super) fn paint_rulers(&self, ui: &Ui, dl: &Paint, place: &Place, measure: &Measure<'_>) {
        let [named, mark] = steps(place.zoom);
        let picked = self.picked().map(|(_, part)| place.rect(&part.at));
        for i in 0..2 {
            let from = place.corner;
            let to = if i == 0 { [from[0] + place.room[0], from[1] + size::RULER] } else { [from[0] + size::RULER, from[1] + place.room[1]] };
            fill(dl, from, to, t::WINDOW);
            if let Some((a, b)) = picked {
                let (mut p, mut q) = (from, to);
                (p[i], q[i]) = (a[i].max(from[i]), b[i].min(to[i]));
                fill(dl, p, q, over(t::ACCENT, 0.5));
            }
            let edge = |v: f32| (measure.from[i] + v - place.at[i]).mul_add(place.zoom, from[i] + place.room[i] * 0.5).round();
            let first = ((from[i] + size::RULER - edge(0.0)) / (place.zoom * mark)).ceil() as i32;
            let last = ((to[i] - edge(0.0)) / (place.zoom * mark)).floor() as i32;
            for n in first..=last {
                let v = n as f32 * mark;
                let long = v % named == 0.0;
                let tall = if long { size::RULER } else { size::RULER * 0.3 };
                let at = edge(v);
                let (mut p, mut q) = (to, to);
                (p[i], q[i]) = (at, at + 1.0);
                p[1 - i] = to[1 - i] - tall;
                fill(dl, p, q, if long { t::DIM } else { t::DISABLED });
                if long {
                    let words = format!("{v:.0}");
                    let at = if i == 0 { [at + 3.0, from[1] - 2.0] } else { [from[0] + 1.0, at] };
                    text(ui, dl, at[0], at[1], PLATE, if i == 0 { APART } else { size::RULER }, t::DIM, &words);
                }
            }
            let (mut p, q) = (from, to);
            p[1 - i] = to[1 - i] - 1.0;
            fill(dl, p, q, t::LINE);
        }
        let from = place.corner;
        fill(dl, from, from.map(|v| v + size::RULER), t::WINDOW);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_distances_are_signed_from_the_anchor() {
        assert_eq!(offset_words([48.0, 440.0], [60.0, 422.0]), "12 across, 18 up");
        assert_eq!(offset_words([592.0, 40.0], [580.0, 58.0]), "12 left, 18 down");
    }

    #[test]
    fn a_ruler_has_room_between_its_numbers_at_any_zoom() {
        for zoom in super::super::ZOOMS {
            let [named, mark] = steps(zoom);
            assert!(named * zoom >= APART, "{zoom}");
            assert!(mark <= named && named % mark == 0.0 && mark.fract() == 0.0, "{zoom}: {named} by {mark}");
        }
        assert_eq!(steps(1.0), [50.0, 5.0]);
        assert_eq!(steps(8.0), [10.0, 1.0]);
    }
}
