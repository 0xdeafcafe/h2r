//! Halo 1's vehicles against the structure (docs/games/h1/physics.md,
//! "Havok interplay"): the Halo 1 step owns a vehicle's contact with the
//! level (stage 3). The listener ([`sim_havok::halo::contact_filter`])
//! refuses that contact only while the step drives a vehicle with a
//! `phys`. A fixed seat with no `phys` keeps host collision. The match
//! uses the same movement selection as the vehicle update: the vehicle's
//! game (`MovementSteps::vehicle_model`, Halo 1's format pinned unless its
//! definition carries a complete Halo 2 body), and the
//! `h1mv` entry its definition names (native or made). Two such vehicles
//! with positive `phys` radii also pass each other ([`single`]).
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
use sim_objects::{UnitPart, VehiclePart, unit_part, vehicle};
use sim_tags::formats::{self, TagFormat};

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

/// Whether the vehicle definition `definition` carries a complete Halo 2
/// body, as the vehicle update reads it
/// ([`sim_objects::vehicle_body::Halo2Body::complete`]): such a vehicle is
/// not pinned. An unreadable definition has none.
fn halo2_body(j: &Journal, definition: u32) -> bool {
    tag_data(j, definition, *b"vehi")
        .and_then(|def| sim_objects::vehicle_body::Halo2Body::read(|a| j.get(a), def))
        .is_some_and(|b| b.complete())
}

/// Read the same two fields as [`vehicle::update`] in the listener's
/// existing memory borrow. An unreadable object has no scripted override.
fn scripted(j: &Journal, address: u32) -> Option<bool> {
    let part = address.checked_add(unit_part::BODY_OFFSET as u32)?;
    let flags = j.get(part.checked_add(UnitPart::FLAGS.offset)?)?;
    let state = j.byte(part.checked_add(VehiclePart::STATE.offset)?)?;
    Some(vehicle::scripted_motion(flags, state))
}

/// Rejects contacts the Halo 1 step owns or excludes.
pub struct Halo1Vehicles;

impl Halo1Vehicles {
    fn rejects_by(
        a: Body,
        b: Body,
        format: impl Fn(u32) -> TagFormat,
        gameplay: impl Fn() -> (MovementModel, bool),
        steps: impl Fn() -> Arc<sim_objects::steps::MovementSteps>,
        j: &Journal,
    ) -> bool {
        // The vehicle's game, as the update picks it (a Halo 1 vehicle with
        // no complete Halo 2 body is pinned: Halo 1's under every
        // gameplay); whether its definition names an entry (native or
        // made) is [`single`]'s read, as the step's claim.
        let drives = |definition, address| {
            let (model, own_game) = gameplay();
            let own_game = own_game || scripted(j, address) == Some(true);
            steps().vehicle_model(model, own_game, format(definition), halo2_body(j, definition)) == MovementModel::Halo1
        };
        match (a, b) {
            (Body::Structure, Body::Object { kind: VEHICLE, definition, address })
            | (Body::Object { kind: VEHICLE, definition, address }, Body::Structure) => {
                // Both branches of 0x84d40 own the structure. With no
                // phys the vehicle update skips that call altogether.
                drives(definition, address) && single(j, definition).is_some()
            }
            // Neither side calls 0x84c00. A staged vehicle can pair with a
            // single-routine one from its side (0x84ce0..0x84cf7).
            (
                Body::Object { kind: VEHICLE, definition: x, address: ax },
                Body::Object { kind: VEHICLE, definition: y, address: ay },
            ) => drives(x, ax) && drives(y, ay) && single(j, x) == Some(true) && (x == y || single(j, y) == Some(true)),
            _ => false,
        }
    }
}

impl ContactFilter for Halo1Vehicles {
    fn gravity_factor(&self, body: Body) -> Option<f32> {
        // Units carry their step's velocities. Only loose bodies take
        // their acceleration from Havok's gravity vector.
        let Body::Object { kind, definition, .. } = body else { return None };
        if kind <= VEHICLE || movement::model() != MovementModel::Halo1 { return None; }
        let factor = sim_objects::gravity::factor(definition);
        (factor != 1.0).then_some(factor)
    }

