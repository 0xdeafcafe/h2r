//! What moves in a conversation: the ring that turns while something
//! works, a shine over its words, the dots along a box, one line that takes
//! the place of another, and a thing that rises into place
//! (docs/apps/studio/component-kit.md, "What a conversation is made of").
//!
//! With Reduce Motion each stands still as it is once it is there. Nothing
//! here asks for a frame while it is at rest, and what turns for as long as
//! something works asks only while it is in sight.

use std::collections::HashMap;

use dear_imgui_rs::Ui;

use super::tokens::{self as t, size};
use super::touch::{end_at, fill, mid, text, within};
use crate::theme::motion::{self, MAX_STEP, blend};
use crate::theme::{self, Paint};

/// How long a new thing takes to rise into place, in seconds, and how far it
/// comes up meanwhile.
pub(crate) const RISE: f32 = 0.3;
const RISES: f32 = 10.0;
/// How long one line takes to take the place of another, and how far the
/// two go.
const SWAP: f32 = 0.39;
const SWAPS: f32 = 16.0;
/// A line stays at least this long, so that steps that are done at once can
/// be read. What came meanwhile is gone past.
const DWELL: f32 = 0.7;
/// The shine: how wide one is with the dark after it, how fast it goes, in
/// points a second, and where it begins, peaks and ends.
const SHINE: f32 = 260.0;
const SHINE_SPEED: f32 = 190.0;
const SHINE_AT: [f32; 3] = [0.38, 0.5, 0.62];
/// The dots along a box: how many, one's size, how long one takes across and
/// how far behind the one before it the next is.
const DOTS: usize = 5;
const DOT: [f32; 2] = [4.0, 3.0];
const DOT_TIME: f32 = 2.2;
const DOT_BEHIND: f32 = 0.055;
/// How far the two arcs of the ring turn in a second, in degrees.
const TURNS: [f32; 2] = [200.0, -130.0];
const ARC: f32 = 120.0;

/// Quick at first and slow as it arrives: 0 to 1.
pub(crate) fn ease(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}

/// The clock of what turns, which stands still with Reduce Motion.
fn clock(ui: &Ui) -> f32 {
    if motion::reduced() { 0.0 } else { (ui.time() % 3600.0) as f32 }
}

/// Another frame, for what goes on for as long as it is shown.
fn goes_on(ui: &Ui, a: [f32; 2], b: [f32; 2]) {
    if !motion::reduced() && ui.is_rect_visible_min_max(a, b) {
        crate::perf::keep_animating("assistant");
    }
}

#[derive(Clone, Copy, Debug)]
struct Way {
    at: f32,
    /// The frame it was last moved on.
    frame: usize,
    /// How tall the thing was that rose, as it was last drawn.
    tall: f32,
}

/// How far each of a page's things is on its way, by a name the page gives
/// it. The page keeps this, not the theme's table: that one forgets what was
/// out of sight for a frame, and a thing that is scrolled to again must not
/// arrive again.
#[derive(Debug, Default)]
pub(crate) struct Ways(HashMap<String, Way>);

impl Ways {
    /// How far the new thing `name` has come, 0 to 1 over `secs` from when
    /// it was first asked for.
    pub(crate) fn arrive(&mut self, ui: &Ui, name: &str, secs: f32) -> f32 {
        self.step(name, 0.0, 1.0, secs, ui.io().delta_time(), ui.frame_count())
    }

    /// How far `name` is towards being `on`. What is asked for the first
    /// time is there already.
    pub(crate) fn turn(&mut self, ui: &Ui, name: &str, on: bool, secs: f32) -> f32 {
        let to = f32::from(u8::from(on));
        self.step(name, to, to, secs, ui.io().delta_time(), ui.frame_count())
    }

    /// `name` was here before: it does not arrive.
    pub(crate) fn here(&mut self, name: &str) {
        self.0.insert(name.to_owned(), Way { at: 1.0, frame: usize::MAX, tall: 0.0 });
    }

