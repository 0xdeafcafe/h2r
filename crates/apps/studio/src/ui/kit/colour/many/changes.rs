//! What is done to the ticked ones: a wheel with all of them on it, and
//! under it what pulls them together, what moves them all, a gradient laid
//! over them from dark to light, and what is left alone.

use std::cell::Cell;

use dear_imgui_rs::{Key, MouseCursor, Ui};
use key_curves::{Curve, Ease, Key as Stop, Keyed};

use super::shift::{BRIGHTEST, READY, Ramp, Shift, ink};
use super::{Open, Own, Told, plain_ramp, with};
use crate::theme;
use crate::ui::kit::button::{Button, Tone, tick};
use crate::ui::kit::colour::field::ColourField;
use crate::ui::kit::colour::gradient::{Along, Gradient};
use crate::ui::kit::colour::value::{Colour, Kept, from_hsv, to_hsv};
use crate::ui::kit::colour::wheel;
use crate::ui::kit::field::{Change, Number};
use crate::ui::kit::form::{Property, band};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, line, scroll, text, tight, touch};

/// The floating window's height for it.
pub(super) const FLOATS: f32 = 420.0;
/// The wheel, and the room round it.
const RADIUS: f32 = 80.0;
const ROUND: f32 = 12.0;
/// How near a dot the pointer takes hold of it.
const NEAR: f32 = 7.0;
/// How far a gradient or a colour goes once one is picked.
const FAR: f32 = 0.6;
/// The gradients' names before their bars.
const NAME_W: f32 = 88.0;

/// What the pointer has hold of on the wheel.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hand {
    /// All of them, from this hue and richness, with the bars as they were.
    All { from: [f32; 2], hue: f32, saturation: f32 },
    /// One, which goes alone.
    One(usize),
    /// The place they are pulled towards.
    Towards,
}

thread_local! {
    static HAND: Cell<Option<Hand>> = const { Cell::new(None) };
}

/// What is done to them, over the room a screen's pane has.
pub(crate) fn changes(ui: &Ui, room: [f32; 2]) {
    with(ui, |ui, o| o.changes(ui, room));
}

/// Ready-made gradient `n` laid `how_far`, or far enough to see.
pub(super) fn ready(n: usize, how_far: f32) -> Ramp {
    let stops = READY.get(n).map_or(&[][..], |(_, stops)| stops);
    let stops = stops.iter().map(|(at, c)| ((at / BRIGHTEST) as f32, ink(*c))).collect();
    Ramp { stops, how_far: if how_far > 0.0 { how_far } else { FAR } }
}

/// `ramp` as its field edits it.
fn curve(ramp: &Ramp) -> Keyed<[f32; 3]> {
    let keys: Vec<_> = ramp.stops.iter().map(|(at, c)| Stop::eased(f64::from(*at) * BRIGHTEST, *c, Ease::Linear)).collect();
    Curve::new(keys).map_or_else(|_| plain_ramp(), Keyed::Curve)
}

/// How far to turn and to enrich for a pull on the wheel from `from` to
/// `to`: the short way round.
fn pull(from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    let turn = (to[0] - from[0] + 0.5).rem_euclid(1.0) - 0.5;
    [turn * 360.0, to[1] - from[1]]
}

/// A bar of the form, with its mark. `usual` is where it does nothing.
#[allow(clippy::too_many_arguments)]
fn number(ui: &Ui, id: &str, tip: Tip<'_>, usual: f32, value: &mut f32, ends: [f32; 2], decimals: usize, unit: &str, off: Option<&str>) {
    let change = if *value == usual { Change::None } else { Change::Everywhere };
    let was = format!("{usual:.decimals$}{unit}");
    let row = Property { id, tip, change, was: &was, off, ..Property::default() };
    let hit = row.show(ui, |w, _| {
        Number::new(id, tip, w).ends(ends).step((ends[1] - ends[0]) / 200.0, decimals).unit(unit).off(off).show(ui, value);
    });
    if hit.reset {
        *value = usual;
    }
}

