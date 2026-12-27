//! What a mouth does over a line: a weight over time for each of a few
//! named shapes (docs/tools/cine-edit/mouth-keys.md). The shapes themselves
//! are poses of one character's face and stay with the character, so one
//! line's keys play on any face.

use std::collections::BTreeMap;
use std::collections::btree_map;
use std::fmt;

use serde::{Deserialize, Serialize, Serializer};

use crate::{Curve, Keyed, Problem};

/// Ticks a second: the rate the game reads a mouth at.
pub const HZ: u32 = 30;

/// A shape a mouth makes, in the order of the names, which is the order a
/// file has them in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// Lips pressed, as in "m", "b" and "p". Not the same as no shape,
    /// which is the face at rest.
    Closed,
    /// The jaw all the way down.
    Open,
    /// Lips forward, as in "you".
    Round,
    /// Lower lip under the upper teeth, as in "f" and "v".
    Teeth,
    /// Corners out, as in "see".
    Wide,
}

impl Shape {
    pub const ALL: [Shape; 5] = [
        Shape::Closed,
        Shape::Open,
        Shape::Round,
        Shape::Teeth,
        Shape::Wide,
    ];

    /// The name in a file.
    pub fn name(self) -> &'static str {
        match self {
            Shape::Closed => "closed",
            Shape::Open => "open",
            Shape::Round => "round",
            Shape::Teeth => "teeth",
            Shape::Wide => "wide",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// A number for each shape: how much of it there is at a tick, or how far
/// it opens the jaw.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Amounts([f64; 5]);

impl Amounts {
    /// How far each shape opens the jaw, 0 to 1, on a face nobody has
    /// measured.
    pub const JAW: Amounts = Amounts([0.0, 1.0, 0.4, 0.1, 0.3]);

    pub fn get(&self, shape: Shape) -> f64 {
        self.0[shape as usize]
    }

    pub fn set(&mut self, shape: Shape, value: f64) {
        self.0[shape as usize] = value;
    }

    pub fn iter(&self) -> impl Iterator<Item = (Shape, f64)> + '_ {
        Shape::ALL.into_iter().map(|s| (s, self.get(s)))
    }

    pub fn sum(&self) -> f64 {
        self.0.iter().sum()
    }

    /// How far these weights open the jaw, 0 to 1, when each shape opens it
    /// by its part of `jaw`.
    pub fn jaw(&self, jaw: &Amounts) -> f64 {
        let open: f64 = self.iter().map(|(s, w)| w * jaw.get(s)).sum();
        open.clamp(0.0, 1.0)
    }
}

/// The number of each shape, by its name.
impl Serialize for Amounts {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(self.iter())
    }
}

/// A weight that isn't one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outside {
    pub shape: Shape,
    /// The key's time; a fixed weight has none.
    pub at: Option<f64>,
    pub value: f64,
}

impl fmt::Display for Outside {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (shape, value) = (self.shape.name(), self.value);
        match self.at {
            Some(at) => write!(f, "{shape}: the key at {at} is {value}: a weight is 0 to 1"),
            None => write!(f, "{shape} is {value}: a weight is 0 to 1"),
        }
    }
}

impl std::error::Error for Outside {}

/// A weight over time for each shape. Time is in ticks, [`HZ`] a second,
/// from the first sample of the line. A shape left out is 0 all the way,
/// and no shapes at all is a closed mouth.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "BTreeMap<Shape, Keyed<f64>>")]
pub struct MouthKeys(BTreeMap<Shape, Keyed<f64>>);

impl TryFrom<BTreeMap<Shape, Keyed<f64>>> for MouthKeys {
    type Error = Outside;

    fn try_from(curves: BTreeMap<Shape, Keyed<f64>>) -> Result<Self, Outside> {
        let keys = Self(curves);
        keys.check()?;
        Ok(keys)
    }
}

