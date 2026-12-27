//! The picker: a square or a wheel, a bar for each thing a colour is made
//! of, its numbers, and the colour before beside the one after. It opens
//! under a colour's swatch, and the pin makes it a pane that stays while
//! other things are done.
//!
//! There is one at a time. It belongs to the field whose swatch opened it
//! ([`follow`]): in a popup it is drawn by that field, as a pane by
//! [`end`] over every window, and what is picked there goes to the field
//! the next time that draws.

use std::cell::{Cell, RefCell};

use dear_imgui_rs::{Key, MouseButton, MouseCursor, StyleVar, Ui};

use super::gradient::squares;
use super::value::{Colour, Kept, WARMTH, from_hsv, kelvin, parse, to_hsv, warmth};
use super::{dropper, pane, swatches};
use crate::theme::{self, Paint};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::{Change, Input, Number, input};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, end_at, fill, finish, line, text, tight, touch};

/// How wide the picker is, and how tall its square.
const W: f32 = 272.0;
const FIELD_H: f32 = 160.0;
/// The names before the bars, and the numbers after them.
const NAME_W: f32 = 66.0;
const NUMBER_W: f32 = 58.0;
/// What an arrow moves a bar by, of its length; Shift a tenth of it.
const STEP: f32 = 0.01;
/// How far a stored colour can be from the one in hand and still be it: a
/// packed one is a byte to a part.
const SAME: f32 = 0.004;

/// The colour the picker is open on.
#[derive(Clone, Debug)]
struct Open {
    /// The field's swatch.
    id: u32,
    name: String,
    kept: Kept,
    most: f32,
    sheer: bool,
    /// What it was when the picker opened.
    before: Colour,
    /// What it is, as it was picked: a brightness under a strength stays
    /// both, though the numbers kept are one product.
    now: Colour,
    /// Its hue, saturation and brightness: a grey keeps the hue it had.
    hsv: [f32; 3],
    /// It is a pane of its own.
    pinned: bool,
    /// `now` was changed where the field could not see it.
    given: bool,
    /// The frame the field last drew in.
    seen: usize,
    /// Why the field takes nothing now.
    off: Option<String>,
}

/// How the picker is looked at, which stays from one colour to the next.
#[derive(Clone, Copy, Debug)]
struct Look {
    wheel: bool,
    /// Its numbers go to 1, not to 255.
    unit: bool,
    /// The pane's top left.
    at: [f32; 2],
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    static LOOK: Cell<Look> = const { Cell::new(Look { wheel: false, unit: false, at: [80.0, 80.0] }) };
    /// The part last pressed: the arrows are its until another press.
    static HAND: Cell<u32> = const { Cell::new(0) };
}

/// The field that shows a colour, as the picker needs it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Of<'a> {
    pub id: u32,
    pub name: &'a str,
    pub kept: Kept,
    pub most: f32,
    pub sheer: bool,
    pub off: Option<&'a str>,
}

fn near(a: Colour, b: Colour) -> bool {
    let close = |a: f32, b: f32| (a - b).abs() <= SAME;
    a.shown.into_iter().zip(b.shown).all(|(a, b)| close(a, b)) && close(a.strength / b.strength.max(1e-6), 1.0) && close(a.alpha, b.alpha)
}

/// The hue, saturation and brightness of `shown`: what it has none of
/// stays as it `was`.
fn held(was: [f32; 3], shown: [f32; 3]) -> [f32; 3] {
    let [h, s, v] = to_hsv(shown);
    if v <= 0.0 {
        [was[0], was[1], 0.0]
    } else if s <= 0.0 {
        [was[0], 0.0, v]
    } else if h == 0.0 && was[0] >= 1.0 {
        // Red is at both ends of the bar.
        [1.0, s, v]
    } else {
        [h, s, v]
    }
}

impl Open {
    fn new(of: &Of<'_>, c: Colour) -> Self {
        Self {
            id: of.id,
            name: of.name.to_owned(),
            kept: of.kept,
            most: of.most,
            sheer: of.sheer,
            before: c,
            now: c,
            hsv: held([0.0; 3], c.shown),
            pinned: false,
            given: false,
            seen: 0,
            off: None,
        }
    }

