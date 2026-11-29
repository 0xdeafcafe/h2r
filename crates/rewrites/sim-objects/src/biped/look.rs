//! The biped's look update `de190` (docs/engine/sim-world-design.md, slice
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
use crate::{BipedPart, ObjectCore, ObjectRecord, UnitPart};
use guest_layout::Off;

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

/// `10f820 (object: eax) -> al`: whether the look is held. The body's word
/// `+33e` (signed) is the offset of a record from the body; the record
/// holds two entries, at `+9c` and at `+bc`, each a link (dword), an index
/// (word, at `+6`), flags (byte, `+12`) and a state (byte, `+11`). An entry
/// is free when its link is not none, its index is not `0xffff`, bit 0 of
/// its flags is set and none of bits 0 and 3 of its state is. The look is
/// held when the first entry is free or, failing that, the second is. The
/// answer is `al`.
pub fn look_blocked(rec: &ObjectRecord) -> bool {
    let base = i64::from(rec.field(Off::<i16>::new(0x33e)));
    let at = |off: i64| {
        u32::try_from(base + off)
            .unwrap_or_else(|_| panic!("biped look gate 10f820: the record at body{:+#x} is outside the body", base + off))
    };
    let free = |entry: i64| {
        rec.field(Off::<u32>::new(at(entry))) != NONE
            && rec.field(Off::<u16>::new(at(entry + 6))) != 0xffff
            && rec.field(Off::<u8>::new(at(entry + 0x12))) & 1 != 0
            && rec.field(Off::<u8>::new(at(entry + 0x11))) & 9 == 0
    };
    free(0x9c) || free(0xbc)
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
        let at = |i: i64| {
            usize::try_from(nodes + 0x28 + 4 * i)
                .ok()
                .filter(|at| at + 4 <= r.body.len())
                .unwrap_or_else(|| panic!("biped look: the node matrices read body{:+#x}, outside the body", nodes + 0x28 + 4 * i))
        };
        [0, 1, 2].map(|i| f32::from_bits(r.body_u32(at(i))))
    };
    let to = |i: usize| f32::from_bits(position[i]) - root[i];
    let (vx, vy, vz) = (to(0), to(1), to(2));
    let aim = unit(host, object, UnitPart::AIM).map(f32::to_bits);
    let aim = host.look_clamp(object, aim).await;
    let (a, b) = host.look_basis(body.wrapping_add(ObjectCore::UP.offset), aim).await;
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
    fn the_step_clamp_keeps_a_not_a_number() {
        assert_eq!(clamp(-5.0, -1.0, 1.0), -1.0);
        assert_eq!(clamp(5.0, -1.0, 1.0), 1.0);
        assert!(clamp(f32::NAN, -1.0, 1.0).is_nan());
    }
}
