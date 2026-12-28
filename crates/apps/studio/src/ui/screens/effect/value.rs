//! A value of an effect as a person sees it: its line, its number, and
//! what is done to its keys (docs/apps/studio/design/effect.md, "A
//! particle"). Nothing here draws.

use effect_edit::{Line, Shape, Wave};
use effect_edit::key_curves::{Curve, Ease, Key, Keyed, Value};

/// How many times a line is worked out at.
pub(super) const STEPS: usize = 33;
/// The room over a line's highest point.
const HEAD: f64 = 0.15;
/// A key of a value's other line, in its number.
const OTHER: u32 = 1 << 8;

/// What a number is in, and how many of them one of the tag's is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Unit {
    pub words: &'static str,
    pub by: f64,
}

impl Unit {
    pub(super) const NONE: Self = Self { words: "", by: 1.0 };
    pub(super) const SECONDS: Self = Self { words: " s", by: 1.0 };
    pub(super) const UNITS_A_SECOND: Self = Self { words: " units/s", by: 1.0 };
    pub(super) const DEGREES: Self = Self { words: "\u{b0}", by: 1.0 };
    pub(super) const TURN: Self = Self { words: "\u{b0}/s", by: 1.0 };
    pub(super) const PERCENT: Self = Self { words: "%", by: 100.0 };

    pub(super) fn say(self, v: f64) -> String {
        format!("{}{}", number(v * self.by), self.words)
    }
}

/// Three figures of a number, without the noughts at its end.
pub(super) fn number(v: f64) -> String {
    let places = match v.abs() {
        a if a >= 100.0 => 0,
        a if a >= 10.0 => 1,
        a if a >= 1.0 => 2,
        _ => 3,
    };
    let text = format!("{v:.places$}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

/// A value as its row draws it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Drawn {
    /// Times and heights, both 0 to 1.
    pub lines: Vec<Vec<[f32; 2]>>,
    pub strip: Vec<[f32; 3]>,
    pub shown: String,
    /// The values at the foot and at the top.
    pub ends: [f64; 2],
}

/// The values at the foot and the top of a picture of `values`, which has
/// nought in it.
fn ends_of<'a>(values: impl Iterator<Item = &'a f64>) -> [f64; 2] {
    let (lo, hi) = values.filter(|v| v.is_finite()).fold((0.0_f64, 0.0_f64), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    if hi - lo < 1e-9 { [lo, lo + 1.0] } else { [lo, hi + (hi - lo) * HEAD] }
}

pub(super) fn height(v: f64, [lo, hi]: [f64; 2]) -> f32 {
    ((v - lo) / (hi - lo).max(1e-12)) as f32
}

fn at_height(h: f64, [lo, hi]: [f64; 2]) -> f64 {
    lo + h * (hi - lo)
}

fn most(line: &Line) -> f64 {
    let of = |f: fn(f64, f64) -> f64, from| line.values.iter().chain(&line.to).copied().fold(from, f);
    let (hi, lo) = (of(f64::max, f64::MIN), of(f64::min, f64::MAX));
    if line.values.is_empty() {
        0.0
    } else if hi.abs() >= lo.abs() {
        hi
    } else {
        lo
    }
}

fn hex([r, g, b, _]: [f64; 4]) -> String {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", byte(r), byte(g), byte(b))
}

/// `shape`, whose values the game works out as `line`, between `ends` or
/// what holds all of it.
pub(super) fn drawn(shape: &Shape, line: &Line, unit: Unit, ends: Option<[f64; 2]>) -> Drawn {
    let keys: Vec<f64> = match shape {
        Shape::Number { value, to } => all_values(value).into_iter().chain(to.iter().flat_map(all_values)).collect(),
        _ => Vec::new(),
    };
    let ends = ends.unwrap_or_else(|| ends_of(line.values.iter().chain(&line.to).chain(&keys)));
    let points = |values: &[f64]| -> Vec<[f32; 2]> {
        let last = values.len().saturating_sub(1).max(1) as f32;
        values.iter().enumerate().map(|(n, v)| [n as f32 / last, height(*v, ends)]).collect()
    };
    let lines = [&line.values, &line.to].into_iter().filter(|l| l.len() > 1).map(|l| points(l)).collect();
    let strip = line.colours.iter().map(|[r, g, b, _]| [*r as f32, *g as f32, *b as f32]).collect();
    let shown = match shape {
        Shape::Number { value: Keyed::Fixed(v), to: None } => unit.say(*v),
        Shape::Number { value: Keyed::Fixed(a), to: Some(Keyed::Fixed(b)) } => format!("{} to {}", number(a * unit.by), unit.say(*b)),
        Shape::Number { .. } => unit.say(most(line)),
        Shape::Wave { value, .. } => format!("{} to {}", number(value.low * unit.by), unit.say(value.high)),
        Shape::Colour { value: Keyed::Fixed(c), to: None } => hex(*c),
        Shape::Colour { .. } => String::new(),
        Shape::Other { .. } => "A formula".to_owned(),
    };
    Drawn { lines, strip, shown, ends }
}

fn all_values(k: &Keyed<f64>) -> Vec<f64> {
    match k {
        Keyed::Fixed(v) => vec![*v],
        Keyed::Curve(c) => c.keys().iter().map(|k| k.value).collect(),
    }
}

/// A key of a value: its number, when it is, and how far up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Dot {
    pub id: u32,
    pub at: f64,
    pub height: Option<f32>,
}