/// [`number`] for a share, said in hundredths.
fn share(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut f32, least: f32, off: Option<&str>) {
    let mut hundredths = (*value * 100.0).round();
    let was = hundredths;
    number(ui, id, tip, 0.0, &mut hundredths, [least, 100.0], 0, "%", off);
    if hundredths != was {
        *value = hundredths / 100.0;
    }
}

/// A box of the form with its name before it, and what it means after.
fn flag(ui: &Ui, id: &str, tip: Tip<'_>, says: &str, on: &mut bool) {
    Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        let [x, y] = ui.cursor_screen_pos();
        tick(ui, id, &tip, on, None);
        let left = size::CHECK + space::TAB;
        text(ui, &theme::paint(), x + left, y, size::FIELD, (w - left).max(0.0), t::DIM, says);
    });
}

impl Open {
    /// The bars set to what a picture was recoloured with.
    pub(super) fn take_up(&mut self, kept: Shift) {
        self.ramp = if kept.ramp.stops.is_empty() { plain_ramp() } else { curve(&kept.ramp) };
        self.shift = kept;
    }

    /// Answers what was pressed at the foot, if anything was.
    pub(super) fn changes(&mut self, ui: &Ui, room: [f32; 2]) -> Option<Told> {
        let mut told = None;
        let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0; 2]));
        self.trying = None;
        let foot = size::BUTTON + 2.0 * space::EDGE;
        scroll(ui, "##colour-many-changes", [room[0], (room[1] - foot).max(1.0)], || {
            self.wheel(ui);
            self.bands(ui);
        });
        let [x, y] = ui.cursor_screen_pos();
        let moved = self.moved();
        let off = (moved == 0).then_some("Nothing is changed");
        let words = format!("Keep {moved} {}", if moved == 1 { "change" } else { "changes" });
        let back = Button::new("colour-many-back", "Put back", "Every one as it was").key(Bound::Own("Esc")).off(off);
        let keep = Button::new("colour-many-keep", &words, "Keeps the changes, as one step of Undo").tone(Tone::Primary).key(Bound::Own("Return")).off(off);
        let right = x + room[0] - space::EDGE;
        let keep_x = right - keep.natural(ui);
        ui.set_cursor_screen_pos([keep_x - space::EDGE - back.natural(ui), y + space::EDGE]);
        if back.show(ui) {
            self.put_back();
        }
        ui.set_cursor_screen_pos([keep_x, y + space::EDGE]);
        if keep.show(ui) {
            told = Some(Told::Keep);
        }
        end_at(ui, [x, y + foot]);
        told
    }

    /// The wheel: a dot for each ticked one, with a line from where it was.
    fn wheel(&mut self, ui: &Ui) {
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0];
        let tip = Tip::new("Every ticked colour", "Drag to turn them all. Drag a dot to move that one alone. With Shift they are pulled towards that place")
            .key(Bound::Own("Left, Right turn the hue. Up, Down lighter, darker"));
        ui.set_cursor_screen_pos([x + (w * 0.5 - RADIUS).floor(), y + ROUND]);
        let on = tight(ui, || touch(ui, "##colour-many-wheel", [2.0 * RADIUS; 2], &tip));
        let centre = [on.min[0] + RADIUS, on.min[1] + RADIUS];
        let r = RADIUS - 1.0;
        let shift = self.last.0.clone();
        let at = |c: Colour| {
            let [h, s, _] = to_hsv(c.shown);
            wheel::place(centre, r, [h, s])
        };
        let dots: Vec<_> = (0..self.items.len())
            .filter(|n| self.on[*n] || self.own[*n] != Own::With)
            .map(|n| (n, at(self.was(n)), self.to_be(n, &shift)))
            .collect();
        if on.hovered || on.held {
            ui.set_mouse_cursor(Some(MouseCursor::Hand));
        }
        let live = theme::posed().is_none();
        let pointer = ui.io().mouse_pos();
        let here = wheel::of([pointer[0] - centre[0], pointer[1] - centre[1]], r, 0.0);
        if live && on.pressed {
            let far = |p: [f32; 2]| (p[0] - pointer[0]).hypot(p[1] - pointer[1]);
            // A picture is many colours: its dot goes with the others.
            let own = dots.iter().filter(|(n, ..)| !self.items[*n].picture && self.items[*n].off.is_none());
            let near = own.map(|(n, _, now)| (*n, far(at(*now)))).filter(|(_, d)| *d <= NEAR).min_by(|a, b| a.1.total_cmp(&b.1));
            HAND.set(Some(match near {
                _ if ui.io().key_shift() => Hand::Towards,
                Some((n, _)) => Hand::One(n),
                None => Hand::All { from: here, hue: self.shift.hue, saturation: self.shift.saturation },
            }));
        }
        if !on.held {
            HAND.set(None);
        } else if live && let Some(hand) = HAND.get() {
            self.steer(ui, hand, here);
        }
        let arrow = |more, less| f32::from(i8::from(on.key(ui, more)) - i8::from(on.key(ui, less))) * if ui.io().key_shift() { 0.1 } else { 1.0 };
        self.shift.hue = turned(self.shift.hue + 5.0 * arrow(Key::RightArrow, Key::LeftArrow));
        self.shift.brightness = (self.shift.brightness + 0.05 * arrow(Key::UpArrow, Key::DownArrow)).clamp(-1.0, 1.0);

        let dl = theme::paint();
        wheel::face(&dl, centre, r, 1.0);
        if shift.toward.how_far > 0.0 {
            let to = at(Colour::plain(shift.toward.colour));
            dl.add_arc(to, 9.0, 0.0, std::f32::consts::TAU, [0.0, 0.0, 0.0, 0.8], 2.0);
        }
        for (_, from, now) in &dots {
            let to = at(*now);
            dl.add_line(*from, to, [0.0, 0.0, 0.0, 0.75]).thickness(1.5).build();
            dl.add_circle(*from, 2.5, [0.0, 0.0, 0.0, 0.85]).build();
        }
        for (n, _, now) in &dots {
            let to = at(*now);
            wheel::spot(&dl, to, now.shown);
            if self.picked == Some(*n) {
                dl.add_arc(to, 8.0, 0.0, std::f32::consts::TAU, t::ACCENT, 2.0);
            }
        }
        on.ring(ui, &dl, false);
        end_at(ui, [x, y + 2.0 * RADIUS + 2.0 * ROUND - space::ICON]);
    }

    fn steer(&mut self, ui: &Ui, hand: Hand, here: [f32; 2]) {
        match hand {
            Hand::All { from, hue, saturation } => {
                if !ui.is_mouse_dragging(dear_imgui_rs::MouseButton::Left) {
                    return;
                }
                let [turn, richer] = pull(from, here);
                (self.shift.hue, self.shift.saturation) = (turned(hue + turn).round(), (saturation + richer).clamp(-1.0, 1.0));
            }
            Hand::One(n) => {
                if !ui.is_mouse_dragging(dear_imgui_rs::MouseButton::Left) {
                    return;
                }
                let now = self.to_be(n, &self.shift);
                let [_, _, v] = to_hsv(now.shown);
                self.own[n] = Own::Colour(Colour { shown: from_hsv([here[0], here[1], v]), ..now });
            }
            Hand::Towards => {
                self.shift.toward.colour = from_hsv([here[0], here[1], 1.0]);
                if self.shift.toward.how_far == 0.0 {
                    self.shift.toward.how_far = FAR;
                }
            }
        }
    }

    fn band(&mut self, ui: &Ui, n: usize, id: &str, words: &str) -> bool {
        band(ui, id, words, "", &mut self.bands[n]);
        let open = self.bands[n];
        if open {
            ui.dummy([1.0, space::ICON]);
        }
        open
    }

    fn bands(&mut self, ui: &Ui) {
        let ticked = |o: &Open, of: &dyn Fn(&super::Item) -> bool| o.items.iter().zip(&o.on).any(|(i, on)| *on && of(i));
        let colours = ticked(self, &|i| !i.picture);
        let strong = ticked(self, &|i| i.most > 1.0);
        let apart = || ui.dummy([1.0, space::ICON]);
        if self.band(ui, 0, "colour-many-together", "Pull together") {
            let toward = &mut self.shift.toward;
            let tip = Tip::new("Towards", "The colour they are pulled to. A picture keeps its lights and darks");
            let change = if toward.how_far > 0.0 { Change::Everywhere } else { Change::None };
            let row = Property { id: "colour-many-towards", tip, change, was: "none", ..Property::default() };
            let mut picked = false;
            let hit = row.show(ui, |w, _| picked = ColourField::new("colour-many-toward", tip, w, Kept::Screen).show(ui, &mut toward.colour).changed);
            if picked && toward.how_far == 0.0 {
                toward.how_far = FAR;
            }
            if hit.reset {
                toward.how_far = 0.0;
            }
            share(ui, "colour-many-far", Tip::new("How far", "From not at all to all the way"), &mut toward.how_far, 0.0, None);
            let tip = Tip::new("Keep brightness", "Each stays as light as it was and only takes the colour");
            flag(ui, "colour-many-keeps", tip, "", &mut toward.keep_brightness);
            apart();
        }
        if self.band(ui, 1, "colour-many-move", "Move them all") {
            let s = &mut self.shift;
            number(ui, "colour-many-hue", Tip::new("Hue", "Turns every one by the same, round the wheel"), 0.0, &mut s.hue, [-180.0, 180.0], 0, "\u{b0}", None);
            share(ui, "colour-many-rich", Tip::new("Rich", "Nearer to grey, or to the plain colour"), &mut s.saturation, -100.0, None);
            share(ui, "colour-many-light", Tip::new("Light", "Up to four times darker or lighter"), &mut s.brightness, -100.0, None);
            let off = (!colours).then_some("A picture is made warmer with Towards");
            share(ui, "colour-many-warm", Tip::new("Warmth", "Cooler as a clear sky, or warmer as a candle. Pictures take a colour from Towards"), &mut s.warmth, -100.0, off);
            let off = (!strong).then_some("Tick a light: a painted colour stops at white");
            number(ui, "colour-many-strong", Tip::new("Strength", "How many times as strong the lights are"), 1.0, &mut s.strength, [0.0, 4.0], 2, "\u{d7}", off);
            apart();
        }
        if self.band(ui, 2, "colour-many-ramp", "Dark to light") {
            self.gradient(ui);
            apart();
        }
        if self.band(ui, 3, "colour-many-leave", "Leave alone") {
            let [greys, teams] = &mut self.leave;
            flag(ui, "colour-many-greys", Tip::new("Greys", "Leaves what has next to no colour as it is"), "", greys);
            let tip = Tip::new("Team colours", "Leaves what has red or blue in its name as it is: it tells the teams apart");
            flag(ui, "colour-many-teams", tip, "red and blue stay", teams);
            apart();
        }
        if self.band(ui, 4, "colour-many-ready", "Ready-made") {
            for n in 0..READY.len() {
                self.ready(ui, n);
            }
            apart();
        }
    }

    /// Its colours are laid by how light each pixel or colour is.
    fn gradient(&mut self, ui: &Ui) {
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        let w = ui.content_region_avail()[0] - space::EDGE;
        let tip = Tip::new("Dark to light", "The colour laid on the darkest, the lightest and those between");
        let along = Along { name: "Lightness", ends: [0.0, BRIGHTEST], unit: "%", step: 1.0, decimals: 0, clock: false };
        let hit = Gradient { along, ..Gradient::new("colour-many-gradient", tip, w) }.show(ui, &mut self.ramp);
        let y = ui.cursor_screen_pos()[1];
        end_at(ui, [x, y]);
        if hit.changed && self.shift.ramp.how_far == 0.0 {
            self.shift.ramp.how_far = FAR;
        }
        let mut far = self.shift.ramp.how_far;
        share(ui, "colour-many-ramp-far", Tip::new("How far", "From not at all to these colours alone"), &mut far, 0.0, None);
        self.shift.ramp = if far > 0.0 { Ramp::along(&self.ramp, far) } else { Ramp::default() };
    }

    /// Under the pointer the level wears it; a press keeps it on.
    fn ready(&mut self, ui: &Ui, n: usize) {
        let (name, stops) = READY[n];
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0];
        let tip = Tip::new(name, "Lays it from dark to light over the ticked ones. They wear it while the pointer is here");
        let on = tight(ui, || touch(ui, &format!("##colour-many-ready-{n}"), [w, size::BAND], &tip));
        let dl = theme::paint();
        fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::BUTTON_PRESS));
        text(ui, &dl, x + space::EDGE, y, size::BAND, NAME_W, t::LABEL, name);
        let (a, b) = ([x + space::EDGE + NAME_W, y + 5.0], [x + w - space::EDGE, y + size::BAND - 5.0]);
        let place = |at: f64| a[0] + (b[0] - a[0]) * (at / BRIGHTEST) as f32;
        for pair in stops.windows(2) {
            dl.add_rect_across([place(pair[0].0), a[1]], [place(pair[1].0), b[1]], wheel::whole(ink(pair[0].1)), wheel::whole(ink(pair[1].1)));
        }
        line(&dl, a, b, t::FIELD_LINE);
        on.ring(ui, &dl, false);
        end_at(ui, [x, y + size::BAND]);
        if on.clicked {
            let ramp = ready(n, self.shift.ramp.how_far);
            self.ramp = curve(&ramp);
            self.shift.ramp = ramp;
        } else if on.hovered && theme::posed().is_none() && !ui.is_mouse_down(dear_imgui_rs::MouseButton::Left) {
            self.trying = Some(n);
        }
    }
}