    /// The field has `c`: unless that is what was picked here, it was
    /// changed elsewhere (Undo, another thing selected) and begins again.
    fn sees(&mut self, c: Colour) {
        if near(self.kept.read(self.kept.write(self.now)), c) {
            return;
        }
        (self.before, self.now) = (c, c);
        self.hsv = held(self.hsv, c.shown);
    }

    fn show(&mut self, shown: [f32; 3]) {
        self.now.shown = shown;
        self.hsv = held(self.hsv, shown);
    }

    fn turn(&mut self, hsv: [f32; 3]) {
        self.hsv = hsv.map(|v| v.clamp(0.0, 1.0));
        self.now.shown = from_hsv(self.hsv);
    }
}

/// Whether the picker is a pane.
pub(super) fn pinned() -> bool {
    OPEN.with(|o| o.borrow().as_ref().is_some_and(|o| o.pinned))
}

/// The swatch of `of` was pressed: the picker is on it. A pane moves to it;
/// otherwise the popup is to open.
pub(super) fn open(of: &Of<'_>, c: Colour) -> bool {
    let pinned = pinned();
    HAND.set(0);
    OPEN.with(|o| *o.borrow_mut() = Some(Open { pinned, ..Open::new(of, c) }));
    !pinned
}

/// The colour `c`, from the eyedropper or a set, for the field whose
/// picker is open. False with none open, or none that takes it.
pub(super) fn give(ui: &Ui, c: Colour) -> bool {
    let here = ui.frame_count();
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(o) = o.as_mut().filter(|o| o.off.is_none() && here.saturating_sub(o.seen) <= 1) else { return false };
        o.show(c.shown);
        o.now.strength = c.strength.min(o.most);
        o.given = true;
        true
    })
}

/// What was picked goes to the field; how much there is of it only when
/// that is what changed, so that the rest keeps its numbers.
fn hand_over(was: Colour, now: Colour, c: &mut Colour) -> bool {
    let colour = was.shown != now.shown || was.strength != now.strength;
    if colour {
        (c.shown, c.strength) = (now.shown, now.strength);
    }
    if was.alpha != now.alpha {
        c.alpha = now.alpha;
    }
    colour || was.alpha != now.alpha
}

/// Called by every field as it draws: keeps the picker that is open on it
/// in step, and takes what a pane or the eyedropper has for it.
pub(super) fn follow(ui: &Ui, of: &Of<'_>, c: &mut Colour) -> bool {
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(o) = o.as_mut().filter(|o| o.id == of.id) else { return false };
        (o.kept, o.most, o.sheer) = (of.kept, of.most, of.sheer);
        o.off = of.off.map(str::to_owned);
        let here = ui.frame_count();
        let shown_before = here.saturating_sub(o.seen) <= 1;
        o.seen = here;
        if std::mem::take(&mut o.given) && shown_before {
            let was = *c;
            (c.shown, c.strength) = (o.now.shown, o.now.strength);
            if o.sheer && !near(Colour { alpha: o.now.alpha, ..was }, was) {
                c.alpha = o.now.alpha;
            }
            return was != *c;
        }
        o.sees(*c);
        false
    })
}

/// The popup of the field `of`, named `list` in its window.
pub(super) fn popup(ui: &Ui, list: &str, of: &Of<'_>, c: &mut Colour) -> bool {
    let Some(_popup) = menu::popup(ui, list) else {
        // Closed: the eyedropper has no field to give to.
        OPEN.with(|o| _ = o.borrow_mut().take_if(|o| o.id == of.id && !o.pinned));
        return false;
    };
    let Some(mut o) = OPEN.with(|o| o.borrow().clone()).filter(|o| o.id == of.id && !o.pinned) else { return false };
    let was = o.now;
    if body(ui, &mut o, false) {
        // As a pane it stays where the popup was.
        LOOK.set(Look { at: ui.window_pos(), ..LOOK.get() });
        o.pinned = true;
        ui.close_current_popup();
    }
    let changed = hand_over(was, o.now, c);
    OPEN.with(|open| *open.borrow_mut() = Some(o));
    changed
}

