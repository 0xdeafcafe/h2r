//! A gradient's stops, without a window: what each edit does to them, and
//! how the numbers a field keeps go in and come back.
//!
//! The window works on four numbers a stop ([`Stops`]), whatever the field
//! keeps. [`out_of`] makes them and [`back`] puts them back: a number nobody
//! changed keeps every place it had.
//!
//! Half way between two stops is not always half way along: a stop keeps
//! that place ([`half`]) as the handles of a [`Ease::Free`] stretch, so any
//! reader of the curve has it. The handles are lengths, so every edit takes
//! the places off first and puts them back after ([`listed`]).

use key_curves::{Curve, Ease, Handle, Key, Keyed, Value};

use super::value::Kept;

/// A gradient's four numbers a stop, as they are kept.
pub(super) type Stops = Keyed<[f32; 4]>;

/// A place is told from the next one by this share of the whole length.
pub(super) const APART: f64 = 1e-4;
/// How near a stop the half-way place can be pulled, as a share.
pub(super) const NEAREST: f64 = 0.25;
/// Stops a gradient keeps when others are taken out.
const LAST: usize = 2;

/// What a gradient runs along.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Along<'a> {
    /// What a place on it is: `Distance`, `Height`, `Hour`.
    pub name: &'a str,
    pub ends: [f64; 2],
    pub unit: &'a str,
    /// What a drag goes by, and an arrow; with Shift ten times it.
    pub step: f64,
    pub decimals: usize,
    /// Its places are said as a clock does.
    pub clock: bool,
}

impl<'a> Along<'a> {
    /// A day, midnight to midnight.
    pub(crate) const HOURS: Along<'static> = Along { name: "Hour", ends: [0.0, 24.0], unit: "h", step: 0.25, decimals: 2, clock: true };
    /// From the start of something to its end, as a share.
    pub(crate) const SHARE: Along<'static> = Along { name: "At", ends: [0.0, 1.0], unit: "%", step: 0.01, decimals: 0, clock: false };

    /// A length in world units.
    pub(crate) fn units(name: &'a str, ends: [f64; 2]) -> Self {
        let step = (ends[1] - ends[0]).abs() / 100.0;
        // A round step: 1, 2 or 5 of a power of ten.
        let ten = 10f64.powf(step.max(1e-6).log10().floor());
        let step = [1u8, 2, 5, 10].into_iter().map(|n| f64::from(n) * ten).find(|s| *s >= step * 0.999).unwrap_or(ten);
        Along { name, ends, unit: "units", step, decimals: if step >= 1.0 { 0 } else { 2 }, clock: false }
    }

    pub(super) fn long(&self) -> f64 {
        (self.ends[1] - self.ends[0]).abs().max(f64::MIN_POSITIVE)
    }

    /// What a place on it is said as many times of: a share is said out of a
    /// hundred.
    pub(super) fn by(&self) -> f64 {
        if self.unit == "%" && self.ends == [0.0, 1.0] { 100.0 } else { 1.0 }
    }

    /// Where `at` is, 0 to 1.
    pub(super) fn share(&self, at: f64) -> f32 {
        ((at - self.ends[0]) / (self.ends[1] - self.ends[0])).clamp(0.0, 1.0) as f32
    }

    pub(super) fn at(&self, share: f64) -> f64 {
        self.ends[0] + (self.ends[1] - self.ends[0]) * share.clamp(0.0, 1.0)
    }

    pub(super) fn held(&self, at: f64) -> f64 {
        at.clamp(self.ends[0].min(self.ends[1]), self.ends[0].max(self.ends[1]))
    }

    /// `at` on the nearest step.
    pub(super) fn snapped(&self, at: f64) -> f64 {
        self.held((at / self.step).round() * self.step)
    }

