//! Something under way as a line of its stages: a mark for each with a line
//! on to the next, its name and how long it takes. The line of the one under
//! way fills as far as it is known to be. Where there is no room for every
//! name, only the one that matters now has its words.

use dear_imgui_rs::Ui;

use super::icon::{self, Icon};
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{aside, end_at, fill, mid, text, touch};
use crate::theme::{self, Paint};

/// How far a stage is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Mark {
    #[default]
    Waits,
    /// Under way, and how much of it is done when that is known.
    Now(Option<f32>),
    Done,
    Failed,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Stop<'a> {
    /// Its name, and what it does.
    pub tip: Tip<'a>,
    /// How long it took, or takes.
    pub note: &'a str,
    pub mark: Mark,
}

const MARK: f32 = size::ICON;
const LINE: f32 = size::BODY_LINE;
const BAR: f32 = 2.0;

/// Which stage has its words where there is only room for one: the one
/// under way or that failed, else the last that is done, else the first.
fn told(marks: &[Mark]) -> usize {
    let now = marks.iter().position(|m| matches!(m, Mark::Now(_) | Mark::Failed));
    now.or_else(|| marks.iter().rposition(|m| *m == Mark::Done)).unwrap_or(0)
}

fn mark(ui: &Ui, dl: &Paint, at: [f32; 2], side: f32, mark: Mark) {
    let half = side * 0.5;
    let r = (half - 1.0).max(0.0);
    let middle = [at[0] + half, at[1] + half];
    let disc = |r, ink| dl.add_circle(middle, r, theme::ink(ink)).filled(true).build();
    match mark {
        Mark::Done => icon::draw_on(ui, dl, Icon::Done, at, side, 1.0),
        Mark::Failed => icon::draw_on(ui, dl, Icon::Error, at, side, 1.0),
        Mark::Now(_) => {
            disc(r, t::ACCENT);
            disc(r * 0.4, t::ON_SELECTED);
        }
        Mark::Waits => {
            disc(r, t::BUTTON_LINE);
            disc((r - 1.0).max(0.0), t::DOCUMENT);
        }
    }
}

/// The line on from a stage between `x` and `end`.
fn on(ui: &Ui, dl: &Paint, [x, y]: [f32; 2], end: f32, mark: Mark) {
    if end <= x {
        return;
    }
    fill(dl, [x, y], [end, y + BAR], if mark == Mark::Done { t::OK } else { t::LINE });
    match mark {
        Mark::Now(Some(share)) => fill(dl, [x, y], [x + (end - x) * share.clamp(0.0, 1.0), y + BAR], t::ACCENT_HOVER),
        Mark::Now(None) => {
            let reduced = theme::motion::reduced();
            let along = if reduced { 0.5 } else { (ui.time() % 1.6 / 1.6) as f32 };
            let part = (end - x) * 0.4;
            let at = x - part + (end - x + part) * along;
            fill(dl, [at.max(x), y], [(at + part).min(end), y + BAR], t::ACCENT_HOVER);
            if !reduced {
                crate::perf::keep_drawing("stages");
            }
        }
        Mark::Waits | Mark::Done | Mark::Failed => {}
    }
}

/// `stops` side by side across `width`, as tall as the mark and two lines of text. It takes no press:
/// the pointer on one reads its tooltip.
pub(crate) fn line(ui: &Ui, id: &str, stops: &[Stop<'_>], width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let height = MARK + space::icon() + 2.0 * LINE;
    let width = width.max(1.0);
    let cell = width / stops.len().max(1) as f32;
    let side = MARK.min(cell);
    let dl = theme::paint();
    let _clip = dl.clip([x, y], [x + width, y + height]);
    let wide = |stop: &Stop<'_>| ui.calc_text_size(stop.tip.name)[0].max(ui.calc_text_size(stop.note)[0]).ceil();
    let all = stops.iter().all(|s| wide(s) + space::WORD <= cell);
    let marks: Vec<Mark> = stops.iter().map(|s| s.mark).collect();
    let one = told(&marks);
    for (n, stop) in stops.iter().enumerate() {
        let left = x + n as f32 * cell;
        ui.set_cursor_screen_pos([left, y]);
        aside(ui, || touch(ui, &format!("##{id}-{n}"), [cell.max(1.0), height], &stop.tip.only_says()));
        mark(ui, &dl, [left, mid(y, MARK, side)], side, stop.mark);
        if n + 1 < stops.len() {
            on(ui, &dl, [left + side + space::ICON, mid(y, MARK, BAR)], left + cell - space::ICON, stop.mark);
        }
        if !all && n != one {
            continue;
        }
        let ink = match stop.mark {
            Mark::Waits => t::DIM,
            Mark::Failed => t::ERROR,
            Mark::Now(_) | Mark::Done => t::TEXT,
        };
        let w = wide(stop).min(width);
        let at = if all { left } else { left.min(x + width - w) };
        let foot = y + MARK + space::icon();
        text(ui, &dl, at, foot, LINE, w + 1.0, ink, stop.tip.name);
        text(ui, &dl, at, foot + LINE, LINE, w + 1.0, t::DIM, stop.note);
    }
    end_at(ui, [x, y + height]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_line_names_the_stage_that_matters() {
        use Mark::{Done, Failed, Now, Waits};
        assert_eq!(told(&[Done, Now(None), Waits]), 1);
        assert_eq!(told(&[Done, Done, Failed]), 2);
        assert_eq!(told(&[Done, Done]), 1, "the last of a finished line");
        assert_eq!(told(&[Waits, Waits]), 0);
    }
}
