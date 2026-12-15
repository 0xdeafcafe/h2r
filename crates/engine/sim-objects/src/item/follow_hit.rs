//! `0x10ba45..0x10c136`: the item follow's answer to a hit
//! (`super::follow`'s query found one). J's record is at the frame's
//! `+58`, its normal at `+80`.
//!
//! The normal's up decides a floor (`[45e5a4]`, about 45 degrees) and the
//! velocity along it a slide (`-v.n < 1.5`); the next position is backed
//! off the surface by `0.05` and the contact `10c880` reported. Then by
//! the record's kind (1 structure, 3 instance, 4 object, of which only a
//! unit or an object whose definition has `+2` bit 6 counts as ground):
//!
//! - **Rest or attach**, sliding onto ground for the fourth time (body
//!   `+13a` counts) or at once, unless the record's flags have bit 5: the
//!   attached move `10d710`, the velocity zeroed and the angular velocity
//!   kept along the normal (`b9b90`); a structure or instance surface
//!   writes the rest record (body `+12c` bit 5, `+130..+137`) after the
//!   hit hook, an object hands its node matrices (`b8bd0`) to `142700` and
//!   the item rests on it (`+12c` bit 6, `+13b`, `+13c`).
//! - **Bounce**, otherwise: the velocity gains the normal times
//!   `-v.n * -1.4` (a floor, or a hard hit) or `* -1.8`, capped at `15`
//!   off ground; a structure surface with flag bit 5 adds its direction
//!   (`181db0`) at `12 * step`. The next position is the point backed off
//!   by `0.05` when `168f40` finds it clear, or the position when not.

use guest_layout::entry::GuestCall;

use super::follow::{
    FIFTEEN, FollowHost, NONE, OBJECTS, QUERY_FLAGS, St, TAG_ENTRIES, above, add, addr, below, mul, slot::*, sub,
};
use crate::sse::Sse;

/// `[45e5a4]`: the normal's up above which the surface is a floor.
const FLOOR_UP: u32 = 0x3f35_0481;
/// `[43ff08]`, `1.5`: a slower approach slides.
const SLIDE_SPEED: u32 = 0x3fc0_0000;
/// `[45dc1c]`, `0.05`: how far off the surface the next position goes.
const STANDOFF: u32 = 0x3d4c_cccd;
/// `[45dbc0]`, `1.0`.
const ONE: u32 = 0x3f80_0000;
/// `[45e5a0]`, `-1.4`, and `[45e59c]`, `-1.8`: the bounce's factors.
const HARD: u32 = 0xbfb3_3333;
const SOFT: u32 = 0xbfe6_6666;
/// `[45dc14]`, `12.0`: the surface direction's speed per step.
const DRIFT: u32 = 0x4140_0000;
/// `[45e598]`, `3.25`: the most the item already moves along it.
const DRIFT_MAX: u32 = 0x4050_0000;
/// `[45dda4]`, `1.8`.
const ALONG_SCALE: u32 = 0x3fe6_6666;
/// The structure BSP's pointer (`[4e0340]`), its surfaces at `+2c`.
const STRUCTURE_BSP: u32 = 0x004e_0340;
/// The rest record's special word (`[4686c4]`).
const SPECIAL_WORD: u32 = 0x0046_86c4;
/// The zero vector a resting item's velocity takes (`[4687a4]`).
const ZERO_VECTOR: u32 = 0x0046_87a4;

/// The labels between `10bb03` and `10bb91`.
#[derive(Clone, Copy)]
enum L {
    Ground,
    Grounded,
    Bounce,
    Count(u32),
    Slide,
    Rest,
    Settle,
}

