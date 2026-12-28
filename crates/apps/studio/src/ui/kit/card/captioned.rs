//! A photograph with a caption band inside one frame.

use dear_imgui_rs::Ui;

use super::super::tips::{self, Tip};
use super::super::tokens as t;
use super::super::touch::{fill, line, mid};
use super::{Shown, cover};
use crate::theme;

/// The full-size photograph and caption, scaled together for smaller cards.
#[derive(Clone, Copy)]
pub(crate) struct Captioned {
    pub picture_size: [f32; 2],
    pub band: f32,
    pub font: f32,
}

impl Captioned {
    pub(crate) fn measure(self, height: f32) -> (f32, f32, f32) {
        let [wide, tall] = self.picture_size;
        let band = (self.band * height / (tall + self.band)).round().max(16.0).min(height * 0.5);
        let width = ((height - band) * wide / tall).floor().max(1.0);
        let photo = width * tall / wide;
        (width, photo, height - photo)
    }

    pub(crate) fn caption_size(self, width: f32, band: f32, measured: f32) -> f32 {
        let scale = width / self.picture_size[0];
        let room = (width - 2.0 * (8.0 * scale).max(3.0)).max(1.0);
        let fit = if measured > 0.0 { self.font * room / measured } else { self.font };
        (self.font * scale).max(9.0).min(fit).min(band * 0.62)
    }

    pub(crate) fn show(self, ui: &Ui, height: f32, picture: Option<Shown>, caption: &str, tip: &Tip<'_>) {
        let (width, photo, band) = self.measure(height);
        let [x, y] = ui.cursor_screen_pos().map(f32::round);
        ui.dummy([width, height]);
        let (min, max) = ([x, y], [x + width, y + height]);
        let foot = y + photo;
        let dl = theme::paint();
        let _clip = dl.clip(min, max);
        let edge = [max[0], foot];
        if let Some(picture) = picture {
            cover(ui, picture, min, edge, [0.5; 2]);
        } else {
            fill(&dl, min, edge, t::DOCUMENT);
        }
        fill(&dl, [x, foot], max, theme::BG);
        let measured = {
            let _font = crate::ui::kit::words::push_title_at(ui, self.font);
            ui.calc_text_size(caption)[0]
        };
        let _font = crate::ui::kit::words::push_title_at(ui, self.caption_size(width, band, measured));
        let [wide, tall] = ui.calc_text_size(caption);
        dl.add_text([mid(x, width, wide), mid(foot, band, tall)], crate::theme::ink(t::TEXT), caption);
        fill(&dl, [x, foot], [max[0], foot + 1.0], t::FIELD_LINE);
        line(&dl, min, max, t::FIELD_LINE);
        tips::last(ui, tip);
    }
}
