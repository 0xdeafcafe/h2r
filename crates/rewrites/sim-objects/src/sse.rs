//! The scalar SSE the ported retail functions run, one instruction per
//! call, as `f32` over [`Fp`] under the game's MXCSR (`0x1f80`): an invalid
//! operation (`0/0`, `inf * 0`) gives SSE's default NaN, not the host's.

use std::cmp::Ordering;

use sim_core::det::Fp;

/// `addss`, `subss`, `mulss`, `divss` and `comiss` under the game's MXCSR.
pub struct Sse(Fp);

impl Default for Sse {
    fn default() -> Self {
        Self::new()
    }
}

impl Sse {
    pub fn new() -> Self {
        Sse(Fp::guest(0x1f80))
    }

    /// `addss a, b`.
    pub fn add(&mut self, a: f32, b: f32) -> f32 {
        f32::from_bits(self.0.add(a.to_bits(), b.to_bits()))
    }

    /// `subss a, b`: `a - b`.
    pub fn sub(&mut self, a: f32, b: f32) -> f32 {
        f32::from_bits(self.0.sub(a.to_bits(), b.to_bits()))
    }

    /// `mulss a, b`.
    pub fn mul(&mut self, a: f32, b: f32) -> f32 {
        f32::from_bits(self.0.mul(a.to_bits(), b.to_bits()))
    }

    /// `divss a, b`: `a / b`.
    pub fn div(&mut self, a: f32, b: f32) -> f32 {
        f32::from_bits(self.0.div(a.to_bits(), b.to_bits()))
    }

    /// `comiss a, b`: the order, `None` when unordered.
    pub fn cmp(&mut self, a: f32, b: f32) -> Option<Ordering> {
        self.0.comiss(a.to_bits(), b.to_bits())
    }

    /// `ucomiss a, b`: the order, `None` when unordered.
    pub fn ucmp(&mut self, a: f32, b: f32) -> Option<Ordering> {
        self.0.ucomiss(a.to_bits(), b.to_bits())
    }

    /// `comiss a, b` then `ja`: `a` is above `b`, ordered.
    pub fn above(&mut self, a: f32, b: f32) -> bool {
        self.cmp(a, b) == Some(Ordering::Greater)
    }

    /// `comiss a, b` then `jae`: `a` is not below `b`, ordered.
    pub fn at_least(&mut self, a: f32, b: f32) -> bool {
        matches!(self.cmp(a, b), Some(Ordering::Greater | Ordering::Equal))
    }

    /// `comiss a, b` then `jb`: `a` is below `b`, or unordered.
    pub fn below(&mut self, a: f32, b: f32) -> bool {
        !self.at_least(a, b)
    }

    /// `comiss a, b` then `jbe`: `a` is not above `b`, or unordered.
    pub fn at_most(&mut self, a: f32, b: f32) -> bool {
        !self.above(a, b)
    }

    /// `ucomiss a, b` then `jp` after `lahf; test ah, 44h`: the values
    /// differ, or are unordered (`jnp` is exactly equal).
    pub fn differs(&mut self, a: f32, b: f32) -> bool {
        self.0.ucomiss(a.to_bits(), b.to_bits()) != Some(Ordering::Equal)
    }
}
