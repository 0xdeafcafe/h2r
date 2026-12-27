//! What the Start Page lists: commands as links, guides, what waits for an
//! answer, what is under way, sources with the one thing to do about each,
//! and numbered steps.

use dear_imgui_rs::Ui;

use super::button::{Button, Tone, Tool};
use super::icon::{self, Icon};
use super::row::{Column, cell};
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, label, line, mid, text, tight, touch};
use crate::theme;

/// A row of [`Link`]s, and one with a line under it.
pub(crate) const LINK: f32 = 24.0;
pub(crate) const GUIDE: f32 = 44.0;

/// A command, a document or a guide, as an icon and a link.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Link<'a> {
    pub id: &'a str,
    pub icon: Icon,
    /// Its words, what it does, and its keys, which stand at its right.
    pub tip: Tip<'a>,
    /// A dim line under the words; "" for none.
    pub line: &'a str,
    pub off: Option<&'a str>,
}

impl<'a> Link<'a> {
    pub(crate) fn new(id: &'a str, icon: Icon, tip: Tip<'a>) -> Self {
        Self { id, icon, tip, line: "", off: None }
    }

    pub(crate) fn line(mut self, line: &'a str) -> Self {
        self.line = line;
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    /// Draw it across `width`. Whether it was pressed.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> bool {
        let _off = theme::off(ui, self.off);
        let h = if self.line.is_empty() { LINK } else { GUIDE };
        let on = tight(ui, || touch(ui, &label(self.tip.name, self.id), [width, h], &self.tip));
        let dl = theme::paint();
        let y = on.min[1] + if self.line.is_empty() { 0.0 } else { 2.0 };
        icon::draw(ui, self.icon, [on.min[0], mid(y, LINK, size::ICON)]);
        let x = on.min[0] + size::ICON + space::WORD;
        let chord = self.tip.key.chord();
        let chord_w = ui.calc_text_size(&chord)[0];
        let ink = on.ease(t::LINK, t::ACCENT_HOVER, t::ACCENT_PRESS);
        let room = on.max[0] - x - if chord.is_empty() { 0.0 } else { chord_w + space::WORD };
        let w = text(ui, &dl, x, y, LINK, room, ink, self.tip.name);
        if on.hovered {
            fill(&dl, [x, y + LINK - 5.0], [x + w, y + LINK - 4.0], ink);
        }
        text(ui, &dl, on.max[0] - chord_w, y, LINK, chord_w + 1.0, t::DIM, &chord);
        text(ui, &dl, x, y + LINK - 5.0, size::ROW, on.max[0] - x, t::DIM, self.line);
        on.ring(ui, &dl, false);
        on.clicked
    }
}

/// One thing that waits for an answer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Want<'a> {
    pub id: &'a str,
    pub icon: Icon,
    pub words: &'a str,
    /// Where it is, or since when; "" for none.
    pub note: &'a str,
    /// The one thing to do about it: its word and what it does.
    pub act: (&'a str, &'a str),
    /// The other answer, when there are two.
    pub other: Option<(&'a str, &'a str)>,
    /// Why neither can be pressed now.
    pub off: Option<&'a str>,
}

/// Which answer of a [`Want`] was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Act,
    Other,
}

/// A line of a [`Want`]'s words.
const LINE: f32 = 16.0;

