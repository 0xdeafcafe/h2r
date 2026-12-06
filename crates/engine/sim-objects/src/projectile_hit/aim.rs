//! `faa60`'s first region (`faa60`..`fac29`): the velocity's direction and
//! the strength.
//!
//! The direction is the velocity scaled to one, on the x87 (the length is
//! `sqrt((x * x + z * z) + y * y)` at 53 bits, stored as `f32`); a length
//! under `[0x45dbdc]` leaves it as it is, and a length of exactly zero
//! replaces it with the up vector. The strength is the body's `+188`,
//! faded by how far the hit is from the body when the definition's `+bc`
//! bit 4 is set: `1 - (distance + [+168]) / [+170]` clamped to `0..=1`.

use x87::abi::arith_op;

use super::fpu::Fpu;
use super::{Hit, NONE, addr, body, clamp, def, rec, slot};
use crate::damage::guest::{GuestMem, ONE, SMALL};

/// The prologue's stores, the direction and the strength.
pub fn aim<H: GuestMem>(h: &mut H, c: &Hit) {
    let l = |x: u32| c.l(x);
    h.write_u32(l(slot::BODY_OFFSET), (c.object & 0xffff) * 12);
    let material = h.read_u16(c.r(rec::MATERIAL));
    h.write_u16(l(slot::SURFACE), material);

    // The velocity into the direction slot: x at `+38`, y at `+3c`, z at
    // `+40`.
    let v = [h.read_u32(c.velocity), h.read_u32(c.velocity.wrapping_add(4)), h.read_u32(c.velocity.wrapping_add(8))];
    h.write_u32(l(slot::DIRECTION), v[0]);
    h.write_u32(l(slot::DIRECTION + 8), v[2]);
    h.write_u32(l(slot::DIRECTION + 4), v[1]);
    h.write_u32(l(slot::BODY), c.me);
    h.write_u32(l(slot::DEFINITION), c.def);
    let one = h.read_u32(ONE);
    h.write_u32(l(slot::INTENSITY), one);
    h.write_u32(l(slot::LIFT), 0);

    // Its length: `fld x; fmul x; fld z; fmul z; faddp; fld y; fmul y;
    // faddp; fsqrt; fst`.
    let mut f = Fpu::new();
    f.ld(v[0]);
    f.op_mem(arith_op::MUL, v[0]);
    f.ld(v[2]);
    f.op_mem(arith_op::MUL, v[2]);
    f.faddp();
    f.ld(v[1]);
    f.op_mem(arith_op::MUL, v[1]);
    f.faddp();
    f.sqrt();
    let length = f.store(false);
    h.write_u32(l(slot::SELECTOR), length);
    f.abs();
    f.ld(h.read_u32(SMALL));
    let tiny = f.above();
    f.drop_top();

    if tiny {
        h.write_u32(l(slot::SELECTOR), 0);
    } else {
        let inverse = f32::from_bits(one) / f32::from_bits(length);
        h.put_f32(l(slot::DIRECTION), inverse * f32::from_bits(v[0]));
        h.put_f32(l(slot::DIRECTION + 4), f32::from_bits(v[1]) * inverse);
        h.put_f32(l(slot::DIRECTION + 8), f32::from_bits(v[2]) * inverse);
    }

    // The two effect arrays start empty; a velocity with no length points
    // up.
    for x in [slot::EFFECTS_B, slot::EFFECTS_B + 4, slot::EFFECTS_B + 8, slot::EFFECTS_A, slot::EFFECTS_A + 4, slot::EFFECTS_A + 8] {
        h.write_u32(l(x), NONE);
    }
    if h.f32_at(l(slot::SELECTOR)) == 0.0 {
        let up = h.read_u32(addr::UP_VECTOR);
        for i in 0..3 {
            let w = h.read_u32(up.wrapping_add(4 * i));
            h.write_u32(l(slot::DIRECTION + 4 * i), w);
        }
    }

    // The strength.
    let flags = h.read_u32(c.def + def::FLAGS);
    let raw = h.f32_at(c.me + body::STRENGTH);
    let strength = if (flags >> 4) & 1 != 0 {
        // `fld p.x; fsub b.x; fld p.y; fsub b.y; fld p.z; fsub b.z`, then
        // the squares summed as `(x * x + z * z) + y * y`.
        let p = |h: &H, i: u32| h.read_u32(c.r(rec::POSITION + 4 * i));
        let b = |h: &H, i: u32| h.read_u32(c.me.wrapping_add(body::POSITION + 4 * i));
        let mut f = Fpu::new();
        f.ld(p(h, 0));
        f.op_mem(arith_op::SUB, b(h, 0));
        f.ld(p(h, 1));
        f.op_mem(arith_op::SUB, b(h, 1));
        f.ld(p(h, 2));
        f.op_mem(arith_op::SUB, b(h, 2));
        f.ld_st(2);
        f.op_pop(arith_op::MUL, 3);
        f.ld_st(0);
        f.op_st(arith_op::MUL, 0, 1);
        f.op_pop(arith_op::ADD, 3);
        f.ld_st(1);
        f.op_st(arith_op::MUL, 0, 2);
        f.op_pop(arith_op::ADD, 3);
        f.xch(2);
        f.sqrt();
        f.store_st(2, true);
        f.drop_top();
        f.op_mem(arith_op::ADD, h.read_u32(c.me + body::FALLOFF));
        f.op_mem(arith_op::DIV, h.read_u32(c.me + body::FALLOFF_RANGE));
        f.op_mem(arith_op::SUBR, one);
        let faded = f32::from_bits(f.store(true));
        h.put_f32(l(slot::STRENGTH), faded);
        clamp(raw * faded, 0.0, 1.0)
    } else {
        raw
    };
    h.put_f32(l(slot::STRENGTH), strength);
}
