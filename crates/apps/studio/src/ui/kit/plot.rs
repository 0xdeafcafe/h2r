//! One measure against steps or time, as a line: what a run is getting to, a
//! flight's height. A band says how far off each point may be, small dots
//! what else was measured there. A screen gives it the points and keeps
//! which is picked. There is one line and one scale: two measures are two
//! plots, or a switch over one.

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::chart::Step;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, fill, line, text, touch};
use crate::theme::{self, Paint};

/// The room of the values at the left.
const VALUES: f32 = 52.0;
/// The room of the words under it.
const FOOT: f32 = 20.0;
/// Between the line's highest point and the edge.
const AIR: f32 = 10.0;
/// How tall a value's words are.
const WORDS: f32 = 14.0;
const THICK: f32 = 2.0;
/// A point's dot, and that of what else was measured there.
const DOT: f32 = 4.0;
const SMALL: f32 = 2.0;
/// Points nearer to each other than this have no dot of their own.
const APART: f32 = 14.0;

/// Key for the plot's line, band and secondary dots, sized for a tools bar.
pub(crate) struct Legend<'a> {
    pub line: &'a str,
    pub band: Option<&'a str>,
    pub others: Option<&'a str>,
}

impl Legend<'_> {
    fn entries(&self) -> impl Iterator<Item = (&str, [f32; 4])> {
        [
            Some((self.line, t::ACCENT)),
            self.band.map(|name| (name, theme::faded(theme::look_colour(t::ACCENT), 0.4))),
            self.others.map(|name| (name, t::DIM)),
        ]
        .into_iter()
        .flatten()
    }

    pub(crate) fn width(&self, ui: &Ui) -> f32 {
        self.entries().map(|(name, _)| size::ICON + ui.calc_text_size(name)[0].ceil() + space::word()).sum()
    }

    pub(crate) fn show(&self, ui: &Ui) {
        let [start, y] = ui.cursor_screen_pos();
        let dl = theme::paint();
        let mut x = start;
        let mid = y + size::TOOL * 0.5;
        for (name, colour) in self.entries() {
            fill(&dl, [x + DOT, mid - DOT], [x + 3.0 * DOT, mid + DOT], colour);
            x += size::ICON;
            let w = ui.calc_text_size(name)[0].ceil();
            text(ui, &dl, x, y, size::TOOL, w + 1.0, t::LABEL, name);
            x += w + space::word();
        }
        ui.dummy([x - start, size::TOOL]);
    }
}

/// The drawing area of a plot. Sample coordinates run from 0 to 1 from
/// left to right and bottom to top.
#[derive(Clone, Copy)]
pub(crate) struct Canvas {
    pub origin: [f32; 2],
    pub size: [f32; 2],
}

impl Canvas {
    pub(crate) fn point(self, [x, y]: [f32; 2]) -> [f32; 2] {
        [self.origin[0] + self.size[0] * x, self.origin[1] + self.size[1] * (1.0 - y)]
    }

    pub(crate) fn ground(self, dl: &Paint, colour: [f32; 4]) {
        let [x, y] = self.origin;
        let [w, h] = self.size;
        let colour = theme::look_colour(colour);
        dl.add_rect([x, y], [x + w, y + h], colour).filled(true).build();
    }
}

/// How consecutive samples meet. A gap breaks either kind of trace.
#[derive(Clone, Copy)]
pub(crate) enum Stroke {
    Joined,
    Segments,
}

