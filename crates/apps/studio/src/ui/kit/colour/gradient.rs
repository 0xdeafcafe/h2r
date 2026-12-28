//! A colour that changes along something: a distance, a height, a day. Its
//! field is a bar in its colours, which opens the picker's window with the
//! stops over the colour of the one in hand ([`super::strip`]).
//!
//! The value is a [`Keyed`] colour of [`key_curves`], as the files and the
//! game's functions have it, in the numbers it is kept in ([`Kept`]) and
//! at the places it is kept at ([`Along`]). A fixed one is a bar of one
//! colour until a stop goes in.

use dear_imgui_rs::{Key as Press, Ui};
use key_curves::{Keyed, Value};

use super::Hit;
use super::field::settled;
use super::picker::{self, Of};
use super::stops::{self, Clip, Past, Stops, raw};
use super::strip::{self, Laid, Strip};
use super::value::Kept;
use crate::theme::{self, Paint};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::Change;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::touch::{fill, line, touch};

pub(crate) use super::stops::Along;

/// The squares under a colour that is seen through.
const SQUARE: f32 = 5.0;
/// A bar's washes are this wide at the most: an ease and a light over white
/// are curves the eye would see the corners of.
const WASH: f32 = 4.0;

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
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let mut next = stops::out_of(value);
        let past = Past::of(&next, &self.along, |at| raw(&look(value, at)));
        let changed = self.draw(ui, V::PARTS > 3, &mut next, past);
        if changed.0 {
            *value = stops::back(value, &next);
        }
        settled(ui, changed.1, changed.0)
    }

    /// Whether `k` was changed, and the field's id.
    fn draw(&self, ui: &Ui, sheer: bool, k: &mut Stops, past: Past) -> (bool, u32) {
        let says = match stops::count(k) {
            0 => "One colour all along. Press it to put stops in".to_owned(),
            n => format!("{n} stops from {} to {}. Press it to change them", self.along.say(self.along.ends[0]), self.along.say(self.along.ends[1])),
        };
        let tip = if self.tip.note.is_empty() { self.tip.note(&says) } else { self.tip };
        let on = touch(ui, &format!("##{}", self.id), [self.width.max(1.0), size::field()], &tip.key(Bound::Own("Cmd+C, Cmd+V")));
        let laid = Laid { along: self.along, kept: self.kept, most: self.most, sheer, fixed: self.fixed };
        let of = Of { id: on.id, name: self.tip.name, kept: self.kept, most: self.most, sheer, off: self.off };

        let dl = theme::paint();
        let (a, b) = ([on.min[0], on.min[1] + 3.0], [on.max[0], on.max[1] - 3.0]);
        if sheer {
            squares(&dl, a, b);
        }
        paint(&dl, a, b, &self.along, self.kept, k, |at| past.at(k, &self.along, at));
        let open = picker::is_on(on.id);
        let edge = if open { t::ACCENT_HOVER } else { self.change.colour().unwrap_or(on.ease(t::FIELD_LINE, t::TEXT, t::ACCENT)) };
        line(&dl, a, b, edge);
        on.ring(ui, &dl, false);

        let clip = Clip::of(k, &self.along, self.kept);
        let name = self.tip.name;
        drag::carry(ui, &on, || Carried { what: Cargo::Gradient(clip.clone()), name: name.to_owned(), icon: Icon::Colour, picture: None, count: 1 });
        let next = picker::passes(ui, on.id);
        let mut changed = picker::follow_stops(ui, &of, laid, k, past.clone());
        let list = format!("##{}-picker", self.id);
        let live = self.off.is_none() && crate::ui::kit::touch::posed().is_none();
        let posed = crate::paint_probe::pose::colour(self.id, self.tip.name)
            .filter(|_| !picker::is_on(of.id));
        if live && (on.clicked || next || posed.is_some()) {
            // The stop under the pointer is the one in hand.
            let x = if on.clicked && !on.focused { ui.io().mouse_pos()[0] } else { on.min[0] };
            let near = self.along.at(f64::from((x - on.min[0]) / (on.max[0] - on.min[0]).max(1.0)));
            let stop = match posed {
                Some((pinned, stop, at)) => {
                    picker::place_capture(pinned, at);
                    stop.unwrap_or_else(|| stops::nearest(k, near))
                }
                None => stops::nearest(k, near),
            };
            picker::open_stops(ui, &list, &of, &on, Strip::new(laid, k, past, stop));
        }
        changed |= picker::popup_stops(ui, &list, &of, &on, k);
        if !live {
            return (changed, on.id);
        }

        let refuses = |clip: &Clip| strip::refuses(self.fixed, k, clip);
        let takes = |c: &Carried| match &c.what {
            Cargo::Gradient(clip) => Some(refuses(clip).map_or_else(|| Ok("Copy the gradient here".to_owned()), |why| Err(why.to_owned()))),
            _ => None,
        };
        let mut wear = match drag::land(ui, on.min, on.max, takes).map(|c| c.what) {
            Some(Cargo::Gradient(clip)) => Some(clip),
            _ => None,
        };
        if ui.io().key_super() || ui.io().key_ctrl() {
            if on.key(ui, Press::C) {
                strip::copy(clip.clone());
            }
            if on.key(ui, Press::V) {
                wear = wear.or(strip::copied(refuses).ok());
            }
        }
        let rows = format!("##{}-menu", self.id);
        if on.asks_menu(ui) {
            menu::open_here(ui, &rows);
        }
        if let Some(_list) = menu::here(ui, &rows) {
            wear = wear.or(strip::copy_rows(ui, &clip, refuses));
        }
        if let Some(clip) = wear {
            let mut to = Strip::new(laid, k, Past::default(), 0);
            to.wear(&clip);
            changed |= to.stops != *k;
            *k = to.stops;
        }
        (changed, on.id)
    }
}