    /// Whether `name` was asked for, or put here, before.
    pub(crate) fn knows(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    fn step(&mut self, name: &str, from: f32, to: f32, secs: f32, dt: f32, frame: usize) -> f32 {
        if !self.0.contains_key(name) {
            self.0.insert(name.to_owned(), Way { at: from, frame: usize::MAX, tall: 0.0 });
        }
        let Some(way) = self.0.get_mut(name) else { return to };
        if motion::reduced() || secs <= 0.0 {
            way.at = to;
            return to;
        }
        if way.frame != frame && way.at != to {
            let by = dt.clamp(0.0, MAX_STEP) / secs;
            way.at = if to > way.at { (way.at + by).min(to) } else { (way.at - by).max(to) };
        }
        way.frame = frame;
        if way.at != to {
            crate::perf::keep_drawing("assistant");
        }
        way.at
    }

    /// How tall `name` was when it was last drawn, and how tall it is now.
    pub(crate) fn tall(&self, name: &str) -> f32 {
        self.0.get(name).map_or(0.0, |way| way.tall)
    }

    pub(crate) fn keep_tall(&mut self, name: &str, tall: f32) {
        if let Some(way) = self.0.get_mut(name) {
            way.tall = tall;
        }
    }
}

/// `body` at the cursor, `at` of the way there: it takes that much of its
/// height, comes up from under, and shows through a veil of the `ground` it
/// stands on. `known` is how tall it was the last time ([`Ways::tall`]), and
/// the answer how tall all of it is now. The cursor is left under what there
/// is of it. Buttons keep their own colours, which they would not under a
/// style's opacity.
pub(crate) fn rise(ui: &Ui, at: f32, known: f32, width: f32, ground: [f32; 4], body: impl FnOnce()) -> f32 {
    let [x, y] = ui.cursor_screen_pos();
    if at >= 1.0 {
        ui.group(body);
        let tall = ui.item_rect_max()[1] - y;
        end_at(ui, [x, y + tall]);
        return tall;
    }
    let k = ease(at);
    let foot = y + known * k;
    let tall = within([x + width, foot], || {
        ui.with_clip_rect([x - 1.0, y], [x + width + 1.0, foot.max(y + 1.0)], true, || {
            ui.set_cursor_screen_pos([x, y + RISES * (1.0 - k)]);
            ui.group(body);
            let tall = ui.item_rect_size()[1];
            fill(&theme::paint(), [x - 1.0, y], [x + width + 1.0, foot], theme::faded(ground, 1.0 - k));
            tall
        })
    });
    end_at(ui, [x, y + tall * k]);
    tall
}

/// One line at a time: the words that were there go up and out as the new
/// ones come in from under.
#[derive(Debug, Default)]
pub(crate) struct Swap {
    was: String,
    now: String,
    /// Seconds since `now` came.
    since: f32,
}

impl Swap {
    /// `words` are what it says from now on, `dt` seconds after the last
    /// time. The first are there at once.
    fn say(&mut self, words: &str, dt: f32, still: bool) {
        self.since += dt.max(0.0);
        if self.now == words {
            return;
        }
        if self.now.is_empty() || still {
            (self.was, self.now, self.since) = (String::new(), words.to_owned(), SWAP);
        } else if self.since >= DWELL {
            (self.was, self.now, self.since) = (std::mem::take(&mut self.now), words.to_owned(), 0.0);
        }
    }

