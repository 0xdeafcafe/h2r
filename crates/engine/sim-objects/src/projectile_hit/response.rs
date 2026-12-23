//! `faa60`'s response region (`fb2c1`..`fb756`): what the hit does to the
//! object, by the response word ([`Frame::RESPONSE`]) and the record's kind.
//!
//! | Word | Kind | Does |
//! |---|---|---|
//! | 2 | 2 (a device) | flips bit 3 of the body flags, runs [`callee::FLIP`], and pushes the point out along the normal by [`global::PUSH_OUT`] |
//! | 2 | 4 (an object) | scales the velocity by one less the row's initial friction; notes the object hit in [`ProjectilePart::HIT_MARKER`] |
//! | 2 | other | when the definition's upper timer is not zero, raises the projectile's flags `0x814` and sets the word 3, else 0; the velocity becomes the sound vector |
//! | 4, 5 | any | reflects the velocity argument about the normal (the row's parallel friction takes from the tangent, its perpendicular friction from the normal part) and moves the velocity by the change; 5 also zeroes the damage scale |
//! | other | any | the velocity becomes the sound vector |
//!
//! Then the cone ([`callee::CONE`]) and the speed spread ([`callee::NORMALIZE`]), the speed clamps
//! and the body's flags, and the intensity.

// `!(a > b)` is retail's `comiss`/`jbe`: true for a NaN, which `a <= b` is not.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use super::fpu::{Fpu, load_draw};
use sim_tags::generated::layout::{Proj, ProjMaterialResponses as Row};

use super::{CollisionRecord, Frame, Hit, NONE, callee, global};
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE, ZERO};
use crate::fields::Fields;
use crate::object_core::ObjectCore;
use crate::projectile_part::ProjectilePart;

fn copy3<H: GuestMem + ?Sized>(h: &mut H, from: u32, to: u32) {
    for i in 0..3 {
        let v = h.read_u32(from.wrapping_add(4 * i));
        h.write_u32(to.wrapping_add(4 * i), v);
    }
}

/// `fb2c1`..`fb50b`: the point out, then the response by the word.
pub async fn respond<H: Callout>(h: &mut H, c: &Hit, r: u32) {
    copy3(h, CollisionRecord::POSITION.at(c.record), c.position);
    let word = h.field(c.frame, Frame::RESPONSE) as u16;
    match word {
        2 => {
            let kind = h.field(c.record, CollisionRecord::KIND);
            if kind == 2 {
                let flags = h.field(c.me, ObjectCore::BODY_FLAGS);
                h.set_field(c.me, ObjectCore::BODY_FLAGS, if (flags >> 3) & 1 != 0 { flags & !8 } else { flags | 8 });
                h.call("projectile flip fbfd0", GuestCall::new(callee::FLIP).eax(c.object)).await;
                let push = h.f32_at(global::PUSH_OUT);
                for i in 0..3 {
                    let n = h.f32_at(CollisionRecord::NORMAL.at(c.record).wrapping_add(4 * i));
                    let p = h.f32_at(c.position.wrapping_add(4 * i));
                    h.put_f32(c.position.wrapping_add(4 * i), p - n * push);
                }
            } else if kind == 4 {
                let keep = h.f32_at(ONE) - h.field(r, Row::INITIAL_FRICTION);
                let vx = h.f32_at(c.velocity);
                h.put_f32(c.velocity, vx * keep);
                let vy = h.f32_at(c.velocity.wrapping_add(4));
                h.put_f32(c.velocity.wrapping_add(4), keep * vy);
                let vz = h.f32_at(c.velocity.wrapping_add(8));
                h.put_f32(c.velocity.wrapping_add(8), keep * vz);
                let who = h.field(c.record, CollisionRecord::OBJECT);
                h.set_field(c.projectile(), ProjectilePart::HIT_MARKER, who);
            } else {
                if h.element(c.def, Proj::TIMER, 1) != 0.0 {
                    let flags = h.field(c.projectile(), ProjectilePart::FLAGS);
                    h.set_field(c.projectile(), ProjectilePart::FLAGS, flags | 4 | 0x800 | 0x10);
                    h.set_field(c.frame, Frame::RESPONSE, 3);
                } else {
                    h.set_field(c.frame, Frame::RESPONSE, 0);
                }
                sound_velocity(h, c);
            }
        }
        5 | 4 => {
            if word == 5 {
                h.write_u32(ProjectilePart::DAMAGE_SCALE.at(c.projectile()), 0);
            }
            reflect(h, c, r);
        }
        _ => sound_velocity(h, c),
    }
}