/// `10ba45`: the hit's answer, up to `10c136`.
pub(super) async fn respond<H: FollowHost>(h: &mut H, s: &mut St) {
    let (f, body, object) = (s.f, s.body, s.object);
    let mut x0 = h.f32_at(f + NORMAL + 8);
    h.write_u8(f + FLOOR, u8::from(above(x0, f32::from_bits(FLOOR_UP))));
    let mut x3 = h.f32_at(f + OLD_VELOCITY + 4);
    let mut x1 = h.f32_at(f + NORMAL + 4);
    let mut x4 = h.f32_at(f + OLD_VELOCITY);
    let mut x2 = h.f32_at(f + NORMAL);
    x4 = mul(x4, x2);
    x3 = mul(x3, x1);
    x3 = add(x3, x4);
    x4 = mul(x0, h.f32_at(f + OLD_VELOCITY + 8));
    x3 = add(x3, x4);
    x4 = sub(0.0, x3);
    h.write_u8(f + SLIDE, u8::from(above(f32::from_bits(SLIDE_SPEED), x4)));
    let k = f32::from_bits(STANDOFF);
    x2 = add(mul(x2, k), h.f32_at(f + NEXT));
    x1 = add(mul(x1, k), h.f32_at(f + NEXT + 4));
    x0 = add(mul(x0, k), h.f32_at(f + NEXT + 8));
    s.ebx &= !0xff;
    h.put_f32(f + NEXT, x2);
    h.put_f32(f + NEXT + 4, x1);
    h.put_f32(f + NEXT + 8, x0);
    // `call 10c880` after two pushes: its `ESP` is the frame's less `0xc`.
    // Its `eax` is not read; the follow's guest calls go at the frame again.
    super::contact::contact(h, f.wrapping_sub(0xc), f + VELOCITY, f + RECORD, object, f + NEXT).await;
    h.enter(f);

    let kind = h.read_u32(f + RECORD);
    let flags = h.read_u8(f + HIT_FLAGS);
    let mut at = match kind {
        1 | 3 => L::Ground,
        4 => {
            let handle = h.read_u32(f + OBJECT);
            let header =
                h.read_u32(h.read_u32(OBJECTS).wrapping_add(0x44)).wrapping_add((handle & 0xffff).wrapping_mul(12));
            s.ebx = 1u32 << (h.read_u8(header.wrapping_add(3)) & 31);
            if s.ebx & 0x3c0 != 0 {
                L::Ground
            } else {
                let other = h.read_u32(header.wrapping_add(8));
                let tags = h.read_u32(TAG_ENTRIES);
                let def = h.read_u32(tags.wrapping_add((h.read_u32(other) & 0xffff) << 4).wrapping_add(8));
                let bit = h.read_u8(def.wrapping_add(2)) >> 6 & 1;
                s.ebx = s.ebx & !0xff | u32::from(bit);
                if bit == 0 { L::Settle } else { L::Grounded }
            }
        }
        _ => L::Settle,
    };
    let count = loop {
        at = match at {
            L::Ground => {
                s.ebx = s.ebx & !0xff | 1;
                L::Grounded
            }
            L::Grounded if h.read_u8(f + FLOOR) == 0 => L::Settle,
            L::Grounded if h.read_u8(f + SLIDE) != 0 => L::Rest,
            L::Grounded | L::Bounce => L::Count(0),
            L::Settle if h.read_u8(f + SLIDE) == 0 => L::Bounce,
            L::Settle if h.read_u8(body.wrapping_add(0x13a)) < 4 => L::Slide,
            L::Settle => L::Rest,
            L::Rest if flags & 0x20 != 0 => L::Slide,
            L::Rest => return rest(h, s).await,
            L::Slide if h.read_u8(f + SLIDE) == 0 => L::Bounce,
            L::Slide => L::Count((u32::from(h.read_u8(body.wrapping_add(0x13a))) + 1).min(0xfe)),
            L::Count(n) => break n,
        }
    };

    // `10bb91`: the bounce.
    let bl = s.ebx as u8;
    let mut x0 = h.f32_at(f + OLD_VELOCITY + 4);
    let n1 = h.f32_at(f + NORMAL + 4);
    let mut x3 = h.f32_at(f + OLD_VELOCITY);
    let n0 = h.f32_at(f + NORMAL);
    x3 = mul(x3, n0);
    x0 = mul(x0, n1);
    x0 = add(x0, x3);
    x3 = mul(h.f32_at(f + NORMAL + 8), h.f32_at(f + OLD_VELOCITY + 8));
    x0 = add(x0, x3);
    h.write_u8(body.wrapping_add(0x13a), count as u8);
    h.put_f32(f + ALONG, x0);
    let hard = (bl != 0 && h.read_u8(f + FLOOR) != 0) || above(sub(0.0, x0), f32::from_bits(ONE));
    x0 = mul(x0, f32::from_bits(if hard { HARD } else { SOFT }));
    h.put_f32(f + DEFINITION, x0);
    if kind != 1 && kind != 3 {
        let cap = f32::from_bits(FIFTEEN);
        if above(x0, cap) {
            h.put_f32(f + DEFINITION, cap);
            x0 = cap;
        }
    }
    let (n0, n1, x0) = if flags & 0x20 != 0 && kind == 1 {
        drift(h, s).await;
        (h.f32_at(f + NORMAL), h.f32_at(f + NORMAL + 4), h.f32_at(f + DEFINITION))
    } else {
        (n0, n1, x0)
    };

    // `10c04f`: the velocity gains the normal times the factor.
    let p = [0, 4, 8].map(|o| h.read_u32(f + POINT + o));
    h.write_u32(f + NEXT, p[0]);
    let x1 = add(mul(n0, x0), h.f32_at(f + VELOCITY));
    let x2 = mul(n1, x0);
    let x0 = mul(x0, h.f32_at(f + NORMAL + 8));
    let x2 = add(x2, h.f32_at(f + VELOCITY + 4));
    let x0 = add(x0, h.f32_at(f + VELOCITY + 8));
    h.put_f32(f + VELOCITY, x1);
    h.put_f32(f + VELOCITY + 4, x2);
    h.put_f32(f + VELOCITY + 8, x0);
    h.write_u32(f + NEXT + 4, p[1]);
    h.write_u32(f + NEXT + 8, p[2]);
    if clear(h, s).await {
        let k = f32::from_bits(STANDOFF);
        for o in [0, 4, 8] {
            let x = add(mul(h.f32_at(f + NORMAL + o), k), h.f32_at(f + POINT + o));
            h.put_f32(f + NEXT + o, x);
        }
    }
    if clear(h, s).await {
        let position = body.wrapping_add(0x64);
        for o in [0, 4, 8] {
            let w = h.read_u32(position + o);
            h.write_u32(f + NEXT + o, w);
        }
    }
}

