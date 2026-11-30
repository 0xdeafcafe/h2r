//! The projectile's collision test `fc030` as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Projectile tree"), read at its
//! address with `h2 disasm`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `fc030` | `ecx` object, `edi` the position it moves to; stack: record | `al` whether it hit; `ret 4` |
//!
//! The object's centre sweeps along the displacement `to - position` (`+64`)
//! by the sweep `1697c0`. When that misses and the definition's radius
//! (`+c8`) is at least the smallest sum, and the body's `+c4` is set, two
//! more sweeps follow, along the two edges of the swept disc: those through
//! the points the displacement's cross with the world up vector (the
//! fallback vector when it has no length) places one radius to either side.
//! The frame is retail's: `0x34` bytes at `ESP - 0x34`, where the sweeps
//! read the vectors they are handed.

use std::future::Future;

use guest_layout::Datum;

use crate::damage::guest::{GuestMem, SMALL};

/// Bytes of the frame, below the entry's `ESP`.
pub const FRAME_BYTES: u32 = 0x34;
/// The world up vector's pointer.
pub const UP: u32 = 0x0046_87b0;
/// The pointer of the vector used when the cross has no length.
pub const FALLBACK: u32 = 0x0046_87ac;
/// The sweep's flags for the centre line and for an edge.
pub const CENTRE_FLAGS: u32 = 0x2480_000f;
pub const EDGE_FLAGS: u32 = 0x0480_0008;

/// The body's fields.
pub mod body {
    pub const POSITION: u32 = 0x64;
    pub const MARK: u32 = 0xc4;
    pub const SPACE: u32 = 0x140;
}
/// The definition's radius.
pub const RADIUS: u32 = 0xc8;

/// The frame's slots, from its base `f`.
mod slot {
    pub const NEG_R: u32 = 0x00;
    pub const D: u32 = 0x04;
    pub const B: u32 = 0x10;
    pub const A: u32 = 0x1c;
    pub const EDGE: u32 = 0x28;
}

/// What `fc030` calls.
pub trait CollideHost: GuestMem {
    /// `1697c0 (stack: flags, from, displacement, space, -1, record) -> al`;
    /// it pops its six arguments.
    fn sweep(&mut self, args: [u32; 6]) -> impl Future<Output = bool> + Send;
    /// `30bf0 (eax: vector) -> xmm0`: normalises in place, the length.
    fn normalize(&mut self, vector: u32) -> impl Future<Output = f32> + Send;
}

fn put3<H: GuestMem + ?Sized>(h: &mut H, at: u32, v: [f32; 3]) {
    for (i, c) in v.into_iter().enumerate() {
        h.put_f32(at.wrapping_add(4 * i as u32), c);
    }
}

