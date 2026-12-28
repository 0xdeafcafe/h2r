//! A strip of bars, one a frame, with named lines across it: frame times
//! and what else is measured once a frame or a reading. A screen gives it the values and
//! keeps which is picked. The newest is at the right; with more of them
//! than there is room for, each bar is the longest of those it stands for.

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::tips::{Bound, Tip};
use super::tokens::{self as t, space};
use super::touch::{Touch, fill, line, text, touch};
use crate::theme;

/// The least a bar is wide, with the point between two.
const LEAST: f32 = 2.0;
/// The most a bar is wide.
const MOST: f32 = 8.0;
/// A bar that goes past the top ends in this much of [`t::ERROR`].
const CAP: f32 = 3.0;
/// How tall a line's words are.
const WORDS: f32 = 14.0;

/// One value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Bar {
    /// Its number, unlike any other's of the strip.
    pub id: u64,
    pub value: f32,
    /// It stands out for a reason of the screen's: a hitch.
    pub marked: bool,
    /// Something is missing between the one before and this.
    pub gap: bool,
}

/// A line across the strip. A bar past the first of them is gold.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rule<'a> {
    pub at: f32,
    pub name: &'a str,
}

pub(crate) struct Chart<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub does: &'a str,
    pub bars: &'a [Bar],
    pub rules: &'a [Rule<'a>],
    /// The value at the top. A bar past it is cut and capped in red.
    pub top: f32,
    pub colour: [f32; 4],
    /// Whether a bar can be picked. One that cannot says so in `does`.
    pub picks: bool,
}

/// What was done to a [`Chart`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ChartHit {
    /// This bar was picked.
    pub picked: Option<u64>,
    pub menu: bool,
    pub at: Touch,
}

/// The bars as they are drawn: each is the longest of `each` values.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    each: usize,
    /// From one bar's left edge to the next's.
    wide: f32,
    /// Bars drawn.
    drawn: usize,
}

impl Fit {
    fn new(values: usize, room: f32) -> Fit {
        let fits = ((room / LEAST).floor() as usize).max(1);
        let each = values.div_ceil(fits).max(1);
        let drawn = values.div_ceil(each);
        let wide = (room / drawn.max(1) as f32).clamp(LEAST, MOST);
        Fit { each, wide: if wide >= LEAST + 1.0 { wide.floor() } else { wide }, drawn }
    }

    /// The left edge of drawn bar `n`: the last ends at `right`.
    fn x(&self, n: usize, right: f32) -> f32 {
        right - (self.drawn - n) as f32 * self.wide
    }

    /// The drawn bar at `x`.
    fn at(&self, x: f32, right: f32) -> Option<usize> {
        let back = (right - x) / self.wide;
        (back > 0.0 && back <= self.drawn as f32).then(|| self.drawn - back.ceil() as usize)
    }
}

/// The value the drawn bar `n` stands for: the longest, and marked if any is.
fn longest(bars: &[Bar], fit: &Fit, n: usize) -> Option<Bar> {
    let from = n.checked_mul(fit.each)?;
    let of = bars.get(from..)?;
    let of = &of[..fit.each.min(of.len())];
    let first = *of.first()?;
    let top = of.iter().copied().filter(|b| b.value.is_finite()).max_by(|a, b| a.value.total_cmp(&b.value)).unwrap_or(first);
    Some(Bar { marked: of.iter().any(|b| b.marked), gap: of.iter().any(|b| b.gap), ..top })
}

