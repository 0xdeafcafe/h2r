//! A piece of a wrap as a small card: cut out of its picture to its own
//! shape, with a word under it and how many lie on its place
//! (docs/apps/studio/component-kit.md, "What a picture lies on").

use dear_imgui_rs::{TextureId, Ui};

use super::easel::Corners;
use super::tips::Tip;
use super::tokens as t;
use super::touch::{Touch, fill, label, line, text, touch};
use crate::theme;

/// How wide a [`PieceCard`] is, and how tall with the words under it.
pub(crate) const PIECE: [f32; 2] = [44.0, 62.0];
/// A piece of more faces than this is shown as the box it lies in.
const FACES: usize = 600;
const VEHICLE_PICTURE: f32 = 68.0;
const WEAPON_PICTURE: f32 = 46.0;
const WEAPON_CAPTION_GAP: f32 = 1.0;
const CARD_PAD: f32 = 2.0;
const ART_PAD: f32 = 3.0;
const CAPTION: f32 = t::size::BODY_LINE;
const FACTS: f32 = t::size::CAPTION_LINE;

/// How a wider wrap card uses the space under the picture.
#[derive(Clone, Copy, Debug)]
pub(crate) enum PieceLayout<'a> {
    /// Name and coverage, then face count and sharpness.
    Vehicle { coverage: &'a str, faces: &'a str, sharpness: &'a str },
    /// One centered sharpness caption, supplied as the card's words.
    Weapon,
}

impl PieceLayout<'_> {
    fn picture_height(self) -> f32 {
        match self {
            Self::Vehicle { .. } => VEHICLE_PICTURE,
            Self::Weapon => WEAPON_PICTURE,
        }
    }

    /// The full card, including the picture, padding and captions.
    pub(crate) fn size(self, width: f32) -> [f32; 2] {
        let captions = match self {
            Self::Vehicle { .. } => CAPTION + FACTS,
            Self::Weapon => WEAPON_CAPTION_GAP + FACTS,
        };
        [width.max(1.0), self.picture_height() + captions + 2.0 * CARD_PAD]
    }
}

/// A piece of a wrap, cut out of its picture.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PieceCard<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    /// The picture, how large it is, the faces of the piece on it and the
    /// box they lie in, in its pixels.
    pub picture: Option<TextureId>,
    pub size: [u32; 2],
    pub faces: &'a [Corners],
    pub ends: [[f32; 2]; 2],
    /// Under it, and the colour of that.
    pub words: &'a str,
    pub ink: [f32; 4],
    /// How many pieces lie there, from two on.
    pub times: usize,
    pub on: bool,
}

