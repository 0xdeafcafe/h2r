//! A colour that changes along something: a distance, a height, a day. A
//! bar in its colours, a stop under it for each key, and under that the
//! fields of the stop in hand.
//!
//! The value is a [`Keyed`] colour of [`key_curves`], as the files and the
//! game's functions have it, in the numbers it is kept in ([`Kept`]) and
//! at the places it is kept at ([`Along`]). A fixed one is a bar of one
//! colour until a stop goes in.

use std::cell::{Cell, RefCell};

use dear_imgui_rs::{Key as Press, MouseButton, MouseCursor, Ui};
use key_curves::{Curve, Ease, Key, Keyed, Value};

use super::field::{ColourField, settled};
use super::value::{Colour, Kept};
use super::Hit;
use crate::theme::{self, Paint};
use crate::ui::kit::button::Tool;
use crate::ui::kit::drag::{self, Cargo};
use crate::ui::kit::field::{Change, Combo, Number};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, end_at, fill, finish, line, text, tight, touch};

/// The bar, the stops under it and the words under them.
const BAR: f32 = 20.0;
const MARK: f32 = 12.0;
const WORDS: f32 = 16.0;
/// Half a stop across, and how near the pointer takes one.
const HALF: f32 = 5.0;
const NEAR: f32 = 7.0;
/// How far off the bar a stop is dragged to be let go of.
const OFF: f32 = 36.0;
/// A place is told from the next one by this share of the whole length.
const APART: f64 = 1e-4;
/// The squares under a colour that is seen through.
const SQUARE: f32 = 5.0;

/// The eases a stop's list has: a colour has no handles to pull.
const EASES: [Ease; 6] = [Ease::Step, Ease::Linear, Ease::Smooth, Ease::EaseIn, Ease::EaseOut, Ease::EaseInOut];

/// What a gradient runs along.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Along<'a> {
    /// What a place on it is: `Distance`, `Height`, `Hour`.
    pub name: &'a str,
    pub ends: [f64; 2],
    pub unit: &'a str,
    /// What a drag goes by, and an arrow; with Shift a tenth of it.
    pub step: f64,
    pub decimals: usize,
    /// Its places are said as a clock does.
    pub clock: bool,
}

impl<'a> Along<'a> {
    /// A day, midnight to midnight.
    pub(crate) const HOURS: Along<'static> = Along { name: "Hour", ends: [0.0, 24.0], unit: "h", step: 0.25, decimals: 2, clock: true };
    /// From the start of something to its end, as a share.
    pub(crate) const SHARE: Along<'static> = Along { name: "At", ends: [0.0, 1.0], unit: "", step: 0.01, decimals: 2, clock: false };

    /// A length in world units.
    pub(crate) fn units(name: &'a str, ends: [f64; 2]) -> Self {
        let step = (ends[1] - ends[0]).abs() / 100.0;
        // A round step: 1, 2 or 5 of a power of ten.
        let ten = 10f64.powf(step.max(1e-6).log10().floor());
        let step = [1.0, 2.0, 5.0, 10.0].into_iter().map(|n| n * ten).find(|s| *s >= step * 0.999).unwrap_or(ten);
        Along { name, ends, unit: "units", step, decimals: if step >= 1.0 { 0 } else { 2 }, clock: false }
    }

    fn long(&self) -> f64 {
        (self.ends[1] - self.ends[0]).abs().max(f64::MIN_POSITIVE)
    }

    /// Where `at` is, 0 to 1.
    fn share(&self, at: f64) -> f32 {
        ((at - self.ends[0]) / (self.ends[1] - self.ends[0])).clamp(0.0, 1.0) as f32
    }

    fn at(&self, share: f64) -> f64 {
        self.ends[0] + (self.ends[1] - self.ends[0]) * share.clamp(0.0, 1.0)
    }

    fn held(&self, at: f64) -> f64 {
        at.clamp(self.ends[0].min(self.ends[1]), self.ends[0].max(self.ends[1]))
    }

    fn snapped(&self, at: f64, fine: bool) -> f64 {
        let step = if fine { self.step * 0.1 } else { self.step };
        self.held((at / step).round() * step)
    }

    pub(crate) fn say(&self, at: f64) -> String {
        if self.clock {
            let minutes = (at * 60.0).round() as i64;
            return format!("{:02}:{:02}", minutes / 60, minutes % 60);
        }
        let space = if self.unit.is_empty() { "" } else { " " };
        format!("{at:.*}{space}{}", self.decimals, self.unit)
    }
}

/// The numbers of a colour as they are kept. One of three is opaque.
pub(super) fn raw<V: Value>(v: &V) -> [f32; 4] {
    [0, 1, 2, 3].map(|i| if i < V::PARTS { v.part(i) as f32 } else { 1.0 })
}

