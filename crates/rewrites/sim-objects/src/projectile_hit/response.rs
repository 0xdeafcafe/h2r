//! `faa60`'s response region (`fb2c1`..`fb756`): what the hit does to the
//! object, by the response word (the frame's `+10`) and the record's kind.
//!
//! | Word | Kind | Does |
//! |---|---|---|
//! | 2 | 2 (a device) | flips bit 3 of the body's `+4`, `fbfd0`, and pushes the point out along the normal by `[0x45dc70]` |
//! | 2 | 4 (an object) | scales the velocity by one less the row's `+48`; notes the object hit at `+140` |
//! | 2 | other | when the definition's `+d8` is not zero, raises the body's flags `0x814` and sets the word 3, else 0; the velocity becomes the sound vector |
//! | 4, 5 | any | reflects the velocity argument about the normal (the row's `+50` keeps the tangent, `+54` the normal part) and moves the velocity by the change; 5 also zeroes the body's `+188` |
//! | other | any | the velocity becomes the sound vector |
//!
//! Then the cone (`146320`) and the speed spread (`30bf0`), the speed clamps
//! and the body's flags, and the intensity.

// `!(a > b)` is retail's `comiss`/`jbe`: true for a NaN, which `a <= b` is not.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use super::fpu::{Fpu, load_draw};
use super::{Hit, NONE, addr, body, def, rec, row, slot};
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE, ZERO};

fn copy3<H: GuestMem + ?Sized>(h: &mut H, from: u32, to: u32) {
    for i in 0..3 {
        let v = h.read_u32(from.wrapping_add(4 * i));
        h.write_u32(to.wrapping_add(4 * i), v);
    }
}

/// `fb2c1`..`fb50b`: the point out, then the response by the word.
pub async fn respond<H: Callout>(h: &mut H, c: &Hit, r: u32) {
    let l = |x: u32| c.l(x);
    copy3(h, c.r(rec::POSITION), c.position);
    let word = h.read_u32(l(slot::SELECTOR)) as u16;
    match word {
        2 => {
            let kind = h.read_u32(c.r(rec::KIND));
            if kind == 2 {
                let flags = h.read_u32(c.me + body::FLAGS_WORD);
                h.write_u32(c.me + body::FLAGS_WORD, if (flags >> 3) & 1 != 0 { flags & !8 } else { flags | 8 });
                h.call("projectile flip fbfd0", GuestCall::new(addr::FLIP).eax(c.object)).await;
                let push = h.f32_at(addr::PUSH_OUT);
                for i in 0..3 {
                    let n = h.f32_at(c.r(rec::NORMAL + 4 * i));
                    let p = h.f32_at(c.position.wrapping_add(4 * i));
                    h.put_f32(c.position.wrapping_add(4 * i), p - n * push);
                }
            } else if kind == 4 {
                let keep = h.f32_at(ONE) - h.f32_at(r + row::DAMP);
                let vx = h.f32_at(c.velocity);
                h.put_f32(c.velocity, vx * keep);
                let vy = h.f32_at(c.velocity.wrapping_add(4));
                h.put_f32(c.velocity.wrapping_add(4), keep * vy);
                let vz = h.f32_at(c.velocity.wrapping_add(8));
                h.put_f32(c.velocity.wrapping_add(8), keep * vz);
                let who = h.read_u32(c.r(rec::HANDLE));
                h.write_u32(c.me + body::HIT_OBJECT, who);
            } else {
                if h.f32_at(c.def + def::RAISE) != 0.0 {
                    let flags = h.read_u32(c.me + body::FLAGS);
                    h.write_u32(c.me + body::FLAGS, flags | 4 | 0x800 | 0x10);
                    h.write_u32(l(slot::SELECTOR), 3);
                } else {
                    h.write_u32(l(slot::SELECTOR), 0);
                }
                sound_velocity(h, c);
            }
        }
        5 | 4 => {
            if word == 5 {
                h.write_u32(c.me + body::STRENGTH, 0);
            }
            reflect(h, c, r);
        }
        _ => sound_velocity(h, c),
    }
}

/// `fb6af`: the velocity becomes the vector the image's `[0x4687a4]` names.
fn sound_velocity<H: GuestMem>(h: &mut H, c: &Hit) {
    let v = h.read_u32(addr::SOUND_VECTOR);
    copy3(h, v, c.velocity);
}

