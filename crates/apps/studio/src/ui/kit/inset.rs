//! A second picture in the corner of a large one: the same thing from
//! somewhere else. Its head names it, and the button there makes it the
//! large one. The picture in it is a [`Stage`], so it turns and goes nearer
//! as one does.

use dear_imgui_rs::{TextureId, Ui};

use super::button::Tool;
use super::icon::Icon;
use super::stage::{Stage, StageHit};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{aside, fill, line, text};
use crate::theme;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Inset<'a> {
    pub id: &'a str,
    /// What it shows, in its head and its tooltip.
    pub name: &'a str,
    pub does: &'a str,
    pub picture: Option<TextureId>,
    /// Why there is no picture.
    pub words: &'a str,
    /// The keys that change it with the large one.
    pub key: Bound,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct InsetHit {
    /// Its button: it is the large picture next.
    pub swapped: bool,
    pub stage: StageHit,
}

impl Inset<'_> {
    /// The room for the picture in an inset of `size`.
    pub(crate) fn picture_of([w, h]: [f32; 2]) -> [f32; 2] {
        [w, (h - size::row()).max(1.0)]
    }

    /// Draws it with its top left `at`, beside the line of parts, which goes
    /// on as if it were not there. It is drawn before what is under it, which
    /// then takes no press there.
    pub(crate) fn show(&self, ui: &Ui, at: [f32; 2], size: [f32; 2]) -> InsetHit {
        let [x, y] = at;
        aside(ui, || {
            ui.set_cursor_screen_pos([x + size[0] - size::row(), y]);
            let does = "Makes this the large picture, and the large one this";
            let swapped = Tool::new(&format!("{}-swap", self.id), Icon::Raise, "Make it large", does).key(self.key).side(size::row()).show(ui);
            ui.set_cursor_screen_pos([x, y + size::row()]);
            let stage = Stage { id: self.id, tip: Tip::new(self.name, self.does), picture: self.picture, icon: Icon::Sky, words: self.words, busy: false };
            InsetHit { swapped, stage: stage.show(ui, Self::picture_of(size)) }
        })
    }

    /// Its head and its picture again, over what was drawn under it since.
    pub(crate) fn paint(&self, ui: &Ui, [x, y]: [f32; 2], size: [f32; 2]) {
        let dl = theme::paint();
        fill(&dl, [x, y], [x + size[0], y + size::row()], t::PANE);
        text(ui, &dl, x + space::icon(), y, size::row(), size[0] - size::row() - 2.0 * space::icon(), t::LABEL, self.name);
        super::icon::draw(ui, Icon::Raise, [x + size[0] - size::row() + 2.0, y + 2.0]);
        let (a, b) = ([x, y + size::row()], [x + size[0], y + size[1]]);
        fill(&dl, a, b, t::WELL);
        match self.picture {
            Some(picture) => ui.get_window_draw_list().add_image(picture, a, b, [0.0; 2], [1.0; 2], theme::value_ink(theme::IMAGE)),
            None => {
                text(ui, &dl, a[0] + space::edge(), a[1], b[1] - a[1], size[0] - 2.0 * space::edge(), t::DIM, self.words);
            }
        }
        line(&dl, [x, y], b, t::BUTTON_LINE);
    }
}
