//! One thing that was done, by its picture: what it was in a sentence, and
//! who did it and when. The History page's list is these, and so is every
//! place that shows a part of it. Beside it are the headings of its days and
//! a save point.

use dear_imgui_rs::{Key, Ui};

use super::card::{Shown, cover_uv};
use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, label, line, mid, text, tight, touch};
use crate::theme::{self, Paint};

/// How tall an entry is, a heading, the hours of a sitting, a save point.
pub(crate) const MOMENT: f32 = 22.0;
pub(crate) const HEAD: f32 = size::BAND;
pub(crate) const SITTING: f32 = 22.0;
pub(crate) const POINT: f32 = MOMENT;

const PICTURE: [f32; 2] = [28.0, 16.0];
const DOT: f32 = 3.0;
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
    /// A dot beside the picture: it waits, or it is not saved.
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

        let y = on.min[1];
        let x = a[0] + PICTURE[0] + space::ICON;
        let right = on.max[0] - space::EDGE;
        if let Some(ink) = self.dot {
            let centre = [on.min[0] + space::EDGE * 0.5, y + MOMENT * 0.5];
            dl.add_circle(centre, DOT, theme::ink(if lit { t::ON_SELECTED } else { ink })).filled(true).build();
        }
        let note_left = {
            let _small = super::words::push_caption(ui);
            let room = (right - x).max(0.0) * 0.6;
            let note = super::words::fit(ui, self.note, room);
            let wide = ui.calc_text_size(&note)[0];
            let left = right - wide;
            let ink = theme::faded(if lit { t::ON_SELECTED_NOTE } else { t::DIM }, bright);
            text(ui, &dl, left, y, MOMENT, wide + 1.0, ink, &note);
            left
        };
        let ink = theme::faded(if lit { t::ON_SELECTED } else { t::TEXT }, bright);
        text(ui, &dl, x, y, MOMENT, note_left - x - space::WORD, ink, self.tip.name);
        on.ring(ui, &dl, lit);
        on
    }

    fn picture(&self, ui: &Ui, dl: &Paint, a: [f32; 2], bright: f32) {
        let b = [a[0] + PICTURE[0], a[1] + PICTURE[1]];
        fill(dl, a, b, t::WELL);
        let Some((picture, own)) = self.picture else {
            icon::draw_at(ui, self.icon, [mid(a[0], PICTURE[0], size::ICON), a[1]], size::ICON, 0.7 * bright);
            line(dl, a, b, t::LINE);
            return;
        };
        let (from, to) = cover_uv(own, PICTURE, [0.5, 0.5]);
        ui.get_window_draw_list().add_image(picture, a, b, from, to, theme::value_ink(theme::white(bright)));
        line(dl, a, b, t::LINE);
    }
}

fn face(on: &Touch, selected: bool, lit: bool) -> [f32; 4] {
    match (selected, lit) {
        (true, true) => t::SELECTED,
        (true, false) => t::SELECTED_IDLE,
        _ => on.ease(theme::FLAT_BUTTON, t::ROW_HOVER, theme::PRESS),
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
    head_words(ui, &dl, [x + space::EDGE, y], x + width, words, count);
    end_at(ui, [x, y + HEAD]);
}

/// A day heading that keeps its count when its entries are folded.
pub(crate) fn day_head(ui: &Ui, id: &str, words: &str, count: usize, open: bool, width: f32) -> bool {
    let does = if open { "Folds the day's entries" } else { "Shows the day's entries" };
    let note = count.to_string();
    let tip = Tip::new(words, does).note(&note).key(Bound::Focused("Space"));
    let on = tight(ui, || touch(ui, &label(words, id), [width, HEAD], &tip));
    let dl = theme::paint();
    let [x, y] = on.min;
    fill(&dl, on.min, on.max, on.ease(t::BAND, t::LINE, t::SELECTED_IDLE));
    let arrow = if open { Icon::Opened } else { Icon::Closed };
    icon::draw(ui, arrow, [x + space::ICON, mid(y, HEAD, size::ICON)]);
    head_words(ui, &dl, [x + size::ARROW, y], on.max[0], words, count);
    on.ring(ui, &dl, false);
    on.clicked || on.key(ui, Key::Enter)
}

fn head_words(ui: &Ui, dl: &Paint, [left, y]: [f32; 2], right: f32, words: &str, count: usize) {
    let count = count.to_string();
    let end = right - space::EDGE;
    let count_w = ui.calc_text_size(&count)[0].ceil();
    {
        let _bold = super::words::push_bold(ui);
        text(ui, dl, left, y, HEAD, end - count_w - space::WORD - left, t::TEXT, words);
    }
    text(ui, dl, end - count_w, y, HEAD, count_w + 1.0, t::DIM, &count);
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
    let words = format!("Save point: {}", tip.name);
    let on = tight(ui, || touch(ui, &label(&words, id), [width, POINT], &tip.key(Bound::Focused("Return"))));
    let dl = theme::paint();
    let lit = selected && active;
    fill(&dl, on.min, on.max, face(&on, selected, lit));
    let y = on.min[1];
    let middle = (y + POINT * 0.5).floor();
    diamond(&dl, [on.min[0] + space::EDGE + 6.0, middle], 4.0, theme::on_select(lit, t::GOLD));
    let x = on.min[0] + space::EDGE + 12.0 + space::WORD;
    let end = on.max[0] - space::EDGE;
    let time_w = ui.calc_text_size(time)[0].ceil();
    let rule_end = end - time_w - space::WORD;
    let room = (rule_end - x - space::WORD).max(0.0);
    let rule_w = space::EDGE.min(room * 0.25);
    let used = {
        let _bold = super::words::push_bold(ui);
        text(ui, &dl, x, y, POINT, room - rule_w, if lit { t::ON_SELECTED } else { t::GOLD }, &words)
    };
    let rule_start = x + used + space::WORD;
    if rule_end > rule_start {
        fill(&dl, [rule_start, middle], [rule_end, middle + 1.0], theme::faded(t::GOLD, 0.35));
    }
    text(ui, &dl, end - time_w, y, POINT, time_w + 1.0, if lit { t::ON_SELECTED_NOTE } else { t::DIM }, time);
    on.ring(ui, &dl, lit);
    on
}
