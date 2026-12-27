//! The document's numbers, with keys by the hour or without: what each is
//! now, how far it goes and how a file keeps it.
use key_curves::{Curve, Key, Keyed, Value};

use super::place::Number;

/// Hours in a day.
const DAY: f64 = 24.0;

/// A number of the document: its name, what it is and how far it goes.
pub(super) type Held = (&'static str, f32, f32, f32);

/// A number at an hour. After the day's last key it goes on to the first of
/// the next, so midnight is no jump.
pub(super) fn at<V: Value>(number: &Keyed<V>, hour: f32) -> V {
    number.at_round(f64::from(hour), DAY)
}

/// A number that goes through these values at these hours.
pub fn by_hours(keys: &[(f64, f32)]) -> Number {
    let keys = keys.iter().map(|(at, v)| Key::new(*at, *v)).collect();
    Curve::new(keys).map_or_else(|_| Number::default(), Keyed::Curve)
}

/// Every value a number has: its one, or its keys'.
fn values<V: Value>(n: &Keyed<V>) -> Vec<V> {
    match n {
        Keyed::Fixed(v) => vec![*v],
        Keyed::Curve(c) => c.keys().iter().map(|k| k.value).collect(),
    }
}

/// The hours it has keys at.
fn hours<V: Value>(n: &Keyed<V>) -> impl Iterator<Item = Held> {
    let keys = n.curve().into_iter().flat_map(|c| c.keys());
    keys.map(|k| ("key's hour", k.at as f32, 0.0, DAY as f32))
}

pub(super) fn colour(c: [f32; 3]) -> [Held; 3] {
    [
        ("red", c[0], 0.0, 1.0),
        ("green", c[1], 0.0, 1.0),
        ("blue", c[2], 0.0, 1.0),
    ]
}

pub(super) fn colours(n: &Keyed<[f32; 3]>) -> Vec<Held> {
    let values = values(n).into_iter().flat_map(colour);
    values.chain(hours(n)).collect()
}

pub(super) fn each(name: &'static str, n: &Keyed<f32>, lo: f32, hi: f32) -> Vec<Held> {
    let values = values(n).into_iter().map(|v| (name, v, lo, hi));
    values.chain(hours(n)).collect()
}

/// The first number that is out of its range. Something that is no number is
/// in none.
pub(super) fn out_of_range(held: Vec<Held>) -> Option<Held> {
    held.into_iter()
        .find(|(_, v, lo, hi)| !(*lo..=*hi).contains(v))
}

fn thousandth(v: f64) -> f64 {
    // Never a nought below nought.
    (v * 1000.0).round() / 1000.0 + 0.0
}

/// To a thousandth, as the file keeps it.
pub(super) fn round(v: &mut f32) {
    *v = thousandth(f64::from(*v)) as f32;
}

pub(super) fn round_keyed<V: Value>(n: &mut Keyed<V>) {
    let to = |v: V| V::from_parts(|i| thousandth(v.part(i)));
    match n {
        Keyed::Fixed(v) => *v = to(*v),
        Keyed::Curve(c) => {
            for i in 0..c.keys().len() {
                // Only a key that is no number is refused, and stays one for
                // `problem` to name.
                let _ = c.set_value(i, to(c.keys()[i].value));
            }
        }
    }
}