    pub(crate) fn say(&self, at: f64) -> String {
        if self.clock {
            let minutes = (at * 60.0).round() as i64;
            return format!("{:02}:{:02}", minutes / 60, minutes % 60);
        }
        let space = if matches!(self.unit, "" | "%") { "" } else { " " };
        format!("{:.*}{space}{}", self.decimals, at * self.by(), self.unit)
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

fn keys<V: Value>(k: &Keyed<V>) -> &[Key<V>] {
    k.curve().map_or(&[], |c| c.keys())
}

fn bits(v: [f32; 4]) -> [u32; 4] {
    v.map(f32::to_bits)
}

fn curve<V: Value>(keys: Vec<Key<V>>, was: Option<[key_curves::Beyond; 2]>) -> Option<Curve<V>> {
    let mut c = Curve::new(keys).ok()?;
    if let Some([before, after]) = was {
        (c.before, c.after) = (before, after);
    }
    Some(c)
}

/// A field's gradient as four numbers a stop.
pub(super) fn out_of<V: Value>(k: &Keyed<V>) -> Stops {
    let Keyed::Curve(c) = k else { return Keyed::Fixed(raw(&k.at(0.0))) };
    let bare = |h: Handle<V>| Handle { at: h.at, value: [0, 1, 2, 3].map(|i| if i < V::PARTS { h.value.part(i) as f32 } else { 0.0 }) };
    let all = c.keys().iter().map(|k| Key { at: k.at, value: raw(&k.value), ease: k.ease, before: k.before.map(bare), after: k.after.map(bare), split: k.split });
    curve(all.collect(), Some([c.before, c.after])).map_or_else(|| Keyed::Fixed(raw(&c.keys()[0].value)), Keyed::Curve)
}

/// `now` as the field keeps it, where `was` is what it has.
pub(super) fn back<V: Value>(was: &Keyed<V>, now: &Stops) -> Keyed<V> {
    let old = keys(was);
    // A stop that moved is found by its colour, one that was coloured by its
    // place.
    let value = |at: f64, to: [f32; 4]| {
        let same = old.iter().find(|k| bits(raw(&k.value)) == bits(to)).or_else(|| old.iter().find(|k| k.at == at));
        with(&same.map_or_else(|| was.at(at), |k| k.value), to)
    };
    let full = |h: Handle<[f32; 4]>| Handle { at: h.at, value: V::from_parts(|i| h.value.get(i).map_or(0.0, |v| f64::from(*v))) };
    match now {
        Keyed::Fixed(v) => Keyed::Fixed(match was {
            Keyed::Fixed(there) => with(there, *v),
            Keyed::Curve(c) => value(c.span().0, *v),
        }),
        Keyed::Curve(c) => {
            let all = c.keys().iter().map(|k| Key { at: k.at, value: value(k.at, k.value), ease: k.ease, before: k.before.map(full), after: k.after.map(full), split: k.split });
            curve(all.collect(), Some([c.before, c.after])).map_or_else(|| was.clone(), Keyed::Curve)
        }
    }
}

/// Whether both are the same gradient to look at: what a field stores can
/// be coarser than what was picked.
pub(super) fn alike(a: &Stops, b: &Stops) -> bool {
    const SAME: f32 = 0.004;
    let near = |a: [f32; 4], b: [f32; 4]| a.into_iter().zip(b).all(|(a, b)| (a - b).abs() <= SAME * a.abs().max(1.0));
    let there = |a: f64, b: f64| (a - b).abs() <= 1e-5 * a.abs().max(1.0);
    match (a, b) {
        (Keyed::Fixed(a), Keyed::Fixed(b)) => near(*a, *b),
        (Keyed::Curve(a), Keyed::Curve(b)) => {
            a.keys().len() == b.keys().len() && a.keys().iter().zip(b.keys()).all(|(a, b)| there(a.at, b.at) && a.ease == b.ease && near(a.value, b.value)) && {
                let halves = |c: &Curve<[f32; 4]>, n| pulled(c.keys(), n).unwrap_or(0.5);
                (0..a.keys().len()).all(|n| (halves(a, n) - halves(b, n)).abs() < 1e-3)
            }
        }
        _ => false,
    }
}

/// A stop off the curve: its key without handles, and where half way to the
/// next one is when that was pulled.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stop {
    pub key: Key<[f32; 4]>,
    pub half: Option<f64>,
}

/// Where between stop `n` and the next the colour is half way, when it was
/// pulled there.
fn pulled(keys: &[Key<[f32; 4]>], n: usize) -> Option<f64> {
    let (key, next) = (keys.get(n)?, keys.get(n + 1)?);
    if key.ease != Ease::Free {
        return None;
    }
    let run = next.at - key.at;
    let a = key.after.map_or(1.0 / 3.0, |h| (h.at / run).clamp(0.0, 1.0));
    let b = next.before.map_or(2.0 / 3.0, |h| (1.0 + h.at / run).clamp(0.0, 1.0));
    Some(0.375 * (a + b) + 0.125)
}

/// Where between stop `n` and the next the colour is half way, 0 to 1.
/// `None` for the last one, and for a step, which has no way between.
pub(super) fn half(k: &Stops, n: usize) -> Option<f64> {
    let keys = keys(k);
    keys.get(n + 1)?;
    match keys[n].ease {
        Ease::Step => None,
        Ease::EaseIn => Some(0.5f64.sqrt()),
        Ease::EaseOut => Some(1.0 - 0.5f64.sqrt()),
        Ease::Free => pulled(keys, n),
        Ease::Linear | Ease::Smooth | Ease::EaseInOut => Some(0.5),
    }
}

/// The stops of `k` changed as a list, in any order. A list that makes no
/// curve leaves it as it was.
pub(super) fn listed(k: &mut Stops, change: impl FnOnce(&mut Vec<Stop>)) -> bool {
    let Some(was) = k.curve() else { return false };
    let all = was.keys();
    let mut stops: Vec<Stop> = (0..all.len()).map(|n| Stop { key: Key { before: None, after: None, split: false, ..all[n] }, half: pulled(all, n) }).collect();
    change(&mut stops);
    stops.sort_by(|a, b| a.key.at.total_cmp(&b.key.at));
    let mut keys: Vec<Key<[f32; 4]>> = stops.iter().map(|s| s.key).collect();
    for (n, stop) in stops.iter().enumerate() {
        match stop.half.filter(|_| n + 1 < keys.len()) {
            Some(at) => pull(&mut keys, n, at),
            None if keys[n].ease == Ease::Free => keys[n].ease = Ease::Linear,
            None => {}
        }
    }
    let Some(next) = curve(keys, Some([was.before, was.after])) else { return false };
    let changed = next != *was;
    *k = Keyed::Curve(next);
    changed
}

/// Puts half way between stop `n` and the next at `at`: an even colour, by a
/// pace that is not.
fn pull(keys: &mut [Key<[f32; 4]>], n: usize, at: f64) {
    let by = (at.clamp(NEAREST, 1.0 - NEAREST) - 0.5) / 0.75;
    let run = keys[n + 1].at - keys[n].at;
    let (a, b) = (keys[n].value, keys[n + 1].value);
    let third = |sign: f32| [0, 1, 2, 3].map(|i| sign * (b[i] - a[i]) / 3.0);
    keys[n].ease = Ease::Free;
    keys[n].after = Some(Handle { at: ((1.0 / 3.0 + by) * run).max(0.0), value: third(1.0) });
    keys[n + 1].before = Some(Handle { at: (-(1.0 / 3.0 - by) * run).min(0.0), value: third(-1.0) });
    (keys[n].split, keys[n + 1].split) = (true, true);
}

/// Half way between stop `n` and the next goes to `at`, 0 to 1.
pub(super) fn set_half(k: &mut Stops, n: usize, at: f64) -> bool {
    n + 1 < count(k) && listed(k, |stops| stops[n].half = Some(at.clamp(NEAREST, 1.0 - NEAREST)))
}

pub(super) fn count(k: &Stops) -> usize {
    keys(k).len()
}

/// Where stop `n` is.
pub(super) fn place(k: &Stops, n: usize) -> Option<f64> {
    keys(k).get(n).map(|k| k.at)
}

/// The stop nearest to `at`; the first of one colour.
pub(super) fn nearest(k: &Stops, at: f64) -> usize {
    let far = |n: &usize| (keys(k)[*n].at - at).abs();
    (0..count(k)).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0)
}

