//! The biped's look update `de190` (docs/engine/sim-world-design.md, slice
//! K3), called by the update for every biped.
//!
//! With a target (body `+13c`) and `10f820` answering false: the first of
//! two markers through `SIM_MARKER_TRANSFORMS` (the second when the first is
//! not found; the buffer keeps what the first left), the vector from the
//! root node's position (`+28..+30` of the node matrices, body `+ [+116]`)
//! to the marker's, the aim (body `+168`) clamped by `cba50` (the look
//! limits), `de080` (two basis pairs for the body's `+7c`), and the two dot
//! products with the vector. The first time (body `+3c8` clear) they are
//! stored at body `+3cc..3d4` and `+3c8` set; afterwards each component of
//! `+3cc..3d4` moves toward them by at most the two clamps.

use super::{BipedHost, NONE};

/// The `imm32`s of `push imm32` at `de1dc` and `de1f6` (marker names).
pub const MARKER_A: u32 = 0x000d_e1dd;
pub const MARKER_B: u32 = 0x000d_e1f7;
/// `.rdata` constants: the step's lower and upper clamps.
pub const K_45E024: u32 = 0x0045_e024;
pub const K_45DC7C: u32 = 0x0045_dc7c;

fn f(host: &impl BipedHost, addr: u32) -> f32 {
    f32::from_bits(host.read32(addr))
}

/// The step `d` limited to `lo..hi` as retail's two `comiss`: a value below
/// `lo` becomes `lo`, one above `hi` becomes `hi`, anything else (a NaN
/// too) stays.
fn clamp(d: f32, lo: f32, hi: f32) -> f32 {
    if lo > d {
        lo
    } else if d > hi {
        hi
    } else {
        d
    }
}

/// `de190 (object: eax)`.
pub async fn look_update<H: BipedHost>(host: &mut H, object: u32) {
    let body = host.body(object);
    if host.read32(body.wrapping_add(0x13c)) == NONE {
        return;
    }
    if host.look_blocked(object).await {
        return;
    }
    let matrices = body.wrapping_add(host.read16(body.wrapping_add(0x116)) as i16 as i32 as u32);
    let name = host.read32(MARKER_A);
    let (found, mut position) = host.look_marker(object, body, matrices, name, [0; 3]).await;
    if !found {
        let name = host.read32(MARKER_B);
        position = host.look_marker(object, body, matrices, name, position).await.1;
    }
    let to = |i: u32| f32::from_bits(position[i as usize]) - f(host, matrices.wrapping_add(0x28 + 4 * i));
    let (vx, vy, vz) = (to(0), to(1), to(2));
    let aim = [0, 4, 8].map(|i| host.read32(body.wrapping_add(0x168 + i)));
    let aim = host.look_clamp(object, aim).await;
    let (a, b) = host.look_basis(body.wrapping_add(0x7c), aim).await;
    let [ax, ay] = a.map(f32::from_bits);
    let [bx, by] = b.map(f32::from_bits);
    let result = [ay * vy + ax * vx, by * vy + bx * vx, vz];
    let at = body.wrapping_add(0x3cc);
    if host.read8(body.wrapping_add(0x3c8)) == 0 {
        for (i, v) in result.into_iter().enumerate() {
            host.write32(at.wrapping_add(4 * i as u32), v.to_bits());
        }
        host.write8(body.wrapping_add(0x3c8), 1);
        return;
    }
    let (lo, hi) = (f(host, K_45E024), f(host, K_45DC7C));
    for (i, v) in result.into_iter().enumerate() {
        let slot = at.wrapping_add(4 * i as u32);
        let current = f(host, slot);
        let step = clamp(v - current, lo, hi);
        host.write32(slot, (current + step).to_bits());
    }
}