impl Chart<'_> {
    /// A time label at the picked bar. Uses the same grouping as the strip.
    pub(crate) fn picked_time(&self, ui: &Ui, hit: &ChartHit, picked: Option<u64>) {
        let Some(n) = picked.and_then(|id| self.bars.iter().position(|b| b.id == id)) else { return };
        let [left, y] = hit.at.min;
        let right = hit.at.max[0];
        let fit = Fit::new(self.bars.len(), right - left - 2.0);
        let x = fit.x(n / fit.each, right - 1.0);
        let b = self.bars[n];
        let words = format!("{} · {:.2} ms", b.id, b.value);
        let w = ui.calc_text_size(&words)[0].ceil() + 2.0 * space::ICON;
        if w > right - left { return }
        let start = if x + fit.wide + w + space::ICON < right { x + fit.wide + space::ICON } else { (x - w - space::ICON).max(left) };
        let dl = theme::paint();
        let top = y + space::ICON;
        let h = super::tokens::size::row();
        fill(&dl, [start, top], [start + w, top + h], t::SELECTED);
        text(ui, &dl, start + space::ICON, top, h, w, t::ON_SELECTED, &words);
    }

    /// Draw it `size` big, of times in ms. `picked` is the bar picked.
    pub(crate) fn show(&self, ui: &Ui, size: [f32; 2], picked: Option<u64>) -> ChartHit {
        self.show_in(ui, size, picked, "ms")
    }

    /// [`Self::show`], of values in `unit`.
    pub(crate) fn show_in(&self, ui: &Ui, size: [f32; 2], picked: Option<u64>, unit: &str) -> ChartHit {
        self.trace(ui, size, picked, unit, false)
    }

    /// The same time scale, selection and keyboard behaviour as the bars.
    /// A non-finite value leaves a hole in both the line and its fill.
    pub(crate) fn trend(&self, ui: &Ui, size: [f32; 2], picked: Option<u64>, unit: &str) -> ChartHit {
        self.trace(ui, size, picked, unit, true)
    }

    fn trace(&self, ui: &Ui, size: [f32; 2], picked: Option<u64>, unit: &str, trend: bool) -> ChartHit {
        let [x, y] = ui.cursor_screen_pos();
        let right = x + size[0] - 1.0;
        let fit = Fit::new(self.bars.len(), size[0] - 2.0);
        let mouse = ui.io().mouse_pos()[0];
        let under = fit.at(mouse, right).and_then(|n| longest(self.bars, &fit, n));
        let said = under.map(|b| said(&b, &fit, unit)).unwrap_or_default();
        let mut tip = Tip::new(self.name, self.does).note(&said);
        if self.picks {
            tip = tip.key(Bound::Focused("Left, Right"));
        }
        let on = touch(ui, &format!("##{}", self.id), size, &tip);
        let mut hit = ChartHit { menu: on.asks_menu(ui), at: on, ..ChartHit::default() };
        if self.picks && crate::ui::kit::touch::posed().is_none() {
            if on.held && ui.is_mouse_down(MouseButton::Left) {
                hit.picked = under.map(|b| b.id).filter(|id| Some(*id) != picked);
            }
            for (key, by) in [(Key::LeftArrow, Step::By(-1)), (Key::RightArrow, Step::By(1)), (Key::Home, Step::First), (Key::End, Step::Last)] {
                if on.key(ui, key) {
                    hit.picked = stepped(self.bars, picked, by);
                }
            }
        }
        self.paint(ui, &fit, [x, y], [x + size[0], y + size[1]], picked, under.filter(|_| on.hovered), trend);
        on.ring(ui, &theme::paint(), false);
        hit
    }

    fn paint(&self, ui: &Ui, fit: &Fit, a: [f32; 2], b: [f32; 2], picked: Option<u64>, under: Option<Bar>, trend: bool) {
        let dl = theme::paint();
        fill(&dl, a, b, t::WELL);
        let (top, foot) = (a[1] + 1.0, b[1] - 1.0);
        let high = foot - top;
        let up = |v: f32| foot - (v / self.top.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0) * high;
        let mut points = Vec::new();
        for n in 0..fit.drawn {
            let Some(bar) = longest(self.bars, fit, n) else { continue };
            let left = fit.x(n, b[0] - 1.0);
            let end = left + (fit.wide - if fit.wide > LEAST { 1.0 } else { 0.0 });
            if bar.gap {
                fill(&dl, [left, top], [end, foot], t::SHADE);
            }
            if !bar.value.is_finite() {
                points.push([f32::NAN; 2]);
                continue;
            }
            if trend {
                let x = left + fit.wide * 0.5;
                points.push([x, up(bar.value)]);
                fill(&dl, [left, up(bar.value)], [left + fit.wide, foot], theme::faded(self.colour, 0.22));
                fill(&dl, [x - 0.75, up(bar.value)], [x + 0.75, up(bar.value) + 1.0], self.colour);
                continue;
            }
            let ink = match self.rules.first() {
                _ if bar.marked => t::ERROR,
                Some(rule) if bar.value > rule.at => t::GOLD,
                _ => self.colour,
            };
            let lit = under.is_some_and(|u| u.id == bar.id);
            fill(&dl, [left, up(bar.value).min(foot - 1.0)], [end, foot], if lit { t::ON_SELECTED } else { ink });
            if bar.value > self.top {
                fill(&dl, [left, top], [end, top + CAP], t::ERROR);
            }
        }
        if trend {
            super::plot::Stroke::Joined.draw(&dl, &points, self.colour, 1.6);
        }
        for rule in self.rules.iter().filter(|r| r.at < self.top) {
            let at = up(rule.at).round();
            fill(&dl, [a[0] + 1.0, at], [b[0] - 1.0, at + 1.0], theme::faded(t::TEXT, 0.45));
            text(ui, &dl, a[0] + space::EDGE, at - WORDS, WORDS, 160.0, t::LABEL, rule.name);
        }
        // The picked one may be inside a bar that stands for several.
        if let Some(n) = picked.and_then(|id| self.bars.iter().position(|b| b.id == id)) {
            let left = fit.x(n / fit.each, b[0] - 1.0);
            fill(&dl, [left - 1.0, top], [left, foot], t::ON_SELECTED);
            fill(&dl, [left + fit.wide - 1.0, top], [left + fit.wide, foot], t::ON_SELECTED);
        }
        line(&dl, a, b, t::LINE);
    }
}

