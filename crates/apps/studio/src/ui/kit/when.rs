//! A strip of time to drag: everything that was done from the left to the
//! right, evenly apart, with the names of its days, its save points and a
//! mark that says when is looked at. Its right end is now.

use dear_imgui_rs::{Key, Ui};

use super::moment::diamond;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, space};
use super::touch::{Touch, end_at, fill, label, text, tight, touch};
use crate::theme;

/// Content inside History's four-point outer padding. The ruler has
/// four points of clearance here as well, for a 60-point footer.
pub(crate) const WHEN: f32 = RULER + 2.0 * space::FIELD;

const RULER: f32 = 44.0;
const NOW_RULE: f32 = 2.0;
/// The most two marks stand apart.
const APART: f32 = 34.0;
const TALL: [f32; 2] = [8.0, 20.0];
const TICK: f32 = 2.0;
const PICKED_TICK: f32 = 4.0;
const SAVE_RADIUS: f32 = 5.0;
const DAY: f32 = 14.0;
/// The head of the mark that says when.
const HEAD: f32 = 5.0;

/// One thing on it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Tick<'a> {
    /// How much was done, 0 to 1.
    pub much: f32,
    /// The name of its day, where it is the first of it.
    pub day: &'a str,
    /// It is a save point.
    pub point: bool,
}

pub(crate) struct When<'a> {
    pub id: &'a str,
    /// How many there are.
    pub count: usize,
    /// Each of them, the oldest first. Only those that are drawn are asked
    /// for.
    pub tick: &'a dyn Fn(usize) -> Tick<'a>,
    /// Those that are always drawn, in their order: the first of each day,
    /// and the save points.
    pub always: &'a [usize],
    /// When is looked at: after this one, or now where it is their number.
    pub at: usize,
    /// The one that is picked.
    pub picked: Option<usize>,
    /// What one is, and when, for the tooltip.
    pub said: &'a dyn Fn(usize) -> [String; 2],
}

/// Where the marks stand along the strip.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scale {
    /// Where now is.
    now: f32,
    step: f32,
    count: usize,
}

impl Scale {
    fn new(x: f32, width: f32, count: usize) -> Self {
        let now = x + (width - NOW_RULE * 0.5).max(0.0);
        let step = ((now - x - TICK * 0.5).max(0.0) / (count.max(1) as f32 + 0.5)).min(APART);
        Self { now, step, count }
    }

    fn at(&self, n: usize) -> f32 {
        self.now - (self.count - n.min(self.count)) as f32 * self.step
    }

    /// Those that are drawn of the rest, where they stand closer than a
    /// point: so many apart, so no more than there are points.
    fn drawn(&self) -> impl Iterator<Item = usize> + use<> {
        let count = if self.step > 0.0 { self.count } else { 0 };
        (0..count).step_by((1.0 / self.step).ceil().max(1.0) as usize)
    }

    /// The one nearest to `x`. Past the last half step it is now.
    fn near(&self, x: f32) -> usize {
        if self.step == 0.0 {
            return self.count;
        }
        let back = ((self.now - x) / self.step).round().max(0.0);
        self.count - (back as usize).min(self.count)
    }

    fn cursor(&self, at: usize) -> Option<f32> {
        (self.step > 0.0 && at < self.count).then(|| {
            (self.at(at) + (self.step * 0.5).min(space::FIELD))
                .min(self.now - NOW_RULE)
                .round()
        })
    }
}