impl Stroke {
    /// Paint samples already projected into the current window.
    pub(crate) fn draw(self, dl: &Paint, points: &[[f32; 2]], colour: [f32; 4], thickness: f32) {
        let colour = theme::look_colour(colour);
        for run in points.split(|[x, y]| !x.is_finite() || !y.is_finite()).filter(|run| run.len() > 1) {
            match self {
                Self::Joined => dl.add_polyline(run.to_vec(), colour).thickness(thickness).build(),
                Self::Segments => {
                    for pair in run.windows(2) {
                        dl.add_line(pair[0], pair[1], colour).thickness(thickness).build();
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Point {
    pub x: f32,
    pub y: f32,
    /// How far either way it may be off.
    pub within: Option<f32>,
    /// Something of the screen's happened here: a launch.
    pub marked: bool,
}

/// A line across the plot, with a name: even, a goal.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Level<'a> {
    pub at: f32,
    pub name: &'a str,
}

pub(crate) struct Plot<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub does: &'a str,
    /// From the left to the right.
    pub points: &'a [Point],
    /// What else was measured, dim: the tries of a step.
    pub others: &'a [[f32; 2]],
    pub level: Option<Level<'a>>,
    /// The least and the most the scale shows, whatever the points are.
    pub ends: Option<[f32; 2]>,
    /// A value in words, short.
    pub value: &'a dyn Fn(f32) -> String,
    /// A point in words, for its tooltip.
    pub said: &'a dyn Fn(usize) -> String,
    /// Under its left and its right end.
    pub feet: [&'a str; 2],
}

/// What was done to a [`Plot`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PlotHit {
    /// This point was picked, by its place among them.
    pub picked: Option<usize>,
    pub at: Touch,
}

/// The step between two values that is round, for about `lines` of them.
pub(super) fn round_step(span: f32, lines: f32) -> f32 {
    let rough = (span / lines).max(f32::MIN_POSITIVE);
    let ten = 10f32.powf(rough.log10().floor());
    let by = [1.0, 2.0, 5.0].into_iter().find(|b| rough <= b * ten).unwrap_or(10.0);
    by * ten
}

/// Where the points are on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scale {
    x: [f32; 2],
    y: [f32; 2],
    a: [f32; 2],
    b: [f32; 2],
}

/// The least and the most of `values`, or 0 and 1.
fn ends(values: impl Iterator<Item = f32>) -> [f32; 2] {
    values.filter(|v| v.is_finite()).fold(None, |e: Option<[f32; 2]>, v| Some(e.map_or([v, v], |[a, b]| [a.min(v), b.max(v)]))).unwrap_or([0.0, 1.0])
}

impl Scale {
    fn new(plot: &Plot<'_>, a: [f32; 2], b: [f32; 2]) -> Scale {
        let bands = plot.points.iter().flat_map(|p| [p.y - p.within.unwrap_or(0.0), p.y + p.within.unwrap_or(0.0)]);
        let all = bands.chain(plot.others.iter().map(|o| o[1])).chain(plot.level.map(|l| l.at));
        let mut y = plot.ends.unwrap_or_else(|| ends(all));
        if y[1] - y[0] < 1e-6 {
            // A flat line stands in the middle.
            y = [y[0] - 0.5, y[1] + 0.5];
        }
        let mut x = ends(plot.points.iter().map(|p| p.x));
        if x[1] - x[0] < 1e-6 {
            x = [x[0] - 0.5, x[1] + 0.5];
        }
        Scale { x, y, a, b }
    }

    fn at(&self, x: f32, y: f32) -> [f32; 2] {
        let part = |v: f32, [lo, hi]: [f32; 2]| (v - lo) / (hi - lo);
        [self.a[0] + part(x, self.x) * (self.b[0] - self.a[0]), self.b[1] - part(y, self.y).clamp(0.0, 1.0) * (self.b[1] - self.a[1])]
    }

    /// The round values between its ends.
    fn lines(&self) -> Vec<f32> {
        let step = round_step(self.y[1] - self.y[0], ((self.b[1] - self.a[1]) / 40.0).clamp(1.0, 6.0));
        let first = (self.y[0] / step).ceil() as i32;
        // -0 reads as a value under 0.
        (first..).map(|n| n as f32 * step + 0.0).take_while(|v| *v <= self.y[1] + step * 1e-3).take(12).collect()
    }

    /// The point nearest to `x` on the screen.
    fn nearest(&self, points: &[Point], x: f32) -> Option<usize> {
        let far = |p: &Point| (self.at(p.x, p.y)[0] - x).abs();
        points.iter().enumerate().min_by(|(_, a), (_, b)| far(a).total_cmp(&far(b))).map(|(i, _)| i)
    }
}

/// Where the keyboard goes from the picked one; with none picked, the last.
pub(super) fn stepped(count: usize, picked: Option<usize>, step: Step) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match (step, picked) {
        (Step::First, _) => 0,
        (Step::Last, _) | (Step::By(_), None) => last,
        (Step::By(by), Some(on)) => on.saturating_add_signed(by).min(last),
    })
}

impl Plot<'_> {
    /// Draw it `size` big. `picked` is the point picked.
    pub(crate) fn show(&self, ui: &Ui, size: [f32; 2], picked: Option<usize>) -> PlotHit {
        self.draw(ui, size, picked, false)
    }

    /// Number each step below its dot and label the selection. Dense plots
    /// retain just the two end labels and the selected value.
    pub(crate) fn show_steps(&self, ui: &Ui, size: [f32; 2], picked: Option<usize>) -> PlotHit {
        self.draw(ui, size, picked, true)
    }

