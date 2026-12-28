//! Draw and change a short view of individual signed samples.

use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui};

use super::super::layout::Area;
use super::super::tips::{Bound, Tip};
use super::super::tokens::{self as t, space};
use super::super::touch::{fill, line, text, touch};
use crate::theme::{self, Paint};

pub(crate) use super::super::timeline::audio::{COMPACT as TRACK, DETAIL as HEIGHT, RAIL};
pub(crate) const RULER: f32 = 24.0;

#[derive(Clone, Copy)]
pub(crate) enum Hit {
    /// The sample index and new value, while the pencil is down.
    Draw(usize, f32),
    Step(i64),
    Level(f32),
    Pick(usize),
    Cancel,
}

pub(crate) struct Samples<'a> {
    pub id: &'a str,
    pub before: &'a [[f32; 2]],
    pub samples: &'a [[f32; 2]],
    /// Which samples the current pencil stroke coloured in.
    pub drawn: &'a [bool],
    pub selected: usize,
    /// Playhead within the visible samples.
    pub head: Option<usize>,
    /// Text of the current stroke readout.
    pub note: &'a str,
}

fn sample_x(area: Area, n: usize, count: usize) -> f32 {
    area.corners().0[0] + (n as f32 + 0.5) * area.width() / count.max(1) as f32
}

fn sample_at(area: Area, x: f32, count: usize) -> usize {
    let fraction = (x - area.corners().0[0]) / area.width().max(1.0);
    (fraction * count as f32).floor().clamp(0.0, count.saturating_sub(1) as f32) as usize
}

fn dot(area: Area, n: usize, count: usize, v: f32) -> [f32; 2] {
    let y = area.corners().0[1] + area.height() * 0.5;
    [sample_x(area, n, count), y - v.clamp(-1.0, 1.0) * (area.height() * 0.5 - 8.0).max(0.0)]
}

/// An integral sample ruler. `start` is the project frame of the first dot.
pub(crate) fn ruler(ui: &Ui, area: Area, start: u64, count: usize, rate: u32, head: Option<usize>) -> Option<Hit> {
    area.draw(ui, |area| {
        let tip = Tip::new("Sample ruler", "Go to a sample. Left and Right move by one").key(Bound::Focused("Left, Right"));
        let on = touch(ui, "##sound-sample-ruler", area.size(), &tip);
        let dl = theme::paint();
        let _clip = dl.clip(on.min, on.max);
        fill(&dl, on.min, on.max, t::WINDOW);
        let gap = [1, 2, 4, 8, 16, 32, 64].into_iter()
            .find(|by| area.width() * *by as f32 / count.max(1) as f32 >= 81.0).unwrap_or(64);
        for n in 0..count {
            let frame = start + n as u64;
            let x = sample_x(area, n, count).round();
            if frame.is_multiple_of(gap) {
                let seconds = frame as f64 / f64::from(rate);
                text(ui, &dl, x + 3.0, on.min[1], area.height() - 3.0, 76.0, t::DIM, &format!("{seconds:.5} s"));
                fill(&dl, [x, on.max[1] - 8.0], [x + 1.0, on.max[1]], t::RULER_TICK);
            } else {
                fill(&dl, [x, on.max[1] - 4.0], [x + 1.0, on.max[1]], t::RULER_TICK);
            }
        }
        if let Some(head) = head {
            let x = sample_x(area, head, count).round();
            dl.add_poly(&[[x - 5.0, on.min[1] + 8.0], [x + 5.0, on.min[1] + 8.0], [x + 5.0, on.min[1] + 13.0], [x, on.min[1] + 18.0], [x - 5.0, on.min[1] + 13.0]], theme::ink(t::TEXT));
        }
        fill(&dl, [on.min[0], on.max[1] - 1.0], on.max, t::LINE);
        on.ring(ui, &dl, false);
        if on.pressed {
            Some(Hit::Pick(sample_at(area, ui.io().mouse_pos()[0], count)))
        } else {
            [(Key::LeftArrow, -1), (Key::RightArrow, 1)].into_iter().find(|&(key, _)| on.key(ui, key)).map(|(_, by)| Hit::Step(by))
        }
    }).flatten()
}