/// What waits for an answer, in one box across `width`: a row each, with
/// its button at the right, or two of them under its words. The buttons'
/// ids are `{id}` and `{id}-other`.
pub(crate) fn wants(ui: &Ui, rows: &[Want<'_>], width: f32) -> Option<(usize, Answer)> {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    // The box goes behind rows it does not know the height of yet.
    let heights: Vec<(Vec<String>, f32)> = rows
        .iter()
        .map(|want| {
            let lines = theme::wrap_lines(ui, want.words, words_room(ui, want, width));
            let words = lines.len() as f32 * LINE + if want.note.is_empty() { 0.0 } else { LINE };
            let buttons = if want.other.is_some() { size::BUTTON + space::ICON } else { 0.0 };
            (lines, (words + buttons).max(size::BUTTON) + 2.0 * space::EDGE)
        })
        .collect();
    let tall: f32 = heights.iter().map(|(_, h)| h).sum();
    let end = [x + width, y + tall];
    fill(&dl, [x, y], end, t::PANE);
    let mut hit = None;
    let mut top = y;
    for (n, (want, (lines, h))) in rows.iter().zip(&heights).enumerate() {
        if n > 0 {
            fill(&dl, [x + 1.0, top], [x + width - 1.0, top + 1.0], t::ROW_LINE);
        }
        icon::draw(ui, want.icon, [x + space::EDGE, top + space::EDGE]);
        let left = x + space::EDGE + size::ICON + space::WORD;
        let room = words_room(ui, want, width);
        let mut at = top + space::EDGE;
        for words in lines {
            text(ui, &dl, left, at, LINE, room, t::TEXT, words);
            at += LINE;
        }
        if !want.note.is_empty() {
            text(ui, &dl, left, at, LINE, room, t::DIM, want.note);
            at += LINE;
        }
        let act = Button::new(want.id, want.act.0, want.act.1).off(want.off);
        let place = if want.other.is_some() { [left, at + space::ICON] } else { [end[0] - space::EDGE - act.natural(ui), top + space::EDGE] };
        ui.set_cursor_screen_pos(place);
        if act.show(ui) {
            hit = Some((n, Answer::Act));
        }
        if let Some((words, does)) = want.other {
            ui.set_cursor_screen_pos([place[0] + act.natural(ui) + space::WORD, place[1]]);
            if Button::new(&format!("{}-other", want.id), words, does).off(want.off).show(ui) {
                hit = Some((n, Answer::Other));
            }
        }
        top += h;
    }
    line(&dl, [x, y], end, t::LINE);
    end_at(ui, [x, end[1]]);
    hit
}

fn words_room(ui: &Ui, want: &Want<'_>, width: f32) -> f32 {
    let lead = space::EDGE + size::ICON + space::WORD + space::EDGE;
    let button = if want.other.is_some() { 0.0 } else { Button::new(want.id, want.act.0, want.act.1).natural(ui) + space::WORD };
    (width - lead - button).max(60.0)
}

/// Something under way: its words, how far it is at the right, and a bar.
/// With `stops` it has a cross, which says what stopping does. Whether it
/// was pressed.
pub(crate) fn work(ui: &Ui, id: &str, words: &str, amount: &str, done: Option<f32>, stops: Option<&str>, width: f32) -> bool {
    const BAR: f32 = 4.0;
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    icon::draw(ui, Icon::Refresh, [x, mid(y, LINK, size::ICON)]);
    let mut end = x + width;
    let mut stopped = false;
    if let Some(does) = stops {
        end -= size::BUTTON;
        ui.set_cursor_screen_pos([end, mid(y, LINK, size::BUTTON)]);
        stopped = Tool::new(id, Icon::Close, "Stop", does).side(size::BUTTON).show(ui);
        end -= space::ICON;
    }
    let amount_w = ui.calc_text_size(amount)[0];
    text(ui, &dl, end - amount_w, y, LINK, amount_w + 1.0, t::DIM, amount);
    let left = x + size::ICON + space::WORD;
    text(ui, &dl, left, y, LINK, end - amount_w - space::WORD - left, t::TEXT, words);
    ui.set_cursor_screen_pos([x, y + LINK + 2.0]);
    super::feedback::progress_of(ui, width, BAR, done);
    end_at(ui, [x, y + LINK + 2.0 + BAR + space::WORD]);
    stopped
}

/// The head over [`source`]s. They come in the order they were found, so
/// nothing in it can be pressed.
pub(crate) fn sources_head(ui: &Ui, columns: &[Column<'_>]) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    let dl = theme::paint();
    fill(&dl, [x, y], [x + w, y + size::BAND], t::WINDOW);
    for (c, (cx, cw)) in columns.iter().zip(super::row::columns_at(columns, w)) {
        cell(ui, c, [x + cx, y], cw, size::BAND, t::LABEL, c.title);
        fill(&dl, [x + cx + cw - 1.0, y + 3.0], [x + cx + cw, y + size::BAND - 3.0], t::LINE);
    }
    fill(&dl, [x, y + size::BAND - 1.0], [x + w, y + size::BAND], t::LINE);
    end_at(ui, [x, y + size::BAND]);
}

/// A row of a table of sources: an icon for how it stands, a cell for each
/// of `columns`, and in the last the one thing to do about it as a link.
/// Whether that was pressed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn source(ui: &Ui, id: &str, icon: Icon, columns: &[Column<'_>], cells: &[&str], act: &str, does: &str, off: Option<&str>) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    let places = super::row::columns_at(columns, w);
    let mut hit = false;
    for (n, (c, (cx, cw))) in columns.iter().zip(&places).enumerate() {
        if n == 0 {
            icon::draw(ui, icon, [x + mid(0.0, *cw, size::ICON), mid(y, size::ROW, size::ICON)]);
        } else if n + 1 < columns.len() {
            let ink = if n == 1 { t::TEXT } else { t::LABEL };
            cell(ui, c, [x + cx, y], *cw, size::ROW, ink, cells.get(n - 1).copied().unwrap_or(""));
        } else if !act.is_empty() {
            ui.set_cursor_screen_pos([x + cx + space::FIELD, y]);
            hit = Button::new(id, act, does).tone(Tone::Link).off(off).show(ui);
        }
    }
    end_at(ui, [x, y + size::ROW]);
    hit
}

/// What happens next, in order: a number and a sentence each.
pub(crate) fn steps(ui: &Ui, steps: &[&str], width: f32) {
    let [x, mut y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let lead = size::ICON + space::WORD;
    for (n, words) in steps.iter().enumerate() {
        text(ui, &dl, x, y, LINK, lead, t::DIM, &(n + 1).to_string());
        let lines = theme::wrap_lines(ui, words, width - lead);
        for (row, line) in lines.iter().enumerate() {
            text(ui, &dl, x + lead, y + row as f32 * LINE, LINK, width - lead, t::TEXT, line);
        }
        y += LINK + (lines.len().max(1) - 1) as f32 * LINE;
    }
    end_at(ui, [x, y]);
}
