//! One thing that was done, by its picture: what it was in a sentence, and
//! who did it and when. The History page's list is these, and so is every
//! place that shows a part of it. Beside it are the headings of its days and
//! a save point.

use dear_imgui_rs::Ui;

use super::card::{Shown, cover_uv};
use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, space};
use super::touch::{Touch, end_at, fill, label, line, mid, text, tight, touch};
use crate::theme::{self, Paint};

/// How tall an entry is, a heading, the hours of a sitting, a save point.
pub(crate) const MOMENT: f32 = 62.0;
pub(crate) const HEAD: f32 = 26.0;
pub(crate) const SITTING: f32 = 22.0;
pub(crate) const POINT: f32 = 28.0;

const PICTURE: [f32; 2] = [88.0, 50.0];
/// The badge on the picture that says what sort of thing it is.
const BADGE: f32 = 18.0;
const BADGE_ICON: f32 = 14.0;
/// One of its lines, and the dim one under them.
const LINE: f32 = 17.0;
const NOTE: f32 = 15.0;
const LINES: usize = 2;
const DOT: f32 = 3.5;
/// How bright one is that no longer stands.
const FAINT: f32 = 0.45;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Moment<'a> {
    pub id: &'a str,
    /// Its name is the sentence.
    pub tip: Tip<'a>,
    /// Who, when, and how much.
    pub note: &'a str,
    pub picture: Option<Shown>,
    /// What sort of thing it is.
    pub icon: Icon,
    pub selected: bool,
    /// Its list has the keyboard.
    pub active: bool,
    /// It was taken back, or it is later than what is looked at.
    pub faint: bool,
    /// A dot before the note: it waits, or it is not saved.
    pub dot: Option<[f32; 4]>,
}

impl Moment<'_> {
    /// Draw it across `width`.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Touch {
        let on = tight(ui, || touch(ui, &label(self.tip.name, self.id), [width, MOMENT], &self.tip.key(Bound::Focused("Return"))));
        let dl = theme::paint();
        let lit = self.selected && self.active;
        fill(&dl, on.min, on.max, face(&on, self.selected, lit));
        let bright = if self.faint && !self.selected { FAINT } else { 1.0 };
        let a = [on.min[0] + space::EDGE, mid(on.min[1], MOMENT, PICTURE[1])];
        self.picture(ui, &dl, a, bright);

        let x = a[0] + PICTURE[0] + space::EDGE + space::ICON;
        let room = on.max[0] - x - space::WORD;
        let mut lines = crate::ui::kit::words::wrap_lines(ui, self.tip.name, room);
        if lines.len() > LINES {
            // The last one says there is more: it is cut with an ellipsis.
            let rest = lines.split_off(LINES - 1).join(" ");
            lines.push(rest);
        }
        let mut y = mid(on.min[1], MOMENT, lines.len() as f32 * LINE + NOTE);
        for words in &lines {
            text(ui, &dl, x, y, LINE, room, theme::faded(if lit { t::ON_SELECTED } else { t::TEXT }, bright), words);
            y += LINE;
        }
        let mut at = x;
        if let Some(ink) = self.dot {
            dl.add_circle([at + DOT, y + NOTE * 0.5], DOT, theme::ink(if lit { t::ON_SELECTED } else { ink })).filled(true).build();
            at += 2.0 * DOT + space::ICON;
        }
        let _small = crate::ui::kit::words::push_caption(ui);
        text(ui, &dl, at, y, NOTE, on.max[0] - at - space::WORD, theme::faded(if lit { t::ON_SELECTED_NOTE } else { t::DIM }, bright), self.note);
        on.ring(ui, &dl, lit);
        on
    }

    fn picture(&self, ui: &Ui, dl: &Paint, a: [f32; 2], bright: f32) {
        let b = [a[0] + PICTURE[0], a[1] + PICTURE[1]];
        fill(dl, a, b, t::WELL);
        let Some((picture, own)) = self.picture else {
            icon::draw_at(ui, self.icon, [mid(a[0], PICTURE[0], 24.0), mid(a[1], PICTURE[1], 24.0)], 24.0, 0.7 * bright);
            line(dl, a, b, t::LINE);
            return;
        };
        let (from, to) = cover_uv(own, PICTURE, [0.5, 0.5]);
        ui.get_window_draw_list().add_image(picture, a, b, from, to, theme::value_ink(theme::white(bright)));
        let badge = [a[0], b[1] - BADGE];
        fill(dl, badge, [a[0] + BADGE, b[1]], t::GLASS);
        let inset = (BADGE - BADGE_ICON) * 0.5;
        icon::draw_at(ui, self.icon, [badge[0] + inset, badge[1] + inset], BADGE_ICON, bright);
        line(dl, a, b, t::LINE);
    }
}

