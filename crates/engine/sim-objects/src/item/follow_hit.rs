//! `0x10ba45..0x10c136`: the item follow's answer to a hit
//! (`super::follow`'s query found one). J's record is at the frame's
//! `+58`, its normal at `+80`.
//!
//! The normal's up decides a floor (`[45e5a4]`, about 45 degrees) and the
//! velocity along it a slide (`-v.n < 1.5`); the next position is backed
//! off the surface by `0.05` and the contact `10c880` reported. Then by
//! the record's kind (1 structure, 3 instance, 4 object, of which only scenery,
//! devices or early movers count as ground):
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
use guest_layout::{DatumArray, GameTime, ObjectHeader, ObjectType, Off};
use sim_tags::generated::layout::{Obje, SbspCollisionBsp, SbspCollisionBspSurfaces};

use super::ItemPart;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;

use super::follow::{
    FIFTEEN, FollowHost, Frame, NONE, OBJECTS, QUERY_FLAGS, St, TAG_ENTRIES, above, add, below, callee,
    definition_address, header_address, mul, sub,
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

/// Collision result kinds at `10bb03`.
const STRUCTURE: u32 = 1;
const INSTANCE: u32 = 3;
const OBJECT: u32 = 4;
/// `0x3c0`: scenery and the three device kinds support an item unconditionally.
const GROUND_KINDS: u32 = 1 << ObjectType::Scenery as u32
    | 1 << ObjectType::Machine as u32
    | 1 << ObjectType::Control as u32
    | 1 << ObjectType::LightFixture as u32;
/// Retail tests only the low byte of the definition's flags.
const OBJECT_FLAGS_LOW: Off<u8> = Off::new(Obje::FLAGS.offset);
const EARLY_MOVER: u8 = 1 << 6;
/// Surface flag bit 5 prevents rest and supplies a direction on a structure hit.
const CONVEYOR: u8 = 1 << 5;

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
    let mut x0 = h.element(f, Frame::NORMAL, 2);
    h.write_u8(Frame::FLOOR.at(f), u8::from(above(x0, f32::from_bits(FLOOR_UP))));
    let mut x3 = h.element(f, Frame::OLD_VELOCITY, 1);
    let mut x1 = h.element(f, Frame::NORMAL, 1);
    let mut x4 = h.element(f, Frame::OLD_VELOCITY, 0);
    let mut x2 = h.element(f, Frame::NORMAL, 0);
    x4 = mul(x4, x2);
    x3 = mul(x3, x1);
    x3 = add(x3, x4);
    x4 = mul(x0, h.element(f, Frame::OLD_VELOCITY, 2));
    x3 = add(x3, x4);
    x4 = sub(0.0, x3);
    h.write_u8(Frame::SLIDE.at(f), u8::from(above(f32::from_bits(SLIDE_SPEED), x4)));
    let k = f32::from_bits(STANDOFF);
    x2 = add(mul(x2, k), h.element(f, Frame::NEXT, 0));
    x1 = add(mul(x1, k), h.element(f, Frame::NEXT, 1));
    x0 = add(mul(x0, k), h.element(f, Frame::NEXT, 2));
    s.ebx &= !0xff;
    h.set_element(f, Frame::NEXT, 0, x2);
    h.set_element(f, Frame::NEXT, 1, x1);
    h.set_element(f, Frame::NEXT, 2, x0);
    // `call 10c880` after two pushes: its `ESP` is the frame's less `0xc`.
    // Its `eax` is not read; the follow's guest calls go at the frame again.
    super::contact::contact(h, f.wrapping_sub(0xc), Frame::VELOCITY.at(f), Frame::RECORD.at(f), object, Frame::NEXT.at(f)).await;
    h.enter(f);

    let kind = h.field(f, Frame::RECORD);
    let flags = h.field(f, Frame::HIT_FLAGS);
    let mut at = match kind {
        STRUCTURE | INSTANCE => L::Ground,
        OBJECT => {
            let handle = h.field(f, Frame::OBJECT);
            let headers = h.field(h.read_u32(OBJECTS), DatumArray::DATA);
            let header = header_address(headers, handle);
            s.ebx = 1u32.wrapping_shl(u32::from(h.field(header, ObjectHeader::KIND)));
            if s.ebx & GROUND_KINDS != 0 {
                L::Ground
            } else {
                let other = h.field(header, ObjectHeader::BODY);
                let tags = h.read_u32(TAG_ENTRIES);
                let def = definition_address(h, tags, other);
                let early_mover = h.field(def, OBJECT_FLAGS_LOW) & EARLY_MOVER != 0;
                s.ebx = s.ebx & !0xff | u32::from(early_mover);
                if !early_mover { L::Settle } else { L::Grounded }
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
            L::Grounded if h.field(f, Frame::FLOOR) == 0 => L::Settle,
            L::Grounded if h.field(f, Frame::SLIDE) != 0 => L::Rest,
            L::Grounded | L::Bounce => L::Count(0),
            L::Settle if h.field(f, Frame::SLIDE) == 0 => L::Bounce,
            L::Settle if h.field(kind_part(body), ItemPart::BOUNCES) < 4 => L::Slide,
            L::Settle => L::Rest,
            L::Rest if flags & CONVEYOR != 0 => L::Slide,
            L::Rest => return rest(h, s).await,
            L::Slide if h.field(f, Frame::SLIDE) == 0 => L::Bounce,
            L::Slide => L::Count((u32::from(h.field(kind_part(body), ItemPart::BOUNCES)) + 1).min(0xfe)),
            L::Count(n) => break n,
        }
    };

    // `10bb91`: the bounce.
    let bl = s.ebx as u8;
    let mut x0 = h.element(f, Frame::OLD_VELOCITY, 1);
    let n1 = h.element(f, Frame::NORMAL, 1);
    let mut x3 = h.element(f, Frame::OLD_VELOCITY, 0);
    let n0 = h.element(f, Frame::NORMAL, 0);
    x3 = mul(x3, n0);
    x0 = mul(x0, n1);
    x0 = add(x0, x3);
    x3 = mul(h.element(f, Frame::NORMAL, 2), h.element(f, Frame::OLD_VELOCITY, 2));
    x0 = add(x0, x3);
    h.set_field(kind_part(body), ItemPart::BOUNCES, count as u8);
    h.put_f32(Frame::ALONG.at(f), x0);
    let hard = (bl != 0 && h.field(f, Frame::FLOOR) != 0) || above(sub(0.0, x0), f32::from_bits(ONE));
    x0 = mul(x0, f32::from_bits(if hard { HARD } else { SOFT }));
    h.put_f32(Frame::DEFINITION.at(f), x0);
    if !matches!(kind, STRUCTURE | INSTANCE) {
        let cap = f32::from_bits(FIFTEEN);
        if above(x0, cap) {
            h.put_f32(Frame::DEFINITION.at(f), cap);
            x0 = cap;
        }
    }
    let (n0, n1, x0) = if flags & CONVEYOR != 0 && kind == STRUCTURE {
        drift(h, s).await;
        (h.element(f, Frame::NORMAL, 0), h.element(f, Frame::NORMAL, 1), h.f32_at(Frame::DEFINITION.at(f)))
    } else {
        (n0, n1, x0)
    };

    // `10c04f`: the velocity gains the normal times the factor.
    let p = [0, 4, 8].map(|o| h.read_u32(Frame::POINT.at(f) + o));
    h.write_u32(Frame::NEXT.at(f), p[0]);
    let x1 = add(mul(n0, x0), h.element(f, Frame::VELOCITY, 0));
    let x2 = mul(n1, x0);
    let x0 = mul(x0, h.element(f, Frame::NORMAL, 2));
    let x2 = add(x2, h.element(f, Frame::VELOCITY, 1));
    let x0 = add(x0, h.element(f, Frame::VELOCITY, 2));
    h.set_element(f, Frame::VELOCITY, 0, x1);
    h.set_element(f, Frame::VELOCITY, 1, x2);
    h.set_element(f, Frame::VELOCITY, 2, x0);
    h.write_u32(Frame::NEXT.at(f).wrapping_add(4), p[1]);
    h.write_u32(Frame::NEXT.at(f).wrapping_add(8), p[2]);
    if clear(h, s).await {
        let k = f32::from_bits(STANDOFF);
        for o in [0, 4, 8] {
            let x = add(mul(h.f32_at(Frame::NORMAL.at(f) + o), k), h.f32_at(Frame::POINT.at(f) + o));
            h.put_f32(Frame::NEXT.at(f) + o, x);
        }
    }
    if clear(h, s).await {
        let position = ObjectCore::POSITION.at(body);
        for o in [0, 4, 8] {
            let w = h.read_u32(position + o);
            h.write_u32(Frame::NEXT.at(f) + o, w);
        }
    }
}

/// `168f40(flags, &next, object, -1)` with `ebx` as it stands: whether the
/// point is clear.
async fn clear<H: FollowHost>(h: &mut H, s: &St) -> bool {
    let call = GuestCall::new(callee::POINT_CLEAR).ebx(s.ebx).args([QUERY_FLAGS, Frame::NEXT.at(s.f), s.object, NONE]);
    h.call("item follow 168f40", call).await.eax as u8 != 0
}

/// `10be3a..10c037`: a structure surface's direction (`181db0`), added
/// to the velocity at `12 * step` while the item moves along it slower
/// than `3.25`; the bounce's factor from the velocity along the normal.
async fn drift<H: FollowHost>(h: &mut H, s: &mut St) {
    let f = s.f;
    let surfaces = h.field(h.read_u32(STRUCTURE_BSP), SbspCollisionBsp::SURFACES);
    let index = h.field(f, Frame::SURFACE);
    let surface = surfaces.wrapping_add(index.wrapping_mul(SbspCollisionBspSurfaces::SIZE));
    let material = h.field(surface, SbspCollisionBspSurfaces::MATERIAL_INDEX);
    s.ebx = Frame::PROBE.at(f);
    let call = GuestCall::new(callee::SURFACE_DIRECTION).eax(material as i32 as u32).ebx(Frame::PROBE.at(f));
    if h.call("item follow 181db0", call).await.eax as u8 == 0 {
        return;
    }
    let length = h.call("item follow 30bf0", GuestCall::new(callee::NORMALIZE).eax(Frame::PROBE.at(f))).await.xmm0 as u32;
    let length = f32::from_bits(length);
    h.put_f32(Frame::LENGTH.at(f), length);
    if !Sse::new().differs(length, 0.0) {
        return;
    }
    let speed = mul(h.field(h.read_u32(super::follow::GAME_TIME), GameTime::SECONDS_PER_TICK), f32::from_bits(DRIFT));
    let x5 = h.element(f, Frame::PROBE, 2);
    let x6 = h.element(f, Frame::PROBE, 1);
    let n1 = h.element(f, Frame::NORMAL, 1);
    let x7 = h.element(f, Frame::PROBE, 0);
    h.put_f32(Frame::STEP.at(f), speed);
    let n2 = h.element(f, Frame::NORMAL, 2);
    // The direction crossed with the normal, and the velocity along it.
    let x1 = sub(mul(x5, n1), mul(x6, n2));
    let x2 = mul(x7, n2);
    let n0 = h.element(f, Frame::NORMAL, 0);
    let x2 = sub(x2, mul(x5, n0));
    let t = mul(n1, x7);
    let x3 = sub(mul(x6, n0), t);
    let mut x4 = mul(x1, h.element(f, Frame::OLD_VELOCITY, 0));
    x4 = add(x4, mul(x2, h.element(f, Frame::OLD_VELOCITY, 1)));
    x4 = add(x4, mul(x3, h.element(f, Frame::OLD_VELOCITY, 2)));
    let magnitude = if below(x4, 0.0) { sub(0.0, x4) } else { x4 };
    let k = h.f32_at(Frame::STEP.at(f));
    if above(f32::from_bits(DRIFT_MAX), magnitude) {
        let along = if above(0.0, x4) { sub(0.0, k) } else { k };
        for (o, x) in [(0, x1), (4, x2), (8, x3)] {
            let v = add(mul(x, along), h.f32_at(Frame::VELOCITY.at(f) + o));
            h.put_f32(Frame::VELOCITY.at(f) + o, v);
        }
    }
    // `10bf96`: the new velocity along the direction, against the length.
    let x1 = h.element(f, Frame::PROBE, 0);
    let mut x0 = mul(x1, h.element(f, Frame::VELOCITY, 0));
    x0 = add(x0, mul(x6, h.element(f, Frame::VELOCITY, 1)));
    let vz = h.element(f, Frame::VELOCITY, 2);
    x0 = add(x0, mul(x5, vz));
    if above(h.f32_at(Frame::LENGTH.at(f)), x0) {
        let along = if above(0.0, x0) { sub(0.0, k) } else { k };
        let a = add(mul(x1, along), h.element(f, Frame::VELOCITY, 0));
        let b = add(mul(x6, along), h.element(f, Frame::VELOCITY, 1));
        let c = add(mul(x5, along), vz);
        h.set_element(f, Frame::VELOCITY, 0, a);
        h.set_element(f, Frame::VELOCITY, 1, b);
        h.set_element(f, Frame::VELOCITY, 2, c);
    }
    // `10c010`.
    let x7 = sub(0.0, h.f32_at(Frame::ALONG.at(f)));
    let floor = f32::from_bits(SLIDE_SPEED);
    let x0 = if above(floor, x7) { floor } else { x7 };
    h.put_f32(Frame::DEFINITION.at(f), mul(x0, f32::from_bits(ALONG_SCALE)));
}

/// `10bc2f..10bdcc`: the attached move and the rest or the attach.
async fn rest<H: FollowHost>(h: &mut H, s: &mut St) {
    let (f, body, object) = (s.f, s.body, s.object);
    let p = [0, 4, 8].map(|o| h.read_u32(Frame::POINT.at(f) + o));
    h.write_u32(Frame::NEXT.at(f), p[0]);
    h.write_u32(Frame::NEXT.at(f).wrapping_add(8), p[2]);
    h.set_field(kind_part(body), ItemPart::BOUNCES, 0);
    h.write_u32(Frame::NEXT.at(f).wrapping_add(4), p[1]);
    // `call 10d710` after two pushes, as the contact; its `eax` is not read.
    super::attached::attached_move(h, f.wrapping_sub(0xc), Frame::POINT.at(f), Frame::NORMAL.at(f), object, Frame::NEXT.at(f)).await;
    h.enter(f);

    // The velocity zeroed, the angular velocity kept along the normal.
    let zero = h.read_u32(ZERO_VECTOR);
    let z = [0, 4, 8].map(|o| h.read_u32(zero.wrapping_add(o)));
    let mut x0 = h.f32_at(Frame::ANGULAR.at(f).wrapping_add(4));
    let mut x1 = h.element(f, Frame::NORMAL, 1);
    let mut x3 = h.f32_at(Frame::ANGULAR.at(f));
    let x2 = h.element(f, Frame::NORMAL, 0);
    let mut x4 = h.f32_at(Frame::ANGULAR.at(f).wrapping_add(8));
    x0 = mul(x0, x1);
    h.write_u32(Frame::VELOCITY.at(f), z[0]);
    h.write_u32(Frame::VELOCITY.at(f).wrapping_add(4), z[1]);
    let n0 = h.read_u32(Frame::NORMAL.at(f));
    x3 = mul(x3, x2);
    x0 = add(x0, x3);
    x3 = h.element(f, Frame::NORMAL, 2);
    h.write_u32(Frame::VELOCITY.at(f).wrapping_add(8), z[2]);
    let n1 = h.read_u32(Frame::NORMAL.at(f).wrapping_add(4));
    x4 = mul(x4, x3);
    x0 = add(x0, x4);
    h.write_u32(ItemPart::AXIS.at(kind_part(body)), n0);
    let n2 = h.read_u32(Frame::NORMAL.at(f).wrapping_add(8));
    x1 = mul(x1, x0);
    h.write_u32(ItemPart::AXIS.at(kind_part(body)).wrapping_add(4), n1);
    let x4 = mul(x0, x2);
    let x0 = mul(x0, x3);
    h.write_u8(Frame::PLACE.at(f), 0);
    h.put_f32(Frame::ANGULAR.at(f), x4);
    h.put_f32(Frame::ANGULAR.at(f).wrapping_add(4), x1);
    h.put_f32(Frame::ANGULAR.at(f).wrapping_add(8), x0);
    h.write_u32(ItemPart::AXIS.at(kind_part(body)).wrapping_add(8), n2);
    h.write_u8(Frame::SPIN.at(f), 1);
    let call = GuestCall::new(callee::SET_ANGULAR).edx(n1 & !0xff | 1).args([object]);
    h.call("item follow b9b90", call).await;

    let kind = h.field(f, Frame::RECORD);
    if matches!(kind, STRUCTURE | INSTANCE) {
        // `10bd78`, `ITEM_REST_WRITE`: the hook's call, then the rest
        // record.
        h.rest_write(f, body);
        let b = h.field(kind_part(body), ItemPart::FLAG_BYTE) | ItemPart::RESTING_ON_SURFACE;
        h.set_field(kind_part(body), ItemPart::FLAG_BYTE, b);
        let b = h.field(kind_part(body), ItemPart::FLAG_BYTE) & !ItemPart::RESTING_ON_OBJECT;
        h.set_field(kind_part(body), ItemPart::FLAG_BYTE, b);
        let special = h.read_u16(SPECIAL_WORD);
        let instance = h.field(f, Frame::INSTANCE);
        let surface = h.read_u16(Frame::SURFACE.at(f));
        h.set_field(kind_part(body), ItemPart::SPECIAL, special);
        let a = h.field(f, Frame::HIT_FLAGS);
        h.set_field(kind_part(body), ItemPart::GROUND_B, instance);
        let b = h.field(f, Frame::GROUND_A);
        h.set_field(kind_part(body), ItemPart::SURFACE, surface);
        h.set_field(kind_part(body), ItemPart::MODE, a);
        h.set_field(kind_part(body), ItemPart::GROUND_A, b);
        return;
    }
    // `10bd2b`: rest on the object hit, at its node.
    let node = h.read_u32(Frame::NODE.at(f));
    let holder = h.field(f, Frame::OBJECT);
    let call = GuestCall::new(callee::NODE_MATRICES).eax(holder).args([node]);
    let matrix = h.call("item follow b8bd0", call).await.eax;
    let b = h.field(kind_part(body), ItemPart::FLAG_BYTE) & !ItemPart::RESTING_ON_SURFACE;
    h.set_field(kind_part(body), ItemPart::FLAG_BYTE, b);
    let b = h.field(kind_part(body), ItemPart::FLAG_BYTE) | ItemPart::RESTING_ON_OBJECT;
    h.set_field(kind_part(body), ItemPart::FLAG_BYTE, b);
    let node = h.field(f, Frame::NODE);
    h.set_field(kind_part(body), ItemPart::RESTS_ON, holder);
    h.set_field(kind_part(body), ItemPart::NODE, node);
    let call = GuestCall::new(callee::TO_LOCAL).eax(matrix).ecx(matrix).edx(ItemPart::TRANSFORM_POINT.at(kind_part(body))).esi(Frame::POINT.at(f));
    h.call("item follow 142700", call).await;
}
