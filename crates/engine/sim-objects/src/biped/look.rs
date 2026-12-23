//! The biped's look update `de190` (docs/engine/sim-world/sim-world-design.md, slice
//! K3), called by the update for every biped.
//!
//! With a target (the unit's controlling player, body `+13c`) and `10f820`
//! answering false: the first of two markers through
//! `SIM_MARKER_TRANSFORMS` (the second when the first is not found; the
//! buffer keeps what the first left), the vector from the root node's
//! position (`+28..+30` of the node matrices, body `+ [+116]`, the core's
//! `nodes_offset`) to the marker's, the aim clamped by `cba50` (the look
//! limits), `de080` (two basis pairs for the body's `+7c`), and the two dot
//! products with the vector. The first time (`look_primed` clear) they are
//! stored in `look_result` and the flag set; afterwards each component of
//! `look_result` moves toward them by at most the two clamps.

use super::{BipedHost, NONE, core, part, set_part, unit};
use crate::anim_channels::Channel;
use crate::post_pose::node_tree::NodeMatrix;
use crate::unit_slots::Pose;
use crate::{BipedPart, ObjectCore, ObjectRecord, UnitPart};

/// The `imm32`s of `push imm32` at `de1dc` and `de1f6` (marker names).
pub const MARKER_A: u32 = 0x000d_e1dd;
pub const MARKER_B: u32 = 0x000d_e1f7;
/// `.rdata` constants: the step's lower and upper clamps.
pub const K_45E024: u32 = 0x0045_e024;
pub const K_45DC7C: u32 = 0x0045_dc7c;
/// `.rdata` constants of the basis: the length under which a direction is
/// not taken (`45dbdc`) and one (`45dbc0`).
pub const K_45DBDC: u32 = 0x0045_dbdc;
pub const K_45DBC0: u32 = 0x0045_dbc0;
/// The pointer `[468778]` to the pair a basis falls back to.
pub const BASIS_DEFAULT: u32 = 0x0046_8778;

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

/// `10f820 (object: eax) -> al`: the base or second pose channel is playing.
pub fn look_blocked(rec: &ObjectRecord) -> bool {
    let base = i64::from(rec.unit_field(UnitPart::CHANNELS_OFFSET));
    [Pose::BASE, Pose::SECOND].into_iter().any(|entry| {
        let at = base + i64::from(entry.offset);
        let offset = usize::try_from(at)
            .unwrap_or_else(|_| panic!("biped look gate 10f820: the record at body{at:+#x} is outside the body"));
        Channel(offset).plays(rec)
    })
}

/// `de080`'s length of an `(x, y)`: `fsqrt` of the x87 sum of squares (53-bit
/// precision: `f64`), stored as an `f32`, and whether the unstored value is
/// under `small` (`ja`: false for a not-a-number).
fn length(x: f32, y: f32, small: f32) -> (f32, bool) {
    let s = (f64::from(x) * f64::from(x) + f64::from(y) * f64::from(y)).sqrt();
    (s as f32, f64::from(small) > s.abs())
}

/// `de080 (node: esi, aim: edx, A: ecx, B: edi)`: the first two words of
/// `A`, a unit vector in the plane, and of `B`, its quarter turn.
///
/// `A` is the aim's `x, y` over their length. A length under `[45dbdc]`
/// (or exactly zero) takes the node's `x, y` instead (`node`, negated as
/// `0 - v` when the aim's `z` is above zero) over their length, and when
/// that is also short the pair `[[468778]]`. `B` is `(0 - A.y, A.x)`.
pub fn basis(aim: [f32; 3], node: [f32; 2], fallback: [u32; 2], small: f32, one: f32) -> ([u32; 2], [u32; 2]) {
    let mut a = [aim[0], aim[1]];
    let (len, short) = length(a[0], a[1], small);
    let mut taken = false;
    if !short {
        let r = one / len;
        a = [a[0] * r, a[1] * r];
        // `jp` after `ucomiss len, 0`: taken unless the length is zero.
        taken = len != 0.0;
    }
    let mut out = a.map(f32::to_bits);
    if !taken {
        let mut n = node;
        if aim[2] > 0.0 {
            n = [0.0 - n[0], 0.0 - n[1]];
        }
        let (len, short) = length(n[0], n[1], small);
        if short {
            out = fallback;
        } else {
            let r = one / len;
            out = [n[0] * r, n[1] * r].map(f32::to_bits);
            if len == 0.0 {
                out = fallback;
            }
        }
    }
    let [x, y] = out.map(f32::from_bits);
    (out, [(0.0 - y).to_bits(), x.to_bits()])
}