    fn name(&self) -> &'static str {
        "halo1-vehicles"
    }

    fn rejects(&self, a: Body, b: Body, j: &Journal) -> bool {
        Self::rejects_by(a, b, formats::of, || (movement::model(), movement::own_game()), sim_objects::steps::registered, j)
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

    fn rejects_by(
        a: Body,
        b: Body,
        format: impl Fn(u32) -> TagFormat,
        gameplay: impl Fn() -> (MovementModel, bool),
        j: &Journal,
    ) -> bool {
        let mut steps = sim_objects::steps::MovementSteps::default();
        crate::seam::register_in(&mut steps);
        let steps = Arc::new(steps);
        Halo1Vehicles::rejects_by(a, b, format, gameplay, || Arc::clone(&steps), j)
    }

    #[derive(Default)]
    struct Tags(std::collections::BTreeMap<u32, u32>);

    impl Words for Tags {
        fn get(&self, addr: u32) -> Option<u32> {
            self.0.get(&addr).copied()
        }
    }

    fn halo1() -> (MovementModel, bool) {
        (MovementModel::Halo1, false)
    }

    fn refuses(a: Body, b: Body) -> bool {
        rejects_by(a, b, format, halo1, &Journal::new(&Tags::default()))
    }

    fn object(kind: u8, definition: u32) -> Body {
        Body::Object { kind, definition, address: 0x9000 }
    }

    /// Halo 1 tags are the ones with the datum's high bit set.
    fn format(datum: u32) -> TagFormat {
        if datum & 0x8000_0000 != 0 { TagFormat::Halo1 } else { TagFormat::Halo2 }
    }

    const H1: u32 = 0x8000_0001;
    const H2: u32 = 0x0000_0002;

    #[test]
    fn only_a_vehicle_with_physics_takes_structure_contacts_from_havok() {
        let a = object(VEHICLE, H1);
        let tags = vehicle_tags();
        let mut j = Journal::new(&tags);
        let pair = |x, y, j: &Journal| rejects_by(x, y, format, halo1, j);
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
    fn halo1_physics_owns_structure_contacts_while_halo_1s_step_drives_the_vehicle() {
        let tags = vehicle_tags();
        let mut j = Journal::new(&tags);
        let a = object(VEHICLE, H1);
        let wall = Body::Structure;
        let pair = |model, own_game, j: &Journal| {
            rejects_by(a, wall, format, || (model, own_game), j)
        };
        assert!(pair(MovementModel::Halo2, true, &j));
        assert!(pair(MovementModel::Halo1, false, &j));
        // A Halo 2 vehicle with a made record, under Halo 1's gameplay.
        assert!(rejects_by(a, wall, |_| TagFormat::Halo2, halo1, &j));
        // A Halo 1 vehicle is pinned to Halo 1's step under every gameplay
        // model, with or without recorded control or hover.
        for model in [MovementModel::Halo2, MovementModel::Halo3] {
            for (flags, state) in [(0, 0), (1 << 22, 0), (0, 4), (1 << 23, 2)] {
                j.put(0x9000 + 0x134, flags).unwrap();
                j.put(0x9000 + 0x348, state).unwrap();
                assert!(pair(model, false, &j), "{model} flags {flags:#x} state {state}");
                assert!(!rejects_by(a, wall, |_| TagFormat::Halo2, || (model, false), &j));
            }
        }
        // With a complete Halo 2 body (a refit warthog: four friction
        // points, four phantom spheres) it is not pinned: Halo 2's update
        // drives it under Halo 2's gameplay and Havok keeps the structure.
        j.put(0x9000 + 0x134, 0).unwrap();
        j.put(0x9000 + 0x348, 0).unwrap();
        for (at, word) in [(0x31f0, 1), (0x31b8, 1), (0x32e8, 0), (0x32f0, 4), (0x32f8, 1), (0x32fc, 0xb000)] {
            j.put(at, word).unwrap();
        }
        for (at, word) in [(0xb038, 1), (0xb03c, 3), (0xb06c, 4)] {
            j.put(at, word).unwrap();
        }
        assert!(!pair(MovementModel::Halo2, false, &j));
        assert!(pair(MovementModel::Halo1, false, &j), "Halo 1's gameplay keeps Halo 1's step");
        assert!(pair(MovementModel::Halo2, true, &j), "Native keeps its own game's");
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
        let pair = |x, y, j: &Journal| rejects_by(x, y, format, halo1, j);
        let mut j = Journal::new(&tags);
        assert!(pair(a, a, &j));
        assert!(pair(a, b, &j) && pair(b, a, &j));
        assert!(!pair(a, object(0, OTHER), &j));
        // Made records in Halo 2 vehicles, under Halo 1's gameplay.
        assert!(rejects_by(a, b, |_| TagFormat::Halo2, halo1, &j));
        // Two pinned vehicles sharing a definition keep their native
        // physics under Halo 2's gameplay, under recorded control or not.
        let second = Body::Object { kind: VEHICLE, definition: H1, address: 0xa000 };
        let swapped = || (MovementModel::Halo2, false);
        j.put(0x9134, 1 << 22).unwrap();
        j.put(0x9348, 0).unwrap();
        j.put(0xa134, 0).unwrap();
        j.put(0xa348, 0).unwrap();
        assert!(rejects_by(a, second, format, swapped, &j));
        j.put(0xa348, 4).unwrap();
        assert!(rejects_by(a, second, format, swapped, &j));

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
        // No format table installed and no tags: no entry, whatever the gameplay.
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