/// `168f40(flags, &next, object, -1)` with `ebx` as it stands: whether the
/// point is clear.
async fn clear<H: FollowHost>(h: &mut H, s: &St) -> bool {
    let call = GuestCall::new(addr::POINT_CLEAR).ebx(s.ebx).args([QUERY_FLAGS, s.f + NEXT, s.object, NONE]);
    h.call("item follow 168f40", call).await.eax as u8 != 0
}

/// `10be3a..10c037`: a structure surface's direction (`181db0`), added
/// to the velocity at `12 * step` while the item moves along it slower
/// than `3.25`; the bounce's factor from the velocity along the normal.
async fn drift<H: FollowHost>(h: &mut H, s: &mut St) {
    let f = s.f;
    let surfaces = h.read_u32(h.read_u32(STRUCTURE_BSP).wrapping_add(0x2c));
    let index = h.read_u32(f + SURFACE);
    let word = u32::from(h.read_u16(surfaces.wrapping_add(index.wrapping_mul(8)).wrapping_add(6))) as i16 as i32 as u32;
    s.ebx = f + PROBE;
    let call = GuestCall::new(addr::SURFACE_DIRECTION).eax(word).ebx(f + PROBE);
    if h.call("item follow 181db0", call).await.eax as u8 == 0 {
        return;
    }
    let length = h.call("item follow 30bf0", GuestCall::new(addr::NORMALIZE).eax(f + PROBE)).await.xmm0 as u32;
    let length = f32::from_bits(length);
    h.put_f32(f + LENGTH, length);
    if !Sse::new().differs(length, 0.0) {
        return;
    }
    let speed = mul(h.f32_at(h.read_u32(super::follow::GAME_TIME).wrapping_add(4)), f32::from_bits(DRIFT));
    let x5 = h.f32_at(f + PROBE + 8);
    let x6 = h.f32_at(f + PROBE + 4);
    let n1 = h.f32_at(f + NORMAL + 4);
    let x7 = h.f32_at(f + PROBE);
    h.put_f32(f + STEP, speed);
    let n2 = h.f32_at(f + NORMAL + 8);
    // The direction crossed with the normal, and the velocity along it.
    let x1 = sub(mul(x5, n1), mul(x6, n2));
    let x2 = mul(x7, n2);
    let n0 = h.f32_at(f + NORMAL);
    let x2 = sub(x2, mul(x5, n0));
    let t = mul(n1, x7);
    let x3 = sub(mul(x6, n0), t);
    let mut x4 = mul(x1, h.f32_at(f + OLD_VELOCITY));
    x4 = add(x4, mul(x2, h.f32_at(f + OLD_VELOCITY + 4)));
    x4 = add(x4, mul(x3, h.f32_at(f + OLD_VELOCITY + 8)));
    let magnitude = if below(x4, 0.0) { sub(0.0, x4) } else { x4 };
    let k = h.f32_at(f + STEP);
    if above(f32::from_bits(DRIFT_MAX), magnitude) {
        let along = if above(0.0, x4) { sub(0.0, k) } else { k };
        for (o, x) in [(0, x1), (4, x2), (8, x3)] {
            let v = add(mul(x, along), h.f32_at(f + VELOCITY + o));
            h.put_f32(f + VELOCITY + o, v);
        }
    }
    // `10bf96`: the new velocity along the direction, against the length.
    let x1 = h.f32_at(f + PROBE);
    let mut x0 = mul(x1, h.f32_at(f + VELOCITY));
    x0 = add(x0, mul(x6, h.f32_at(f + VELOCITY + 4)));
    let vz = h.f32_at(f + VELOCITY + 8);
    x0 = add(x0, mul(x5, vz));
    if above(h.f32_at(f + LENGTH), x0) {
        let along = if above(0.0, x0) { sub(0.0, k) } else { k };
        let a = add(mul(x1, along), h.f32_at(f + VELOCITY));
        let b = add(mul(x6, along), h.f32_at(f + VELOCITY + 4));
        let c = add(mul(x5, along), vz);
        h.put_f32(f + VELOCITY, a);
        h.put_f32(f + VELOCITY + 4, b);
        h.put_f32(f + VELOCITY + 8, c);
    }
    // `10c010`.
    let x7 = sub(0.0, h.f32_at(f + ALONG));
    let floor = f32::from_bits(SLIDE_SPEED);
    let x0 = if above(floor, x7) { floor } else { x7 };
    h.put_f32(f + DEFINITION, mul(x0, f32::from_bits(ALONG_SCALE)));
}