/// `to` in the place of `was`. A number that did not change keeps every
/// place it had.
pub(super) fn with<V: Value>(was: &V, to: [f32; 4]) -> V {
    let now = raw(was);
    V::from_parts(|i| match to.get(i) {
        Some(v) if v.to_bits() != now[i].to_bits() => f64::from(*v),
        _ => was.part(i),
    })
}

/// The keys of `k` changed as a list, in any order. A list that makes no
/// curve leaves it as it was.
fn listed<V: Value>(k: &mut Keyed<V>, change: impl FnOnce(&mut Vec<Key<V>>)) -> bool {
    let Some(was) = k.curve() else { return false };
    let mut keys = was.keys().to_vec();
    change(&mut keys);
    let Ok(mut next) = Curve::new(keys) else { return false };
    (next.before, next.after) = (was.before, was.after);
    let changed = next != *was;
    *k = Keyed::Curve(next);
    changed
}

fn count<V: Value>(k: &Keyed<V>) -> usize {
    k.curve().map_or(0, |c| c.keys().len())
}

/// The stop at `at`, which there is already or goes in with `value`.
fn put<V: Value>(k: &mut Keyed<V>, along: &Along<'_>, at: f64, value: V) -> Option<usize> {
    let near = |c: &Curve<V>| c.keys().iter().map(|key| key.at).find(|there| (there - at).abs() <= along.long() * APART);
    let at = k.curve().and_then(near).unwrap_or(at);
    match k {
        Keyed::Fixed(_) => {
            *k = Keyed::Curve(Curve::one(at, value).ok()?);
            Some(0)
        }
        Keyed::Curve(c) => c.set(at, value).ok(),
    }
}

/// Stop `n` at `to`, past others if need be: where it is in order now.
/// `None` when another one is there.
fn moved<V: Value>(k: &mut Keyed<V>, along: &Along<'_>, n: usize, to: f64) -> Option<usize> {
    let to = along.held(to);
    let c = k.curve()?;
    c.keys().get(n)?;
    if c.keys().iter().enumerate().any(|(i, key)| i != n && (key.at - to).abs() <= along.long() * APART) {
        return None;
    }
    listed(k, |keys| keys[n].at = to);
    k.curve()?.key_at(to)
}

/// Stop `n` taken out. Without its last one it is that one colour.
fn taken<V: Value>(k: &mut Keyed<V>, n: usize) -> bool {
    let at = k.curve().and_then(|c| c.keys().get(n)).map(|key| key.at);
    at.is_some_and(|at| k.unkey(at))
}

/// Its colours the other way round, between the same ends.
fn turned<V: Value>(k: &mut Keyed<V>, along: &Along<'_>) -> bool {
    let Keyed::Curve(c) = k else { return false };
    let was = c.clone();
    c.reverse();
    let all: Vec<usize> = (0..c.keys().len()).collect();
    let to = along.ends[0] + along.ends[1] - was.span().1;
    c.shift(&all, to - c.span().0, 0.0);
    *c != was
}

/// The same room between each stop and the next.
fn spread<V: Value>(k: &mut Keyed<V>) -> bool {
    listed(k, |keys| {
        let (first, last, n) = (keys[0].at, keys[keys.len() - 1].at, keys.len());
        for (i, key) in keys.iter_mut().enumerate().take(n - 1).skip(1) {
            key.at = first + (last - first) * i as f64 / (n - 1) as f64;
        }
    })
}

/// A gradient copied: its stops by their share of its length, or one
/// colour, in the numbers they were kept in.
#[derive(Clone, Debug, PartialEq)]
struct Clip {
    kept: Kept,
    stops: Vec<(f64, [f32; 4], Ease)>,
    one: [f32; 4],
}

impl Clip {
    fn of<V: Value>(k: &Keyed<V>, along: &Along<'_>, kept: Kept) -> Clip {
        let keys = k.curve().map_or(&[][..], |c| c.keys());
        let stops = keys.iter().map(|key| (f64::from(along.share(key.at)), raw(&key.value), key.ease)).collect();
        Clip { kept, stops, one: raw(&k.at(along.ends[0])) }
    }

    /// It in the place of `was`, along something else, kept another way.
    fn onto<V: Value>(&self, was: &Keyed<V>, along: &Along<'_>, kept: Kept) -> Keyed<V> {
        let over = was.at(along.ends[0]);
        let value = |numbers| {
            let to = kept.from(self.kept, numbers);
            V::from_parts(|i| to.get(i).map_or_else(|| over.part(i), |v| f64::from(*v)))
        };
        let ease = |e| if e == Ease::Free { Ease::Smooth } else { e };
        let keys = self.stops.iter().map(|(share, numbers, e)| Key::eased(along.at(*share), value(*numbers), ease(*e)));
        match Curve::new(keys.collect()) {
            Ok(mut c) => {
                if let Some(was) = was.curve() {
                    (c.before, c.after) = (was.before, was.after);
                }
                Keyed::Curve(c)
            }
            Err(_) => Keyed::Fixed(value(self.one)),
        }
    }
}

