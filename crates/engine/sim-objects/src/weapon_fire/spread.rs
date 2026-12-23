//! The shot spread's rotation `1055b0` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at its address
//! with `h2 disasm`. It calls no guest code.
//!
//! `1055b0 (vector: eax, axis: ecx, index: edx; stack: mode, scale, flags)`;
//! `ret 0c`. The `index` picks a step of a pattern (its low word; even and
//! odd steps lie either side of the centre), the angle is the step times
//! `scale`, and in mode 1 the vector at `eax` is rotated by that angle about
//! the axis at `ecx`, in place; any other mode writes nothing.
//!
//! The step: with `flags` bit 0 set, index 0 is 0 and the others walk out
//! from the centre in alternating directions (`(i-1) >> 1`, negated when
//! `i-1` is even); with it clear, `(i >> 1) - 0.5` and its negation for odd
//! indices. The rotation is Rodrigues' formula in retail's scalar single
//! precision operand order; the angle's sine and cosine are `fsin` and
//! `fcos` of the product held in a 53-bit x87 register, run on the `x87`
//! model (`projectile_hit::fpu`) so the last bit is the x87's own.

use x87::abi::arith_op;

use guest_layout::Off;

use crate::damage::guest::{GuestMem, IMAGE_ONE};
use crate::fields::Fields;
use crate::projectile_hit::fpu::Fpu;

/// The guest globals the pattern reads.
pub mod global {
    /// `[45dbbc]`: `0.5`.
    pub const HALF: u32 = 0x0045_dbbc;
}

use global::*;

/// A vector in guest memory, three floats.
const VECTOR: Off<[f32; 3]> = Off::new(0);

/// The step of the pattern for `index` (`edx`; only its low word counts).
pub fn step<H: GuestMem + ?Sized>(h: &H, index: u32, flags: u8) -> f32 {
    let i = index as u16;
    if flags & 1 != 0 {
        if i == 0 {
            return 0.0;
        }
        let m = i.wrapping_sub(1);
        if m & 1 != 0 {
            f32::from((m as i16) >> 1)
        } else {
            let half = (m as i16) >> 1;
            f32::from(half.wrapping_neg())
        }
    } else {
        let half = (i as i16) >> 1;
        let t = f32::from(half) - h.f32_at(HALF);
        if i & 1 != 0 { 0.0f32 - t } else { t }
    }
}

/// `1055b0`.
pub fn rotate<H: GuestMem + ?Sized>(h: &mut H, vector: u32, axis: u32, index: u32, mode: u16, scale: f32, flags: u8) {
    let t = step(h, index, flags);
    // `fld t; fmul scale; fld st; fcos; fstp c; fsin; fstp s` under the game's control word.
    let mut x = Fpu::new();
    x.ld(t.to_bits());
    x.op_mem(arith_op::MUL, scale.to_bits());
    x.ld_st(0);
    x.cos();
    let c = f32::from_bits(x.store(true));
    x.sin();
    let s = f32::from_bits(x.store(true));
    if i32::from(mode as i16) - 1 != 0 {
        return;
    }
    let one = h.f32_at(IMAGE_ONE);
    let [ax, ay, az] = h.field(vector, VECTOR);
    let [bx, by, bz] = h.field(axis, VECTOR);
    let dot = ((ay * by) + (bz * az)) + (ax * bx);
    let d = dot * (one - c);
    let nx = (ax * c + bx * d) - ((ay * bz - az * by) * s);
    let ny = (ay * c + d * by) - ((bx * az - ax * bz) * s);
    let nz = (bz * d + c * az) - ((ax * by - ay * bx) * s);
    h.set_field(vector, VECTOR, [nx, ny, nz]);
}
