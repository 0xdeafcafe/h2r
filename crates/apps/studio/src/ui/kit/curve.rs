//! A value that changes, in a pane's row: its line small, and its number at
//! the right. A press on the line opens it, a drag on the number asks for
//! all of it to be scaled. The screen keeps the curve and does both.

use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui};

use super::field::Change;
use super::plot::{Canvas, Stroke};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, space};
use super::touch::{fill, finish, label, line, text, tight, touch};
use crate::theme;

/// How tall the field is, and how wide its line where there is room.
pub(crate) const CURVE: f32 = 28.0;
const LINE_W: f32 = 108.0;
/// The number's part, at least.
const NUMBER_W: f32 = 56.0;
/// How far a press goes before it is a drag, and how far doubles it.
const SLOP: f32 = 3.0;
const DOUBLE: f32 = 120.0;
/// What a press of Up scales by.
const STEP: f32 = 1.05;

#[derive(Clone, Copy, Debug)]
pub(crate) struct CurveField<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    /// Its line as times and heights, both 0 to 1. With two, the space
    /// between them is filled.
    pub lines: &'a [Vec<[f32; 2]>],
    /// The colours along it, for a curve of colours.
    pub strip: &'a [[f32; 3]],
    pub shown: &'a str,
    pub width: f32,
    /// It is the one that is open.
    pub open: bool,
    /// Its number can be scaled.
    pub scales: bool,
    pub change: Change,
    /// Why it cannot be changed. It still opens.
    pub off: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CurveHit {
    pub opened: bool,
    /// This many times what it was when the drag began.
    pub scaled: Option<f32>,
    /// The drag is over.
    pub done: bool,
    /// Its menu is asked for.
    pub menu: Option<crate::ui::kit::popup_anchor::Rect>,
}

impl CurveField<'_> {
    pub(crate) fn show(&self, ui: &Ui) -> CurveHit {
        let [x, y] = ui.cursor_screen_pos();
        let end = [x + self.width, y + CURVE];
        let line_w = LINE_W.min(self.width - NUMBER_W).max(1.0);
        let mut hit = CurveHit::default();
        tight(ui, || {
            let on = touch(ui, &label(self.tip.name, self.id), [line_w, CURVE], &self.tip);
            hit.opened = on.clicked;
            let menu = on.asks_menu(ui);
            ui.set_cursor_screen_pos([x + line_w, y]);
            let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
            let tip = Tip::new("All of it", "Drag to scale the whole curve. Shift is finer").key(Bound::Focused("Up, Down"));
            let number = touch(ui, &format!("##{}-all", self.id), [(self.width - line_w).max(1.0), CURVE], &tip);
            if menu || number.asks_menu(ui) {
                hit.menu = Some(crate::ui::kit::popup_anchor::Rect { min: [x, y], max: end });
            }
            if self.scales && self.off.is_none() && crate::ui::kit::touch::posed().is_none() {
                if number.hovered || number.held {
                    ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
                }
                let over = ui.is_item_deactivated();
                let by = ui.mouse_drag_delta_with_threshold(MouseButton::Left, SLOP)[0];
                if (number.held || over) && by != 0.0 {
                    let fine = if ui.io().key_shift() { 0.1 } else { 1.0 };
                    hit.scaled = Some((by * fine / DOUBLE).exp2());
                    hit.done = over;
                }
                for (key, by) in [(Key::UpArrow, STEP), (Key::DownArrow, STEP.recip())] {
                    if number.key(ui, key) {
                        (hit.scaled, hit.done) = (Some(by), true);
                    }
                }
            }
            self.paint(ui, [x, y], [x + line_w, end[1]], end, on.hovered || number.hovered);
            let dl = theme::paint();
            finish(ui, &dl, [x, y], end, on.focused || number.focused, false);
        });
        hit
    }

    fn paint(&self, ui: &Ui, a: [f32; 2], line_end: [f32; 2], end: [f32; 2], lit: bool) {
        let dl = theme::paint();
        fill(&dl, a, end, if lit { t::FIELD_HOVER } else { t::FIELD });
        let (left, wide) = (a[0] + 2.0, line_end[0] - a[0] - 4.0);
        let (top, high) = (a[1] + 3.0, line_end[1] - a[1] - 6.0);
        let canvas = Canvas { origin: [left, top], size: [wide, high] };
        let place = |p: &[f32; 2]| canvas.point(p.map(|v| v.clamp(0.0, 1.0)));
        for (n, pair) in self.strip.windows(2).enumerate() {
            let part = wide / (self.strip.len() - 1) as f32;
            let from = left + n as f32 * part;
            let [p, q] = [pair[0], pair[1]].map(|[r, g, b]| [r, g, b, 1.0]);
            dl.add_rect_across([from, top], [from + part, top + high], theme::ink(p), theme::ink(q));
        }
        let foot = |p: &[f32; 2]| [p[0], 0.0];
        if let Some(l) = self.lines.first() {
            let under = self.lines.get(1);
            for (n, pair) in l.windows(2).enumerate() {
                let other = under.and_then(|u| Some([*u.get(n)?, *u.get(n + 1)?])).unwrap_or([foot(&pair[0]), foot(&pair[1])]);
                dl.add_poly(&[place(&pair[0]), place(&pair[1]), place(&other[1]), place(&other[0])], theme::ink(theme::faded(t::LINK, 0.2)));
            }
        }
        for l in self.lines {
            let points: Vec<_> = l.iter().map(place).collect();
            Stroke::Joined.draw(&dl, &points, theme::ink(t::LINK), 1.5);
        }
        let room = end[0] - line_end[0] - space::FIELD;
        let words = crate::ui::kit::words::fit(ui, self.shown, room);
        let w = ui.calc_text_size(&words)[0].ceil();
        let ink = if self.off.is_some() { t::DISABLED } else { t::TEXT };
        text(ui, &dl, end[0] - space::FIELD - w, a[1], CURVE, w + 1.0, ink, &words);
        line(&dl, a, end, if self.open { t::LINK } else { self.change.edge() });
    }
}
