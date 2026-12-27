//! Colours from a height down to another, as a sky's are: an upright bar in
//! those colours, and beside it a mark for each with its name and its
//! height. A mark that moves is dragged up and down, and Delete takes it
//! out; a double click on the bar asks for one there. A press on a mark
//! picks its colour for the field the screen shows under it.

use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui};

use super::value::display;
use crate::theme;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::touch::{end_at, line, text, touch};

/// How wide the bar is, and how far off the marks' words are.
const BAR: f32 = 44.0;
const WORDS: f32 = 12.0;
/// A mark's row.
const MARK: f32 = 16.0;
/// A step of an arrow.
const STEP: f32 = 1.0;

/// A colour at a height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stop<'a> {
    pub name: &'a str,
    pub does: &'a str,
    /// Degrees up.
    pub up: f32,
    /// In linear light.
    pub colour: [f32; 3],
    /// It is dragged; the first and the last stay where they are.
    pub moves: bool,
    /// It has a key at this hour.
    pub keyed: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Upright<'a> {
    pub id: &'a str,
    /// From the top down.
    pub stops: &'a [Stop<'a>],
    /// The colours all the way down, as far from each other, for colours that
    /// do not go straight from a mark to the next. Empty: they do.
    pub colours: &'a [[f32; 3]],
    /// The height at the top of the bar and at its foot.
    pub ends: [f32; 2],
    pub high: f32,
    /// Whose colour is shown under it.
    pub picked: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct UprightHit {
    pub picked: Option<usize>,
    /// A mark, and the height it was brought to.
    pub moved: Option<(usize, f32)>,
    /// A mark is wanted at this height.
    pub added: Option<f32>,
    /// A mark that goes.
    pub taken: Option<usize>,
    /// One of the marks has the keyboard.
    pub focused: bool,
}

impl Upright<'_> {
    fn y(&self, up: f32) -> f32 {
        let [top, foot] = self.ends;
        ((top - up) / (top - foot)).clamp(0.0, 1.0) * self.high
    }

    fn up(&self, y: f32) -> f32 {
        let [top, foot] = self.ends;
        top + (foot - top) * (y / self.high).clamp(0.0, 1.0)
    }

    fn paint_bar(&self, [x, y]: [f32; 2]) {
        let dl = theme::paint();
        let end = [x + BAR, y + self.high];
        let ink = |c: [f32; 3]| [display(c[0]), display(c[1]), display(c[2]), 1.0];
        let each = self.high / (self.colours.len().max(2) - 1) as f32;
        let mut all: Vec<(f32, [f32; 4])> = self.colours.iter().enumerate().map(|(n, c)| (y + n as f32 * each, ink(*c))).collect();
        if all.is_empty() {
            all = self.stops.iter().map(|s| (y + self.y(s.up), ink(s.colour))).collect();
        }
        let mut last: Option<(f32, [f32; 4])> = None;
        for (at, now) in all {
            let (from, was) = last.unwrap_or((y, now));
            if at > from {
                dl.add_rect_down([x, from], [end[0], at], was, now);
            }
            last = Some((at.max(from), now));
        }
        if let Some((from, was)) = last {
            dl.add_rect_down([x, from], end, was, was);
        }
        line(&dl, [x, y], end, t::FIELD_LINE);
    }

    /// Draws it across `width`.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> UprightHit {
        let [x, y] = ui.cursor_screen_pos();
        self.paint_bar([x, y]);
        let mut hit = UprightHit::default();
        let tip = Tip::new("Its colours", "From overhead down to the horizon. Double click for another one there");
        let bar = touch(ui, &format!("##{}-bar", self.id), [BAR, self.high], &tip);
        if bar.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
            hit.added = Some(self.up(ui.io().mouse_pos()[1] - y));
        }
        let left = x + BAR + WORDS;
        let mut floor = f32::MIN;
        for (n, stop) in self.stops.iter().enumerate() {
            let level = y + self.y(stop.up);
            // Two that are near keep a row each.
            let top = (level - MARK * 0.5).max(floor);
            floor = top + MARK;
            ui.set_cursor_screen_pos([left, top]);
            let at = format!("{:.0}\u{b0}", stop.up);
            let on = touch(ui, &format!("##{}-{n}", self.id), [(x + width - left).max(1.0), MARK], &Tip::new(stop.name, stop.does).note(&at));
            let ink = if n == self.picked { t::LINK } else { on.ease(t::LABEL, t::TEXT, t::LINK) };
            let mid = top + MARK * 0.5;
            let dl = theme::paint();
            dl.add_line([x + BAR + 2.0, level], [left - 2.0, mid], theme::ink(ink)).build();
            if stop.keyed {
                let c = [left + 4.0, mid];
                dl.add_poly(&[[c[0], c[1] - 4.0], [c[0] + 4.0, c[1]], [c[0], c[1] + 4.0], [c[0] - 4.0, c[1]]], theme::ink(t::KEYFRAME));
            }
            let words = left + if stop.keyed { 12.0 } else { 0.0 };
            let at_w = ui.calc_text_size(&at)[0];
            text(ui, &dl, words, top, MARK, x + width - words - at_w - space::WORD, ink, stop.name);
            text(ui, &dl, x + width - at_w, top, MARK, at_w + 1.0, t::DIM, &at);
            on.ring(ui, &dl, false);
            hit.focused |= on.focused;
            if on.pressed || on.clicked {
                hit.picked = Some(n);
            }
            if !stop.moves {
                continue;
            }
            if on.hovered || on.held {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeNS));
            }
            if on.held && ui.is_mouse_dragging(MouseButton::Left) && ui.io().mouse_delta()[1] != 0.0 {
                hit.moved = Some((n, self.up(ui.io().mouse_pos()[1] - y)));
            }
            for (key, by) in [(Key::UpArrow, STEP), (Key::DownArrow, -STEP)] {
                if on.key(ui, key) {
                    hit.moved = Some((n, stop.up + by));
                }
            }
            if on.key(ui, Key::Delete) || on.key(ui, Key::Backspace) {
                hit.taken = Some(n);
            }
        }
        end_at(ui, [x, y + self.high]);
        hit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_height_and_its_place_on_the_bar_are_the_same_either_way() {
        let bar = Upright { id: "u", stops: &[], colours: &[], ends: [90.0, 0.0], high: 172.0, picked: 0 };
        assert_eq!((bar.y(90.0), bar.y(0.0)), (0.0, 172.0));
        for up in [0.0, 12.5, 45.0, 90.0] {
            assert!((bar.up(bar.y(up)) - up).abs() < 1e-3);
        }
        assert_eq!(bar.up(500.0), 0.0, "no further than its foot");
    }
}
