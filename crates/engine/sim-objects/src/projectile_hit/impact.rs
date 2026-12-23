//! `faa60`'s impact region (`fae83`..`fb192`): the material the hit lands
//! on, how square it is, whether the material's response row accepts it,
//! and the row's response word.
//!
//! [`callee::MATERIAL_RESPONSE`] answers the material's row (a
//! [`ProjMaterialResponses`]) from the definition and the material word.
//! Two numbers say how the hit lands: the dot of the normal and the
//! velocity (negated, less a random spread of the row's velocity noise),
//! and the angle ([`callee::ANGLE`] of the normal and the direction, less a
//! bias, plus a spread of the row's angular noise). The row accepts the hit
//! when the angle and the velocity's length are in its bounds (bounds whose
//! high end is zero accept anything) and the object hit is, or is not, a
//! unit as its potential flags ask. The response word is the row's
//! potential response when it accepts and its chance holds, else its
//! response; the first jump table (`0xfbd04`) sends it to an effect id and
//! [`callee::EFFECT_SET`] fills the two effect arrays.

use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::ProjMaterialResponses as Row;
use x87::abi::arith_op;

use super::fpu::{Fpu, load_draw};
use super::{CollisionRecord, Frame, Hit, callee, global, type_of};
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE, ZERO, unit_kind};
use crate::fields::Fields;
use crate::projectile_part::ProjectilePart;

/// `fae83`..`fafb0`: the material and normal onto the body, the row, the
/// dot and the angle. Answers the row.
pub async fn surface<H: Callout>(h: &mut H, c: &Hit) -> u32 {
    let (frame, record, projectile) = (c.frame, c.record, c.projectile());
    let material = h.field(frame, Frame::MATERIAL);
    h.set_field(projectile, ProjectilePart::MATERIAL, material);
    let normal = CollisionRecord::NORMAL.at(record);
    for i in 0..3 {
        let v = h.read_u32(normal.wrapping_add(4 * i));
        h.write_u32(ProjectilePart::IMPACT_NORMAL.at(projectile).wrapping_add(4 * i), v);
    }
    // `push eax` pushes the material's whole dword; the callee reads its
    // low word.
    let dword = h.read_u32(Frame::MATERIAL.at(frame));
    let call = GuestCall::new(callee::MATERIAL_RESPONSE).args([c.def, dword]);
    let r = h.call("projectile surface row fd4c0", call).await.eax;

    // The dot: `(nz * vz + ny * vy) + vx * nx`, negated from zero.
    let n = |h: &H, i: u32| h.f32_at(normal.wrapping_add(4 * i));
    let v = |h: &H, i: u32| h.f32_at(c.velocity.wrapping_add(4 * i));
    let dot = (n(h, 2) * v(h, 2) + n(h, 1) * v(h, 1)) + v(h, 0) * n(h, 0);
    h.set_field(frame, Frame::DOT, 0.0f32 - dot);
    h.set_field(frame, Frame::ROW, r);

    // A spread on the dot: `dot - draw * scale * spread` at 53 bits.
    let scratch = Frame::SCRATCH.at(frame);
    let mut angle_eax = r;
    if h.field(r, Row::VELOCITY_NOISE) > 0.0 {
        let mut f = Fpu::new();
        f.ld(h.read_u32(Row::VELOCITY_NOISE.at(r)));
        load_draw(h, &mut f, global::RANDOM_STATE, scratch, global::NEGATIVE_FIX);
        angle_eax = h.read_u32(scratch); // faf12..17 leaves the draw in eax
        f.op_mem(arith_op::MUL, h.read_u32(global::RANDOM_SCALE));
        f.op_st(arith_op::MUL, 0, 1);
        f.op_mem(arith_op::SUBR, h.read_u32(Frame::DOT.at(frame)));
        let out = f.store(true);
        h.write_u32(Frame::DOT.at(frame), out);
        f.drop_top();
    }

    // The angle, and its spread `a * (2 * draw * scale - 1)` of the row's
    // angular noise `a`.
    let call = GuestCall::new(callee::ANGLE).eax(angle_eax).ecx(normal).edx(Frame::DIRECTION.at(frame));
    let angle = h.call("projectile angle 11ce20", call).await.xmm0 as u32;
    let angle = f32::from_bits(angle) - h.f32_at(global::ANGLE_BIAS);
    h.set_field(frame, Frame::ANGLE, angle);
    if h.field(r, Row::ANGULAR_NOISE) > h.f32_at(ZERO) {
        let a = h.read_u32(Row::ANGULAR_NOISE.at(r));
        let mut f = Fpu::new();
        f.ld(a);
        f.ld(a);
        f.chs();
        load_draw(h, &mut f, global::RANDOM_STATE, scratch, global::NEGATIVE_FIX);
        f.op_mem(arith_op::MUL, h.read_u32(global::RANDOM_SCALE));
        f.xch(2);
        f.op_st(arith_op::SUB, 0, 1);
        f.op_pop(arith_op::MUL, 2);
        f.xch(1);
        f.op_st(arith_op::ADD, 0, 1);
        f.op_mem(arith_op::ADD, h.read_u32(Frame::ANGLE.at(frame)));
        let out = f.store(true);
        h.write_u32(Frame::ANGLE.at(frame), out);
        f.drop_top();
    }
    r
}