/// `a`..`b` in the colours `at` gives along it, with an edge where a step
/// is.
pub(super) fn paint(dl: &Paint, a: [f32; 2], b: [f32; 2], along: &Along<'_>, kept: Kept, k: &Stops, at: impl Fn(f64) -> [f32; 4]) {
    let wide = (b[0] - a[0]).max(1.0);
    let ink = |place: f64| {
        let c = kept.read(at(place));
        let [r, g, bl, _] = c.ink();
        theme::value_ink([r, g, bl, c.alpha])
    };
    let mut cuts: Vec<f32> = vec![0.0, 1.0];
    cuts.extend((0..stops::count(k)).filter_map(|n| stops::place(k, n)).map(|p| along.share(p)));
    cuts.sort_by(f32::total_cmp);
    cuts.dedup();
    for pair in cuts.windows(2) {
        let parts = ((pair[1] - pair[0]) * wide / WASH).ceil().max(1.0);
        for n in 0..parts as usize {
            let share = |n: f32| pair[0] + (pair[1] - pair[0]) * n / parts;
            let (from, to) = (share(n as f32), share(n as f32 + 1.0));
            // Just short of the next stop, so that a step holds up to it.
            let end = f64::from(to) - f64::from(to - from) * 1e-3;
            dl.add_rect_across([a[0] + from * wide, a[1]], [a[0] + to * wide, b[1]], ink(along.at(f64::from(from))), ink(along.at(end)));
        }
    }
}

/// Grey squares, to see through a colour to.
pub(super) fn squares(dl: &Paint, a: [f32; 2], b: [f32; 2]) {
    fill(dl, a, b, t::SQUARES[0]);
    let [across, down] = [0, 1].map(|i| ((b[i] - a[i]) / SQUARE).ceil() as usize);
    for (n, m) in (0..down).flat_map(|m| (0..across).map(move |n| (n, m))).filter(|(n, m)| (n + m) % 2 == 1) {
        let at = [a[0] + n as f32 * SQUARE, a[1] + m as f32 * SQUARE];
        fill(dl, at, [(at[0] + SQUARE).min(b[0]), (at[1] + SQUARE).min(b[1])], t::SQUARES[1]);
    }
}