/// A stop being dragged: its gradient, where in it the pointer took it,
/// and whether it went anywhere.
#[derive(Clone, Copy, Debug)]
struct Drag {
    id: u32,
    off: f32,
    moved: bool,
}

thread_local! {
    static CLIP: RefCell<Option<Clip>> = const { RefCell::new(None) };
    static DRAG: Cell<Option<Drag>> = const { Cell::new(None) };
    /// The stop in hand of each gradient on the screen.
    static ON: RefCell<Vec<(u32, usize)>> = const { RefCell::new(Vec::new()) };
}

fn in_hand(id: u32) -> usize {
    ON.with(|on| on.borrow().iter().find(|(of, _)| *of == id).map_or(0, |(_, n)| *n))
}

fn take_in_hand(id: u32, n: usize) {
    ON.with(|on| {
        let mut on = on.borrow_mut();
        on.retain(|(of, _)| *of != id);
        on.push((id, n));
        // The ones no page has shown for a long time.
        if on.len() > 64 {
            on.remove(0);
        }
    });
}

/// A gradient's field.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gradient<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub width: f32,
    pub along: Along<'a>,
    pub kept: Kept,
    /// How far over white a stop's colour can go; 1 for not at all.
    pub most: f32,
    /// Its stops stay where they are, and as many as they are: a game's
    /// function with its own places for them.
    pub fixed: bool,
    pub change: Change,
    pub off: Option<&'a str>,
}

impl<'a> Gradient<'a> {
    pub(crate) fn new(id: &'a str, tip: Tip<'a>, width: f32) -> Self {
        Self { id, tip, width, along: Along::SHARE, kept: Kept::Screen, most: 1.0, fixed: false, change: Change::None, off: None }
    }

    /// Draws it, in the colours the curve itself gives.
    pub(crate) fn show<V: Value>(&self, ui: &Ui, value: &mut Keyed<V>) -> Hit {
        self.show_as(ui, value, Keyed::at)
    }

    /// Draws it in the colours `look` gives at each place, for a value that
    /// goes on past its ends in a way of its own, as a day does.
    pub(crate) fn show_as<V: Value>(&self, ui: &Ui, value: &mut Keyed<V>, look: impl Fn(&Keyed<V>, f64) -> V) -> Hit {
        let _off = theme::off(ui, self.off);
        let [x, y] = ui.cursor_screen_pos();
        let live = self.off.is_none() && theme::posed().is_none();
        let tip = self.tip.key(Bound::Own("Left, Right, Up, Down, Delete"));
        let strip = tight(ui, || touch(ui, &format!("##{}", self.id), [self.width, BAR + MARK], &tip));
        let over = ui.is_item_deactivated();
        let mut on = in_hand(strip.id).min(count(value).saturating_sub(1));
        let mut hit = Hit::default();
        if live {
            hit = self.steer(ui, &strip, over, value, &look, &mut on);
        }
        let going = live && DRAG.get().is_some_and(|d| d.id == strip.id) && self.goes(ui, &strip, value);
        self.paint(ui, &strip, value, &look, (count(value) > 0).then_some(on), going);
        finish(ui, &theme::paint(), strip.min, strip.max, strip.focused, false);
        end_at(ui, [x, y + BAR + MARK + WORDS + space::ICON]);
        hit = hit.and(ui.group(|| self.figures(ui, value, &look, &mut on)));
        take_in_hand(strip.id, on);
        hit
    }

    fn place_x(&self, strip: &Touch, at: f64) -> f32 {
        strip.min[0] + HALF + self.along.share(at) * (strip.max[0] - strip.min[0] - 2.0 * HALF)
    }

    fn place_at(&self, strip: &Touch, x: f32) -> f64 {
        self.along.at(f64::from((x - strip.min[0] - HALF) / (strip.max[0] - strip.min[0] - 2.0 * HALF).max(1.0)))
    }

    /// The stop nearest to `x`, of those near enough to be meant.
    fn near<V: Value>(&self, strip: &Touch, value: &Keyed<V>, x: f32) -> Option<usize> {
        let far = |at: f64| (self.place_x(strip, at) - x).abs();
        let keys = value.curve().map_or(&[][..], |c| c.keys());
        keys.iter().enumerate().filter(|(_, k)| far(k.at) <= NEAR).min_by(|(_, a), (_, b)| far(a.at).total_cmp(&far(b.at))).map(|(n, _)| n)
    }