/// The keys of `shape` between `ends`.
pub(super) fn dots(shape: &Shape, ends: [f64; 2]) -> Vec<Dot> {
    fn of<V: Value>(k: &Keyed<V>, first: u32, up: impl Fn(&V) -> Option<f32>) -> Vec<Dot> {
        let keys = k.curve().map_or(&[][..], |c| c.keys());
        keys.iter().enumerate().map(|(n, k)| Dot { id: first + n as u32, at: k.at, height: up(&k.value) }).collect()
    }
    let mut out = Vec::new();
    match shape {
        Shape::Number { value, to } => {
            for (k, first) in std::iter::once((value, 0)).chain(to.iter().map(|k| (k, OTHER))) {
                out.extend(of(k, first, |v| Some(height(*v, ends))));
            }
        }
        Shape::Colour { value, to } => {
            for (k, first) in std::iter::once((value, 0)).chain(to.iter().map(|k| (k, OTHER))) {
                out.extend(of(k, first, |_| None));
            }
        }
        _ => {}
    }
    out
}

/// Changes the keys of `k` as a list. A list that makes no curve leaves it
/// as it was, and one with nothing in it fixes it at its first value.
fn with<V: Value>(k: &mut Keyed<V>, change: impl FnOnce(&mut Vec<Key<V>>)) {
    let first = k.at(0.0);
    let mut keys = k.curve().map(|c| c.keys().to_vec()).unwrap_or_default();
    change(&mut keys);
    if keys.is_empty() {
        *k = Keyed::Fixed(first);
    } else if let Ok(curve) = Curve::new(keys) {
        *k = Keyed::Curve(curve);
    }
}

/// `shape` with `change` made to the keys among `ids`, by their place.
fn each_line(shape: &mut Shape, ids: &[u32], mut number: impl FnMut(&mut Keyed<f64>, &[u32]), mut colour: impl FnMut(&mut Keyed<[f64; 4]>, &[u32])) {
    let (first, other): (Vec<u32>, Vec<u32>) = ids.iter().copied().partition(|id| *id < OTHER);
    let other: Vec<u32> = other.into_iter().map(|id| id - OTHER).collect();
    match shape {
        Shape::Number { value, to } => {
            number(value, &first);
            to.iter_mut().for_each(|to| number(to, &other));
        }
        Shape::Colour { value, to } => {
            colour(value, &first);
            to.iter_mut().for_each(|to| colour(to, &other));
        }
        _ => {}
    }
}