    fn draw(&self, ui: &Ui, size: [f32; 2], picked: Option<usize>, steps: bool) -> PlotHit {
        let [x, y] = ui.cursor_screen_pos();
        let (a, b) = ([x, y], [x + size[0], y + size[1]]);
        let scale = Scale::new(self, [x + VALUES, y + AIR], [b[0] - AIR, (b[1] - FOOT).max(y + AIR + 1.0)]);
        let under = scale.nearest(self.points, ui.io().mouse_pos()[0]);
        let said = under.map(|i| (self.said)(i)).unwrap_or_default();
        let on = touch(ui, &format!("##{}", self.id), size, &Tip::new(self.name, self.does).note(&said).key(Bound::Focused("Left, Right")));
        let mut hit = PlotHit { at: on, ..PlotHit::default() };
        if crate::ui::kit::touch::posed().is_none() {
            if on.held && ui.is_mouse_down(MouseButton::Left) {
                hit.picked = under.filter(|i| Some(*i) != picked || (steps && on.pressed));
            }
            for (key, by) in [(Key::LeftArrow, Step::By(-1)), (Key::RightArrow, Step::By(1)), (Key::Home, Step::First), (Key::End, Step::Last)] {
                if on.key(ui, key) {
                    hit.picked = stepped(self.points.len(), picked, by);
                }
            }
        }
        let selected = if steps { hit.picked.or(picked) } else { picked };
        let label = selected.filter(|_| steps).map(self.said);
        self.paint(ui, &scale, a, b, selected, under.filter(|_| on.hovered), label.as_deref());
        on.ring(ui, &theme::paint(), false);
        hit
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(&self, ui: &Ui, scale: &Scale, a: [f32; 2], b: [f32; 2], picked: Option<usize>, under: Option<usize>, label: Option<&str>) {
        let dl = theme::paint();
        fill(&dl, a, b, t::WELL);
        let (left, right, top, foot) = (scale.a[0], scale.b[0], scale.a[1], scale.b[1]);
        for v in scale.lines() {
            let at = scale.at(scale.x[0], v)[1].round();
            fill(&dl, [left, at], [right, at + 1.0], theme::faded(theme::look_colour(t::LINE), 0.6));
            text(ui, &dl, a[0] + space::edge(), at - WORDS * 0.5, WORDS, VALUES - space::edge(), t::DIM, &(self.value)(v));
        }
        if let Some(level) = self.level {
            let at = scale.at(scale.x[0], level.at)[1].round();
            fill(&dl, [left, at], [right, at + 1.0], theme::faded(theme::look_colour(t::TEXT), 0.45));
            text(ui, &dl, left + space::edge(), at - WORDS, WORDS, 200.0, t::LABEL, level.name);
        }
        let ats: Vec<[f32; 2]> = self.points.iter().map(|p| scale.at(p.x, p.y)).collect();
        for pair in self.points.windows(2) {
            let [p, q] = pair else { continue };
            let (Some(one), Some(two)) = (p.within, q.within) else { continue };
            let up = [scale.at(p.x, p.y + one), scale.at(q.x, q.y + two)];
            let down = [scale.at(p.x, p.y - one), scale.at(q.x, q.y - two)];
            dl.add_poly(&[up[0], up[1], down[1], down[0]], theme::faded(theme::look_colour(t::ACCENT), 0.18));
        }
        // A band has no width at a point that stands alone.
        if let ([p], [at]) = (self.points, ats.as_slice())
            && let Some(within) = p.within
        {
            let (up, down) = (scale.at(p.x, p.y + within)[1], scale.at(p.x, p.y - within)[1]);
            fill(&dl, [at[0] - 1.0, up], [at[0] + 1.0, down], theme::faded(theme::look_colour(t::ACCENT), 0.5));
        }
        for o in self.others {
            dl.add_circle(scale.at(o[0], o[1]), SMALL, theme::faded(theme::look_colour(t::DIM), 0.8)).filled(true).build();
        }
        Stroke::Segments.draw(&dl, &ats, t::ACCENT, THICK);
        let roomy = ats.len() < 2 || (right - left) / (ats.len() - 1) as f32 >= APART;
        for (i, at) in ats.iter().enumerate() {
            let point = &self.points[i];
            let last = i + 1 == ats.len();
            if roomy || point.marked || last {
                // A ring of the ground keeps it apart from the line.
                dl.add_circle(*at, DOT + 1.0, theme::look_colour(t::WELL)).filled(true).build();
                dl.add_circle(*at, DOT, theme::look_colour(if point.marked { t::GOLD } else { t::ACCENT })).filled(true).build();
            }
        }
        for (i, ink) in [(under, theme::faded(theme::look_colour(t::TEXT), 0.35)), (picked, t::ON_SELECTED)] {
            let Some(at) = i.and_then(|i| ats.get(i)) else { continue };
            fill(&dl, [at[0].round(), top], [at[0].round() + 1.0, foot], ink);
            dl.add_circle(*at, DOT + 2.0, theme::look_colour(ink)).thickness(1.5).build();
        }
        let y = foot + (b[1] - foot - WORDS) * 0.5;
        let numbered = label.is_some() && ats.windows(2).all(|pair| pair[1][0] - pair[0][0] >= size::TOOL);
        if numbered {
            for (i, at) in ats.iter().enumerate() {
                let words = self.points[i].x.to_string();
                let w = ui.calc_text_size(&words)[0].ceil();
                let ink = if Some(i) == picked { t::TEXT } else { t::DIM };
                text(ui, &dl, (at[0] - w * 0.5).min(b[0] - w), y, WORDS, w + 1.0, ink, &words);
            }
        } else {
            text(ui, &dl, left, y, WORDS, (right - left) * 0.5, t::DIM, self.feet[0]);
            let wide = ui.calc_text_size(self.feet[1])[0];
            text(ui, &dl, right - wide, y, WORDS, wide + 1.0, t::DIM, self.feet[1]);
        }
        if let (Some(label), Some(at)) = (label, picked.and_then(|i| ats.get(i))) {
            let w = ui.calc_text_size(label)[0].ceil() + 2.0 * space::word();
            let x = if at[0] + AIR + w <= right { at[0] + AIR } else { at[0] - AIR - w };
            if !label.is_empty() && x >= left && top + size::row() <= foot {
                fill(&dl, [x, top], [x + w, top + size::row()], t::SELECTED);
                text(ui, &dl, x + space::word(), top, size::row(), w - space::word(), t::ON_SELECTED, label);
            }
        }
        line(&dl, a, b, t::LINE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(ys: &[f32]) -> Vec<Point> {
        ys.iter().enumerate().map(|(i, y)| Point { x: i as f32, y: *y, ..Point::default() }).collect()
    }

    fn plot<'a>(points: &'a [Point], others: &'a [[f32; 2]]) -> Plot<'a> {
        Plot { id: "p", name: "", does: "", points, others, level: None, ends: None, value: &|v| v.to_string(), said: &|_| String::new(), feet: ["", ""] }
    }

    fn scale(plot: &Plot<'_>) -> Scale {
        Scale::new(plot, [0.0, 0.0], [100.0, 200.0])
    }

    #[test]
    fn the_scale_holds_the_line_its_band_and_all_else() {
        let mut p = points(&[-1.0, 2.0]);
        p[1].within = Some(1.0);
        let s = scale(&plot(&p, &[[0.0, -3.0]]));
        assert_eq!(s.y, [-3.0, 3.0]);
        assert_eq!((s.at(0.0, 3.0), s.at(1.0, -3.0)), ([0.0, 0.0], [100.0, 200.0]));
        assert_eq!(s.at(0.0, 99.0)[1], 0.0, "it never leaves the plot");
        // A level that no point reaches is in it too.
        let level = Plot { level: Some(Level { at: 9.0, name: "goal" }), ..plot(&p, &[]) };
        assert_eq!(scale(&level).y[1], 9.0);
    }

    #[test]
    fn one_point_and_a_flat_line_stand_in_the_middle() {
        assert_eq!(scale(&plot(&points(&[4.0]), &[])).at(0.0, 4.0), [50.0, 100.0]);
        assert_eq!(scale(&plot(&points(&[4.0, 4.0]), &[])).at(1.0, 4.0), [100.0, 100.0]);
        assert_eq!(scale(&plot(&[], &[])).y, [0.0, 1.0]);
    }

    #[test]
    fn the_values_at_its_side_are_round() {
        let of = |lo: f32, hi: f32| Scale { x: [0.0, 1.0], y: [lo, hi], a: [0.0, 0.0], b: [100.0, 200.0] }.lines();
        assert_eq!(of(-1.0, 1.2), [-1.0, -0.5, 0.0, 0.5, 1.0]);
        assert_eq!(of(0.0, 100.0), [0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
        assert!(of(0.013, 0.014).len() >= 2);
        assert!(of(-1.0, 1.0).iter().all(|v| v.to_string() != "-0"));
    }

    #[test]
    fn the_pointer_and_the_keys_find_a_point() {
        let p = points(&[0.0, 1.0, 2.0]);
        let s = scale(&plot(&p, &[]));
        assert_eq!([-20.0, 20.0, 30.0, 400.0].map(|x| s.nearest(&p, x)), [Some(0), Some(0), Some(1), Some(2)]);
        assert_eq!(s.nearest(&[], 3.0), None);
        assert_eq!(stepped(3, None, Step::By(-1)), Some(2), "the newest first");
        assert_eq!([Step::By(-1), Step::By(9), Step::First].map(|b| stepped(3, Some(1), b)), [Some(0), Some(2), Some(0)]);
        assert_eq!(stepped(0, None, Step::Last), None);
    }
}
