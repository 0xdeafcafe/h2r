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

use crate::callout::Callout;
use crate::sse::Sse;

/// The frame below the entry's `ESP`.
pub const FRAME: u32 = 0x13c;

/// The frame's slots (offsets from `ESP` once the four registers are
/// pushed).
pub mod slot {
    /// Bytes: in the world, then body `+c1` bit 0, then `109a00`'s answer.
    pub const MOVED: u32 = 0x10;
    /// Byte: the hit is a wall (`[45e5a4]` below the normal's up).
    pub const SLIDE: u32 = 0x11;
    /// Byte: place the item (`b75a0`) after the hit.
    pub const PLACE: u32 = 0x12;
    /// Byte: the normal is steep enough to stand on.
    pub const FLOOR: u32 = 0x13;
    /// The new velocity.
    pub const VELOCITY: u32 = 0x14;
    /// Byte: the spin `10d5f0` runs after the physics update.
    pub const SPIN: u32 = 0x23;
    /// The definition, then the bounce's factor.
    pub const DEFINITION: u32 = 0x24;
    /// The next position.
    pub const NEXT: u32 = 0x28;
    /// The step.
    pub const STEP: u32 = 0x34;
    /// The velocity at entry, as `109a00` rewrites it through `ebx` when
    /// the item rides a mover, gravity taken off its vertical.
    pub const OLD_VELOCITY: u32 = 0x38;
    /// The velocity along the normal.
    pub const ALONG: u32 = 0x44;
    /// The surface direction's length.
    pub const LENGTH: u32 = 0x48;
    /// The angular velocity.
    pub const ANGULAR: u32 = 0x4c;
    /// J's result record (`1697c0`'s last argument).
    pub const RECORD: u32 = 0x58;
    /// The record's point, normal, object, node, surface and flags.
    pub const POINT: u32 = 0x60;
    pub const NORMAL: u32 = 0x80;
    pub const OBJECT: u32 = 0x98;
    pub const NODE: u32 = 0x9e;
    pub const SURFACE: u32 = 0xa8;
    pub const HIT_FLAGS: u32 = 0xb0;
    /// The query's vector, then the surface's direction.
    pub const PROBE: u32 = 0xb4;
    /// What `109a00` adds to the velocity.
    pub const PUSH: u32 = 0xc0;
    /// The node marker's block (`b8d30`), its matrix at `+38`.
    pub const MARKER: u32 = 0xcc;
    /// The object's handle: the entry's argument.
    pub const HANDLE: u32 = 0x140;
}
use slot::*;