/// What stop `n` has; of one colour, that.
pub(super) fn value(k: &Stops, n: usize) -> [f32; 4] {
    match k {
        Keyed::Fixed(v) => *v,
        Keyed::Curve(c) => c.keys()[n.min(c.keys().len() - 1)].value,
    }
}

pub(super) fn set_value(k: &mut Stops, n: usize, to: [f32; 4]) -> bool {
    if let Keyed::Fixed(v) = k {
        let changed = bits(*v) != bits(to);
        *v = to;
        return changed;
    }
    listed(k, |stops| {
        if let Some(stop) = stops.get_mut(n) {
            stop.key.value = to;
        }
    })
}

/// How stop `n` goes on to the next.
pub(super) fn set_ease(k: &mut Stops, n: usize, ease: Ease) -> bool {
    listed(k, |stops| {
        if let Some(stop) = stops.get_mut(n) {
            (stop.key.ease, stop.half) = (ease, None);
        }
    })
}

/// The stop at `at`, which there is already or goes in with `value`. One
/// colour gets a stop at both ends first.
pub(super) fn put(k: &mut Stops, along: &Along<'_>, at: f64, value: [f32; 4]) -> Option<usize> {
    if let Keyed::Fixed(v) = k {
        let ends = along.ends.map(|at| Key::new(at, *v));
        *k = Keyed::Curve(Curve::new(ends.to_vec()).ok()?);
    }
    let near = keys(k).iter().position(|key| (key.at - at).abs() <= along.long() * APART);
    if let Some(n) = near {
        set_value(k, n, value);
        return Some(n);
    }
    let ease = keys(k).iter().rev().find(|key| key.at < at).map_or(Ease::Linear, |key| key.ease);
    let ease = if ease == Ease::Free { Ease::Linear } else { ease };
    listed(k, |stops| {
        // The stretch it splits has two ways to go: neither is the one pulled.
        if let Some(before) = stops.iter_mut().rev().find(|s| s.key.at < at) {
            before.half = None;
        }
        stops.push(Stop { key: Key::eased(at, value, ease), half: None });
    });
    k.curve()?.key_at(at)
}