/// `shape` with these keys where they are asked to be. They are numbered as
/// [`dots`] has them of the same shape.
pub(super) fn moved(shape: &Shape, ends: [f64; 2], to: &[Dot]) -> Shape {
    fn put<V: Value>(k: &mut Keyed<V>, first: u32, to: &[Dot], value: impl Fn(&mut V, f32)) {
        with(k, |keys| {
            for dot in to {
                let Some(key) = dot.id.checked_sub(first).and_then(|n| keys.get_mut(n as usize)) else { continue };
                key.at = dot.at.clamp(0.0, 1.0);
                if let Some(h) = dot.height {
                    value(&mut key.value, h);
                }
            }
        });
    }
    let mut shape = shape.clone();
    let (first, other): (Vec<Dot>, Vec<Dot>) = to.iter().copied().partition(|d| d.id < OTHER);
    match &mut shape {
        Shape::Number { value, to } => {
            let up = |v: &mut f64, h: f32| *v = at_height(f64::from(h), ends);
            put(value, 0, &first, up);
            to.iter_mut().for_each(|to| put(to, OTHER, &other, up));
        }
        Shape::Colour { value, to } => {
            put(value, 0, &first, |_, _| {});
            to.iter_mut().for_each(|to| put(to, OTHER, &other, |_, _| {}));
        }
        _ => {}
    }
    shape
}

/// `shape` with a key more at `at`, `up` the picture or where its line is.
pub(super) fn added(shape: &Shape, ends: [f64; 2], at: f64, up: Option<f32>) -> Shape {
    fn add<V: Value>(k: &mut Keyed<V>, at: f64, value: V) {
        let was = k.at(0.0);
        with(k, |keys| {
            if keys.is_empty() {
                keys.extend([0.0, 1.0].map(|t| Key::new(t, was)));
            }
            keys.retain(|key| (key.at - at).abs() > 1e-6);
            keys.push(Key::new(at, value));
        });
    }
    let at = at.clamp(0.0, 1.0);
    let mut shape = shape.clone();
    match &mut shape {
        Shape::Number { value, to } => {
            // Of two lines, the nearer one gets it.
            let want = up.map(|h| at_height(f64::from(h), ends));
            let far = |k: &Keyed<f64>| want.map_or(0.0, |w| (k.at(at) - w).abs());
            let line = match to {
                Some(to) if far(to) < far(value) => to,
                _ => value,
            };
            let v = want.unwrap_or_else(|| line.at(at));
            add(line, at, v);
        }
        Shape::Colour { value, .. } => {
            let v = value.at(at);
            add(value, at, v);
        }
        _ => {}
    }
    shape
}

pub(super) fn removed(shape: &Shape, ids: &[u32]) -> Shape {
    fn take<V: Value>(k: &mut Keyed<V>, ids: &[u32]) {
        with(k, |keys| {
            let mut n = 0;
            keys.retain(|_| {
                n += 1;
                !ids.contains(&(n - 1))
            });
        });
    }
    let mut shape = shape.clone();
    each_line(&mut shape, ids, |k, ids| if k.is_keyed() { take(k, ids) }, |k, ids| if k.is_keyed() { take(k, ids) });
    shape
}

/// How these keys go on to the next ones.
pub(super) fn eased(shape: &Shape, ids: &[u32], ease: Ease) -> Shape {
    fn set<V: Value>(k: &mut Keyed<V>, ids: &[u32], ease: Ease) {
        if let Some(c) = k.curve_mut() {
            let count = c.keys().len();
            ids.iter().map(|n| *n as usize).filter(|n| *n < count).for_each(|n| c.set_ease(n, ease));
        }
    }
    let mut shape = shape.clone();
    each_line(&mut shape, ids, |k, ids| set(k, ids, ease), |k, ids| set(k, ids, ease));
    shape
}

/// All of it this many times what it is.
pub(super) fn scaled(shape: &Shape, by: f64) -> Shape {
    let line = |k: &Keyed<f64>| match k {
        Keyed::Fixed(v) => Keyed::Fixed(v * by),
        Keyed::Curve(_) => {
            let mut k = k.clone();
            with(&mut k, |keys| {
                for key in keys {
                    key.value *= by;
                    for handle in [&mut key.before, &mut key.after].into_iter().flatten() {
                        handle.value *= by;
                    }
                }
            });
            k
        }
    };
    let wave = |w: &Wave| Wave { low: w.low * by, high: w.high * by, ..*w };
    match shape {
        Shape::Number { value, to } => Shape::Number { value: line(value), to: to.as_ref().map(line) },
        Shape::Wave { value, to } => Shape::Wave { value: wave(value), to: to.as_ref().map(wave) },
        other => other.clone(),
    }
}