/// The guest functions the kernel calls.
pub mod addr {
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

/// Every guest function the kernel calls.
pub const GUEST_CALLS: &[u32] = &[
    addr::SETTLE,
    addr::MOVE,
    addr::QUERY,
    addr::SET_ANGULAR,
    addr::NODE_MATRICES,
    addr::TO_LOCAL,
    addr::SURFACE_DIRECTION,
    addr::NORMALIZE,
    addr::POINT_CLEAR,
    addr::PLACE,
    addr::SET_VELOCITY,
    addr::PHYSICS,
    addr::WAKE,
    addr::MARKER,
    addr::MARKER_PLACE,
];

pub(super) const NONE: u32 = u32::MAX;
pub(super) const OBJECTS: u32 = 0x004e_0300;
pub(super) const TAG_ENTRIES: u32 = 0x004e_3b44;
pub(super) const GAME_TIME: u32 = 0x0051_0c54;
const GRAVITY: u32 = 0x0051_e9c4;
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

/// `0x10b850 (object: stack 0) -> eax`; `ret 4`. `esp` is the entry's.
pub async fn follow<H: FollowHost>(h: &mut H, esp: u32, object: u32) -> u32 {
    let f = esp.wrapping_sub(FRAME);
    h.enter(f);
    let headers = h.read_u32(h.read_u32(OBJECTS).wrapping_add(0x44));
    let tags = h.read_u32(TAG_ENTRIES);
    let body = h.read_u32(headers.wrapping_add((object & 0xffff).wrapping_mul(12)).wrapping_add(8));
    let definition = h.read_u32(tags.wrapping_add((h.read_u32(body) & 0xffff) << 4).wrapping_add(8));
    let w = h.read_u32(body.wrapping_add(4)) >> 8;
    h.write_u32(f + DEFINITION, definition);
    h.write_u8(f + MOVED, (w & 1) as u8);
    if w & 1 == 0 {
        return w & !0xff;
    }
    let bit29 = (h.read_u32(body.wrapping_add(4)) >> 29 & 1) as u8;
    h.write_u8(f + MOVED, bit29);
    if bit29 == 0 && object != NONE && h.read_u16(body.wrapping_add(0x112)) != 0xffff {
        let w = h.read_u32(body.wrapping_add(4));
        h.write_u32(body.wrapping_add(4), w | 0x2000_0000);
    }
    let eax = h.call("item follow 10b360", GuestCall::new(addr::SETTLE).args([object])).await.eax;
    let held = h.read_u8(body.wrapping_add(0xc1)) & 1;
    h.write_u8(f + MOVED, held);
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
    let step = h.f32_at(h.read_u32(GAME_TIME).wrapping_add(4));
    let velocity = body.wrapping_add(0x88);
    let v = [0, 4, 8].map(|o| h.read_u32(velocity.wrapping_add(o)));
    h.write_u32(f + OLD_VELOCITY, v[0]);
    s.ebx = f + OLD_VELOCITY;
    h.put_f32(f + STEP, step);
    h.write_u8(f + SPIN, 0);
    h.write_u32(f + OLD_VELOCITY + 4, v[1]);
    h.write_u32(f + OLD_VELOCITY + 8, v[2]);
    h.write_u16(f + 0x7c, 0xffff);
    // `lea ebx, [esp+44h]` (`0x10b90a`): `109a00` stores the velocity it
    // starts from through `ebx` (`0x109cc8`, `0x109d7b`) without setting it.
    let call = GuestCall::new(addr::MOVE).ebx(s.ebx).esi(object).edi(velocity).args([object, f + PUSH, 1]);
    let moved = h.call("item follow 109a00", call).await.eax as u8;

    let k = h.f32_at(f + STEP);
    let v = [0, 4, 8].map(|o| h.read_u32(velocity.wrapping_add(o)));
    h.write_u8(f + MOVED, moved);
    h.write_u32(f + VELOCITY, v[0]);
    h.write_u32(f + VELOCITY + 8, v[2]);
    let mut x2 = h.f32_at(f + VELOCITY + 8);
    h.write_u32(f + VELOCITY + 4, v[1]);
    let angular = [0x94, 0x98, 0x9c].map(|o| h.read_u32(body.wrapping_add(o)));
    h.write_u32(f + ANGULAR, angular[0]);
    h.write_u32(f + ANGULAR + 4, angular[1]);
    let definition = h.read_u32(f + DEFINITION);
    let weightless = (h.read_u32(definition.wrapping_add(0xbc)) >> 2 & 1) as u8;
    h.write_u32(f + ANGULAR + 8, angular[2]);
    h.write_u8(f + PLACE, weightless);
    if weightless == 0 {
        let g = h.read_u32(GRAVITY);
        let x1 = h.f32_at(f + OLD_VELOCITY + 8);
        x2 = sub(x2, mul(h.f32_at(g), k));
        let x1 = sub(x1, mul(h.f32_at(g), k));
        h.put_f32(f + VELOCITY + 8, x2);
        h.put_f32(f + OLD_VELOCITY + 8, x1);
    }

    // `10b9b3`: the query from the position along the velocity times the
    // step.
    let ignore = h.read_u32(body.wrapping_add(0x14c));
    let position = body.wrapping_add(0x64);
    let x0 = add(mul(h.f32_at(f + VELOCITY), k), h.f32_at(position));
    let x1 = add(mul(h.f32_at(f + VELOCITY + 4), k), h.f32_at(position + 4));
    let x2 = add(mul(x2, k), h.f32_at(position + 8));
    h.put_f32(f + NEXT, x0);
    let x0 = sub(x0, h.f32_at(position));
    h.put_f32(f + NEXT + 4, x1);
    let x1 = sub(x1, h.f32_at(position + 4));
    h.put_f32(f + NEXT + 8, x2);
    let x2 = sub(x2, h.f32_at(position + 8));
    h.write_u8(f + PLACE, 1);
    h.put_f32(f + PROBE, x0);
    h.put_f32(f + PROBE + 4, x1);
    h.put_f32(f + PROBE + 8, x2);
    let call = GuestCall::new(addr::QUERY).args([QUERY_FLAGS, position, f + PROBE, ignore, NONE, f + RECORD]);
    let hit = h.call("item follow 1697c0", call).await.eax as u8 != 0;

    let place = if hit {
        super::follow_hit::respond(h, s).await;
        // `10c136`.
        let place = h.read_u8(f + PLACE) != 0;
        h.write_u32(body.wrapping_add(0x14c), NONE);
        place
    } else {
        true
    };
    if place {
        let call = GuestCall::new(addr::PLACE).eax(f + NEXT).ecx(0).edx(0).args([object, f + 0x74, 0]);
        h.call("item follow b75a0", call).await;
    }
    // `10c164`.
    if h.read_u8(f + MOVED) != 0 {
        for o in [0, 4, 8] {
            let x = add(h.f32_at(f + PUSH + o), h.f32_at(f + VELOCITY + o));
            h.put_f32(f + VELOCITY + o, x);
        }
    }
    let call = GuestCall::new(addr::SET_VELOCITY).eax(object).ecx(f + VELOCITY).edi(f + ANGULAR).args([0]);
    h.call("item follow b7740", call).await;
    s.ebx = f + VELOCITY;
    let call = GuestCall::new(addr::PHYSICS).eax(object).ebx(f + VELOCITY).args([f + ANGULAR, 1]);
    h.call("item follow 1c4b00", call).await;
    if h.read_u8(f + SPIN) != 0 {
        // `call 10d5f0` from this frame: its `ESP` is the frame's less the
        // return address. Its `eax` is overwritten below.
        super::spin::spin(h, f.wrapping_sub(4), object);
    }
    let w = h.read_u32(body.wrapping_add(4)) >> 14;
    s.eax = w;
    if w & 1 != 0 {
        let time = h.read_u32(GAME_TIME);
        let ticks = i32::from(h.read_u16(time.wrapping_add(2)) as i16);
        h.put_f32(f + ALONG, mul(ticks as f32, f32::from_bits(FIFTEEN)));
        let n = sim_core::fpu::fistp_f32(h.f32_at(f + ALONG));
        h.write_u32(f + LENGTH, n as u32);
        let n = h.read_u32(f + LENGTH);
        s.eax = h.call("item follow bb950", GuestCall::new(addr::WAKE).eax(object).args([1, n])).await.eax;
    }
}

#[cfg(test)]
mod tests;
