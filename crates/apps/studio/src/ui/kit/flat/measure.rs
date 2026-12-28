//! What is drawn over a flat picture to measure it by: rulers along its top
//! and left, named lines, what the part picked really draws within its box,
//! and how far it is from what is beside it. And what is wrong on it, in
//! red, with by how much. The screen says where each is, the picture draws
//! it.

use dear_imgui_rs::Ui;

use super::{Flat, Place};
use crate::theme::{self, Paint, motion::blend};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, aside, fill, label, line, text, touch};
use crate::ui::kit::words::push_caption;

/// The room between two numbers of a ruler, at least.
const APART: f32 = 48.0;
const STEPS: [f32; 7] = [8.0, 16.0, 32.0, 64.0, 128.0, 256.0, 512.0];
/// How tall a distance's plate is, and the room at its sides.
pub(in crate::ui::kit) const PLATE: f32 = 16.0;
const PLATE_PAD: f32 = 4.0;
/// The bar across each end of a distance, to each side.
const END: f32 = 4.0;
const TICKS: [f32; 2] = [28.0, 19.0];
const FAULT: f32 = size::CAPTION_LINE + 4.0;
const FAULT_PAD: f32 = 6.0;
pub(super) const BACK: [f32; 4] = [t::THUMB[0], t::THUMB[1], t::THUMB[2], 0.91];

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

/// Keep the stroke spacing constant as the picture zooms. A clipped
/// sentence can run a long way beyond the visible part of the picture.
fn hatch(dl: &Paint, place: &Place, a: [f32; 2], b: [f32; 2]) {
    let [x, y] = [0, 1].map(|i| a[i].max(place.corner[i]));
    let [right, bottom] = [0, 1].map(|i| b[i].min(place.corner[i] + place.room[i]));
    if right <= x || bottom <= y {
        return;
    }
    let _strip = dl.clip([x, y], [right, bottom]);
    let colour = theme::ink(theme::faded(t::ERROR, 0.38));
    let mut along = 6.0;
    while along < right - x + bottom - y {
        let low = (along - (bottom - y)).max(0.0);
        let high = along.min(right - x);
        dl.add_line([x + low, y + along - low], [x + high, y + along - high], colour).thickness(3.0).build();
        along += 6.0 * std::f32::consts::SQRT_2;
    }
}

fn offset_words([x, y]: [f32; 2], [to_x, to_y]: [f32; 2]) -> String {
    let (across, down) = ((to_x - x).round() as i32, (to_y - y).round() as i32);
    let horizontal = if across < 0 { "left" } else { "across" };
    let vertical = if down < 0 { "up" } else { "down" };
    format!("{} {horizontal}, {} {vertical}", across.unsigned_abs(), down.unsigned_abs())
}

/// The room between ruler ticks in picture pixels.
fn step(zoom: f32) -> f32 {
    STEPS.into_iter().find(|s| s * zoom >= APART).unwrap_or(STEPS[STEPS.len() - 1])
}

pub(in crate::ui::kit) fn plate_width(ui: &Ui, words: &str) -> f32 {
    (ui.calc_text_size(words)[0] + 2.0 * PLATE_PAD).ceil()
}

/// A level measurement uses the full-size gold plate.
pub(in crate::ui::kit) fn distance_plate(ui: &Ui, dl: &Paint, at: [f32; 2], wide: f32, words: &str) {
    fill(dl, at, [at[0] + wide, at[1] + PLATE], t::STAGE_GOLD);
    text(ui, dl, at[0] + PLATE_PAD, at[1], PLATE, wide, t::ON_LIGHT, words);
}

