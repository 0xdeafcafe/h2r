//! Many colours changed together: the ones a tag, a level or an effect
//! has, ticked or not, and four bars that shift the hue, the saturation,
//! the brightness and the warmth of the ticked ones at once.
//!
//! Every shift is from what each colour was when the pane opened, so going
//! back to the middle of a bar goes back to the colours. The kit does not
//! know what they belong to: it is handed them ([`open`]) and says what
//! each is to be ([`told`]), and Studio's `app::colours` writes them, as
//! one step of Undo.

use std::cell::{Cell, RefCell};

use dear_imgui_rs::{StyleVar, Ui};

use super::pane::floating;
use super::value::{Colour, from_hsv, to_hsv, warmth};
use crate::theme;
use crate::ui::kit::button::{Button, Tone, check};
use crate::ui::kit::field::{Slider, search};
use crate::ui::kit::find::fits;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, line, scroll, text, tight, touch};

const W: f32 = 340.0;
const TALL: f32 = 240.0;
/// White light, and the ends the warmth bar pulls it to, in kelvin.
const WHITE: f32 = 6_600.0;
const PULL: [f32; 2] = [2_200.0, 20_000.0];
/// A whole bar of brightness is this many times lighter or darker.
const LIGHTER: f32 = 4.0;

/// One of the colours.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Item {
    /// What Studio knows it by.
    pub key: String,
    pub name: String,
    /// What it is a part of: its tag's block, the sky, the water.
    pub group: String,
    pub colour: Colour,
    /// How many times stronger than white it can be.
    pub most: f32,
}

/// How far to shift them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Shift {
    /// Degrees round the wheel.
    pub hue: f32,
    /// -1 is grey, 1 as strong a colour as there is.
    pub saturation: f32,
    /// -1 is a quarter as bright, 1 four times.
    pub brightness: f32,
    /// -1 is cooler, 1 warmer.
    pub warmth: f32,
}

impl Shift {
    /// `c` shifted, no stronger than `most`. No shift is `c` to the bit,
    /// and how much of it there is never changes.
    pub(crate) fn of(self, c: Colour, most: f32) -> Colour {
        let mut out = c;
        if self.warmth != 0.0 {
            let to = if self.warmth > 0.0 { PULL[0] } else { PULL[1] };
            let kelvin = WHITE * (to / WHITE).powf(self.warmth.abs().min(1.0));
            let (tint, white) = (warmth(kelvin), warmth(WHITE));
            let [_, _, v] = to_hsv(out.shown);
            let pulled = [0, 1, 2].map(|i| out.shown[i] * tint[i] / white[i].max(1e-3));
            let [h, s, _] = to_hsv(pulled);
            // As bright as it was: the bar under it is for that.
            out.shown = from_hsv([h, s, v]);
        }
        if self.hue != 0.0 || self.saturation != 0.0 {
            let [h, s, v] = to_hsv(out.shown);
            let k = self.saturation.clamp(-1.0, 1.0);
            // A grey has no hue to be stronger in.
            let s = if k < 0.0 { s * (1.0 + k) } else if s > 0.0 { s + (1.0 - s) * k } else { 0.0 };
            out.shown = from_hsv([h + self.hue / 360.0, s, v]);
        }
        if self.brightness != 0.0 {
            let by = LIGHTER.powf(self.brightness.clamp(-1.0, 1.0));
            let [h, s, v] = to_hsv(out.shown);
            let bright = v * out.strength * by;
            // Past what a screen shows, one that can be is stronger.
            out.strength = bright.clamp(1.0, most.max(1.0));
            out.shown = from_hsv([h, s, (bright / out.strength).min(1.0)]);
        }
        out
    }
}

/// What the pane has to say.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Told {
    /// Each ticked colour's key and what it is to be, and the keys of
    /// those to be as they were.
    Now { to: Vec<(String, Colour)>, back: Vec<String> },
    /// They stay: one step of Undo.
    Keep,
    /// All as they were.
    Back,
}

struct Open {
    title: String,
    items: Vec<Item>,
    on: Vec<bool>,
    shift: Shift,
    typed: String,
    /// What was told last, so the same is not told each frame.
    last: (Shift, Vec<bool>),
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    static AT: Cell<[f32; 2]> = const { Cell::new([360.0, 120.0]) };
    static TOLD: RefCell<Vec<Told>> = const { RefCell::new(Vec::new()) };
}

/// Open the pane on `items`, all of them ticked.
pub(crate) fn open(title: &str, items: Vec<Item>) {
    let on = vec![true; items.len()];
    OPEN.with(|o| *o.borrow_mut() = Some(Open { title: title.to_owned(), last: (Shift::default(), on.clone()), on, items, shift: Shift::default(), typed: String::new() }));
}

pub(crate) fn is_open() -> bool {
    OPEN.with(|o| o.borrow().is_some())
}