/// Stop `n` at `to`, past others if need be: where it is in order now.
/// `None` when another one is there.
pub(super) fn moved(k: &mut Stops, along: &Along<'_>, n: usize, to: f64) -> Option<usize> {
    let to = along.held(to);
    let all = keys(k);
    all.get(n)?;
    if all.iter().enumerate().any(|(i, key)| i != n && (key.at - to).abs() <= along.long() * APART) {
        return None;
    }
    listed(k, |stops| stops[n].key.at = to);
    k.curve()?.key_at(to)
}

/// Why no stop can be taken out.
pub(super) fn few(k: &Stops) -> Option<&'static str> {
    match count(k) {
        0 => Some("It has one colour all along"),
        n if n <= LAST => Some("The last two stay. One colour all along is in the menu"),
        _ => None,
    }
}

/// Stop `n` taken out. The last two stay.
pub(super) fn taken(k: &mut Stops, n: usize) -> bool {
    few(k).is_none()
        && listed(k, |stops| {
            if n < stops.len() {
                stops.remove(n);
            }
        })
}

/// Its colours the other way round, between the same ends.
pub(super) fn turned(k: &mut Stops, along: &Along<'_>) -> bool {
    let Keyed::Curve(c) = k else { return false };
    let was = c.clone();
    c.reverse();
    let all: Vec<usize> = (0..c.keys().len()).collect();
    let to = along.ends[0] + along.ends[1] - was.span().1;
    c.shift(&all, to - c.span().0, 0.0);
    *c != was
}

/// The same room between each stop and the next.
pub(super) fn spread(k: &mut Stops) -> bool {
    listed(k, |stops| {
        let (first, last, n) = (stops[0].key.at, stops[stops.len() - 1].key.at, stops.len());
        for (i, stop) in stops.iter_mut().enumerate().take(n - 1).skip(1) {
            stop.key.at = first + (last - first) * i as f64 / (n - 1) as f64;
        }
    })
}

