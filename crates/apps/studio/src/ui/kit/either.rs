//! A place that can be one of two ways, side by side, for a person to
//! choose: how it is now, and how it was.

use dear_imgui_rs::Ui;

use super::button::{Mark, box_face};
use super::card::{Shown, cover};
use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, label, line, mid, text, touch};
use crate::theme;

const NAME: f32 = 26.0;
/// A side with its picture, and one with words alone.
const PICTURED: f32 = 96.0;
const PICTURE: [f32; 2] = [150.0, 84.0];
const PLAIN: f32 = 48.0;
const PAD: f32 = 6.0;

/// One of the two.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Face<'a> {
    pub words: &'a str,
    /// Whose it is, and when.
    pub note: &'a str,
    pub picture: Option<Shown>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Either<'a> {
    pub id: &'a str,
    pub name: &'a str,
    /// What the place is of.
    pub about: &'a str,
    pub icon: Icon,
    pub faces: [Face<'a>; 2],
    pub chosen: Option<usize>,
}

impl Either<'_> {
    pub(crate) fn height(&self) -> f32 {
        NAME + self.side()
    }

    fn side(&self) -> f32 {
        if self.faces.iter().any(|f| f.picture.is_some()) { PICTURED } else { PLAIN }
    }

    /// Draw it across `width`. The one that was chosen.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Option<usize> {
        self.show_with_tips(ui, width, ["Leaves this as it is now", "Puts this back as it was"])
    }

    /// The right side can also be work proposed by an assistant.
    pub(crate) fn show_with_tips(&self, ui: &Ui, width: f32, tips: [&str; 2]) -> Option<usize> {
        let [x, y] = ui.cursor_screen_pos();
        let dl = theme::paint();
        icon::draw(ui, self.icon, [x, mid(y, NAME, size::ICON)]);
        let mut at = x + size::ICON + space::WORD;
        {
            let _bold = crate::ui::kit::words::push_bold(ui);
            at += text(ui, &dl, at, y, NAME, x + width - at, t::TEXT, self.name) + space::WORD;
        }
        text(ui, &dl, at, y, NAME, x + width - at, t::DIM, self.about);
        let wide = ((width - space::EDGE) * 0.5).floor();
        let mut hit = None;
        for (n, face) in self.faces.iter().enumerate() {
            ui.set_cursor_screen_pos([x + n as f32 * (wide + space::EDGE), y + NAME]);
            if self.one(ui, n, face, wide, tips[n]) {
                hit = Some(n);
            }
        }
        end_at(ui, [x, y + self.height()]);
        hit
    }

    fn one(&self, ui: &Ui, n: usize, face: &Face<'_>, wide: f32, does: &str) -> bool {
        let tall = self.side();
        let chosen = self.chosen == Some(n);
        let on = touch(ui, &label(face.words, &format!("{}-{n}", self.id)), [wide, tall], &Tip::new(face.words, does).key(Bound::Focused("Return")));
        let dl = theme::paint();
        fill(&dl, on.min, on.max, if chosen { t::SELECTED_CARD } else { on.ease(t::PANE, t::WINDOW, t::BUTTON_PRESS) });
        line(&dl, on.min, on.max, if chosen { t::LINK } else { on.ease(t::LINE, t::BUTTON_LINE, t::ACCENT) });
        let mut x = on.min[0] + space::EDGE;
        box_face(&dl, [x, mid(on.min[1], tall, size::CHECK)], Mark::Dot, chosen, false, on.ease(t::DIM, t::TEXT, t::ACCENT));
        x += size::CHECK + space::EDGE;
        if let Some(picture) = face.picture {
            let a = [x, on.min[1] + PAD];
            let b = [x + PICTURE[0].min(wide * 0.5), a[1] + PICTURE[1]];
            cover(ui, picture, a, b, [0.5, 0.5]);
            line(&dl, a, b, t::LINE);
            x = b[0] + space::EDGE;
        }
        let room = on.max[0] - x - space::WORD;
        let y = mid(on.min[1], tall, 2.0 * size::ROW - 2.0);
        {
            let _bold = crate::ui::kit::words::push_bold(ui);
            text(ui, &dl, x, y, size::ROW, room, t::TEXT, face.words);
        }
        text(ui, &dl, x, y + size::ROW - 2.0, size::ROW, room, t::DIM, face.note);
        on.ring(ui, &dl, false);
        on.clicked
    }
}
