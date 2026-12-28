//! Small drawings of what a few numbers come to: lines over a scale, or a
//! bar for each of a handful of things. They only show: what they are drawn
//! from is edited beside them. A plot that is read and picked is
//! [`super::plot`].

use dear_imgui_rs::Ui;

use super::plot::{Canvas, Stroke};
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, label, line, text, touch};
use crate::theme::{self, Paint};

/// The room of the numbers at the left and under it.
const VALUES: f32 = 26.0;
const FOOT: f32 = 16.0;
const THICK: f32 = 1.6;
/// A dash and what follows it.
const DASH: f32 = 4.0;
/// What a bar leaves of its share of the width.
const APART: f32 = 12.0;

/// One line of a [`Graph`], in the scale's own numbers.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line<'a> {
    pub points: &'a [[f32; 2]],
    pub ink: [f32; 4],
    /// What it was, under what it is.
    pub dashed: bool,
    /// Its name, and where it stands.
    pub name: Option<(&'a str, [f32; 2])>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Graph<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub lines: &'a [Line<'a>],
    /// How far the scale goes, across and up.
    pub reach: [f32; 2],
    /// The unit of the first number across: `s`.
    pub unit: &'a str,
}

/// Up to five round steps from 0 to no more than `most`.
pub(crate) fn steps(most: f32) -> Vec<f32> {
    if !most.is_finite() || most <= 0.0 {
        return vec![0.0];
    }
    let whole = 10_f32.powf((most / 4.0).log10().floor());
    let step = [1.0, 2.0, 2.5, 3.0, 5.0, 10.0].into_iter().map(|n| n * whole).find(|step| most / step <= 4.5).unwrap_or(most);
    let count = (most / step + 0.001).floor() as usize;
    (0..=count).map(|n| n as f32 * step).collect()
}

/// A number of a scale: no more places than it needs.
pub(crate) fn short(v: f32) -> String {
    let words = format!("{v:.2}");
    words.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn dashes(dl: &Paint, points: &[[f32; 2]], ink: [f32; 4]) {
    for pair in points.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let long = (b[0] - a[0]).hypot(b[1] - a[1]);
        let mut at = 0.0;
        while at < long {
            let to = (at + DASH).min(long);
            let on = |d: f32| [a[0] + (b[0] - a[0]) * d / long, a[1] + (b[1] - a[1]) * d / long];
            Stroke::Joined.draw(dl, &[on(at), on(to)], ink, 1.0);
            at += 2.0 * DASH;
        }
    }
}

/// What a drawing is of, and what it says, over it.
pub(crate) fn head(ui: &Ui, width: f32, title: &str, note: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let w = ui.calc_text_size(title)[0].ceil();
    text(ui, &dl, x, y, size::ROW, width, t::TEXT, title);
    let room = (width - w - space::WORD).max(0.0);
    let shown = super::words::fit(ui, note, room);
    let note_w = ui.calc_text_size(&shown)[0].ceil();
    text(ui, &dl, x + width - note_w, y, size::ROW, note_w + 1.0, t::DIM, &shown);
    end_at(ui, [x, y + size::ROW]);
}

impl Graph<'_> {
    pub(crate) fn show(&self, ui: &Ui, size: [f32; 2]) {
        let on = touch(ui, &label(self.tip.name, self.id), size, &self.tip);
        let dl = theme::paint();
        let canvas = Canvas { origin: [on.min[0] + VALUES, on.min[1]], size: [(size[0] - VALUES).max(1.0), (size[1] - FOOT).max(1.0)] };
        let end = [canvas.origin[0] + canvas.size[0], canvas.origin[1] + canvas.size[1]];
        fill(&dl, canvas.origin, end, t::FIELD);
        let reach = self.reach.map(|r| if r > 0.0 { r } else { 1.0 });
        let at = |[x, y]: [f32; 2]| canvas.point([x / reach[0], y / reach[1]]);
        let tall = ui.text_line_height();
        for v in steps(self.reach[1]).into_iter().skip(1) {
            let y = at([0.0, v])[1].round();
            fill(&dl, [canvas.origin[0], y], [end[0], y + 1.0], t::LINE);
            let words = short(v);
            let w = ui.calc_text_size(&words)[0].ceil();
            text(ui, &dl, canvas.origin[0] - w - space::FIELD, y - tall * 0.5, tall, w + 1.0, t::DIM, &words);
        }
        for (n, v) in steps(self.reach[0]).into_iter().enumerate() {
            let x = at([v, 0.0])[0].round();
            if n > 0 {
                fill(&dl, [x, canvas.origin[1]], [x + 1.0, end[1]], t::LINE);
            }
            let words = if n == 0 && !self.unit.is_empty() { format!("0 {}", self.unit) } else { short(v) };
            let w = ui.calc_text_size(&words)[0].ceil();
            let left = (x - w * 0.5).clamp(on.min[0], (on.max[0] - w).max(on.min[0]));
            text(ui, &dl, left, end[1] + 1.0, FOOT, w + 1.0, t::DIM, &words);
        }
        line(&dl, canvas.origin, end, t::FIELD_LINE);
        let _clip = dl.clip(canvas.origin, end);
        for one in self.lines {
            let points: Vec<[f32; 2]> = one.points.iter().map(|p| at(*p)).collect();
            if one.dashed {
                dashes(&dl, &points, one.ink);
            } else {
                Stroke::Joined.draw(&dl, &points, one.ink, THICK);
            }
            if let Some((name, place)) = one.name {
                let [x, y] = at(place);
                let w = ui.calc_text_size(name)[0].ceil();
                let left = x.clamp(canvas.origin[0] + space::FIELD, (end[0] - w - space::FIELD).max(canvas.origin[0]));
                text(ui, &dl, left, y.clamp(canvas.origin[1], end[1] - tall), tall, w + 1.0, one.ink, name);
            }
        }
        on.ring(ui, &dl, false);
    }
}