/// Half way from stop `on` to the next, or to the end, or back from it.
pub(super) fn room_after(k: &Stops, along: &Along<'_>, on: usize) -> f64 {
    let (first, last) = (along.ends[0].min(along.ends[1]), along.ends[0].max(along.ends[1]));
    let Some(here) = place(k, on) else { return (first + last) * 0.5 };
    let next = place(k, on + 1).unwrap_or(last);
    if (next - here).abs() > along.long() * 0.02 {
        return (here + next) * 0.5;
    }
    let back = on.checked_sub(1).and_then(|n| place(k, n)).unwrap_or(first);
    (here + back) * 0.5
}

/// The colour at each place, with what a field shows past its end stops: a
/// day goes on from midnight where it began.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Past(Vec<[f32; 4]>);

impl Past {
    const PARTS: usize = 48;

    /// Read from what `look` gives, where `k` does not reach both ends.
    pub(super) fn of(k: &Stops, along: &Along<'_>, look: impl Fn(f64) -> [f32; 4]) -> Past {
        let reaches = k.curve().is_none_or(|c| along.ends.iter().all(|at| (c.span().0..=c.span().1).contains(at)));
        if reaches { Past::default() } else { Past((0..=Self::PARTS).map(|n| look(along.at(n as f64 / Self::PARTS as f64))).collect()) }
    }

    pub(super) fn at(&self, k: &Stops, along: &Along<'_>, at: f64) -> [f32; 4] {
        let inside = k.curve().is_none_or(|c| at >= c.span().0 && at <= c.span().1);
        if inside || self.0.len() < 2 {
            return k.at(at);
        }
        let along = along.share(at) * (self.0.len() - 1) as f32;
        let n = (along as usize).min(self.0.len() - 2);
        let (a, b, by) = (self.0[n], self.0[n + 1], along - n as f32);
        [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * by)
    }
}

/// One stop of a [`Clip`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ClipStop {
    /// Its share of the length, 0 to 1.
    pub at: f64,
    pub colour: [f32; 4],
    pub ease: Ease,
    /// Where half way to the next one is, when it was pulled.
    pub half: Option<f64>,
}

/// A gradient apart from any field: its stops by their share of its length,
/// in the numbers they were kept in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Clip {
    pub kept: Kept,
    pub stops: Vec<ClipStop>,
}

impl Clip {
    pub(super) fn of(k: &Stops, along: &Along<'_>, kept: Kept) -> Clip {
        let all = keys(k);
        let stops = all.iter().enumerate().map(|(n, key)| ClipStop {
            at: ((key.at - along.ends[0]) / (along.ends[1] - along.ends[0])).clamp(0.0, 1.0),
            colour: key.value,
            ease: if key.ease == Ease::Free { Ease::Linear } else { key.ease },
            half: pulled(all, n),
        });
        let mut stops: Vec<ClipStop> = stops.collect();
        if let Keyed::Fixed(v) = k {
            stops = [0.0, 1.0].map(|at| ClipStop { at, colour: *v, ease: Ease::Linear, half: None }).to_vec();
        }
        Clip { kept, stops }
    }

    /// Its stops along something else, kept another way; `was` is what they
    /// take the place of.
    pub(super) fn onto(&self, was: &Stops, along: &Along<'_>, kept: Kept) -> Stops {
        let ends = was.curve().map(|c| [c.before, c.after]);
        let keys = self.stops.iter().map(|s| Key::eased(along.at(s.at), kept.from(self.kept, s.colour), s.ease));
        let Some(c) = curve(keys.collect(), ends) else { return was.clone() };
        let mut out = Keyed::Curve(c);
        let halves = |stops: &mut Vec<Stop>| stops.iter_mut().zip(&self.stops).for_each(|(to, s)| to.half = s.half);
        // Stops are in order of their share: the other way round along ends
        // that are.
        if along.ends[0] <= along.ends[1] && self.stops.iter().any(|s| s.half.is_some()) {
            listed(&mut out, halves);
        }
        out
    }

    /// Its colours alone on stops that stay where they are.
    pub(super) fn colours_onto(&self, k: &mut Stops, kept: Kept) -> bool {
        listed(k, |stops| {
            for (to, s) in stops.iter_mut().zip(&self.stops) {
                to.key.value = kept.from(self.kept, s.colour);
            }
        })
    }

