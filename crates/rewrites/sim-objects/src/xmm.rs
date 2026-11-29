//! The eight scalar SSE registers of a ported retail function, one
//! instruction per call, over [`Sse`] (the game's MXCSR). A kernel that
//! carries values between branches in `xmm0..xmm7` keeps them here, so the
//! carried register is retail's, not a variable the transcription renamed.

use std::cmp::Ordering;

use crate::sse::Sse;

/// The flags a `comiss` or `ucomiss` leaves: the order, `None` when
/// unordered (ZF, PF and CF all set).
#[derive(Clone, Copy, Debug)]
pub struct Flags(pub Option<Ordering>);

impl Flags {
    /// `ja`: above, ordered.
    pub fn ja(self) -> bool {
        self.0 == Some(Ordering::Greater)
    }
    /// `jbe`: below, equal or unordered.
    pub fn jbe(self) -> bool {
        !self.ja()
    }
    /// `jae`: not below, ordered.
    pub fn jae(self) -> bool {
        matches!(self.0, Some(Ordering::Greater | Ordering::Equal))
    }
    /// `jb`: below, or unordered.
    pub fn jb(self) -> bool {
        !self.jae()
    }
    /// `je`: equal, or unordered.
    pub fn je(self) -> bool {
        matches!(self.0, None | Some(Ordering::Equal))
    }
    /// `jne`.
    pub fn jne(self) -> bool {
        !self.je()
    }
    /// `lahf; test ah, 44h; jp`: not exactly equal (a number or not).
    pub fn jp(self) -> bool {
        self.0 != Some(Ordering::Equal)
    }
    /// `lahf; test ah, 44h; jnp`: exactly equal.
    pub fn jnp(self) -> bool {
        !self.jp()
    }
}

/// `xmm0..xmm7` (the low lane) and the SSE unit.
pub struct Xmm {
    pub r: [f32; 8],
    s: Sse,
}

impl Default for Xmm {
    fn default() -> Self {
        Self::new()
    }
}

impl Xmm {
    pub fn new() -> Self {
        Xmm { r: [0.0; 8], s: Sse::new() }
    }
    /// `addss xmm<d>, v`.
    pub fn add(&mut self, d: usize, v: f32) {
        self.r[d] = self.s.add(self.r[d], v);
    }
    /// `subss xmm<d>, v`.
    pub fn sub(&mut self, d: usize, v: f32) {
        self.r[d] = self.s.sub(self.r[d], v);
    }
    /// `mulss xmm<d>, v`.
    pub fn mul(&mut self, d: usize, v: f32) {
        self.r[d] = self.s.mul(self.r[d], v);
    }
    /// `divss xmm<d>, v`.
    pub fn div(&mut self, d: usize, v: f32) {
        self.r[d] = self.s.div(self.r[d], v);
    }
    /// `comiss a, b`.
    pub fn cmp(&mut self, a: f32, b: f32) -> Flags {
        Flags(self.s.cmp(a, b))
    }
    /// `ucomiss a, b`.
    pub fn ucmp(&mut self, a: f32, b: f32) -> Flags {
        Flags(self.s.ucmp(a, b))
    }
}