/// The picker as a pane, over every window. Called once a frame, after
/// the last of them.
pub(super) fn end(ui: &Ui) {
    let Some(mut o) = OPEN.with(|o| o.borrow().clone()).filter(|o| o.pinned) else { return };
    let gone = ui.frame_count().saturating_sub(o.seen) > 1;
    let why = o.off.clone().or_else(|| gone.then(|| "Its field is not on the screen. Press another colour's swatch, or go back to it".to_owned()));
    let was = o.now;
    let mut at = LOOK.get().at;
    let (_, shut) = pane::floating(ui, "colour", "Colour", &mut at, W, || {
        let _off = theme::off(ui, why.as_deref());
        body(ui, &mut o, true)
    });
    LOOK.set(Look { at, ..LOOK.get() });
    o.given |= o.now != was;
    OPEN.with(|open| *open.borrow_mut() = (!shut).then_some(o));
}

/// The picker's parts. True when the pin was pressed.
fn body(ui: &Ui, o: &mut Open, pane: bool) -> bool {
    if ui.is_mouse_clicked(MouseButton::Left) {
        HAND.set(0);
    }
    let _apart = ui.push_style_var(StyleVar::ItemSpacing([space::ICON, space::ICON]));
    let pin = head(ui, o, pane);
    let mut hsv = o.hsv;
    let moved = if LOOK.get().wheel { wheel(ui, &mut hsv) } else { square(ui, &mut hsv) };
    if moved {
        o.turn(hsv);
    }
    sides(ui, o);
    bars(ui, o);
    numbers(ui, o);
    if let Some(c) = swatches::strip(ui, W, o.now) {
        o.show(c.shown);
        o.now.strength = c.strength.min(o.most);
    }
    pin
}

/// Whose colour it is, and the tools.
fn head(ui: &Ui, o: &Open, pane: bool) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let tools = if pane { 3.0 } else { 4.0 } * size::FIELD;
    let room = W - tools - space::ICON;
    let end = text(ui, &dl, x, y, size::FIELD, room, t::TEXT, &o.name);
    text(ui, &dl, x + end + space::WORD, y, size::FIELD, (room - end - space::WORD).max(0.0), t::DIM, &o.now.name());
    let mut left = x + W - tools;
    let mut tool = |tool: Tool<'_>| {
        ui.set_cursor_screen_pos([left, y]);
        left += size::FIELD;
        tool.side(size::FIELD).show(ui)
    };
    let look = LOOK.get();
    if tool(Tool::new("colour-square", Icon::Square, "Square", "Saturation across, brightness up").switch(!look.wheel)) {
        LOOK.set(Look { wheel: false, ..look });
    }
    if tool(Tool::new("colour-wheel", Icon::Colour, "Wheel", "Hue round, saturation out from the middle").switch(look.wheel)) {
        LOOK.set(Look { wheel: true, ..look });
    }
    let drop = Tool::new("colour-dropper", Icon::Dropper, "Eyedropper", "Takes a colour from anything in the window").key(dropper::KEY).off(dropper::why_not());
    if tool(drop) {
        dropper::start();
    }
    let pin = !pane && tool(Tool::new("colour-pin", Icon::Pin, "Keep open", "Makes the picker a pane that stays open"));
    end_at(ui, [x, y + size::FIELD + space::ICON]);
    pin
}

/// Whether an arrow is meant for the part: it has the keyboard's ring, or
/// it was the last one pressed and nothing else has the keyboard.
fn arrow(ui: &Ui, on: &Touch, key: Key) -> bool {
    if on.key(ui, key) {
        return true;
    }
    let mine = HAND.get() == on.id && !on.focused && theme::posed().is_none();
    mine && ui.is_window_focused() && !ui.io().want_text_input() && ui.is_key_pressed(key)
}

/// Left and Right, or Up and Down, as a step of a part; with Shift a
/// tenth of one.
fn arrows(ui: &Ui, on: &Touch, more: Key, less: Key) -> f32 {
    let by = f32::from(i8::from(arrow(ui, on, more)) - i8::from(arrow(ui, on, less)));
    by * STEP * if ui.io().key_shift() { 0.1 } else { 1.0 }
}

fn pressed(on: &Touch) {
    if on.pressed {
        HAND.set(on.id);
    }
}