/// The value at one key, for a field beside the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum At {
    Number(f64),
    Colour([f64; 4]),
}

/// When key `id` is and what it is there.
pub(super) fn key(shape: &Shape, id: u32) -> Option<(f64, At)> {
    let n = (id % OTHER) as usize;
    let second = id >= OTHER;
    match shape {
        Shape::Number { value, to } => {
            let k = (if second { to.as_ref()? } else { value }).curve()?.keys().get(n)?;
            Some((k.at, At::Number(k.value)))
        }
        Shape::Colour { value, to } => {
            let k = (if second { to.as_ref()? } else { value }).curve()?.keys().get(n)?;
            Some((k.at, At::Colour(k.value)))
        }
        _ => None,
    }
}

/// Key `id` at another time and another value.
pub(super) fn set_key(shape: &Shape, id: u32, at: f64, now: At) -> Shape {
    let mut shape = shape.clone();
    let put = |n: &[u32]| n.first().map(|n| *n as usize);
    let at = at.clamp(0.0, 1.0);
    each_line(
        &mut shape,
        &[id],
        |k, n| {
            if let (Some(n), At::Number(v), true) = (put(n), now, k.is_keyed()) {
                with(k, |keys| if let Some(key) = keys.get_mut(n) { (key.at, key.value) = (at, v) });
            }
        },
        |k, n| {
            if let (Some(n), At::Colour(v), true) = (put(n), now, k.is_keyed()) {
                with(k, |keys| if let Some(key) = keys.get_mut(n) { (key.at, key.value) = (at, v) });
            }
        },
    );
    shape
}

/// The shapes a value's menu has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Preset {
    Flat,
    Rise,
    Fall,
    Hump,
    Flicker,
}

impl Preset {
    pub(super) const ALL: [Self; 5] = [Self::Flat, Self::Rise, Self::Fall, Self::Hump, Self::Flicker];

    pub(super) fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Flat => ("Flat", "The same all the way"),
            Self::Rise => ("Rise", "From nought to its most"),
            Self::Fall => ("Fall", "From its most to nought"),
            Self::Hump => ("Hump", "Up to its most half way, then down"),
            Self::Flicker => ("Flicker", "Up and down between half and its most"),
        }
    }

    /// It, as high as `line` goes.
    pub(super) fn shape(self, line: &Line) -> Shape {
        let top = Some(most(line)).filter(|v| *v != 0.0).unwrap_or(1.0);
        let keys = |points: &[[f64; 2]]| {
            let curve = Curve::new(points.iter().map(|[t, v]| Key::new(*t, v * top)).collect());
            Shape::Number { value: curve.map_or(Keyed::Fixed(top), Keyed::Curve), to: None }
        };
        match self {
            Self::Flat => Shape::number(top),
            Self::Rise => keys(&[[0.0, 0.0], [1.0, 1.0]]),
            Self::Fall => keys(&[[0.0, 1.0], [1.0, 0.0]]),
            Self::Hump => keys(&[[0.0, 0.0], [0.5, 1.0], [1.0, 0.0]]),
            // Cosine, the one whose line can be drawn.
            Self::Flicker => Shape::Wave { value: Wave { wave: 2, frequency: 8.0, phase: 0.0, low: top * 0.5, high: top }, to: None },
        }
    }
}

/// Whether two of them can take each other's place.
pub(super) fn alike(a: &Shape, b: &Shape) -> bool {
    let colour = |s: &Shape| matches!(s, Shape::Colour { .. });
    colour(a) == colour(b)
}

