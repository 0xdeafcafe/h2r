//! `17ca10 (ax sub, xmm0 x) -> xmm0`: the transition curve, as
//! `h2 disasm` reads it (docs/retail/engine-map/formats.md,
//! `function_shape`). `x` is clamped to 0..1 (a NaN passes). Sub-type 0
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

use crate::damage::guest::GuestMem;
use crate::sse::Sse;

/// `17ca10`.
pub const ENTRY: u32 = 0x0017_ca10;

/// The image words it reads.
pub mod global {
    /// 1.0.
    pub const ONE: u32 = 0x0045_dbc0;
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
pub struct Shape {
    /// `xmm0`.
    pub value: f32,
    /// `eax`: the caller's for sub-type 0, else the last table byte read.
    pub eax: u32,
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

/// `fld m32; fistp m32` under round to nearest even: a NaN or a value out
/// of range stores the integer indefinite.
fn fistp(v: f32) -> i32 {
    let r = v.round_ties_even();
    if r.is_nan() || !(-2_147_483_648.0..2_147_483_648.0).contains(&r) { i32::MIN } else { r as i32 }
}

/// `17ca10`, `eax` the sub-type word (`ax`) and `x` the input.
pub fn shape(m: &(impl GuestMem + ?Sized), eax: u32, x: f32) -> Shape {
    let mut s = Sse::new();
    let x = if s.above(0.0, x) {
        0.0
    } else {
        let one = m.f32_at(global::ONE);
        if s.above(x, one) { one } else { x }
    };
    let sub = eax as u16 as i16;
    if sub == 0 {
        return Shape { value: x, eax };
    }
    let scaled = s.mul(x, m.f32_at(global::SCALE));
    let table = global::SHAPES.wrapping_add((i32::from(sub) as u32) << 10);
    let frac = fmod_one(scaled);
    let at = s.sub(scaled, m.f32_at(global::BIAS));
    let i = fistp(at) as u16;
    let one = m.f32_at(global::ONE);
    let k = m.f32_at(global::BYTE);
    let (v, eax) = if i == 0x3ff {
        let b = m.read_u8(table.wrapping_add(0x3ff));
        (s.mul(f32::from(b), k), u32::from(b))
    } else {
        let entry = table.wrapping_add(i32::from(i as i16) as u32);
        let lo = m.read_u8(entry);
        let hi = m.read_u8(entry.wrapping_add(1));
        let a = s.mul(f32::from(lo), k);
        let rest = s.sub(one, frac);
        let a = s.mul(a, rest);
        let b = s.mul(f32::from(hi), k);
        let b = s.mul(b, frac);
        (s.add(a, b), u32::from(hi))
    };
    let value = if s.above(0.0, v) {
        0.0
    } else if s.above(v, one) {
        one
    } else {
        v
    };
    Shape { value, eax }
}