    /// Forget what it said: another thing works.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Draw it in a row `tall` from `at`, `room` wide, the words that are
    /// there with the shine over them.
    pub(crate) fn show(&mut self, ui: &Ui, at: [f32; 2], tall: f32, room: f32, words: &str) {
        let still = motion::reduced();
        self.say(words, ui.io().delta_time().clamp(0.0, MAX_STEP), still);
        if self.now != words {
            crate::perf::keep_drawing("assistant");
        }
        let f = ease(self.since / SWAP);
        let dl = theme::paint();
        let _clip = dl.clip(at, [at[0] + room, at[1] + tall]);
        if f < 1.0 && !self.was.is_empty() {
            crate::perf::keep_drawing("assistant");
            text(ui, &dl, at[0], at[1] - SWAPS * f, tall, room, theme::faded(t::SHINE, 1.0 - f), &self.was);
        }
        shine(ui, &dl, [at[0], at[1] + SWAPS * (1.0 - f)], tall, room, f, &self.now);
    }
}

/// How bright the shine is `x` points along a line at `time`, 0 to 1.
fn bright(x: f32, time: f32) -> f32 {
    let at = (x - time * SHINE_SPEED).rem_euclid(SHINE) / SHINE;
    let [from, peak, to] = SHINE_AT;
    if at <= peak { ((at - from) / (peak - from)).clamp(0.0, 1.0) } else { ((to - at) / (to - peak)).clamp(0.0, 1.0) }
}

/// `words` in a row `tall` from `at`, with a light that goes over them. They
/// are drawn whole in one ink, and the letters under the light once more.
pub(crate) fn shine(ui: &Ui, dl: &Paint, at: [f32; 2], tall: f32, room: f32, seen: f32, words: &str) {
    let ink = if motion::reduced() { t::LABEL } else { t::SHINE };
    let wide = text(ui, dl, at[0], at[1], tall, room, theme::faded(ink, seen), words);
    if motion::reduced() {
        return;
    }
    goes_on(ui, at, [at[0] + wide, at[1] + tall]);
    let shown = super::words::fit(ui, words, room);
    let top = super::words::text_top(ui, at[1], tall);
    let time = clock(ui);
    let mut x = 0.0;
    for (from, letter) in shown.char_indices() {
        let end = from + letter.len_utf8();
        let next = ui.calc_text_size(&shown[..end])[0];
        let light = bright((x + next) * 0.5, time);
        if light > 0.0 && !letter.is_whitespace() {
            dl.add_text([at[0] + x, top], theme::ink(theme::faded(t::SHINE_PEAK, light * seen)), &shown[from..end]);
        }
        x = next;
    }
}

/// The ring round a smaller one, turning against each other, in a box of
/// [`size::ICON`] at `at`: something works.
pub(crate) fn ring(ui: &Ui, at: [f32; 2]) {
    let dl = theme::paint();
    let side = size::ICON;
    goes_on(ui, at, at.map(|v| v + side));
    let middle = at.map(|v| v + side * 0.5);
    let by = side / 16.0;
    dl.add_circle(middle, 6.0 * by, theme::ink(t::RING_TRACK)).thickness(1.6 * by).build();
    for (turns, radius, thick, ink) in [(TURNS[0], 6.0, 1.8, t::LINK), (TURNS[1], 2.8, 1.3, t::RING_INNER)] {
        let from = (clock(ui) * turns).rem_euclid(360.0).to_radians();
        dl.add_arc(middle, radius * by, from, from + ARC.to_radians(), theme::ink(ink), thick * by);
    }
}

/// Where dot `n` is at `time`, 0 to 1 along its way: quick at the ends and
/// slow in the middle, so that they come together there. None while it is
/// off either end.
fn dot(n: usize, time: f32) -> Option<f32> {
    let p = (time / DOT_TIME - n as f32 * DOT_BEHIND).rem_euclid(1.0);
    let x = if p < 0.5 { 0.5 * (1.0 - (1.0 - p * 2.0).powf(2.2)) } else { 0.5 + 0.5 * (p * 2.0 - 1.0).powf(2.2) };
    (0.02..0.98).contains(&p).then_some(x)
}

/// Five dots that run along the top edge of a box from `at`, `wide` across:
/// an answer is under way. Held still they stand together in the middle.
pub(crate) fn dots(ui: &Ui, at: [f32; 2], wide: f32) {
    let dl = theme::paint();
    let end = [at[0] + wide, at[1] + DOT[1]];
    goes_on(ui, at, end);
    let _clip = dl.clip(at, end);
    for n in 0..DOTS {
        let x = match motion::reduced() {
            true => Some(wide * 0.5 + (n as f32 - (DOTS as f32 - 1.0) * 0.5) * 2.0 * DOT[0]),
            false => dot(n, clock(ui)).map(|x| x * wide),
        };
        if let Some(x) = x {
            fill(&dl, [at[0] + x, at[1]], [at[0] + x + DOT[0], end[1]], t::LINK);
        }
    }
}

/// One of the small bars under what works now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bar {
    Done,
    /// It did not work.
    Bad,
    /// It is under way.
    Now,
}

const BAR: [f32; 2] = [12.0, 3.0];
const BAR_GAP: f32 = 3.0;

/// How tall the row of [`bars`] is.
pub(crate) const BARS: f32 = 8.0;

