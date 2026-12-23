//! `faa60`'s first region (`faa60`..`fac29`): the velocity's direction and
//! the strength.
//!
//! The direction is the velocity scaled to one, on the x87 (the length is
//! `sqrt((x * x + z * z) + y * y)` at 53 bits, stored as `f32`); a length
//! under `[0x45dbdc]` leaves it as it is, and a length of exactly zero
//! replaces it with the up vector. The strength is the body's damage scale,
//! faded by how far the hit is from the body when the definition's flags
//! bit 4 is set: `1 - (distance + travelled) / arm distance` clamped to
//! `0..=1`.

use guest_layout::Off;
use x87::abi::arith_op;

use super::fpu::Fpu;
use super::{CollisionRecord, Frame, Hit, NONE, PROJECTILE_FLAGS, clamp, global};
use crate::damage::guest::{GuestMem, ONE, SMALL};
use crate::fields::Fields;
use crate::object_core::ObjectCore;
use crate::projectile_part::ProjectilePart;

/// The prologue's stores, the direction and the strength.
pub fn aim<H: GuestMem>(h: &mut H, c: &Hit) {
    let frame = c.frame;
    h.set_field(frame, Frame::HEADER_OFFSET, (c.object & 0xffff) * 12);
    let material = h.field(c.record, CollisionRecord::MATERIAL);
    h.set_field(frame, Frame::MATERIAL, material);

    // The velocity into the direction slot: x, z, y.
    let v: [u32; 3] = h.field(c.velocity, Off::new(0));
    let direction = Frame::DIRECTION.at(frame);
    h.write_u32(direction, v[0]);
    h.write_u32(direction.wrapping_add(8), v[2]);
    h.write_u32(direction.wrapping_add(4), v[1]);
    h.set_field(frame, Frame::BODY, c.me);
    h.set_field(frame, Frame::DEFINITION, c.def);
    let one = h.read_u32(ONE);
    h.write_u32(Frame::INTENSITY.at(frame), one);
    h.write_u32(Frame::LIFT.at(frame), 0);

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
    h.write_u32(Frame::SPEED.at(frame), length);
    f.abs();
    f.ld(h.read_u32(SMALL));
    let tiny = f.above();
    f.drop_top();

    if tiny {
        h.write_u32(Frame::SPEED.at(frame), 0);
    } else {
        let inverse = f32::from_bits(one) / f32::from_bits(length);
        h.put_f32(direction, inverse * f32::from_bits(v[0]));
        h.put_f32(direction.wrapping_add(4), f32::from_bits(v[1]) * inverse);
        h.put_f32(direction.wrapping_add(8), f32::from_bits(v[2]) * inverse);
    }

    // The two effect arrays start empty; a velocity with no length points
    // up.
    for k in 0..3 {
        h.set_element(frame, Frame::EFFECTS, k, NONE);
    }
    for k in 0..3 {
        h.set_element(frame, Frame::SOUNDS, k, NONE);
    }
    if h.field(frame, Frame::SPEED) == 0.0 {
        let up = h.read_u32(global::UP_VECTOR);
        for i in 0..3 {
            let w = h.read_u32(up.wrapping_add(4 * i));
            h.write_u32(direction.wrapping_add(4 * i), w);
        }
    }

    // The strength.
    let projectile = c.projectile();
    let flags = h.field(c.def, PROJECTILE_FLAGS);
    let raw = h.field(projectile, ProjectilePart::DAMAGE_SCALE);
    let strength = if (flags >> 4) & 1 != 0 {
        // `fld p.x; fsub b.x; fld p.y; fsub b.y; fld p.z; fsub b.z`, then
        // the squares summed as `(x * x + z * z) + y * y`.
        let p = |h: &H, i: u32| h.read_u32(CollisionRecord::POSITION.at(c.record).wrapping_add(4 * i));
        let b = |h: &H, i: u32| h.read_u32(ObjectCore::POSITION.at(c.me).wrapping_add(4 * i));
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
        f.op_mem(arith_op::ADD, h.read_u32(ProjectilePart::TRAVELLED.at(projectile)));
        f.op_mem(arith_op::DIV, h.read_u32(ProjectilePart::ARM_DISTANCE.at(projectile)));
        f.op_mem(arith_op::SUBR, one);
        let faded = f32::from_bits(f.store(true));
        h.set_field(frame, Frame::STRENGTH, faded);
        clamp(raw * faded, 0.0, 1.0)
    } else {
        raw
    };
    h.set_field(frame, Frame::STRENGTH, strength);
}