/// The mark on a square or a wheel.
fn spot(dl: &Paint, at: [f32; 2], c: [f32; 3]) {
    let [r, g, b] = c;
    dl.add_circle(at, 6.0, theme::HANDLE_SHADOW).build();
    dl.add_circle(at, 5.0, [1.0; 4]).build();
    dl.add_circle(at, 3.5, [r, g, b, 1.0]).build();
}

/// A colour, greyed with the part it is on.
fn whole([r, g, b]: [f32; 3]) -> [f32; 4] {
    theme::ink([r, g, b, 1.0])
}

/// Saturation across and brightness up, for the hue in hand.
fn square(ui: &Ui, hsv: &mut [f32; 3]) -> bool {
    let tip = Tip::new("Saturation and brightness", "Saturation across, brightness up").key(Bound::Own("Arrows, with Shift finer"));
    let on = touch(ui, "##colour-square-field", [W, FIELD_H], &tip);
    pressed(&on);
    let was = *hsv;
    if on.held && theme::posed().is_none() {
        let [x, y] = ui.io().mouse_pos();
        hsv[1] = ((x - on.min[0]) / W).clamp(0.0, 1.0);
        hsv[2] = 1.0 - ((y - on.min[1]) / FIELD_H).clamp(0.0, 1.0);
    }
    hsv[1] = (hsv[1] + arrows(ui, &on, Key::RightArrow, Key::LeftArrow)).clamp(0.0, 1.0);
    hsv[2] = (hsv[2] + arrows(ui, &on, Key::UpArrow, Key::DownArrow)).clamp(0.0, 1.0);
    let dl = theme::paint();
    // White to the hue across, then black over it from the top down: the
    // two washes multiply to the colour at every point.
    dl.add_rect_across(on.min, on.max, whole([1.0; 3]), whole(from_hsv([hsv[0], 1.0, 1.0])));
    dl.add_rect_down(on.min, on.max, [0.0; 4], whole([0.0; 3]));
    line(&dl, on.min, on.max, t::FIELD_LINE);
    {
        let _in = dl.clip(on.min, on.max);
        spot(&dl, [on.min[0] + hsv[1] * W, on.min[1] + (1.0 - hsv[2]) * FIELD_H], from_hsv(*hsv));
    }
    on.ring(ui, &dl, false);
    *hsv != was
}

/// Hue round and saturation out, as bright as the colour in hand.
fn wheel(ui: &Ui, hsv: &mut [f32; 3]) -> bool {
    const ROUND: usize = 72;
    let tip = Tip::new("Hue and saturation", "Hue round, saturation out from the middle").key(Bound::Own("Arrows, with Shift finer"));
    let on = touch(ui, "##colour-wheel-field", [W, FIELD_H], &tip);
    pressed(&on);
    let was = *hsv;
    let r = FIELD_H * 0.5 - 2.0;
    let centre = [on.min[0] + W * 0.5, on.min[1] + FIELD_H * 0.5];
    if on.held && theme::posed().is_none() {
        let [x, y] = ui.io().mouse_pos();
        [hsv[0], hsv[1]] = on_wheel([x - centre[0], y - centre[1]], r, hsv[0]);
    }
    hsv[0] = (hsv[0] + arrows(ui, &on, Key::RightArrow, Key::LeftArrow)).rem_euclid(1.0);
    hsv[1] = (hsv[1] + arrows(ui, &on, Key::UpArrow, Key::DownArrow)).clamp(0.0, 1.0);
    let dl = theme::paint();
    let at = |hue: f32, out: f32| {
        let (s, c) = (hue * std::f32::consts::TAU).sin_cos();
        [centre[0] + c * r * out, centre[1] - s * r * out]
    };
    let v = hsv[2];
    let rim: Vec<_> = (0..=ROUND).map(|n| n as f32 / ROUND as f32).map(|h| (at(h, 1.0), whole(from_hsv([h, 1.0, v])))).collect();
    dl.add_fan(centre, whole([v; 3]), &rim);
    dl.add_arc(centre, r, 0.0, std::f32::consts::TAU, t::FIELD_LINE, 1.0);
    spot(&dl, at(hsv[0], hsv[1]), from_hsv(*hsv));
    on.ring(ui, &dl, false);
    *hsv != was
}