/// Close it, telling nothing: what it was on is gone.
pub(crate) fn close() {
    OPEN.with(|o| *o.borrow_mut() = None);
}

/// What was told since the last call.
pub(crate) fn told() -> Vec<Told> {
    TOLD.with(|t| std::mem::take(&mut *t.borrow_mut()))
}

fn tell(what: Told) {
    TOLD.with(|t| t.borrow_mut().push(what));
}

impl Open {
    fn now(&self) -> Told {
        let each = || self.items.iter().zip(&self.on);
        Told::Now {
            to: each().filter(|(_, on)| **on).map(|(i, _)| (i.key.clone(), self.shift.of(i.colour, i.most))).collect(),
            back: each().filter(|(_, on)| !**on).map(|(i, _)| i.key.clone()).collect(),
        }
    }

    fn rows(&mut self, ui: &Ui, wide: f32) {
        let mut group = None;
        let typed = self.typed.trim().to_owned();
        for n in 0..self.items.len() {
            let item = &self.items[n];
            if !typed.is_empty() && fits(&item.name, &typed).or(fits(&item.group, &typed)).is_none() {
                continue;
            }
            let [x, y] = ui.cursor_screen_pos();
            let dl = theme::paint();
            if group.as_ref() != Some(&item.group) {
                text(ui, &dl, x, y, size::ROW, wide, t::DIM, &item.group);
                end_at(ui, [x, y + size::ROW]);
                group = Some(item.group.clone());
            }
            let [x, y] = ui.cursor_screen_pos();
            let tip = Tip::new(&item.name, "Whether it changes with the others");
            let mut on = self.on[n];
            const PAIR: f32 = 64.0;
            {
                let _in = dl.clip([x, y], [x + wide - PAIR - space::ICON, y + size::ROW]);
                tight(ui, || check(ui, &format!("colour-many-{n}"), &tip, &mut on, false, None));
            }
            self.on[n] = on;
            let after = if on { self.shift.of(item.colour, item.most) } else { item.colour };
            let (a, b) = ([x + wide - PAIR, y + 2.0], [x + wide, y + size::ROW - 2.0]);
            let middle = a[0] + PAIR * 0.5;
            fill(&dl, a, [middle, b[1]], item.colour.ink());
            fill(&dl, [middle, a[1]], b, after.ink());
            line(&dl, a, b, t::FIELD_LINE);
            let words = format!("{} to {}", item.colour.words(), after.words());
            ui.set_cursor_screen_pos(a);
            tight(ui, || touch(ui, &format!("##colour-many-pair-{n}"), [PAIR, b[1] - a[1]], &Tip::new(&item.name, "Before and after").note(&words)));
            end_at(ui, [x, y + size::ROW]);
        }
    }

    /// What was pressed at the foot, if anything was.
    fn body(&mut self, ui: &Ui) -> Option<Told> {
        let _apart = ui.push_style_var(StyleVar::ItemSpacing([space::ICON, space::ICON]));
        let tip = Tip::new("Find", "Shows the ones whose name or part has these words");
        search(ui, "colour-many-find", tip, "Find", &mut self.typed, W);
        let ticked = self.on.iter().filter(|on| **on).count();
        if Button::new("colour-many-all", "All", "Ticks every one").tone(Tone::Link).show(ui) {
            self.on.fill(true);
        }
        ui.same_line_with_spacing(0.0, space::EDGE);
        if Button::new("colour-many-none", "None", "Ticks none, to pick a few").tone(Tone::Link).show(ui) {
            self.on.fill(false);
        }
        ui.same_line_with_spacing(0.0, space::EDGE);
        ui.text_colored(t::DIM, format!("{ticked} of {}", self.items.len()));
        {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
            scroll(ui, "##colour-many-rows", [W, TALL], || self.rows(ui, W - 2.0 * space::EDGE));
        }
        let s = &mut self.shift;
        for (id, name, does, ends, unit, by) in [
            ("hue", "Hue", "Turns every hue by the same", [-180.0, 180.0], "\u{b0}", &mut s.hue),
            ("saturation", "Saturation", "Nearer to grey, or to the plain colour", [-1.0, 1.0], "", &mut s.saturation),
            ("brightness", "Brightness", "Up to four times darker or lighter", [-1.0, 1.0], "", &mut s.brightness),
            ("warmth", "Warmth", "Cooler as a clear sky, or warmer as a candle", [-1.0, 1.0], "", &mut s.warmth),
        ] {
            let [x, y] = ui.cursor_screen_pos();
            const NAME: f32 = 76.0;
            text(ui, &theme::paint(), x, y, size::FIELD, NAME, t::LABEL, name);
            ui.set_cursor_screen_pos([x + NAME, y]);
            let id = format!("colour-many-{id}");
            let decimals = if unit.is_empty() { 2 } else { 0 };
            Slider { id: &id, tip: Tip::new(name, does), width: W - NAME, ends, decimals, unit, usual: 0.0, off: None }.show(ui, by);
        }
        let moved = self.shift != Shift::default();
        let off = (!moved || ticked == 0).then_some("Nothing is changed");
        let keep = Button::new("colour-many-keep", "Keep", "Keeps the changes, as one step of Undo").tone(Tone::Primary).off(off).show(ui);
        ui.same_line();
        let back = Button::new("colour-many-back", "Put back", "Every colour as it was").off((!moved).then_some("Nothing is changed")).show(ui);
        if back {
            self.shift = Shift::default();
        }
        keep.then_some(Told::Keep)
    }
}