    /// The stop being dragged is so far off that letting go takes it out.
    fn goes<V: Value>(&self, ui: &Ui, strip: &Touch, value: &Keyed<V>) -> bool {
        let y = ui.io().mouse_pos()[1];
        !self.fixed && count(value) > 1 && (y < strip.min[1] - OFF || y > strip.max[1] + OFF)
    }

    /// What the pointer and the keys do to the bar.
    fn steer<V: Value>(&self, ui: &Ui, strip: &Touch, over: bool, value: &mut Keyed<V>, look: &impl Fn(&Keyed<V>, f64) -> V, on: &mut usize) -> Hit {
        let mut hit = Hit::default();
        let [mx, _] = ui.io().mouse_pos();
        let near = self.near(strip, value, mx);
        let shift = ui.io().key_shift();
        if (strip.hovered && near.is_some() || strip.held) && !self.fixed {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
        if strip.pressed && let Some(n) = near {
            *on = n;
            let at = value.curve().map_or(0.0, |c| c.keys()[n].at);
            DRAG.set((!self.fixed).then_some(Drag { id: strip.id, off: mx - self.place_x(strip, at), moved: false }));
        }
        if let Some(mut drag) = DRAG.get().filter(|d| d.id == strip.id) {
            if strip.held && ui.is_mouse_dragging(MouseButton::Left) {
                let to = self.along.snapped(self.place_at(strip, mx - drag.off), shift);
                let was = value.curve().and_then(|c| c.keys().get(*on)).map(|k| k.at);
                if was != Some(to) && let Some(n) = moved(value, &self.along, *on, to) {
                    (*on, drag.moved, hit.changed) = (n, true, true);
                }
                DRAG.set(Some(drag));
            }
            if over || !ui.is_mouse_down(MouseButton::Left) {
                DRAG.set(None);
                hit.done = drag.moved;
                if self.goes(ui, strip, value) && taken(value, *on) {
                    hit = Hit::ONCE;
                }
            }
        }
        let add = strip.hovered && near.is_none() && ui.is_mouse_double_clicked(MouseButton::Left);
        if add && !self.fixed {
            hit = hit.and(self.add(value, look, self.along.snapped(self.place_at(strip, mx), shift), on));
        }
        hit = hit.and(self.dropped(ui, strip, value, look, near, mx, on));
        hit = hit.and(self.keys(ui, strip, value, shift, on));
        let list = format!("##{}-menu", self.id);
        if strip.asks_menu(ui) {
            if let Some(n) = near.filter(|_| strip.hovered) {
                *on = n;
            }
            menu::open_here(ui, &list);
        }
        if let Some(_list) = menu::here(ui, &list) {
            hit = hit.and(self.menu(ui, value, on));
        }
        hit
    }

    /// A stop at `at` in the colour that is there.
    fn add<V: Value>(&self, value: &mut Keyed<V>, look: &impl Fn(&Keyed<V>, f64) -> V, at: f64, on: &mut usize) -> Hit {
        let there = look(value, at);
        put(value, &self.along, at, there).map_or_else(Hit::default, |n| {
            *on = n;
            Hit::ONCE
        })
    }

    /// A swatch let go over the bar: on a stop it is that one's colour, and
    /// between two it is a new one.
    #[allow(clippy::too_many_arguments)]
    fn dropped<V: Value>(&self, ui: &Ui, strip: &Touch, value: &mut Keyed<V>, look: &impl Fn(&Keyed<V>, f64) -> V, near: Option<usize>, x: f32, on: &mut usize) -> Hit {
        let says = match (near, self.fixed) {
            (Some(_), _) => Ok("Give the stop this colour".to_owned()),
            (None, false) => Ok("Add a stop in this colour".to_owned()),
            (None, true) => Err("Its stops stay as they are: drop it on one".to_owned()),
        };
        let carried = drag::land(ui, strip.min, strip.max, |c| matches!(c.what, Cargo::Colour(_)).then_some(says));
        let Some(Cargo::Colour(c)) = carried.map(|c| c.what) else { return Hit::default() };
        let at = match near {
            Some(n) => value.curve().map_or(0.0, |c| c.keys()[n].at),
            None => self.along.snapped(self.place_at(strip, x), false),
        };
        let was = look(value, at);
        let c = Colour { alpha: self.kept.read(raw(&was)).alpha, strength: c.strength.min(self.most), ..c };
        let to = with(&was, self.kept.put(raw(&was), c));
        put(value, &self.along, at, to).map_or_else(Hit::default, |n| {
            *on = n;
            Hit::ONCE
        })
    }

    fn keys<V: Value>(&self, ui: &Ui, strip: &Touch, value: &mut Keyed<V>, shift: bool, on: &mut usize) -> Hit {
        let command = ui.io().key_super() || ui.io().key_ctrl();
        if command {
            if strip.key(ui, Press::C) {
                CLIP.with(|c| *c.borrow_mut() = Some(Clip::of(value, &self.along, self.kept)));
            }
            if strip.key(ui, Press::V) && self.no_paste(value).is_none() {
                return self.paste(value);
            }
            return Hit::default();
        }
        let last = count(value).saturating_sub(1);
        if strip.key(ui, Press::UpArrow) {
            *on = on.saturating_sub(1);
        }
        if strip.key(ui, Press::DownArrow) {
            *on = (*on + 1).min(last);
        }
        if self.fixed || count(value) == 0 {
            return Hit::default();
        }
        let by = f64::from(i8::from(strip.key(ui, Press::RightArrow)) - i8::from(strip.key(ui, Press::LeftArrow)));
        if by != 0.0 {
            let step = if shift { self.along.step * 0.1 } else { self.along.step };
            let at = value.curve().map_or(0.0, |c| c.keys()[*on].at);
            if let Some(n) = moved(value, &self.along, *on, at + by * step) {
                *on = n;
                return Hit::ONCE;
            }
        }
        let take = strip.key(ui, Press::Delete) || strip.key(ui, Press::Backspace);
        if take && taken(value, *on) { Hit::ONCE } else { Hit::default() }
    }

    /// Why the copied gradient cannot go here.
    fn no_paste<V: Value>(&self, value: &Keyed<V>) -> Option<&'static str> {
        CLIP.with(|c| match c.borrow().as_ref() {
            None => Some("Copy a gradient first"),
            Some(clip) if self.fixed && clip.stops.len() != count(value) => Some("It has another number of stops, and these stay as they are"),
            Some(_) => None,
        })
    }