/// The hue and saturation at `off` from the middle of a wheel `r` big. The
/// middle has no hue of its own: it keeps `was`.
fn on_wheel([x, y]: [f32; 2], r: f32, was: f32) -> [f32; 2] {
    let out = x.hypot(y);
    if out < 0.5 {
        return [was, 0.0];
    }
    [((-y).atan2(x) / std::f32::consts::TAU).rem_euclid(1.0), (out / r).min(1.0)]
}

/// Before and after, side by side. Before is pressed to go back to it.
fn sides(ui: &Ui, o: &mut Open) {
    const H: f32 = 24.0;
    let half = (W * 0.5).floor();
    let words = [o.before.words(), o.now.words()];
    let back = Tip::new("Before", "What it was when the picker opened. Press it to go back").note(&words[0]);
    let on = tight(ui, || touch(ui, "##colour-before", [half, H], &back));
    ui.same_line_with_spacing(0.0, 0.0);
    let to = tight(ui, || touch(ui, "##colour-after", [W - half, H], &Tip::new("After", "What it is now. Drag it on to another colour").note(&words[1])));
    let dl = theme::paint();
    for (at, c, name) in [(&on, o.before, "Before"), (&to, o.now, "After")] {
        if o.sheer && c.alpha < 1.0 {
            squares(&dl, at.min, at.max);
        }
        fill(&dl, at.min, at.max, [c.shown[0], c.shown[1], c.shown[2], if o.sheer { c.alpha } else { 1.0 }]);
        text(ui, &dl, at.min[0] + space::WORD, at.min[1], H, half, ink_over(c), name);
        at.ring(ui, &dl, false);
    }
    line(&dl, on.min, to.max, t::FIELD_LINE);
    swatches::carry(ui, &to, o.now);
    if on.clicked && theme::off_now().is_none() {
        let c = o.before;
        o.now = c;
        o.hsv = held(o.hsv, c.shown);
    }
    ui.dummy([1.0, 0.0]);
}

/// Words that can be read over `c`.
pub(super) fn ink_over(c: Colour) -> [f32; 4] {
    let [r, g, b] = c.shown;
    let bright = 0.299 * r + 0.587 * g + 0.114 * b;
    if bright * c.alpha + 0.45 * (1.0 - c.alpha) > 0.55 { [0.0, 0.0, 0.0, 0.85] } else { [1.0, 1.0, 1.0, 0.9] }
}

/// One bar: its name, its length and its number.
struct Bar<'a> {
    id: &'a str,
    tip: Tip<'a>,
    /// The number at each end, and its places and unit.
    ends: [f32; 2],
    decimals: usize,
    unit: &'a str,
}

