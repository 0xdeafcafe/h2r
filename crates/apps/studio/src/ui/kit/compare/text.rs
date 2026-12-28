//! A text before and after: its lines beside each other, or in one column
//! with what went over what came. A long run of lines that are the same is
//! folded into one row that opens it.

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use crate::theme;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::touch::{end_at, fill, label, scroll, text, tight, touch};

/// How tall a line is, and the room of its number.
const LINE: f32 = 18.0;
const NUMBER: f32 = 40.0;
const MARK: f32 = 16.0;
/// The lines kept in sight round a change, and the fewest that are folded.
const ROUND: usize = 3;
const FOLDS: usize = 4;
/// How strong the ground of a line that went or came is.
const TINT: f32 = 0.16;

/// One row of both: its number and its words before and after. A line that
/// did not change has both, with the same words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pair<'a> {
    pub was: Option<(usize, &'a str)>,
    pub is: Option<(usize, &'a str)>,
}

impl Pair<'_> {
    fn same(&self) -> bool {
        matches!((self.was, self.is), (Some((_, a)), Some((_, b))) if a == b)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Line(usize),
    /// So many from this one on, folded.
    Fold(usize, usize),
}

/// The rows of `pairs`, where the folds in `open` are not folded.
fn rows(pairs: &[Pair<'_>], open: &BTreeSet<usize>) -> Vec<Row> {
    let mut out = Vec::new();
    let mut n = 0;
    while n < pairs.len() {
        if !pairs[n].same() {
            out.push(Row::Line(n));
            n += 1;
            continue;
        }
        let end = pairs[n..].iter().position(|p| !p.same()).map_or(pairs.len(), |len| n + len);
        // Round a change, not at the ends of the text.
        let from = if n == 0 { 0 } else { (n + ROUND).min(end) };
        let to = if end == pairs.len() { end } else { end.saturating_sub(ROUND).max(from) };
        if to - from >= FOLDS && !open.contains(&from) {
            out.extend((n..from).map(Row::Line));
            out.push(Row::Fold(from, to - from));
            out.extend((to..end).map(Row::Line));
        } else {
            out.extend((n..end).map(Row::Line));
        }
        n = end;
    }
    out
}

/// Draw it over `room`, in two columns named `names` or in one. `open` are
/// the folds that were opened.
pub(crate) fn lines(ui: &Ui, id: &str, names: [&str; 2], pairs: &[Pair<'_>], beside: bool, open: &mut BTreeSet<usize>, room: [f32; 2]) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + room[0], y + room[1]], t::WELL);
    let head = if beside { LINE + space::ICON } else { 0.0 };
    if beside {
        fill(&dl, [x, y], [x + room[0], y + head], t::WINDOW);
        for (n, name) in names.into_iter().enumerate() {
            text(ui, &dl, x + space::EDGE + n as f32 * room[0] * 0.5, y, head, room[0] * 0.5 - space::EDGE, t::LABEL, name);
        }
    }
    ui.set_cursor_screen_pos([x, y + head]);
    scroll(ui, &format!("##{id}"), [room[0], room[1] - head], || {
        let [x, y] = ui.cursor_screen_pos();
        let wide = ui.content_region_avail()[0];
        let seen = [ui.window_pos()[1] - LINE, ui.window_pos()[1] + ui.window_size()[1]];
        let _mono = crate::ui::kit::words::push_code(ui);
        let mut at = y;
        for row in rows(pairs, open) {
            let sight = (seen[0]..=seen[1]).contains(&at);
            match row {
                Row::Line(n) if beside => {
                    if sight {
                        pair(ui, &pairs[n], [x, at], wide);
                    }
                    at += LINE;
                }
                Row::Line(n) => {
                    let p = &pairs[n];
                    let two = [(p.was.filter(|_| !p.same()), t::ERROR, "\u{2212}"), (p.is, if p.same() { theme::FLAT_BUTTON } else { t::OK }, if p.same() { "" } else { "+" })];
                    for (side, ink, mark) in two {
                        let Some(side) = side else { continue };
                        if (seen[0]..=seen[1]).contains(&at) {
                            one(ui, side, [x, at], wide, ink, mark);
                        }
                        at += LINE;
                    }
                }
                Row::Fold(from, count) => {
                    ui.set_cursor_screen_pos([x, at]);
                    if fold(ui, id, from, count, wide) {
                        open.insert(from);
                    }
                    at += LINE;
                }
            }
        }
        end_at(ui, [x, at]);
    });
    end_at(ui, [x, y + room[1]]);
}

/// A line in each of two columns.
fn pair(ui: &Ui, p: &Pair<'_>, [x, y]: [f32; 2], wide: f32) {
    let half = (wide * 0.5).floor();
    let changed = !p.same();
    for (n, side) in [p.was, p.is].into_iter().enumerate() {
        let left = x + n as f32 * half;
        match side {
            Some(side) => one(ui, side, [left, y], half - 1.0, if changed { [t::ERROR, t::OK][n] } else { theme::FLAT_BUTTON }, if changed { ["\u{2212}", "+"][n] } else { "" }),
            None => fill(&theme::paint(), [left, y], [left + half - 1.0, y + LINE], t::SHADE),
        }
    }
    fill(&theme::paint(), [x + half - 1.0, y], [x + half, y + LINE], t::LINE);
}

/// One line on a ground of `ink`, with its number.
fn one(ui: &Ui, (number, words): (usize, &str), [x, y]: [f32; 2], wide: f32, ink: [f32; 4], mark: &str) {
    let dl = theme::paint();
    let changed = ink[3] > 0.0;
    fill(&dl, [x, y], [x + wide, y + LINE], theme::faded(ink, if changed { TINT } else { 0.0 }));
    let number = number.to_string();
    let w = ui.calc_text_size(&number)[0];
    text(ui, &dl, x + NUMBER - space::EDGE - w, y, LINE, w + 1.0, t::DIM, &number);
    text(ui, &dl, x + NUMBER, y, LINE, MARK, ink, mark);
    let words = words.replace('\t', "    ");
    text(ui, &dl, x + NUMBER + MARK, y, LINE, wide - NUMBER - MARK, if changed { t::TEXT } else { t::LABEL }, &words);
}

/// The lines that are the same, in one row. Whether it was opened.
fn fold(ui: &Ui, id: &str, from: usize, count: usize, wide: f32) -> bool {
    let words = format!("{count} lines the same");
    let on = tight(ui, || touch(ui, &label(&words, &format!("{id}-fold-{from}")), [wide, LINE], &Tip::new(&words, "Shows them").key(Bound::Focused("Return"))));
    let dl = theme::paint();
    fill(&dl, on.min, on.max, on.ease(t::WINDOW, t::BUTTON, t::BUTTON_PRESS));
    let _small = crate::ui::kit::words::push_caption(ui);
    text(ui, &dl, on.min[0] + NUMBER + MARK, on.min[1], LINE, wide, on.ease(t::DIM, t::ACCENT_HOVER, t::LINK), &words);
    on.ring(ui, &dl, false);
    on.clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_run_that_is_the_same_is_folded_until_it_is_opened() {
        let same = |n| Pair { was: Some((n, "a")), is: Some((n, "a")) };
        let mut pairs: Vec<Pair<'_>> = (0..20).map(same).collect();
        pairs[2] = Pair { was: Some((2, "a")), is: Some((2, "b")) };
        let folded = rows(&pairs, &BTreeSet::new());
        let lines: Vec<Row> = (0..6).map(Row::Line).collect();
        assert_eq!(folded[..6], lines[..], "two before the change are too few to fold");
        assert_eq!(folded[6..], [Row::Fold(6, 14)]);
        assert_eq!(rows(&pairs, &BTreeSet::from([6])).len(), 20);
    }
}
