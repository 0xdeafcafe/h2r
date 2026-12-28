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
        let on = touch(ui, &label(self.words, self.id), PIECE, &self.tip);
        let dl = theme::paint();
        let side = PIECE[0];
        let foot = [on.max[0], on.min[1] + side];
        fill(&dl, on.min, foot, t::WELL);
        self.piece(ui, [on.min[0] + 3.0, on.min[1] + 3.0], side - 6.0);
        line(&dl, on.min, foot, if self.on { t::LINK } else { on.ease(t::FIELD_LINE, t::TEXT, t::ACCENT) });
        if self.times > 1 {
            let words = format!("\u{d7}{}", self.times);
            let w = ui.calc_text_size(&words)[0].ceil();
            let x = on.max[0] - w - 3.0;
            fill(&dl, [x - 2.0, on.min[1] + 1.0], [on.max[0] - 1.0, on.min[1] + 15.0], t::GLASS);
            text(ui, &dl, x, on.min[1] + 1.0, 14.0, w + 1.0, t::TEXT, &words);
        }
        let w = ui.calc_text_size(self.words)[0].min(side);
        text(ui, &dl, on.min[0] + (side - w) * 0.5, foot[1], PIECE[1] - side, side, self.ink, self.words);
        on.ring(ui, &dl, self.on);
        on
    }

    /// Its faces, in the square of `side` at `at`.
    fn piece(&self, ui: &Ui, at: [f32; 2], side: f32) {
        let [lo, hi] = self.ends;
        let long = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1e-3);
        let by = side / long;
        let from = [0, 1].map(|i| at[i] + (side - (hi[i] - lo[i]) * by) * 0.5);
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