impl<'a> IntoIterator for &'a MouthKeys {
    type Item = (&'a Shape, &'a Keyed<f64>);
    type IntoIter = btree_map::Iter<'a, Shape, Keyed<f64>>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// To change the weights in place. Nothing looks at what they become:
/// [`MouthKeys::check`] does.
impl<'a> IntoIterator for &'a mut MouthKeys {
    type Item = (&'a Shape, &'a mut Keyed<f64>);
    type IntoIter = btree_map::IterMut<'a, Shape, Keyed<f64>>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut()
    }
}

/// A curve may swing past the range between its keys: it is cut when read.
fn check(shape: Shape, weight: &Keyed<f64>) -> Result<(), Outside> {
    let one = |at: Option<f64>, value: f64| {
        if (0.0..=1.0).contains(&value) {
            Ok(())
        } else {
            Err(Outside { shape, at, value })
        }
    };
    match weight {
        Keyed::Fixed(value) => one(None, *value),
        Keyed::Curve(curve) => curve
            .keys()
            .iter()
            .try_for_each(|k| one(Some(k.at), k.value)),
    }
}

impl MouthKeys {
    /// The shapes that have a weight, by name.
    pub fn iter(&self) -> impl Iterator<Item = (Shape, &Keyed<f64>)> {
        self.0.iter().map(|(s, w)| (*s, w))
    }

    pub fn get(&self, shape: Shape) -> Option<&Keyed<f64>> {
        self.0.get(&shape)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether every weight is 0 to 1.
    pub fn check(&self) -> Result<(), Outside> {
        self.0.iter().try_for_each(|(s, w)| check(*s, w))
    }

    /// Give a shape its weight over time.
    pub fn set(&mut self, shape: Shape, weight: Keyed<f64>) -> Result<(), Outside> {
        check(shape, &weight)?;
        self.0.insert(shape, weight);
        Ok(())
    }

    pub fn remove(&mut self, shape: Shape) -> Option<Keyed<f64>> {
        self.0.remove(&shape)
    }

    /// The last key's time, or none when nothing is keyed.
    pub fn end(&self) -> Option<f64> {
        let ends = self.0.values().filter_map(Keyed::curve);
        ends.map(|c| c.span().1).reduce(f64::max)
    }

    /// How much of each shape there is at a tick. Weights that add up to
    /// more than 1 are divided by their sum.
    pub fn weights_at(&self, tick: f64) -> Amounts {
        let mut out = Amounts::default();
        for (shape, weight) in &self.0 {
            out.set(*shape, weight.at(tick).clamp(0.0, 1.0));
        }
        let sum = out.sum();
        if sum > 1.0 {
            out.0 = out.0.map(|w| w / sum);
        }
        out
    }

    /// How far the jaw is open at a tick, 0 to 1, when each shape opens it
    /// by its part of `jaw` ([`Amounts::JAW`] unless a face was measured).
    pub fn jaw_at(&self, tick: f64, jaw: &Amounts) -> f64 {
        self.weights_at(tick).jaw(jaw)
    }

    /// The game's curve: the jaw at each of `ticks` ticks, 255 all the way
    /// open.
    pub fn bytes(&self, ticks: usize, jaw: &Amounts) -> Vec<u8> {
        (0..ticks)
            .map(|t| (self.jaw_at(t as f64, jaw) * 255.0).round() as u8)
            .collect()
    }

    /// The game's curve as keys: [`Shape::Open`] alone, straight lines that
    /// pass within `tolerance` (of 1) of every tick. With 0 they give the
    /// same bytes back.
    pub fn from_bytes(curve: &[u8], tolerance: f64) -> Result<Self, Problem> {
        if curve.is_empty() {
            return Ok(Self::default());
        }
        let open: Vec<f64> = curve.iter().map(|b| f64::from(*b) / 255.0).collect();
        let open = Curve::from_samples(0.0, 1.0, &open, tolerance)?;
        Ok(Self(BTreeMap::from([(Shape::Open, Keyed::Curve(open))])))
    }
}

#[cfg(test)]
#[path = "mouth_tests.rs"]
mod tests;
