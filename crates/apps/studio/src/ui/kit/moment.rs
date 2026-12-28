//! One thing that was done, by its picture: what it was in a sentence, and
//! who did it and when. The History page's list is these, and so is every
//! place that shows a part of it. Beside it are the headings of its days and
//! a save point.

use dear_imgui_rs::{Key, Ui};

use super::card::{Shown, cover_uv};
use super::icon::{self, Icon};
use super::row::RowGrid;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, label, line, mid, text, tight, touch};
use crate::theme::{self, Paint};

/// How tall an entry is, a heading, the hours of a sitting, a save point.
pub(crate) const MOMENT: f32 = 52.0;
pub(crate) const HEAD: f32 = size::BAND;
pub(crate) const SITTING: f32 = 22.0;
pub(crate) const POINT: f32 = size::BAND;

const PICTURE: [f32; 2] = size::RECENT_PICTURE;
const PICTURE_ICON: f32 = 20.0;
const DOT: f32 = size::MARKER;
const POINT_RADIUS: f32 = size::MARKER * std::f32::consts::FRAC_1_SQRT_2;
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
        let [x, y] = on.min;
        let [right, bottom] = on.max;
        fill(&dl, [x, bottom - 1.0], on.max, t::ROW_LINE);
        let clip = dl.clip(on.min, on.max);

        let mut left = x + space::EDGE;
        let mut end = right - space::EDGE;
        if let Some(ink) = self.dot.filter(|_| end - left >= DOT) {
            let centre = [end - DOT * 0.5, (y + bottom) * 0.5];
            let ink = theme::faded(if lit { t::ON_SELECTED } else { ink }, bright);
            dl.add_circle(centre, DOT * 0.5, theme::ink(ink)).filled(true).build();
            end -= DOT + space::WORD;
        }
        if end - left >= PICTURE[0] + space::WORD + size::ICON {
            self.picture(ui, &dl, [left, mid(y, MOMENT, PICTURE[1])], bright);
            left += PICTURE[0] + space::WORD;
        }
        let room = (end - left).max(0.0);
        let [title, caption] = super::layout::Area::new([left, y], [room, MOMENT]).two_lines();
        let ink = theme::faded(if lit { t::ON_SELECTED } else { t::TEXT }, bright);
        text(ui, &dl, left, title.corners().0[1], title.height(), room, ink, self.tip.name);
        let ink = theme::faded(if lit { t::ON_SELECTED_NOTE } else { t::DIM }, bright);
        let _small = super::words::push_caption(ui);
        text(ui, &dl, left, caption.corners().0[1], caption.height(), room, ink, self.note);
        super::audit::record_shown(super::audit::Kind::Readout, self.id, self.tip.name);
        drop(clip);
        on.ring(ui, &dl, lit);
        on
    }

    fn picture(&self, ui: &Ui, dl: &Paint, a: [f32; 2], bright: f32) {
        let b = [a[0] + PICTURE[0], a[1] + PICTURE[1]];
        fill(dl, a, b, t::WELL);
        let Some((picture, own)) = self.picture else {
            let centre = [mid(a[0], PICTURE[0], PICTURE_ICON), mid(a[1], PICTURE[1], PICTURE_ICON)];
            icon::draw_at(ui, self.icon, centre, PICTURE_ICON, 0.7 * bright);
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
    head_words(ui, &dl, [x, y], width, words, count);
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
    icon::draw(ui, arrow, [x, mid(y, HEAD, size::ICON)]);
    head_words(ui, &dl, [x, y], width, words, count);
    on.ring(ui, &dl, false);
    on.clicked || on.key(ui, Key::Enter)
}

fn head_words(ui: &Ui, dl: &Paint, [x, y]: [f32; 2], width: f32, words: &str, count: usize) {
    let count = count.to_string();
    let grid = RowGrid::new(ui, x, width, 0, 0.0);
    super::audit::row(ui, words, grid, y, HEAD);
    let fit = grid.fit(ui, words, &count);
    {
        let _bold = super::words::push_bold(ui);
        text(ui, dl, grid.name, y, HEAD, fit.room, t::TEXT, words);
    }
    text(ui, dl, fit.x, y, HEAD, fit.width, t::DIM, fit.value);
}

/// The hours of a sitting, over its entries.
pub(crate) fn sitting(ui: &Ui, words: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let _small = crate::ui::kit::words::push_caption(ui);
    let grid = RowGrid::new(ui, x, width, 1, 0.0);
    text(ui, &theme::paint(), grid.name, y, SITTING, grid.value - grid.name, t::DIM, words);
    end_at(ui, [x, y + SITTING]);
}

/// A diamond, `r` from its middle to its corners.
pub(super) fn diamond(dl: &Paint, [x, y]: [f32; 2], r: f32, ink: [f32; 4]) {
    dl.add_poly(&[[x, y - r], [x + r, y], [x, y + r], [x - r, y]], theme::ink(ink));
}

/// A moment with a name, between the entries before and after it.
pub(crate) fn point(ui: &Ui, id: &str, tip: &Tip<'_>, time: &str, selected: bool, active: bool, width: f32) -> Touch {
    let words = format!("Save point: {}", tip.name);
    let note = format!("{} · {time}", tip.note);
    let on = tight(ui, || touch(ui, &label(&words, id), [width, POINT], &tip.note(&note).key(Bound::Focused("Return"))));
    let dl = theme::paint();
    let lit = selected && active;
    fill(&dl, on.min, on.max, face(&on, selected, lit));
    let y = on.min[1];
    let middle = (y + POINT * 0.5).floor();
    let clip = dl.clip(on.min, on.max);
    let left = on.min[0] + space::EDGE;
    let right = on.max[0] - space::EDGE;
    diamond(&dl, [left + DOT * 0.5, middle], POINT_RADIUS, theme::on_select(lit, t::GOLD));

    let x = left + DOT + space::WORD;
    let time_w = ui.calc_text_size(time)[0].ceil();
    let time_fits = right - x >= time_w + space::WORD + size::ICON;
    let rule_end = if time_fits { right - time_w - space::WORD } else { right };
    let used = {
        let _bold = super::words::push_bold(ui);
        text(ui, &dl, x, y, POINT, rule_end - x, theme::on_select(lit, t::TEXT), tip.name)
    };
    let rule_start = x + used + space::WORD;
    if rule_end > rule_start {
        fill(&dl, [rule_start, middle], [rule_end, middle + 1.0], theme::faded(t::GOLD, 0.35));
    }
    if time_fits {
        text(ui, &dl, right - time_w, y, POINT, time_w, if lit { t::ON_SELECTED_NOTE } else { t::DIM }, time);
    }
    super::audit::record_shown(super::audit::Kind::Readout, id, tip.name);
    drop(clip);
    on.ring(ui, &dl, lit);
    on
}
