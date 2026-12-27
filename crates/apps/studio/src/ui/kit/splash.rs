//! What Studio shows while it starts: Cortana before the ring, the
//! product's name, what it is reading now and how far it is. It fills a
//! window of its own with no title ([`SIZE`]).

use dear_imgui_rs::{FontId, Ui};

use super::card::{Shown, cover};
use super::tokens as t;
use super::touch::{fill, line, text};
use crate::theme;

/// The splash, in points.
pub(crate) const SIZE: [f32; 2] = [620.0, 330.0];

/// Its name, and the line under it.
const NAME: f32 = 64.0;
const SAYS: &str = "Levels, tags, films and game types";
/// From its left edge to every line of words.
const INSET: f32 = 36.0;
const PROGRESS: f32 = 3.0;

/// The splash as it is now.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Splash<'a> {
    pub picture: Option<Shown>,
    /// The light face its name is set in.
    pub light: Option<FontId>,
    /// What is being read, as a sentence.
    pub step: &'a str,
    /// How far, or `None` while that is not known.
    pub done: Option<f32>,
    /// The version, and the commit it is from.
    pub version: &'a str,
}

impl Splash<'_> {
    /// Draw it at the cursor, [`SIZE`].
    pub(crate) fn show(&self, ui: &Ui) {
        let a = ui.cursor_screen_pos();
        let b = [a[0] + SIZE[0], a[1] + SIZE[1]];
        let dl = theme::paint();
        fill(&dl, a, b, t::SPACE);
        if let Some(picture) = self.picture {
            cover(ui, picture, a, b, [0.5; 2]);
        }
        {
            let _light = ui.push_font_with_size(self.light, NAME);
            // A letter's box starts left of its stroke.
            dl.add_text([a[0] + INSET - 4.0, a[1] + 14.0], theme::ink(t::ON_SELECTED), crate::brand::PRODUCT);
        }
        let x = a[0] + INSET;
        let room = SIZE[0] - 2.0 * INSET;
        {
            let _larger = ui.push_font_with_size(None::<FontId>, 13.0);
            text(ui, &dl, x, a[1] + 92.0, 20.0, room, t::SPLASH_LABEL, SAYS);
        }
        text(ui, &dl, x, b[1] - 54.0, 20.0, room, t::SPLASH_TEXT, self.step);
        text(ui, &dl, x, b[1] - 36.0, 20.0, room, t::SPLASH_DIM, self.version);
        line(&dl, a, b, t::SPLASH_EDGE);
        self.progress(ui, &dl, a, b);
        ui.dummy(SIZE);
    }

    fn progress(&self, ui: &Ui, dl: &theme::Paint, a: [f32; 2], b: [f32; 2]) {
        let y = b[1] - PROGRESS;
        let (from, to) = match self.done {
            Some(done) => (a[0], a[0] + SIZE[0] * done.clamp(0.0, 1.0)),
            None => {
                let part = SIZE[0] * 0.3;
                let at = a[0] - part + (SIZE[0] + part) * (ui.time() % 1.6 / 1.6) as f32;
                (at.max(a[0]), (at + part).min(b[0]))
            }
        };
        if to > from {
            dl.add_rect_across([from, y], [to, b[1]], theme::ink(t::ACCENT_PRESS), theme::ink(t::LINK));
        }
    }
}
