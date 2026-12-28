//! Direct manipulation of a column of positive integer weights. All bars
//! share the same scale, including rows hidden by a search.

use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui};

use super::tips::{Bound, Tip};
use super::tokens::{self as t, size};
use super::touch::{self, fill, finish, line, tight};
use crate::theme;

#[derive(Default)]
pub(crate) struct Scale {
    end: u32,
    owner: Option<u64>,
    edge: f32,
}

fn headroom(largest: u32, limit: u32) -> u32 {
    largest.saturating_add(largest.div_ceil(4)).max(2).min(limit)
}

fn value_at(along: f32, end: u32) -> u32 {
    ((along * end as f32).round() as u32).clamp(1, end)
}

impl Scale {
    pub(crate) fn begin(&mut self, ui: &Ui, largest: u32, limit: u32) {
        if !ui.is_mouse_down(MouseButton::Left) {
            self.owner = None;
            self.edge = 0.0;
        }
        if self.owner.is_none() {
            self.end = headroom(largest, limit);
        }
    }

    /// Keep a fixed relationship between pointer and weight. At the end,
    /// holding the mouse down for another quarter second extends the scale.
    fn drag(&mut self, along: f32, elapsed: f32, limit: u32) -> u32 {
        if along >= 1.0 && self.end < limit {
            self.edge += elapsed;
            if self.edge >= 0.25 {
                self.end = headroom(self.end, limit);
                self.edge = 0.0;
            }
        } else {
            self.edge = 0.0;
        }
        value_at(along, self.end)
    }
}

pub(crate) struct Bar<'a> {
    pub id: &'a str,
    pub key: u64,
    pub width: f32,
    pub value: u32,
    pub limit: u32,
    pub selected: bool,
    pub off: Option<&'a str>,
}

impl Bar<'_> {
    pub(crate) fn show(&self, ui: &Ui, scale: &mut Scale) -> Option<u32> {
        let _off = touch::disabled::off(ui, self.off);
        let disabled = touch::disabled::off_now().is_some();
        let tip = Tip::new("Weight", "Drag to change the chance of this match. Hold at the right edge to extend the scale. Shift changes ten at a time with the arrows.")
            .key(Bound::Focused("Left / Right"));
        let w = self.width.max(4.0);
        let on = tight(ui, || touch::touch(ui, &format!("##{}", self.id), [w, size::row()], &tip));
        let [x, y] = on.min;
        let mut value = self.value.clamp(1, self.limit);
        let mut changed = false;
        if !disabled && touch::posed().is_none() {
            if on.hovered || on.held {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
            }
            if on.pressed || (on.held && scale.owner == Some(self.key)) {
                scale.owner = Some(self.key);
                changed = true;
                let along = (ui.io().mouse_pos()[0] - x) / w;
                value = scale.drag(along, ui.io().delta_time().clamp(0.0, 0.1), self.limit);
                if along >= 1.0 && scale.end < self.limit {
                    crate::perf::keep_drawing("extending the weight scale");
                }
            }
            let step = if ui.io().key_shift() { 10 } else { 1 };
            if on.key(ui, Key::LeftArrow) {
                changed = true;
                value = value.saturating_sub(step).max(1);
            }
            if on.key(ui, Key::RightArrow) {
                changed = true;
                value = value.saturating_add(step).min(self.limit);
            }
        }
        let dl = theme::paint();
        let (a, b) = ([x, y + 3.0], [x + w, on.max[1] - 3.0]);
        let track = if disabled { t::FIELD } else { on.ease(t::FIELD, t::FIELD_HOVER, t::BUTTON_PRESS) };
        let colour = if disabled { t::DISABLED } else { on.ease(if self.selected { t::ACCENT } else { t::SELECTED }, t::ACCENT_HOVER, t::ACCENT_PRESS) };
        fill(&dl, a, b, track);
        let end = (x + w * value as f32 / scale.end.max(1) as f32).round().clamp(x + 2.0, x + w - 1.0);
        fill(&dl, a, [end, b[1]], colour);
        line(&dl, a, b, t::FIELD_LINE);
        fill(&dl, [end - 2.0, a[1] + 1.0], [end, b[1] - 1.0], if disabled { t::DIM } else { t::ON_SELECTED });
        finish(ui, &dl, a, b, on.focused, false);
        (changed && value != self.value).then_some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_sustained_drag_at_the_right_edge_rescales_the_column() {
        let mut s = Scale { end: headroom(200, 1000), ..Default::default() };
        assert_eq!(s.drag(-0.2, 0.3, 1000), 1);
        assert_eq!(s.drag(0.8, 0.5, 1000), 200);
        assert_eq!(s.drag(1.0, 0.2, 1000), 250);
        assert_eq!(s.drag(1.0, 0.1, 1000), 313);
        for _ in 0..50 {
            s.drag(1.2, 0.1, 1000);
        }
        assert_eq!(s.end, 1000);
    }
}
