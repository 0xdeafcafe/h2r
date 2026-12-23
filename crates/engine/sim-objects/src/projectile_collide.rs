//! The projectile's collision test `fc030` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Projectile tree"), read at its
//! address with `h2 disasm`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `fc030` | `ecx` object, `edi` the position it moves to; stack: record | `al` whether it hit; `ret 4` |
//!
//! The object's centre sweeps along the displacement `to - position`
//! by the sweep `1697c0`. When that misses and the definition's collision
//! radius is at least the smallest sum, and the body has a damage owner
//! player, two
//! more sweeps follow, along the two edges of the swept disc: those through
//! the points the displacement's cross with the world up vector (the
//! fallback vector when it has no length) places one radius to either side.
//! The frame is retail's ([`Frame`]): `0x34` bytes at `ESP - 0x34`, where the
//! sweeps read the vectors they are handed.

use std::future::Future;

use guest_layout::Datum;
use sim_tags::generated::layout::Proj;

use crate::damage::guest::{GuestMem, SMALL};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::projectile_part::ProjectilePart;

/// Bytes of the frame, below the entry's `ESP`.
pub const FRAME_BYTES: u32 = 0x34;
/// The world up vector's pointer.
pub const UP: u32 = 0x0046_87b0;
/// The pointer of the vector used when the cross has no length.
pub const FALLBACK: u32 = 0x0046_87ac;
/// The sweep's flags for the centre line and for an edge.
pub const CENTRE_FLAGS: u32 = 0x2480_000f;
pub const EDGE_FLAGS: u32 = 0x0480_0008;

guest_layout::layout! {
    /// `fc030`'s frame.
    pub struct Frame: 0x34 {
        /// The radius negated.
        NEG_RADIUS neg_radius @ 0x00: f32,
        /// The displacement's cross with the up vector, made unit; then the
        /// second edge's far end.
        SIDE side @ 0x04: [f32; 3],
        /// The second edge's start.
        EDGE_B edge_b @ 0x10: [f32; 3],
        /// The displacement; then the first edge's start.
        STEP step @ 0x1c: [f32; 3],
        /// An edge's displacement.
        EDGE_STEP edge_step @ 0x28: [f32; 3],
    }
}

/// What `fc030` calls.
pub trait CollideHost: GuestMem {
    /// `1697c0 (stack: flags, from, displacement, space, -1, record) -> al`;
    /// it pops its six arguments.
    fn sweep(&mut self, args: [u32; 6]) -> impl Future<Output = bool> + Send;
    /// `30bf0 (eax: vector) -> xmm0`: normalises in place, the length.
    fn normalize(&mut self, vector: u32) -> impl Future<Output = f32> + Send;
}

/// `fc030 (ecx: object, edi: to; stack: record) -> al`; `frame` is the
/// frame's base, `ESP - FRAME_BYTES`.
pub async fn collide<H: CollideHost>(h: &mut H, frame: u32, object: Datum, to: u32, record: u32) -> bool {
    h.enter(frame);
    let body = h.body(object);
    let projectile = kind_part(body);
    let definition = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let pos = ObjectCore::POSITION.at(body);
    let p = |h: &H, i: u32| h.f32_at(pos.wrapping_add(4 * i));
    let t = |h: &H, i: u32| h.f32_at(to.wrapping_add(4 * i));
    let at = |field: guest_layout::Off<[f32; 3]>, k: u32| field.at(frame).wrapping_add(4 * k);
    let step = [t(h, 0) - p(h, 0), t(h, 1) - p(h, 1), t(h, 2) - p(h, 2)];
    h.set_field(frame, Frame::STEP, step);
    // The sweep skips the object the projectile last hit.
    let skip = h.field(projectile, ProjectilePart::HIT_MARKER);
    if h.sweep([CENTRE_FLAGS, pos, Frame::STEP.at(frame), skip, object.raw(), record]).await {
        return true;
    }
    if h.f32_at(SMALL) > h.field(definition, Proj::COLLISION_RADIUS) {
        return false;
    }
    if h.field(body, ObjectCore::DAMAGE_OWNER_PLAYER).0 == u32::MAX {
        return false;
    }

    // The cross of the displacement with the up vector, made a unit.
    let up = h.read_u32(UP);
    let u = [h.f32_at(up), h.f32_at(up.wrapping_add(4)), h.f32_at(up.wrapping_add(8))];
    let (dx, dy, dz) = (t(h, 0) - p(h, 0), t(h, 1) - p(h, 1), t(h, 2) - p(h, 2));
    let cross = [dz * u[1] - u[2] * dy, u[2] * dx - u[0] * dz, u[0] * dy - dx * u[1]];
    h.set_field(frame, Frame::SIDE, cross);
    if h.normalize(Frame::SIDE.at(frame)).await == 0.0 {
        let fallback = h.read_u32(FALLBACK);
        for i in 0..3 {
            let v = h.read_u32(fallback.wrapping_add(4 * i));
            h.write_u32(at(Frame::SIDE, i), v);
        }
    }

    // The two edge points and the far ends of the displacement from each.
    let c = h.field(frame, Frame::SIDE);
    let r = h.field(definition, Proj::COLLISION_RADIUS);
    let skip = h.field(projectile, ProjectilePart::HIT_MARKER);
    let ay = c[1] * r + p(h, 1);
    let nr = 0.0f32 - r;
    let bx = nr * c[0] + p(h, 0);
    h.set_field(frame, Frame::NEG_RADIUS, nr);
    h.put_f32(at(Frame::STEP, 1), ay);
    let ax = c[0] * r + p(h, 0);
    let az = c[2] * r + p(h, 2);
    h.put_f32(at(Frame::STEP, 2), az);
    let tx = c[0] * r + t(h, 0);
    h.put_f32(at(Frame::EDGE_B, 0), bx);
    let ey = (c[1] * r + t(h, 1)) - h.f32_at(at(Frame::STEP, 1));
    let ez = (c[2] * r + t(h, 2)) - h.f32_at(at(Frame::STEP, 2));
    let by = c[1] * nr + p(h, 1);
    h.put_f32(at(Frame::EDGE_B, 1), by);
    let bz = c[2] * nr + p(h, 2);
    h.set_field(frame, Frame::NEG_RADIUS, nr);
    let ndx = nr * c[0] + t(h, 0);
    h.put_f32(at(Frame::SIDE, 0), ndx);
    let ndy = c[1] * nr + t(h, 1);
    let ndz = c[2] * nr + t(h, 2);
    let fx = tx - ax;
    h.put_f32(at(Frame::STEP, 0), ax);
    h.put_f32(at(Frame::EDGE_B, 2), bz);
    h.put_f32(at(Frame::SIDE, 1), ndy);
    h.put_f32(at(Frame::SIDE, 2), ndz);
    h.set_field(frame, Frame::EDGE_STEP, [fx, ey, ez]);
    if h.sweep([EDGE_FLAGS, Frame::STEP.at(frame), Frame::EDGE_STEP.at(frame), skip, u32::MAX, record]).await {
        return true;
    }

    let skip = h.field(projectile, ProjectilePart::HIT_MARKER);
    let (end, start) = (h.field(frame, Frame::SIDE), h.field(frame, Frame::EDGE_B));
    let back = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    h.set_field(frame, Frame::EDGE_STEP, back);
    h.sweep([EDGE_FLAGS, Frame::EDGE_B.at(frame), Frame::EDGE_STEP.at(frame), skip, u32::MAX, record]).await
}

#[cfg(test)]
mod tests;
