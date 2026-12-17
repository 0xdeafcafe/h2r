//! `faa60`'s impact region (`fae83`..`fb192`): the surface the hit lands on,
//! how square it is, whether the surface's row accepts it, and the row's
//! response word.
//!
//! `fd4c0` answers the surface's row (`0xb4` bytes, [`super::row`]) from the
//! definition and the surface word. Two numbers say how the hit lands: the
//! dot of the normal and the velocity (negated, less a random spread of the
//! row's `+3c`), and the angle (`11ce20` of the normal and the direction, less
//! a bias, plus a spread of the row's `+38`). The row accepts the hit when
//! the angle and the velocity's length are in its ranges (a range whose high
//! end is zero accepts anything) and the object hit is, or is not, a unit as
//! its flags ask. The response word is the row's `+14` when it accepts and
//! its chance (`+18`) holds, else its `+2`; the first jump table sends it to
//! an effect id and `fd7d0` fills the two effect arrays.

use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use super::fpu::{Fpu, load_draw};
use super::{Hit, TABLE_A, addr, body, rec, row, slot, type_of};
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE, ZERO, unit_kind};

/// `fae83`..`fafb0`: the surface word and normal onto the body, the row, the
/// dot and the angle. Answers the row.
pub async fn surface<H: Callout>(h: &mut H, c: &Hit) -> u32 {
    let l = |x: u32| c.l(x);
    let word = h.read_u16(l(slot::SURFACE));
    h.write_u16(c.me + body::SURFACE, word);
    for i in 0..3 {
        let v = h.read_u32(c.r(rec::NORMAL + 4 * i));
        h.write_u32(c.me + body::NORMAL + 4 * i, v);
    }
    // `push eax` pushes the surface's whole dword; the callee reads its
    // low word.
    let dword = h.read_u32(l(slot::SURFACE));
    let r = h.call("projectile surface row fd4c0", GuestCall::new(addr::SURFACE_ROW).args([c.def, dword])).await.eax;

    // The dot: `(nz * vz + ny * vy) + vx * nx`, negated from zero.
    let n = |h: &H, i: u32| h.f32_at(c.r(rec::NORMAL + 4 * i));
    let v = |h: &H, i: u32| h.f32_at(c.velocity.wrapping_add(4 * i));
    let dot = (n(h, 2) * v(h, 2) + n(h, 1) * v(h, 1)) + v(h, 0) * n(h, 0);
    h.put_f32(l(slot::DOT), 0.0f32 - dot);
    h.write_u32(l(slot::ROW), r);

    // A spread on the dot: `dot - draw * scale * spread` at 53 bits.
    let mut angle_eax = r;
    if h.f32_at(r + row::SPREAD) > 0.0 {
        let mut f = Fpu::new();
        f.ld(h.read_u32(r + row::SPREAD));
        load_draw(h, &mut f, addr::RANDOM_STATE, l(slot::SCRATCH), addr::NEGATIVE_FIX);
        angle_eax = h.read_u32(l(slot::SCRATCH)); // faf12..17 leaves the draw in eax
        f.op_mem(arith_op::MUL, h.read_u32(addr::RANDOM_SCALE));
        f.op_st(arith_op::MUL, 0, 1);
        f.op_mem(arith_op::SUBR, h.read_u32(l(slot::DOT)));
        let out = f.store(true);
        h.write_u32(l(slot::DOT), out);
        f.drop_top();
    }

    // The angle, and its spread `a * (2 * draw * scale - 1)` of the row's
    // `+38`, `a` being that value.
    let angle = h
        .call("projectile angle 11ce20", GuestCall::new(addr::ANGLE).eax(angle_eax).ecx(c.r(rec::NORMAL)).edx(l(slot::DIRECTION)))
        .await
        .xmm0 as u32;
    let angle = f32::from_bits(angle) - h.f32_at(addr::ANGLE_BIAS);
    h.put_f32(l(slot::ANGLE), angle);
    if h.f32_at(r + row::CONE) > h.f32_at(ZERO) {
        let a = h.read_u32(r + row::CONE);
        let mut f = Fpu::new();
        f.ld(a);
        f.ld(a);
        f.chs();
        load_draw(h, &mut f, addr::RANDOM_STATE, l(slot::SCRATCH), addr::NEGATIVE_FIX);
        f.op_mem(arith_op::MUL, h.read_u32(addr::RANDOM_SCALE));
        f.xch(2);
        f.op_st(arith_op::SUB, 0, 1);
        f.op_pop(arith_op::MUL, 2);
        f.xch(1);
        f.op_st(arith_op::ADD, 0, 1);
        f.op_mem(arith_op::ADD, h.read_u32(l(slot::ANGLE)));
        let out = f.store(true);
        h.write_u32(l(slot::ANGLE), out);
        f.drop_top();
    }
    r
}

