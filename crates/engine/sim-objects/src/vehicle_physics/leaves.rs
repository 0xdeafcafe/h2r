//! The two small leaves the vehicle physics types call with a vector in
//! their frame, transcribed from `h2 disasm` over the caller's [`Xmm`] and
//! the game's x87 control word, and run inline: the two-vector normaliser
//! `2b400` and the length clamp `a75d0`. Each leaves the registers retail's
//! leaves them in (a callee's `xmm0..xmm3`), so a caller that reads one
//! before loading it sees what retail's caller saw. The x87 stack is the
//! caller's empty one.

use x87::abi::arith_op;

use crate::damage::guest::{GuestMem, ONE, SMALL};
use crate::fields::Fields;
use crate::projectile_hit::fpu::Fpu;
use crate::xmm::Xmm;

guest_layout::layout! {
    /// The pair of floats [`normalise2`] scales.
    pub struct Pair: 8 {
        X x @ 0x0: f32,
        Y y @ 0x4: f32,
    }
}

guest_layout::layout! {
    /// The vector [`clamp_length`] shortens.
    pub struct Vector: 12 {
        X x @ 0x0: f32,
        Y y @ 0x4: f32,
        Z z @ 0x8: f32,
    }
}

/// `2b400 (eax: &[f32; 2])`: scales the pair to unit length unless its
/// length is `1e-4` or less. `xmm0..xmm2` are clobbered only on the
/// scaling path.
pub fn normalise2<H: GuestMem + ?Sized>(h: &mut H, x: &mut Xmm, at: u32) {
    let mut f = Fpu::new();
    f.ld(h.field(at, Pair::Y).to_bits());
    f.ld(h.field(at, Pair::X).to_bits());
    f.ld_st(0);
    f.op_st(arith_op::MUL, 0, 1);
    f.ld_st(2);
    f.op_st(arith_op::MUL, 0, 3);
    f.faddp();
    f.sqrt();
    f.store_st(2, true);
    f.store_st(0, true);
    let length = f32::from_bits(f.store(false));
    f.abs();
    f.ld(h.read_u32(SMALL));
    let small = f.above();
    f.drop_top();
    if small {
        return;
    }
    x.r[1] = h.f32_at(ONE);
    x.r[0] = length;
    x.r[2] = h.field(at, Pair::X);
    x.div(1, x.r[0]);
    x.mul(2, x.r[1]);
    x.mul(1, h.field(at, Pair::Y));
    h.set_field(at, Pair::X, x.r[2]);
    h.set_field(at, Pair::Y, x.r[1]);
}

/// `a75d0 (eax: &[f32; 3], limit: stack 0)`: scales the vector down to
/// `limit` when its squared length is above `limit * limit`, answering
/// yes when it did. `xmm0..xmm3` are clobbered.
pub fn clamp_length<H: GuestMem + ?Sized>(h: &mut H, x: &mut Xmm, at: u32, limit: f32) -> bool {
    x.r[2] = h.field(at, Vector::Y);
    x.r[1] = h.field(at, Vector::Z);
    x.r[0] = h.field(at, Vector::X);
    x.r[3] = x.r[2];
    x.mul(3, x.r[2]);
    x.mul(0, x.r[0]);
    x.r[2] = x.r[1];
    x.mul(2, x.r[1]);
    x.r[1] = limit;
    x.add(0, x.r[3]);
    x.add(0, x.r[2]);
    x.r[2] = x.r[1];
    x.mul(2, x.r[1]);
    let over = x.cmp(x.r[0], x.r[2]).ja();
    let squared = x.r[0];
    if !over {
        return false;
    }
    let mut f = Fpu::new();
    f.ld(squared.to_bits());
    f.sqrt();
    f.op_mem(arith_op::DIVR, limit.to_bits());
    f.ld_st(0);
    f.op_mem(arith_op::MUL, h.field(at, Vector::X).to_bits());
    h.set_field(at, Vector::X, f32::from_bits(f.store(true)));
    f.ld_st(0);
    f.op_mem(arith_op::MUL, h.field(at, Vector::Y).to_bits());
    h.set_field(at, Vector::Y, f32::from_bits(f.store(true)));
    f.op_mem(arith_op::MUL, h.field(at, Vector::Z).to_bits());
    h.set_field(at, Vector::Z, f32::from_bits(f.store(true)));
    true
}