impl Bar<'_> {
    /// `along` is how far along it is, 0 to 1, or nothing when it has no
    /// place there; `number` goes from that to what is said and back.
    fn show(&self, ui: &Ui, along: Option<f32>, number: [&dyn Fn(f32) -> f32; 2], paint: impl FnOnce(&Paint, [f32; 2], [f32; 2])) -> Option<f32> {
        let [x, y] = ui.cursor_screen_pos();
        let dl = theme::paint();
        text(ui, &dl, x, y, size::FIELD, NAME_W - space::ICON, t::LABEL, self.tip.name);
        let long = W - NAME_W - NUMBER_W - space::ICON;
        ui.set_cursor_screen_pos([x + NAME_W, y]);
        let tip = self.tip.key(Bound::Own("Left, Right, with Shift finer"));
        let on = tight(ui, || touch(ui, &format!("##colour-{}", self.id), [long, size::FIELD], &tip));
        pressed(&on);
        let mut to = None;
        if on.held && theme::posed().is_none() {
            to = Some(((ui.io().mouse_pos()[0] - on.min[0]) / long).clamp(0.0, 1.0)).filter(|v| along != Some(*v));
        }
        if on.hovered || on.held {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
        let by = arrows(ui, &on, Key::RightArrow, Key::LeftArrow);
        if by != 0.0 {
            to = Some((along.unwrap_or(0.5) + by).clamp(0.0, 1.0));
        }
        for (key, end) in [(Key::Home, 0.0), (Key::End, 1.0)] {
            if on.key(ui, key) {
                to = Some(end);
            }
        }
        let (a, b) = ([on.min[0], on.min[1] + 3.0], [on.max[0], on.max[1] - 3.0]);
        paint(&dl, a, b);
        line(&dl, a, b, on.ease(t::FIELD_LINE, t::TEXT, t::ACCENT));
        if let Some(along) = to.or(along) {
            let at = (a[0] + along * long).clamp(a[0] + 1.0, b[0] - 1.0).round();
            fill(&dl, [at - 2.0, on.min[1]], [at + 2.0, on.max[1]], [0.0, 0.0, 0.0, 0.8]);
            fill(&dl, [at - 1.0, on.min[1] + 1.0], [at + 1.0, on.max[1] - 1.0], [1.0; 4]);
        }
        finish(ui, &dl, on.min, on.max, on.focused, false);
        ui.set_cursor_screen_pos([x + W - NUMBER_W, y]);
        let id = format!("colour-{}-number", self.id);
        match to.or(along) {
            Some(v) => {
                let mut said = number[0](v);
                if Number::new(&id, self.tip, NUMBER_W).ends(self.ends).step((self.ends[1] - self.ends[0]) / 200.0, self.decimals).unit(self.unit).show(ui, &mut said) {
                    to = Some(number[1](said).clamp(0.0, 1.0));
                }
            }
            None => _ = text(ui, &dl, x + W - NUMBER_W + space::FIELD, y, size::FIELD, NUMBER_W, t::DIM, "none"),
        }
        end_at(ui, [x, y + size::FIELD + space::ICON]);
        to
    }
}

