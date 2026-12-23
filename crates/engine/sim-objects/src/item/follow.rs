//! The item follow `0x10b850` (`ITEM_FOLLOW`) as a typed kernel over a
//! [`FollowHost`], transcribed from the disassembly
//! (docs/engine/sim-objects/object-update.md, "The item follow"). The item
//! update (`super::update`) calls it last, every tick.
//!
//! For an object in the world (body `+04` bit 8; otherwise nothing runs):
//!
//! 1. Body `+04` bit 29 is set when it is clear, the handle is not none
//!    and the word `+112` is not none; then `10b360(object)`.
//! 2. Unless body `+c1` bit 0 (the item is held by physics): the velocity
//!    `+88` is copied to the frame, `109a00(object, &frame[c0], 1)` moves
//!    the item along and answers whether to add `frame[c0..]` to the new
//!    velocity; gravity (`[[51e9c4]] * step`, unless definition `+bc` bit
//!    2) comes off the vertical; the collision query `1697c0` runs from the
//!    position `+64` along velocity times the step into J's record at
//!    `frame[58]`. A hit is answered by `follow_hit` (bounce, rest or
//!    attach); a miss, and every bounce, places the item at `frame[28]`
//!    (`b75a0`). Then the velocity (`b7740`), the physics update
//!    (`1c4b00`), the spin `10d5f0` (in Rust, `super::spin`) when the hit
//!    response asked for it, and the wake `bb950` for body `+04` bit 14.
//! 3. With body `+12c` bit 4: the turn (`follow_turn`), along the node
//!    marker's matrix (`b8d30`, `b92d0`) or the body's own axes.
//!
//! The frame is retail's, `0x13c` bytes below the entry's `ESP` (the four
//! saved registers at its foot), so every pointer a callee takes is the
//! one the lifted body passes: J's record at `+58` (its kind `+58`, point
//! `+60`, normal `+80`, object `+98`, node `+9e`, surface `+a8`, flags
//! `+b0`), the new velocity at `+14`, the next position at `+28`, the
//! angular velocity at `+4c`, the probe vector at `+b4`, the marker block
//! at `+cc` and its matrix copied to `+58`. Every callee is one guest call
//! at the `ESP` retail's call gives it (`GUEST_CALLS`); the contact
//! `10c880` (`super::contact`), the attached move `10d710`
//! (`super::attached`) and the spin run as Rust at the `ESP` of retail's
//! call.
//!
//! At the rest record's write (`0x10bd78`, `ITEM_REST_WRITE`) the kernel
//! calls [`FollowHost::rest_write`] with the frame and the body: the hook
//! that holds a wide hit for the item stays installed for the lifted body,
//! and this is the same call at the same place.
//!
//! Float arithmetic is scalar SSE in retail's operand order (`crate::sse`);
//! the one x87 step is `fld; fistp` (`sim_core::fpu::fistp_f32`).

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, DatumArray, GameTime, ObjectHeader, TagEntry};
use sim_tags::generated::layout::Item;

use super::{ANGULAR_VELOCITY, HELD_BY_PHYSICS, ItemPart, STAND_IN};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;

use crate::callout::Callout;
use crate::sse::Sse;

/// The frame below the entry's `ESP`.
pub const FRAME: u32 = 0x13c;