/// `fb6af`: the velocity becomes the vector the image's `[0x4687a4]` names.
fn sound_velocity<H: GuestMem>(h: &mut H, c: &Hit) {
    let v = h.read_u32(global::SOUND_VECTOR);
    copy3(h, v, c.velocity);
}

/// `fb418`..`fb50b`: reflects the velocity argument about the normal, and
/// moves the velocity by the change.
fn reflect<H: GuestMem>(h: &mut H, c: &Hit, r: u32) {
    let vp = c.vel_arg;
    let n = |h: &H, i: u32| h.f32_at(CollisionRecord::NORMAL.at(c.record).wrapping_add(4 * i));
    let a = |h: &H, i: u32| h.f32_at(vp.wrapping_add(4 * i));
    let cur = |h: &H, i: u32| h.f32_at(c.velocity.wrapping_add(4 * i));
    let tangent = h.f32_at(ONE) - h.field(r, Row::PARALLEL_FRICTION);
    // `(vy * ny + nx * vx) + vz * nz`.
    let mut dot = a(h, 1) * n(h, 1);
    dot += n(h, 0) * a(h, 0);
    dot += a(h, 2) * n(h, 2);
    let (dx, dy, dz) = (dot * n(h, 0), dot * n(h, 1), dot * n(h, 2));
    let keep = h.f32_at(ONE) - h.field(r, Row::PERPENDICULAR_FRICTION);
    let mut z = a(h, 2) - dz;
    let mut x = a(h, 0) - dx;
    let mut y = a(h, 1) - dy;
    z *= tangent;
    x *= tangent;
    y *= tangent;
    x -= dx * keep;
    h.put_f32(Frame::COPY.at(c.frame), x);
    let nx = (x - a(h, 0)) + cur(h, 0);
    y -= dy * keep;
    h.put_f32(Frame::COPY.at(c.frame).wrapping_add(4), y);
    let ny = (y - a(h, 1)) + cur(h, 1);
    z -= dz * keep;
    h.put_f32(Frame::COPY.at(c.frame).wrapping_add(8), z);
    let nz = (z - a(h, 2)) + cur(h, 2);
    h.put_f32(c.velocity.wrapping_add(8), nz);
    h.put_f32(c.velocity, nx);
    h.put_f32(c.velocity.wrapping_add(4), ny);
    h.put_f32(vp, x);
    h.put_f32(vp.wrapping_add(4), y);
    h.put_f32(vp.wrapping_add(8), z);
}

/// `fb50b`..`fb5c9`: the cone about the velocity, then the speed spread.
pub async fn spread<H: Callout>(h: &mut H, c: &Hit, r: u32) {
    if h.field(r, Row::ANGULAR_NOISE) > 0.0 {
        let seed = h.read_u32(global::RANDOM_STATE);
        let hi = h.read_u32(Row::ANGULAR_NOISE.at(r));
        h.call("projectile cone 146320", GuestCall::new(callee::CONE).eax(c.velocity).ecx(c.velocity).edi(seed).args([0, hi])).await;
    }
    if h.field(r, Row::VELOCITY_NOISE) == 0.0 {
        return;
    }
    let length = h.call("projectile normalise 30bf0", GuestCall::new(callee::NORMALIZE).eax(c.velocity)).await.xmm0 as u32;
    h.write_u32(Frame::SCRATCH.at(c.frame), length);
    if f32::from_bits(length) == h.f32_at(ZERO) {
        return;
    }
    let a = h.read_u32(Row::VELOCITY_NOISE.at(r));
    let mut f = Fpu::new();
    f.ld(a);
    f.ld(a);
    f.chs();
    load_draw(h, &mut f, global::RANDOM_STATE, Frame::SCRATCH_2.at(c.frame), global::NEGATIVE_FIX);
    f.op_mem(arith_op::MUL, h.read_u32(global::RANDOM_SCALE));
    f.xch(2);
    f.op_st(arith_op::SUB, 0, 1);
    f.op_pop(arith_op::MUL, 2);
    f.xch(1);
    f.op_st(arith_op::ADD, 0, 1);
    f.op_mem(arith_op::ADD, h.read_u32(Frame::SCRATCH.at(c.frame)));
    f.store_st(1, true);
    // `fld st(0); fmul [esi]; fstp [esi]` twice, then the last product
    // from the value itself.
    for i in 0..2u32 {
        let at = c.velocity.wrapping_add(4 * i);
        f.ld_st(0);
        f.op_mem(arith_op::MUL, h.read_u32(at));
        let out = f.store(true);
        h.write_u32(at, out);
    }
    let at = c.velocity.wrapping_add(8);
    f.op_mem(arith_op::MUL, h.read_u32(at));
    let out = f.store(true);
    h.write_u32(at, out);
}