    fn paste<V: Value>(&self, value: &mut Keyed<V>) -> Hit {
        let Some(clip) = CLIP.with(|c| c.borrow().clone()) else { return Hit::default() };
        if self.fixed {
            // The colours alone: the places are not its to give.
            let changed = listed(value, |keys| {
                for (key, (_, numbers, _)) in keys.iter_mut().zip(&clip.stops) {
                    key.value = with(&key.value, self.kept.from(clip.kept, *numbers));
                }
            });
            return if changed { Hit::ONCE } else { Hit::default() };
        }
        *value = clip.onto(value, &self.along, self.kept);
        Hit::ONCE
    }

    fn menu<V: Value>(&self, ui: &Ui, value: &mut Keyed<V>, on: &mut usize) -> Hit {
        let mut hit = Hit::default();
        let stops = count(value);
        if !self.fixed && stops > 0 {
            let now = value.curve().map(|c| c.keys()[*on].ease);
            for ease in EASES {
                let row = MenuRow::new(ease.name(), ease.name()).does("How its colour goes on to the next stop").radio(now == Some(ease));
                if row.show(ui) && let Keyed::Curve(c) = value {
                    c.set_ease(*on, ease);
                    hit = Hit::ONCE;
                }
            }
            menu::rule(ui);
        }
        if MenuRow::new("copy", "Copy the gradient").does("For another gradient, along anything").key(Bound::Own("Cmd+C")).show(ui) {
            CLIP.with(|c| *c.borrow_mut() = Some(Clip::of(value, &self.along, self.kept)));
        }
        if MenuRow::new("paste", "Paste the gradient").does("Stretched to this one's length").key(Bound::Own("Cmd+V")).off(self.no_paste(value)).show(ui) {
            hit = self.paste(value);
        }
        if self.fixed {
            return hit;
        }
        menu::rule(ui);
        let few = |n: usize, why: &'static str| (stops < n).then_some(why);
        if MenuRow::new("turn", "Turn it round").does("Its colours the other way round").off(few(2, "It has one colour")).show(ui) && turned(value, &self.along) {
            *on = stops - 1 - *on;
            hit = Hit::ONCE;
        }
        if MenuRow::new("spread", "Spread the stops").does("The same room between each and the next").off(few(3, "It has nothing between two stops")).show(ui)
            && spread(value)
        {
            hit = Hit::ONCE;
        }
        if MenuRow::new("take", "Delete the stop").danger().key(Bound::Own("Delete")).off(few(1, "It has no stops")).show(ui) && taken(value, *on) {
            hit = Hit::ONCE;
        }
        hit
    }