guest_layout::layout! {
    /// The frame's slots (offsets from `ESP` once the four registers are
    /// pushed).
    pub struct Frame: 0x144 {
        /// Bytes: in the world, then body `+c1` bit 0, then `109a00`'s answer.
        MOVED moved @ 0x10: u8,
        /// Byte: the hit is a wall (`[45e5a4]` below the normal's up).
        SLIDE slide @ 0x11: u8,
        /// Byte: place the item (`b75a0`) after the hit.
        PLACE place @ 0x12: u8,
        /// Byte: the normal is steep enough to stand on.
        FLOOR floor @ 0x13: u8,
        /// The new velocity.
        VELOCITY velocity @ 0x14: [f32; 3],
        /// Byte: the spin `10d5f0` runs after the physics update.
        SPIN spin @ 0x23: u8,
        /// The definition, then the bounce's factor.
        DEFINITION definition @ 0x24: u32,
        /// The next position.
        NEXT next @ 0x28: [f32; 3],
        /// The step.
        STEP step @ 0x34: f32,
        /// The velocity at entry, as `109a00` rewrites it through `ebx` when
        /// the item rides a mover, gravity taken off its vertical.
        OLD_VELOCITY old_velocity @ 0x38: [f32; 3],
        /// The velocity along the normal.
        ALONG along @ 0x44: f32,
        /// The surface direction's length.
        LENGTH length @ 0x48: f32,
        /// The angular velocity.
        ANGULAR angular @ 0x4c: [f32; 3],
        /// J's result record (`1697c0`'s last argument).
        RECORD record @ 0x58: u32,
        /// The record's point, normal, object, node, surface and flags.
        POINT point @ 0x60: [f32; 3],
        /// The location passed to placement, and the surface word initialized before the query.
        LOCATION location @ 0x74: [u32; 2],
        SURFACE_WORD surface_word @ 0x7c: u16,
        NORMAL normal @ 0x80: [f32; 3],
        INSTANCE instance @ 0x94: i16,
        OBJECT object @ 0x98: u32,
        NODE node @ 0x9e: u8,
        SURFACE surface @ 0xa8: u32,
        HIT_FLAGS hit_flags @ 0xb0: u8,
        GROUND_A ground_a @ 0xb1: u8,
        /// The query's vector, then the surface's direction.
        PROBE probe @ 0xb4: [f32; 3],
        /// What `109a00` adds to the velocity.
        PUSH push @ 0xc0: [f32; 3],
        /// The node marker's block (`b8d30`), its matrix at `+38`.
        MARKER marker @ 0xcc: u32,
        /// The object's handle: the entry's argument.
        HANDLE handle @ 0x140: u32,
    }
}

/// The guest functions the kernel calls.
pub mod callee {
    /// `(object)`: the item's rest bookkeeping.
    pub const SETTLE: u32 = 0x0010_b360;
    /// `ebx` `&frame[38]` (it stores the velocity there), `esi` object,
    /// `edi` body `+88`; `(object, &push, 1)`: `al` adds the push.
    pub const MOVE: u32 = 0x0010_9a00;
    /// `(flags, &start, &delta, ignore, -1, &record)`: `al` a hit.
    pub const QUERY: u32 = 0x0016_97c0;
    /// `ecx` `&velocity`, `esi` `&record`; `(object, &next)`: the contact
    /// (`super::super::contact`, in Rust).
    pub const CONTACT: u32 = 0x0010_c880;
    /// `eax` `&point`, `edi` `&normal`; `(object, &out)`: the attached move
    /// (`super::super::attached`, in Rust).
    pub const ATTACHED_MOVE: u32 = 0x0010_d710;
    /// `edx` (`dl` 1); `(object)`.
    pub const SET_ANGULAR: u32 = 0x000b_9b90;
    /// `eax` the holder; `(node)`: its node matrices.
    pub const NODE_MATRICES: u32 = 0x000b_8bd0;
    /// `eax`, `ecx` the matrix, `edx` body `+140`, `esi` `&point`.
    pub const TO_LOCAL: u32 = 0x0014_2700;
    /// `eax` the surface's sign-extended word, `ebx` `&out`: `al` a direction.
    pub const SURFACE_DIRECTION: u32 = 0x0018_1db0;
    /// `eax` the vector: normalized, its length in `xmm0`.
    pub const NORMALIZE: u32 = 0x0003_0bf0;
    /// `ebx`; `(flags, &point, object, -1)`: `al` the point is clear.
    pub const POINT_CLEAR: u32 = 0x0016_8f40;
    /// `eax` `&position`, `ecx` 0, `edx` 0; `(object, &forward, 0)`.
    pub const PLACE: u32 = 0x000b_75a0;
    /// `eax` object, `ecx` `&velocity`, `edi` `&angular`; `(0)`.
    pub const SET_VELOCITY: u32 = 0x000b_7740;
    /// `eax` object, `ebx` `&velocity`; `(&angular, 1)`.
    pub const PHYSICS: u32 = 0x001c_4b00;
    /// `eax` object; `(1, ticks)`.
    pub const WAKE: u32 = 0x000b_b950;
    /// `ecx` (`cl` 0), `ebx` `&block`; `(object, name, 1)`: `ax` found.
    pub const MARKER: u32 = 0x000b_8d30;
    /// `ebx` object; `(&block, &matrix)`.
    pub const MARKER_PLACE: u32 = 0x000b_92d0;
}