/// `10bc2f..10bdcc`: the attached move and the rest or the attach.
async fn rest<H: FollowHost>(h: &mut H, s: &mut St) {
    let (f, body, object) = (s.f, s.body, s.object);
    let p = [0, 4, 8].map(|o| h.read_u32(f + POINT + o));
    h.write_u32(f + NEXT, p[0]);
    h.write_u32(f + NEXT + 8, p[2]);
    h.write_u8(body.wrapping_add(0x13a), 0);
    h.write_u32(f + NEXT + 4, p[1]);
    // `call 10d710` after two pushes, as the contact; its `eax` is not read.
    super::attached::attached_move(h, f.wrapping_sub(0xc), f + POINT, f + NORMAL, object, f + NEXT).await;
    h.enter(f);

    // The velocity zeroed, the angular velocity kept along the normal.
    let zero = h.read_u32(ZERO_VECTOR);
    let z = [0, 4, 8].map(|o| h.read_u32(zero.wrapping_add(o)));
    let mut x0 = h.f32_at(f + ANGULAR + 4);
    let mut x1 = h.f32_at(f + NORMAL + 4);
    let mut x3 = h.f32_at(f + ANGULAR);
    let x2 = h.f32_at(f + NORMAL);
    let mut x4 = h.f32_at(f + ANGULAR + 8);
    x0 = mul(x0, x1);
    h.write_u32(f + VELOCITY, z[0]);
    h.write_u32(f + VELOCITY + 4, z[1]);
    let n0 = h.read_u32(f + NORMAL);
    x3 = mul(x3, x2);
    x0 = add(x0, x3);
    x3 = h.f32_at(f + NORMAL + 8);
    h.write_u32(f + VELOCITY + 8, z[2]);
    let n1 = h.read_u32(f + NORMAL + 4);
    x4 = mul(x4, x3);
    x0 = add(x0, x4);
    h.write_u32(body.wrapping_add(0x158), n0);
    let n2 = h.read_u32(f + NORMAL + 8);
    x1 = mul(x1, x0);
    h.write_u32(body.wrapping_add(0x15c), n1);
    let x4 = mul(x0, x2);
    let x0 = mul(x0, x3);
    h.write_u8(f + PLACE, 0);
    h.put_f32(f + ANGULAR, x4);
    h.put_f32(f + ANGULAR + 4, x1);
    h.put_f32(f + ANGULAR + 8, x0);
    h.write_u32(body.wrapping_add(0x160), n2);
    h.write_u8(f + SPIN, 1);
    let call = GuestCall::new(addr::SET_ANGULAR).edx(n1 & !0xff | 1).args([object]);
    h.call("item follow b9b90", call).await;

    let kind = h.read_u32(f + RECORD);
    if kind == 1 || kind == 3 {
        // `10bd78`, `ITEM_REST_WRITE`: the hook's call, then the rest
        // record.
        h.rest_write(f, body);
        let b = h.read_u8(body.wrapping_add(0x12c)) | 0x20;
        h.write_u8(body.wrapping_add(0x12c), b);
        let b = h.read_u8(body.wrapping_add(0x12c)) & !0x40;
        h.write_u8(body.wrapping_add(0x12c), b);
        let special = h.read_u16(SPECIAL_WORD);
        let instance = h.read_u16(f + 0x94);
        let surface = h.read_u16(f + SURFACE);
        h.write_u16(body.wrapping_add(0x130), special);
        let a = h.read_u8(f + HIT_FLAGS);
        h.write_u16(body.wrapping_add(0x132), instance);
        let b = h.read_u8(f + HIT_FLAGS + 1);
        h.write_u16(body.wrapping_add(0x134), surface);
        h.write_u8(body.wrapping_add(0x136), a);
        h.write_u8(body.wrapping_add(0x137), b);
        return;
    }
    // `10bd2b`: rest on the object hit, at its node.
    let node = h.read_u32(f + NODE);
    let holder = h.read_u32(f + OBJECT);
    let call = GuestCall::new(addr::NODE_MATRICES).eax(holder).args([node]);
    let matrix = h.call("item follow b8bd0", call).await.eax;
    let b = h.read_u8(body.wrapping_add(0x12c)) & !0x20;
    h.write_u8(body.wrapping_add(0x12c), b);
    let b = h.read_u8(body.wrapping_add(0x12c)) | 0x40;
    h.write_u8(body.wrapping_add(0x12c), b);
    let node = h.read_u8(f + NODE);
    h.write_u32(body.wrapping_add(0x13c), holder);
    h.write_u8(body.wrapping_add(0x13b), node);
    let call = GuestCall::new(addr::TO_LOCAL).eax(matrix).ecx(matrix).edx(body.wrapping_add(0x140)).esi(f + POINT);
    h.call("item follow 142700", call).await;
}