/// A value that differs each time, or no longer does.
pub(super) fn differing(shape: &Shape, on: bool) -> Shape {
    match shape {
        Shape::Number { value, to } => {
            let one = Shape::Number { value: value.clone(), to: None };
            let other = |by| match scaled(&one, by) {
                Shape::Number { value, .. } => value,
                _ => value.clone(),
            };
            match (on, to) {
                (true, None) => Shape::Number { value: other(0.8), to: Some(other(1.2)) },
                (false, Some(_)) => one,
                _ => shape.clone(),
            }
        }
        Shape::Colour { value, to } => Shape::Colour { value: value.clone(), to: on.then(|| to.clone().unwrap_or_else(|| value.clone())) },
        Shape::Wave { value, to } => Shape::Wave { value: *value, to: on.then(|| to.unwrap_or(*value)) },
        Shape::Other { .. } => shape.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(points: &[[f64; 2]]) -> Shape {
        let keys = points.iter().map(|[t, v]| Key::new(*t, *v)).collect();
        Shape::Number { value: Keyed::Curve(Curve::new(keys).unwrap()), to: None }
    }

    fn values(shape: &Shape) -> Vec<[f64; 2]> {
        let Shape::Number { value, .. } = shape else { panic!("{shape:?}") };
        value.curve().map_or(Vec::new(), |c| c.keys().iter().map(|k| [k.at, k.value]).collect())
    }

    #[test]
    fn a_number_is_said_in_three_figures() {
        let said = [0.0, -0.0001, 0.066, 0.5, 1.0, 2.345, 14.26, 180.0].map(number);
        assert_eq!(said, ["0", "0", "0.066", "0.5", "1", "2.35", "14.3", "180"]);
        assert_eq!(Unit::PERCENT.say(0.25), "25%");
    }

    #[test]
    fn a_key_moves_and_its_height_is_its_value() {
        let shape = curve(&[[0.0, 0.0], [0.5, 2.0], [1.0, 0.0]]);
        let ends = [0.0, 4.0];
        let dots = dots(&shape, ends);
        assert_eq!(dots[1], Dot { id: 1, at: 0.5, height: Some(0.5) });
        let to = moved(&shape, ends, &[Dot { id: 1, at: 0.25, height: Some(0.75) }]);
        assert_eq!(values(&to), [[0.0, 0.0], [0.25, 3.0], [1.0, 0.0]]);
        // Past another key it changes places with it.
        let past = moved(&shape, ends, &[Dot { id: 0, at: 0.75, height: Some(0.25) }]);
        assert_eq!(values(&past), [[0.5, 2.0], [0.75, 1.0], [1.0, 0.0]]);
    }

    #[test]
    fn a_key_goes_on_the_nearer_line() {
        let shape = Shape::between(1.0, 3.0);
        let to = added(&shape, [0.0, 4.0], 0.5, Some(0.8));
        let Shape::Number { value, to: Some(other) } = &to else { panic!("{to:?}") };
        assert!(!value.is_keyed() && other.is_keyed(), "{to:?}");
        assert!((other.at(0.5) - 3.2).abs() < 1e-6 && other.at(0.0) == 3.0);
    }

    #[test]
    fn keys_go_until_the_value_is_fixed() {
        let shape = curve(&[[0.0, 1.0], [1.0, 2.0]]);
        assert_eq!(values(&removed(&shape, &[0])), [[1.0, 2.0]]);
        assert_eq!(removed(&shape, &[0, 1]), Shape::number(1.0));
    }

    #[test]
    fn a_curve_scales_with_its_other_line() {
        assert_eq!(scaled(&Shape::between(1.0, 3.0), 2.0), Shape::between(2.0, 6.0));
        assert_eq!(values(&scaled(&curve(&[[0.0, 1.0], [1.0, 2.0]]), 0.5)), [[0.0, 0.5], [1.0, 1.0]]);
        let Shape::Number { value: Keyed::Fixed(low), to: Some(Keyed::Fixed(high)) } = differing(&Shape::number(10.0), true) else { panic!() };
        assert!((low - 8.0).abs() < 1e-9 && (high - 12.0).abs() < 1e-9);
    }

    #[test]
    fn a_preset_is_as_high_as_the_value_was() {
        let line = Line { values: vec![0.0, 3.0, 1.0], ..Line::default() };
        assert_eq!(values(&Preset::Hump.shape(&line)), [[0.0, 0.0], [0.5, 3.0], [1.0, 0.0]]);
        assert_eq!(Preset::Flat.shape(&Line::default()), Shape::number(1.0));
        let drawn = drawn(&Shape::number(3.0), &Line { values: vec![3.0, 3.0], ..Line::default() }, Unit::SECONDS, None);
        assert_eq!((drawn.shown.as_str(), drawn.lines.len()), ("3 s", 1));
        assert!(drawn.lines[0][0][1] < 1.0 && drawn.lines[0][0][1] > 0.8);
    }
}