/// One of the bars of [`Bars`].
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Bar<'a> {
    pub name: &'a str,
    pub value: f32,
    /// What the number says.
    pub words: &'a str,
    /// What it was, where that is something else, and its words.
    pub was: Option<(f32, &'a str)>,
}

/// A bar for each of a few things, beside each other.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bars<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub bars: &'a [Bar<'a>],
}

impl Bars<'_> {
    pub(crate) fn show(&self, ui: &Ui, size: [f32; 2]) {
        let on = touch(ui, &label(self.tip.name, self.id), size, &self.tip);
        let dl = theme::paint();
        let most = self.bars.iter().flat_map(|b| [b.value, b.was.map_or(0.0, |w| w.0)]).fold(0.0, f32::max);
        let (top, foot) = (on.min[1] + FOOT, on.max[1] - FOOT);
        let share = size[0] / self.bars.len().max(1) as f32;
        let level = |v: f32| foot - if most > 0.0 { ((foot - top) * v / most).round() } else { 0.0 };
        for (n, bar) in self.bars.iter().enumerate() {
            let (left, right) = (on.min[0] + share * n as f32 + APART * 0.5, on.min[0] + share * (n + 1) as f32 - APART * 0.5);
            let y = level(bar.value).min(foot - 1.0);
            fill(&dl, [left, y], [right, foot], if bar.was.is_some() { t::LIMIT_WARN } else { t::VALUE });
            let middle = |words: &str, y: f32, ink: [f32; 4]| {
                let w = ui.calc_text_size(words)[0].ceil();
                text(ui, &dl, ((left + right - w) * 0.5).round(), y, FOOT, w + 1.0, ink, words);
            };
            middle(bar.words, y - FOOT, t::TEXT);
            middle(bar.name, foot, t::DIM);
            if let Some((was, words)) = bar.was {
                let y = level(was);
                dashes(&dl, &[[left, y], [right, y]], t::GOLD);
                middle(words, y, t::GOLD);
            }
        }
        fill(&dl, [on.min[0], foot], [on.max[0], foot + 1.0], t::LINE);
        on.ring(ui, &dl, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_has_a_few_round_steps() {
        assert_eq!(steps(12.0), [0.0, 3.0, 6.0, 9.0, 12.0]);
        assert_eq!(steps(1.5), [0.0, 0.5, 1.0, 1.5]);
        assert_eq!(steps(0.0), [0.0]);
        for most in [0.3, 1.14, 7.0, 70.0, 125.0, 9_000.0] {
            let steps = steps(most);
            assert!((3..=5).contains(&steps.len()), "{most}: {steps:?}");
            assert!(*steps.last().unwrap() <= most * 1.001);
        }
    }

    #[test]
    fn a_number_of_a_scale_has_no_empty_places() {
        assert_eq!([0.0, 0.5, 2.5, 100.0].map(short), ["0", "0.5", "2.5", "100"]);
    }
}
