//! A strip of bars, one a frame, with named lines across it: frame times
//! and what else is measured once a frame or a reading. A screen gives it the values and
//! keeps which is picked. The newest is at the right; with more of them
//! than there is room for, each bar is the longest of those it stands for.

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::layout::Area;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, space};
use super::touch::{Touch, fill, line, mid, text, touch};
use crate::theme::{self, Paint};

/// The least a bar is wide, with the point between two.
const LEAST: f32 = 2.0;
/// The most a bar is wide.
const MOST: f32 = 8.0;
/// A bar that goes past the top ends in this much of [`t::ERROR`].
const CAP: f32 = 3.0;
/// How tall a line's words are.
const WORDS: f32 = 14.0;
const GUIDE_DASH: f32 = 4.0;
const AXIS_LEFT: f32 = 64.0;
const AXIS_BOTTOM: f32 = 22.0;
const AXIS_RIGHT: f32 = 20.0;
const AXIS_MIN_WIDTH: f32 = 180.0;
const AXIS_MIN_HEIGHT: f32 = 56.0;
const MAX_TICKS: usize = 5;
const SWATCH: f32 = 8.0;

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
    plot: PlotArea,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PlotArea {
    min: [f32; 2],
    max: [f32; 2],
    numbered: bool,
}

#[derive(Clone, Copy)]
enum Trace<'a> {
    Bars,
    Numbered(&'a dyn Fn(u64) -> u64),
    Trend,
}

impl Trace<'_> {
    fn number(self, id: u64) -> u64 {
        match self {
            Self::Numbered(number) => number(id),
            _ => id,
        }
    }

    fn numbered(self) -> bool {
        matches!(self, Self::Numbered(_))
    }
}

impl PlotArea {
    fn new([x, y]: [f32; 2], [w, h]: [f32; 2], numbered: bool) -> Self {
        let numbered = numbered && w >= AXIS_MIN_WIDTH && h >= AXIS_MIN_HEIGHT;
        let (left, right, bottom) = if numbered { (AXIS_LEFT, AXIS_RIGHT, AXIS_BOTTOM) } else { (1.0, 1.0, 1.0) };
        Self { min: [x + left, y + 1.0], max: [x + w - right, y + h - bottom], numbered }
    }

