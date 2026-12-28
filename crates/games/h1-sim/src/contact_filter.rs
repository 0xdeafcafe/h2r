//! Halo 1's vehicles against the structure (docs/games/h1/physics.md,
//! "Havok interplay"): the Halo 1 step owns a vehicle's contact with the
//! level (stage 3). The listener ([`sim_havok::halo::contact_filter`])
//! refuses that contact only while the step drives a vehicle with a
//! `phys`. A fixed seat with no `phys` keeps host collision. It asks what
//! the vehicle update asks: whether the match's physics is Halo 1's
//! ([`movement::physics`]), and the `h1mv` entry the vehicle's definition
//! names (native or made). Two such vehicles with positive `phys` radii
//! also pass each other ([`single`]).
//!
//! Without this the body, which has no gravity of its own (factor 0) and
//! is carried by the step's velocities, is solved against the structure's
//! triangles at a landing: the step's pose, a tick ahead of the host's, is
//! inside the surface, and the contact's impulse kicks the body away from
//! the pose the step placed (`h1_sim::reconcile::reconcile` then adopts the
//! kicked pose).

use std::sync::Arc;

use h1_contract::physics::{entry, phys};
use sim_havok::halo::contact_filter::{self, Body, ContactFilter, tag_data};
use sim_havok::mem::Journal;
use sim_objects::movement::{self, MovementModel};

/// The object type byte of a vehicle (the object header's `+3`).
pub const VEHICLE: u8 = 1;

/// The branch of `0x84d40` a vehicle takes, from the same `phys` word
/// as [`crate::physics::entry::entry`]. Only a positive radius selects
/// `0x824b0`. An absent or unreadable entry leaves the contact to Havok.
fn single(j: &Journal, definition: u32) -> Option<bool> {
    let def = tag_data(j, definition, *b"vehi")?;
    let id = crate::lookup::named(
        j.get(def.checked_add(entry::MARK_AT as u32)?)?,
        j.get(def.checked_add(entry::ID_AT as u32)?)?,
    )?;
    let root = tag_data(j, id, entry::GROUP)?;
    let part = root.checked_add(entry::PARTS[0] as u32)?;
    // Vehicle kind 0 at +0, version at +2.
    if j.get(root)? != u32::from(entry::VERSION) << 16 || j.get(part)? < phys::ROOT_LEN as u32 {
        return None;
    }
    let data = j.get(part.checked_add(4)?).filter(|&at| at != 0)?;
    let radius = f32::from_bits(j.get(data.checked_add(phys::RADIUS as u32)?)?);
    Some(radius > 0.0)
}

/// Rejects contacts the Halo 1 step owns or excludes.
pub struct Halo1Vehicles;

impl Halo1Vehicles {
    /// The match's physics decides for every vehicle; whether a definition
    /// names an entry is [`single`]'s read, as the step's claim.
    fn rejects_by(a: Body, b: Body, physics: MovementModel, j: &Journal) -> bool {
        if physics != MovementModel::Halo1 {
            return false;
        }
        match (a, b) {
            (Body::Structure, Body::Object { kind: VEHICLE, definition, .. })
            | (Body::Object { kind: VEHICLE, definition, .. }, Body::Structure) => {
                // Both branches of 0x84d40 own the structure. With no
                // phys the vehicle update skips that call altogether.
                single(j, definition).is_some()
            }
            // Neither side calls 0x84c00. A staged vehicle can pair with a
            // single-routine one from its side (0x84ce0..0x84cf7).
            (Body::Object { kind: VEHICLE, definition: x, .. }, Body::Object { kind: VEHICLE, definition: y, .. }) => {
                single(j, x) == Some(true) && (x == y || single(j, y) == Some(true))
            }
            _ => false,
        }
    }
}

impl ContactFilter for Halo1Vehicles {
    fn gravity_factor(&self, body: Body) -> Option<f32> {
        // Units carry their step's velocities. Only loose bodies take
        // their acceleration from Havok's gravity vector.
        let Body::Object { kind, .. } = body else { return None };
        if kind <= VEHICLE || movement::physics() != MovementModel::Halo1 {
            return None;
        }
        let factor = sim_objects::gravity::factor();
        (factor != 1.0).then_some(factor)
    }

