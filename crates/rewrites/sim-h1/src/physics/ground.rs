//! `0x82380` (**E**): the ground probe of one mass point.

use h1_contract::physics::phys::MassPoint;

use super::record::{Record, flag};
use super::{ld, st};
use crate::world::World;

/// The plane the probe starts from (`0x1fb658..0x1fb664`, **E**): `z = -256`.
pub const NO_GROUND: [f32; 4] = [0.0, 0.0, 1.0, -256.0];

/// The feature flag `0x82380` tests in the answer of `0x86720` (its byte
/// `+0x28`, the feature header's byte `+8`): set, the surface counts as an
/// object's.
const FOREIGN_FEATURE: u8 = 8;

/// `0x82380` for the point whose record is `r` (its position set): the
/// depth of the point's sphere below [`NO_GROUND`], then, when the feature
/// gather (`0x171f10`, flags `0xc0a0`, radius the point's) finds anything
/// and the feature test (`0x86720`) answers, that surface's plane, depth
/// and material type (`0x80f00`).
///
/// The world holds the structure alone (object contacts are Havok's,
/// docs/rewrites/h1-physics.md, "Collision queries"), so the surface has no
/// owner object: the owner branches of `0x82453` (an object of a type other
/// than 6 is foreign) and the call to `0x940c0` (wake the owner) do not
/// arise.
pub fn probe(r: &mut Record, point: &MassPoint, world: &mut dyn World) {
    r.plane = NO_GROUND;
    r.material = -1;
    let [nx, ny, nz, d] = NO_GROUND.map(ld);
    let p = r.position.map(ld);
    r.depth = st(ld(point.radius) - (((nz * p[2] + ny * p[1]) + nx * p[0]) - d));
    if !world.gather(r.position, point.radius) {
        return;
    }
    let Some(c) = world.test(r.position) else { return };
    let n = c.surface.normal;
    r.plane = [n[0], n[1], n[2], c.surface.d];
    r.depth = c.depth;
    r.material = c.surface.material.map_or(-1, |m| m as i16);
    if c.flags & FOREIGN_FEATURE != 0 {
        r.flags |= flag::FOREIGN;
    } else {
        r.flags &= !flag::FOREIGN;
    }
}
