//! `17ca10 (ax sub, xmm0 x) -> xmm0`, the transition function, as
//! `h2 disasm` reads it (docs/retail/engine-map/formats.md,
//! `function_shape`). `x` is clamped to 0..1 ([`clamp_unit`]). Sub-type 0
//! answers that. Any other sub-type reads its 1024-byte table at
//! `46bd48 + sub * 400h` (`movsx`), at the index `fistp(x * [45df04] -
//! [45dc68])` (round to nearest), and blends that byte and the next by
//! `fmod(x * [45df04], 1.0)`; index `3ffh` takes its byte alone. Each byte
//! is scaled by `[45dbb4]`. The value is clamped to 0..1 again.
//!
//! The same arithmetic is `engine::function_eval::shape` (the register
//! level port, which the engine's light leaves use) and the declining
//! `functions::curve` kernel. This one answers every input, a NaN
//! included, and also gives the `eax` retail leaves (the last byte read),
//! which the seat aim hands on to `de080`. SSE operations are [`Sse`]'s, so
//! a NaN keeps x86's bits on any host.

use sim_core::fpu::fistp_f32;

use crate::damage::guest::{GuestMem, IMAGE_ONE};
use crate::sse::Sse;

/// `17ca10`.
pub const ENTRY: u32 = 0x0017_ca10;

/// The image words it reads besides one ([`IMAGE_ONE`]).
pub mod global {
    /// The table scale, 1023.
    pub const SCALE: u32 = 0x0045_df04;
    /// The index bias, 0.1.
    pub const BIAS: u32 = 0x0045_dc68;
    /// A table byte as a fraction, 1/255.
    pub const BYTE: u32 = 0x0045_dbb4;
    /// The first table; one per sub-type, `0x400` bytes apart.
    pub const SHAPES: u32 = 0x0046_bd48;
}

/// What `17ca10` leaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    /// `xmm0`.
    pub value: f32,
    /// `eax`: the caller's for sub-type 0, else the last table byte read.
    pub eax: u32,
}

/// `comiss` against 0.0, then against `[45dbc0]`: below 0 is 0, above one
/// is one, anything else (-0 and a NaN included) stays. One is read only
/// when `v` is not below 0. `17ca10` clamps its input and its value so,
/// and `df380` its curve input.
pub fn clamp_unit(m: &(impl GuestMem + ?Sized), v: f32) -> f32 {
    if 0.0 > v {
        return 0.0;
    }
    let one = m.f32_at(IMAGE_ONE);
    if v > one { one } else { v }
}

/// `fmod(v, [45dcc0])` through `_CIfmod` (`373b6a`) on the f32 `v`, stored
/// back as f32. The divisor is the image's double 1.0. A finite non-zero
/// `v` gives its exact remainder with `v`'s sign, a zero gives +0 (`fldz`)
/// and a NaN comes back quieted. An infinity cannot reach it: `v` is a
/// clamped `x` times 1023.
fn fmod_one(v: f32) -> f32 {
    if v.is_nan() {
        f32::from_bits(v.to_bits() | 0x0040_0000)
    } else if v == 0.0 {
        0.0
    } else {
        assert!(v.is_finite(), "17ca10: fmod of {v}, past the clamp");
        v % 1.0
    }
}

/// `17ca10`, `eax` the sub-type word (`ax`) and `x` the input.
pub fn transition(m: &(impl GuestMem + ?Sized), eax: u32, x: f32) -> Transition {
    let mut s = Sse::new();
    let x = clamp_unit(m, x);
    let sub = eax as u16 as i16;
    if sub == 0 {
        return Transition { value: x, eax };
    }
    let scaled = s.mul(x, m.f32_at(global::SCALE));
    let table = global::SHAPES.wrapping_add((i32::from(sub) as u32) << 10);
    let frac = fmod_one(scaled);
    let at = s.sub(scaled, m.f32_at(global::BIAS));
    let i = fistp_f32(at) as u16;
    let k = m.f32_at(global::BYTE);
    let (v, eax) = if i == 0x3ff {
        let b = m.read_u8(table.wrapping_add(0x3ff));
        (s.mul(f32::from(b), k), u32::from(b))
    } else {
        let entry = table.wrapping_add(i32::from(i as i16) as u32);
        let lo = m.read_u8(entry);
        let hi = m.read_u8(entry.wrapping_add(1));
        let a = s.mul(f32::from(lo), k);
        let rest = s.sub(m.f32_at(IMAGE_ONE), frac);
        let a = s.mul(a, rest);
        let b = s.mul(f32::from(hi), k);
        let b = s.mul(b, frac);
        (s.add(a, b), u32::from(hi))
    };
    Transition { value: clamp_unit(m, v), eax }
}