pub use callee::*;

/// Every guest function the kernel calls.
pub const GUEST_CALLS: &[u32] = &[
    callee::SETTLE,
    callee::MOVE,
    callee::QUERY,
    callee::SET_ANGULAR,
    callee::NODE_MATRICES,
    callee::TO_LOCAL,
    callee::SURFACE_DIRECTION,
    callee::NORMALIZE,
    callee::POINT_CLEAR,
    callee::PLACE,
    callee::SET_VELOCITY,
    callee::PHYSICS,
    callee::WAKE,
    callee::MARKER,
    callee::MARKER_PLACE,
];

pub(super) const NONE: u32 = u32::MAX;
/// The objects' array pointer, the tag entries' and the game time's record
/// (`[510c54]`: the ticks per second at `+2`, the step at `+4`), and the
/// pointer to the world's gravity.
pub(super) const OBJECTS: u32 = guest_layout::points::OBJECTS.base;
pub(super) const TAG_ENTRIES: u32 = guest_layout::points::TAG_ENTRIES.base;
pub(super) const GAME_TIME: u32 = guest_layout::points::GAME_TIME.base;
const GRAVITY: u32 = 0x0051_e9c4;
/// Bit 2 of the item definition's flags (`+bc`).
const WEIGHTLESS: u32 = 1 << 2;
/// The query's and the probe's flags (`push 24909C0Dh`).
pub(super) const QUERY_FLAGS: u32 = 0x2490_9c0d;
/// `[45dbf8]`, `15.0`: the wake's ticks per game tick, and the bounce cap.
pub(super) const FIFTEEN: u32 = 0x4170_0000;

/// What the kernel reads and calls, and the hit hook it stands in for.
pub trait FollowHost: Callout {
    /// The wide-hit observer at `ITEM_REST_WRITE` (`0x10bd78`): `frame`
    /// is `ESP` there (J's record at `+58`, the handle at `+140`), `body`
    /// is `EBP`.
    fn rest_write(&mut self, frame: u32, body: u32);
}

/// The registers the kernel carries between its parts.
pub(super) struct St {
    /// The frame (`ESP` after the four pushes).
    pub f: u32,
    pub body: u32,
    pub object: u32,
    /// `ebx`, which `168f40` takes.
    pub ebx: u32,
    /// `eax`, the function's result.
    pub eax: u32,
}

/// `addss a, b`.
pub(super) fn add(a: f32, b: f32) -> f32 {
    Sse::new().add(a, b)
}
/// `subss a, b`.
pub(super) fn sub(a: f32, b: f32) -> f32 {
    Sse::new().sub(a, b)
}
/// `mulss a, b`.
pub(super) fn mul(a: f32, b: f32) -> f32 {
    Sse::new().mul(a, b)
}
/// `comiss a, b; ja`.
pub(super) fn above(a: f32, b: f32) -> bool {
    Sse::new().above(a, b)
}
/// `comiss a, b; jb`.
pub(super) fn below(a: f32, b: f32) -> bool {
    Sse::new().below(a, b)
}

/// Retail indexes both tables by the unsigned low word, ignoring the salt.
pub(super) fn header_address(headers: u32, object: u32) -> u32 {
    headers.wrapping_add(u32::from(Datum(object).index()) * ObjectHeader::SIZE)
}

pub(super) fn definition_address<H: FollowHost>(h: &H, tags: u32, body: u32) -> u32 {
    let index = h.field(body, ObjectCore::DEFINITION).index();
    h.field(tags.wrapping_add(u32::from(index) * TagEntry::SIZE), TagEntry::ADDRESS)
}

