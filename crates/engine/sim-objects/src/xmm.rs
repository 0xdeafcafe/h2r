//! The eight scalar SSE registers of a ported retail function, one
//! instruction per call, over [`Sse`] (the game's MXCSR). A kernel that
//! carries values between branches in `xmm0..xmm7` keeps them here, so the
//! carried register is retail's, not a variable the transcription renamed.

use std::cmp::Ordering;

use guest_layout::entry::{GuestCall, Regs};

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

    /// `cvttss2si`: the truncated `i32`, the integer indefinite (`0x80000000`)
    /// for a value out of range or not a number.
    pub fn cvtt(v: f32) -> u32 {
        if v.is_nan() || v >= 2_147_483_648.0 || v < -2_147_483_648.0 {
            0x8000_0000
        } else {
            v as i32 as u32
        }
    }

    /// `call` with `xmm<n>` (3 to 7) as retail holds them: a callee that
    /// leaves the high registers alone leaves them to this frame.
    pub fn pass(&self, call: GuestCall, which: &[usize]) -> GuestCall {
        which.iter().fold(call, |c, &n| c.xmm(n, u128::from(self.r[n].to_bits())))
    }

    /// The registers `which` as the callee left them.
    pub fn adopt(&mut self, regs: &Regs, which: &[usize]) {
        for &n in which {
            self.r[n] = f32::from_bits(regs.xmm_hi[n - 3] as u32);
        }
    }
}