    /// The gradient itself, to paint.
    pub(super) fn stops(&self) -> Stops {
        self.onto(&Keyed::Fixed([1.0; 4]), &Along::SHARE, self.kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::kit::colour::value::Colour;

    fn seen<V: Value>(kept: Kept, v: &V) -> Colour {
        kept.read(raw(v))
    }

    fn day() -> Stops {
        let three = [(6.0, [1.0, 0.5, 0.25, 1.0], Ease::Linear), (12.0, [1.0; 4], Ease::Step), (18.0, [2.0, 0.5, 0.0, 1.0], Ease::Linear)];
        Keyed::Curve(Curve::new(three.map(|(at, v, e)| Key::eased(at, v, e)).to_vec()).unwrap())
    }

    fn places(k: &Stops) -> Vec<f64> {
        keys(k).iter().map(|k| k.at).collect()
    }

    #[test]
    fn a_stop_goes_past_another_and_never_onto_it() {
        let mut k = day();
        assert_eq!(moved(&mut k, &Along::HOURS, 0, 14.0), Some(1));
        assert_eq!(places(&k), [12.0, 14.0, 18.0]);
        assert_eq!(k.at(14.0), [1.0, 0.5, 0.25, 1.0], "it took its colour along");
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
        assert_eq!((put(&mut k, &Along::HOURS, 9.000_1, [0.0; 4]), count(&k)), (Some(1), 4));
    }

    #[test]
    fn one_colour_gets_an_end_at_both_ends_and_the_last_two_stay() {
        let mut k = Keyed::Fixed([0.2, 0.3, 0.4, 1.0]);
        assert_eq!(put(&mut k, &Along::SHARE, 0.5, [1.0; 4]), Some(1));
        assert_eq!(places(&k), [0.0, 0.5, 1.0]);
        assert_eq!(k.at(1.0), [0.2, 0.3, 0.4, 1.0]);
        assert!(taken(&mut k, 1));
        assert!(!taken(&mut k, 0));
        assert_eq!(places(&k), [0.0, 1.0]);
    }

    #[test]
    fn turned_round_twice_and_spread_it_is_where_it_was() {
        let mut k = day();
        assert!(turned(&mut k, &Along::HOURS));
        assert_eq!((places(&k), k.at(6.0)), (vec![6.0, 12.0, 18.0], [2.0, 0.5, 0.0, 1.0]));
        let mut off = Keyed::Curve(Curve::new(vec![Key::new(1.0, [0.0; 4]), Key::new(2.0, [0.5; 4]), Key::new(9.0, [1.0; 4])]).unwrap());
        assert!(spread(&mut off));
        assert_eq!(places(&off), [1.0, 5.0, 9.0]);
        assert!(turned(&mut off, &Along::HOURS));
        assert_eq!(places(&off), [15.0, 19.0, 23.0]);
    }

    /// The half-way place holds what it says, and stays there when a stop
    /// moves, is coloured or is turned round.
    #[test]
    fn half_way_stays_where_it_was_pulled() {
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4);
        let mut k = Keyed::Curve(Curve::new(vec![Key::new(0.0, [0.0; 4]), Key::new(10.0, [1.0; 4])]).unwrap());
        assert_eq!(half(&k, 0), Some(0.5));
        assert!(set_half(&mut k, 0, 0.3));
        assert!(near(k.at(3.0), [0.5; 4]), "{:?}", k.at(3.0));
        moved(&mut k, &Along::units("Distance", [0.0, 100.0]), 1, 100.0).unwrap();
        assert!(near(k.at(30.0), [0.5; 4]) && (half(&k, 0).unwrap() - 0.3).abs() < 1e-9);
        set_value(&mut k, 1, [0.4, 0.0, 1.0, 1.0]);
        assert!(near(k.at(30.0), [0.2, 0.0, 0.5, 0.5]));
        assert!(turned(&mut k, &Along::units("Distance", [0.0, 100.0])));
        assert!((half(&k, 0).unwrap() - 0.7).abs() < 1e-9);
        assert!(set_half(&mut k, 0, 0.0));
        assert!((half(&k, 0).unwrap() - NEAREST).abs() < 1e-9, "no nearer than a curve can go");
        assert!(set_ease(&mut k, 0, Ease::Linear));
        assert!(near(k.at(50.0), [0.2, 0.0, 0.5, 0.5]) && keys(&k)[1].before.is_none());
    }

    #[test]
    fn a_copied_one_is_stretched_to_the_other_and_keeps_its_look() {
        let mut from = day();
        assert!(set_half(&mut from, 0, 0.6));
        let clip = Clip::of(&from, &Along::HOURS, Kept::Light);
        let fog = Along::units("Distance", [0.0, 400.0]);
        let onto = clip.onto(&Keyed::Fixed([0.0; 4]), &fog, Kept::Screen);
        let keys = onto.curve().unwrap().keys();
        assert_eq!(keys.iter().map(|k| k.at).collect::<Vec<_>>(), [100.0, 200.0, 300.0]);
        assert_eq!((keys[1].ease, keys[1].value[3]), (Ease::Step, 1.0));
        assert!((half(&onto, 0).unwrap() - 0.6).abs() < 1e-9);
        let (a, b) = (Kept::Light.read([1.0, 0.5, 0.25, 1.0]), seen(Kept::Screen, &keys[0].value));
        assert!(a.shown.iter().zip(b.shown).all(|(a, b)| (a - b).abs() < 1e-5), "{a:?} {b:?}");
        assert_eq!(seen(Kept::Screen, &keys[2].value).strength, 2.0);
        // Back where it came from, to the bit.
        assert_eq!(Clip::of(&day(), &Along::HOURS, Kept::Light).onto(&day(), &Along::HOURS, Kept::Light), day());
    }

    /// The window has four numbers a stop, a function of the game's has
    /// eight-byte ones: what was not touched comes back to the last place.
    #[test]
    fn a_number_nobody_changed_keeps_every_place_it_had() {
        let was = [0.123_456_789_012_f64, 0.5, 0.25, 1.0];
        assert_eq!(with(&was, [raw(&was)[0], 0.75, 0.25, 1.0]), [was[0], 0.75, 0.25, 1.0]);
        let long = Keyed::Curve(Curve::new(vec![Key::new(0.1, was), Key::eased(0.7, [0.333_333_333_333, 0.1, 0.2, 0.3], Ease::Smooth)]).unwrap());
        assert_eq!(back(&long, &out_of(&long)), long);
        let mut now = out_of(&long);
        moved(&mut now, &Along::SHARE, 0, 0.4).unwrap();
        set_value(&mut now, 1, [0.9, 0.1, 0.2, 0.3]);
        let to = back(&long, &now);
        let keys = to.curve().unwrap().keys();
        assert_eq!((keys[0].at, keys[0].value), (0.4, was));
        assert_eq!(keys[1].value, [f64::from(0.9f32), 0.1, 0.2, 0.3]);
        // Three numbers have no fourth to keep.
        let three = Keyed::Fixed([0.1f32, 0.2, 0.3]);
        assert_eq!(back(&three, &out_of(&three)), three);
    }

    #[test]
    fn past_its_stops_it_looks_as_its_field_says() {
        let k = day();
        let past = Past::of(&k, &Along::HOURS, |_| [0.5; 4]);
        assert_eq!((past.at(&k, &Along::HOURS, 2.0), past.at(&k, &Along::HOURS, 6.0)), ([0.5; 4], [1.0, 0.5, 0.25, 1.0]));
        let one = Keyed::Fixed([0.2; 4]);
        assert_eq!(Past::of(&one, &Along::HOURS, |_| [0.5; 4]).at(&one, &Along::HOURS, 2.0), [0.2; 4]);
    }

    #[test]
    fn a_place_is_said_as_what_it_is_along() {
        assert_eq!(Along::HOURS.say(14.5), "14:30");
        assert_eq!(Along::SHARE.say(0.88), "88%");
        assert_eq!(Along::units("Distance", [0.0, 400.0]).say(120.0), "120 units");
        assert_eq!((Along::units("Height", [0.0, 400.0]).step, Along::units("Height", [0.0, 3.0]).step), (5.0, 0.05));
        assert_eq!(Along::HOURS.snapped(14.6), 14.5);
    }
}