/// `de190 (object: eax)`.
pub async fn look_update<H: BipedHost>(host: &mut H, object: u32) {
    if unit(host, object, UnitPart::PLAYER).raw() == NONE {
        return;
    }
    if look_blocked(host.rec(object)) {
        return;
    }
    let body = host.body_addr(object);
    // The node matrices' offset in the body, and their address in the guest.
    let nodes = i64::from(core(host, object, ObjectCore::NODES_OFFSET));
    let matrices = body.wrapping_add(nodes as i32 as u32);
    let name = host.read32(MARKER_A);
    let (found, mut position) = host.look_marker(object, body, matrices, name, [0; 3]).await;
    if !found {
        let name = host.read32(MARKER_B);
        position = host.look_marker(object, body, matrices, name, position).await.1;
    }
    let root = {
        let r = host.rec(object);
        let translation = nodes + i64::from(NodeMatrix::TRANSLATION.offset);
        let at = |i: i64| {
            usize::try_from(translation + 4 * i)
                .ok()
                .filter(|at| at + 4 <= r.body.len())
                .unwrap_or_else(|| panic!("biped look: the node matrices read body{:+#x}, outside the body", translation + 4 * i))
        };
        [0, 1, 2].map(|i| f32::from_bits(r.body_u32(at(i))))
    };
    let to = |i: usize| f32::from_bits(position[i]) - root[i];
    let (vx, vy, vz) = (to(0), to(1), to(2));
    let aim = unit(host, object, UnitPart::AIM).map(f32::to_bits);
    let aim = host.look_clamp(object, aim).await;
    let node = core(host, object, ObjectCore::UP);
    let default = host.read32(BASIS_DEFAULT);
    let fallback = [host.read32(default), host.read32(default.wrapping_add(4))];
    let (small, one) = (f(host, K_45DBDC), f(host, K_45DBC0));
    let aim = aim.map(f32::from_bits);
    let (a, b) = basis(aim, [node[0], node[1]], fallback, small, one);
    let [ax, ay] = a.map(f32::from_bits);
    let [bx, by] = b.map(f32::from_bits);
    let result = [ay * vy + ax * vx, by * vy + bx * vx, vz];
    if part(host, object, BipedPart::LOOK_PRIMED) == 0 {
        set_part(host, object, BipedPart::LOOK_RESULT, result.map(f32::to_bits));
        set_part(host, object, BipedPart::LOOK_PRIMED, 1);
        return;
    }
    let (lo, hi) = (f(host, K_45E024), f(host, K_45DC7C));
    let current = part(host, object, BipedPart::LOOK_RESULT);
    let next = std::array::from_fn(|i| {
        let current = f32::from_bits(current[i]);
        let step = clamp(result[i] - current, lo, hi);
        (current + step).to_bits()
    });
    set_part(host, object, BipedPart::LOOK_RESULT, next);
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Fake, block_on};
    use super::*;
    use crate::biped::set_core;

    /// A biped with a target whose node matrices are at body `+200`, the
    /// root at (1, 2, 3); the fake's callouts answer zeros.
    fn world() -> (Fake, u32) {
        let mut f = Fake::default();
        let o = f.biped();
        crate::biped::set_unit(&mut f, o, UnitPart::PLAYER, guest_layout::Datum(5));
        set_core(&mut f, o, ObjectCore::NODES_OFFSET, 0x200);
        for (i, v) in [1.0f32, 2.0, 3.0].into_iter().enumerate() {
            f.rec_mut(o).set_body_u32(0x200 + 0x28 + 4 * i, v.to_bits());
        }
        f.put(K_45E024, (-1.0f32).to_bits());
        f.put(K_45DC7C, 1.0f32.to_bits());
        f.put(K_45DBDC, 0.001f32.to_bits());
        f.put(K_45DBC0, 1.0f32.to_bits());
        (f, o)
    }

    #[test]
    fn no_target_does_nothing() {
        let (mut f, o) = world();
        crate::biped::set_unit(&mut f, o, UnitPart::PLAYER, guest_layout::Datum::NONE);
        block_on(look_update(&mut f, o));
        assert!(f.log.is_empty());
        assert_eq!(part(&f, o, BipedPart::LOOK_PRIMED), 0);
    }

    #[test]
    fn the_first_look_primes_the_result_and_later_ones_step_toward_it() {
        let (mut f, o) = world();
        block_on(look_update(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::LOOK_PRIMED), 1);
        // The fake's marker is the origin, its basis zero: the first two
        // components are 0, the third is the marker's z less the root's, so
        // (0 - 3) here as the fake leaves the position zero.
        assert_eq!(part(&f, o, BipedPart::LOOK_RESULT).map(f32::from_bits), [0.0, 0.0, -3.0]);
        // The result moves by at most the clamps: the same target again is
        // no step.
        block_on(look_update(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::LOOK_RESULT).map(f32::from_bits), [0.0, 0.0, -3.0]);
        // A far result is limited to the step's bounds.
        set_part(&mut f, o, BipedPart::LOOK_RESULT, [0.0f32, 0.0, 10.0].map(f32::to_bits));
        block_on(look_update(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::LOOK_RESULT).map(f32::from_bits), [0.0, 0.0, 9.0]);
    }

    #[test]
    fn the_basis_is_the_aim_unit_and_its_quarter_turn() {
        let (a, b) = basis([3.0, 4.0, 0.0], [9.0, 9.0], [0, 0], 0.001, 1.0);
        assert_eq!(a.map(f32::from_bits), [0.6, 0.8]);
        assert_eq!(b.map(f32::from_bits), [-0.8, 0.6]);
    }

    #[test]
    fn a_short_aim_takes_the_node_flipped_above_the_horizon_and_then_the_fallback() {
        let fallback = [1.0f32.to_bits(), 0.0f32.to_bits()];
        let (a, _) = basis([0.0, 0.0, 1.0], [0.0, 2.0], fallback, 0.001, 1.0);
        assert_eq!(a.map(f32::from_bits), [-0.0, -1.0]);
        let (a, b) = basis([0.0, 0.0, 0.0], [0.0, 2.0], fallback, 0.001, 1.0);
        assert_eq!(a.map(f32::from_bits), [0.0, 1.0]);
        assert_eq!(b.map(f32::from_bits), [-1.0, 0.0]);
        let (a, _) = basis([0.0; 3], [0.0, 0.0], fallback, 0.001, 1.0);
        assert_eq!(a, fallback);
    }

    #[test]
    fn the_step_clamp_keeps_a_not_a_number() {
        assert_eq!(clamp(-5.0, -1.0, 1.0), -1.0);
        assert_eq!(clamp(5.0, -1.0, 1.0), 1.0);
        assert!(clamp(f32::NAN, -1.0, 1.0).is_nan());
    }
}