/// `fafb0`..`fb0a4`: whether the row accepts the hit. `ok` is retail's `cl`.
pub fn accepts<H: GuestMem>(h: &mut H, c: &Hit, r: u32) -> bool {
    let mut ok = h.field(r, Row::CHANCE) > 0.0;
    if h.element(r, Row::ANGLE_BOUNDS, 1) != 0.0 {
        let a = h.field(c.frame, Frame::ANGLE);
        ok = ok && a >= h.element(r, Row::ANGLE_BOUNDS, 0) && h.element(r, Row::ANGLE_BOUNDS, 1) >= a;
    }
    if h.element(r, Row::VELOCITY_BOUNDS, 1) != 0.0 {
        let length = h.field(c.frame, Frame::SPEED);
        ok = ok && length >= h.element(r, Row::VELOCITY_BOUNDS, 0) && h.element(r, Row::VELOCITY_BOUNDS, 1) >= length;
    }
    let flags = h.field(r, Row::POTENTIAL_FLAGS);
    let kind = h.field(c.record, CollisionRecord::KIND);
    // Bit 1: not a unit (a biped or a vehicle) that was hit.
    if flags & 2 != 0 {
        ok = ok && (kind != 4 || !unit_kind(type_of(h, h.field(c.record, CollisionRecord::OBJECT))));
    }
    // Bit 0: a unit that was hit.
    if flags & 1 != 0 {
        ok = ok && kind == 4 && unit_kind(type_of(h, h.field(c.record, CollisionRecord::OBJECT)));
    }
    ok
}

/// `fb0a4`..`fb105`: the response word. A chance under one is a draw
/// against the row's chance; the word is stored in [`Frame::RESPONSE`] and
/// answered.
pub fn choose<H: GuestMem>(h: &mut H, c: &Hit, r: u32, ok: bool) -> u32 {
    let chance = h.field(r, Row::CHANCE);
    let potential = if h.f32_at(ONE) > chance {
        ok && {
            let mut f = Fpu::new();
            load_draw(h, &mut f, global::RANDOM_STATE, Frame::SCRATCH.at(c.frame), global::NEGATIVE_FIX);
            f.op_mem(arith_op::MUL, h.read_u32(global::RANDOM_SCALE));
            f.ld(h.read_u32(Row::CHANCE.at(r)));
            let above = f.above();
            f.drop_top();
            above
        }
    } else {
        ok
    };
    let word = h.field(r, if potential { Row::POTENTIAL_RESPONSE } else { Row::RESPONSE });
    h.set_field(c.frame, Frame::RESPONSE, u32::from(word));
    u32::from(word)
}

/// `fb0f5`..`fb192`: the first jump table (`0xfbd04`, targets `fb118`,
/// `fb129`, `fb130`, `fb137`, `fb13e` and `fb145` twice). The word, as a
/// signed 16-bit value compared as unsigned, is an index to seven targets;
/// each asks [`callee::EFFECT_SET`] for an effect id from `0x0f` (word 0)
/// to `0x14` (words 5 and 6); word 0 also raises bit 9 of the
/// projectile's flags. Another word does nothing.
pub async fn arms<H: Callout>(h: &mut H, c: &Hit, word: u32) {
    let index = i32::from(word as u16 as i16);
    if index as u32 > 6 {
        return;
    }
    if index == 0 {
        let projectile = c.projectile();
        let f = h.field(projectile, ProjectilePart::FLAGS);
        h.set_field(projectile, ProjectilePart::FLAGS, f | 0x200);
    }
    let id = 0x0f + index.min(5) as u32;
    let frame = c.frame;
    let material = h.read_u32(Frame::MATERIAL.at(frame));
    let effects = Frame::EFFECTS.at(frame);
    let sounds = Frame::SOUNDS.at(frame);
    let call = GuestCall::new(callee::EFFECT_SET)
        .eax(c.object)
        .ecx(effects)
        .edx(effects.wrapping_add(4))
        .edi(effects.wrapping_add(8))
        .args([
            CollisionRecord::POSITION.at(c.record),
            c.def,
            id,
            material,
            sounds,
            sounds.wrapping_add(4),
            sounds.wrapping_add(8),
        ]);
    h.call("projectile effect set fd7d0", call).await;
}