/// `0x10b850 (object: stack 0) -> eax`; `ret 4`. `esp` is the entry's.
pub async fn follow<H: FollowHost>(h: &mut H, esp: u32, object: u32) -> u32 {
    let f = esp.wrapping_sub(FRAME);
    h.enter(f);
    let headers = h.field(h.read_u32(OBJECTS), DatumArray::DATA);
    let tags = h.read_u32(TAG_ENTRIES);
    let body = h.field(header_address(headers, object), ObjectHeader::BODY);
    let definition = definition_address(h, tags, body);
    let w = h.field(body, ObjectCore::BODY_FLAGS) >> 8;
    h.write_u32(Frame::DEFINITION.at(f), definition);
    h.write_u8(Frame::MOVED.at(f), (w & 1) as u8);
    if w & 1 == 0 {
        return w & !0xff;
    }
    let bit29 = (h.field(body, ObjectCore::BODY_FLAGS) >> 29 & 1) as u8;
    h.write_u8(Frame::MOVED.at(f), bit29);
    if bit29 == 0 && object != NONE && h.field(body, STAND_IN) != 0xffff {
        let w = h.field(body, ObjectCore::BODY_FLAGS);
        h.set_field(body, ObjectCore::BODY_FLAGS, w | 0x2000_0000);
    }
    let eax = h.call("item follow 10b360", GuestCall::new(callee::SETTLE).args([object])).await.eax;
    let held = h.field(body, HELD_BY_PHYSICS) & 1;
    h.write_u8(Frame::MOVED.at(f), held);
    let mut s = St { f, body, object, ebx: 0, eax };
    if held == 0 {
        travel(h, &mut s).await;
    }
    super::follow_turn::turn(h, &mut s).await;
    s.eax
}