impl Samples<'_> {
    pub(crate) fn show(&self, ui: &Ui, area: Area) -> Option<Hit> {
        area.draw(ui, |area| {
            let tip = Tip::new("Draw samples", "Drag over the dots to draw the sound. Up and Down change a sample, Left and Right choose one. Page Up and Page Down go to adjacent samples.")
                .key(Bound::Focused("Arrows, Page Up, Page Down"));
            let on = touch(ui, self.id, area.size(), &tip);
            let released = ui.is_item_deactivated() && ui.is_mouse_released(MouseButton::Left);
            let dl = theme::paint();
            self.paint(ui, &dl, area);
            on.ring(ui, &dl, false);
            if on.hovered || on.held {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeNS));
            }
            if (on.held || on.pressed) && ui.is_key_pressed_with_repeat(Key::Escape, false) {
                return Some(Hit::Cancel);
            }
            if (on.pressed || released || on.held && ui.is_mouse_down(MouseButton::Left)) && ui.is_mouse_pos_valid() && !self.samples.is_empty() {
                let [x, y] = ui.io().mouse_pos();
                let top = on.min[1] + 8.0;
                let travel = (area.height() - 16.0).max(1.0);
                return Some(Hit::Draw(sample_at(area, x, self.samples.len()), (1.0 - 2.0 * (y - top) / travel).clamp(-1.0, 1.0)));
            }
            if ui.io().key_ctrl() || ui.io().key_super() || ui.io().key_alt() {
                return None;
            }
            let count = self.samples.len() as i64;
            for (key, step) in [(Key::LeftArrow, -1), (Key::RightArrow, 1), (Key::PageUp, -count), (Key::PageDown, count)] {
                if on.key(ui, key) {
                    return Some(Hit::Step(step));
                }
            }
            let increment = if ui.io().key_shift() { 0.1 } else { 0.02 };
            for (key, step) in [(Key::UpArrow, increment), (Key::DownArrow, -increment)] {
                if on.key(ui, key) {
                    return Some(Hit::Level(step));
                }
            }
            None
        }).flatten()
    }

    fn paint(&self, ui: &Ui, dl: &Paint, area: Area) {
        let (a, b) = area.corners();
        let _clip = dl.clip(a, b);
        fill(dl, a, b, theme::motion::blend(t::DOCUMENT, t::ACCENT, 0.10));
        let mid = (a[1] + b[1]) * 0.5;
        fill(dl, [a[0], mid], [b[0], mid + 1.0], t::BUTTON_LINE);
        let count = self.samples.len();
        let trace = |samples: &[[f32; 2]], side: usize, n: usize| dot(area, n, count, samples[n][side]);
        let wave_ink = theme::motion::blend(t::ink::SOUND, t::TEXT, 0.35);
        for n in 1..count {
            let [from, to] = [n - 1, n];
            if self.drawn.get(from).copied().unwrap_or_default() || self.drawn.get(to).copied().unwrap_or_default() {
                if self.before.len() == count {
                    let [p, q] = [trace(self.before, 0, from), trace(self.before, 0, to)];
                    dashed(dl, p, q);
                }
            }
            if [from, to].iter().any(|&i| self.samples[i][0] != self.samples[i][1]) {
                dl.add_line(trace(self.samples, 1, from), trace(self.samples, 1, to), theme::ink(theme::faded(wave_ink, 0.5))).build();
            }
            dl.add_line(trace(self.samples, 0, from), trace(self.samples, 0, to), theme::ink(wave_ink)).thickness(1.5).build();
        }
        for n in 0..count {
            let p = trace(self.samples, 0, n);
            let drawn = self.drawn.get(n).copied().unwrap_or_default();
            let colour = if drawn { t::GOLD } else { wave_ink };
            fill(dl, [p[0], p[1].min(mid)], [p[0] + 1.0, p[1].max(mid)], theme::faded(colour, 0.45));
            dl.add_circle(p, if drawn { 4.4 } else { 3.4 }, theme::ink(t::WELL)).filled(true).build();
            dl.add_circle(p, if drawn { 3.8 } else { 2.8 }, theme::ink(colour)).filled(true).build();
        }
        if self.selected < count && self.head != Some(self.selected) {
            dl.add_circle(trace(self.samples, 0, self.selected), 5.0, theme::ink(t::TEXT)).build();
        }
        if let Some(n) = self.head {
            let x = sample_x(area, n, count).round();
            fill(dl, [x, a[1]], [x + 1.0, b[1]], t::TEXT);
        }
        if self.before.len() == count && self.drawn.iter().any(|&drawn| drawn) {
            let size = ui.calc_text_size("As it was")[0] + 16.0;
            let p = [a[0] + space::EDGE, a[1] + space::EDGE];
            fill(dl, p, [p[0] + size, p[1] + 22.0], t::FIELD);
            line(dl, p, [p[0] + size, p[1] + 22.0], t::LINE);
            text(ui, dl, p[0] + 8.0, p[1], 22.0, size - 12.0, t::ERROR, "As it was");
        }
        if !self.note.is_empty() {
            let size = ui.calc_text_size(self.note)[0] + 16.0;
            let p = [(b[0] - space::EDGE - size).max(a[0]), b[1] - 22.0 - space::EDGE];
            let end = [p[0] + size, p[1] + 22.0];
            fill(dl, p, end, t::FIELD);
            line(dl, p, end, t::LINE);
            text(ui, dl, p[0] + 8.0, p[1], 22.0, size - 12.0, t::TEXT, self.note);
        }
    }
}

fn dashed(dl: &Paint, a: [f32; 2], b: [f32; 2]) {
    let len = (b[0] - a[0]).hypot(b[1] - a[1]);
    let steps = (len / 4.0).ceil().max(1.0) as usize;
    let at = |i| {
        let t = i as f32 / steps as f32;
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    };
    for n in (0..steps).step_by(2) {
        dl.add_line(at(n), at(n + 1), theme::ink(t::ERROR)).thickness(1.4).build();
    }
}

/// A quieter, passive row on the same integral sample scale.
pub(crate) fn lane(area: Area, samples: &[Option<f32>], head: Option<usize>) {
    area.paint(t::DOCUMENT);
    let dl = theme::paint();
    let (a, b) = area.corners();
    let _clip = dl.clip(a, b);
    let mid = (a[1] + b[1]) * 0.5;
    fill(&dl, [a[0], mid], [b[0], mid + 1.0], t::LINE);
    for (n, pair) in samples.windows(2).enumerate() {
        let [Some(from), Some(to)] = pair else { continue };
        let [p, q] = [dot(area, n, samples.len(), *from), dot(area, n + 1, samples.len(), *to)];
        dl.add_line(p, q, theme::ink(t::ink::SOUND)).build();
    }
    if let Some(head) = head {
        let x = sample_x(area, head, samples.len()).round();
        fill(&dl, [x, a[1]], [x + 1.0, b[1]], t::TEXT);
    }
    fill(&dl, [a[0], b[1] - 1.0], b, t::LINE);
}