/// `fafb0`..`fb0a4`: whether the row accepts the hit. `ok` is retail's `cl`.
pub fn accepts<H: GuestMem>(h: &mut H, c: &Hit, r: u32) -> bool {
    let f = |h: &H, x: u32| h.f32_at(r + x);
    let mut ok = f(h, row::CHANCE) > 0.0;
    if f(h, row::ANGLE_HIGH) != 0.0 {
        let a = h.f32_at(c.l(slot::ANGLE));
        ok = ok && a >= f(h, row::ANGLE_LOW) && f(h, row::ANGLE_HIGH) >= a;
    }
    if f(h, row::SPEED_HIGH) != 0.0 {
        let length = h.f32_at(c.l(slot::SELECTOR));
        ok = ok && length >= f(h, row::SPEED_LOW) && f(h, row::SPEED_HIGH) >= length;
    }
    let flags = h.read_u16(r + row::FLAGS);
    let kind = h.read_u32(c.r(rec::KIND));
    // Bit 1: not a unit (a biped or a vehicle) that was hit.
    if flags & 2 != 0 {
        ok = ok && (kind != 4 || !unit_kind(type_of(h, h.read_u32(c.r(rec::HANDLE)))));
    }
    // Bit 0: a unit that was hit.
    if flags & 1 != 0 {
        ok = ok && kind == 4 && unit_kind(type_of(h, h.read_u32(c.r(rec::HANDLE))));
    }
    ok
}

/// `fb0a4`..`fb105`: the response word. A chance under one is a draw
/// against the row's `+18`; the word is stored in the frame's `+10` and
/// answered.
pub fn choose<H: GuestMem>(h: &mut H, c: &Hit, r: u32, ok: bool) -> u32 {
    let chance = h.f32_at(r + row::CHANCE);
    let second = if h.f32_at(ONE) > chance {
        ok && {
            let mut f = Fpu::new();
            load_draw(h, &mut f, addr::RANDOM_STATE, c.l(slot::SCRATCH), addr::NEGATIVE_FIX);
            f.op_mem(arith_op::MUL, h.read_u32(addr::RANDOM_SCALE));
            f.ld(h.read_u32(r + row::CHANCE));
            let above = f.above();
            f.drop_top();
            above
        }
    } else {
        ok
    };
    let word = h.read_u16(r + if second { row::SECOND } else { row::FIRST });
    h.write_u32(c.l(slot::SELECTOR), u32::from(word));
    u32::from(word)
}

/// `fb0f5`..`fb192`: the first jump table. The word, as a signed 16-bit
/// value compared as unsigned, is an index to seven targets; each sets the
/// effect id `fd7d0` is asked for, the first also raises bit 9 of the
/// body's flags. Another word does nothing.
pub async fn arms<H: Callout>(h: &mut H, c: &Hit, word: u32) {
    let l = |x: u32| c.l(x);
    let index = i32::from(word as u16 as i16);
    if index as u32 > 6 {
        return;
    }
    let id = match TABLE_A[index as usize] {
        0x000f_b118 => {
            let f = h.read_u32(c.me + body::FLAGS);
            h.write_u32(c.me + body::FLAGS, f | 0x200);
            0x0f
        }
        0x000f_b129 => 0x10,
        0x000f_b130 => 0x11,
        0x000f_b137 => 0x12,
        0x000f_b13e => 0x13,
        0x000f_b145 => 0x14,
        t => panic!("projectile hit: the first jump table sends {index} to {t:#x}, which is no arm"),
    };
    let surface = h.read_u32(l(slot::SURFACE));
    h.call(
        "projectile effect set fd7d0",
        GuestCall::new(addr::EFFECT_SET).eax(c.object).ecx(l(slot::EFFECTS_B)).edx(l(slot::EFFECTS_B + 4)).edi(l(slot::EFFECTS_B + 8)).args([
            c.r(rec::POSITION),
            c.def,
            id,
            surface,
            l(slot::EFFECTS_A),
            l(slot::EFFECTS_A + 4),
            l(slot::EFFECTS_A + 8),
        ]),
    )
    .await;
}
