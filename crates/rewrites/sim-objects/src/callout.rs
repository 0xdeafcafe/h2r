//! One guest call for the kernels that transcribe a whole retail function
//! and keep its callees as guest calls (docs/rewrites/sim-bridge/lifted-to-rust-map.md,
//! "Projectile detonation and hit"). The live host makes the call below the
//! lowest frame the kernels entered; the differential's stubs answer it.

use std::future::Future;

use guest_layout::entry::{GuestCall, Regs};

use crate::damage::guest::GuestMem;

/// Guest memory and a way to call the guest.
pub trait Callout: GuestMem {
    /// Calls the guest function `c.target` with the registers and stack
    /// arguments of `c`; the registers it answers in.
    fn call(&mut self, what: &'static str, c: GuestCall) -> impl Future<Output = Regs> + Send;

    /// A port-provided aim direction for this weapon, when it belongs to a
    /// locally controlled offhand. The default keeps retail aim unchanged.
    fn offhand_aim(&self, _player: u32, _unit: u32, _weapon: u32) -> Option<[f32; 3]> {
        None
    }
}

/// The `f64` an x87 register holds, for a value that fits one: the result
/// of an `fild` scaled by an `f32` under 53-bit precision (`259a0`).
pub fn f64_from_f80(v: [u8; 10]) -> f64 {
    let sig = u64::from_le_bytes(v[..8].try_into().expect("eight bytes"));
    let se = u16::from_le_bytes([v[8], v[9]]);
    let sign = if se >> 15 != 0 { -1.0 } else { 1.0 };
    if sig == 0 {
        return sign * 0.0;
    }
    let exp = i32::from(se & 0x7fff);
    assert!(exp != 0x7fff, "f64_from_f80: a non-finite st(0)");
    // `sig * 2^(exp - 16383 - 63)`.
    let e = exp - 0x3fff - 63;
    assert!((-1022..=1023).contains(&e), "f64_from_f80: exponent {e} out of range");
    sign * (sig as f64) * f64::from_bits(((e + 1023) as u64) << 52)
}

/// Bit `n` of `word`.
pub fn bit(word: u32, n: u32) -> bool {
    (word >> n) & 1 != 0
}