    fn paint<V: Value>(&self, ui: &Ui, strip: &Touch, value: &Keyed<V>, look: &impl Fn(&Keyed<V>, f64) -> V, on: Option<usize>, going: bool) {
        let dl = theme::paint();
        let (a, b) = (strip.min, [strip.max[0], strip.min[1] + BAR]);
        let (left, right) = (a[0] + HALF, b[0] - HALF);
        let seen = |at: f64| {
            let c = self.kept.read(raw(&look(value, at)));
            let [r, g, b] = c.shown;
            [r, g, b, c.alpha]
        };
        if V::PARTS > 3 {
            squares(&dl, a, b);
        }
        // A colour every two points, and on both sides of a step.
        let mut places: Vec<f64> = (0..=((right - left) / 2.0) as usize).map(|n| self.along.at(n as f64 * 2.0 / f64::from((right - left).max(1.0)))).collect();
        places.push(self.along.ends[1]);
        let keys = value.curve().map_or(&[][..], |c| c.keys());
        places.extend(keys.iter().flat_map(|k| [k.at - self.along.long() * APART, k.at]).filter(|at| self.along.held(*at) == *at));
        places.sort_by(f64::total_cmp);
        if self.along.ends[1] < self.along.ends[0] {
            places.reverse();
        }
        let ends = self.along.ends.map(seen);
        fill(&dl, a, [left, b[1]], ends[0]);
        fill(&dl, [right, a[1]], b, ends[1]);
        let x = |at: f64| self.place_x(strip, at);
        for pair in places.windows(2) {
            dl.add_rect_across([x(pair[0]), a[1]], [x(pair[1]), b[1]], theme::ink(seen(pair[0])), theme::ink(seen(pair[1])));
        }
        line(&dl, a, b, self.change.colour().unwrap_or(if strip.hovered { t::LABEL } else { t::FIELD_LINE }));
        for (n, key) in keys.iter().enumerate() {
            let on = on == Some(n);
            let c = self.kept.read(raw(&key.value));
            stop(&dl, [x(key.at), b[1]], c, on, on && going);
        }
        self.write(ui, &dl, strip, keys.iter().map(|k| k.at), on);
    }

    /// The words under the bar: its ends, and the place of the stop in hand.
    fn write(&self, ui: &Ui, dl: &Paint, strip: &Touch, mut stops: impl Iterator<Item = f64>, on: Option<usize>) {
        let (left, right, y) = (strip.min[0], strip.max[0], strip.max[1]);
        let wide = |words: &str| ui.calc_text_size(words)[0].ceil();
        let mut taken = [f32::MAX, f32::MIN];
        if let Some(at) = on.and_then(|n| stops.nth(n)) {
            let words = self.along.say(at);
            let w = wide(&words);
            let x = (self.place_x(strip, at) - w * 0.5).clamp(left, (right - w).max(left));
            text(ui, dl, x, y, WORDS, w + 1.0, t::TEXT, &words);
            taken = [x - space::EDGE, x + w + space::EDGE];
        }
        let [first, last] = self.along.ends.map(|at| self.along.say(at));
        for (words, x) in [(&first, left), (&last, right - wide(&last))] {
            if x + wide(words) < taken[0] || x > taken[1] {
                text(ui, dl, x, y, WORDS, wide(words) + 1.0, t::DIM, words);
            }
        }
    }

    /// The fields of the stop in hand; of a fixed colour, its colour.
    fn figures<V: Value>(&self, ui: &Ui, value: &mut Keyed<V>, look: &impl Fn(&Keyed<V>, f64) -> V, on: &mut usize) -> Hit {
        let id = |part: &str| format!("{}-{part}", self.id);
        let tools = if self.fixed { 0.0 } else { 2.0 * (size::FIELD + space::ICON) };
        let name = if count(value) > 0 { "Stop's colour" } else { "Colour" };
        let tip = Tip::new(name, if count(value) > 0 { "The colour at the stop in hand" } else { "The same all along. Add a stop to change it" });
        let of = id("colour");
        let field = ColourField::new(&of, tip, self.width - tools, self.kept).strong(self.most).change(self.change).off(self.off);
        let mut hit = Hit::default();
        match value {
            Keyed::Fixed(v) => hit = hit.and(field.show(ui, v)),
            Keyed::Curve(c) => {
                let mut v = c.keys()[*on].value;
                let did = field.show(ui, &mut v);
                if did.changed && c.set_value(*on, v).is_err() {
                    return hit;
                }
                hit = hit.and(did);
            }
        }
        if self.fixed {
            return hit;
        }
        ui.same_line_with_spacing(0.0, space::ICON);
        let add = Tip::new("Add a stop", "Puts one half way to the next. A double click on the bar puts one there");
        if Tool::new(&id("add"), Icon::Add, add.name, add.does).side(size::FIELD).off(self.off).show(ui) {
            let at = self.room_after(value, *on);
            hit = hit.and(self.add(value, look, at, on));
        }
        ui.same_line_with_spacing(0.0, space::ICON);
        let none = (count(value) == 0).then_some("It has no stops");
        if Tool::new(&id("take"), Icon::Close, "Remove the stop", "Takes the stop in hand away").side(size::FIELD).off(self.off.or(none)).show(ui) && taken(value, *on) {
            *on = on.saturating_sub(1);
            hit = Hit::ONCE;
        }
        let Some(key) = value.curve().and_then(|c| c.keys().get(*on)).copied() else { return hit };
        let half = ((self.width - space::ICON) * 0.5).floor();
        let mut at = key.at as f32;
        let place = Tip::new(self.along.name, "Where the stop is");
        let (said, of) = (self.along.say(key.at), id("at"));
        let unit = if self.along.clock { &said } else { self.along.unit };
        let ends = self.along.ends.map(|v| v as f32);
        let number = Number::new(&of, place, half).ends(ends).step(self.along.step as f32 * 0.25, self.along.decimals).unit(unit).off(self.off);
        let mut slid = Hit::default();
        if number.show(ui, &mut at) && let Some(n) = moved(value, &self.along, *on, f64::from(at)) {
            (*on, slid.changed) = (n, true);
        }
        // SAFETY: reads the last item's id on the UI thread's context.
        let item = unsafe { dear_imgui_rs::sys::igGetItemID() };
        hit = hit.and(settled(ui, item, slid.changed));
        ui.same_line_with_spacing(0.0, space::ICON);
        let ease = Tip::new("Goes on", "How its colour goes on to the next stop");
        let names = EASES.map(Ease::name);
        let now = EASES.iter().position(|e| *e == key.ease).unwrap_or(EASES.len());
        let of = id("ease");
        let combo = Combo::new(&of, ease, key.ease.name(), self.width - half - space::ICON).off(self.off);
        if let Some(n) = combo.choose(ui, &names, now) && let Keyed::Curve(c) = value {
            c.set_ease(*on, EASES[n]);
            hit = Hit::ONCE;
        }
        hit
    }