impl PieceCard<'_> {
    pub(crate) fn show(&self, ui: &Ui) -> Touch {
        self.draw(ui, PIECE, PIECE[0], None)
    }

    /// Fits the card to a grid cell with the chosen picture and captions.
    pub(crate) fn show_in(&self, ui: &Ui, width: f32, layout: PieceLayout<'_>) -> Touch {
        self.draw(ui, layout.size(width), layout.picture_height(), Some(layout))
    }

    fn draw(&self, ui: &Ui, size: [f32; 2], picture: f32, layout: Option<PieceLayout<'_>>) -> Touch {
        let on = touch(ui, &label(self.words, self.id), size, &self.tip);
        let dl = theme::paint();
        let clip = dl.clip(on.min, on.max);
        let pad = if layout.is_some() { CARD_PAD.min(size[0] * 0.25) } else { 0.0 };
        let [x, y] = on.min.map(|v| v + pad);
        let width = size[0] - 2.0 * pad;
        let foot = [x + width, y + picture];
        if layout.is_some() {
            fill(&dl, on.min, on.max, if self.on { t::SELECTED_CARD } else { t::WINDOW });
        }
        fill(&dl, [x, y], foot, t::WELL);
        let inset = ART_PAD.min(width * 0.25);
        self.piece(ui, [x + inset, y + inset], [width - 2.0 * inset, picture - 2.0 * inset]);
        let edge = if self.on { t::LINK } else { on.ease(t::FIELD_LINE, t::TEXT, t::ACCENT) };
        line(&dl, on.min, if layout.is_some() { on.max } else { foot }, edge);
        if self.times > 1 {
            let words = format!("\u{d7}{}", self.times);
            let w = ui.calc_text_size(&words)[0].ceil();
            let x = foot[0] - w - ART_PAD;
            fill(&dl, [x - CARD_PAD, y + 1.0], [foot[0] - 1.0, y + 1.0 + FACTS], t::WINDOW);
            text(ui, &dl, x, y + 1.0, FACTS, w + 1.0, t::TEXT, &words);
        }
        if let Some(PieceLayout::Vehicle { coverage, faces, sharpness }) = layout {
            let (ink, quiet) = if self.on { (t::ON_SELECTED, t::ON_SELECTED_NOTE) } else { (t::TEXT, t::DIM) };
            for (top, high, left, right, inks) in [
                (foot[1], CAPTION, self.words, coverage, [ink, quiet]),
                (foot[1] + CAPTION, FACTS, faces, sharpness, [quiet, self.ink]),
            ] {
                let right_w = ui.calc_text_size(right)[0].ceil().min(width * 0.5);
                let left_w = if right.is_empty() { width } else { (width - right_w - CARD_PAD).max(0.0) };
                text(ui, &dl, x, top, high, left_w, inks[0], left);
                text(ui, &dl, foot[0] - right_w, top, high, right_w, inks[1], right);
            }
        } else {
            let w = ui.calc_text_size(self.words)[0].min(width);
            let gap = if layout.is_some() { WEAPON_CAPTION_GAP } else { 0.0 };
            text(ui, &dl, x + (width - w) * 0.5, foot[1] + gap, size[1] - picture - 2.0 * pad - gap, width, self.ink, self.words);
        }
        drop(clip);
        on.ring(ui, &dl, self.on);
        on
    }

    /// Its faces fitted to the picture without changing their proportions.
    fn piece(&self, ui: &Ui, at: [f32; 2], room: [f32; 2]) {
        let [lo, hi] = self.ends;
        let (from, by) = fit_picture(self.ends, at, room);
        let place = |p: [f32; 2]| [0, 1].map(|i| from[i] + (p[i] - lo[i]) * by);
        let Some(picture) = self.picture else {
            // Its shape by itself, while the picture is read.
            let dl = theme::paint();
            self.faces.iter().take(FACES).for_each(|f| dl.add_poly(&f.map(place), theme::ink(t::DIM)));
            return;
        };
        let uv = |p: [f32; 2]| [0, 1].map(|i| p[i] / self.size[i].max(1) as f32);
        let draw = ui.get_window_draw_list();
        let ink = theme::value_ink(theme::IMAGE);
        if self.faces.is_empty() || self.faces.len() > FACES {
            draw.add_image(picture, place(lo), place(hi), uv(lo), uv(hi), ink);
            return;
        }
        for [a, b, c] in self.faces {
            let (pa, pb, pc) = (place(*a), place(*b), place(*c));
            draw.add_image_quad(picture, pa, pb, pc, pc, uv(*a), uv(*b), uv(*c), uv(*c), ink);
        }
    }
}

fn fit_picture([lo, hi]: [[f32; 2]; 2], at: [f32; 2], room: [f32; 2]) -> ([f32; 2], f32) {
    let span = [0, 1].map(|i| hi[i] - lo[i]);
    let by = (room[0] / span[0].max(1e-3)).min(room[1] / span[1].max(1e-3));
    let from = [0, 1].map(|i| at[i] + (room[i] - span[i] * by) * 0.5);
    (from, by)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_width_sets_the_card_width_and_the_art_keeps_its_shape() {
        assert_eq!(PieceLayout::Weapon.size(49.0), [49.0, 65.0]);
        let layout = PieceLayout::Vehicle { coverage: "50%", faces: "2 faces", sharpness: "1×" };
        assert_eq!(layout.size(80.0), [80.0, 102.0]);
        let ends = [[5.0, 20.0], [9.0, 22.0]];
        assert_eq!(fit_picture(ends, [10.0, 20.0], [28.0, 28.0]), ([10.0, 27.0], 7.0));
        assert_eq!(fit_picture(ends, [10.0, 20.0], [80.0, 20.0]), ([30.0, 20.0], 10.0));
    }
}