/// `fc030 (ecx: object, edi: to; stack: record) -> al`; `f` is the frame's
/// base, `ESP - FRAME_BYTES`.
pub async fn collide<H: CollideHost>(h: &mut H, f: u32, object: Datum, to: u32, record: u32) -> bool {
    h.enter(f);
    let body = h.body(object);
    let definition = h.definition(h.read_u32(body));
    let pos = body.wrapping_add(body::POSITION);
    let p = |h: &H, i: u32| h.f32_at(pos.wrapping_add(4 * i));
    let t = |h: &H, i: u32| h.f32_at(to.wrapping_add(4 * i));
    let step = [t(h, 0) - p(h, 0), t(h, 1) - p(h, 1), t(h, 2) - p(h, 2)];
    put3(h, f.wrapping_add(slot::A), step);
    let space = h.read_u32(body.wrapping_add(body::SPACE));
    if h.sweep([CENTRE_FLAGS, pos, f.wrapping_add(slot::A), space, object.raw(), record]).await {
        return true;
    }
    if h.f32_at(SMALL) > h.f32_at(definition.wrapping_add(RADIUS)) {
        return false;
    }
    if h.read_u32(body.wrapping_add(body::MARK)) == u32::MAX {
        return false;
    }

    // The cross of the displacement with the up vector, made a unit.
    let up = h.read_u32(UP);
    let u = [h.f32_at(up), h.f32_at(up.wrapping_add(4)), h.f32_at(up.wrapping_add(8))];
    let (dx, dy, dz) = (t(h, 0) - p(h, 0), t(h, 1) - p(h, 1), t(h, 2) - p(h, 2));
    let cross = [dz * u[1] - u[2] * dy, u[2] * dx - u[0] * dz, u[0] * dy - dx * u[1]];
    put3(h, f.wrapping_add(slot::D), cross);
    if h.normalize(f.wrapping_add(slot::D)).await == 0.0 {
        let fallback = h.read_u32(FALLBACK);
        for i in 0..3 {
            let v = h.read_u32(fallback.wrapping_add(4 * i));
            h.write_u32(f.wrapping_add(slot::D + 4 * i), v);
        }
    }

    // The two edge points and the far ends of the displacement from each.
    let c = [h.f32_at(f.wrapping_add(slot::D)), h.f32_at(f.wrapping_add(slot::D + 4)), h.f32_at(f.wrapping_add(slot::D + 8))];
    let r = h.f32_at(definition.wrapping_add(RADIUS));
    let space = h.read_u32(body.wrapping_add(body::SPACE));
    let ay = c[1] * r + p(h, 1);
    let nr = 0.0f32 - r;
    let bx = nr * c[0] + p(h, 0);
    h.put_f32(f.wrapping_add(slot::NEG_R), nr);
    h.put_f32(f.wrapping_add(slot::A + 4), ay);
    let ax = c[0] * r + p(h, 0);
    let az = c[2] * r + p(h, 2);
    h.put_f32(f.wrapping_add(slot::A + 8), az);
    let tx = c[0] * r + t(h, 0);
    h.put_f32(f.wrapping_add(slot::B), bx);
    let ey = (c[1] * r + t(h, 1)) - h.f32_at(f.wrapping_add(slot::A + 4));
    let ez = (c[2] * r + t(h, 2)) - h.f32_at(f.wrapping_add(slot::A + 8));
    let by = c[1] * nr + p(h, 1);
    h.put_f32(f.wrapping_add(slot::B + 4), by);
    let bz = c[2] * nr + p(h, 2);
    h.put_f32(f.wrapping_add(slot::NEG_R), nr);
    let ndx = nr * c[0] + t(h, 0);
    h.put_f32(f.wrapping_add(slot::D), ndx);
    let ndy = c[1] * nr + t(h, 1);
    let ndz = c[2] * nr + t(h, 2);
    let fx = tx - ax;
    h.put_f32(f.wrapping_add(slot::A), ax);
    h.put_f32(f.wrapping_add(slot::B + 8), bz);
    h.put_f32(f.wrapping_add(slot::D + 4), ndy);
    h.put_f32(f.wrapping_add(slot::D + 8), ndz);
    h.put_f32(f.wrapping_add(slot::EDGE), fx);
    h.put_f32(f.wrapping_add(slot::EDGE + 4), ey);
    h.put_f32(f.wrapping_add(slot::EDGE + 8), ez);
    if h.sweep([EDGE_FLAGS, f.wrapping_add(slot::A), f.wrapping_add(slot::EDGE), space, u32::MAX, record]).await {
        return true;
    }

    let space = h.read_u32(body.wrapping_add(body::SPACE));
    let g = |h: &H, at: u32| h.f32_at(f.wrapping_add(at));
    let back = [g(h, slot::D) - g(h, slot::B), g(h, slot::D + 4) - g(h, slot::B + 4), g(h, slot::D + 8) - g(h, slot::B + 8)];
    put3(h, f.wrapping_add(slot::EDGE), back);
    h.sweep([EDGE_FLAGS, f.wrapping_add(slot::B), f.wrapping_add(slot::EDGE), space, u32::MAX, record]).await
}

#[cfg(test)]
mod tests;