impl When<'_> {
    /// Draw it across `width`. When to look at, where that changed.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Option<usize> {
        let [x, y] = ui.cursor_screen_pos();
        let width = width.max(1.0);
        let ruler_width = width;
        let count = self.count;
        let scale = Scale::new(x, ruler_width, count);
        let over = scale.near(ui.io().mouse_pos()[0]);
        let [name, note] = if over < count { (self.said)(over) } else { ["Now".to_owned(), String::new()] };
        let tip = Tip::new(&name, "Drag to see everything as it was then").note(&note).key(Bound::Focused("← →"));
        let dl = theme::paint();
        fill(&dl, [x, y], [x + width, y + WHEN], t::PANE);
        fill(&dl, [x, y], [x + width, y + 1.0], t::LINE);
        ui.set_cursor_screen_pos([x, y + space::FIELD]);
        let on = tight(ui, || touch(ui, &label("", self.id), [ruler_width, RULER], &tip));
        self.draw(ui, &on, &scale, over);
        let to = self.steer(ui, &on, over);
        end_at(ui, [x, y + WHEN]);
        to.filter(|n| *n != self.at)
    }

    fn steer(&self, ui: &Ui, on: &Touch, over: usize) -> Option<usize> {
        let last = self.count;
        if on.pressed || on.held {
            return Some(over);
        }
        if on.key(ui, Key::LeftArrow) {
            return Some(self.at.saturating_sub(1));
        }
        if on.key(ui, Key::RightArrow) {
            return Some((self.at + 1).min(last));
        }
        if on.key(ui, Key::Home) {
            return Some(0);
        }
        on.key(ui, Key::End).then_some(last)
    }

    fn draw(&self, ui: &Ui, on: &Touch, scale: &Scale, over: usize) {
        let dl = theme::paint();
        let [x, y] = on.min;
        let ground = on.max[1] - space::FIELD;
        let _clip = dl.clip(on.min, on.max);
        let cursor = scale.cursor(self.at);
        if let Some(at) = cursor {
            fill(&dl, [at, y], on.max, t::SHADE);
        }
        let half = TICK * 0.5;
        let hot = Some(over).filter(|n| on.hovered && *n < self.count);
        let picked = self.picked.filter(|n| *n < self.count);
        for n in scale.drawn().filter(|n| Some(*n) != hot).chain(hot).filter(|n| Some(*n) != picked) {
            let tick = (self.tick)(n);
            if tick.point {
                continue;
            }
            let at = scale.at(n).round();
            let tall = tick_height(tick);
            let ink = if hot == Some(n) { t::TEXT } else { theme::faded(t::LABEL, if n > self.at { 0.35 } else { 0.8 }) };
            fill(&dl, [at - half, ground - tall], [at + half, ground], ink);
        }
        if let Some(at) = cursor {
            fill(&dl, [at - half, y], [at + half, on.max[1]], t::TEXT);
            dl.add_poly(&[[at - HEAD, y + 1.0], [at + HEAD, y + 1.0], [at, y + 1.0 + HEAD * 1.4]], theme::ink(t::TEXT));
        }
        let _caption = super::words::push_caption(ui);
        let now_width = ui.calc_text_size("Now")[0].ceil();
        let label_end = on.max[0] - NOW_RULE - space::FIELD;
        let day_end = label_end - now_width - space::WORD;
        let (mut words_end, mut last_point) = (x, f32::MIN);
        for n in self.always.iter().copied().take_while(|_| scale.step > 0.0) {
            let at = scale.at(n);
            let edge = (at - scale.step * 0.5).round().max(x);
            let tick = (self.tick)(n);
            if !tick.day.is_empty() && edge >= words_end {
                let w = ui.calc_text_size(tick.day)[0].ceil();
                let left = edge + space::FIELD;
                if left + w <= day_end {
                    fill(&dl, [edge, y], [edge + 1.0, on.max[1]], t::LINE);
                    text(ui, &dl, left, y, DAY, w, t::DIM, tick.day);
                    words_end = left + w + space::FIELD;
                }
            }
            if tick.point && Some(n) != picked && at - last_point >= 1.0 {
                let ink = theme::faded(t::GOLD, if n > self.at { 0.4 } else { 1.0 });
                diamond(&dl, [at.round(), ground - SAVE_RADIUS], SAVE_RADIUS, ink);
                last_point = at;
            }
        }
        if let Some(n) = picked.filter(|_| scale.step > 0.0) {
            let tick = (self.tick)(n);
            let at = scale.at(n).round();
            let base = if tick.point { ground - 2.0 * SAVE_RADIUS } else { ground };
            let half = PICKED_TICK * 0.5;
            fill(&dl, [at - half, base - tick_height(tick)], [at + half, base], t::LINK);
            if tick.point {
                diamond(&dl, [at, ground - SAVE_RADIUS], SAVE_RADIUS, t::GOLD);
            }
        }
        fill(&dl, [on.max[0] - NOW_RULE, y], on.max, t::LINK);
        if label_end - now_width >= x {
            let ink = if cursor.is_none() { t::TEXT } else { t::DIM };
            text(ui, &dl, label_end - now_width, y, DAY, now_width, ink, "Now");
        }
        on.ring(ui, &dl, false);
    }
}

fn tick_height(tick: Tick<'_>) -> f32 {
    TALL[0] + (TALL[1] - TALL[0]) * tick.much.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_stand_by_now_and_the_pointer_takes_the_nearest() {
        let few = Scale::new(0.0, 1000.0, 4);
        assert_eq!(few.step, APART, "a few are not spread over the whole strip");
        assert_eq!(few.at(4), 1000.0 - NOW_RULE * 0.5);
        assert_eq!((few.near(few.at(2) + 3.0), few.near(1000.0), few.near(-50.0)), (2, 4, 0));
        let many = Scale::new(0.0, 1000.0, 5000);
        assert!(many.at(0) >= 0.0 && many.near(many.at(1234)) == 1234);
        assert_eq!(few.drawn().count(), 4);
        let drawn = Scale::new(0.0, 1000.0, 20_000).drawn().count();
        assert!((400..=1000).contains(&drawn), "{drawn} marks on a thousand points");
    }

    #[test]
    fn ruler_and_host_leave_eight_points_on_each_side() {
        assert_eq!((RULER, WHEN + 2.0 * space::ICON), (44.0, 60.0));
    }

    #[test]
    fn now_is_distinct_even_when_the_last_tick_is_a_fraction_away() {
        let scale = Scale::new(0.0, 1000.0, 5000);
        assert_eq!(scale.near(scale.at(4999)), 4999);
        assert_eq!(scale.near(scale.now), 5000);
        assert_eq!(scale.near(1000.0), 5000);
        assert!(scale.cursor(4999).unwrap() <= (scale.now - NOW_RULE).round());
        assert_eq!(scale.cursor(5000), None);
    }

    #[test]
    fn a_collapsed_ruler_points_to_now() {
        let scale = Scale::new(12.0, 1.0, 10_000);
        assert_eq!(scale.drawn().next(), None);
        assert_eq!(scale.near(12.0), 10_000);
        assert_eq!(scale.cursor(0), None);
    }
}
