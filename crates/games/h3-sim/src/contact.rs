//! Halo 3's ground rule over the contacts of a move (docs/games/h3/bipeds.md,
//! "Collision"; docs/games/h3/notes/2026-12-06-h3-bipeds-collision.md): the
//! contact choice of `ground_from_contacts` (`0x820e7498`) and the
//! ground-mode transitions that read its answer (`0x82385508`).
//!
//! `0x820e7498` walks the contact points of the biped's rigid bodies
//! (`0x820e7880` steps, `0x820e7990` tests the end; a point whose flag
//! bit 1 is set is skipped) and keeps the one that is below the feet and
//! most aligned with the input's reference vector, provided it is within
//! 30° of it. Single precision, one rounding per operation, the dot
//! product fused where the XEX fuses it (decision 4a).
#![allow(clippy::disallowed_methods, reason = "the XEX fuses; decision 4a")]

use sim_objects::steps::{Contact, Contacts, Motion};

/// A contact is ground only when its normal's dot with the reference is
/// above this (`0x82022160`, `0x3f5db3d7`: cos 30°).
pub const MIN_ALIGNMENT: f32 = f32::from_bits(0x3f5d_b3d7);
/// The contact must be this far below the top of the bottom sphere
/// (`0x8203aa78`, `0x3a83126f`: 0.001).
pub const BELOW_MARGIN: f32 = f32::from_bits(0x3a83_126f);
/// The best alignment before a contact is chosen (`0x82022024`,
/// `0xff7fffff`: `-f32::MAX`).
pub const NO_ALIGNMENT: f32 = f32::from_bits(0xff7f_ffff);

/// The alignment of a contact's normal with the reference
/// (`0x820e75e0..0x820e75f4`): `fmuls` z, then `fmadds` y, then `fmadds` x.
pub fn alignment(reference: [f32; 3], normal: [f32; 3]) -> f32 {
    reference[0].mul_add(normal[0], reference[1].mul_add(normal[1], reference[2] * normal[2]))
}

/// The height below which a contact point is under the feet
/// (`0x820e74e0..0x820e754c`): the physics definition's radius (the `bipd`
/// `radius`, `+0x398`) added to the origin height (`fadds`), less
/// [`BELOW_MARGIN`] (`fsubs`).
pub fn feet_limit(radius: f32, origin_z: f32) -> f32 {
    (radius + origin_z) - BELOW_MARGIN
}

/// The contact `0x820e7498` takes for the ground, as an index into
/// `contacts.points`: of the points not skipped and below
/// [`feet_limit`], the first with the greatest alignment, and one that is
/// above [`MIN_ALIGNMENT`]. A compare against NaN is false, so a NaN height
/// or alignment never chooses.
pub fn ground_contact(radius: f32, contacts: &Contacts) -> Option<usize> {
    let limit = feet_limit(radius, contacts.origin_z);
    let mut best = NO_ALIGNMENT;
    let mut found = None;
    for (i, c) in contacts.points.iter().enumerate() {
        if c.ignored || !(c.height < limit) {
            continue;
        }
        let a = alignment(contacts.reference, c.normal);
        if a > MIN_ALIGNMENT && a > best {
            best = a;
            found = Some(i);
        }
    }
    found
}

/// The chosen contact's normal.
pub fn ground_normal(radius: f32, contacts: &Contacts) -> Option<[f32; 3]> {
    ground_contact(radius, contacts).map(|i| contacts.points[i].normal)
}

/// Constrain the host's swept move to the level floor the foot probe saw.
/// The motor presses into it every tick. A sweep that hits a nearby edge
/// first can miss that floor, and a sweep starting inside it only stops
/// further descent. Recover any overlap at most one ground acceleration
/// increment per tick, so the correction cannot turn into a launch.
///
/// On a slope the point on the lower sphere can be above the origin even
/// without overlap. Leave those contacts and moving platforms to the slide.
pub(crate) fn fit_floor(m: &mut Motion, radius: f32, contacts: &Contacts) {
    use crate::ground::{ACCELERATION, DT};

    if m.fixed_velocity || m.ground_velocity != [0.0; 3] || m.ground_normal.is_none() {
        return;
    }
    let Some(i) = ground_contact(radius, contacts) else { return };
    let floor = contacts.points[i];
    if floor.normal[2] < 1.0 - f32::EPSILON {
        return;
    }
    let to_floor = (floor.height - contacts.origin_z) / DT;
    m.velocity[2] = m.velocity[2].max(to_floor.min(ACCELERATION * DT));
}

/// A contact for a test or a host that builds one.
pub fn point(height: f32, normal: [f32; 3]) -> Contact {
    Contact { height, normal, ignored: false }
}
