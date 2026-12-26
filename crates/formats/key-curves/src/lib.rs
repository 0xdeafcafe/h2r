//! Keys on a value over time, and the curve between them
//! (docs/formats/key-curves/key-curves.md).
//!
//! | Type | Holds |
//! |---|---|
//! | [`Curve`] | a number, or several that move together, by keys |
//! | [`Keyed`] | a value that is fixed until somebody keys it |
//! | [`Steps`] | a choice, a name or a flag, held from key to key |
//! | [`mouth::MouthKeys`] | what a mouth does over a line, by shape |
//!
//! Time is an `f64` in the caller's own unit: ticks, seconds or frames. A
//! value at a time depends on the keys and that time alone, so times may be
//! asked for in any order. The arithmetic is add, multiply, divide and
//! square root, which every machine rounds the same way, so a browser and
//! a Mac agree to the bit. No files, devices, clocks or threads.

mod bezier;
mod curve;
mod edit;
mod key;
mod keyed;
pub mod mouth;
mod reduce;
mod steps;
mod value;

#[cfg(test)]
mod tests;

pub use curve::{Beyond, Curve};
pub use edit::Side;
pub use key::{Ease, Handle, Key, Problem};
pub use keyed::Keyed;
pub use steps::{Held, Steps};
pub use value::{Value, nearest_turn};

/// Leaves a field out of the file when it holds what an absent one means.
pub(crate) fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}
