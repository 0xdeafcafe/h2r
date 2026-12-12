//! Halo 1's vehicles against the structure (docs/games/h1/physics.md,
//! "Havok interplay"): the Halo 1 step owns a vehicle's contact with the
//! level (stage 3), so a Havok contact between a converted Halo 1 vehicle's
//! body and a body with no owner (the level's structure in the fixed
//! island) is rejected by the contact listener's seam
//! ([`sim_havok::halo::contact_filter`]). A vehicle's contacts with
//! vehicles, crates, scenery and bipeds stay Havok's, and so does a Halo 2
//! vehicle's against the structure.
//!
//! Without this the body, which has no gravity of its own (factor 0) and
//! is carried by the step's velocities, is solved against the structure's
//! triangles at a landing: the step's pose, a tick ahead of the host's, is
//! inside the surface, and the contact's impulse kicks the body away from
//! the pose the step placed (`h1_sim::reconcile::reconcile` then adopts the
//! kicked pose).

use std::sync::Arc;

use sim_havok::halo::contact_filter::{self, Body, ContactFilter};
use sim_tags::formats::{self, TagFormat};

/// The object type byte of a vehicle (the object header's `+3`).
pub const VEHICLE: u8 = 1;

/// Rejects the structure's contacts with Halo 1 vehicles.
pub struct Halo1Vehicles;

impl Halo1Vehicles {
    /// The refusal with `format` the format of a tag by its datum.
    fn rejects_by(a: Body, b: Body, format: impl Fn(u32) -> TagFormat) -> bool {
        let halo1_vehicle =
            |x: Body| matches!(x, Body::Object { kind: VEHICLE, definition } if format(definition) == TagFormat::Halo1);
        match (a, b) {
            (Body::Structure, other) | (other, Body::Structure) => halo1_vehicle(other),
            _ => false,
        }
    }
}

impl ContactFilter for Halo1Vehicles {
    fn name(&self) -> &'static str {
        "halo1-vehicles"
    }

    fn rejects(&self, a: Body, b: Body) -> bool {
        Self::rejects_by(a, b, formats::of)
    }
}

/// Registers [`Halo1Vehicles`] in the contact filter registry (the
/// composition root, through [`crate::register`]).
pub fn register() {
    contact_filter::register(Arc::new(Halo1Vehicles));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(kind: u8, definition: u32) -> Body {
        Body::Object { kind, definition }
    }

    /// Halo 1 tags are the ones with the datum's high bit set.
    fn format(datum: u32) -> TagFormat {
        if datum & 0x8000_0000 != 0 { TagFormat::Halo1 } else { TagFormat::Halo2 }
    }

    const H1: u32 = 0x8000_0001;
    const H2: u32 = 0x0000_0002;

    #[test]
    fn a_halo_1_vehicle_against_the_structure_is_the_steps_in_either_order() {
        assert!(Halo1Vehicles::rejects_by(Body::Structure, object(VEHICLE, H1), format));
        assert!(Halo1Vehicles::rejects_by(object(VEHICLE, H1), Body::Structure, format));
    }

    #[test]
    fn a_halo_1_vehicle_against_objects_is_havoks() {
        assert!(!Halo1Vehicles::rejects_by(object(VEHICLE, H1), object(VEHICLE, H1), format));
        assert!(!Halo1Vehicles::rejects_by(object(VEHICLE, H1), object(0, H1), format), "a biped");
        assert!(!Halo1Vehicles::rejects_by(object(VEHICLE, H1), object(0xb, H1), format), "a crate");
    }

    #[test]
    fn other_objects_against_the_structure_are_not_refused() {
        assert!(!Halo1Vehicles::rejects_by(Body::Structure, object(0xb, H1), format), "a crate");
        assert!(!Halo1Vehicles::rejects_by(Body::Structure, object(0, H1), format), "a biped");
        assert!(!Halo1Vehicles::rejects_by(Body::Structure, object(VEHICLE, H2), format), "a Halo 2 vehicle");
    }

    #[test]
    fn a_vehicle_of_a_halo_2_tag_is_havoks_against_the_structure() {
        // No format table installed: every tag is Halo 2's.
        assert!(!Halo1Vehicles.rejects(Body::Structure, object(VEHICLE, 0xe000_0001)));
        assert!(!Halo1Vehicles.rejects(object(VEHICLE, 0xe000_0001), Body::Structure));
    }

    #[test]
    fn two_objects_and_two_structures_are_havoks() {
        assert!(!Halo1Vehicles.rejects(object(VEHICLE, 1), object(VEHICLE, 2)));
        assert!(!Halo1Vehicles.rejects(Body::Structure, Body::Structure));
    }

    #[test]
    fn the_filter_names_itself_once_in_the_registry() {
        register();
        register();
        assert_eq!(Halo1Vehicles.name(), "halo1-vehicles");
    }
}