/// Where `v` is from `lo` to `hi` when each step is the same share more.
fn share(v: f32, [lo, hi]: [f32; 2]) -> f32 {
    ((v / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)
}

fn unshare(at: f32, [lo, hi]: [f32; 2]) -> f32 {
    lo * (hi / lo).powf(at)
}

fn bars(ui: &Ui, o: &mut Open) {
    let [h, s, v] = o.hsv;
    let across = |parts: usize, at: &dyn Fn(f32) -> [f32; 4], dl: &Paint, a: [f32; 2], b: [f32; 2]| {
        let long = (b[0] - a[0]) / parts as f32;
        for n in 0..parts {
            let from = a[0] + long * n as f32;
            dl.add_rect_across([from, a[1]], [from + long, b[1]], at(n as f32 / parts as f32), at((n + 1) as f32 / parts as f32));
        }
    };
    let part = |id, tip, unit, most| Bar { id, tip, ends: [0.0, most], decimals: 0, unit };
    let (hue, one): ([&dyn Fn(f32) -> f32; 2], [&dyn Fn(f32) -> f32; 2]) = ([&|v| v * 360.0, &|v| v / 360.0], [&|v| v * 100.0, &|v| v / 100.0]);
    let bar = part("hue", Tip::new("Hue", "Which colour it is, round the wheel from red"), "\u{b0}", 360.0);
    if let Some(to) = bar.show(ui, Some(h), hue, |dl, a, b| across(6, &|h| whole(from_hsv([h, 1.0, 1.0])), dl, a, b)) {
        o.turn([to, s, v]);
    }
    let bar = part("saturation", Tip::new("Saturation", "From grey to the plain colour"), "%", 100.0);
    if let Some(to) = bar.show(ui, Some(s), one, |dl, a, b| across(1, &|s| whole(from_hsv([h, s, v])), dl, a, b)) {
        o.turn([h, to, v]);
    }
    let bar = part("brightness", Tip::new("Brightness", "From black to as bright as a screen goes"), "%", 100.0);
    if let Some(to) = bar.show(ui, Some(v), one, |dl, a, b| across(1, &|v| whole(from_hsv([h, s, v])), dl, a, b)) {
        o.turn([h, s, to]);
    }
    if o.most > 1.0 {
        let ends = [1.0, o.most];
        let bar = Bar { id: "strength", tip: Tip::new("Strength", "How many times as strong as white the light is"), ends, decimals: 2, unit: "\u{d7}" };
        let ink = o.now.shown;
        let words: [&dyn Fn(f32) -> f32; 2] = [&|at| unshare(at, ends), &|v| share(v.max(1.0), ends)];
        if let Some(to) = bar.show(ui, Some(share(o.now.strength.max(1.0), ends)), words, |dl, a, b| {
            fill(dl, a, b, t::FIELD);
            // Taller where it is stronger.
            let steps = 24;
            for n in 0..steps {
                let at = (n as f32 + 1.0) / steps as f32;
                let (x, w) = (a[0] + (b[0] - a[0]) * n as f32 / steps as f32, (b[0] - a[0]) / steps as f32);
                fill(dl, [x, b[1] - (b[1] - a[1]) * (0.15 + 0.85 * at)], [x + w - 1.0, b[1]], whole(ink));
            }
        }) {
            o.now.strength = unshare(to, ends);
        }
    }
    if o.kept == Kept::Light || o.most > 1.0 {
        let bar = Bar { id: "warmth", tip: Tip::new("Warmth", "From a candle to a clear sky, in kelvin"), ends: WARMTH, decimals: 0, unit: "K" };
        let words: [&dyn Fn(f32) -> f32; 2] = [&|at| unshare(at, WARMTH), &|v| share(v, WARMTH)];
        if let Some(to) = bar.show(ui, kelvin(o.now.shown).map(|k| share(k, WARMTH)), words, |dl, a, b| {
            across(16, &|at| whole(warmth(unshare(at, WARMTH))), dl, a, b);
        }) {
            let [h, s, _] = to_hsv(warmth(unshare(to, WARMTH)));
            // A black light has no warmth to see: it is lit.
            o.turn([h, s, if v > 0.0 { v } else { 1.0 }]);
        }
    }
    if o.sheer {
        let bar = part("alpha", Tip::new("How much", "How much there is of the colour, from none to all"), "%", 100.0);
        let [r, g, b] = o.now.shown;
        if let Some(to) = bar.show(ui, Some(o.now.alpha), one, |dl, a, z| {
            squares(dl, a, z);
            dl.add_rect_across(a, z, [r, g, b, 0.0], [r, g, b, 1.0]);
        }) {
            o.now.alpha = to;
        }
    }
}

/// Red, green and blue to 255 or to 1, and the hex.
fn numbers(ui: &Ui, o: &mut Open) {
    let [x, y] = ui.cursor_screen_pos();
    const HEX: f32 = 66.0;
    let look = LOOK.get();
    let words = if look.unit { "0-1" } else { "0-255" };
    let switch = Button::new("colour-units", words, "Its numbers go to 255, or to 1: press for the other").width(NAME_W - 2.0 * space::ICON).beside_field();
    if switch.show(ui) {
        LOOK.set(Look { unit: !look.unit, ..look });
    }
    let each = ((W - NAME_W - HEX - 3.0 * space::ICON) / 3.0).floor();
    let (most, decimals) = if look.unit { (1.0, 3) } else { (255.0, 0) };
    let mut left = x + NAME_W;
    let mut shown = o.now.shown;
    let mut typed = false;
    for (n, (id, name)) in [("colour-red", "Red"), ("colour-green", "Green"), ("colour-blue", "Blue")].into_iter().enumerate() {
        ui.set_cursor_screen_pos([left, y]);
        left += each + space::ICON;
        let mut v = shown[n] * most;
        let tip = Tip::new(name, if look.unit { "0 to 1, as the screen shows it" } else { "0 to 255, as the screen shows it" });
        if Number::new(id, tip, each).ends([0.0, most]).step(most / 200.0, decimals).show(ui, &mut v) {
            shown[n] = if look.unit { v } else { v.round() / most };
            typed = true;
        }
    }
    if typed {
        o.show(shown);
    }
    ui.set_cursor_screen_pos([x + W - HEX, y]);
    let tip = Tip::new("Hex", "Type #RRGGBB, or three numbers to 255 or to 1");
    let field = Input { id: "colour-hex", tip, hint: "#RRGGBB", width: HEX, height: size::FIELD, trail: 0.0, secret: false, change: Change::None };
    let mut hex = o.now.hex();
    if input(ui, &field, &mut hex)
        && let Some(to) = parse(&hex)
        && Colour::plain(to).bytes() != o.now.bytes()
    {
        o.show(to);
    }
    end_at(ui, [x, y + size::FIELD + space::ICON]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp() -> Open {
        let of = Of { id: 1, name: "Lamp", kept: Kept::Light, most: 100.0, sheer: false, off: None };
        Open::new(&of, Kept::Light.read([6.0, 3.0, 1.0, 1.0]))
    }

    /// Brightness under a strength is one product in the numbers kept: the
    /// picker keeps both, so a bar does not jump under the pointer.
    #[test]
    fn a_dim_strong_light_stays_as_it_was_picked() {
        let mut o = lamp();
        let [h, s, _] = o.hsv;
        o.turn([h, s, 0.5]);
        let stored = o.kept.read(o.kept.write(o.now));
        assert!(stored.strength < 6.0, "the numbers kept are the product");
        o.sees(stored);
        assert_eq!((o.hsv[2], o.now.strength), (0.5, 6.0));
        assert_eq!(o.before.strength, 6.0);
    }

    #[test]
    fn a_colour_changed_elsewhere_begins_again() {
        let mut o = lamp();
        let other = Kept::Light.read([0.1, 0.2, 0.9, 1.0]);
        o.sees(other);
        assert_eq!((o.before, o.now), (other, other));
    }

    /// A packed colour comes back a byte to a part: that is not a change.
    #[test]
    fn a_packed_colour_is_still_the_one_picked() {
        let of = Of { id: 1, name: "Armour", kept: Kept::Screen, most: 1.0, sheer: false, off: None };
        let mut o = Open::new(&of, Colour::plain([0.5, 0.25, 0.125]));
        o.turn([0.111, 0.222, 0.333]);
        let was = o.hsv;
        o.sees(Colour::plain(o.now.bytes().map(|b| f32::from(b) / 255.0)));
        assert_eq!(o.hsv, was);
    }

    #[test]
    fn a_grey_and_a_black_keep_their_hue() {
        let blue = held([0.0; 3], [0.0, 0.0, 1.0]);
        let grey = held(blue, [0.5; 3]);
        assert_eq!(grey, [blue[0], 0.0, 0.5]);
        assert_eq!(held([blue[0], 0.8, 1.0], [0.0; 3]), [blue[0], 0.8, 0.0]);
        assert_eq!(held([1.0, 1.0, 1.0], [1.0, 0.0, 0.0])[0], 1.0, "red at the bar's far end stays there");
    }

    /// Only what was changed is handed over: a faint colour made fainter
    /// keeps the other three numbers.
    #[test]
    fn how_much_of_it_changes_alone() {
        let was = Colour { alpha: 0.5, ..Colour::plain([0.2, 0.4, 0.6]) };
        let stored = Colour { shown: [0.21, 0.4, 0.6], ..was };
        let mut c = stored;
        assert!(hand_over(was, Colour { alpha: 0.25, ..was }, &mut c));
        assert_eq!(c, Colour { alpha: 0.25, ..stored });
        assert!(!hand_over(was, was, &mut c));
    }

    #[test]
    fn a_wheel_is_red_at_its_right_and_goes_round() {
        assert_eq!(on_wheel([80.0, 0.0], 80.0, 0.3), [0.0, 1.0]);
        assert_eq!(on_wheel([0.0, 0.0], 80.0, 0.3), [0.3, 0.0]);
        let [h, s] = on_wheel([0.0, -40.0], 80.0, 0.0);
        assert!((h - 0.25).abs() < 1e-6 && (s - 0.5).abs() < 1e-6);
        assert_eq!(on_wheel([500.0, 0.0], 80.0, 0.0)[1], 1.0, "past the rim is the rim");
    }

    #[test]
    fn strength_goes_by_shares() {
        let ends = [1.0, 100.0];
        assert!((unshare(0.5, ends) - 10.0).abs() < 1e-4);
        for v in [1.0, 2.5, 40.0, 100.0] {
            assert!((unshare(share(v, ends), ends) / v - 1.0).abs() < 1e-5);
        }
    }
}