/// The pane, over every window. Its cross puts the colours back.
pub(super) fn end(ui: &Ui) {
    let Some(mut o) = OPEN.with(|o| o.borrow_mut().take()) else { return };
    let mut at = AT.get();
    let title = o.title.clone();
    let (kept, shut) = floating(ui, "colours", &title, &mut at, W, || o.body(ui));
    AT.set(at);
    if (o.shift, &o.on) != (o.last.0, &o.last.1) {
        o.last = (o.shift, o.on.clone());
        tell(o.now());
    }
    if let Some(kept) = kept.flatten() {
        tell(kept);
    } else if shut {
        tell(Told::Back);
    } else {
        OPEN.with(|open| *open.borrow_mut() = Some(o));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.into_iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    #[test]
    fn no_shift_is_the_colour_to_the_bit() {
        let c = Colour { shown: [0.123, 0.456, 0.789], strength: 3.3, alpha: 0.4 };
        assert_eq!(Shift::default().of(c, 10.0), c);
    }

    #[test]
    fn a_third_of_a_turn_is_red_to_green() {
        let red = Colour::plain([1.0, 0.0, 0.0]);
        assert!(close(Shift { hue: 120.0, ..Shift::default() }.of(red, 1.0).shown, [0.0, 1.0, 0.0]));
        assert!(close(Shift { hue: -120.0, ..Shift::default() }.of(red, 1.0).shown, [0.0, 0.0, 1.0]));
    }

    #[test]
    fn a_grey_stays_grey_however_strong_the_colours_are_made() {
        let grey = Colour::plain([0.4; 3]);
        let more = Shift { saturation: 1.0, hue: 90.0, ..Shift::default() };
        assert!(close(more.of(grey, 1.0).shown, [0.4; 3]));
        let blue = Colour::plain([0.2, 0.4, 0.8]);
        assert!(close(Shift { saturation: -1.0, ..Shift::default() }.of(blue, 1.0).shown, [0.8; 3]));
    }

    /// A light goes over white where it can, and a tag's colour stops at
    /// white.
    #[test]
    fn brighter_goes_into_strength_only_where_there_is_any() {
        let c = Colour::plain([0.5, 0.25, 0.125]);
        let up = Shift { brightness: 1.0, ..Shift::default() };
        let lamp = up.of(c, 100.0);
        assert!((lamp.strength - 2.0).abs() < 1e-4 && close(lamp.shown, [1.0, 0.5, 0.25]));
        let paint = up.of(c, 1.0);
        assert!(paint.strength == 1.0 && close(paint.shown, [1.0, 0.5, 0.25]));
        let down = Shift { brightness: -1.0, ..Shift::default() }.of(lamp, 100.0);
        assert!(down.strength == 1.0 && close(down.shown, [0.5, 0.25, 0.125]), "and back again");
    }

    #[test]
    fn warmer_is_redder_and_as_bright() {
        let c = Colour { alpha: 0.5, ..Colour::plain([0.8, 0.8, 0.8]) };
        let warm = Shift { warmth: 1.0, ..Shift::default() }.of(c, 1.0);
        assert!(warm.shown[0] > warm.shown[1] && warm.shown[1] > warm.shown[2]);
        assert!((warm.shown[0] - 0.8).abs() < 1e-4 && warm.alpha == 0.5);
        let cool = Shift { warmth: -1.0, ..Shift::default() }.of(c, 1.0);
        assert!(cool.shown[2] > cool.shown[0]);
    }

    #[test]
    fn only_the_ticked_ones_are_told_and_the_rest_go_back() {
        let item = |key: &str| Item { key: key.into(), name: key.into(), group: String::new(), colour: Colour::plain([1.0, 0.0, 0.0]), most: 1.0 };
        let o = Open { title: String::new(), items: vec![item("a"), item("b")], on: vec![true, false], shift: Shift { hue: 120.0, ..Shift::default() }, typed: String::new(), last: Default::default() };
        let Told::Now { to, back } = o.now() else { panic!() };
        assert_eq!((to.len(), to[0].0.as_str(), back), (1, "a", vec!["b".to_owned()]));
    }
}