    fn name(&self) -> &'static str {
        "halo1-vehicles"
    }

    fn rejects(&self, a: Body, b: Body, j: &Journal) -> bool {
        Self::rejects_by(a, b, movement::physics(), j)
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
    use sim_havok::mem::Words;

    use MovementModel::{Halo1, Halo2, Halo3};

    #[derive(Default)]
    struct Tags(std::collections::BTreeMap<u32, u32>);

    impl Words for Tags {
        fn get(&self, addr: u32) -> Option<u32> {
            self.0.get(&addr).copied()
        }
    }

    fn refuses(a: Body, b: Body) -> bool {
        Halo1Vehicles::rejects_by(a, b, Halo1, &Journal::new(&Tags::default()))
    }

    fn object(kind: u8, definition: u32) -> Body {
        Body::Object { kind, definition, address: 0x9000 }
    }

    const H1: u32 = 0x8000_0001;
    const H2: u32 = 0x0000_0002;

    #[test]
    fn only_a_vehicle_with_physics_takes_structure_contacts_from_havok() {
        let a = object(VEHICLE, H1);
        let tags = vehicle_tags();
        let mut j = Journal::new(&tags);
        let pair = |x, y, j: &Journal| Halo1Vehicles::rejects_by(x, y, Halo1, j);
        for radius in [1.0f32, -1.0] {
            j.put(0x5000, radius.to_bits()).unwrap();
            assert!(pair(Body::Structure, a, &j) && pair(a, Body::Structure, &j));
        }
        // a10's cryotube has a valid entry, but no phys part.
        j.put(0x4004, 0).unwrap();
        j.put(0x4008, 0).unwrap();
        assert!(!pair(Body::Structure, a, &j) && !pair(a, Body::Structure, &j));
        assert!(!refuses(Body::Structure, a), "no entry");
    }

    #[test]
    fn an_unmarked_vehicle_against_objects_is_havoks() {
        assert!(!refuses(object(VEHICLE, H1), object(VEHICLE, H1)));
        assert!(!refuses(object(VEHICLE, H1), object(0, H1)), "a biped");
        assert!(!refuses(object(VEHICLE, H1), object(0xb, H1)), "a crate");
    }

    #[test]
    fn the_matchs_physics_alone_decides_who_owns_a_vehicles_structure_contacts() {
        let tags = vehicle_tags();
        let mut j = Journal::new(&tags);
        let a = object(VEHICLE, H1);
        // Recorded control, a scripted hover and a complete Halo 2 body (a
        // refit warthog's four friction points and phantom spheres) change
        // nothing.
        for (at, word) in [(0x31f0, 1), (0x31b8, 1), (0x32e8, 0), (0x32f0, 4), (0x32f8, 1), (0x32fc, 0xb000)] {
            j.put(at, word).unwrap();
        }
        for (at, word) in [(0xb038, 1), (0xb03c, 3), (0xb06c, 4)] {
            j.put(at, word).unwrap();
        }
        for (flags, state) in [(0, 0), (1 << 22, 0), (0, 4), (1 << 23, 2)] {
            j.put(0x9000 + 0x134, flags).unwrap();
            j.put(0x9000 + 0x348, state).unwrap();
            for (physics, owned) in [(Halo1, true), (Halo2, false), (Halo3, false)] {
                let got = Halo1Vehicles::rejects_by(a, Body::Structure, physics, &j);
                assert_eq!(got, owned, "{physics} flags {flags:#x} state {state}");
            }
        }
    }

    const OTHER: u32 = 0x8000_0002;

    /// Two definitions, each with its own h1mv and phys.
    fn vehicle_tags() -> Tags {
        let mut tags = Tags::default();
        tags.0.extend([(0x0054_7f00, 0x1000), (0x1018, 5), (0x004e_3b44, 0x2000)]);
        for (id, def, root, data) in [(H1, 0x3000, 0x4000, 0x5000), (OTHER, 0x6000, 0x7000, 0x8000)] {
            let row = 0x2000 + (id & 0xffff) * 16;
            tags.0.extend([
                (row, u32::from_be_bytes(*b"vehi")),
                (row + 4, id),
                (row + 8, def),
                (def + 0xa4, entry::MARK),
                (def + 0xa8, id + 2),
                (row + 32, u32::from_be_bytes(entry::GROUP)),
                (row + 36, id + 2),
                (row + 40, root),
                (root, u32::from(entry::VERSION) << 16),
                (root + 4, phys::ROOT_LEN as u32),
                (root + 8, data),
                (data, 1.0f32.to_bits()),
            ]);
        }
        tags
    }

    #[test]
    fn only_two_single_routine_vehicles_pass_through_each_other() {
        // Both planes in the b30 insertion share a definition.
        let tags = vehicle_tags();
        let a = object(VEHICLE, H1);
        let b = object(VEHICLE, OTHER);
        let pair = |x, y, j: &Journal| Halo1Vehicles::rejects_by(x, y, Halo1, j);
        let mut j = Journal::new(&tags);
        assert!(pair(a, a, &j));
        assert!(pair(a, b, &j) && pair(b, a, &j));
        assert!(!pair(a, object(0, OTHER), &j));
        for physics in [Halo2, Halo3] {
            assert!(!Halo1Vehicles::rejects_by(a, b, physics, &j), "{physics}: Havok's");
        }

        // The journal's writes take precedence over the map's original
        // words. A staged vehicle can still collide with a plane.
        for radius in [0.0f32, -1.0, f32::NAN] {
            j.put(0x8000, radius.to_bits()).unwrap();
            assert!(!pair(a, b, &j) && !pair(b, a, &j));
        }
        j.put(0x8000, 1.0f32.to_bits()).unwrap();
        j.put(0x6000 + 0xa8, OTHER + 2 + 0x10000).unwrap();
        assert!(!pair(a, b, &j), "a stale entry datum");
    }

    #[test]
    fn other_objects_against_the_structure_are_not_refused() {
        assert!(!refuses(Body::Structure, object(0xb, H1)), "a crate");
        assert!(!refuses(Body::Structure, object(0, H1)), "a biped");
        assert!(!refuses(Body::Structure, object(VEHICLE, H2)), "a Halo 2 vehicle");
    }

    #[test]
    fn a_vehicle_naming_no_entry_is_havoks_against_the_structure() {
        // No format table installed and no tags: no entry, whatever the physics.
        let tags = Tags::default();
        let j = Journal::new(&tags);
        assert!(!Halo1Vehicles.rejects(Body::Structure, object(VEHICLE, 0xe000_0001), &j));
        assert!(!Halo1Vehicles.rejects(object(VEHICLE, 0xe000_0001), Body::Structure, &j));
    }

    #[test]
    fn two_objects_and_two_structures_are_havoks() {
        assert!(!refuses(object(VEHICLE, 1), object(VEHICLE, 2)));
        assert!(!refuses(Body::Structure, Body::Structure));
    }

    #[test]
    fn the_filter_names_itself_once_in_the_registry() {
        register();
        register();
        assert_eq!(Halo1Vehicles.name(), "halo1-vehicles");
    }
}
