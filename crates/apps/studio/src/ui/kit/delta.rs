//! A value before and after: its name, what it was and what it is in the
//! form's own words, a bar where it is a number on a scale, and the way to
//! have it back.

use dear_imgui_rs::Ui;

use super::button::{Button, Tone};
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, mid, over, text, tight};
use crate::theme;

/// How tall its row is.
pub(crate) const DELTA: f32 = 28.0;

const BAR: [f32; 2] = [92.0, 4.0];
/// The bar goes where the row is narrower than this, and where the values
/// have no room beside it.
const NARROW: f32 = 420.0;
const ARROW: &str = "\u{2192}";

#[derive(Clone, Copy, Debug)]
pub(crate) struct Delta<'a> {
    pub id: &'a str,
    pub name: &'a str,
    /// "" where there was none, or is none.
    pub was: &'a str,
    pub is: &'a str,
    /// Both on their scale, 0 to 1.
    pub share: Option<[f32; 2]>,
    /// It is back as it was already.
    pub undone: bool,
    pub off: Option<&'a str>,
}

impl Delta<'_> {
    /// Draw it across `width`. Whether it is to be put back.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> bool {
        let [x, y] = ui.cursor_screen_pos();
        let end = x + width;
        let dl = theme::paint();
        if over(ui, [x, y], [end, y + DELTA]) {
            fill(&dl, [x, y], [end, y + DELTA], t::WINDOW);
        }
        fill(&dl, [x, y + DELTA - 1.0], [end, y + DELTA], t::ROW_LINE);
        let back = format!("Puts {} back to {}", self.name, nothing(self.was));
        let act = Button::new(self.id, "Restore value", &back).tone(Tone::Link);
        let act = act.off(self.off.or(self.undone.then_some("It is as it was already")));
        let act_w = act.natural(ui);
        let act_x = end - space::EDGE - act_w;

        let name_w = (width * 0.36).clamp(90.0, 220.0);
        let left = x + space::EDGE;
        text(ui, &dl, left, y, DELTA, name_w - space::WORD, t::LABEL, self.name);
        let mut at = left + name_w;
        let room = act_x - space::EDGE - at;
        let beside = BAR[0] + space::EDGE;
        // The values are read before the bar is.
        let bar = self.share.filter(|_| width >= NARROW && self.values_w(ui) <= room - beside);
        let room = room - if bar.is_some() { beside } else { 0.0 };
        self.values(ui, [at, y], room);
        if let Some([was, is]) = bar {
            at = act_x - space::EDGE - BAR[0];
            let top = mid(y, DELTA, BAR[1]);
            let [was, is] = [was, is].map(|v| at + BAR[0] * v.clamp(0.0, 1.0));
            fill(&dl, [at, top], [at + BAR[0], top + BAR[1]], t::BUTTON);
            fill(&dl, [at, top], [was.min(is), top + BAR[1]], t::DIM);
            fill(&dl, [was.min(is), top], [was.max(is), top + BAR[1]], if self.undone { t::DIM } else { t::LINK });
            fill(&dl, [was - 1.0, top - 3.0], [was + 1.0, top + BAR[1] + 3.0], t::LABEL);
        }
        ui.set_cursor_screen_pos([act_x, mid(y, DELTA, size::BUTTON)]);
        let hit = tight(ui, || act.show(ui));
        end_at(ui, [x, y + DELTA]);
        hit
    }

    /// How wide both values and their arrow are, unshortened.
    fn values_w(&self, ui: &Ui) -> f32 {
        let wide = |words: &str| ui.calc_text_size(words)[0].ceil();
        let was = wide(nothing(self.was)) + wide(ARROW) + 2.0 * space::WORD;
        let _bold = crate::ui::kit::words::push_bold(ui);
        was + wide(nothing(self.is))
    }

    /// What it was, an arrow, and what it is.
    fn values(&self, ui: &Ui, [x, y]: [f32; 2], room: f32) {
        let dl = theme::paint();
        let (was, is) = (nothing(self.was), nothing(self.is));
        let arrow = ui.calc_text_size(ARROW)[0].ceil() + 2.0 * space::WORD;
        let is_w = {
            let _bold = crate::ui::kit::words::push_bold(ui);
            ui.calc_text_size(is)[0].ceil()
        };
        // What it is comes first where there is no room for both.
        let was_room = (room - arrow - is_w).max(room * 0.3);
        let mut at = x + text(ui, &dl, x, y, DELTA, was_room, t::DIM, was);
        text(ui, &dl, at + space::WORD, y, DELTA, arrow, t::DIM, ARROW);
        at += arrow;
        let _bold = crate::ui::kit::words::push_bold(ui);
        text(ui, &dl, at, y, DELTA, x + room - at, if self.undone { t::DIM } else { t::TEXT }, is);
    }
}

fn nothing(words: &str) -> &str {
    if words.is_empty() { "nothing" } else { words }
}
