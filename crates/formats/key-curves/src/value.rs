//! What a curve can carry.

use std::fmt::Debug;

/// A number, or several numbers keyed together. A curve works on each part
/// by itself, in `f64`. All the parts share the key times.
pub trait Value: Copy + PartialEq + Debug {
    /// How many numbers it is.
    const PARTS: usize;

    /// The number at `i`, below [`Self::PARTS`].
    fn part(&self, i: usize) -> f64;

    /// Builds a value from its numbers.
    fn from_parts(part: impl FnMut(usize) -> f64) -> Self;

    /// Whether every part is a finite number.
    fn is_finite(&self) -> bool {
        (0..Self::PARTS).all(|i| self.part(i).is_finite())
    }
}

impl Value for f64 {
    const PARTS: usize = 1;

    fn part(&self, _: usize) -> f64 {
        *self
    }

    fn from_parts(mut part: impl FnMut(usize) -> f64) -> Self {
        part(0)
    }
}

impl Value for f32 {
    const PARTS: usize = 1;

    fn part(&self, _: usize) -> f64 {
        f64::from(*self)
    }

    fn from_parts(mut part: impl FnMut(usize) -> f64) -> Self {
        part(0) as f32
    }
}

impl<const N: usize> Value for [f64; N] {
    const PARTS: usize = N;

    fn part(&self, i: usize) -> f64 {
        self[i]
    }

    fn from_parts(part: impl FnMut(usize) -> f64) -> Self {
        std::array::from_fn(part)
    }
}

impl<const N: usize> Value for [f32; N] {
    const PARTS: usize = N;

    fn part(&self, i: usize) -> f64 {
        f64::from(self[i])
    }

    fn from_parts(mut part: impl FnMut(usize) -> f64) -> Self {
        std::array::from_fn(|i| part(i) as f32)
    }
}

/// The angle that points the same way as `to` and is nearest to `from`,
/// with `turn` to a full circle (360 for degrees). Going there from `from`
/// takes the short way round.
pub fn nearest_turn(from: f64, to: f64, turn: f64) -> f64 {
    if turn > 0.0 {
        to + turn * ((from - to) / turn).round()
    } else {
        to
    }
}
