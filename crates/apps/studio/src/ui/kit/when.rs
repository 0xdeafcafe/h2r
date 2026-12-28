//! A strip of time to drag: everything that was done from the left to the
//! right, evenly apart, with the names of its days, its save points and a
//! mark that says when is looked at. Its right end is now.

use dear_imgui_rs::{Key, Ui};

use super::moment::diamond;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, space};
use super::touch::{Touch, fill, label, text, touch};
use crate::theme;

/// How tall it is.
pub(crate) const WHEN: f32 = 52.0;

/// The room of "Now" at its right, and the most two marks stand apart.
const NOW: f32 = 52.0;
const APART: f32 = 34.0;
/// The line the marks stand on, from its top, and how tall they are.
const GROUND: f32 = 42.0;
const TALL: [f32; 2] = [5.0, 17.0];
const DAY: f32 = 16.0;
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
        let now = x + (width - NOW).max(0.0);
        let step = ((now - x - space::EDGE) / (count.max(1) as f32 + 0.5)).clamp(0.01, APART);
        Self { now, step, count }
    }

    fn at(&self, n: usize) -> f32 {
        self.now - (self.count - n.min(self.count)) as f32 * self.step
    }

    /// Those that are drawn of the rest, where they stand closer than a
    /// point: so many apart, so no more than there are points.
    fn drawn(&self) -> impl Iterator<Item = usize> + use<> {
        (0..self.count).step_by((1.0 / self.step).ceil().max(1.0) as usize)
    }

    /// The one nearest to `x`. Past the last half step it is now.
    fn near(&self, x: f32) -> usize {
        let back = ((self.now - x) / self.step).round().max(0.0);
        self.count - (back as usize).min(self.count)
    }

    fn cursor(&self, at: usize) -> Option<f32> {
        (at < self.count).then(|| (self.at(at) + (self.step * 0.5).min(6.0)).round().min(self.now - 2.0))
    }
}

impl When<'_> {
    /// Draw it across `width`. When to look at, where that changed.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Option<usize> {
        let [x, y] = ui.cursor_screen_pos();
        let count = self.count;
        let scale = Scale::new(x, width, count);
        let mouse = ui.io().mouse_pos();
        let over = scale.near(mouse[0]);
        let [name, note] = if over < count { (self.said)(over) } else { ["Now".to_owned(), String::new()] };
        let tip = Tip::new(&name, "Drag to see everything as it was then").note(&note).key(Bound::Focused("\u{2190} \u{2192}"));
        let on = touch(ui, &label("", self.id), [width, WHEN], &tip);
        self.draw(ui, &on, &scale, over);
        let to = self.steer(ui, &on, over);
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
        let end = on.max[0];
        fill(&dl, on.min, on.max, t::PANE);
        fill(&dl, on.min, [end, y + 1.0], t::LINE);
        let ground = y + GROUND;
        let _clip = dl.clip(on.min, on.max);
        let history = dl.clip(on.min, [scale.now, on.max[1]]);
        let cursor = scale.cursor(self.at);
        if let Some(at) = cursor {
            fill(&dl, [at, y + 1.0], [scale.now, on.max[1]], t::SHADE);
        }
        fill(&dl, [x, ground], [scale.now, ground + 1.0], t::BUTTON_LINE);
        let half = (scale.step * 0.5 - 1.0).clamp(0.5, 2.0);
        let hot = Some(over).filter(|n| on.hovered && *n < self.count);
        let picked = self.picked.filter(|n| *n < self.count);
        for n in scale.drawn().chain(hot).filter(|n| Some(*n) != picked) {
            let tick = (self.tick)(n);
            if tick.point {
                continue;
            }
            let at = scale.at(n);
            let tall = tick_height(tick);
            let ink = if hot == Some(n) { t::TEXT } else { theme::faded(t::LABEL, if n > self.at { 0.35 } else { 0.8 }) };
            fill(&dl, [at - half, ground - tall], [at + half, ground], ink);
        }
        if let Some(at) = cursor {
            fill(&dl, [at - 1.0, y + 4.0], [at + 1.0, on.max[1] - 4.0], t::TEXT);
            dl.add_poly(&[[at - HEAD, y + 1.0], [at + HEAD, y + 1.0], [at, y + 1.0 + HEAD * 1.4]], theme::ink(t::TEXT));
        }
        // Where the last name of a day ends, and where the last point stands.
        let (mut words_end, mut stood) = (x, f32::MIN);
        for n in self.always.iter().copied() {
            let at = scale.at(n);
            let edge = (at - scale.step * 0.5).round().max(x);
            // One that has no room is not looked at.
            if at - stood < 1.0 && edge < words_end {
                continue;
            }
            let tick = (self.tick)(n);
            if !tick.day.is_empty() && edge >= words_end {
                let _small = crate::ui::kit::words::push_caption(ui);
                let w = ui.calc_text_size(tick.day)[0];
                if edge + w + space::WORD < scale.now {
                    fill(&dl, [edge, y + 5.0], [edge + 1.0, ground], t::LINE);
                    text(ui, &dl, edge + space::ICON + 1.0, y + 2.0, DAY, w + 1.0, t::DIM, tick.day);
                    words_end = edge + w + 2.0 * space::WORD;
                }
            }
            if tick.point {
                if Some(n) != picked {
                    diamond(&dl, [at.round(), ground], 5.0, theme::faded(t::GOLD, if n > self.at { 0.4 } else { 1.0 }));
                }
                stood = at;
            }
        }
        if let Some(n) = picked {
            let tick = (self.tick)(n);
            let at = scale.at(n).round();
            let base = if tick.point { ground - 5.0 } else { ground };
            fill(&dl, [at - 2.0, base - tick_height(tick).max(10.0)], [at + 2.0, base], t::LINK);
            if tick.point {
                diamond(&dl, [at, ground], 5.0, t::GOLD);
            }
        }
        drop(history);
        self.now(ui, on, scale.now, cursor.is_none());
        on.ring(ui, &dl, false);
    }

    /// Now has its own part of the strip, beside the last historical mark.
    fn now(&self, ui: &Ui, on: &Touch, at: f32, active: bool) {
        let dl = theme::paint();
        let y = on.min[1];
        let ink = if active { t::TEXT } else { t::LABEL };
        fill(&dl, [at, y + 4.0], [at + 1.0, on.max[1] - 4.0], ink);
        let _bold = active.then(|| crate::ui::kit::words::push_bold(ui));
        text(ui, &dl, at + space::WORD, y, WHEN, NOW - space::WORD, ink, "Now");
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
        assert_eq!(few.at(4), 1000.0 - NOW);
        assert_eq!((few.near(few.at(2) + 3.0), few.near(995.0), few.near(-50.0)), (2, 4, 0));
        let many = Scale::new(0.0, 1000.0, 5000);
        assert!(many.at(0) >= 0.0 && many.near(many.at(1234)) == 1234);
        assert_eq!(few.drawn().count(), 4);
        let drawn = Scale::new(0.0, 1000.0, 20_000).drawn().count();
        assert!((400..=1000).contains(&drawn), "{drawn} marks on a thousand points");
    }

    #[test]
    fn now_keeps_its_own_space_even_when_the_last_tick_is_a_fraction_away() {
        let scale = Scale::new(0.0, 1000.0, 5000);
        assert_eq!(scale.near(scale.at(4999)), 4999);
        assert_eq!(scale.near(scale.now), 5000);
        assert_eq!(scale.near(scale.now + NOW * 0.5), 5000);
        assert!(scale.cursor(4999).unwrap() <= scale.now - 2.0);
        assert_eq!(scale.cursor(5000), None);
    }
}