fn face(on: &Touch, selected: bool, lit: bool) -> [f32; 4] {
    match (selected, lit) {
        (true, true) => t::SELECTED,
        (true, false) => t::SELECTED_IDLE,
        _ => on.ease(theme::FLAT_BUTTON, t::WINDOW, t::LINE),
    }
}

/// The heading of a group: its day, and how many it has. One that asks for
/// something has a line of `mark` at its left.
pub(crate) fn head(ui: &Ui, words: &str, count: usize, mark: Option<[f32; 4]>, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, y + HEAD], t::BAND);
    if let Some(mark) = mark {
        fill(&dl, [x, y], [x + 3.0, y + HEAD], mark);
    }
    let left = x + space::EDGE;
    let count = count.to_string();
    let end = x + width - space::EDGE;
    let count_w = ui.calc_text_size(&count)[0].ceil();
    {
        let _bold = crate::ui::kit::words::push_bold(ui);
        text(ui, &dl, left, y, HEAD, end - count_w - space::WORD - left, t::TEXT, words);
    }
    text(ui, &dl, end - count_w, y, HEAD, count_w + 1.0, t::DIM, &count);
    end_at(ui, [x, y + HEAD]);
}

/// The hours of a sitting, over its entries.
pub(crate) fn sitting(ui: &Ui, words: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let _small = crate::ui::kit::words::push_caption(ui);
    text(ui, &theme::paint(), x + space::EDGE, y + space::ICON, SITTING - space::ICON, width - 2.0 * space::EDGE, t::DIM, words);
    end_at(ui, [x, y + SITTING]);
}

/// A diamond, `r` from its middle to its corners.
pub(super) fn diamond(dl: &Paint, [x, y]: [f32; 2], r: f32, ink: [f32; 4]) {
    dl.add_poly(&[[x, y - r], [x + r, y], [x, y + r], [x - r, y]], theme::ink(ink));
}

/// A moment with a name, between the entries before and after it.
pub(crate) fn point(ui: &Ui, id: &str, tip: &Tip<'_>, time: &str, selected: bool, active: bool, width: f32) -> Touch {
    let on = tight(ui, || touch(ui, &label(tip.name, id), [width, POINT], &tip.key(Bound::Focused("Return"))));
    let dl = theme::paint();
    let lit = selected && active;
    fill(&dl, on.min, on.max, face(&on, selected, lit));
    let y = on.min[1];
    let middle = (y + POINT * 0.5).floor();
    diamond(&dl, [on.min[0] + space::EDGE + 6.0, middle], 5.0, if lit { t::ON_SELECTED } else { t::GOLD });
    let x = on.min[0] + space::EDGE + 12.0 + space::WORD;
    let end = on.max[0] - space::EDGE;
    let time_w = ui.calc_text_size(time)[0].ceil();
    let used = {
        let _bold = crate::ui::kit::words::push_bold(ui);
        text(ui, &dl, x, y, POINT, end - time_w - space::WORD - x, if lit { t::ON_SELECTED } else { t::TEXT }, tip.name)
    };
    let (from, to) = (x + used + space::WORD, end - time_w - space::WORD);
    if !lit {
        fill(&dl, [from, middle], [to, middle + 1.0], theme::faded(t::GOLD, 0.35));
    }
    text(ui, &dl, end - time_w, y, POINT, time_w + 1.0, if lit { t::ON_SELECTED_NOTE } else { t::DIM }, time);
    on.ring(ui, &dl, lit);
    on
}