/// `fb418`..`fb50b`: reflects the velocity argument about the normal, and
/// moves the velocity by the change.
fn reflect<H: GuestMem>(h: &mut H, c: &Hit, r: u32) {
    let l = |x: u32| c.l(x);
    let vp = c.vel_arg;
    let n = |h: &H, i: u32| h.f32_at(c.r(rec::NORMAL + 4 * i));
    let a = |h: &H, i: u32| h.f32_at(vp.wrapping_add(4 * i));
    let cur = |h: &H, i: u32| h.f32_at(c.velocity.wrapping_add(4 * i));
    let tangent = h.f32_at(ONE) - h.f32_at(r + row::TANGENT);
    // `(vy * ny + nx * vx) + vz * nz`.
    let mut dot = a(h, 1) * n(h, 1);
    dot += n(h, 0) * a(h, 0);
    dot += a(h, 2) * n(h, 2);
    let (dx, dy, dz) = (dot * n(h, 0), dot * n(h, 1), dot * n(h, 2));
    let keep = h.f32_at(ONE) - h.f32_at(r + row::NORMAL_KEEP);
    let mut z = a(h, 2) - dz;
    let mut x = a(h, 0) - dx;
    let mut y = a(h, 1) - dy;
    z *= tangent;
    x *= tangent;
    y *= tangent;
    x -= dx * keep;
    h.put_f32(l(slot::COPY), x);
    let nx = (x - a(h, 0)) + cur(h, 0);
    y -= dy * keep;
    h.put_f32(l(slot::COPY + 4), y);
    let ny = (y - a(h, 1)) + cur(h, 1);
    z -= dz * keep;
    h.put_f32(l(slot::COPY + 8), z);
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
    let l = |x: u32| c.l(x);
    if h.f32_at(r + row::CONE) > 0.0 {
        let seed = h.read_u32(addr::RANDOM_STATE);
        let hi = h.read_u32(r + row::CONE);
        h.call("projectile cone 146320", GuestCall::new(addr::CONE).eax(c.velocity).ecx(c.velocity).edi(seed).args([0, hi])).await;
    }
    if h.f32_at(r + row::SPREAD) == 0.0 {
        return;
    }
    let length = h.call("projectile normalise 30bf0", GuestCall::new(addr::NORMALIZE).eax(c.velocity)).await.xmm0 as u32;
    h.write_u32(l(slot::SCRATCH), length);
    if f32::from_bits(length) == h.f32_at(ZERO) {
        return;
    }
    let a = h.read_u32(r + row::SPREAD);
    let mut f = Fpu::new();
    f.ld(a);
    f.ld(a);
    f.chs();
    load_draw(h, &mut f, addr::RANDOM_STATE, l(0x124), addr::NEGATIVE_FIX);
    f.op_mem(arith_op::MUL, h.read_u32(addr::RANDOM_SCALE));
    f.xch(2);
    f.op_st(arith_op::SUB, 0, 1);
    f.op_pop(arith_op::MUL, 2);
    f.xch(1);
    f.op_st(arith_op::ADD, 0, 1);
    f.op_mem(arith_op::ADD, h.read_u32(l(slot::SCRATCH)));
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
/// definition's `+dc` squared raises the body's state to 1 (unless the word
/// is 3); under `[0x45df88]` the body is at rest: bit 4 of its flags, and, on
/// a surface that faces up (the normal's z over `[0x44ae90]`) that the
/// object owns or nobody does, the velocity is zeroed, the object settles
/// (bit 14 of the flags, or `b9b90`) and, when the definition's `+d8` is zero,
/// its state is raised (`faa30`).
pub async fn settle<H: Callout>(h: &mut H, c: &Hit) {
    let l = |x: u32| c.l(x);
    let word = h.read_u32(l(slot::SELECTOR)) as u16;
    let (x, y, z) = (h.f32_at(c.velocity), h.f32_at(c.velocity.wrapping_add(4)), h.f32_at(c.velocity.wrapping_add(8)));
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let speed = (xx + yy) + zz;
    if word != 3 {
        let least = h.f32_at(c.def + def::SPEED_MIN);
        if least * least > speed && (h.read_u16(c.me + body::STATE) as i16) < 1 {
            h.write_u16(c.me + body::STATE, 1);
        }
    }
    if !(h.f32_at(addr::SPEED_LIMIT) > speed) {
        return;
    }
    let flags = h.read_u32(c.me + body::FLAGS);
    h.write_u32(c.me + body::FLAGS, flags | 0x10);
    if !(h.f32_at(c.r(rec::NORMAL_Z)) > h.f32_at(addr::LIFT_LIMIT)) {
        return;
    }
    let who = h.read_u32(c.r(rec::HANDLE));
    let owner = h.read_u32(c.me + body::LINK_B8);
    if who != NONE && who != owner {
        return;
    }
    for i in 0..3 {
        h.write_u32(c.velocity.wrapping_add(4 * i), 0);
    }
    if who == owner {
        let flags = h.read_u32(c.me + body::FLAGS);
        h.write_u32(c.me + body::FLAGS, flags | 0x4000);
    } else {
        h.call("projectile replica b9b90", GuestCall::new(addr::REPLICA).edx((c.object & 0xffff_ff00) | 1).args([c.object])).await;
    }
    if h.f32_at(c.def + def::RAISE) == 0.0 {
        h.call("projectile raise state faa30", GuestCall::new(addr::RAISE_STATE).eax(c.object).ecx(1)).await;
    }
}

/// `fb70c`..`fb756`: the intensity, by the row's mode: 0 the strength, 1 the
/// angle scaled by `[0x45e26c]` and clamped to `0..=1`; another leaves the
/// one it started as.
pub fn intensity<H: GuestMem>(h: &mut H, c: &Hit, r: u32) {
    let l = |x: u32| c.l(x);
    match h.read_u16(r + row::INTENSITY) as i16 {
        0 => {
            let s = h.read_u32(l(slot::STRENGTH));
            h.write_u32(l(slot::INTENSITY), s);
        }
        1 => {
            let v = h.f32_at(l(slot::ANGLE)) * h.f32_at(addr::INTENSITY_SCALE);
            h.put_f32(l(slot::INTENSITY), super::clamp(v, 0.0, 1.0));
        }
        _ => {}
    }
}