/// `fb5c9`..`fb70c`: the speed clamps. A speed squared under the
/// definition's minimum velocity squared raises the projectile's state to 1 (unless the word
/// is 3); under `[0x45df88]` the body is at rest: bit 4 of its flags, and, on
/// a surface that faces up (the normal's z over `[0x44ae90]`) that the
/// object owns or nobody does, the velocity is zeroed, the object settles
/// (bit 14 of the flags, or `b9b90`) and, when the definition's upper timer is zero,
/// its state is raised (`faa30`).
pub async fn settle<H: Callout>(h: &mut H, c: &Hit) {
    let word = h.field(c.frame, Frame::RESPONSE) as u16;
    let (x, y, z) = (h.f32_at(c.velocity), h.f32_at(c.velocity.wrapping_add(4)), h.f32_at(c.velocity.wrapping_add(8)));
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let speed = (xx + yy) + zz;
    if word != 3 {
        let least = h.field(c.def, Proj::MINIMUM_VELOCITY);
        if least * least > speed && h.field(c.projectile(), ProjectilePart::STATE) < 1 {
            h.set_field(c.projectile(), ProjectilePart::STATE, 1);
        }
    }
    if !(h.f32_at(global::SPEED_LIMIT) > speed) {
        return;
    }
    let flags = h.field(c.projectile(), ProjectilePart::FLAGS);
    h.set_field(c.projectile(), ProjectilePart::FLAGS, flags | 0x10);
    if !(h.element(c.record, CollisionRecord::NORMAL, 2) > h.f32_at(global::LIFT_LIMIT)) {
        return;
    }
    let who = h.field(c.record, CollisionRecord::OBJECT);
    let owner = h.field(c.me, ObjectCore::WOKEN_BY).0;
    if who != NONE && who != owner {
        return;
    }
    for i in 0..3 {
        h.write_u32(c.velocity.wrapping_add(4 * i), 0);
    }
    if who == owner {
        let flags = h.field(c.projectile(), ProjectilePart::FLAGS);
        h.set_field(c.projectile(), ProjectilePart::FLAGS, flags | 0x4000);
    } else {
        h.call("projectile replica b9b90", GuestCall::new(callee::REPLICA).edx((c.object & 0xffff_ff00) | 1).args([c.object])).await;
    }
    if h.element(c.def, Proj::TIMER, 1) == 0.0 {
        h.call("projectile raise state faa30", GuestCall::new(callee::RAISE_STATE).eax(c.object).ecx(1)).await;
    }
}

/// `fb70c`..`fb756`: the intensity, by the row's mode: 0 the strength, 1 the
/// angle scaled by `[0x45e26c]` and clamped to `0..=1`; another leaves the
/// one it started as.
pub fn intensity<H: GuestMem>(h: &mut H, c: &Hit, r: u32) {
    match h.field(r, Row::SCALE_EFFECTS_BY) as i16 {
        0 => {
            let s = h.read_u32(Frame::STRENGTH.at(c.frame));
            h.write_u32(Frame::INTENSITY.at(c.frame), s);
        }
        1 => {
            let v = h.field(c.frame, Frame::ANGLE) * h.f32_at(global::INTENSITY_SCALE);
            h.set_field(c.frame, Frame::INTENSITY, super::clamp(v, 0.0, 1.0));
        }
        _ => {}
    }
}