    fn width(self) -> f32 {
        self.max[0] - self.min[0]
    }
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
        let [left, y] = hit.plot.min;
        let right = hit.plot.max[0];
        let fit = Fit::new(self.bars.len(), hit.plot.width());
        let x = fit.x(n / fit.each, right);
        let b = self.bars[n];
        let words = format!("{} · {:.2} ms", b.id, b.value);
        let w = ui.calc_text_size(&words)[0].ceil() + 2.0 * space::ICON;
        if w > right - left { return }
        let start = if x + fit.wide + w + space::ICON < right { x + fit.wide + space::ICON } else { (x - w - space::ICON).max(left) };
        let dl = theme::paint();
        let top = y + space::ICON;
        let h = super::tokens::size::row();
        if top + h <= hit.plot.max[1] {
            fill(&dl, [start, top], [start + w, top + h], t::VALUE);
            line(&dl, [start, top], [start + w, top + h], t::INFO);
            text(ui, &dl, start + space::ICON, top, h, w - 2.0 * space::ICON, t::ON_SELECTED, &words);
        }
    }

    /// Draw it `size` big, of times in ms. `picked` is the bar picked.
    pub(crate) fn show(&self, ui: &Ui, size: [f32; 2], picked: Option<u64>) -> ChartHit {
        self.show_in(ui, size, picked, "ms")
    }

    /// [`Self::show`], of values in `unit`.
    pub(crate) fn show_in(&self, ui: &Ui, size: [f32; 2], picked: Option<u64>, unit: &str) -> ChartHit {
        self.trace(ui, size, picked, unit, Trace::Bars)
    }

    /// Frame times with rule labels on the left and frame numbers at the foot.
    /// A time-series page that supplies its own time axis uses [`Self::show`].
    #[allow(dead_code)] // For the Profiler and VR page layouts.
    pub(crate) fn show_numbered(&self, ui: &Ui, size: [f32; 2], picked: Option<u64>) -> ChartHit {
        self.show_numbered_as(ui, size, picked, &std::convert::identity)
    }

    /// Number the readings independently of the stable IDs used to pick them.
    pub(crate) fn show_numbered_as(&self, ui: &Ui, size: [f32; 2], picked: Option<u64>, number: &dyn Fn(u64) -> u64) -> ChartHit {
        self.trace(ui, size, picked, "ms", Trace::Numbered(number))
    }

    /// The same time scale, selection and keyboard behaviour as the bars.
    /// A non-finite value leaves a hole in both the line and its fill.
    pub(crate) fn trend(&self, ui: &Ui, size: [f32; 2], picked: Option<u64>, unit: &str) -> ChartHit {
        self.trace(ui, size, picked, unit, Trace::Trend)
    }

    fn trace(&self, ui: &Ui, size: [f32; 2], picked: Option<u64>, unit: &str, trace: Trace<'_>) -> ChartHit {
        let frame = Area::here(ui, size);
        let plot = PlotArea::new(ui.cursor_screen_pos(), size, trace.numbered());
        let fit = Fit::new(self.bars.len(), plot.width());
        let [mx, my] = ui.io().mouse_pos();
        let under = (mx >= plot.min[0] && (!plot.numbered || my >= plot.min[1] && my < plot.max[1]))
            .then(|| fit.at(mx, plot.max[0])).flatten().and_then(|n| longest(self.bars, &fit, n));
        let said = under.map(|b| said(&b, &fit, unit, trace.number(b.id))).unwrap_or_default();
        let mut tip = Tip::new(self.name, self.does).note(&said);
        if self.picks {
            tip = tip.key(Bound::Focused("Left, Right"));
        }
        let on = touch(ui, &format!("##{}", self.id), size, &tip);
        let mut hit = ChartHit { menu: on.asks_menu(ui), at: on, plot, ..ChartHit::default() };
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
        self.paint(ui, frame, &fit, hit.plot, picked, under.filter(|_| on.hovered), trace);
        on.ring(ui, &theme::paint(), false);
        hit
    }

    fn paint(&self, ui: &Ui, frame: Area, fit: &Fit, plot: PlotArea, picked: Option<u64>, under: Option<Bar>, trace: Trace<'_>) {
        let trend = matches!(trace, Trace::Trend);
        let (a, b) = frame.corners();
        let dl = theme::paint();
        fill(&dl, a, b, t::DOCUMENT);
        let [start, top] = plot.min;
        let [right, foot] = plot.max;
        let high = foot - top;
        if right <= start || high <= 0.0 { return }
        let _clip = dl.clip(a, b);
        let up = |v: f32| foot - (v / self.top.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0) * high;
        let mut points = Vec::new();
        for n in 0..fit.drawn {
            let Some(bar) = longest(self.bars, fit, n) else { continue };
            let left = fit.x(n, right);
            let end = left + (fit.wide - if fit.wide > LEAST { 1.0 } else { 0.0 });
            if bar.gap {
                fill(&dl, [left, top], [end, foot], t::SHADE);
            }
            if !bar.value.is_finite() {
                if trend {
                    points.push([f32::NAN; 2]);
                }
                continue;
            }
            if trend {
                let x = left + fit.wide * 0.5;
                if bar.gap {
                    points.push([f32::NAN; 2]);
                }
                points.push([x, up(bar.value)]);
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
            trend_fill(&dl, &points, foot, self.colour);
        }
        for rule in self.rules.iter().filter(|r| r.at >= 0.0 && r.at <= self.top) {
            let y = up(rule.at).round().clamp(top, (foot - 1.0).max(top));
            guide(&dl, start, right, y);
            if plot.numbered {
                let room = AXIS_LEFT - 2.0 * space::EDGE;
                let words = format!("{:.1} ms", rule.at);
                let w = ui.calc_text_size(&words)[0].ceil().min(room);
                let label_y = (y - WORDS * 0.5).clamp(top, (foot - WORDS).max(top));
                text(ui, &dl, start - space::EDGE - w, label_y, WORDS, w, t::DIM, &words);
            } else if high >= WORDS {
                let y = (y - WORDS).clamp(top, foot - WORDS);
                text(ui, &dl, start + space::EDGE, y, WORDS, plot.width() - 2.0 * space::EDGE, t::LABEL, rule.name);
            }
        }
        if plot.numbered {
            fill(&dl, [start, foot], [right, foot + 1.0], t::LINE);
            self.numbers(ui, &dl, fit, plot, trace);
        }
        // The picked one may be inside a bar that stands for several.
        if let Some(n) = picked.and_then(|id| self.bars.iter().position(|b| b.id == id)) {
            let left = fit.x(n / fit.each, right);
            fill(&dl, [left - 1.0, top], [left, foot], t::ON_SELECTED);
            fill(&dl, [left + fit.wide - 1.0, top], [left + fit.wide, foot], t::ON_SELECTED);
        }
        line(&dl, a, b, t::LINE);
    }

    fn numbers(&self, ui: &Ui, dl: &Paint, fit: &Fit, plot: PlotArea, trace: Trace<'_>) {
        let [right, foot] = plot.max;
        let Some(last) = fit.drawn.checked_sub(1) else { return };
        let longest_id = self.bars.iter().map(|b| b.id).max().unwrap_or_default();
        let pitch = ui.calc_text_size(&trace.number(longest_id).to_string())[0].ceil() + space::WORD;
        let ticks = ((last as f32 * fit.wide / pitch) as usize + 1).min(MAX_TICKS).min(fit.drawn);
        for i in 0..ticks {
            let n = tick_bar(i, ticks, last);
            let at = if n == last { self.bars.len() - 1 } else { n * fit.each };
            let number = trace.number(self.bars[at].id).to_string();
            let w = ui.calc_text_size(&number)[0].ceil();
            let x = fit.x(n, right) + (fit.wide - w) * 0.5;
            text(ui, dl, x.max(plot.min[0]), foot + space::ICON, WORDS, w, t::DIM, &number);
        }
    }
}