/// `10b8e1..10c217`: the move, the query and its answer, the physics.
async fn travel<H: FollowHost>(h: &mut H, s: &mut St) {
    let (f, body, object) = (s.f, s.body, s.object);
    let step = h.field(h.read_u32(GAME_TIME), GameTime::SECONDS_PER_TICK);
    let velocity = ObjectCore::VELOCITY.at(body);
    let v = [0, 4, 8].map(|o| h.read_u32(velocity.wrapping_add(o)));
    h.write_u32(Frame::OLD_VELOCITY.at(f), v[0]);
    s.ebx = Frame::OLD_VELOCITY.at(f);
    h.put_f32(Frame::STEP.at(f), step);
    h.write_u8(Frame::SPIN.at(f), 0);
    h.write_u32(Frame::OLD_VELOCITY.at(f).wrapping_add(4), v[1]);
    h.write_u32(Frame::OLD_VELOCITY.at(f).wrapping_add(8), v[2]);
    h.set_field(f, Frame::SURFACE_WORD, 0xffff);
    // `lea ebx, [esp+44h]` (`0x10b90a`): `109a00` stores the velocity it
    // starts from through `ebx` (`0x109cc8`, `0x109d7b`) without setting it.
    let call = GuestCall::new(callee::MOVE).ebx(s.ebx).esi(object).edi(velocity).args([object, Frame::PUSH.at(f), 1]);
    let moved = h.call("item follow 109a00", call).await.eax as u8;

    let k = h.f32_at(Frame::STEP.at(f));
    let v = [0, 4, 8].map(|o| h.read_u32(velocity.wrapping_add(o)));
    h.write_u8(Frame::MOVED.at(f), moved);
    h.write_u32(Frame::VELOCITY.at(f), v[0]);
    h.write_u32(Frame::VELOCITY.at(f).wrapping_add(8), v[2]);
    let mut x2 = h.f32_at(Frame::VELOCITY.at(f).wrapping_add(8));
    h.write_u32(Frame::VELOCITY.at(f).wrapping_add(4), v[1]);
    let angular = [0, 4, 8].map(|o| h.read_u32(ANGULAR_VELOCITY.at(body).wrapping_add(o)));
    h.write_u32(Frame::ANGULAR.at(f), angular[0]);
    h.write_u32(Frame::ANGULAR.at(f).wrapping_add(4), angular[1]);
    let definition = h.read_u32(Frame::DEFINITION.at(f));
    let weightless = u8::from(h.field(definition, Item::ITEM_FLAGS) & WEIGHTLESS != 0);
    h.write_u32(Frame::ANGULAR.at(f).wrapping_add(8), angular[2]);
    h.write_u8(Frame::PLACE.at(f), weightless);
    if weightless == 0 {
        let g = h.read_u32(GRAVITY);
        let x1 = h.f32_at(Frame::OLD_VELOCITY.at(f).wrapping_add(8));
        x2 = sub(x2, mul(h.f32_at(g), k));
        let x1 = sub(x1, mul(h.f32_at(g), k));
        h.put_f32(Frame::VELOCITY.at(f).wrapping_add(8), x2);
        h.put_f32(Frame::OLD_VELOCITY.at(f).wrapping_add(8), x1);
    }

    // `10b9b3`: the query from the position along the velocity times the
    // step.
    let ignore = h.field(kind_part(body), ItemPart::IGNORE);
    let position = ObjectCore::POSITION.at(body);
    let x0 = add(mul(h.f32_at(Frame::VELOCITY.at(f)), k), h.f32_at(position));
    let x1 = add(mul(h.f32_at(Frame::VELOCITY.at(f).wrapping_add(4)), k), h.f32_at(position + 4));
    let x2 = add(mul(x2, k), h.f32_at(position + 8));
    h.put_f32(Frame::NEXT.at(f), x0);
    let x0 = sub(x0, h.f32_at(position));
    h.put_f32(Frame::NEXT.at(f).wrapping_add(4), x1);
    let x1 = sub(x1, h.f32_at(position + 4));
    h.put_f32(Frame::NEXT.at(f).wrapping_add(8), x2);
    let x2 = sub(x2, h.f32_at(position + 8));
    h.write_u8(Frame::PLACE.at(f), 1);
    h.put_f32(Frame::PROBE.at(f), x0);
    h.put_f32(Frame::PROBE.at(f).wrapping_add(4), x1);
    h.put_f32(Frame::PROBE.at(f).wrapping_add(8), x2);
    let call = GuestCall::new(callee::QUERY).args([QUERY_FLAGS, position, Frame::PROBE.at(f), ignore, NONE, Frame::RECORD.at(f)]);
    let hit = h.call("item follow 1697c0", call).await.eax as u8 != 0;

    let place = if hit {
        super::follow_hit::respond(h, s).await;
        // `10c136`.
        let place = h.read_u8(Frame::PLACE.at(f)) != 0;
        h.set_field(kind_part(body), ItemPart::IGNORE, NONE);
        place
    } else {
        true
    };
    if place {
        let call = GuestCall::new(callee::PLACE).eax(Frame::NEXT.at(f)).ecx(0).edx(0).args([object, Frame::LOCATION.at(f), 0]);
        h.call("item follow b75a0", call).await;
    }
    // `10c164`.
    if h.read_u8(Frame::MOVED.at(f)) != 0 {
        for o in [0, 4, 8] {
            let x = add(h.f32_at(Frame::PUSH.at(f) + o), h.f32_at(Frame::VELOCITY.at(f) + o));
            h.put_f32(Frame::VELOCITY.at(f) + o, x);
        }
    }
    let call = GuestCall::new(callee::SET_VELOCITY).eax(object).ecx(Frame::VELOCITY.at(f)).edi(Frame::ANGULAR.at(f)).args([0]);
    h.call("item follow b7740", call).await;
    s.ebx = Frame::VELOCITY.at(f);
    let call = GuestCall::new(callee::PHYSICS).eax(object).ebx(Frame::VELOCITY.at(f)).args([Frame::ANGULAR.at(f), 1]);
    h.call("item follow 1c4b00", call).await;
    if h.read_u8(Frame::SPIN.at(f)) != 0 {
        // `call 10d5f0` from this frame: its `ESP` is the frame's less the
        // return address. Its `eax` is overwritten below.
        super::spin::spin(h, f.wrapping_sub(4), object);
    }
    let w = h.field(body, ObjectCore::BODY_FLAGS) >> 14;
    s.eax = w;
    if w & 1 != 0 {
        let time = h.read_u32(GAME_TIME);
        let ticks = i32::from(h.field(time, GameTime::TICK_RATE));
        h.put_f32(Frame::ALONG.at(f), mul(ticks as f32, f32::from_bits(FIFTEEN)));
        let n = sim_core::fpu::fistp_f32(h.f32_at(Frame::ALONG.at(f)));
        h.write_u32(Frame::LENGTH.at(f), n as u32);
        let n = h.read_u32(Frame::LENGTH.at(f));
        s.eax = h.call("item follow bb950", GuestCall::new(callee::WAKE).eax(object).args([1, n])).await.eax;
    }
}

#[cfg(test)]
mod tests;