/// The bar under the pointer, in words.
fn said(bar: &Bar, fit: &Fit, unit: &str) -> String {
    if !bar.value.is_finite() {
        return "No reading at this time".into();
    }
    let of = if fit.each > 1 { format!(", the longest of {}", fit.each) } else { String::new() };
    let gap = if bar.gap { ". Some before it are missing" } else { "" };
    format!("{:.1} {unit}, number {}{of}{gap}", bar.value, bar.id)
}

/// Where the keyboard goes.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Step {
    By(isize),
    First,
    Last,
}

/// The bar the keyboard goes to from the picked one.
pub(crate) fn stepped(bars: &[Bar], picked: Option<u64>, step: Step) -> Option<u64> {
    let last = bars.len().checked_sub(1)?;
    let on = picked.and_then(|id| bars.iter().position(|b| b.id == id));
    let to = match (step, on) {
        (Step::First, _) => 0,
        (Step::Last, _) | (Step::By(_), None) => last,
        (Step::By(by), Some(on)) => on.saturating_add_signed(by).min(last),
    };
    Some(bars[to].id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars(n: u64) -> Vec<Bar> {
        (0..n).map(|id| Bar { id, value: id as f32, ..Bar::default() }).collect()
    }

    #[test]
    fn with_no_room_for_all_a_bar_is_the_longest_of_several() {
        let mut all = bars(1000);
        all[3].value = 900.5;
        all[1].marked = true;
        let fit = Fit::new(all.len(), 400.0);
        assert_eq!((fit.each, fit.drawn, fit.wide), (5, 200, 2.0));
        let first = longest(&all, &fit, 0).unwrap();
        assert_eq!((first.id, first.marked, first.gap), (3, true, false));
        assert_eq!(longest(&all, &fit, 199).unwrap().id, 999);
        assert_eq!(longest(&all, &fit, 200), None);
    }

    #[test]
    fn a_few_bars_stand_at_the_right_and_are_found_there() {
        let fit = Fit::new(10, 400.0);
        assert_eq!((fit.each, fit.wide), (1, MOST));
        assert_eq!(fit.x(9, 400.0), 392.0);
        assert_eq!([395.0, 321.0, 319.0, 401.0].map(|x| fit.at(x, 400.0)), [Some(9), Some(0), None, None]);
        assert_eq!(Fit::new(0, 400.0).at(399.0, 400.0), None);
    }

    #[test]
    fn the_keys_go_along_the_strip_and_stop_at_its_ends() {
        let all = bars(5);
        assert_eq!(stepped(&all, Some(2), Step::By(-1)), Some(1));
        assert_eq!(stepped(&all, Some(0), Step::By(-1)), Some(0));
        assert_eq!(stepped(&all, Some(4), Step::By(1)), Some(4));
        assert_eq!(stepped(&all, None, Step::By(-1)), Some(4), "the newest first");
        assert_eq!([Step::First, Step::Last].map(|s| stepped(&all, Some(2), s)), [Some(0), Some(4)]);
        assert_eq!(stepped(&[], None, Step::Last), None);
    }
}