fn tick_bar(index: usize, count: usize, last: usize) -> usize {
    if count <= 1 { last } else { index * last / (count - 1) }
}

fn guide(dl: &Paint, left: f32, right: f32, y: f32) {
    let mut x = left;
    while x < right {
        fill(dl, [x, y], [(x + GUIDE_DASH).min(right), y + 1.0], t::DIM);
        x += 2.0 * GUIDE_DASH;
    }
}

fn trend_fill(dl: &Paint, points: &[[f32; 2]], foot: f32, colour: [f32; 4]) {
    let wash = theme::faded(theme::look_colour(colour), 0.22);
    for run in points.split(|[x, _]| !x.is_finite()) {
        if let [[x, y]] = run {
            fill(dl, [x - 0.75, *y], [x + 0.75, y + 1.0], colour);
        }
        for pair in run.windows(2) {
            dl.add_poly(&[pair[0], pair[1], [pair[1][0], foot], [pair[0][0], foot]], wash);
        }
    }
    super::plot::Stroke::Joined.draw(dl, points, colour, 1.6);
}

pub(crate) fn legend_width(ui: &Ui, entries: &[(&str, [f32; 4])]) -> f32 {
    entries.iter().map(|(label, _)| ui.calc_text_size(label)[0].ceil() + space::ICON + SWATCH).sum::<f32>()
        + entries.len().saturating_sub(1) as f32 * space::WORD
}

/// Paint a right-aligned key at the cursor. Keep whole entries on narrow bands.
pub(crate) fn legend(ui: &Ui, width: f32, height: f32, entries: &[(&str, [f32; 4])]) {
    let [x, y] = ui.cursor_screen_pos();
    let mut right = x + width;
    let dl = theme::paint();
    for &(label, ink) in entries.iter().rev() {
        let w = ui.calc_text_size(label)[0].ceil();
        let left = right - w - space::ICON - SWATCH;
        if left < x { break }
        let top = mid(y, height, SWATCH);
        fill(&dl, [left, top], [left + SWATCH, top + SWATCH], ink);
        text(ui, &dl, left + SWATCH + space::ICON, y, height, w, t::TEXT, label);
        right = left - space::WORD;
    }
}

/// The bar under the pointer, in words.
fn said(bar: &Bar, fit: &Fit, unit: &str, number: u64) -> String {
    if !bar.value.is_finite() {
        return "No reading at this time".into();
    }
    let of = if fit.each > 1 { format!(", the longest of {}", fit.each) } else { String::new() };
    let gap = if bar.gap { ". Some before it are missing" } else { "" };
    format!("{:.1} {unit}, number {number}{of}{gap}", bar.value)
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
    fn numbers_reserve_gutters_only_when_the_chart_can_fit_them() {
        let plot = PlotArea::new([10.0, 20.0], [400.0, 100.0], true);
        assert_eq!(plot.min, [74.0, 21.0]);
        assert_eq!(plot.max, [390.0, 98.0]);
        assert!(plot.numbered);
        assert!(!PlotArea::new([0.0; 2], [400.0, 48.0], true).numbered);
        assert!(!PlotArea::new([0.0; 2], [160.0, 100.0], true).numbered);
        assert_eq!((0..5).map(|i| tick_bar(i, 5, 199)).collect::<Vec<_>>(), [0, 49, 99, 149, 199]);
        assert_eq!(tick_bar(0, 1, 199), 199);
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