    /// Half way from stop `on` to the next, or to the end, or back from it.
    fn room_after<V: Value>(&self, value: &Keyed<V>, on: usize) -> f64 {
        let [first, last] = self.along.ends;
        let Some(c) = value.curve() else { return first };
        let here = c.keys()[on].at;
        let next = c.keys().get(on + 1).map_or(first.max(last), |k| k.at);
        if (next - here).abs() > self.along.long() * 0.02 {
            return (here + next) * 0.5;
        }
        let back = on.checked_sub(1).map_or(first.min(last), |n| c.keys()[n].at);
        (here + back) * 0.5
    }
}

/// Grey squares, to see through a colour to.
pub(super) fn squares(dl: &Paint, a: [f32; 2], b: [f32; 2]) {
    fill(dl, a, b, SQUARES[0]);
    let [across, down] = [0, 1].map(|i| ((b[i] - a[i]) / SQUARE).ceil() as usize);
    for (n, m) in (0..down).flat_map(|m| (0..across).map(move |n| (n, m))).filter(|(n, m)| (n + m) % 2 == 1) {
        let at = [a[0] + n as f32 * SQUARE, a[1] + m as f32 * SQUARE];
        fill(dl, at, [(at[0] + SQUARE).min(b[0]), (at[1] + SQUARE).min(b[1])], SQUARES[1]);
    }
}

const SQUARES: [[f32; 4]; 2] = [[0.35, 0.35, 0.35, 1.0], [0.55, 0.55, 0.55, 1.0]];

/// A stop: its colour in a mark that points at its place on the bar's foot.
fn stop(dl: &Paint, [x, y]: [f32; 2], c: Colour, on: bool, going: bool) {
    let shape = |by: f32| {
        [[x, y + 1.0 - by], [x + HALF + by, y + 5.0], [x + HALF + by, y + MARK - 1.0 + by], [x - HALF - by, y + MARK - 1.0 + by], [x - HALF - by, y + 5.0]]
    };
    let edge = if on { t::LINK } else { t::LABEL };
    let faint = if going { 0.35 } else { 1.0 };
    dl.add_poly(&shape(0.5), theme::ink(theme::faded(edge, faint)));
    dl.add_poly(&shape(-1.0), theme::ink(theme::faded(t::WINDOW, faint)));
    fill(dl, [x - HALF + 2.0, y + 5.0], [x + HALF - 2.0, y + MARK - 2.0], theme::faded(c.ink(), faint));
}