/// Flat pictures keep the caption font at every zoom.
fn caption(ui: &Ui, dl: &Paint, [x, y]: [f32; 2], wide: f32, ink: [f32; 4], words: &str) {
    fill(dl, [x, y], [x + wide, y + size::CAPTION_LINE], BACK);
    text(ui, dl, x + PLATE_PAD, y, size::CAPTION_LINE, wide - 2.0 * PLATE_PAD, ink, words);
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
        let _small = push_caption(ui);
        let offset = offset_words(from, to);
        let wide = plate_width(ui, part.name).min(200.0);
        let side = |w: f32| if b[0] + space::EDGE + w <= right { b[0] + space::EDGE } else { (a[0] - space::EDGE - w).max(place.corner[0]) };
        let foot = bottom - size::CAPTION_LINE;
        let top = (a[1] + 2.0).min(foot - size::CAPTION_LINE).max(place.corner[1]);
        caption(ui, dl, [side(wide), top], wide, t::MARK, part.name);
        let wide = plate_width(ui, &offset);
        let y = b[1] + 6.0;
        let at = if y <= foot {
            [(a[0] + size::CAPTION_LINE).min(right - wide).max(place.corner[0]), y]
        } else {
            [side(wide), (place.to(from)[1] - size::CAPTION_LINE * 0.5).max(top + size::CAPTION_LINE).min(foot)]
        };
        caption(ui, dl, at, wide, blend(t::STAGE_GOLD, t::MARK, 0.28), &offset);
    }

    /// Keep a stack of related checks clear of the selected words and grips.
    fn plate(&self, place: &Place, wrong: &Wrong<'_>, wide: f32, laid: &[Touch]) -> [f32; 2] {
        let (a, b) = place.rect(&wrong.at);
        let (mut lo, mut hi) = (a, b);
        if let Some((_, part)) = self.picked() {
            let (p, q) = place.rect(&part.at);
            if (0..2).all(|i| p[i] <= b[i] && a[i] <= q[i]) {
                lo = [0, 1].map(|i| a[i].min(p[i]));
                hi = [0, 1].map(|i| b[i].max(q[i]));
            }
        }
        let end = [0, 1].map(|i| place.corner[i] + place.room[i]);
        let x = (a[0] + 2.0).min(end[0] - wide).max(place.corner[0]);
        let above = lo[1] - space::EDGE - FAULT;
        let below = hi[1] + space::EDGE;
        let right = hi[0] + space::EDGE;
        let left = lo[0] - space::EDGE - wide;
        let middle = ((lo[1] + hi[1] - FAULT) * 0.5).round();
        let candidates = [
            [x, above], [right, above], [left, above], [right, middle], [left, middle],
            [x, below], [right, below], [left, below],
        ];
        candidates.into_iter().find(|&[x, y]| {
            x >= place.corner[0] && y >= place.corner[1] && x + wide <= end[0] && y + FAULT <= end[1]
                && laid.iter().all(|on| x >= on.max[0] || x + wide <= on.min[0] || y >= on.max[1] || y + FAULT <= on.min[1])
        }).unwrap_or([x, above.min(end[1] - FAULT).max(place.corner[1])])
    }

    /// One target per check, in check order even when their labels move.
    pub(super) fn touch_wrongs(&self, ui: &Ui, place: &Place) -> Vec<Touch> {
        aside(ui, || {
            let mut plates = Vec::with_capacity(self.wrongs.len());
            for wrong in self.wrongs {
                let wide = crate::ui::kit::words::caption_width(ui, wrong.words).ceil() + 2.0 * FAULT_PAD;
                ui.set_cursor_screen_pos(self.plate(place, wrong, wide, &plates));
                let id = label(wrong.words, &format!("{}-wrong-{}", self.id, wrong.id));
                plates.push(touch(ui, &id, [wide, FAULT], &Tip::new(wrong.words, wrong.does)));
            }
            plates
        })
    }

    pub(super) fn paint_wrongs(&self, ui: &Ui, dl: &Paint, place: &Place, plates: &[Touch]) {
        for wrong in self.wrongs {
            let (a, b) = place.rect(&wrong.at);
            let b = [b[0].max(a[0] + 1.0), b[1].max(a[1] + 1.0)];
            if wrong.hatch {
                fill(dl, a, b, theme::faded(t::ERROR, 0.08));
                hatch(dl, place, a, b);
            }
            line(dl, a, b, t::ERROR);
        }
        let _small = push_caption(ui);
        let red = blend(t::DIALOG_DANGER, t::THUMB, 0.25);
        for (wrong, on) in self.wrongs.iter().zip(plates) {
            fill(dl, on.min, on.max, on.ease(if wrong.hatch { red } else { BACK }, t::DIALOG_DANGER, t::THUMB));
            text(ui, dl, on.min[0] + FAULT_PAD, on.min[1], FAULT, on.max[0] - on.min[0] - 2.0 * FAULT_PAD, t::MARK, wrong.words);
            on.ring(ui, dl, false);
        }
    }

    /// The lines of the design, under the parts.
    pub(super) fn paint_lines(&self, ui: &Ui, dl: &Paint, place: &Place, measure: &Measure<'_>) {
        let _small = push_caption(ui);
        let (a, b) = place.rect(&[0.0, 0.0, self.size[0], self.size[1]]);
        let ink = blend(t::STAGE_LINK, t::MARK, 0.28);
        for l in measure.lines {
            let p = place.to([measure.from[0] + l.at, measure.from[1] + l.at]);
            let width = plate_width(ui, l.name);
            let at = if l.down {
                fill(dl, [p[0], a[1]], [p[0] + 1.0, b[1]], t::STAGE_LINK);
                [p[0] + space::ICON, (a[1] + space::ICON).max(place.corner[1] + size::RULER)]
            } else {
                fill(dl, [a[0], p[1]], [b[0], p[1] + 1.0], t::STAGE_LINK);
                [b[0] - width - space::ICON, p[1] + space::ICON]
            };
            if !l.name.is_empty() {
                caption(ui, dl, at, width, ink, l.name);
            }
        }
    }

    /// The room of the part picked round what it draws, and how far it is
    /// from what is beside it.
    pub(super) fn paint_distances(&self, ui: &Ui, dl: &Paint, place: &Place, measure: &Measure<'_>) {
        let _small = push_caption(ui);
        if let (Some(ink), Some((_, part))) = (measure.ink, self.picked()) {
            let ((a, b), (p, q)) = (place.rect(&part.at), place.rect(&ink));
            let (p, q) = ([0, 1].map(|i| p[i].clamp(a[i], b[i])), [0, 1].map(|i| q[i].clamp(a[i], b[i])));
            if p[0] < q[0] && p[1] < q[1] {
                super::dashed(dl, p, q, theme::faded(blend(t::STAGE_LINK, t::MARK, 0.4), 0.4));
            }
        }
        let ink = blend(t::STAGE_LINK, t::MARK, 0.6);
        for d in measure.distances {
            let (a, b) = (place.to(d.from), place.to(d.to));
            let across = (a[0] - b[0]).abs() >= (a[1] - b[1]).abs();
            let (low, high) = ([0, 1].map(|i| a[i].min(b[i])), [0, 1].map(|i| a[i].max(b[i])));
            let wide = plate_width(ui, d.words);
            if across {
                fill(dl, [low[0], a[1]], [high[0], a[1] + 1.0], ink);
            } else {
                fill(dl, [a[0], low[1]], [a[0] + 1.0, high[1]], ink);
            }
            for p in [a, b] {
                let to = if across { [[p[0], p[1] - END], [p[0] + 1.0, p[1] + END]] } else { [[p[0] - END, p[1]], [p[0] + END, p[1] + 1.0]] };
                fill(dl, to[0], to[1], ink);
            }
            let mid = [0, 1].map(|i| (low[i] + high[i]) * 0.5);
            let mut at = [mid[0] - wide * 0.5, mid[1] - size::CAPTION_LINE * 0.5];
            // A narrow gap will not hold the digits. Keep them clear of the
            // selected words even when two rows are only a pixel apart.
            if across && high[0] - low[0] < wide + 2.0 * END {
                at[1] = mid[1] + END + 6.0;
            } else if !across && high[1] - low[1] < size::CAPTION_LINE + 2.0 * END {
                at[0] = mid[0] + END + space::ICON;
                if let Some((_, part)) = self.picked() {
                    let (p, q) = place.rect(&part.at);
                    if at[1] < q[1] && at[1] + size::CAPTION_LINE > p[1] {
                        at[0] = if q[0] + space::EDGE + wide <= place.corner[0] + place.room[0] { q[0] + space::EDGE } else { p[0] - wide - space::EDGE };
                    }
                }
            }
            caption(ui, dl, at.map(f32::round), wide, t::MARK, d.words);
        }
    }

    /// Ticks stand in the margins of the picture. Keep the rulers pinned
    /// to the viewport while zoomed or panned across an edge.
    pub(super) fn paint_rulers(&self, ui: &Ui, dl: &Paint, place: &Place, measure: &Measure<'_>) {
        let _small = push_caption(ui);
        let step = step(place.zoom);
        let (a, b) = place.rect(&[0.0, 0.0, self.size[0], self.size[1]]);
        let origin = place.to(measure.from);
        let [left, top] = [0, 1].map(|i| (a[i] - space::ICON).max(place.corner[i] + TICKS[i]));
        if let Some((_, part)) = self.picked() {
            let (p, q) = place.rect(&part.at);
            fill(dl, [p[0], top - 1.0], [q[0], top], t::STAGE_LINK);
            fill(dl, [left - 1.0, p[1]], [left, q[1]], t::STAGE_LINK);
        }
        for i in 0..2 {
            let from = a[i].max(place.corner[i]);
            let to = b[i].min(place.corner[i] + place.room[i]);
            let first = ((from - origin[i]) / (place.zoom * step)).ceil() as i32;
            let last = ((to - origin[i]) / (place.zoom * step)).floor() as i32;
            for n in first..=last {
                let v = n as f32 * step;
                let at = origin[i] + (v * place.zoom).round();
                let words = format!("{v:.0}");
                let w = ui.calc_text_size(&words)[0].ceil();
                let pos = if i == 0 {
                    fill(dl, [at, top - TICKS[1]], [at + 1.0, top], t::DISABLED);
                    [at + space::ICON, top - TICKS[1]]
                } else {
                    fill(dl, [left - TICKS[0], at], [left, at + 1.0], t::DISABLED);
                    [left - space::ICON - w, at + 1.0]
                };
                if pos[0] < b[0] && pos[0] + w > a[0] && pos[1] < b[1] && pos[1] + size::CAPTION_LINE > a[1] {
                    caption(ui, dl, [pos[0] - PLATE_PAD, pos[1]], w + 2.0 * PLATE_PAD, t::MARK, &words);
                } else {
                    text(ui, dl, pos[0], pos[1], size::CAPTION_LINE, w, t::DIM, &words);
                }
            }
        }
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
    fn adjacent_fault_labels_clear_the_selection_and_each_other() {
        let part = super::super::Part { at: [76.0, 320.0, 324.0, 344.0], ..Default::default() };
        let flat = Flat { parts: &[part], picked: Some(0), ..Default::default() };
        let place = Place { corner: [0.0; 2], room: [640.0, 480.0], at: [320.0, 240.0], zoom: 1.0 };
        let cut = Wrong { id: "1", at: [324.0, 320.0, 356.0, 344.0], hatch: true, words: "32 px", does: "" };
        let min = flat.plate(&place, &cut, 38.0, &[]);
        assert_eq!(min, [326.0, 294.0]);
        let fault = Touch { min, max: [min[0] + 38.0, min[1] + FAULT], ..Default::default() };
        let [x, y] = flat.plate(&place, &cut, 38.0, &[fault]);
        assert!(x >= fault.max[0] || x + 38.0 <= fault.min[0] || y >= fault.max[1] || y + FAULT <= fault.min[1]);
        assert!(x >= part.at[2] || x + 38.0 <= part.at[0] || y >= part.at[3] || y + FAULT <= part.at[1]);
    }

    #[test]
    fn a_ruler_has_room_between_its_numbers_at_any_zoom() {
        for zoom in super::super::ZOOMS {
            assert!(step(zoom) * zoom >= APART, "{zoom}");
        }
        assert_eq!(step(1.0), 64.0);
        assert_eq!(step(8.0), 8.0);
    }
}