/// Degrees from a half turn back to a half turn on.
fn turned(hue: f32) -> f32 {
    if (-180.0..=180.0).contains(&hue) { hue } else { (hue + 180.0).rem_euclid(360.0) - 180.0 }
}

#[cfg(test)]
mod tests {
    use super::super::shift::STOPS;
    use super::*;

    #[test]
    fn a_pull_goes_the_short_way_round() {
        let [turn, richer] = pull([0.95, 0.2], [0.05, 0.7]);
        assert!((turn - 36.0).abs() < 1e-3 && (richer - 0.5).abs() < 1e-6);
        assert!((pull([0.05, 0.5], [0.95, 0.5])[0] + 36.0).abs() < 1e-3);
        assert_eq!((turned(180.0), turned(190.0), turned(-200.0)), (180.0, -170.0, 160.0));
    }

    /// The field gives back the stops it was given.
    #[test]
    fn a_ready_made_gradient_goes_into_the_field_and_out_the_same() {
        for n in 0..READY.len() {
            let ramp = ready(n, 0.0);
            assert_eq!(ramp.how_far, FAR);
            let back = Ramp::along(&curve(&ramp), FAR);
            assert_eq!(back.stops.len(), ramp.stops.len());
            assert!(back.stops.iter().zip(&ramp.stops).all(|(a, b)| (a.0 - b.0).abs() < 1e-6 && a.1 == b.1));
        }
        assert_eq!(ready(0, 0.3).how_far, 0.3, "as far as it was set to go");
        assert!(READY.iter().all(|(_, stops)| stops.len() <= STOPS));
    }
}