/// A bar for each step, in a row [`BARS`] tall from `at`. `grown` is how far
/// the last has come out. Where there are more than fit, the last are shown.
pub(crate) fn bars(ui: &Ui, at: [f32; 2], room: f32, all: &[Bar], grown: f32) {
    let fit = (((room + BAR_GAP) / (BAR[0] + BAR_GAP)) as usize).max(1);
    let all = &all[all.len().saturating_sub(fit)..];
    let dl = theme::paint();
    let y = mid(at[1], BARS, BAR[1]);
    for (n, bar) in all.iter().enumerate() {
        let x = at[0] + n as f32 * (BAR[0] + BAR_GAP);
        let last = n + 1 == all.len();
        let wide = if last { BAR[0] * ease(grown) } else { BAR[0] };
        let ink = match bar {
            Bar::Done => t::STEP_BAR,
            Bar::Bad => t::GOLD,
            Bar::Now if motion::reduced() => t::LINK,
            Bar::Now => blend(t::PANE, t::LINK, 0.6 + 0.4 * (clock(ui) * 6.0).sin()),
        };
        fill(&dl, [x, y], [x + wide, y + BAR[1]], ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table every test of motion shares is this thread's own.
    fn moving<T>(body: impl FnOnce() -> T) -> T {
        motion::force_reduced(Some(false));
        let out = body();
        motion::force_reduced(None);
        out
    }

    #[test]
    fn a_new_thing_arrives_once_and_what_was_here_does_not() {
        moving(|| {
            let mut ways = Ways::default();
            ways.here("old");
            assert_eq!(ways.step("old", 0.0, 1.0, RISE, 0.016, 1), 1.0);
            let first = ways.step("new", 0.0, 1.0, RISE, 0.03, 1);
            assert!(first > 0.0 && first < 0.2);
            assert_eq!(ways.step("new", 0.0, 1.0, RISE, 0.03, 1), first, "asked twice in a frame it moves once");
            for frame in 2..20 {
                ways.step("new", 0.0, 1.0, RISE, 0.03, frame);
            }
            // Out of sight for a while, it is still there.
            assert_eq!(ways.step("new", 0.0, 1.0, RISE, 0.03, 900), 1.0);
            assert!(ways.knows("new") && !ways.knows("other"));
        });
    }

    #[test]
    fn a_fold_goes_both_ways_from_where_it_is() {
        moving(|| {
            let mut ways = Ways::default();
            assert_eq!(ways.step("fold", 1.0, 1.0, RISE, 0.03, 1), 1.0, "it is as it is found");
            let half = ways.step("fold", 0.0, 0.0, RISE, 0.03, 2);
            assert!(half < 1.0 && half > 0.8);
            assert!(ways.step("fold", 1.0, 1.0, RISE, 0.03, 3) > half);
        });
    }

    #[test]
    fn held_still_everything_is_there_at_once() {
        motion::force_reduced(Some(true));
        let mut ways = Ways::default();
        assert_eq!(ways.step("new", 0.0, 1.0, RISE, 0.0, 1), 1.0);
        assert_eq!(ways.step("new", 0.0, 0.0, RISE, 0.0, 2), 0.0);
        motion::force_reduced(None);
    }

    #[test]
    fn a_line_stays_long_enough_to_be_read_and_what_came_meanwhile_is_gone_past() {
        let mut line = Swap::default();
        line.say("One", 0.0, false);
        assert_eq!((line.now.as_str(), ease(line.since / SWAP)), ("One", 1.0));
        line.since = DWELL;
        line.say("Two", 0.0, false);
        assert_eq!((line.was.as_str(), line.now.as_str(), line.since), ("One", "Two", 0.0));
        line.say("Three", 0.1, false);
        assert_eq!(line.now, "Two");
        line.say("Four", DWELL, false);
        assert_eq!((line.was.as_str(), line.now.as_str()), ("Two", "Four"));
        line.say("Five", 0.0, true);
        assert_eq!((line.was.as_str(), line.now.as_str()), ("", "Five"), "held still it is there at once");
    }

    #[test]
    fn the_light_goes_over_the_words_and_comes_again() {
        assert!((bright(130.0, 0.0) - 1.0).abs() < 1e-3);
        assert_eq!((bright(0.0, 0.0), bright(250.0, 0.0)), (0.0, 0.0));
        let later = SHINE / SHINE_SPEED;
        assert!((bright(130.0, later) - 1.0).abs() < 1e-2, "one length on it is where it was");
    }

    #[test]
    fn the_dots_follow_each_other_and_leave_at_the_ends() {
        assert_eq!(dot(0, 0.0), None);
        let mut was = 0.0;
        for n in 1..20 {
            let x = dot(0, DOT_TIME * n as f32 / 20.0).unwrap();
            assert!(x > was && x < 1.0);
            was = x;
        }
        assert!(dot(1, 1.1).unwrap() < dot(0, 1.1).unwrap());
    }
}
