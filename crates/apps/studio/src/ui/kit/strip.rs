//! A horizontal shelf with uniform cards. It keeps the wheel and the
//! reveal-on-selection behaviour in one place and only asks for the visible
//! cards, so a long shelf need not render or load every thumbnail.

use std::ops::Range;

use dear_imgui_rs::Ui;

use super::layout::{Area, Pad};
use super::touch::still;

pub(crate) struct Strip {
    pub count: usize,
    pub card: f32,
    pub gap: f32,
    pub pad: Pad,
}

pub(crate) struct Visible {
    content: Area,
    card: f32,
    step: f32,
    from: f32,
    range: Range<usize>,
}

impl Strip {
    pub(crate) fn show(
        &self,
        ui: &Ui,
        id: &str,
        area: Area,
        from: &mut f32,
        reveal: Option<usize>,
        body: impl FnOnce(&Visible),
    ) {
        let step = self.card + self.gap;
        let sight = area.pad(self.pad).width().max(self.card);
        let most = (self.count as f32 * step - self.gap - sight).max(0.0);
        if let Some(n) = reveal.filter(|&n| n < self.count) {
            let at = n as f32 * step;
            *from = from.clamp(at + self.card - sight, at);
        }
        area.draw(ui, |area| {
            still(ui, id, area.size(), || {
                if ui.is_window_hovered() {
                    *from -= (ui.io().mouse_wheel() + ui.io().mouse_wheel_h()) * step;
                }
                *from = from.clamp(0.0, most);
                let first = (*from / step).floor() as usize;
                let end = first + (sight / step).ceil() as usize + 1;
                let content = Area::here(ui, area.size()).pad(self.pad);
                body(&Visible { content, card: self.card, step, from: *from, range: first..end.min(self.count) });
            });
        });
    }
}

impl Visible {
    pub(crate) fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    pub(crate) fn card(&self, n: usize) -> Area {
        let ([x, y], _) = self.content.corners();
        Area::new([x + n as f32 * self.step - self.from, y], [self.card, self.content.height()])
    }
}