/// The colour of `v`, for a page that says it in words.
pub(crate) fn seen<V: Value>(kept: Kept, v: &V) -> Colour {
    kept.read(raw(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    type Three = Keyed<[f32; 3]>;

    fn day() -> Three {
        Keyed::Curve(Curve::new(vec![Key::new(6.0, [1.0, 0.5, 0.25]), Key::eased(12.0, [1.0; 3], Ease::Step), Key::new(18.0, [2.0, 0.5, 0.0])]).unwrap())
    }

    fn places(k: &Three) -> Vec<f64> {
        k.curve().map_or_else(Vec::new, |c| c.keys().iter().map(|k| k.at).collect())
    }

    #[test]
    fn a_stop_goes_past_another_and_never_onto_it() {
        let mut k = day();
        assert_eq!(moved(&mut k, &Along::HOURS, 0, 14.0), Some(1));
        assert_eq!(places(&k), [12.0, 14.0, 18.0]);
        assert_eq!(k.at(14.0), [1.0, 0.5, 0.25], "it took its colour along");
        assert_eq!(moved(&mut k, &Along::HOURS, 1, 18.0), None);
        assert_eq!(places(&k), [12.0, 14.0, 18.0]);
        assert_eq!(moved(&mut k, &Along::HOURS, 2, 99.0), Some(2));
        assert_eq!(places(&k)[2], 24.0, "no further than the end");
    }

    #[test]
    fn a_stop_added_changes_no_colour_until_it_is_given_one() {
        let mut k = day();
        let before: Vec<_> = (0..=24).map(|h| k.at(f64::from(h))).collect();
        let there = k.at(9.0);
        assert_eq!(put(&mut k, &Along::HOURS, 9.0, there), Some(1));
        let after: Vec<_> = (0..=24).map(|h| k.at(f64::from(h))).collect();
        for (a, b) in before.iter().zip(&after) {
            assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6), "{a:?} {b:?}");
        }
        // At a stop there is, it is that stop's.
        assert_eq!((put(&mut k, &Along::HOURS, 9.000_1, [0.0; 3]), count(&k)), (Some(1), 4));
    }

    #[test]
    fn without_its_last_stop_it_is_one_colour() {
        let mut k = Keyed::Fixed([0.2f32, 0.3, 0.4]);
        assert_eq!(put(&mut k, &Along::SHARE, 0.5, [0.2, 0.3, 0.4]), Some(0));
        assert!(taken(&mut k, 0));
        assert_eq!(k, Keyed::Fixed([0.2, 0.3, 0.4]));
        assert!(!taken(&mut k, 0));
    }

    #[test]
    fn turned_round_twice_and_spread_it_is_where_it_was() {
        let mut k = day();
        assert!(turned(&mut k, &Along::HOURS));
        assert_eq!((places(&k), k.at(6.0)), (vec![6.0, 12.0, 18.0], [2.0, 0.5, 0.0]));
        let mut off = Keyed::Curve(Curve::new(vec![Key::new(1.0, [0.0f32; 3]), Key::new(2.0, [0.5; 3]), Key::new(9.0, [1.0; 3])]).unwrap());
        assert!(spread(&mut off));
        assert_eq!(places(&off), [1.0, 5.0, 9.0]);
        assert!(turned(&mut off, &Along::HOURS));
        assert_eq!(places(&off), [15.0, 19.0, 23.0]);
    }

    #[test]
    fn a_copied_one_is_stretched_to_the_other_and_keeps_its_look() {
        let clip = Clip::of(&day(), &Along::HOURS, Kept::Light);
        let fog = Along::units("Distance", [0.0, 400.0]);
        let onto = clip.onto(&Keyed::Fixed([0.0f64; 4]), &fog, Kept::Screen);
        let keys = onto.curve().unwrap().keys();
        assert_eq!(keys.iter().map(|k| k.at).collect::<Vec<_>>(), [100.0, 200.0, 300.0]);
        assert_eq!((keys[1].ease, keys[1].value[3]), (Ease::Step, 1.0));
        let (a, b) = (Kept::Light.read([1.0, 0.5, 0.25, 1.0]), seen(Kept::Screen, &keys[0].value));
        assert!(a.shown.iter().zip(b.shown).all(|(a, b)| (a - b).abs() < 1e-5), "{a:?} {b:?}");
        assert_eq!(seen(Kept::Screen, &keys[2].value).strength, 2.0);
        // Back where it came from, to the bit.
        assert_eq!(clip.onto(&day(), &Along::HOURS, Kept::Light), day());
    }

    #[test]
    fn a_number_nobody_changed_keeps_every_place_it_had() {
        let was = [0.123_456_789_012_f64, 0.5, 0.25, 1.0];
        let to = with(&was, [raw(&was)[0], 0.75, 0.25, 1.0]);
        assert_eq!(to, [was[0], 0.75, 0.25, 1.0]);
    }

    #[test]
    fn a_place_is_said_as_what_it_is_along() {
        assert_eq!(Along::HOURS.say(14.5), "14:30");
        assert_eq!(Along::units("Distance", [0.0, 400.0]).say(120.0), "120 units");
        assert_eq!((Along::units("Height", [0.0, 400.0]).step, Along::units("Height", [0.0, 3.0]).step), (5.0, 0.05));
        assert_eq!(Along::HOURS.snapped(14.6, false), 14.5);
    }
}
